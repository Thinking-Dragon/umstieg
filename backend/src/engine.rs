use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chrono::Utc;
use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use serde::Serialize;

use crate::cache::{RouteCache, RouteCacheKey};
use crate::cluster::ClusterNode;
use crate::flights::AirportRegistry;
use crate::loader::load_or_build_network;
use crate::model::{FlightModePreference, Itinerary, RouteQueryRequest, TransitNetwork};
use crate::regions::RegionRegistry;
use crate::ticketing::TariffRegistry;
use crate::transfer_patterns::{RealtimeTripDelay, TransferPatternIndex};
use crate::transit_shapes::TransitShapeStore;
use crate::walk_graph::WalkGraph;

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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetReloadResult {
    pub dataset_version: String,
    pub cache_epoch: u64,
    pub stations: usize,
    pub patterns: usize,
    pub trips: usize,
    pub hubs: usize,
    pub reload_ms: u64,
}

pub struct TransitSnapshot {
    pub version: String,
    pub clean_dir: PathBuf,
    pub snapshot_dir: PathBuf,
    pub network: Arc<TransitNetwork>,
    pub tp_index: Arc<TransferPatternIndex>,
    pub walk_graph: Option<Arc<WalkGraph>>,
    pub transit_shapes: Option<Arc<TransitShapeStore>>,
    pub regions: Arc<RegionRegistry>,
    pub tariffs: Arc<TariffRegistry>,
    pub airports: Arc<AirportRegistry>,
}

pub struct RoutingEngine {
    active: RwLock<Arc<TransitSnapshot>>,
    pub cache: Arc<RouteCache>,
    pub cluster: ClusterNode,
    pub enable_l2_cache: bool,
    pub default_hubs: usize,
    node_id: u64,
    query_seq: AtomicU64,
    reloading: AtomicBool,
}

impl RoutingEngine {
    pub fn new(
        network: Arc<TransitNetwork>,
        tp_index: Arc<TransferPatternIndex>,
        cache: Arc<RouteCache>,
        cluster: ClusterNode,
        enable_l2_cache: bool,
    ) -> Self {
        let version = format!("ds-{}-{}", network.epoch_start_date, network.pattern_trips.len());
        let hubs = tp_index.num_hubs.max(1);
        Self::with_version(
            version,
            PathBuf::new(),
            PathBuf::new(),
            network,
            tp_index,
            None,
            cache,
            cluster,
            enable_l2_cache,
            hubs,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_version(
        version: String,
        clean_dir: PathBuf,
        snapshot_dir: PathBuf,
        network: Arc<TransitNetwork>,
        tp_index: Arc<TransferPatternIndex>,
        walk_graph: Option<Arc<WalkGraph>>,
        cache: Arc<RouteCache>,
        cluster: ClusterNode,
        enable_l2_cache: bool,
        default_hubs: usize,
    ) -> Self {
        let node_id = cluster.raw().status().id;
        let regions = Arc::new(RegionRegistry::load_from_dirs(&clean_dir, &snapshot_dir));
        let tariffs = Arc::new(TariffRegistry::load_from_dirs(&clean_dir, &snapshot_dir));
        let airports = Arc::new(AirportRegistry::load_from_dirs(&clean_dir, &snapshot_dir));
        let transit_shapes = TransitShapeStore::load_optional(&snapshot_dir, &clean_dir).map(Arc::new);
        let snap = Arc::new(TransitSnapshot {
            version,
            clean_dir,
            snapshot_dir,
            network,
            tp_index,
            walk_graph,
            transit_shapes,
            regions,
            tariffs,
            airports,
        });
        Self {
            active: RwLock::new(snap),
            cache,
            cluster,
            enable_l2_cache,
            default_hubs,
            node_id,
            query_seq: AtomicU64::new(1),
            reloading: AtomicBool::new(false),
        }
    }

    #[inline(always)]
    pub fn active_snapshot(&self) -> Arc<TransitSnapshot> {
        self.active.read().clone()
    }

    fn run_route_with_flights(
        snap: &TransitSnapshot,
        req: &RouteQueryRequest,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Vec<Itinerary> {
        let prefer_flights = req
            .flight_options
            .as_ref()
            .map(|o| o.user_flight.is_some() || o.mode == FlightModePreference::Prefer)
            .unwrap_or(false);

        let mut ground = snap.tp_index.route(&snap.network, req, rt_delays);
        for it in &mut ground {
            if let Some(wg) = &snap.walk_graph {
                wg.enhance_itinerary(it);
            }
            if let Some(ts) = &snap.transit_shapes {
                ts.enhance_itinerary(it);
            }
            snap.tariffs.attach_ticketing(it);
        }

        let mut flights = snap.airports.compose_flight_itineraries(
            &snap.network,
            &snap.tp_index,
            snap.walk_graph.as_deref(),
            &snap.regions,
            &snap.tariffs,
            req,
            rt_delays,
        );
        if let Some(ts) = &snap.transit_shapes {
            for it in &mut flights {
                ts.enhance_itinerary(it);
            }
        }

        if flights.is_empty() {
            return ground;
        }
        if ground.is_empty() {
            return flights;
        }
        if prefer_flights {
            let mut combined = flights;
            combined.extend(ground.into_iter().take(2));
            return combined;
        }
        let mut combined = ground;
        combined.extend(flights.into_iter().take(2));
        combined
    }

    pub fn compute_uncached(
        &self,
        req: &RouteQueryRequest,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Vec<Itinerary> {
        let snap = self.active_snapshot();
        Self::run_route_with_flights(&snap, req, rt_delays)
    }

    pub async fn query(&self, req: &RouteQueryRequest) -> RouteExecution {
        let start = Instant::now();
        let epoch = self.cluster.cache_epoch();
        let snap = self.active_snapshot();
        let origin_tz = req
            .origin
            .station_id
            .and_then(|sid| snap.network.stations.get(sid as usize))
            .map(|s| s.timezone.as_str())
            .filter(|tz| !tz.is_empty())
            .unwrap_or_else(|| {
                snap.regions
                    .timezone_for_coords(req.origin.lat, req.origin.lon)
                    .unwrap_or("UTC")
            });
        let key = RouteCacheKey::from_request(req, epoch, origin_tz);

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
            Self::run_route_with_flights(&snap, req, &guard)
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

    pub async fn reload_local(
        &self,
        dataset_version: String,
        clean_dir: PathBuf,
        snapshot_dir: PathBuf,
        hubs: usize,
    ) -> Result<DatasetReloadResult, String> {
        if self
            .reloading
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err("dataset reload already in progress".to_string());
        }

        let t0 = Instant::now();
        let c_dir = clean_dir.clone();
        let s_dir = snapshot_dir.clone();
        let loaded = tokio::task::spawn_blocking(move || load_snapshot_bundle(&c_dir, &s_dir, hubs))
            .await
            .map_err(|e| format!("reload task panicked: {e}"))?;

        self.reloading.store(false, Ordering::Release);
        let (network, tp_index, walk_graph) = loaded?;

        let stations = network.stations.len();
        let patterns = network.patterns.len();
        let trips = network.pattern_trips.len();
        let actual_hubs = tp_index.num_hubs;
        let regions = Arc::new(RegionRegistry::load_from_dirs(&clean_dir, &snapshot_dir));
        let tariffs = Arc::new(TariffRegistry::load_from_dirs(&clean_dir, &snapshot_dir));
        let prev_live = self.active_snapshot().airports.live_state.read().clone();
        let airports = Arc::new(AirportRegistry::load_from_dirs(&clean_dir, &snapshot_dir));
        *airports.live_state.write() = prev_live;
        let transit_shapes = TransitShapeStore::load_optional(&snapshot_dir, &clean_dir).map(Arc::new);

        let new_snap = Arc::new(TransitSnapshot {
            version: dataset_version.clone(),
            clean_dir,
            snapshot_dir,
            network: Arc::new(network),
            tp_index: Arc::new(tp_index),
            walk_graph: walk_graph.map(Arc::new),
            transit_shapes,
            regions,
            tariffs,
            airports,
        });
        *self.active.write() = new_snap;

        Ok(DatasetReloadResult {
            dataset_version,
            cache_epoch: self.cluster.cache_epoch(),
            stations,
            patterns,
            trips,
            hubs: actual_hubs,
            reload_ms: t0.elapsed().as_millis() as u64,
        })
    }

    pub async fn trigger_cluster_reload(
        &self,
        dataset_version: String,
        clean_dir: PathBuf,
        snapshot_dir: PathBuf,
        hubs: usize,
    ) -> Result<DatasetReloadResult, String> {
        let mut res = self
            .reload_local(
                dataset_version.clone(),
                clean_dir.clone(),
                snapshot_dir.clone(),
                hubs,
            )
            .await?;

        let meta = self
            .cluster
            .publish_dataset_metadata(
                dataset_version,
                clean_dir.to_string_lossy().into_owned(),
                snapshot_dir.to_string_lossy().into_owned(),
                res.stations as u32,
                res.trips as u32,
                res.hubs as u32,
            )
            .await?;
        res.cache_epoch = meta.cache_epoch;
        Ok(res)
    }

    pub fn spawn_cluster_sync_watcher(
        engine: Arc<RoutingEngine>,
        poll_interval: Duration,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(poll_interval).await;
                if let Ok(meta) = engine.cluster.get_metadata().await {
                    let current = engine.active_snapshot();
                    if !meta.dataset_version.is_empty()
                        && meta.dataset_version != current.version
                        && (!meta.snapshot_dir.is_empty() || !meta.clean_dir.is_empty())
                    {
                        let s_dir = if meta.snapshot_dir.is_empty() {
                            current.snapshot_dir.clone()
                        } else {
                            PathBuf::from(&meta.snapshot_dir)
                        };
                        let c_dir = if meta.clean_dir.is_empty() {
                            current.clean_dir.clone()
                        } else {
                            PathBuf::from(&meta.clean_dir)
                        };
                        let hubs = if meta.hubs_count > 0 {
                            meta.hubs_count as usize
                        } else {
                            engine.default_hubs
                        };
                        match engine
                            .reload_local(meta.dataset_version.clone(), c_dir, s_dir, hubs)
                            .await
                        {
                            Ok(res) => {
                                tracing::info!(
                                    version = %res.dataset_version,
                                    reload_ms = res.reload_ms,
                                    stations = res.stations,
                                    "hot-reloaded transit snapshot from cluster state"
                                );
                            }
                            Err(err) => {
                                tracing::warn!(
                                    version = %meta.dataset_version,
                                    error = %err,
                                    "cluster snapshot sync skipped"
                                );
                            }
                        }
                    }
                }
            }
        })
    }

    #[inline(always)]
    fn next_query_id(&self) -> String {
        let seq = self.query_seq.fetch_add(1, Ordering::Relaxed);
        format!("umstieg-{:x}-{seq}", self.node_id)
    }
}

pub fn load_snapshot_bundle(
    clean_dir: &Path,
    snapshot_dir: &Path,
    hubs: usize,
) -> Result<(TransitNetwork, TransferPatternIndex, Option<WalkGraph>), String> {
    let net_snap = snapshot_dir.join("umstieg_network.bin");
    let tp_snap = snapshot_dir.join(format!("umstieg_tp_{hubs}.bin"));
    let network = load_or_build_network(clean_dir, Some(&net_snap))?;
    let tp_index = TransferPatternIndex::load_or_build(&network, hubs, Some(&tp_snap))?;
    let walk_graph = WalkGraph::load_optional(snapshot_dir, clean_dir);
    Ok((network, tp_index, walk_graph))
}
