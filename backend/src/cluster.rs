use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use parking_lot::RwLock;
use quorium::{Ctx, Discovery, Quorium, Transport};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::transfer_patterns::RealtimeTripDelay;

pub const GLOBAL_META_KEY: &str = "cluster";

#[derive(quorium::State, Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[state(key = String, name = "umstieg.ClusterMetadata")]
pub struct ClusterMetadata {
    pub dataset_version: String,
    pub clean_dir: String,
    pub snapshot_dir: String,
    pub cache_epoch: u64,
    pub stations_count: u32,
    pub trips_count: u32,
    pub hubs_count: u32,
    pub updated_at_ms: u64,
}

#[quorium::state]
impl ClusterMetadata {
    pub fn publish_dataset(
        &mut self,
        ctx: &Ctx,
        dataset_version: String,
        clean_dir: String,
        snapshot_dir: String,
        stations_count: u32,
        trips_count: u32,
        hubs_count: u32,
    ) -> ClusterMetadata {
        self.dataset_version = dataset_version;
        self.clean_dir = clean_dir;
        self.snapshot_dir = snapshot_dir;
        self.stations_count = stations_count;
        self.trips_count = trips_count;
        self.hubs_count = hubs_count;
        self.cache_epoch = self.cache_epoch.saturating_add(1).max(1);
        self.updated_at_ms = ctx
            .now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        self.clone()
    }

    pub fn bump_cache_epoch(&mut self, ctx: &Ctx) -> u64 {
        self.cache_epoch = self.cache_epoch.saturating_add(1).max(1);
        self.updated_at_ms = ctx
            .now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        self.cache_epoch
    }

    pub fn snapshot(&self) -> ClusterMetadata {
        self.clone()
    }
}

#[derive(quorium::State, Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[state(key = u32, name = "umstieg.RealtimeOverlay")]
pub struct RealtimeOverlay {
    pub delay_s: i32,
    pub canceled: bool,
    pub updated_at_ms: u64,
}

#[quorium::state]
impl RealtimeOverlay {
    pub fn set_delay(&mut self, ctx: &Ctx, delay_s: i32, canceled: bool) -> RealtimeOverlay {
        self.delay_s = delay_s;
        self.canceled = canceled;
        self.updated_at_ms = ctx
            .now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        self.clone()
    }

    pub fn get_delay(&self) -> RealtimeOverlay {
        self.clone()
    }
}

#[derive(quorium::State, Serialize, Deserialize, Default, Debug, Clone, PartialEq, Eq)]
#[state(key = String, name = "umstieg.RouteCacheEntry")]
pub struct RouteCacheEntry {
    pub epoch: u64,
    pub hits: u64,
    pub payload_json: Vec<u8>,
    pub stored_at_ms: u64,
}

#[quorium::state]
impl RouteCacheEntry {
    pub fn put(&mut self, ctx: &Ctx, epoch: u64, payload_json: Vec<u8>) -> bool {
        self.epoch = epoch;
        self.payload_json = payload_json;
        self.hits = 1;
        self.stored_at_ms = ctx
            .now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        true
    }

    pub fn record_hit(&mut self) -> u64 {
        self.hits = self.hits.saturating_add(1);
        self.hits
    }
}

#[derive(Debug, Clone)]
pub struct ClusterConfig {
    pub data_dir: PathBuf,
    pub bind: SocketAddr,
    pub advertise: Option<SocketAddr>,
    pub peers: Vec<SocketAddr>,
    pub k8s_service: Option<String>,
    pub k8s_namespace: Option<String>,
    pub replicas: usize,
    pub shards: u64,
    pub single_node: bool,
    pub datacenter: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterHealthSnapshot {
    pub node_id: u64,
    pub leader: Option<u64>,
    pub is_leader: bool,
    pub term: u64,
    pub voters: Vec<u64>,
    pub learners: Vec<u64>,
    pub shards: u64,
    pub cache_epoch: u64,
    pub active_rt_overlays: usize,
    pub appends_sent: u64,
    pub leader_changes: u64,
}

#[derive(Clone)]
pub struct ClusterNode {
    quorium: Quorium,
    cache_epoch: Arc<AtomicU64>,
    rt_overlays: Arc<RwLock<FxHashMap<u32, RealtimeTripDelay>>>,
}

impl ClusterNode {
    pub async fn start(cfg: ClusterConfig) -> Result<Self, String> {
        let mut builder = Quorium::builder()
            .data_dir(&cfg.data_dir)
            .bind(cfg.bind)
            .datacenter(&cfg.datacenter)
            .shards(cfg.shards.max(1))
            .transport(Transport::Tcp)
            .insecure_plaintext()
            .register::<ClusterMetadata>()
            .register::<RealtimeOverlay>()
            .register::<RouteCacheEntry>();

        if let Some(adv) = cfg.advertise {
            builder = builder.advertise(adv);
        }
        if cfg.single_node {
            builder = builder.single_node_dev_mode();
        } else {
            let discovery = if let (Some(service), Some(namespace)) =
                (cfg.k8s_service.clone(), cfg.k8s_namespace.clone())
            {
                Discovery::Kubernetes {
                    service,
                    namespace,
                    port: cfg.bind.port(),
                }
            } else {
                Discovery::Static(cfg.peers.clone())
            };
            builder = builder.replicas(cfg.replicas).discovery(discovery);
        }

        let quorium = builder
            .start()
            .await
            .map_err(|e| format!("quorium start failed: {e}"))?;

        let node = Self {
            quorium,
            cache_epoch: Arc::new(AtomicU64::new(1)),
            rt_overlays: Arc::new(RwLock::new(FxHashMap::default())),
        };

        node.wait_for_leader(Duration::from_secs(15)).await;
        Ok(node)
    }

    pub async fn wait_for_leader(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        while tokio::time::Instant::now() < deadline {
            if self.quorium.status().leader.is_some() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        self.quorium.status().leader.is_some()
    }

    pub fn raw(&self) -> &Quorium {
        &self.quorium
    }

    #[inline(always)]
    pub fn cache_epoch(&self) -> u64 {
        self.cache_epoch.load(Ordering::Acquire)
    }

    pub fn sync_cache_epoch(&self, epoch: u64) {
        if epoch > 0 {
            self.cache_epoch.fetch_max(epoch, Ordering::AcqRel);
        }
    }

    pub fn rt_overlays_snapshot(&self) -> FxHashMap<u32, RealtimeTripDelay> {
        self.rt_overlays.read().clone()
    }

    pub fn rt_overlays_handle(&self) -> Arc<RwLock<FxHashMap<u32, RealtimeTripDelay>>> {
        self.rt_overlays.clone()
    }

    pub async fn publish_dataset_metadata(
        &self,
        dataset_version: String,
        clean_dir: String,
        snapshot_dir: String,
        stations_count: u32,
        trips_count: u32,
        hubs_count: u32,
    ) -> Result<ClusterMetadata, String> {
        let meta = self
            .quorium
            .entity::<ClusterMetadata>(GLOBAL_META_KEY.to_string())
            .publish_dataset(
                dataset_version,
                clean_dir,
                snapshot_dir,
                stations_count,
                trips_count,
                hubs_count,
            )
            .await
            .map_err(|e| format!("publish_dataset: {e}"))?;
        self.cache_epoch
            .store(meta.cache_epoch.max(1), Ordering::Release);
        Ok(meta)
    }

    pub async fn get_metadata(&self) -> Result<ClusterMetadata, String> {
        let meta = tokio::time::timeout(
            Duration::from_secs(2),
            self.quorium
                .entity::<ClusterMetadata>(GLOBAL_META_KEY.to_string())
                .snapshot(),
        )
        .await
        .map_err(|_| "get_metadata: timed out".to_string())?
        .map_err(|e| format!("get_metadata: {e}"))?;
        self.sync_cache_epoch(meta.cache_epoch);
        Ok(meta)
    }

    pub async fn bump_cache_epoch(&self) -> Result<u64, String> {
        let epoch = self
            .quorium
            .entity::<ClusterMetadata>(GLOBAL_META_KEY.to_string())
            .bump_cache_epoch()
            .await
            .map_err(|e| format!("bump_cache_epoch: {e}"))?;
        self.cache_epoch.store(epoch, Ordering::Release);
        Ok(epoch)
    }

    pub async fn set_trip_delay(
        &self,
        trip_id: u32,
        delay_s: i32,
        canceled: bool,
    ) -> Result<RealtimeOverlay, String> {
        let overlay = self
            .quorium
            .entity::<RealtimeOverlay>(trip_id)
            .set_delay(delay_s, canceled)
            .await
            .map_err(|e| format!("set_trip_delay: {e}"))?;
        {
            let mut guard = self.rt_overlays.write();
            if delay_s == 0 && !canceled {
                guard.remove(&trip_id);
            } else {
                guard.insert(trip_id, RealtimeTripDelay { delay_s, canceled });
            }
        }
        let _ = self.bump_cache_epoch().await;
        Ok(overlay)
    }

    pub async fn set_trip_delays_batch(
        &self,
        updates: &[(u32, i32, bool)],
    ) -> Result<(usize, u64), String> {
        let mut applied = 0usize;
        for &(trip_id, delay_s, canceled) in updates {
            self.quorium
                .entity::<RealtimeOverlay>(trip_id)
                .set_delay(delay_s, canceled)
                .await
                .map_err(|e| format!("set_trip_delay({trip_id}): {e}"))?;
            applied += 1;
        }
        {
            let mut guard = self.rt_overlays.write();
            for &(trip_id, delay_s, canceled) in updates {
                if delay_s == 0 && !canceled {
                    guard.remove(&trip_id);
                } else {
                    guard.insert(trip_id, RealtimeTripDelay { delay_s, canceled });
                }
            }
        }
        let epoch = self.bump_cache_epoch().await?;
        Ok((applied, epoch))
    }

    pub async fn put_l2_route(
        &self,
        key: String,
        epoch: u64,
        payload_json: Vec<u8>,
    ) -> Result<(), String> {
        if self.quorium.status().leader.is_none() {
            return Err("put_l2_route: no leader".to_string());
        }
        tokio::time::timeout(
            Duration::from_millis(250),
            self.quorium
                .entity::<RouteCacheEntry>(key)
                .put(epoch, payload_json),
        )
        .await
        .map_err(|_| "put_l2_route: timed out".to_string())?
        .map_err(|e| format!("put_l2_route: {e}"))?;
        Ok(())
    }

    pub async fn get_l2_route(&self, key: String, expected_epoch: u64) -> Option<Vec<u8>> {
        if self.quorium.status().leader.is_none() {
            return None;
        }
        let entry = tokio::time::timeout(
            Duration::from_millis(25),
            self.quorium.entity::<RouteCacheEntry>(key).get(),
        )
        .await
        .ok()?
        .ok()?;
        if entry.epoch == expected_epoch && !entry.payload_json.is_empty() {
            Some(entry.payload_json)
        } else {
            None
        }
    }

    pub fn health_snapshot(&self) -> ClusterHealthSnapshot {
        let status = self.quorium.status();
        let mem = self.quorium.membership();
        let stats = self.quorium.stats();
        ClusterHealthSnapshot {
            node_id: status.id,
            leader: status.leader,
            is_leader: status.is_leader,
            term: status.term,
            voters: mem.voters.into_iter().collect(),
            learners: mem.learners.into_iter().collect(),
            shards: self.quorium.shards(),
            cache_epoch: self.cache_epoch(),
            active_rt_overlays: self.rt_overlays.read().len(),
            appends_sent: stats.appends_sent,
            leader_changes: stats.leader_changes,
        }
    }

    pub async fn shutdown(self) {
        let _ = self
            .quorium
            .shutdown_gracefully(Duration::from_secs(5))
            .await;
    }
}
