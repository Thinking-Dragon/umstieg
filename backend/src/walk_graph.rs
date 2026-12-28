use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use chrono::{DateTime, Duration as ChronoDuration, FixedOffset};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::model::{GeoGrid, Itinerary, haversine_m};

const WALK_GRAPH_MAGIC: &[u8; 8] = b"UMSWALK1";
pub const GEOM_REV_BIT: u32 = 1 << 31;
pub const NO_GEOM: u32 = 0x7FFF_FFFF;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WalkEdge {
    pub to: u32,
    pub dist_dm: u16,
    pub cost_dm: u16,
    pub geom_ref: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkGraph {
    pub node_lats: Vec<f32>,
    pub node_lons: Vec<f32>,
    pub edge_offsets: Vec<u32>,
    pub edges: Vec<WalkEdge>,
    pub geom_offsets: Vec<u32>,
    pub geom_lats: Vec<f32>,
    pub geom_lons: Vec<f32>,
    pub grid: GeoGrid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkChunk {
    pub node_lats: Vec<f32>,
    pub node_lons: Vec<f32>,
    pub edge_u: Vec<u32>,
    pub edge_v: Vec<u32>,
    pub edge_dist_dm: Vec<u16>,
    pub edge_cost_dm: Vec<u16>,
    pub edge_geom_id: Vec<u32>,
    pub geom_offsets: Vec<u32>,
    pub geom_lats: Vec<f32>,
    pub geom_lons: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct StreetPath {
    pub geometry: Vec<[f64; 2]>,
    pub distance_m: u32,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
struct HeapItem {
    f_score: u32,
    g_score: u32,
    node: u32,
}

impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f_score
            .cmp(&self.f_score)
            .then_with(|| other.g_score.cmp(&self.g_score))
            .then_with(|| self.node.cmp(&other.node))
    }
}

impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[inline(always)]
fn fast_dist_dm(lat1: f64, lon1: f64, lat2: f64, lon2: f64, cos_lat: f64) -> u32 {
    let dy = (lat2 - lat1) * 111_132.0;
    let dx = (lon2 - lon1) * 111_320.0 * cos_lat;
    (dy.hypot(dx) * 10.0).round() as u32
}

fn shift_iso(iso: &str, delta_s: i64) -> String {
    if let Ok(dt) = DateTime::<FixedOffset>::parse_from_rfc3339(iso) {
        (dt + ChronoDuration::seconds(delta_s)).to_rfc3339()
    } else {
        iso.to_string()
    }
}

fn diff_iso_secs(start_iso: &str, end_iso: &str) -> Option<i64> {
    let a = DateTime::<FixedOffset>::parse_from_rfc3339(start_iso).ok()?;
    let b = DateTime::<FixedOffset>::parse_from_rfc3339(end_iso).ok()?;
    Some((b - a).num_seconds())
}

impl WalkGraph {
    pub fn from_chunks(chunks: Vec<WalkChunk>) -> Self {
        let total_nodes: usize = chunks.iter().map(|c| c.node_lats.len()).sum();
        let total_undir_edges: usize = chunks.iter().map(|c| c.edge_u.len()).sum();
        let total_geom_pts: usize = chunks.iter().map(|c| c.geom_lats.len()).sum();
        let total_geoms: usize = chunks
            .iter()
            .map(|c| c.geom_offsets.len().saturating_sub(1))
            .sum();

        let mut node_lats = Vec::with_capacity(total_nodes);
        let mut node_lons = Vec::with_capacity(total_nodes);
        let mut geom_offsets = Vec::with_capacity(total_geoms + 1);
        let mut geom_lats = Vec::with_capacity(total_geom_pts);
        let mut geom_lons = Vec::with_capacity(total_geom_pts);
        geom_offsets.push(0u32);

        let mut degrees = vec![0u32; total_nodes];
        let mut raw_edges: Vec<(u32, u32, u16, u16, u32)> = Vec::with_capacity(total_undir_edges);

        let mut node_base = 0u32;
        let mut geom_base = 0u32;

        for chunk in chunks {
            let n = chunk.node_lats.len() as u32;
            node_lats.extend_from_slice(&chunk.node_lats);
            node_lons.extend_from_slice(&chunk.node_lons);

            let chunk_geoms = chunk.geom_offsets.len().saturating_sub(1);
            let pts_base = geom_lats.len() as u32;
            for g in 0..chunk_geoms {
                let end = chunk.geom_offsets[g + 1];
                geom_offsets.push(pts_base + end);
            }
            geom_lats.extend_from_slice(&chunk.geom_lats);
            geom_lons.extend_from_slice(&chunk.geom_lons);

            for i in 0..chunk.edge_u.len() {
                let u = node_base + chunk.edge_u[i];
                let v = node_base + chunk.edge_v[i];
                if u == v || (u as usize) >= total_nodes || (v as usize) >= total_nodes {
                    continue;
                }
                let gid = chunk.edge_geom_id[i];
                let mapped_gid = if gid == NO_GEOM {
                    NO_GEOM
                } else {
                    geom_base + gid
                };
                degrees[u as usize] += 1;
                degrees[v as usize] += 1;
                raw_edges.push((u, v, chunk.edge_dist_dm[i], chunk.edge_cost_dm[i], mapped_gid));
            }

            node_base += n;
            geom_base += chunk_geoms as u32;
        }

        let mut edge_offsets = Vec::with_capacity(total_nodes + 1);
        edge_offsets.push(0u32);
        for &d in &degrees {
            let prev = *edge_offsets.last().unwrap_or(&0);
            edge_offsets.push(prev + d);
        }
        let total_dir_edges = *edge_offsets.last().unwrap_or(&0) as usize;
        let mut edges = vec![
            WalkEdge {
                to: 0,
                dist_dm: 0,
                cost_dm: 0,
                geom_ref: NO_GEOM,
            };
            total_dir_edges
        ];
        let mut cursor = edge_offsets[..total_nodes].to_vec();

        for (u, v, dist_dm, cost_dm, gid) in raw_edges {
            let pu = cursor[u as usize] as usize;
            cursor[u as usize] += 1;
            edges[pu] = WalkEdge {
                to: v,
                dist_dm,
                cost_dm,
                geom_ref: gid,
            };

            let pv = cursor[v as usize] as usize;
            cursor[v as usize] += 1;
            let rev_ref = if gid == NO_GEOM {
                NO_GEOM
            } else {
                gid | GEOM_REV_BIT
            };
            edges[pv] = WalkEdge {
                to: u,
                dist_dm,
                cost_dm,
                geom_ref: rev_ref,
            };
        }

        let grid = if total_nodes >= 500 {
            let mut visited = vec![false; total_nodes];
            let mut keep_in_grid = vec![false; total_nodes];
            let mut queue: Vec<u32> = Vec::with_capacity(4096);
            let mut comp: Vec<u32> = Vec::with_capacity(4096);
            for start in 0..total_nodes {
                if visited[start] {
                    continue;
                }
                visited[start] = true;
                queue.clear();
                comp.clear();
                queue.push(start as u32);
                let mut head = 0usize;
                while head < queue.len() {
                    let u = queue[head];
                    head += 1;
                    comp.push(u);
                    let es = edge_offsets[u as usize] as usize;
                    let ee = edge_offsets[u as usize + 1] as usize;
                    for edge in &edges[es..ee] {
                        let v = edge.to as usize;
                        if !visited[v] {
                            visited[v] = true;
                            queue.push(edge.to);
                        }
                    }
                }
                if comp.len() >= 100 {
                    for &u in &comp {
                        keep_in_grid[u as usize] = true;
                    }
                }
            }
            let mut pairs: Vec<(i64, u32)> = Vec::with_capacity(total_nodes);
            let cell_deg = 0.005f32;
            for i in 0..total_nodes {
                if keep_in_grid[i] {
                    let r = (node_lats[i] / cell_deg).floor() as i32;
                    let c = (node_lons[i] / cell_deg).floor() as i32;
                    let key = ((r as i64) << 32) | ((c as u32) as i64);
                    pairs.push((key, i as u32));
                }
            }
            pairs.sort_unstable_by_key(|p| p.0);
            let mut cell_keys = Vec::new();
            let mut cell_offsets = Vec::new();
            let mut item_ids = Vec::with_capacity(pairs.len());
            let mut idx = 0usize;
            while idx < pairs.len() {
                let key = pairs[idx].0;
                cell_keys.push(key);
                cell_offsets.push(item_ids.len() as u32);
                while idx < pairs.len() && pairs[idx].0 == key {
                    item_ids.push(pairs[idx].1);
                    idx += 1;
                }
            }
            cell_offsets.push(item_ids.len() as u32);
            GeoGrid {
                cell_deg,
                cell_keys,
                cell_offsets,
                item_ids,
            }
        } else {
            GeoGrid::build(node_lats.len(), |i| (node_lats[i], node_lons[i]), 0.005)
        };

        Self {
            node_lats,
            node_lons,
            edge_offsets,
            edges,
            geom_offsets,
            geom_lats,
            geom_lons,
            grid,
        }
    }

    pub fn save_snapshot(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir walk snapshot: {e}"))?;
        }
        let tmp = path.with_extension("bin.tmp");
        let file = File::create(&tmp).map_err(|e| format!("create walk snapshot: {e}"))?;
        let mut writer = BufWriter::with_capacity(8 * 1024 * 1024, file);
        writer
            .write_all(WALK_GRAPH_MAGIC)
            .map_err(|e| format!("write walk magic: {e}"))?;
        bincode::serialize_into(&mut writer, self)
            .map_err(|e| format!("serialize walk graph: {e}"))?;
        writer
            .flush()
            .map_err(|e| format!("flush walk snapshot: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("rename walk snapshot: {e}"))?;
        Ok(())
    }

    pub fn load_snapshot(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("open walk snapshot: {e}"))?;
        let mut reader = BufReader::with_capacity(8 * 1024 * 1024, file);
        let mut magic = [0u8; 8];
        reader
            .read_exact(&mut magic)
            .map_err(|e| format!("read walk magic: {e}"))?;
        if &magic != WALK_GRAPH_MAGIC {
            return Err("walk graph magic mismatch".to_string());
        }
        bincode::deserialize_from(reader).map_err(|e| format!("deserialize walk graph: {e}"))
    }

    pub fn load_optional(snapshot_dir: &Path, clean_dir: &Path) -> Option<Self> {
        let candidates = [
            snapshot_dir.join("umstieg_walk_graph.bin"),
            clean_dir.join("umstieg_walk_graph.bin"),
        ];
        for path in candidates {
            if path.exists() {
                if let Ok(graph) = Self::load_snapshot(&path) {
                    return Some(graph);
                }
            }
        }
        None
    }

    #[inline(always)]
    fn edges_of(&self, node: u32) -> &[WalkEdge] {
        let s = self.edge_offsets[node as usize] as usize;
        let e = self.edge_offsets[node as usize + 1] as usize;
        &self.edges[s..e]
    }

    fn snap_candidates(&self, lat: f64, lon: f64) -> Vec<(u32, f64)> {
        let mut hits = self.grid.query_radius(
            lat,
            lon,
            350.0,
            |id| (self.node_lats[id as usize], self.node_lons[id as usize]),
            4,
        );
        if hits.is_empty() {
            hits = self.grid.query_radius(
                lat,
                lon,
                750.0,
                |id| (self.node_lats[id as usize], self.node_lons[id as usize]),
                4,
            );
        }
        if let Some(&(_, closest_m)) = hits.first() {
            let max_m = closest_m + 50.0;
            hits.retain(|&(_, d)| d <= max_m);
        }
        hits
    }

    pub fn route_street(
        &self,
        from_lat: f64,
        from_lon: f64,
        to_lat: f64,
        to_lon: f64,
        max_direct_m: f64,
    ) -> Option<StreetPath> {
        if self.node_lats.is_empty() {
            return None;
        }
        let direct_m = haversine_m(from_lat, from_lon, to_lat, to_lon);
        if direct_m < 12.0 || direct_m > max_direct_m {
            return None;
        }

        let start_snaps = self.snap_candidates(from_lat, from_lon);
        let goal_snaps = self.snap_candidates(to_lat, to_lon);
        if start_snaps.is_empty() || goal_snaps.is_empty() {
            return None;
        }

        let cos_lat = ((from_lat + to_lat) * 0.5).to_radians().cos();

        let mut goal_map: FxHashMap<u32, u32> = FxHashMap::default();
        for &(gn, d_m) in &goal_snaps {
            let snap_cost = (d_m * 25.0).round() as u32;
            goal_map
                .entry(gn)
                .and_modify(|e| {
                    if snap_cost < *e {
                        *e = snap_cost;
                    }
                })
                .or_insert(snap_cost);
        }

        let mut g_scores: FxHashMap<u32, u32> = FxHashMap::default();
        let mut parents: FxHashMap<u32, (u32, u32)> = FxHashMap::default();
        let mut heap: BinaryHeap<HeapItem> = BinaryHeap::with_capacity(512);

        for &(sn, d_m) in &start_snaps {
            let init_g = (d_m * 25.0).round() as u32;
            if g_scores.get(&sn).map_or(true, |&prev| init_g < prev) {
                g_scores.insert(sn, init_g);
                let h = fast_dist_dm(
                    self.node_lats[sn as usize] as f64,
                    self.node_lons[sn as usize] as f64,
                    to_lat,
                    to_lon,
                    cos_lat,
                );
                heap.push(HeapItem {
                    f_score: init_g.saturating_add(h),
                    g_score: init_g,
                    node: sn,
                });
            }
        }

        let mut best_goal: Option<(u32, u32)> = None;
        let max_cost_dm = ((direct_m * 4.5).max(direct_m + 1200.0) * 10.0) as u32;
        let mut pops = 0usize;
        const MAX_POPS: usize = 45_000;

        while let Some(item) = heap.pop() {
            if let Some((best_total, _)) = best_goal {
                if item.f_score >= best_total {
                    break;
                }
            }
            if item.g_score > max_cost_dm {
                break;
            }
            if let Some(&cur_g) = g_scores.get(&item.node) {
                if item.g_score > cur_g {
                    continue;
                }
            }
            pops += 1;
            if pops > MAX_POPS {
                break;
            }

            if let Some(&goal_snap_cost) = goal_map.get(&item.node) {
                let total = item.g_score.saturating_add(goal_snap_cost);
                if best_goal.map_or(true, |(prev, _)| total < prev) {
                    best_goal = Some((total, item.node));
                }
            }

            for (edge_offset, edge) in self.edges_of(item.node).iter().enumerate() {
                let next_g = item.g_score.saturating_add(edge.cost_dm as u32);
                if next_g > max_cost_dm {
                    continue;
                }
                if let Some((best_total, _)) = best_goal {
                    if next_g >= best_total {
                        continue;
                    }
                }
                if g_scores.get(&edge.to).map_or(true, |&prev| next_g < prev) {
                    g_scores.insert(edge.to, next_g);
                    parents.insert(
                        edge.to,
                        (
                            item.node,
                            self.edge_offsets[item.node as usize] + edge_offset as u32,
                        ),
                    );
                    let h = fast_dist_dm(
                        self.node_lats[edge.to as usize] as f64,
                        self.node_lons[edge.to as usize] as f64,
                        to_lat,
                        to_lon,
                        cos_lat,
                    );
                    heap.push(HeapItem {
                        f_score: next_g.saturating_add(h),
                        g_score: next_g,
                        node: edge.to,
                    });
                }
            }
        }

        let (_, goal_node) = best_goal?;

        let mut rev_steps: Vec<(u32, u32)> = Vec::new();
        let mut cur = goal_node;
        while let Some(&(prev, global_edge_idx)) = parents.get(&cur) {
            rev_steps.push((cur, global_edge_idx));
            cur = prev;
        }
        let start_node = cur;
        if rev_steps.is_empty() && start_node == goal_node {
            return None;
        }
        rev_steps.reverse();

        let mut coords: Vec<[f64; 2]> = Vec::with_capacity(rev_steps.len() * 3 + 4);
        let start_pt = [
            self.node_lats[start_node as usize] as f64,
            self.node_lons[start_node as usize] as f64,
        ];
        if haversine_m(from_lat, from_lon, start_pt[0], start_pt[1]) >= 4.0 {
            coords.push([from_lat, from_lon]);
        }
        coords.push(start_pt);

        for (to_node, global_edge_idx) in rev_steps {
            let edge = self.edges[global_edge_idx as usize];
            if edge.geom_ref != NO_GEOM {
                let reversed = (edge.geom_ref & GEOM_REV_BIT) != 0;
                let gid = (edge.geom_ref & !GEOM_REV_BIT) as usize;
                let gs = self.geom_offsets[gid] as usize;
                let ge = self.geom_offsets[gid + 1] as usize;
                if reversed {
                    for idx in (gs..ge).rev() {
                        coords.push([self.geom_lats[idx] as f64, self.geom_lons[idx] as f64]);
                    }
                } else {
                    for idx in gs..ge {
                        coords.push([self.geom_lats[idx] as f64, self.geom_lons[idx] as f64]);
                    }
                }
            }
            coords.push([
                self.node_lats[to_node as usize] as f64,
                self.node_lons[to_node as usize] as f64,
            ]);
        }

        let end_pt = *coords.last().unwrap();
        if haversine_m(end_pt[0], end_pt[1], to_lat, to_lon) >= 4.0 {
            coords.push([to_lat, to_lon]);
        }

        let mut clean: Vec<[f64; 2]> = Vec::with_capacity(coords.len());
        let mut total_m = 0.0f64;
        for pt in coords {
            if let Some(&prev) = clean.last() {
                let seg = haversine_m(prev[0], prev[1], pt[0], pt[1]);
                if seg < 0.5 {
                    continue;
                }
                total_m += seg;
            }
            clean.push(pt);
        }

        if clean.len() < 2 {
            return None;
        }
        if total_m > (direct_m * 4.5).max(direct_m + 1200.0) {
            return None;
        }

        Some(StreetPath {
            geometry: clean,
            distance_m: total_m.round().max(1.0) as u32,
        })
    }

    pub fn enhance_itinerary(&self, itinerary: &mut Itinerary) {
        if self.node_lats.is_empty() || itinerary.legs.is_empty() {
            return;
        }
        let n_legs = itinerary.legs.len();
        let mut changed_any = false;

        for i in 0..n_legs {
            let mode = itinerary.legs[i].mode.as_str();
            let (max_direct_m, is_bike) = match mode {
                "walk" => (5_000.0, false),
                "shared_bike" => (15_000.0, true),
                _ => continue,
            };
            let from_lat = itinerary.legs[i].from.lat;
            let from_lon = itinerary.legs[i].from.lon;
            let to_lat = itinerary.legs[i].to.lat;
            let to_lon = itinerary.legs[i].to.lon;

            let Some(path) = self.route_street(from_lat, from_lon, to_lat, to_lon, max_direct_m)
            else {
                continue;
            };

            let new_dur_s = if is_bike {
                ((path.distance_m as f64) / 4.2).round() as u32 + 60
            } else {
                (((path.distance_m as f64) / 1.25).round() as u32).max(if path.distance_m >= 40 {
                    60
                } else {
                    30
                })
            };

            let next_dep_iso = if i + 1 < n_legs {
                Some(itinerary.legs[i + 1].from.time_iso.clone())
            } else {
                None
            };

            let leg = &mut itinerary.legs[i];
            leg.geometry = path.geometry;
            leg.distance_m = path.distance_m;

            if n_legs == 1 {
                leg.duration_sec = new_dur_s;
                leg.to.time_iso = shift_iso(&leg.from.time_iso, new_dur_s as i64);
            } else if i == 0 {
                leg.duration_sec = new_dur_s;
                leg.from.time_iso = shift_iso(&leg.to.time_iso, -(new_dur_s as i64));
            } else if i + 1 == n_legs {
                leg.duration_sec = new_dur_s;
                leg.to.time_iso = shift_iso(&leg.from.time_iso, new_dur_s as i64);
            } else if let Some(next_iso) = next_dep_iso {
                let avail_s = diff_iso_secs(&leg.from.time_iso, &next_iso)
                    .map(|s| s.max(leg.duration_sec as i64) as u32)
                    .unwrap_or(leg.duration_sec);
                let capped = new_dur_s.min(avail_s);
                leg.duration_sec = capped;
                leg.to.time_iso = shift_iso(&leg.from.time_iso, capped as i64);
            }
            changed_any = true;
        }

        if changed_any {
            let mut walk_m = 0u32;
            let mut walk_s = 0u32;
            for leg in &itinerary.legs {
                if leg.mode == "walk" {
                    walk_m = walk_m.saturating_add(leg.distance_m);
                    walk_s = walk_s.saturating_add(leg.duration_sec);
                }
            }
            itinerary.total_walk_m = walk_m;
            itinerary.total_walk_sec = walk_s;
            if let (Some(first), Some(last)) = (itinerary.legs.first(), itinerary.legs.last()) {
                itinerary.departure_time_iso = first.from.time_iso.clone();
                itinerary.arrival_time_iso = last.to.time_iso.clone();
                if let Some(total_s) =
                    diff_iso_secs(&itinerary.departure_time_iso, &itinerary.arrival_time_iso)
                {
                    if total_s > 0 {
                        itinerary.total_duration_sec = total_s as u32;
                    }
                }
            }
        }
    }
}
