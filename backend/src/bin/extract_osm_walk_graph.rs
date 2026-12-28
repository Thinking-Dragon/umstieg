use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use osmpbf::{Element, ElementReader};
use rustc_hash::{FxHashMap, FxHashSet};

use umstieg_backend::model::haversine_m;
use umstieg_backend::walk_graph::{NO_GEOM, WalkChunk, WalkGraph};

#[derive(Parser, Debug)]
#[command(name = "extract_osm_walk_graph")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    Extract {
        #[arg(long)]
        input: PathBuf,

        #[arg(long)]
        output: PathBuf,

        #[arg(long, allow_hyphen_values = true)]
        min_lat: f64,

        #[arg(long, allow_hyphen_values = true)]
        max_lat: f64,

        #[arg(long, allow_hyphen_values = true)]
        min_lon: f64,

        #[arg(long, allow_hyphen_values = true)]
        max_lon: f64,
    },
    Merge {
        #[arg(long, required = true, num_args = 1..)]
        inputs: Vec<PathBuf>,

        #[arg(long)]
        output: PathBuf,
    },
}

fn pedestrian_weight<'a, I>(tags: I) -> Option<u16>
where
    I: Iterator<Item = (&'a str, &'a str)>,
{
    let mut highway: Option<&str> = None;
    let mut foot: Option<&str> = None;
    let mut access: Option<&str> = None;
    let mut service: Option<&str> = None;
    let mut sidewalk: Option<&str> = None;
    let mut area = false;
    let mut indoor = false;

    for (k, v) in tags {
        match k {
            "highway" => highway = Some(v),
            "foot" => foot = Some(v),
            "access" => access = Some(v),
            "service" => service = Some(v),
            "sidewalk" | "sidewalk:both" | "sidewalk:left" | "sidewalk:right" => {
                if v != "no" && v != "none" && v != "separate" {
                    sidewalk = Some(v);
                }
            }
            "area" if v == "yes" => area = true,
            "indoor" if v == "yes" => indoor = true,
            _ => {}
        }
    }

    if indoor {
        return None;
    }

    let hw = highway?;

    if matches!(foot, Some("no" | "private" | "use_sidepath")) {
        return None;
    }
    if matches!(access, Some("no" | "private"))
        && !matches!(foot, Some("yes" | "designated" | "permissive"))
    {
        return None;
    }

    let base: u16 = match hw {
        "footway" | "pedestrian" | "living_street" => 10,
        "path" | "steps" | "residential" | "unclassified" | "road" => 11,
        "cycleway" => {
            if matches!(foot, Some("yes" | "designated" | "permissive")) {
                10
            } else {
                11
            }
        }
        "service" => {
            if matches!(service, Some("driveway" | "parking_aisle" | "emergency_access")) {
                13
            } else {
                11
            }
        }
        "tertiary" | "tertiary_link" | "secondary" | "secondary_link" | "track" => 12,
        "primary" | "primary_link" => {
            if sidewalk.is_some() || matches!(foot, Some("yes" | "designated" | "permissive")) {
                12
            } else {
                13
            }
        }
        "trunk" | "trunk_link" => {
            if sidewalk.is_some() || matches!(foot, Some("yes" | "designated" | "permissive")) {
                13
            } else {
                return None;
            }
        }
        "bridleway" => {
            if matches!(foot, Some("yes" | "designated" | "permissive")) {
                11
            } else {
                return None;
            }
        }
        _ => return None,
    };

    if area && hw != "pedestrian" && hw != "footway" {
        return None;
    }

    Some(base)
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
    let proj_x = ax + t * dx;
    let proj_y = ay + t * dy;
    (px - proj_x).hypot(py - proj_y)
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
        .filter_map(|(i, &pt)| if keep[i] { Some(pt) } else { None })
        .collect()
}

fn extract_region_chunk(
    input: &PathBuf,
    min_lat: f64,
    max_lat: f64,
    min_lon: f64,
    max_lon: f64,
) -> Result<WalkChunk, Box<dyn std::error::Error>> {
    let reader1 = ElementReader::from_path(input)?;
    let ways: Vec<(u16, Vec<i64>)> = reader1.par_map_reduce(
        |el| {
            let mut local = Vec::new();
            if let Element::Way(w) = el {
                if let Some(weight) = pedestrian_weight(w.tags()) {
                    let refs: Vec<i64> = w.refs().collect();
                    if refs.len() >= 2 {
                        local.push((weight, refs));
                    }
                }
            }
            local
        },
        Vec::new,
        |mut a, mut b| {
            a.append(&mut b);
            a
        },
    )?;

    let mut needed: FxHashSet<i64> = FxHashSet::default();
    for (_, refs) in &ways {
        for &nid in refs {
            needed.insert(nid);
        }
    }

    let reader2 = ElementReader::from_path(input)?;
    let node_coords: FxHashMap<i64, (f32, f32)> = reader2.par_map_reduce(
        |el| {
            let mut local = FxHashMap::default();
            match el {
                Element::Node(n) => {
                    let id = n.id();
                    if needed.contains(&id) {
                        let lat = n.lat();
                        let lon = n.lon();
                        if lat >= min_lat && lat <= max_lat && lon >= min_lon && lon <= max_lon {
                            local.insert(id, (lat as f32, lon as f32));
                        }
                    }
                }
                Element::DenseNode(n) => {
                    let id = n.id();
                    if needed.contains(&id) {
                        let lat = n.lat();
                        let lon = n.lon();
                        if lat >= min_lat && lat <= max_lat && lon >= min_lon && lon <= max_lon {
                            local.insert(id, (lat as f32, lon as f32));
                        }
                    }
                }
                _ => {}
            }
            local
        },
        FxHashMap::default,
        |mut a, b| {
            a.extend(b);
            a
        },
    )?;

    drop(needed);

    let mut chains: Vec<(u16, Vec<i64>)> = Vec::with_capacity(ways.len());
    let mut degree: FxHashMap<i64, u8> = FxHashMap::default();

    for (weight, refs) in ways {
        let mut cur: Vec<i64> = Vec::new();
        for nid in refs {
            if node_coords.contains_key(&nid) {
                cur.push(nid);
            } else {
                if cur.len() >= 2 {
                    for (idx, &cn) in cur.iter().enumerate() {
                        let inc = if idx == 0 || idx + 1 == cur.len() { 1 } else { 2 };
                        let d = degree.entry(cn).or_insert(0);
                        *d = d.saturating_add(inc);
                    }
                    chains.push((weight, std::mem::take(&mut cur)));
                } else {
                    cur.clear();
                }
            }
        }
        if cur.len() >= 2 {
            for (idx, &cn) in cur.iter().enumerate() {
                let inc = if idx == 0 || idx + 1 == cur.len() { 1 } else { 2 };
                let d = degree.entry(cn).or_insert(0);
                *d = d.saturating_add(inc);
            }
            chains.push((weight, cur));
        }
    }

    let mut osm_to_local: FxHashMap<i64, u32> = FxHashMap::default();
    let mut node_lats: Vec<f32> = Vec::new();
    let mut node_lons: Vec<f32> = Vec::new();

    let mut edge_u: Vec<u32> = Vec::new();
    let mut edge_v: Vec<u32> = Vec::new();
    let mut edge_dist_dm: Vec<u16> = Vec::new();
    let mut edge_cost_dm: Vec<u16> = Vec::new();
    let mut edge_geom_id: Vec<u32> = Vec::new();
    let mut geom_offsets: Vec<u32> = vec![0u32];
    let mut geom_lats: Vec<f32> = Vec::new();
    let mut geom_lons: Vec<f32> = Vec::new();

    let get_or_insert = |nid: i64,
                             node_coords: &FxHashMap<i64, (f32, f32)>,
                             osm_to_local: &mut FxHashMap<i64, u32>,
                             node_lats: &mut Vec<f32>,
                             node_lons: &mut Vec<f32>|
     -> u32 {
        if let Some(&id) = osm_to_local.get(&nid) {
            return id;
        }
        let id = node_lats.len() as u32;
        let (lat, lon) = node_coords[&nid];
        node_lats.push(lat);
        node_lons.push(lon);
        osm_to_local.insert(nid, id);
        id
    };

    for (weight, chain) in chains {
        let mut seg_start_nid = chain[0];
        let mut seg_pts: Vec<(f32, f32)> = vec![node_coords[&seg_start_nid]];
        let mut seg_dist_m = 0.0f64;

        for i in 1..chain.len() {
            let nid = chain[i];
            let pt = node_coords[&nid];
            let prev = *seg_pts.last().unwrap();
            seg_dist_m += haversine_m(prev.0 as f64, prev.1 as f64, pt.0 as f64, pt.1 as f64);
            seg_pts.push(pt);

            let is_end = i + 1 == chain.len();
            let is_junction = degree.get(&nid).copied().unwrap_or(0) != 2;
            let force_split = seg_dist_m >= 80.0 || seg_pts.len() >= 120;

            if is_end || is_junction || force_split {
                if seg_start_nid != nid {
                    let u = get_or_insert(
                        seg_start_nid,
                        &node_coords,
                        &mut osm_to_local,
                        &mut node_lats,
                        &mut node_lons,
                    );
                    let v = get_or_insert(
                        nid,
                        &node_coords,
                        &mut osm_to_local,
                        &mut node_lats,
                        &mut node_lons,
                    );
                    if u != v {
                        let dist_dm = (seg_dist_m * 10.0).round().clamp(1.0, 65_535.0) as u16;
                        let cost_dm = ((dist_dm as u32 * weight as u32) / 10).min(65_535) as u16;

                        let simplified = simplify_dp(&seg_pts, 1.5);
                        let gid = if simplified.len() > 2 {
                            let id = (geom_offsets.len() - 1) as u32;
                            for &(slat, slon) in &simplified[1..simplified.len() - 1] {
                                geom_lats.push(slat);
                                geom_lons.push(slon);
                            }
                            geom_offsets.push(geom_lats.len() as u32);
                            id
                        } else {
                            NO_GEOM
                        };

                        edge_u.push(u);
                        edge_v.push(v);
                        edge_dist_dm.push(dist_dm);
                        edge_cost_dm.push(cost_dm);
                        edge_geom_id.push(gid);
                    }
                }
                seg_start_nid = nid;
                seg_pts.clear();
                seg_pts.push(pt);
                seg_dist_m = 0.0;
            }
        }
    }

    Ok(WalkChunk {
        node_lats,
        node_lons,
        edge_u,
        edge_v,
        edge_dist_dm,
        edge_cost_dm,
        edge_geom_id,
        geom_offsets,
        geom_lats,
        geom_lons,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Extract {
            input,
            output,
            min_lat,
            max_lat,
            min_lon,
            max_lon,
        } => {
            let chunk = extract_region_chunk(&input, min_lat, max_lat, min_lon, max_lon)?;
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let file = File::create(&output)?;
            let mut writer = BufWriter::with_capacity(8 * 1024 * 1024, file);
            bincode::serialize_into(&mut writer, &chunk)?;
            writer.flush()?;
            println!(
                "Extracted walk chunk: nodes={} undir_edges={} shape_pts={} -> {}",
                chunk.node_lats.len(),
                chunk.edge_u.len(),
                chunk.geom_lats.len(),
                output.display()
            );
        }
        Commands::Merge { inputs, output } => {
            let mut chunks = Vec::with_capacity(inputs.len());
            for path in inputs {
                let file = File::open(&path)?;
                let reader = BufReader::with_capacity(8 * 1024 * 1024, file);
                let chunk: WalkChunk = bincode::deserialize_from(reader)?;
                chunks.push(chunk);
            }
            let graph = WalkGraph::from_chunks(chunks);
            graph.save_snapshot(&output)?;
            println!(
                "Merged walk graph: nodes={} dir_edges={} shape_pts={} -> {}",
                graph.node_lats.len(),
                graph.edges.len(),
                graph.geom_lats.len(),
                output.display()
            );
        }
    }
    Ok(())
}
