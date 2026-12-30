use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;

use memmap2::Mmap;
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use crate::model::{
    Agency, FootpathEdge, GeoGrid, LinePattern, PlaceRecord, RouteInfo, ServiceBitset,
    SharedBikeStation, Station, StationPatternRef, StopTimePair, TransitNetwork, TripMeta,
    fold_text, mode_default_color, parse_mode,
};
use crate::regions::RegionRegistry;

const SNAPSHOT_MAGIC: &[u8; 8] = b"UMSTIEG5";

fn split_csv_line<'a>(line: &'a str, fields: &mut Vec<String>) {
    fields.clear();
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i <= n {
        if i == n {
            fields.push(String::new());
            break;
        }
        if bytes[i] == b'"' {
            i += 1;
            let mut val = String::new();
            while i < n {
                if bytes[i] == b'"' {
                    if i + 1 < n && bytes[i + 1] == b'"' {
                        val.push('"');
                        i += 2;
                    } else {
                        i += 1;
                        break;
                    }
                } else {
                    let start = i;
                    while i < n && bytes[i] != b'"' {
                        i += 1;
                    }
                    val.push_str(&line[start..i]);
                }
            }
            fields.push(val);
            if i < n && bytes[i] == b',' {
                i += 1;
                if i == n {
                    fields.push(String::new());
                    break;
                }
            } else {
                break;
            }
        } else {
            let start = i;
            while i < n && bytes[i] != b',' {
                i += 1;
            }
            fields.push(line[start..i].to_string());
            if i < n && bytes[i] == b',' {
                i += 1;
                if i == n {
                    fields.push(String::new());
                    break;
                }
            } else {
                break;
            }
        }
    }
}

#[inline(always)]
fn parse_u32_fast(bytes: &[u8], pos: &mut usize) -> u32 {
    let n = bytes.len();
    let mut val = 0u32;
    while *pos < n {
        let b = bytes[*pos];
        if b.is_ascii_digit() {
            val = val.wrapping_mul(10).wrapping_add((b - b'0') as u32);
            *pos += 1;
        } else {
            break;
        }
    }
    if *pos < n && bytes[*pos] == b',' {
        *pos += 1;
    }
    val
}

#[inline(always)]
fn skip_csv_field(bytes: &[u8], pos: &mut usize) {
    let n = bytes.len();
    while *pos < n {
        let b = bytes[*pos];
        *pos += 1;
        if b == b',' || b == b'\n' {
            break;
        }
    }
}

#[inline(always)]
fn skip_to_eol(bytes: &[u8], pos: &mut usize) {
    let n = bytes.len();
    while *pos < n {
        let b = bytes[*pos];
        *pos += 1;
        if b == b'\n' {
            break;
        }
    }
}

pub fn load_or_build_network(
    clean_dir: &Path,
    snapshot_path: Option<&Path>,
) -> Result<TransitNetwork, String> {
    if let Some(snap) = snapshot_path {
        if snap.exists() {
            if let Ok(net) = load_snapshot(snap) {
                return Ok(net);
            }
        }
    }
    let net = load_from_clean_csv(clean_dir)?;
    if let Some(snap) = snapshot_path {
        let _ = save_snapshot(&net, snap);
    }
    Ok(net)
}

pub fn load_snapshot(path: &Path) -> Result<TransitNetwork, String> {
    let file = File::open(path).map_err(|e| format!("open snapshot: {e}"))?;
    let mut reader = BufReader::with_capacity(8 * 1024 * 1024, file);
    let mut magic = [0u8; 8];
    reader
        .read_exact(&mut magic)
        .map_err(|e| format!("read snapshot magic: {e}"))?;
    if &magic != SNAPSHOT_MAGIC {
        return Err("snapshot magic mismatch".to_string());
    }
    bincode::deserialize_from(reader).map_err(|e| format!("deserialize snapshot: {e}"))
}

pub fn save_snapshot(net: &TransitNetwork, path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir snapshot parent: {e}"))?;
    }
    let tmp = path.with_extension("bin.tmp");
    let file = File::create(&tmp).map_err(|e| format!("create snapshot: {e}"))?;
    let mut writer = BufWriter::with_capacity(8 * 1024 * 1024, file);
    writer
        .write_all(SNAPSHOT_MAGIC)
        .map_err(|e| format!("write magic: {e}"))?;
    bincode::serialize_into(&mut writer, net).map_err(|e| format!("serialize snapshot: {e}"))?;
    writer.flush().map_err(|e| format!("flush snapshot: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("rename snapshot: {e}"))?;
    Ok(())
}

pub fn load_from_clean_csv(clean_dir: &Path) -> Result<TransitNetwork, String> {
    let epoch_start_date = load_epoch_start_date(clean_dir)?;
    let mut stations = load_stations(clean_dir)?;
    let (platforms, stop_platform_idx) = load_stop_platforms(clean_dir)?;
    let agencies = load_agencies(clean_dir)?;
    let routes = load_routes(clean_dir)?;
    let services = load_services(clean_dir)?;
    let (mut patterns, pattern_stations) = load_line_patterns(clean_dir)?;

    let (headsigns, trip_pattern_id, trip_meta_raw, pattern_trip_counts) =
        load_trips(clean_dir, patterns.len())?;

    let num_trips = trip_pattern_id.len();
    let mut total_times: usize = 0;
    let mut total_trips_assigned: u32 = 0;
    for (pid, p) in patterns.iter_mut().enumerate() {
        let tc = pattern_trip_counts[pid];
        p.trips_start = total_trips_assigned;
        p.trips_len = tc;
        p.times_start = total_times as u32;
        total_trips_assigned += tc;
        total_times += tc as usize * p.stops_len as usize;
    }

    let mut pattern_trips = vec![
        TripMeta {
            trip_id: 0,
            service_id: 0,
            first_dep_s: 0,
            headsign_idx: 0,
        };
        total_trips_assigned as usize
    ];
    let mut trip_local_slot = vec![0u32; num_trips];
    let mut pattern_cursor = vec![0u32; patterns.len()];

    for (tid, meta) in trip_meta_raw.into_iter().enumerate() {
        let pid = trip_pattern_id[tid] as usize;
        if pid >= patterns.len() {
            continue;
        }
        let local = pattern_cursor[pid];
        pattern_cursor[pid] = local + 1;
        trip_local_slot[tid] = local;
        let global_idx = patterns[pid].trips_start as usize + local as usize;
        pattern_trips[global_idx] = meta;
    }

    let mut pattern_times = vec![StopTimePair::default(); total_times];
    let mut pattern_platforms = vec![0u16; total_times];

    load_stop_times_mmap(
        clean_dir,
        &patterns,
        &trip_pattern_id,
        &trip_local_slot,
        &stop_platform_idx,
        &mut pattern_trips,
        &mut pattern_times,
        &mut pattern_platforms,
    )?;

    sort_pattern_trips_parallel(&patterns, &mut pattern_trips, &mut pattern_times, &mut pattern_platforms);

    let regions = RegionRegistry::load_from_dirs(clean_dir, clean_dir);
    let mut station_trip_counts = vec![0u32; stations.len()];
    let mut sp_lists: Vec<Vec<StationPatternRef>> = vec![Vec::new(); stations.len()];
    for (pid, p) in patterns.iter().enumerate() {
        if p.trips_len == 0 || p.stops_len < 2 {
            continue;
        }
        let agency_tz = routes
            .get(p.route_id as usize)
            .and_then(|r| agencies.get(r.agency_id as usize))
            .map(|a| a.timezone.as_str())
            .unwrap_or("");
        let s = p.stops_start as usize;
        let stops = &pattern_stations[s..s + p.stops_len as usize];
        let weight = p.trips_len.max(1);
        for (pos, &st_id) in stops.iter().enumerate() {
            if (st_id as usize) < stations.len() {
                let st = &mut stations[st_id as usize];
                if st.timezone.is_empty() && !agency_tz.is_empty() {
                    st.timezone = agency_tz.to_string();
                }
                station_trip_counts[st_id as usize] =
                    station_trip_counts[st_id as usize].saturating_add(weight);
                sp_lists[st_id as usize].push(StationPatternRef {
                    pattern_id: pid as u32,
                    stop_pos: pos as u16,
                });
            }
        }
    }

    for (st_id, st) in stations.iter_mut().enumerate() {
        if st.region_id.is_empty() {
            if let Some(rid) = regions.region_id_for_coords(st.lat as f64, st.lon as f64) {
                st.region_id = rid.to_string();
            }
        }
        if st.timezone.is_empty() {
            if let Some(tz) = regions.timezone_for_coords(st.lat as f64, st.lon as f64) {
                st.timezone = tz.to_string();
            } else {
                st.timezone = "UTC".to_string();
            }
        }
        let trips_w = station_trip_counts[st_id];
        let rail_bonus = if (st.modes_mask & 0x3f) != 0 {
            4
        } else if (st.modes_mask & (1 << 6)) != 0 {
            3
        } else {
            1
        };
        st.rank = (trips_w / 10).saturating_mul(rail_bonus);
    }

    let mut station_patterns_offsets = Vec::with_capacity(stations.len() + 1);
    let mut station_patterns = Vec::new();
    station_patterns_offsets.push(0u32);
    for list in &mut sp_lists {
        list.sort_unstable_by_key(|r| (r.pattern_id, r.stop_pos));
        station_patterns.extend_from_slice(list);
        station_patterns_offsets.push(station_patterns.len() as u32);
    }

    let (footpaths_offsets, footpaths) = load_footpaths(clean_dir, stations.len())?;

    let station_grid = GeoGrid::build(
        stations.len(),
        |i| (stations[i].lat, stations[i].lon),
        0.015,
    );

    let shared_bikes = load_shared_bikes(clean_dir, &stations, &station_grid)?;
    let bike_grid = GeoGrid::build(
        shared_bikes.len(),
        |i| (shared_bikes[i].lat, shared_bikes[i].lon),
        0.015,
    );
    let places = load_places(clean_dir, &regions)?;

    let mut rank_order: Vec<u32> = (0..stations.len() as u32).collect();
    rank_order.sort_unstable_by(|&a, &b| {
        stations[b as usize]
            .rank
            .cmp(&stations[a as usize].rank)
            .then_with(|| a.cmp(&b))
    });

    Ok(TransitNetwork {
        epoch_start_date,
        stations,
        agencies,
        routes,
        services,
        headsigns,
        platforms,
        patterns,
        pattern_stations,
        pattern_trips,
        pattern_times,
        pattern_platforms,
        station_patterns_offsets,
        station_patterns,
        footpaths_offsets,
        footpaths,
        shared_bikes,
        places,
        station_grid,
        bike_grid,
        rank_order,
    })
}

fn load_epoch_start_date(clean_dir: &Path) -> Result<String, String> {
    let path = clean_dir.join("manifest.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("read manifest.json: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("parse manifest.json: {e}"))?;
    Ok(v["calendar_horizon"]["epoch_start"]
        .as_str()
        .unwrap_or("2026-12-13")
        .to_string())
}

fn load_stations(clean_dir: &Path) -> Result<Vec<Station>, String> {
    let file = File::open(clean_dir.join("stations.csv")).map_err(|e| format!("open stations: {e}"))?;
    let reader = BufReader::with_capacity(1 << 20, file);
    let mut stations = Vec::with_capacity(40_000);
    let mut fields = Vec::with_capacity(12);
    let mut region_col: Option<usize> = None;
    let mut tz_col: Option<usize> = None;
    let mut transfer_col: usize = 7;
    let mut modes_col: usize = 8;

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read stations: {e}"))?;
        if line.is_empty() {
            continue;
        }
        let trimmed = line.trim_end_matches('\r');
        split_csv_line(trimmed, &mut fields);
        if idx == 0 {
            for (ci, col) in fields.iter().enumerate() {
                match col.trim() {
                    "region_id" => region_col = Some(ci),
                    "timezone" => tz_col = Some(ci),
                    "default_min_transfer_s" => transfer_col = ci,
                    "modes_mask" => modes_col = ci,
                    _ => {}
                }
            }
            continue;
        }
        if fields.len() <= modes_col.max(3) {
            continue;
        }
        let id: u32 = fields[0].parse().unwrap_or(stations.len() as u32);
        let name = fields[1].clone();
        let name_folded = fold_text(&name);
        let lat: f32 = fields[2].parse().unwrap_or(0.0);
        let lon: f32 = fields[3].parse().unwrap_or(0.0);
        let region_id = region_col
            .and_then(|c| fields.get(c))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let timezone = tz_col
            .and_then(|c| fields.get(c))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let default_min_transfer_s: u16 = fields
            .get(transfer_col)
            .and_then(|s| s.parse().ok())
            .unwrap_or(180);
        let modes_mask: u16 = fields
            .get(modes_col)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        if stations.len() <= id as usize {
            stations.resize_with(id as usize + 1, || Station {
                id: 0,
                name: String::new(),
                name_folded: String::new(),
                lat: 0.0,
                lon: 0.0,
                default_min_transfer_s: 180,
                modes_mask: 0,
                region_id: String::new(),
                timezone: String::new(),
                rank: 0,
            });
        }
        stations[id as usize] = Station {
            id,
            name,
            name_folded,
            lat,
            lon,
            default_min_transfer_s,
            modes_mask,
            region_id,
            timezone,
            rank: 0,
        };
    }
    Ok(stations)
}

fn load_stop_platforms(clean_dir: &Path) -> Result<(Vec<String>, Vec<u16>), String> {
    let file = File::open(clean_dir.join("stops.csv")).map_err(|e| format!("open stops: {e}"))?;
    let reader = BufReader::with_capacity(1 << 20, file);
    let mut platforms = vec![String::new()];
    let mut intern: HashMap<String, u16> = HashMap::new();
    let mut stop_platform_idx = Vec::with_capacity(120_000);
    let mut fields = Vec::with_capacity(10);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read stops: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        let trimmed = line.trim_end_matches('\r');
        split_csv_line(trimmed, &mut fields);
        if fields.len() < 6 {
            continue;
        }
        let stop_id: usize = fields[0].parse().unwrap_or(stop_platform_idx.len());
        if stop_platform_idx.len() <= stop_id {
            stop_platform_idx.resize(stop_id + 1, 0);
        }
        let raw_pl = fields[5].trim();
        if !raw_pl.is_empty() {
            let pidx = if let Some(&existing) = intern.get(raw_pl) {
                existing
            } else if platforms.len() < u16::MAX as usize {
                let next = platforms.len() as u16;
                platforms.push(raw_pl.to_string());
                intern.insert(raw_pl.to_string(), next);
                next
            } else {
                0
            };
            stop_platform_idx[stop_id] = pidx;
        }
    }
    Ok((platforms, stop_platform_idx))
}

fn load_agencies(clean_dir: &Path) -> Result<Vec<Agency>, String> {
    let file = File::open(clean_dir.join("agencies.csv")).map_err(|e| format!("open agencies: {e}"))?;
    let reader = BufReader::new(file);
    let mut agencies = Vec::with_capacity(1200);
    let mut fields = Vec::with_capacity(8);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read agencies: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        split_csv_line(line.trim_end_matches('\r'), &mut fields);
        if fields.len() < 4 {
            continue;
        }
        let id: u32 = fields[0].parse().unwrap_or(agencies.len() as u32);
        let tz = fields
            .get(4)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if agencies.len() <= id as usize {
            agencies.resize_with(id as usize + 1, || Agency {
                id: 0,
                name: String::new(),
                timezone: String::new(),
            });
        }
        agencies[id as usize] = Agency {
            id,
            name: fields[3].clone(),
            timezone: tz,
        };
    }
    Ok(agencies)
}

fn load_routes(clean_dir: &Path) -> Result<Vec<RouteInfo>, String> {
    let file = File::open(clean_dir.join("routes.csv")).map_err(|e| format!("open routes: {e}"))?;
    let reader = BufReader::with_capacity(1 << 20, file);
    let mut routes = Vec::with_capacity(16_000);
    let mut fields = Vec::with_capacity(12);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read routes: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        split_csv_line(line.trim_end_matches('\r'), &mut fields);
        if fields.len() < 9 {
            continue;
        }
        let id: u32 = fields[0].parse().unwrap_or(routes.len() as u32);
        let agency_id: u32 = fields[1].parse().unwrap_or(0);
        let short_name = if !fields[4].is_empty() {
            fields[4].clone()
        } else {
            fields[5].clone()
        };
        let mode = parse_mode(&fields[6]);
        let color_raw = fields[8].trim();
        let color = if color_raw.len() == 6 && color_raw.chars().all(|c| c.is_ascii_hexdigit()) {
            format!("#{color_raw}")
        } else {
            mode_default_color(mode).to_string()
        };

        if routes.len() <= id as usize {
            routes.resize_with(id as usize + 1, || RouteInfo {
                id: 0,
                agency_id: 0,
                short_name: String::new(),
                mode: 13,
                color: "#475569".to_string(),
            });
        }
        routes[id as usize] = RouteInfo {
            id,
            agency_id,
            short_name,
            mode,
            color,
        };
    }
    Ok(routes)
}

fn load_services(clean_dir: &Path) -> Result<Vec<ServiceBitset>, String> {
    let file = File::open(clean_dir.join("services.csv")).map_err(|e| format!("open services: {e}"))?;
    let reader = BufReader::with_capacity(1 << 20, file);
    let mut services = Vec::with_capacity(45_000);
    let mut fields = Vec::with_capacity(8);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read services: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        split_csv_line(line.trim_end_matches('\r'), &mut fields);
        if fields.len() < 5 {
            continue;
        }
        let id: usize = fields[0].parse().unwrap_or(services.len());
        if services.len() <= id {
            services.resize(id + 1, ServiceBitset::default());
        }
        services[id] = ServiceBitset::from_hex(fields[4].trim());
    }
    Ok(services)
}

fn load_line_patterns(clean_dir: &Path) -> Result<(Vec<LinePattern>, Vec<u32>), String> {
    let file =
        File::open(clean_dir.join("line_patterns.csv")).map_err(|e| format!("open line_patterns: {e}"))?;
    let reader = BufReader::with_capacity(2 << 20, file);
    let mut patterns = Vec::with_capacity(32_000);
    let mut pattern_stations = Vec::with_capacity(450_000);
    let mut fields = Vec::with_capacity(10);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read line_patterns: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        split_csv_line(line.trim_end_matches('\r'), &mut fields);
        if fields.len() < 6 {
            continue;
        }
        let pid: usize = fields[0].parse().unwrap_or(patterns.len());
        let route_id: u32 = fields[1].parse().unwrap_or(0);
        let mode = parse_mode(&fields[3]);
        let stops_start = pattern_stations.len() as u32;
        let mut count = 0u16;
        for part in fields[5].split(';') {
            if let Ok(st_id) = part.parse::<u32>() {
                pattern_stations.push(st_id);
                count += 1;
            }
        }
        if patterns.len() <= pid {
            patterns.resize(
                pid + 1,
                LinePattern {
                    route_id: 0,
                    mode: 13,
                    stops_start: 0,
                    stops_len: 0,
                    trips_start: 0,
                    trips_len: 0,
                    times_start: 0,
                },
            );
        }
        patterns[pid] = LinePattern {
            route_id,
            mode,
            stops_start,
            stops_len: count,
            trips_start: 0,
            trips_len: 0,
            times_start: 0,
        };
    }
    Ok((patterns, pattern_stations))
}

fn load_trips(
    clean_dir: &Path,
    num_patterns: usize,
) -> Result<(Vec<String>, Vec<u32>, Vec<TripMeta>, Vec<u32>), String> {
    let file = File::open(clean_dir.join("trips.csv")).map_err(|e| format!("open trips: {e}"))?;
    let reader = BufReader::with_capacity(4 << 20, file);
    let mut headsigns = vec![String::new()];
    let mut hs_intern: FxHashMap<String, u32> = FxHashMap::default();
    let mut trip_pattern_id = Vec::with_capacity(1_300_000);
    let mut trip_meta = Vec::with_capacity(1_300_000);
    let mut pattern_trip_counts = vec![0u32; num_patterns];
    let mut fields = Vec::with_capacity(14);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read trips: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        split_csv_line(line.trim_end_matches('\r'), &mut fields);
        if fields.len() < 6 {
            continue;
        }
        let tid: usize = fields[0].parse().unwrap_or(trip_meta.len());
        let pid: u32 = fields[2].parse().unwrap_or(u32::MAX);
        let sid: u32 = fields[3].parse().unwrap_or(0);
        let hs = fields[5].trim();
        let hs_idx = if hs.is_empty() {
            0
        } else if let Some(&existing) = hs_intern.get(hs) {
            existing
        } else {
            let next = headsigns.len() as u32;
            headsigns.push(hs.to_string());
            hs_intern.insert(hs.to_string(), next);
            next
        };

        if trip_pattern_id.len() <= tid {
            trip_pattern_id.resize(tid + 1, u32::MAX);
            trip_meta.resize(
                tid + 1,
                TripMeta {
                    trip_id: 0,
                    service_id: 0,
                    first_dep_s: 0,
                    headsign_idx: 0,
                },
            );
        }
        trip_pattern_id[tid] = pid;
        trip_meta[tid] = TripMeta {
            trip_id: tid as u32,
            service_id: sid,
            first_dep_s: 0,
            headsign_idx: hs_idx,
        };
        if (pid as usize) < num_patterns {
            pattern_trip_counts[pid as usize] += 1;
        }
    }
    Ok((headsigns, trip_pattern_id, trip_meta, pattern_trip_counts))
}

#[allow(clippy::too_many_arguments)]
fn load_stop_times_mmap(
    clean_dir: &Path,
    patterns: &[LinePattern],
    trip_pattern_id: &[u32],
    trip_local_slot: &[u32],
    stop_platform_idx: &[u16],
    pattern_trips: &mut [TripMeta],
    pattern_times: &mut [StopTimePair],
    pattern_platforms: &mut [u16],
) -> Result<(), String> {
    let file =
        File::open(clean_dir.join("stop_times.csv")).map_err(|e| format!("open stop_times: {e}"))?;
    let mmap = unsafe { Mmap::map(&file).map_err(|e| format!("mmap stop_times: {e}"))? };
    let bytes = &mmap[..];
    let n = bytes.len();
    let mut pos = 0usize;
    skip_to_eol(bytes, &mut pos);

    let mut cur_tid = u32::MAX;
    let mut seq_idx = 0usize;
    let mut cur_base = 0usize;
    let mut cur_stops_len = 0usize;

    while pos < n {
        let b = bytes[pos];
        if b == b'\r' || b == b'\n' {
            pos += 1;
            continue;
        }
        let tid = parse_u32_fast(bytes, &mut pos);
        skip_csv_field(bytes, &mut pos);
        skip_csv_field(bytes, &mut pos);
        let stop_id = parse_u32_fast(bytes, &mut pos) as usize;
        let arr_s = parse_u32_fast(bytes, &mut pos);
        let dep_s = parse_u32_fast(bytes, &mut pos);
        skip_to_eol(bytes, &mut pos);

        if tid != cur_tid {
            cur_tid = tid;
            seq_idx = 0;
            if (tid as usize) < trip_pattern_id.len() {
                let pid = trip_pattern_id[tid as usize] as usize;
                if pid < patterns.len() {
                    let p = &patterns[pid];
                    let local = trip_local_slot[tid as usize] as usize;
                    cur_stops_len = p.stops_len as usize;
                    cur_base = p.times_start as usize + local * cur_stops_len;
                    pattern_trips[p.trips_start as usize + local].first_dep_s = dep_s;
                } else {
                    cur_stops_len = 0;
                }
            } else {
                cur_stops_len = 0;
            }
        }

        if seq_idx < cur_stops_len {
            let slot = cur_base + seq_idx;
            pattern_times[slot] = StopTimePair { arr_s, dep_s };
            if stop_id < stop_platform_idx.len() {
                pattern_platforms[slot] = stop_platform_idx[stop_id];
            }
            seq_idx += 1;
        }
    }
    Ok(())
}

fn sort_pattern_trips_parallel(
    patterns: &[LinePattern],
    pattern_trips: &mut [TripMeta],
    pattern_times: &mut [StopTimePair],
    pattern_platforms: &mut [u16],
) {
    let sorted_results: Vec<(usize, Vec<TripMeta>, Vec<StopTimePair>, Vec<u16>)> = patterns
        .par_iter()
        .enumerate()
        .filter_map(|(pid, p)| {
            let n_trips = p.trips_len as usize;
            let k = p.stops_len as usize;
            if n_trips <= 1 || k == 0 {
                return None;
            }
            let ts = p.trips_start as usize;
            let trips_slice = &pattern_trips[ts..ts + n_trips];
            let mut already_sorted = true;
            for i in 1..n_trips {
                if trips_slice[i].first_dep_s < trips_slice[i - 1].first_dep_s {
                    already_sorted = false;
                    break;
                }
            }
            if already_sorted {
                return None;
            }
            let mut order: Vec<usize> = (0..n_trips).collect();
            order.sort_unstable_by_key(|&i| (trips_slice[i].first_dep_s, trips_slice[i].trip_id));

            let mut new_trips = Vec::with_capacity(n_trips);
            let mut new_times = Vec::with_capacity(n_trips * k);
            let mut new_plats = Vec::with_capacity(n_trips * k);
            let base = p.times_start as usize;
            for &old_i in &order {
                new_trips.push(trips_slice[old_i]);
                let src_s = base + old_i * k;
                new_times.extend_from_slice(&pattern_times[src_s..src_s + k]);
                new_plats.extend_from_slice(&pattern_platforms[src_s..src_s + k]);
            }
            Some((pid, new_trips, new_times, new_plats))
        })
        .collect();

    for (pid, new_trips, new_times, new_plats) in sorted_results {
        let p = &patterns[pid];
        let ts = p.trips_start as usize;
        let base = p.times_start as usize;
        pattern_trips[ts..ts + new_trips.len()].copy_from_slice(&new_trips);
        pattern_times[base..base + new_times.len()].copy_from_slice(&new_times);
        pattern_platforms[base..base + new_plats.len()].copy_from_slice(&new_plats);
    }
}

fn load_footpaths(
    clean_dir: &Path,
    num_stations: usize,
) -> Result<(Vec<u32>, Vec<FootpathEdge>), String> {
    let file = File::open(clean_dir.join("station_footpaths.csv"))
        .map_err(|e| format!("open station_footpaths: {e}"))?;
    let reader = BufReader::with_capacity(1 << 20, file);
    let mut adj: Vec<Vec<FootpathEdge>> = vec![Vec::new(); num_stations];
    let mut fields = Vec::with_capacity(8);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read footpaths: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        split_csv_line(line.trim_end_matches('\r'), &mut fields);
        if fields.len() < 4 {
            continue;
        }
        let from: usize = fields[0].parse().unwrap_or(usize::MAX);
        let to: u32 = fields[1].parse().unwrap_or(u32::MAX);
        let walk_s: u16 = fields[2].parse().unwrap_or(180);
        let dist_m: u16 = fields[3].parse().unwrap_or(150);
        if from < num_stations && (to as usize) < num_stations && from != to as usize {
            adj[from].push(FootpathEdge {
                to_station: to,
                walk_s,
                dist_m,
            });
        }
    }

    let mut offsets = Vec::with_capacity(num_stations + 1);
    let mut edges = Vec::with_capacity(110_000);
    offsets.push(0u32);
    for list in &mut adj {
        list.sort_unstable_by_key(|e| (e.walk_s, e.to_station));
        edges.extend_from_slice(list);
        offsets.push(edges.len() as u32);
    }
    Ok((offsets, edges))
}

fn load_shared_bikes(
    clean_dir: &Path,
    stations: &[Station],
    station_grid: &GeoGrid,
) -> Result<Vec<SharedBikeStation>, String> {
    let path = clean_dir.join("shared_mobility_stations.csv");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = File::open(path).map_err(|e| format!("open shared_mobility_stations: {e}"))?;
    let reader = BufReader::with_capacity(1 << 20, file);
    let mut out = Vec::with_capacity(14_000);
    let mut fields = Vec::with_capacity(16);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read shared_mobility: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        split_csv_line(line.trim_end_matches('\r'), &mut fields);
        if fields.len() < 10 {
            continue;
        }
        let is_renting = fields[9] == "1";
        if !is_renting {
            continue;
        }
        let lat: f32 = fields[4].parse().unwrap_or(0.0);
        let lon: f32 = fields[5].parse().unwrap_or(0.0);
        if !(-90.0..=90.0).contains(&lat)
            || !(-180.0..=180.0).contains(&lon)
            || (lat == 0.0 && lon == 0.0)
        {
            continue;
        }
        let vehicles_available: u16 = fields[7].parse().unwrap_or(1);
        let nearest = station_grid.query_radius(
            lat as f64,
            lon as f64,
            600.0,
            |id| (stations[id as usize].lat, stations[id as usize].lon),
            1,
        );
        if let Some((nearest_station_id, dist_m)) = nearest.first().copied() {
            let walk_to_station_s = ((dist_m / 1.25).round() as u16).max(30);
            out.push(SharedBikeStation {
                name: fields[3].clone(),
                provider: fields[1].clone(),
                lat,
                lon,
                vehicles_available,
                nearest_station_id,
                walk_to_station_s,
            });
        }
    }
    Ok(out)
}

fn load_places(clean_dir: &Path, regions: &RegionRegistry) -> Result<Vec<PlaceRecord>, String> {
    let path = clean_dir.join("places.csv");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let region_hints: HashMap<String, String> = regions
        .regions
        .iter()
        .map(|r| {
            (
                r.id.clone(),
                format!("{} {} {}", r.name, r.country_code, r.id),
            )
        })
        .collect();
    let file = File::open(path).map_err(|e| format!("open places: {e}"))?;
    let reader = BufReader::with_capacity(2 << 20, file);
    let mut out = Vec::with_capacity(320_000);
    let mut fields = Vec::with_capacity(10);

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| format!("read places: {e}"))?;
        if idx == 0 || line.is_empty() {
            continue;
        }
        split_csv_line(line.trim_end_matches('\r'), &mut fields);
        if fields.len() < 8 {
            continue;
        }
        let id: u32 = fields[0].parse().unwrap_or(out.len() as u32);
        let name = fields[1].trim().to_string();
        if name.is_empty() {
            continue;
        }
        let category = fields[2].trim().to_string();
        let locality = fields[3].trim().to_string();
        let region = fields[4].trim().to_string();
        let lat: f32 = fields[5].parse().unwrap_or(0.0);
        let lon: f32 = fields[6].parse().unwrap_or(0.0);
        if !(-90.0..=90.0).contains(&lat)
            || !(-180.0..=180.0).contains(&lon)
            || (lat == 0.0 && lon == 0.0)
        {
            continue;
        }
        let importance: u16 = fields[7].parse().unwrap_or(50);
        let name_folded = fold_text(&name);
        if name_folded.is_empty() {
            continue;
        }
        let region_hint = region_hints
            .get(&region)
            .map(|s| s.as_str())
            .unwrap_or(region.as_str());
        let locality_folded = fold_text(&format!("{locality} {region_hint}"));
        out.push(PlaceRecord {
            id,
            name,
            name_folded,
            category,
            locality,
            locality_folded,
            region,
            lat,
            lon,
            importance,
        });
    }
    out.sort_unstable_by(|a, b| b.importance.cmp(&a.importance).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

