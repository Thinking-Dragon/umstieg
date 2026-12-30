use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Timelike, Utc};
use chrono_tz::Tz;
use parking_lot::RwLock;
use rustc_hash::{FxHashMap, FxHasher};
use serde::{Deserialize, Serialize};

use crate::cluster::ClusterNode;
use crate::model::{Itinerary, RouteQueryRequest};

const NUM_SHARDS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RouteCacheKey {
    pub orig_lat_q: i32,
    pub orig_lon_q: i32,
    pub orig_station: u32,
    pub dest_lat_q: i32,
    pub dest_lon_q: i32,
    pub dest_station: u32,
    pub date_key: u32,
    pub dep_min_bucket: u16,
    pub epoch: u64,
    pub flight_opts_hash: u64,
}

#[inline(always)]
fn parse_2d(b: &[u8], off: usize) -> Option<u32> {
    let d0 = b.get(off)?.wrapping_sub(b'0');
    let d1 = b.get(off + 1)?.wrapping_sub(b'0');
    if d0 <= 9 && d1 <= 9 {
        Some(d0 as u32 * 10 + d1 as u32)
    } else {
        None
    }
}

#[inline(always)]
fn is_valid_offset_tail(tail: &[u8]) -> bool {
    if tail.is_empty() {
        return true;
    }
    if tail.len() == 6 && (tail[0] == b'+' || tail[0] == b'-') && tail[3] == b':' {
        if let (Some(oh), Some(om)) = (parse_2d(tail, 1), parse_2d(tail, 4)) {
            return oh <= 14 && om <= 59;
        }
    }
    false
}

#[inline(always)]
fn fast_date_min_bucket(iso: &str) -> Option<(u32, u16)> {
    let b = iso.as_bytes();
    if b.len() >= 19 && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' {
        let y0 = parse_2d(b, 0)?;
        let y1 = parse_2d(b, 2)?;
        let mo = parse_2d(b, 5)?;
        let d = parse_2d(b, 8)?;
        let h = parse_2d(b, 11)?;
        let mi = parse_2d(b, 14)?;
        let tail = &b[19..];
        if is_valid_offset_tail(tail) {
            let y = y0 * 100 + y1;
            return Some((y * 10_000 + mo * 100 + d, (h * 60 + mi) as u16));
        }
    }
    None
}

impl RouteCacheKey {
    #[inline(always)]
    pub fn from_request(req: &RouteQueryRequest, epoch: u64, origin_tz: &str) -> Self {
        let (date_key, dep_min_bucket) = fast_date_min_bucket(&req.departure_time_iso).unwrap_or_else(|| {
            let dt_utc = DateTime::parse_from_rfc3339(&req.departure_time_iso)
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now());
            if let Ok(tz) = origin_tz.parse::<Tz>() {
                let dt = dt_utc.with_timezone(&tz);
                let dk = (dt.year() as u32) * 10_000 + dt.month() * 100 + dt.day();
                (dk, (dt.hour() * 60 + dt.minute()) as u16)
            } else {
                let dk = (dt_utc.year() as u32) * 10_000 + dt_utc.month() * 100 + dt_utc.day();
                (dk, (dt_utc.hour() * 60 + dt_utc.minute()) as u16)
            }
        });

        let flight_opts_hash = match &req.flight_options {
            Some(opts) => {
                let mut h = FxHasher::default();
                opts.hash(&mut h);
                h.finish()
            }
            None => 0,
        };

        Self {
            orig_lat_q: (req.origin.lat * 2_000.0).round() as i32,
            orig_lon_q: (req.origin.lon * 2_000.0).round() as i32,
            orig_station: req.origin.station_id.unwrap_or(u32::MAX),
            dest_lat_q: (req.destination.lat * 2_000.0).round() as i32,
            dest_lon_q: (req.destination.lon * 2_000.0).round() as i32,
            dest_station: req.destination.station_id.unwrap_or(u32::MAX),
            date_key,
            dep_min_bucket,
            epoch,
            flight_opts_hash,
        }
    }

    pub fn to_cluster_key(&self) -> String {
        format!(
            "r:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
            self.orig_station,
            self.orig_lat_q,
            self.orig_lon_q,
            self.dest_station,
            self.dest_lat_q,
            self.dest_lon_q,
            self.date_key,
            self.dep_min_bucket,
            self.epoch,
            self.flight_opts_hash
        )
    }

    #[inline(always)]
    fn shard_index(&self) -> usize {
        let mut h = FxHasher::default();
        self.hash(&mut h);
        (h.finish() as usize) & (NUM_SHARDS - 1)
    }
}

struct CachedItem {
    itineraries: Arc<Vec<Itinerary>>,
    inserted_at: Instant,
}

struct CacheShard {
    map: FxHashMap<RouteCacheKey, CachedItem>,
    order: VecDeque<RouteCacheKey>,
    cap: usize,
}

impl CacheShard {
    fn new(cap: usize) -> Self {
        Self {
            map: FxHashMap::default(),
            order: VecDeque::with_capacity(cap),
            cap: cap.max(16),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheStats {
    pub l1_hits: u64,
    pub l2_hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub entries: usize,
    pub hit_rate: f64,
}

pub struct RouteCache {
    shards: Vec<RwLock<CacheShard>>,
    ttl: Duration,
    l1_hits: AtomicU64,
    l2_hits: AtomicU64,
    misses: AtomicU64,
    evictions: AtomicU64,
}

impl RouteCache {
    pub fn new(total_capacity: usize, ttl: Duration) -> Self {
        let per_shard = (total_capacity / NUM_SHARDS).max(32);
        let mut shards = Vec::with_capacity(NUM_SHARDS);
        for _ in 0..NUM_SHARDS {
            shards.push(RwLock::new(CacheShard::new(per_shard)));
        }
        Self {
            shards,
            ttl,
            l1_hits: AtomicU64::new(0),
            l2_hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
            evictions: AtomicU64::new(0),
        }
    }

    #[inline(always)]
    pub fn get_l1(&self, key: &RouteCacheKey) -> Option<Arc<Vec<Itinerary>>> {
        let shard = self.shards[key.shard_index()].read();
        if let Some(item) = shard.map.get(key) {
            if item.inserted_at.elapsed() <= self.ttl {
                self.l1_hits.fetch_add(1, Ordering::Relaxed);
                return Some(item.itineraries.clone());
            }
        }
        None
    }

    pub fn put_l1(&self, key: RouteCacheKey, itineraries: Arc<Vec<Itinerary>>) {
        let idx = key.shard_index();
        let mut shard = self.shards[idx].write();
        if shard.map.contains_key(&key) {
            shard.map.insert(
                key,
                CachedItem {
                    itineraries,
                    inserted_at: Instant::now(),
                },
            );
            return;
        }
        while shard.map.len() >= shard.cap {
            if let Some(old) = shard.order.pop_front() {
                if shard.map.remove(&old).is_some() {
                    self.evictions.fetch_add(1, Ordering::Relaxed);
                }
            } else {
                break;
            }
        }
        shard.order.push_back(key.clone());
        shard.map.insert(
            key,
            CachedItem {
                itineraries,
                inserted_at: Instant::now(),
            },
        );
    }

    pub async fn get_with_l2(
        &self,
        key: &RouteCacheKey,
        cluster: &ClusterNode,
        enable_l2: bool,
    ) -> Option<(Arc<Vec<Itinerary>>, &'static str)> {
        if let Some(hit) = self.get_l1(key) {
            return Some((hit, "L1"));
        }
        if enable_l2 {
            if let Some(bytes) = cluster.get_l2_route(key.to_cluster_key(), key.epoch).await {
                if let Ok(its) = serde_json::from_slice::<Vec<Itinerary>>(&bytes) {
                    let arc = Arc::new(its);
                    self.put_l1(key.clone(), arc.clone());
                    self.l2_hits.fetch_add(1, Ordering::Relaxed);
                    return Some((arc, "L2"));
                }
            }
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    pub fn record_miss(&self) {
        self.misses.fetch_add(1, Ordering::Relaxed);
    }

    pub fn spawn_l2_replicate(
        cluster: ClusterNode,
        key: RouteCacheKey,
        itineraries: Arc<Vec<Itinerary>>,
    ) {
        tokio::spawn(async move {
            if let Ok(bytes) = serde_json::to_vec(&*itineraries) {
                let _ = cluster
                    .put_l2_route(key.to_cluster_key(), key.epoch, bytes)
                    .await;
            }
        });
    }

    pub fn stats(&self) -> CacheStats {
        let l1 = self.l1_hits.load(Ordering::Relaxed);
        let l2 = self.l2_hits.load(Ordering::Relaxed);
        let misses = self.misses.load(Ordering::Relaxed);
        let evictions = self.evictions.load(Ordering::Relaxed);
        let entries: usize = self.shards.iter().map(|s| s.read().map.len()).sum();
        let total = l1 + l2 + misses;
        let hit_rate = if total == 0 {
            0.0
        } else {
            (l1 + l2) as f64 / total as f64
        };
        CacheStats {
            l1_hits: l1,
            l2_hits: l2,
            misses,
            evictions,
            entries,
            hit_rate,
        }
    }
}
