use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

use clap::Parser;
use osmpbf::{Element, ElementReader};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use umstieg_backend::model::{GeoGrid, haversine_m};
use umstieg_backend::transit_shapes::{
    SHAPE_MODE_BUS, SHAPE_MODE_CABLE, SHAPE_MODE_FERRY, SHAPE_MODE_RAIL, SHAPE_MODE_SUBWAY,
    SHAPE_MODE_TRAM, TransitShapeStore, pack_hop_key, shape_mode_group,
};

const GTFS_HOPS_MAGIC: &[u8; 8] = b"UMSGSHP1";

const LAYER_RAIL: usize = 0;
const LAYER_TRAM: usize = 1;
const LAYER_ROAD: usize = 2;
const LAYER_FERRY: usize = 3;

#[derive(Parser, Debug)]
#[command(name = "build_transit_shapes")]
struct Cli {
    #[arg(long)]
    clean_dir: PathBuf,

    #[arg(long)]
    gtfs_hops: Option<PathBuf>,

    #[arg(long = "pbf")]
    pbfs: Vec<PathBuf>,

    #[arg(long)]
    output: PathBuf,
}

#[derive(Clone, Copy)]
struct RawWay {
    layer: u8,
    weight: u8,
    oneway: i8,
    start: usize,
    len: usize,
}

#[derive(Clone, Copy)]
struct LayerEdge {
    to: u32,
    dist_m: u32,
    cost: u32,
}

struct LayerGraph {
    node_lats: Vec<f32>,
    node_lons: Vec<f32>,
    edge_offsets: Vec<u32>,
    edges: Vec<LayerEdge>,
    grid: GeoGrid,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct HeapItem {
    f: u32,
    g: u32,
    node: u32,
}

impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f
            .cmp(&self.f)
            .then_with(|| other.g.cmp(&self.g))
            .then_with(|| self.node.cmp(&other.node))
    }
}

impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            fields.push(std::mem::take(&mut cur));
        } else if c != '\r' && c != '\n' {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

fn load_stations(path: &Path) -> Result<FxHashMap<u32, (f32, f32)>, String> {
    let f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut reader = BufReader::new(f);
    let mut header = String::new();
    reader
        .read_line(&mut header)
        .map_err(|e| format!("read header: {e}"))?;
    let cols = split_csv_line(&header);
    let id_i = cols
        .iter()
        .position(|c| c == "station_id")
        .ok_or("missing station_id")?;
    let lat_i = cols
        .iter()
        .position(|c| c == "lat")
        .ok_or("missing lat")?;
    let lon_i = cols
        .iter()
        .position(|c| c == "lon")
        .ok_or("missing lon")?;

    let mut out = FxHashMap::default();
    let mut line = String::new();
    while reader.read_line(&mut line).map_err(|e| e.to_string())? > 0 {
        let flds = split_csv_line(&line);
        if flds.len() > lon_i.max(lat_i).max(id_i) {
            if let (Ok(id), Ok(lat), Ok(lon)) = (
                flds[id_i].parse::<u32>(),
                flds[lat_i].parse::<f32>(),
                flds[lon_i].parse::<f32>(),
            ) {
                out.insert(id, (lat, lon));
            }
        }
        line.clear();
    }
    Ok(out)
}

fn load_unique_hops(
    path: &Path,
    stations: &FxHashMap<u32, (f32, f32)>,
) -> Result<Vec<(u8, u32, u32)>, String> {
    let f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut reader = BufReader::new(f);
    let mut header = String::new();
    reader
        .read_line(&mut header)
        .map_err(|e| format!("read header: {e}"))?;
    let cols = split_csv_line(&header);
    let mode_i = cols
        .iter()
        .position(|c| c == "mode")
        .ok_or("missing mode")?;
    let st_i = cols
        .iter()
        .position(|c| c == "station_ids")
        .ok_or("missing station_ids")?;

    let mut seen: FxHashSet<u64> = FxHashSet::default();
    let mut hops: Vec<(u8, u32, u32)> = Vec::new();
    let mut line = String::new();
    while reader.read_line(&mut line).map_err(|e| e.to_string())? > 0 {
        let flds = split_csv_line(&line);
        if flds.len() > st_i.max(mode_i) {
            if let Some(mg) = shape_mode_group(flds[mode_i].trim()) {
                let sids: Vec<u32> = flds[st_i]
                    .split(';')
                    .filter_map(|s| s.parse::<u32>().ok())
                    .collect();
                for w in sids.windows(2) {
                    let a = w[0];
                    let b = w[1];
                    if a == b || !stations.contains_key(&a) || !stations.contains_key(&b) {
                        continue;
                    }
                    let k = pack_hop_key(mg, a, b);
                    if seen.insert(k) {
                        hops.push((mg, a, b));
                    }
                }
            }
        }
        line.clear();
    }
    Ok(hops)
}

fn load_gtfs_hops(path: &Path) -> Result<FxHashMap<u64, Vec<(f32, f32)>>, String> {
    let f = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut r = BufReader::new(f);
    let mut magic = [0u8; 8];
    r.read_exact(&mut magic)
        .map_err(|e| format!("read magic: {e}"))?;
    if &magic != GTFS_HOPS_MAGIC {
        return Err("invalid gtfs hops magic".to_string());
    }
    let mut buf4 = [0u8; 4];
    r.read_exact(&mut buf4)
        .map_err(|e| format!("read count: {e}"))?;
    let n = u32::from_le_bytes(buf4) as usize;
    let mut out = FxHashMap::with_capacity_and_hasher(n, Default::default());
    let mut hdr = [0u8; 10];
    let mut pt_buf = [0u8; 8];
    for _ in 0..n {
        r.read_exact(&mut hdr).map_err(|e| e.to_string())?;
        let key = u64::from_le_bytes(hdr[0..8].try_into().unwrap());
        let cnt = u16::from_le_bytes(hdr[8..10].try_into().unwrap()) as usize;
        let mut pts = Vec::with_capacity(cnt);
        for _ in 0..cnt {
            r.read_exact(&mut pt_buf).map_err(|e| e.to_string())?;
            let lat = f32::from_le_bytes(pt_buf[0..4].try_into().unwrap());
            let lon = f32::from_le_bytes(pt_buf[4..8].try_into().unwrap());
            pts.push((lat, lon));
        }
        out.insert(key, pts);
    }
    Ok(out)
}

fn classify_way<'a, I>(tags: I, out: &mut Vec<(u8, u8, i8)>)
where
    I: Iterator<Item = (&'a str, &'a str)>,
{
    let mut railway: Option<&str> = None;
    let mut highway: Option<&str> = None;
    let mut route: Option<&str> = None;
    let mut service: Option<&str> = None;
    let mut access: Option<&str> = None;
    let mut bus: Option<&str> = None;
    let mut psv: Option<&str> = None;
    let mut oneway: Option<&str> = None;
    let mut oneway_bus: Option<&str> = None;
    let mut oneway_psv: Option<&str> = None;
    let mut usage: Option<&str> = None;

    for (k, v) in tags {
        match k {
            "railway" => railway = Some(v),
            "highway" => highway = Some(v),
            "route" => route = Some(v),
            "service" => service = Some(v),
            "access" => access = Some(v),
            "bus" => bus = Some(v),
            "psv" => psv = Some(v),
            "oneway" => oneway = Some(v),
            "oneway:bus" => oneway_bus = Some(v),
            "oneway:psv" => oneway_psv = Some(v),
            "usage" => usage = Some(v),
            _ => {}
        }
    }

    if let Some(rw) = railway {
        let is_siding = matches!(service, Some("yard" | "siding" | "spur" | "crossover"));
        let is_industrial = matches!(usage, Some("industrial" | "military"));
        match rw {
            "rail" => {
                let w = if is_siding {
                    28
                } else if is_industrial {
                    22
                } else {
                    10
                };
                out.push((LAYER_RAIL as u8, w, 0));
                if !is_siding && !is_industrial {
                    out.push((LAYER_TRAM as u8, 25, 0));
                }
            }
            "subway" => {
                let w = if is_siding { 24 } else { 10 };
                out.push((LAYER_RAIL as u8, w, 0));
            }
            "light_rail" => {
                let w = if is_siding { 24 } else { 11 };
                out.push((LAYER_RAIL as u8, w, 0));
                out.push((LAYER_TRAM as u8, 12, 0));
            }
            "narrow_gauge" | "funicular" | "monorail" => {
                let w = if is_siding { 26 } else { 12 };
                out.push((LAYER_RAIL as u8, w, 0));
            }
            "preserved" => {
                out.push((LAYER_RAIL as u8, 18, 0));
            }
            "tram" => {
                let w = if is_siding { 24 } else { 10 };
                out.push((LAYER_TRAM as u8, w, 0));
            }
            _ => {}
        }
    }

    if let Some(hw) = highway {
        let allow_bus = matches!(bus, Some("yes" | "designated" | "official"))
            || matches!(psv, Some("yes" | "designated" | "official"));
        let blocked = matches!(access, Some("no" | "private")) && !allow_bus;
        if !blocked {
            let base: Option<u8> = match hw {
                "motorway" | "motorway_link" => Some(9),
                "trunk" | "trunk_link" | "primary" | "primary_link" | "busway" => Some(10),
                "secondary" | "secondary_link" => Some(11),
                "tertiary" | "tertiary_link" => Some(12),
                "unclassified" | "residential" | "road" | "living_street" => Some(14),
                "service" => {
                    if matches!(
                        service,
                        Some("parking_aisle" | "driveway" | "private" | "emergency_access")
                    ) && !allow_bus
                    {
                        None
                    } else {
                        Some(18)
                    }
                }
                _ => None,
            };
            if let Some(w) = base {
                let mut ow: i8 = match oneway {
                    Some("yes" | "1" | "true") => 1,
                    Some("-1" | "reverse") => -1,
                    _ => {
                        if hw == "motorway" || hw == "motorway_link" {
                            1
                        } else {
                            0
                        }
                    }
                };
                if matches!(oneway_bus, Some("no")) || matches!(oneway_psv, Some("no")) {
                    ow = 0;
                }
                out.push((LAYER_ROAD as u8, w, ow));
            }
        }
    }

    if route == Some("ferry") {
        out.push((LAYER_FERRY as u8, 10, 0));
    }
}

fn perp_dist_m(p: (f32, f32), a: (f32, f32), b: (f32, f32), cos_lat: f64) -> f64 {
    let ax = (a.1 as f64) * 111_320.0 * cos_lat;
    let ay = (a.0 as f64) * 111_132.0;
    let bx = (b.1 as f64) * 111_320.0 * cos_lat;
    let by = (b.0 as f64) * 111_132.0;
    let px = (p.1 as f64) * 111_320.0 * cos_lat;
    let py = (p.0 as f64) * 111_132.0;
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-6 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0);
    (px - (ax + t * dx)).hypot(py - (ay + t * dy))
}

fn simplify_dp(pts: &[(f32, f32)], tol_m: f64) -> Vec<(f32, f32)> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let cos_lat = (pts[0].0 as f64).to_radians().cos();
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((s, e)) = stack.pop() {
        if e <= s + 1 {
            continue;
        }
        let mut max_d = 0.0f64;
        let mut max_i = s;
        let a = pts[s];
        let b = pts[e];
        for i in (s + 1)..e {
            let d = perp_dist_m(pts[i], a, b, cos_lat);
            if d > max_d {
                max_d = d;
                max_i = i;
            }
        }
        if max_d > tol_m {
            keep[max_i] = true;
            stack.push((s, max_i));
            stack.push((max_i, e));
        }
    }
    pts.iter()
        .enumerate()
        .filter_map(|(i, &p)| if keep[i] { Some(p) } else { None })
        .collect()
}

fn build_layer_graph(
    ways: &[RawWay],
    way_refs: &[i64],
    node_coords: &FxHashMap<i64, (f32, f32)>,
    layer: u8,
) -> Option<LayerGraph> {
    let mut osm_to_local: FxHashMap<i64, u32> = FxHashMap::default();
    let mut node_lats: Vec<f32> = Vec::new();
    let mut node_lons: Vec<f32> = Vec::new();
    let mut raw_edges: Vec<(u32, u32, u32, u32)> = Vec::new();

    for w in ways {
        if w.layer != layer || w.len < 2 {
            continue;
        }
        let slice = &way_refs[w.start..w.start + w.len];
        let mut prev_local: Option<(u32, f32, f32)> = None;
        for &nid in slice {
            let Some(&(lat, lon)) = node_coords.get(&nid) else {
                prev_local = None;
                continue;
            };
            let local = *osm_to_local.entry(nid).or_insert_with(|| {
                let id = node_lats.len() as u32;
                node_lats.push(lat);
                node_lons.push(lon);
                id
            });
            if let Some((pl, plat, plon)) = prev_local {
                if pl != local {
                    let dist_m = haversine_m(plat as f64, plon as f64, lat as f64, lon as f64)
                        .round()
                        .max(1.0) as u32;
                    let cost = dist_m.saturating_mul(w.weight as u32);
                    if w.oneway >= 0 {
                        raw_edges.push((pl, local, dist_m, cost));
                    }
                    if w.oneway <= 0 {
                        raw_edges.push((local, pl, dist_m, cost));
                    }
                }
            }
            prev_local = Some((local, lat, lon));
        }
    }

    if node_lats.is_empty() || raw_edges.is_empty() {
        return None;
    }

    let n = node_lats.len();
    let mut deg = vec![0u32; n];
    for &(u, _, _, _) in &raw_edges {
        deg[u as usize] += 1;
    }
    let mut edge_offsets = vec![0u32; n + 1];
    for i in 0..n {
        edge_offsets[i + 1] = edge_offsets[i] + deg[i];
    }
    let mut edges = vec![
        LayerEdge {
            to: 0,
            dist_m: 0,
            cost: 0,
        };
        raw_edges.len()
    ];
    let mut cursor = edge_offsets[..n].to_vec();
    for (u, v, dist_m, cost) in raw_edges {
        let pos = cursor[u as usize] as usize;
        cursor[u as usize] += 1;
        edges[pos] = LayerEdge {
            to: v,
            dist_m,
            cost,
        };
    }

    let cell_deg = if layer == LAYER_ROAD as u8 {
        0.004
    } else {
        0.008
    };
    let grid = GeoGrid::build(
        node_lats.len(),
        |i| (node_lats[i], node_lons[i]),
        cell_deg,
    );
    Some(LayerGraph {
        node_lats,
        node_lons,
        edge_offsets,
        edges,
        grid,
    })
}

impl LayerGraph {
    fn nearest_nodes(&self, lat: f64, lon: f64, max_radius_m: f64, limit: usize) -> Vec<(u32, f64)> {
        self.grid.query_radius(
            lat,
            lon,
            max_radius_m,
            |id| (self.node_lats[id as usize], self.node_lons[id as usize]),
            limit,
        )
    }

    fn route_hop(
        &self,
        a: (f32, f32),
        b: (f32, f32),
        snap_radius_m: f64,
        snap_k: usize,
        max_expansions: usize,
        max_detour_ratio: f64,
        max_detour_add_m: f64,
    ) -> Option<Vec<(f32, f32)>> {
        let starts = self.nearest_nodes(a.0 as f64, a.1 as f64, snap_radius_m, snap_k);
        if starts.is_empty() {
            return None;
        }
        let goals = self.nearest_nodes(b.0 as f64, b.1 as f64, snap_radius_m, snap_k);
        if goals.is_empty() {
            return None;
        }

        let direct_m = haversine_m(a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64);
        let max_dist_m = (direct_m * max_detour_ratio).max(direct_m + max_detour_add_m);
        let max_cost = (max_dist_m * 18.0) as u32;
        let cos_lat = ((a.0 + b.0) as f64 * 0.5).to_radians().cos();

        let mut goal_set: FxHashMap<u32, u32> = FxHashMap::default();
        for &(gid, gd) in &goals {
            goal_set.insert(gid, (gd * 14.0).round() as u32);
        }

        let mut heap: BinaryHeap<HeapItem> = BinaryHeap::new();
        let mut g_map: FxHashMap<u32, u32> = FxHashMap::default();
        let mut dist_map: FxHashMap<u32, u32> = FxHashMap::default();
        let mut parent: FxHashMap<u32, u32> = FxHashMap::default();

        for &(sid, sd) in &starts {
            let init_g = (sd * 14.0).round() as u32;
            let h = fast_dist_m(
                self.node_lats[sid as usize] as f64,
                self.node_lons[sid as usize] as f64,
                b.0 as f64,
                b.1 as f64,
                cos_lat,
            )
            .saturating_mul(9);
            g_map.insert(sid, init_g);
            dist_map.insert(sid, sd.round() as u32);
            heap.push(HeapItem {
                f: init_g.saturating_add(h),
                g: init_g,
                node: sid,
            });
        }

        let mut best_goal: Option<(u32, u32)> = None;
        let mut expansions = 0usize;

        while let Some(cur) = heap.pop() {
            if let Some((_, bg)) = best_goal {
                if cur.f >= bg {
                    break;
                }
            }
            if cur.g > *g_map.get(&cur.node).unwrap_or(&u32::MAX) {
                continue;
            }
            if let Some(&goal_pen) = goal_set.get(&cur.node) {
                let total = cur.g.saturating_add(goal_pen);
                if best_goal.map(|(_, bg)| total < bg).unwrap_or(true) {
                    best_goal = Some((cur.node, total));
                }
            }
            expansions += 1;
            if expansions > max_expansions {
                break;
            }

            let cur_dist = *dist_map.get(&cur.node).unwrap_or(&0);
            let s = self.edge_offsets[cur.node as usize] as usize;
            let e = self.edge_offsets[cur.node as usize + 1] as usize;
            for edge in &self.edges[s..e] {
                let ng = cur.g.saturating_add(edge.cost);
                if ng > max_cost {
                    continue;
                }
                let nd = cur_dist.saturating_add(edge.dist_m);
                if (nd as f64) > max_dist_m {
                    continue;
                }
                if ng < *g_map.get(&edge.to).unwrap_or(&u32::MAX) {
                    g_map.insert(edge.to, ng);
                    dist_map.insert(edge.to, nd);
                    parent.insert(edge.to, cur.node);
                    let h = fast_dist_m(
                        self.node_lats[edge.to as usize] as f64,
                        self.node_lons[edge.to as usize] as f64,
                        b.0 as f64,
                        b.1 as f64,
                        cos_lat,
                    )
                    .saturating_mul(9);
                    let f = ng.saturating_add(h);
                    if best_goal.map(|(_, bg)| f < bg).unwrap_or(true) {
                        heap.push(HeapItem {
                            f,
                            g: ng,
                            node: edge.to,
                        });
                    }
                }
            }
        }

        let (end_node, _) = best_goal?;
        let mut chain = Vec::new();
        let mut cur = end_node;
        chain.push(cur);
        while let Some(&prev) = parent.get(&cur) {
            cur = prev;
            chain.push(cur);
            if chain.len() > 25_000 {
                return None;
            }
        }
        chain.reverse();

        let mut pts = Vec::with_capacity(chain.len() + 2);
        pts.push(a);
        for nid in chain {
            pts.push((self.node_lats[nid as usize], self.node_lons[nid as usize]));
        }
        pts.push(b);
        Some(pts)
    }
}

#[inline(always)]
fn fast_dist_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64, cos_lat: f64) -> u32 {
    let dy = (lat2 - lat1) * 111_132.0;
    let dx = (lon2 - lon1) * 111_320.0 * cos_lat;
    dy.hypot(dx).round() as u32
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let t0 = Instant::now();

    let stations = load_stations(&cli.clean_dir.join("stations.csv"))?;
    let all_hops = load_unique_hops(&cli.clean_dir.join("line_patterns.csv"), &stations)?;
    let mut final_hops: FxHashMap<u64, Vec<(f32, f32)>> = if let Some(ref gp) = cli.gtfs_hops {
        if gp.exists() {
            load_gtfs_hops(gp)?
        } else {
            FxHashMap::default()
        }
    } else {
        FxHashMap::default()
    };
    let gtfs_count = final_hops.len();
    println!(
        "[Shapes] Loaded {} stations, {} unique hops, {} GTFS shapes",
        stations.len(),
        all_hops.len(),
        gtfs_count
    );

    let mut uncovered: Vec<(u8, u32, u32)> = Vec::new();
    let mut seen_undir: FxHashSet<u64> = FxHashSet::default();
    for &(mg, a, b) in &all_hops {
        if mg == SHAPE_MODE_CABLE {
            continue;
        }
        let fwd = pack_hop_key(mg, a, b);
        if final_hops.contains_key(&fwd) {
            continue;
        }
        if mg != SHAPE_MODE_BUS {
            let rev = pack_hop_key(mg, b, a);
            if final_hops.contains_key(&rev) {
                continue;
            }
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            let uk = pack_hop_key(mg, lo, hi);
            if !seen_undir.insert(uk) {
                continue;
            }
            uncovered.push((mg, lo, hi));
        } else {
            uncovered.push((mg, a, b));
        }
    }
    println!(
        "[Shapes] {} uncovered hops eligible for OSM track/road routing",
        uncovered.len()
    );

    let mut osm_added_by_mode = [0usize; 6];

    for pbf_path in &cli.pbfs {
        if uncovered.is_empty() || !pbf_path.exists() {
            continue;
        }
        let tp = Instant::now();
        let mut active_cells: FxHashSet<(i32, i32)> = FxHashSet::default();
        for &(_, a, b) in &uncovered {
            let pa = stations[&a];
            let pb = stations[&b];
            let r0 = ((pa.0.min(pb.0) - 0.15) / 0.25).floor() as i32;
            let r1 = ((pa.0.max(pb.0) + 0.15) / 0.25).floor() as i32;
            let c0 = ((pa.1.min(pb.1) - 0.15) / 0.25).floor() as i32;
            let c1 = ((pa.1.max(pb.1) + 0.15) / 0.25).floor() as i32;
            for r in r0..=r1 {
                for c in c0..=c1 {
                    active_cells.insert((r, c));
                }
            }
        }

        let mut node_coords: FxHashMap<i64, (f32, f32)> = FxHashMap::default();
        let mut ways: Vec<RawWay> = Vec::new();
        let mut way_refs: Vec<i64> = Vec::new();
        let mut min_lat = f32::INFINITY;
        let mut max_lat = f32::NEG_INFINITY;
        let mut min_lon = f32::INFINITY;
        let mut max_lon = f32::NEG_INFINITY;
        let mut cls_buf: Vec<(u8, u8, i8)> = Vec::with_capacity(4);
        let mut tmp_refs: Vec<i64> = Vec::with_capacity(64);

        let reader = ElementReader::from_path(pbf_path)?;
        reader.for_each(|el| match el {
            Element::DenseNode(n) => {
                let lat = n.lat() as f32;
                let lon = n.lon() as f32;
                let cell = ((lat / 0.25).floor() as i32, (lon / 0.25).floor() as i32);
                if active_cells.contains(&cell) {
                    node_coords.insert(n.id, (lat, lon));
                    if lat < min_lat {
                        min_lat = lat;
                    }
                    if lat > max_lat {
                        max_lat = lat;
                    }
                    if lon < min_lon {
                        min_lon = lon;
                    }
                    if lon > max_lon {
                        max_lon = lon;
                    }
                }
            }
            Element::Node(n) => {
                let lat = n.lat() as f32;
                let lon = n.lon() as f32;
                let cell = ((lat / 0.25).floor() as i32, (lon / 0.25).floor() as i32);
                if active_cells.contains(&cell) {
                    node_coords.insert(n.id(), (lat, lon));
                    if lat < min_lat {
                        min_lat = lat;
                    }
                    if lat > max_lat {
                        max_lat = lat;
                    }
                    if lon < min_lon {
                        min_lon = lon;
                    }
                    if lon > max_lon {
                        max_lon = lon;
                    }
                }
            }
            Element::Way(way) => {
                if node_coords.is_empty() {
                    return;
                }
                cls_buf.clear();
                classify_way(way.tags(), &mut cls_buf);
                if cls_buf.is_empty() {
                    return;
                }
                tmp_refs.clear();
                let mut hits = 0usize;
                for nid in way.refs() {
                    tmp_refs.push(nid);
                    if node_coords.contains_key(&nid) {
                        hits += 1;
                    }
                }
                if hits < 2 {
                    return;
                }
                let start = way_refs.len();
                way_refs.extend_from_slice(&tmp_refs);
                let count = tmp_refs.len();
                for &(layer, weight, oneway) in &cls_buf {
                    ways.push(RawWay {
                        layer,
                        weight,
                        oneway,
                        start,
                        len: count,
                    });
                }
            }
            _ => {}
        })?;

        if node_coords.is_empty() || ways.is_empty() {
            println!(
                "[Shapes] {} skipped (0 overlapping ways, {:.1}s)",
                pbf_path.file_name().unwrap_or_default().to_string_lossy(),
                tp.elapsed().as_secs_f64()
            );
            continue;
        }

        let in_bbox: Vec<(usize, u8, u32, u32)> = uncovered
            .iter()
            .enumerate()
            .filter_map(|(idx, &(mg, a, b))| {
                let pa = stations[&a];
                let pb = stations[&b];
                if pa.0 >= min_lat - 0.05
                    && pa.0 <= max_lat + 0.05
                    && pa.1 >= min_lon - 0.05
                    && pa.1 <= max_lon + 0.05
                    && pb.0 >= min_lat - 0.05
                    && pb.0 <= max_lat + 0.05
                    && pb.1 >= min_lon - 0.05
                    && pb.1 <= max_lon + 0.05
                {
                    Some((idx, mg, a, b))
                } else {
                    None
                }
            })
            .collect();

        if in_bbox.is_empty() {
            println!(
                "[Shapes] {} skipped (0 uncovered hops in bbox, {:.1}s)",
                pbf_path.file_name().unwrap_or_default().to_string_lossy(),
                tp.elapsed().as_secs_f64()
            );
            continue;
        }

        let need_rail = in_bbox
            .iter()
            .any(|&(_, mg, _, _)| mg == SHAPE_MODE_RAIL || mg == SHAPE_MODE_SUBWAY);
        let need_tram = in_bbox.iter().any(|&(_, mg, _, _)| mg == SHAPE_MODE_TRAM);
        let need_road = in_bbox
            .iter()
            .any(|&(_, mg, _, _)| mg == SHAPE_MODE_BUS || mg == SHAPE_MODE_TRAM);
        let need_ferry = in_bbox.iter().any(|&(_, mg, _, _)| mg == SHAPE_MODE_FERRY);

        let g_rail = if need_rail {
            build_layer_graph(&ways, &way_refs, &node_coords, LAYER_RAIL as u8)
        } else {
            None
        };
        let g_tram = if need_tram {
            build_layer_graph(&ways, &way_refs, &node_coords, LAYER_TRAM as u8)
        } else {
            None
        };
        let g_road = if need_road {
            build_layer_graph(&ways, &way_refs, &node_coords, LAYER_ROAD as u8)
        } else {
            None
        };
        let g_ferry = if need_ferry {
            build_layer_graph(&ways, &way_refs, &node_coords, LAYER_FERRY as u8)
        } else {
            None
        };

        drop(ways);
        drop(way_refs);
        drop(node_coords);

        let routed: Vec<(usize, u8, u64, Vec<(f32, f32)>)> = in_bbox
            .par_iter()
            .filter_map(|&(idx, mg, a, b)| {
                let pa = stations[&a];
                let pb = stations[&b];
                let (raw_pts, tol) = match mg {
                    SHAPE_MODE_RAIL | SHAPE_MODE_SUBWAY => {
                        let g = g_rail.as_ref()?;
                        let pts = g.route_hop(pa, pb, 500.0, 6, 80_000, 2.8, 3000.0)?;
                        (pts, 12.0)
                    }
                    SHAPE_MODE_TRAM => {
                        let pts = g_tram
                            .as_ref()
                            .and_then(|g| g.route_hop(pa, pb, 250.0, 6, 25_000, 2.6, 1500.0))
                            .or_else(|| {
                                g_road.as_ref().and_then(|g| {
                                    g.route_hop(pa, pb, 200.0, 4, 20_000, 2.5, 1200.0)
                                })
                            })?;
                        (pts, 8.0)
                    }
                    SHAPE_MODE_BUS => {
                        let g = g_road.as_ref()?;
                        let direct_m = haversine_m(pa.0 as f64, pa.1 as f64, pb.0 as f64, pb.1 as f64);
                        let bus_exp = if direct_m > 8000.0 {
                            200_000
                        } else if direct_m > 3000.0 {
                            90_000
                        } else {
                            35_000
                        };
                        let pts = g.route_hop(pa, pb, 300.0, 6, bus_exp, 2.8, 2500.0)?;
                        (pts, if direct_m > 5000.0 { 12.0 } else { 8.0 })
                    }
                    SHAPE_MODE_FERRY => {
                        let g = g_ferry.as_ref()?;
                        let pts = g.route_hop(pa, pb, 650.0, 4, 15_000, 3.0, 4000.0)?;
                        (pts, 15.0)
                    }
                    _ => return None,
                };
                let simp = simplify_dp(&raw_pts, tol);
                if simp.len() <= 2 {
                    return None;
                }
                let interior = simp[1..simp.len() - 1].to_vec();
                Some((idx, mg, pack_hop_key(mg, a, b), interior))
            })
            .collect();

        let mut solved_idxs: FxHashSet<usize> = FxHashSet::default();
        let added = routed.len();
        for (idx, mg, key, interior) in routed {
            solved_idxs.insert(idx);
            if !final_hops.contains_key(&key) {
                final_hops.insert(key, interior);
                if (mg as usize) < osm_added_by_mode.len() {
                    osm_added_by_mode[mg as usize] += 1;
                }
            }
        }

        let mut next_uncovered = Vec::with_capacity(uncovered.len().saturating_sub(added));
        for (i, item) in uncovered.into_iter().enumerate() {
            if !solved_idxs.contains(&i) {
                next_uncovered.push(item);
            }
        }
        uncovered = next_uncovered;

        println!(
            "[Shapes] {} routed +{}/{} hops in {:.1}s (remaining uncovered: {})",
            pbf_path.file_name().unwrap_or_default().to_string_lossy(),
            added,
            in_bbox.len(),
            tp.elapsed().as_secs_f64(),
            uncovered.len()
        );
    }

    let hops_vec: Vec<(u64, Vec<(f32, f32)>)> = final_hops.into_iter().collect();
    let store = TransitShapeStore::from_hops(hops_vec);
    store.save(&cli.output)?;

    let size_mb = std::fs::metadata(&cli.output)?.len() as f64 / (1024.0 * 1024.0);
    println!(
        "[Shapes] Saved {} ({:.2} MB): {} hops ({} GTFS, OSM rail={} sub={} tram={} bus={} ferry={}), {} points in {:.1}s",
        cli.output.display(),
        size_mb,
        store.hop_count(),
        gtfs_count,
        osm_added_by_mode[0],
        osm_added_by_mode[1],
        osm_added_by_mode[2],
        osm_added_by_mode[3],
        osm_added_by_mode[4],
        store.lats.len(),
        t0.elapsed().as_secs_f64()
    );

    Ok(())
}
