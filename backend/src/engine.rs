use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use chrono::Utc;
use rustc_hash::FxHashMap;
use serde::Serialize;

use crate::cache::{RouteCache, RouteCacheKey};
use crate::cluster::ClusterNode;
use crate::model::{Itinerary, RouteQueryRequest, TransitNetwork};
use crate::transfer_patterns::{RealtimeTripDelay, TransferPatternIndex};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedRouteQueryResponse {
    pub query_id: String,
    pub source: &'static str,
    pub computed_at_iso: String,
    pub itineraries: Arc<Vec<Itinerary>>,
}

pub struct RouteExecution {
    pub response: SharedRouteQueryResponse,
    pub cache_tier: &'static str,
    pub compute_us: u64,
}

pub struct RoutingEngine {
    pub network: Arc<TransitNetwork>,
    pub tp_index: Arc<TransferPatternIndex>,
    pub cache: Arc<RouteCache>,
    pub cluster: ClusterNode,
    pub enable_l2_cache: bool,
    node_id: u64,
    query_seq: AtomicU64,
}

impl RoutingEngine {
    pub fn new(
        network: Arc<TransitNetwork>,
        tp_index: Arc<TransferPatternIndex>,
        cache: Arc<RouteCache>,
        cluster: ClusterNode,
        enable_l2_cache: bool,
    ) -> Self {
        let node_id = cluster.raw().status().id;
        Self {
            network,
            tp_index,
            cache,
            cluster,
            enable_l2_cache,
            node_id,
            query_seq: AtomicU64::new(1),
        }
    }

    pub fn compute_uncached(
        &self,
        req: &RouteQueryRequest,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Vec<Itinerary> {
        self.tp_index.route(&self.network, req, rt_delays)
    }

    pub async fn query(&self, req: &RouteQueryRequest) -> RouteExecution {
        let start = Instant::now();
        let epoch = self.cluster.cache_epoch();
        let key = RouteCacheKey::from_request(req, epoch);

        if let Some((cached, tier)) = self
            .cache
            .get_with_l2(&key, &self.cluster, self.enable_l2_cache)
            .await
        {
            let qid = self.next_query_id();
            return RouteExecution {
                response: SharedRouteQueryResponse {
                    query_id: qid,
                    source: "backend",
                    computed_at_iso: Utc::now().to_rfc3339(),
                    itineraries: cached,
                },
                cache_tier: tier,
                compute_us: start.elapsed().as_micros() as u64,
            };
        }

        let rt_handle = self.cluster.rt_overlays_handle();
        let itineraries = {
            let guard = rt_handle.read();
            self.tp_index.route(&self.network, req, &guard)
        };
        let arc_it = Arc::new(itineraries);
        self.cache.put_l1(key.clone(), arc_it.clone());

        if self.enable_l2_cache {
            RouteCache::spawn_l2_replicate(self.cluster.clone(), key, arc_it.clone());
        }

        let qid = self.next_query_id();
        RouteExecution {
            response: SharedRouteQueryResponse {
                query_id: qid,
                source: "backend",
                computed_at_iso: Utc::now().to_rfc3339(),
                itineraries: arc_it,
            },
            cache_tier: "MISS",
            compute_us: start.elapsed().as_micros() as u64,
        }
    }

    #[inline(always)]
    fn next_query_id(&self) -> String {
        let seq = self.query_seq.fetch_add(1, Ordering::Relaxed);
        format!("umstieg-{:x}-{seq}", self.node_id)
    }
}
