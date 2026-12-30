use std::cell::RefCell;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Offset, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::model::{
    Itinerary, RouteEndpoint, RouteQueryRequest, RouteStopPoint, TransferSegment, TransitNetwork,
    TripLeg, haversine_m, mode_api_slug, mode_default_color, mode_display_label,
};

const TP_SNAPSHOT_MAGIC: &[u8; 8] = b"UMSTTP04";
const INF_TIME: u32 = u32::MAX / 2;
const NO_NODE: u32 = u32::MAX;
const MAX_HUB_PARENTS: usize = 3;
const MAX_ACCESS_HUBS: usize = 6;
const MAX_ROUNDS: usize = 4;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct HubLink {
    pub hub_idx: u16,
    pub via_station: u32,
    pub approx_duration_s: u32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct HubParents {
    pub nodes: [u32; MAX_HUB_PARENTS],
}

impl HubParents {
    #[inline(always)]
    fn empty() -> Self {
        Self {
            nodes: [NO_NODE; MAX_HUB_PARENTS],
        }
    }

    #[inline(always)]
    fn push(&mut self, node: u32) {
        for slot in &mut self.nodes {
            if *slot == node {
                return;
            }
            if *slot == NO_NODE {
                *slot = node;
                return;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferPatternIndex {
    pub num_hubs: usize,
    pub hub_stations: Vec<u32>,
    pub station_to_hub: Vec<u16>,
    pub hub_parents: Vec<HubParents>,
    pub access_hubs_offsets: Vec<u32>,
    pub access_hubs: Vec<HubLink>,
    pub egress_hubs_offsets: Vec<u32>,
    pub egress_hubs: Vec<HubLink>,
    pub reference_day_idx: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct DirectConnection {
    pub pattern_id: u32,
    pub trip_local: u32,
    pub from_pos: u16,
    pub to_pos: u16,
    pub dep_s: u32,
    pub arr_s: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RealtimeTripDelay {
    pub delay_s: i32,
    pub canceled: bool,
}

#[derive(Debug, Clone, Copy)]
enum LegChoice {
    None,
    AccessWalk {
        dist_m: u32,
        walk_s: u32,
    },
    AccessBike {
        bike_idx: u32,
        bike_s: u32,
        dist_m: u32,
    },
    Footpath {
        from_q: u16,
        walk_s: u32,
        dist_m: u32,
    },
    Transit {
        from_q: u16,
        conn: DirectConnection,
    },
}

struct QueryScratch {
    station_to_q: Vec<u16>,
    touched_stations: Vec<u32>,
    q_stations: Vec<u32>,
    q_edges: Vec<Vec<u16>>,
    q_count: usize,
    arr: Vec<[u32; MAX_ROUNDS + 1]>,
    choice: Vec<[LegChoice; MAX_ROUNDS + 1]>,
    improved_cur: Vec<u16>,
    improved_next: Vec<u16>,
    in_next: Vec<u8>,
    local_reach_mark: Vec<u32>,
    local_reach_epoch: u32,
    is_dest_q: Vec<u8>,
}

impl QueryScratch {
    fn new(num_stations: usize) -> Self {
        Self {
            station_to_q: vec![u16::MAX; num_stations],
            touched_stations: Vec::with_capacity(128),
            q_stations: Vec::with_capacity(128),
            q_edges: Vec::with_capacity(128),
            q_count: 0,
            arr: Vec::with_capacity(128),
            choice: Vec::with_capacity(128),
            improved_cur: Vec::with_capacity(128),
            improved_next: Vec::with_capacity(128),
            in_next: Vec::with_capacity(128),
            local_reach_mark: vec![0u32; num_stations],
            local_reach_epoch: 1,
            is_dest_q: Vec::with_capacity(128),
        }
    }

    #[inline(always)]
    fn reset(&mut self, num_stations: usize) {
        if self.station_to_q.len() != num_stations {
            self.station_to_q.resize(num_stations, u16::MAX);
            self.local_reach_mark.resize(num_stations, 0);
        }
        for &st in &self.touched_stations {
            self.station_to_q[st as usize] = u16::MAX;
        }
        self.touched_stations.clear();
        self.q_stations.clear();
        for i in 0..self.q_count {
            self.q_edges[i].clear();
        }
        self.q_count = 0;
        self.arr.clear();
        self.choice.clear();
        self.improved_cur.clear();
        self.improved_next.clear();
        self.in_next.clear();
        self.is_dest_q.clear();
        self.local_reach_epoch = self.local_reach_epoch.wrapping_add(1);
        if self.local_reach_epoch == 0 {
            self.local_reach_mark.fill(0);
            self.local_reach_epoch = 1;
        }
    }

    #[inline(always)]
    fn intern_station(&mut self, station_id: u32) -> u16 {
        let existing = self.station_to_q[station_id as usize];
        if existing != u16::MAX {
            return existing;
        }
        let q = self.q_count as u16;
        self.q_count += 1;
        self.station_to_q[station_id as usize] = q;
        self.touched_stations.push(station_id);
        self.q_stations.push(station_id);
        if self.q_edges.len() < self.q_count {
            self.q_edges.push(Vec::with_capacity(8));
        }
        self.arr.push([INF_TIME; MAX_ROUNDS + 1]);
        self.choice.push([LegChoice::None; MAX_ROUNDS + 1]);
        self.in_next.push(0);
        self.is_dest_q.push(0);
        q
    }

    #[inline(always)]
    fn add_edge(&mut self, u: u16, v: u16) {
        if u == v {
            return;
        }
        let adj = &mut self.q_edges[u as usize];
        if !adj.contains(&v) {
            adj.push(v);
        }
    }
}

thread_local! {
    static QUERY_SCRATCH: RefCell<QueryScratch> = RefCell::new(QueryScratch::new(0));
}

#[inline(always)]
fn scan_pattern_direct(
    net: &TransitNetwork,
    pat_id: u32,
    pos_u: usize,
    pos_v: usize,
    min_dep_s: u32,
    day_idx: usize,
    has_rt: bool,
    rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    best_arr: &mut u32,
    best: &mut Option<DirectConnection>,
) {
    let pattern = &net.patterns[pat_id as usize];
    let n_trips = pattern.trips_len as usize;
    if n_trips == 0 {
        return;
    }
    let stops_len = pattern.stops_len as usize;
    let trips = net.pattern_trips_slice(pat_id);
    let times_base = pattern.times_start as usize;

    let mut lo = 0usize;
    let mut hi = n_trips;
    while lo < hi {
        let mid = (lo + hi) >> 1;
        if net.pattern_times[times_base + mid * stops_len + pos_u].dep_s < min_dep_s {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }

    let start_t = lo.saturating_sub(2);
    let mut found_valid = 0usize;
    for t_local in start_t..n_trips {
        let row_base = times_base + t_local * stops_len;
        let raw_dep = net.pattern_times[row_base + pos_u].dep_s;
        if !has_rt {
            if raw_dep < min_dep_s {
                continue;
            }
            if raw_dep >= *best_arr {
                break;
            }
            let tm = &trips[t_local];
            if !net.services[tm.service_id as usize].is_active(day_idx) {
                continue;
            }
            let arr_s = net.pattern_times[row_base + pos_v].arr_s;
            if arr_s >= raw_dep && arr_s < *best_arr {
                *best_arr = arr_s;
                *best = Some(DirectConnection {
                    pattern_id: pat_id,
                    trip_local: t_local as u32,
                    from_pos: pos_u as u16,
                    to_pos: pos_v as u16,
                    dep_s: raw_dep,
                    arr_s,
                });
            }
            found_valid += 1;
            if found_valid >= 1 {
                break;
            }
        } else {
            let tm = &trips[t_local];
            if !net.services[tm.service_id as usize].is_active(day_idx) {
                continue;
            }
            let mut dep_s = raw_dep;
            let mut arr_s = net.pattern_times[row_base + pos_v].arr_s;
            if let Some(rt) = rt_delays.get(&tm.trip_id) {
                if rt.canceled {
                    continue;
                }
                dep_s = (dep_s as i64 + rt.delay_s as i64).max(0) as u32;
                arr_s = (arr_s as i64 + rt.delay_s as i64).max(0) as u32;
            }
            if dep_s < min_dep_s {
                continue;
            }
            if dep_s >= *best_arr {
                break;
            }
            if arr_s >= dep_s && arr_s < *best_arr {
                *best_arr = arr_s;
                *best = Some(DirectConnection {
                    pattern_id: pat_id,
                    trip_local: t_local as u32,
                    from_pos: pos_u as u16,
                    to_pos: pos_v as u16,
                    dep_s,
                    arr_s,
                });
            }
            found_valid += 1;
            if found_valid >= 2 {
                break;
            }
        }
    }
}

#[inline(always)]
pub fn earliest_direct_connection_bounded(
    net: &TransitNetwork,
    from_station: u32,
    to_station: u32,
    min_dep_s: u32,
    upper_arr_bound: u32,
    day_idx: usize,
    rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
) -> Option<DirectConnection> {
    if min_dep_s >= upper_arr_bound {
        return None;
    }
    let sp_u = net.station_patterns_slice(from_station);
    let sp_v = net.station_patterns_slice(to_station);
    if sp_u.is_empty() || sp_v.is_empty() {
        return None;
    }

    let mut best: Option<DirectConnection> = None;
    let mut best_arr = upper_arr_bound;
    let has_rt = !rt_delays.is_empty();

    if sp_u.len() * 6 < sp_v.len() {
        let mut i = 0usize;
        while i < sp_u.len() {
            let pat_id = sp_u[i].pattern_id;
            let i_start = i;
            while i < sp_u.len() && sp_u[i].pattern_id == pat_id {
                i += 1;
            }
            let j_start = sp_v.partition_point(|x| x.pattern_id < pat_id);
            if j_start < sp_v.len() && sp_v[j_start].pattern_id == pat_id {
                let mut j = j_start;
                while j < sp_v.len() && sp_v[j].pattern_id == pat_id {
                    j += 1;
                }
                for a in i_start..i {
                    let pos_u = sp_u[a].stop_pos as usize;
                    for b in j_start..j {
                        let pos_v = sp_v[b].stop_pos as usize;
                        if pos_u < pos_v {
                            scan_pattern_direct(
                                net, pat_id, pos_u, pos_v, min_dep_s, day_idx, has_rt, rt_delays,
                                &mut best_arr, &mut best,
                            );
                        }
                    }
                }
            }
        }
        return best;
    }

    if sp_v.len() * 6 < sp_u.len() {
        let mut j = 0usize;
        while j < sp_v.len() {
            let pat_id = sp_v[j].pattern_id;
            let j_start = j;
            while j < sp_v.len() && sp_v[j].pattern_id == pat_id {
                j += 1;
            }
            let i_start = sp_u.partition_point(|x| x.pattern_id < pat_id);
            if i_start < sp_u.len() && sp_u[i_start].pattern_id == pat_id {
                let mut i = i_start;
                while i < sp_u.len() && sp_u[i].pattern_id == pat_id {
                    i += 1;
                }
                for a in i_start..i {
                    let pos_u = sp_u[a].stop_pos as usize;
                    for b in j_start..j {
                        let pos_v = sp_v[b].stop_pos as usize;
                        if pos_u < pos_v {
                            scan_pattern_direct(
                                net, pat_id, pos_u, pos_v, min_dep_s, day_idx, has_rt, rt_delays,
                                &mut best_arr, &mut best,
                            );
                        }
                    }
                }
            }
        }
        return best;
    }

    let mut i = 0usize;
    let mut j = 0usize;
    while i < sp_u.len() && j < sp_v.len() {
        let pu = sp_u[i].pattern_id;
        let pv = sp_v[j].pattern_id;
        if pu < pv {
            i += 1;
            continue;
        }
        if pv < pu {
            j += 1;
            continue;
        }

        let pat_id = pu;
        let i_start = i;
        while i < sp_u.len() && sp_u[i].pattern_id == pat_id {
            i += 1;
        }
        let j_start = j;
        while j < sp_v.len() && sp_v[j].pattern_id == pat_id {
            j += 1;
        }

        for a in i_start..i {
            let pos_u = sp_u[a].stop_pos as usize;
            for b in j_start..j {
                let pos_v = sp_v[b].stop_pos as usize;
                if pos_u < pos_v {
                    scan_pattern_direct(
                        net, pat_id, pos_u, pos_v, min_dep_s, day_idx, has_rt, rt_delays,
                        &mut best_arr, &mut best,
                    );
                }
            }
        }
    }

    best
}

pub fn earliest_direct_connection(
    net: &TransitNetwork,
    from_station: u32,
    to_station: u32,
    min_dep_s: u32,
    day_idx: usize,
    rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
) -> Option<DirectConnection> {
    earliest_direct_connection_bounded(net, from_station, to_station, min_dep_s, INF_TIME, day_idx, rt_delays)
}

#[inline(always)]
fn has_direct_pattern(net: &TransitNetwork, from_station: u32, to_station: u32) -> bool {
    let sp_u = net.station_patterns_slice(from_station);
    let sp_v = net.station_patterns_slice(to_station);
    if sp_u.is_empty() || sp_v.is_empty() {
        return false;
    }
    if sp_u.len() * 6 < sp_v.len() {
        for a in sp_u {
            let mut j = sp_v.partition_point(|x| x.pattern_id < a.pattern_id);
            while j < sp_v.len() && sp_v[j].pattern_id == a.pattern_id {
                if a.stop_pos < sp_v[j].stop_pos {
                    return true;
                }
                j += 1;
            }
        }
        return false;
    }
    if sp_v.len() * 6 < sp_u.len() {
        for b in sp_v {
            let mut i = sp_u.partition_point(|x| x.pattern_id < b.pattern_id);
            while i < sp_u.len() && sp_u[i].pattern_id == b.pattern_id {
                if sp_u[i].stop_pos < b.stop_pos {
                    return true;
                }
                i += 1;
            }
        }
        return false;
    }
    let mut i = 0usize;
    let mut j = 0usize;
    while i < sp_u.len() && j < sp_v.len() {
        let pu = sp_u[i].pattern_id;
        let pv = sp_v[j].pattern_id;
        if pu < pv {
            i += 1;
        } else if pv < pu {
            j += 1;
        } else {
            let i_start = i;
            while i < sp_u.len() && sp_u[i].pattern_id == pu {
                i += 1;
            }
            let j_start = j;
            while j < sp_v.len() && sp_v[j].pattern_id == pu {
                j += 1;
            }
            for a in &sp_u[i_start..i] {
                for b in &sp_v[j_start..j] {
                    if a.stop_pos < b.stop_pos {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn find_reference_days_by_region(net: &TransitNetwork) -> (usize, FxHashMap<String, usize>) {
    let mut region_svc_weights: FxHashMap<String, FxHashMap<u32, u32>> = FxHashMap::default();
    for p in &net.patterns {
        if p.trips_len == 0 || p.stops_len == 0 {
            continue;
        }
        let first_st = net.pattern_stations[p.stops_start as usize] as usize;
        let rid = net
            .stations
            .get(first_st)
            .map(|s| s.region_id.as_str())
            .unwrap_or("");
        let map = region_svc_weights.entry(rid.to_string()).or_default();
        let trips = &net.pattern_trips[p.trips_start as usize..(p.trips_start + p.trips_len) as usize];
        for t in trips {
            *map.entry(t.service_id).or_insert(0) += 1;
        }
    }

    let mut per_region = FxHashMap::default();
    let max_d = 60usize;
    for (rid, svc_w) in &region_svc_weights {
        let mut best_day = 2usize;
        let mut best_score = 0u64;
        for d in 0..max_d {
            let mut score = 0u64;
            for (&sid, &w) in svc_w {
                if let Some(svc) = net.services.get(sid as usize) {
                    if svc.is_active(d) {
                        score += w as u64;
                    }
                }
            }
            if score > best_score {
                best_score = score;
                best_day = d;
            }
        }
        per_region.insert(rid.clone(), best_day);
    }

    let mut global_best_day = 2usize;
    let mut global_best = 0usize;
    for d in 0..max_d {
        let mut active = 0usize;
        for svc in &net.services {
            if svc.is_active(d) {
                active += 1;
            }
        }
        if active > global_best {
            global_best = active;
            global_best_day = d;
        }
    }
    (global_best_day, per_region)
}

struct RaptorOutput {
    hub_parents: Vec<HubParents>,
    egress_links: Vec<(u32, u16, u32, u32)>,
}

fn run_forward_hub_raptor(
    net: &TransitNetwork,
    src_hub_idx: usize,
    hub_stations: &[u32],
    station_to_hub: &[u16],
    day_idx: usize,
    sample_departures: &[u32],
) -> RaptorOutput {
    let n_stations = net.stations.len();
    let n_hubs = hub_stations.len();
    let src_station = hub_stations[src_hub_idx];

    let mut parents = vec![HubParents::empty(); n_hubs];
    let mut best_station_dur = vec![INF_TIME; n_stations];
    let mut best_station_via = vec![NO_NODE; n_stations];

    let mut arr = vec![[INF_TIME; MAX_ROUNDS + 1]; n_stations];
    let mut parent_st = vec![[NO_NODE; MAX_ROUNDS + 1]; n_stations];
    let mut best_arr = vec![INF_TIME; n_stations];
    let mut marked = vec![false; n_stations];
    let mut next_marked = vec![false; n_stations];
    let mut marked_list = Vec::with_capacity(4096);
    let mut touched = Vec::with_capacity(8192);
    let mut pat_queue: FxHashMap<u32, u16> = FxHashMap::default();

    for &dep_time in sample_departures {
        for &st in &touched {
            let s = st as usize;
            arr[s] = [INF_TIME; MAX_ROUNDS + 1];
            parent_st[s] = [NO_NODE; MAX_ROUNDS + 1];
            best_arr[s] = INF_TIME;
            marked[s] = false;
            next_marked[s] = false;
        }
        touched.clear();
        marked_list.clear();

        let src = src_station as usize;
        arr[src][0] = dep_time;
        best_arr[src] = dep_time;
        marked[src] = true;
        marked_list.push(src_station);
        touched.push(src_station);

        for fp in net.footpaths_slice(src_station) {
            let to = fp.to_station as usize;
            let t = dep_time + fp.walk_s as u32;
            if t < arr[to][0] {
                if best_arr[to] == INF_TIME {
                    touched.push(fp.to_station);
                }
                arr[to][0] = t;
                best_arr[to] = t;
                parent_st[to][0] = src_station;
                if !marked[to] {
                    marked[to] = true;
                    marked_list.push(fp.to_station);
                }
            }
        }

        for round in 1..=MAX_ROUNDS {
            pat_queue.clear();
            for &st in &marked_list {
                for sp in net.station_patterns_slice(st) {
                    pat_queue
                        .entry(sp.pattern_id)
                        .and_modify(|e| {
                            if sp.stop_pos < *e {
                                *e = sp.stop_pos;
                            }
                        })
                        .or_insert(sp.stop_pos);
                }
            }

            let mut next_list = Vec::with_capacity(4096);
            for (&pat_id, &start_pos) in &pat_queue {
                let p = &net.patterns[pat_id as usize];
                let stops = net.pattern_stations_slice(pat_id);
                let trips = net.pattern_trips_slice(pat_id);
                let n_trips = trips.len();
                if n_trips == 0 {
                    continue;
                }
                let k = p.stops_len as usize;
                let times_base = p.times_start as usize;

                let mut active_trip: Option<usize> = None;
                let mut board_station: u32 = NO_NODE;

                for pos in (start_pos as usize)..k {
                    let st = stops[pos];
                    let st_idx = st as usize;

                    if let Some(t_idx) = active_trip {
                        let a_time = net.pattern_times[times_base + t_idx * k + pos].arr_s;
                        if a_time < best_arr[st_idx] && a_time <= dep_time + 21_600 {
                            if best_arr[st_idx] == INF_TIME {
                                touched.push(st);
                            }
                            best_arr[st_idx] = a_time;
                            arr[st_idx][round] = a_time;
                            parent_st[st_idx][round] = board_station;
                            if !next_marked[st_idx] {
                                next_marked[st_idx] = true;
                                next_list.push(st);
                            }
                        }
                    }

                    let prev_a = arr[st_idx][round - 1];
                    if prev_a < INF_TIME {
                        let transfer_buf = if round == 1 {
                            0
                        } else {
                            (net.stations[st_idx].default_min_transfer_s as u32).clamp(120, 360)
                        };
                        let min_dep = prev_a + transfer_buf;

                        let need_reboard = match active_trip {
                            None => true,
                            Some(t_idx) => min_dep < net.pattern_times[times_base + t_idx * k + pos].dep_s,
                        };

                        if need_reboard {
                            let mut lo = 0usize;
                            let mut hi = active_trip.unwrap_or(n_trips);
                            while lo < hi {
                                let mid = (lo + hi) >> 1;
                                if net.pattern_times[times_base + mid * k + pos].dep_s < min_dep {
                                    lo = mid + 1;
                                } else {
                                    hi = mid;
                                }
                            }
                            let upper = active_trip.unwrap_or(n_trips);
                            for t_i in lo.saturating_sub(1)..upper {
                                if !net.services[trips[t_i].service_id as usize].is_active(day_idx) {
                                    continue;
                                }
                                let dep = net.pattern_times[times_base + t_i * k + pos].dep_s;
                                if dep >= min_dep && dep <= dep_time + 21_600 {
                                    active_trip = Some(t_i);
                                    board_station = st;
                                    break;
                                }
                            }
                        }
                    }
                }
            }

            let fp_count = next_list.len();
            for i in 0..fp_count {
                let st = next_list[i];
                let base_a = arr[st as usize][round];
                if base_a == INF_TIME {
                    continue;
                }
                for fp in net.footpaths_slice(st) {
                    let to = fp.to_station as usize;
                    let t = base_a + fp.walk_s as u32;
                    if t < best_arr[to] && t <= dep_time + 21_600 {
                        if best_arr[to] == INF_TIME {
                            touched.push(fp.to_station);
                        }
                        best_arr[to] = t;
                        arr[to][round] = t;
                        parent_st[to][round] = st;
                        if !next_marked[to] {
                            next_marked[to] = true;
                            next_list.push(fp.to_station);
                        }
                    }
                }
            }

            for &st in &marked_list {
                marked[st as usize] = false;
            }
            marked_list.clear();
            for &st in &next_list {
                marked[st as usize] = true;
                next_marked[st as usize] = false;
                marked_list.push(st);
            }
            if marked_list.is_empty() {
                break;
            }
        }

        for (dst_h, &dst_st) in hub_stations.iter().enumerate() {
            if dst_h == src_hub_idx {
                continue;
            }
            let mut best_r = 0usize;
            let mut best_t = INF_TIME;
            for r in 1..=MAX_ROUNDS {
                let t = arr[dst_st as usize][r];
                if t < best_t {
                    best_t = t;
                    best_r = r;
                }
            }
            if best_r == 0 {
                continue;
            }
            let mut cur = dst_st;
            let mut r = best_r;
            while r > 0 && cur != src_station {
                let p = parent_st[cur as usize][r];
                if p == NO_NODE {
                    break;
                }
                if cur == dst_st {
                    parents[dst_h].push(p);
                } else {
                    let cur_hub = station_to_hub[cur as usize];
                    if cur_hub != u16::MAX {
                        parents[cur_hub as usize].push(p);
                    }
                }
                cur = p;
                r -= 1;
            }
        }

        for &st in &touched {
            let s = st as usize;
            if st == src_station {
                continue;
            }
            let mut best_r = 0usize;
            let mut best_t = INF_TIME;
            for r in 1..=2.min(MAX_ROUNDS) {
                if arr[s][r] < best_t {
                    best_t = arr[s][r];
                    best_r = r;
                }
            }
            if best_r == 0 {
                continue;
            }
            let dur = best_t.saturating_sub(dep_time);
            if dur < best_station_dur[s] {
                best_station_dur[s] = dur;
                let p = parent_st[s][best_r];
                best_station_via[s] = if p == src_station { NO_NODE } else { p };
            }
        }
    }

    let mut egress_links = Vec::with_capacity(2048);
    for s in 0..n_stations {
        if best_station_dur[s] < 4_800 {
            egress_links.push((s as u32, src_hub_idx as u16, best_station_via[s], best_station_dur[s]));
        }
    }

    RaptorOutput {
        hub_parents: parents,
        egress_links,
    }
}

fn compute_access_hubs_for_stations(
    net: &TransitNetwork,
    hub_stations: &[u32],
    station_to_hub: &[u16],
    egress_by_station: &[Vec<HubLink>],
) -> (Vec<u32>, Vec<HubLink>) {
    let n_stations = net.stations.len();

    let mut direct_hub_from: Vec<Vec<(u16, u32)>> = vec![Vec::new(); n_stations];
    for (pid, p) in net.patterns.iter().enumerate() {
        if p.trips_len == 0 || p.stops_len < 2 {
            continue;
        }
        let stops = net.pattern_stations_slice(pid as u32);
        let times_base = p.times_start as usize;
        let mut hub_positions: Vec<(usize, u16)> = Vec::new();
        for (pos, &st) in stops.iter().enumerate() {
            let h = station_to_hub[st as usize];
            if h != u16::MAX {
                hub_positions.push((pos, h));
            }
        }
        if hub_positions.is_empty() {
            continue;
        }
        for (pos, &st) in stops.iter().enumerate() {
            let dep0 = net.pattern_times[times_base + pos].dep_s;
            for &(hpos, hidx) in &hub_positions {
                if hpos > pos {
                    let arr_h = net.pattern_times[times_base + hpos].arr_s;
                    let dur = arr_h.saturating_sub(dep0).max(60);
                    let list = &mut direct_hub_from[st as usize];
                    if let Some(entry) = list.iter_mut().find(|e| e.0 == hidx) {
                        if dur < entry.1 {
                            entry.1 = dur;
                        }
                    } else if list.len() < 12 {
                        list.push((hidx, dur));
                    }
                    break;
                }
            }
        }
    }

    let per_station: Vec<Vec<HubLink>> = (0..n_stations)
        .into_par_iter()
        .map(|s| {
            let mut best: Vec<HubLink> = Vec::with_capacity(MAX_ACCESS_HUBS * 2);
            let st_hub = station_to_hub[s];
            if st_hub != u16::MAX {
                best.push(HubLink {
                    hub_idx: st_hub,
                    via_station: NO_NODE,
                    approx_duration_s: 0,
                });
            }

            for &(hidx, dur) in &direct_hub_from[s] {
                insert_hub_link(
                    &mut best,
                    HubLink {
                        hub_idx: hidx,
                        via_station: NO_NODE,
                        approx_duration_s: dur,
                    },
                );
            }

            for fp in net.footpaths_slice(s as u32) {
                let nb = fp.to_station as usize;
                let nb_h = station_to_hub[nb];
                if nb_h != u16::MAX {
                    insert_hub_link(
                        &mut best,
                        HubLink {
                            hub_idx: nb_h,
                            via_station: NO_NODE,
                            approx_duration_s: fp.walk_s as u32,
                        },
                    );
                }
                for &(hidx, dur) in &direct_hub_from[nb] {
                    insert_hub_link(
                        &mut best,
                        HubLink {
                            hub_idx: hidx,
                            via_station: fp.to_station,
                            approx_duration_s: dur + fp.walk_s as u32,
                        },
                    );
                }
            }

            if best.len() < MAX_ACCESS_HUBS {
                for sp in net.station_patterns_slice(s as u32).iter().take(16) {
                    let p = &net.patterns[sp.pattern_id as usize];
                    let stops = net.pattern_stations_slice(sp.pattern_id);
                    let pos0 = sp.stop_pos as usize;
                    let dep0 = net.pattern_times[p.times_start as usize + pos0].dep_s;
                    for pos1 in (pos0 + 1)..stops.len() {
                        let mid = stops[pos1] as usize;
                        let leg1 = net.pattern_times[p.times_start as usize + pos1]
                            .arr_s
                            .saturating_sub(dep0);
                        for &(hidx, dur2) in direct_hub_from[mid].iter().take(4) {
                            insert_hub_link(
                                &mut best,
                                HubLink {
                                    hub_idx: hidx,
                                    via_station: mid as u32,
                                    approx_duration_s: leg1 + dur2 + 240,
                                },
                            );
                        }
                    }
                }
            }

            for eg in &egress_by_station[s] {
                insert_hub_link(
                    &mut best,
                    HubLink {
                        hub_idx: eg.hub_idx,
                        via_station: eg.via_station,
                        approx_duration_s: eg.approx_duration_s + 120,
                    },
                );
            }

            if best.is_empty() {
                let st = &net.stations[s];
                let mut nearest_h = 0u16;
                let mut nearest_d = f64::MAX;
                for (hidx, &hst) in hub_stations.iter().enumerate() {
                    let h = &net.stations[hst as usize];
                    let d = haversine_m(st.lat as f64, st.lon as f64, h.lat as f64, h.lon as f64);
                    if d < nearest_d {
                        nearest_d = d;
                        nearest_h = hidx as u16;
                    }
                }
                best.push(HubLink {
                    hub_idx: nearest_h,
                    via_station: NO_NODE,
                    approx_duration_s: (nearest_d / 12.0) as u32,
                });
            }

            best.sort_unstable_by_key(|l| (l.approx_duration_s, l.hub_idx));
            best.truncate(MAX_ACCESS_HUBS);
            best
        })
        .collect();

    let mut offsets = Vec::with_capacity(n_stations + 1);
    let mut flat = Vec::with_capacity(n_stations * MAX_ACCESS_HUBS);
    offsets.push(0u32);
    for list in per_station {
        flat.extend_from_slice(&list);
        offsets.push(flat.len() as u32);
    }
    (offsets, flat)
}

#[inline(always)]
fn insert_hub_link(list: &mut Vec<HubLink>, cand: HubLink) {
    if let Some(existing) = list.iter_mut().find(|e| e.hub_idx == cand.hub_idx) {
        if cand.approx_duration_s < existing.approx_duration_s {
            *existing = cand;
        }
        return;
    }
    list.push(cand);
}

impl TransferPatternIndex {
    pub fn load_or_build(
        net: &TransitNetwork,
        num_hubs: usize,
        snapshot_path: Option<&Path>,
    ) -> Result<Self, String> {
        if let Some(snap) = snapshot_path {
            if snap.exists() {
                if let Ok(idx) = Self::load_snapshot(snap) {
                    if idx.station_to_hub.len() == net.stations.len() {
                        return Ok(idx);
                    }
                }
            }
        }
        let idx = Self::build(net, num_hubs);
        if let Some(snap) = snapshot_path {
            let _ = idx.save_snapshot(snap);
        }
        Ok(idx)
    }

    pub fn load_snapshot(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("open tp snapshot: {e}"))?;
        let mut reader = BufReader::with_capacity(4 << 20, file);
        let mut magic = [0u8; 8];
        reader
            .read_exact(&mut magic)
            .map_err(|e| format!("read tp magic: {e}"))?;
        if &magic != TP_SNAPSHOT_MAGIC {
            return Err("tp magic mismatch".to_string());
        }
        bincode::deserialize_from(reader).map_err(|e| format!("deserialize tp: {e}"))
    }

    pub fn save_snapshot(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir tp parent: {e}"))?;
        }
        let tmp = path.with_extension("bin.tmp");
        let file = File::create(&tmp).map_err(|e| format!("create tp snapshot: {e}"))?;
        let mut writer = BufWriter::with_capacity(4 << 20, file);
        writer
            .write_all(TP_SNAPSHOT_MAGIC)
            .map_err(|e| format!("write tp magic: {e}"))?;
        bincode::serialize_into(&mut writer, self).map_err(|e| format!("serialize tp: {e}"))?;
        writer.flush().map_err(|e| format!("flush tp: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("rename tp: {e}"))?;
        Ok(())
    }

    pub fn build(net: &TransitNetwork, requested_hubs: usize) -> Self {
        let n_stations = net.stations.len();
        let mut hub_stations = Vec::with_capacity(requested_hubs);
        let mut station_to_hub = vec![u16::MAX; n_stations];

        let mut parent: Vec<u32> = (0..n_stations as u32).collect();
        fn uf_find(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let p = parent[x as usize];
                parent[x as usize] = parent[p as usize];
                x = p;
            }
            x
        }
        fn uf_union(parent: &mut [u32], a: u32, b: u32) {
            let ra = uf_find(parent, a);
            let rb = uf_find(parent, b);
            if ra != rb {
                if ra < rb {
                    parent[rb as usize] = ra;
                } else {
                    parent[ra as usize] = rb;
                }
            }
        }

        for p in &net.patterns {
            if p.trips_len == 0 || p.stops_len < 2 {
                continue;
            }
            let s = p.stops_start as usize;
            let stops = &net.pattern_stations[s..s + p.stops_len as usize];
            let first = stops[0];
            if (first as usize) >= n_stations {
                continue;
            }
            for &st in &stops[1..] {
                if (st as usize) < n_stations {
                    uf_union(&mut parent, first, st);
                }
            }
        }
        for u in 0..n_stations {
            for edge in net.footpaths_slice(u as u32) {
                if (edge.to_station as usize) < n_stations {
                    uf_union(&mut parent, u as u32, edge.to_station);
                }
            }
        }

        let mut comp_buckets: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        let mut total_active = 0usize;
        for &st_id in &net.rank_order {
            if !net.station_patterns_slice(st_id).is_empty() {
                let root = uf_find(&mut parent, st_id);
                comp_buckets.entry(root).or_default().push(st_id);
                total_active += 1;
            }
        }

        let mut components: Vec<Vec<u32>> = comp_buckets.into_values().collect();
        components.sort_unstable_by(|a, b| b.len().cmp(&a.len()));

        let mut quotas: Vec<usize> = vec![0; components.len()];
        let mut remainders: Vec<(f64, usize)> = Vec::with_capacity(components.len());
        let mut assigned = 0usize;
        if total_active > 0 && requested_hubs > 0 {
            for (idx, comp) in components.iter().enumerate() {
                let exact = (comp.len() as f64 / total_active as f64) * requested_hubs as f64;
                let mut base = (exact.floor() as usize).min(comp.len());
                if base == 0 && comp.len() >= 10 && assigned < requested_hubs {
                    base = 1;
                }
                quotas[idx] = base;
                assigned += base;
                remainders.push((exact - base as f64, idx));
            }
            while assigned > requested_hubs {
                if let Some((idx, _)) = quotas
                    .iter()
                    .enumerate()
                    .filter(|(_, q)| **q > 1)
                    .max_by_key(|(_, q)| **q)
                {
                    quotas[idx] -= 1;
                    assigned -= 1;
                } else {
                    break;
                }
            }
            remainders.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
            for (_, idx) in remainders {
                if assigned >= requested_hubs {
                    break;
                }
                if quotas[idx] < components[idx].len() {
                    quotas[idx] += 1;
                    assigned += 1;
                }
            }
        }

        for (comp, quota) in components.into_iter().zip(quotas.into_iter()) {
            for st_id in comp.into_iter().take(quota) {
                if hub_stations.len() >= requested_hubs {
                    break;
                }
                let hidx = hub_stations.len() as u16;
                hub_stations.push(st_id);
                station_to_hub[st_id as usize] = hidx;
            }
        }

        let num_hubs = hub_stations.len();
        let (reference_day_idx, region_ref_days) = find_reference_days_by_region(net);
        let sample_departures = [27_000u32, 36_000u32, 48_600u32, 61_200u32];

        let outputs: Vec<RaptorOutput> = (0..num_hubs)
            .into_par_iter()
            .map(|h| {
                let st_id = hub_stations[h] as usize;
                let hub_day = net
                    .stations
                    .get(st_id)
                    .and_then(|s| region_ref_days.get(&s.region_id).copied())
                    .unwrap_or(reference_day_idx);
                run_forward_hub_raptor(
                    net,
                    h,
                    &hub_stations,
                    &station_to_hub,
                    hub_day,
                    &sample_departures,
                )
            })
            .collect();

        let mut hub_parents = Vec::with_capacity(num_hubs * num_hubs);
        let mut egress_by_station: Vec<Vec<HubLink>> = vec![Vec::new(); n_stations];
        for (hidx, &hst) in hub_stations.iter().enumerate() {
            egress_by_station[hst as usize].push(HubLink {
                hub_idx: hidx as u16,
                via_station: NO_NODE,
                approx_duration_s: 0,
            });
        }

        for out in outputs {
            hub_parents.extend_from_slice(&out.hub_parents);
            for (st, hidx, via, dur) in out.egress_links {
                insert_hub_link(
                    &mut egress_by_station[st as usize],
                    HubLink {
                        hub_idx: hidx,
                        via_station: via,
                        approx_duration_s: dur,
                    },
                );
            }
        }

        let mut egress_hubs_offsets = Vec::with_capacity(n_stations + 1);
        let mut egress_hubs = Vec::with_capacity(n_stations * MAX_ACCESS_HUBS);
        egress_hubs_offsets.push(0u32);
        for list in &mut egress_by_station {
            list.sort_unstable_by_key(|l| (l.approx_duration_s, l.hub_idx));
            list.truncate(MAX_ACCESS_HUBS);
            egress_hubs.extend_from_slice(list);
            egress_hubs_offsets.push(egress_hubs.len() as u32);
        }

        let (access_hubs_offsets, access_hubs) =
            compute_access_hubs_for_stations(net, &hub_stations, &station_to_hub, &egress_by_station);

        Self {
            num_hubs,
            hub_stations,
            station_to_hub,
            hub_parents,
            access_hubs_offsets,
            access_hubs,
            egress_hubs_offsets,
            egress_hubs,
            reference_day_idx,
        }
    }

    #[inline(always)]
    pub fn access_hubs_slice(&self, station_id: u32) -> &[HubLink] {
        let s = self.access_hubs_offsets[station_id as usize] as usize;
        let e = self.access_hubs_offsets[station_id as usize + 1] as usize;
        &self.access_hubs[s..e]
    }

    #[inline(always)]
    pub fn egress_hubs_slice(&self, station_id: u32) -> &[HubLink] {
        let s = self.egress_hubs_offsets[station_id as usize] as usize;
        let e = self.egress_hubs_offsets[station_id as usize + 1] as usize;
        &self.egress_hubs[s..e]
    }

    #[inline(always)]
    fn emit_hub_dag_edges(&self, scratch: &mut QueryScratch, src_h: u16, dst_h: u16) {
        if src_h == dst_h {
            return;
        }
        let mut stack = [(dst_h, 0u8); 16];
        let mut sp = 0usize;
        stack[sp] = (dst_h, 0);
        sp += 1;
        let src_st = self.hub_stations[src_h as usize];
        let mut visited_mask = [0u64; 16];

        while sp > 0 {
            sp -= 1;
            let (cur_h, depth) = stack[sp];
            if depth >= 3 {
                continue;
            }
            let w = (cur_h as usize) >> 6;
            let b = (cur_h as usize) & 63;
            if w < visited_mask.len() {
                if ((visited_mask[w] >> b) & 1) != 0 {
                    continue;
                }
                visited_mask[w] |= 1u64 << b;
            }
            let cur_st = self.hub_stations[cur_h as usize];
            let cur_q = scratch.intern_station(cur_st);
            let parents = self.hub_parents[src_h as usize * self.num_hubs + cur_h as usize];
            let mut any_parent = false;
            for &p_st in &parents.nodes {
                if p_st == NO_NODE {
                    break;
                }
                any_parent = true;
                let p_q = scratch.intern_station(p_st);
                scratch.add_edge(p_q, cur_q);
                if p_st != src_st {
                    let p_h = self.station_to_hub[p_st as usize];
                    if p_h != u16::MAX && sp < stack.len() {
                        stack[sp] = (p_h, depth + 1);
                        sp += 1;
                    } else {
                        let src_q = scratch.intern_station(src_st);
                        scratch.add_edge(src_q, p_q);
                    }
                }
            }
            if !any_parent {
                let src_q = scratch.intern_station(src_st);
                scratch.add_edge(src_q, cur_q);
            }
        }
    }

    pub fn query_arrive_by(
        &self,
        net: &TransitNetwork,
        origin: &RouteEndpoint,
        destination: &RouteEndpoint,
        deadline_utc: DateTime<Utc>,
        earliest_dep_utc: DateTime<Utc>,
        origin_tz: &str,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Option<Itinerary> {
        if deadline_utc <= earliest_dep_utc {
            return None;
        }
        let tz: Tz = origin_tz.parse().unwrap_or(chrono_tz::UTC);
        let fmt_probe = |dt_utc: DateTime<Utc>| -> String {
            dt_utc.with_timezone(&tz).to_rfc3339()
        };

        let mut best: Option<(i64, u32, Itinerary)> = None;
        let mut min_dur_s: Option<i64> = None;

        let run_probe = |probe_utc: DateTime<Utc>, best: &mut Option<(i64, u32, Itinerary)>, min_dur_s: &mut Option<i64>| {
            let probe = probe_utc.max(earliest_dep_utc);
            if probe >= deadline_utc {
                return;
            }
            let req = RouteQueryRequest {
                origin: origin.clone(),
                destination: destination.clone(),
                departure_time_iso: fmt_probe(probe),
                flight_options: None,
            };
            for it in self.route(net, &req, rt_delays) {
                let Ok(dep) = DateTime::parse_from_rfc3339(&it.departure_time_iso) else {
                    continue;
                };
                let Ok(arr) = DateTime::parse_from_rfc3339(&it.arrival_time_iso) else {
                    continue;
                };
                let dep_u = dep.with_timezone(&Utc);
                let arr_u = arr.with_timezone(&Utc);
                let dur = (arr_u - dep_u).num_seconds().max(60);
                *min_dur_s = Some(match *min_dur_s {
                    Some(prev) => prev.min(dur),
                    None => dur,
                });
                if dep_u >= earliest_dep_utc && arr_u <= deadline_utc {
                    let dep_ts = dep_u.timestamp();
                    let replace = match best {
                        None => true,
                        Some((b_dep, b_dur, _)) => {
                            dep_ts > *b_dep || (dep_ts == *b_dep && it.total_duration_sec < *b_dur)
                        }
                    };
                    if replace {
                        *best = Some((dep_ts, it.total_duration_sec, it));
                    }
                }
            }
        };

        run_probe(deadline_utc - Duration::minutes(120), &mut best, &mut min_dur_s);
        if let Some(d) = min_dur_s {
            let target1 = deadline_utc - Duration::seconds(d + 900);
            let target2 = deadline_utc - Duration::seconds(d + 240);
            run_probe(target1, &mut best, &mut min_dur_s);
            run_probe(target2, &mut best, &mut min_dur_s);
        }
        if best.is_none() {
            run_probe(deadline_utc - Duration::minutes(210), &mut best, &mut min_dur_s);
            run_probe(earliest_dep_utc, &mut best, &mut min_dur_s);
        }
        best.map(|(_, _, it)| it)
    }

    pub fn route(
        &self,
        net: &TransitNetwork,
        req: &RouteQueryRequest,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Vec<Itinerary> {
        let direct_dist_m = haversine_m(
            req.origin.lat,
            req.origin.lon,
            req.destination.lat,
            req.destination.lon,
        );

        let origin_cands = resolve_endpoint_candidates(net, &req.origin);
        let dest_cands = resolve_endpoint_candidates(net, &req.destination);
        if origin_cands.is_empty() || dest_cands.is_empty() {
            return Vec::new();
        }

        let origin_tz = origin_cands
            .first()
            .and_then(|c| net.stations.get(c.0 as usize))
            .map(|s| s.timezone.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("UTC");
        let (day_idx, dep_s, service_date, tz_offset_s) =
            parse_departure_fast(net, &req.departure_time_iso, origin_tz);

        let bike_access = find_bike_access(net, &req.origin);

        let mut itineraries = self.evaluate_query(
            net,
            req,
            &origin_cands,
            &dest_cands,
            bike_access,
            day_idx,
            dep_s,
            service_date,
            tz_offset_s,
            direct_dist_m,
            rt_delays,
        );

        if itineraries.is_empty() {
            itineraries = self.evaluate_query(
                net,
                req,
                &origin_cands,
                &dest_cands,
                None,
                day_idx,
                dep_s + 1_800,
                service_date,
                tz_offset_s,
                direct_dist_m,
                rt_delays,
            );
        }

        itineraries.sort_unstable_by(|a, b| {
            a.arrival_time_iso
                .cmp(&b.arrival_time_iso)
                .then_with(|| a.total_duration_sec.cmp(&b.total_duration_sec))
                .then_with(|| a.transfers_count.cmp(&b.transfers_count))
        });
        let first_transfers = itineraries.first().map_or(0, |it| it.transfers_count);
        for (idx, it) in itineraries.iter_mut().enumerate() {
            it.id = format!("tp-itinerary-{}", idx + 1);
            it.tag = if idx == 0 {
                if it.legs.iter().any(|l| l.mode == "shared_bike") {
                    "Fastest · Bike + Transit".to_string()
                } else {
                    "Fastest".to_string()
                }
            } else if it.transfers_count == 0 {
                "Direct".to_string()
            } else if it.transfers_count < first_transfers {
                "Fewest Transfers".to_string()
            } else {
                "Alternative".to_string()
            };
        }
        itineraries
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_query(
        &self,
        net: &TransitNetwork,
        req: &RouteQueryRequest,
        origin_cands: &[(u32, u32, u32)],
        dest_cands: &[(u32, u32, u32)],
        bike_access: Option<(u32, u32, u32, u32)>,
        day_idx: usize,
        dep_s: u32,
        service_date: NaiveDate,
        tz_offset_s: i32,
        direct_dist_m: f64,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Vec<Itinerary> {
        QUERY_SCRATCH.with(|cell| {
            let mut sc = cell.borrow_mut();
            sc.reset(net.stations.len());

            let mut orig_qs = [(0u16, 0u32, 0u32); 6];
            let mut orig_len = 0usize;
            for &(st, walk_s, dist_m) in origin_cands.iter().take(6) {
                let q = sc.intern_station(st);
                orig_qs[orig_len] = (q, walk_s, dist_m);
                orig_len += 1;
            }
            if let Some((bike_idx, bike_st, bike_s, bike_dist_m)) = bike_access {
                let q = sc.intern_station(bike_st);
                let arr0 = dep_s + bike_s;
                if arr0 < sc.arr[q as usize][0] {
                    sc.arr[q as usize][0] = arr0;
                    sc.choice[q as usize][0] = LegChoice::AccessBike {
                        bike_idx,
                        bike_s,
                        dist_m: bike_dist_m,
                    };
                }
            }

            let mut dest_qs = [(0u16, 0u32, 0u32); 6];
            let mut dest_len = 0usize;
            for &(st, walk_s, dist_m) in dest_cands.iter().take(6) {
                let q = sc.intern_station(st);
                sc.is_dest_q[q as usize] = 1;
                dest_qs[dest_len] = (q, walk_s, dist_m);
                dest_len += 1;
            }

            for i in 0..orig_len {
                let oq = orig_qs[i].0;
                for j in 0..dest_len {
                    sc.add_edge(oq, dest_qs[j].0);
                }
            }

            let mut orig_hubs = [0u16; 8];
            let mut orig_hubs_len = 0usize;
            let orig_expand = if req.origin.station_id.is_some() { 1 } else { 2.min(origin_cands.len()) };
            for &(ost, _, _) in origin_cands.iter().take(orig_expand) {
                let oq = sc.intern_station(ost);
                let hub_cap = if self.station_to_hub[ost as usize] != u16::MAX { 1 } else { 5 };
                for link in self.access_hubs_slice(ost).iter().take(hub_cap) {
                    let hst = self.hub_stations[link.hub_idx as usize];
                    let hq = sc.intern_station(hst);
                    if link.via_station != NO_NODE && link.via_station != ost && link.via_station != hst {
                        let vq = sc.intern_station(link.via_station);
                        sc.add_edge(oq, vq);
                        sc.add_edge(vq, hq);
                    } else {
                        sc.add_edge(oq, hq);
                    }
                    if orig_hubs_len < 8 && !orig_hubs[..orig_hubs_len].contains(&link.hub_idx) {
                        orig_hubs[orig_hubs_len] = link.hub_idx;
                        orig_hubs_len += 1;
                    }
                }
            }

            let mut dest_hubs = [0u16; 8];
            let mut dest_hubs_len = 0usize;
            let dest_expand = if req.destination.station_id.is_some() { 1 } else { 2.min(dest_cands.len()) };
            for &(dst, _, _) in dest_cands.iter().take(dest_expand) {
                let dq = sc.intern_station(dst);
                let hub_cap = if self.station_to_hub[dst as usize] != u16::MAX { 1 } else { 5 };
                for link in self.egress_hubs_slice(dst).iter().take(hub_cap) {
                    let hst = self.hub_stations[link.hub_idx as usize];
                    let hq = sc.intern_station(hst);
                    if link.via_station != NO_NODE && link.via_station != dst && link.via_station != hst {
                        let vq = sc.intern_station(link.via_station);
                        sc.add_edge(hq, vq);
                        sc.add_edge(vq, dq);
                    } else {
                        sc.add_edge(hq, dq);
                    }
                    if dest_hubs_len < 8 && !dest_hubs[..dest_hubs_len].contains(&link.hub_idx) {
                        dest_hubs[dest_hubs_len] = link.hub_idx;
                        dest_hubs_len += 1;
                    }
                }
            }

            for i in 0..orig_hubs_len {
                let oh = orig_hubs[i];
                for j in 0..dest_hubs_len {
                    self.emit_hub_dag_edges(&mut sc, oh, dest_hubs[j]);
                }
            }

            if direct_dist_m < 35_000.0 {
                let mark = sc.local_reach_epoch;
                let primary_orig = origin_cands[0].0;
                let primary_dest = dest_cands[0].0;
                let oq = sc.intern_station(primary_orig);
                let dq = sc.intern_station(primary_dest);

                for sp in net.station_patterns_slice(primary_orig).iter().take(16) {
                    let stops = net.pattern_stations_slice(sp.pattern_id);
                    for &mid in &stops[(sp.stop_pos as usize + 1)..stops.len()] {
                        sc.local_reach_mark[mid as usize] = mark;
                        for fp in net.footpaths_slice(mid).iter().take(4) {
                            sc.local_reach_mark[fp.to_station as usize] = mark;
                        }
                    }
                }

                let mut added_local = 0usize;
                for sp in net.station_patterns_slice(primary_dest).iter().take(16) {
                    let stops = net.pattern_stations_slice(sp.pattern_id);
                    for &mid in &stops[..(sp.stop_pos as usize)] {
                        if sc.local_reach_mark[mid as usize] == mark {
                            let mq = sc.intern_station(mid);
                            sc.add_edge(oq, mq);
                            sc.add_edge(mq, dq);
                            for fp in net.footpaths_slice(mid).iter().take(4) {
                                let nb = fp.to_station;
                                if has_direct_pattern(net, primary_orig, nb) {
                                    let nbq = sc.intern_station(nb);
                                    sc.add_edge(oq, nbq);
                                }
                            }
                            added_local += 1;
                            if added_local >= 10 {
                                break;
                            }
                        }
                    }
                    if added_local >= 10 {
                        break;
                    }
                }
            }

            let n_q_init = sc.q_count;
            for uq_idx in 0..n_q_init {
                let uq = uq_idx as u16;
                let ust = sc.q_stations[uq_idx];
                for j in 0..dest_len {
                    let dq = dest_qs[j].0;
                    if uq != dq {
                        let dst = sc.q_stations[dq as usize];
                        if has_direct_pattern(net, ust, dst) {
                            sc.add_edge(uq, dq);
                        }
                    }
                }
                for i in 0..orig_len {
                    let oq = orig_qs[i].0;
                    if oq != uq {
                        let ost = sc.q_stations[oq as usize];
                        if has_direct_pattern(net, ost, ust) {
                            sc.add_edge(oq, uq);
                        }
                    }
                }
            }

            let mut shortcut_pairs: Vec<(u16, u16)> = Vec::new();
            for uq_idx in 0..n_q_init {
                let ust = sc.q_stations[uq_idx];
                let e1_len = sc.q_edges[uq_idx].len();
                for ei in 0..e1_len {
                    let mq = sc.q_edges[uq_idx][ei] as usize;
                    let e2_len = sc.q_edges[mq].len();
                    for ej in 0..e2_len {
                        let vq = sc.q_edges[mq][ej];
                        if vq as usize != uq_idx && !sc.q_edges[uq_idx].contains(&vq) {
                            let vst = sc.q_stations[vq as usize];
                            if has_direct_pattern(net, ust, vst) {
                                shortcut_pairs.push((uq_idx as u16, vq));
                            }
                        }
                    }
                }
            }
            for (u, v) in shortcut_pairs {
                sc.add_edge(u, v);
            }

            for i in 0..orig_len {
                let (oq, walk_s, dist_m) = orig_qs[i];
                let arr0 = dep_s + walk_s;
                if arr0 < sc.arr[oq as usize][0] {
                    sc.arr[oq as usize][0] = arr0;
                    sc.choice[oq as usize][0] = LegChoice::AccessWalk { dist_m, walk_s };
                }
                if sc.in_next[oq as usize] == 0 {
                    sc.in_next[oq as usize] = 1;
                    sc.improved_cur.push(oq);
                }
            }
            if let Some((_, bike_st, _, _)) = bike_access {
                let bq = sc.station_to_q[bike_st as usize];
                if bq != u16::MAX && sc.in_next[bq as usize] == 0 {
                    sc.in_next[bq as usize] = 1;
                    sc.improved_cur.push(bq);
                }
            }

            let init_len = sc.improved_cur.len();
            for idx in 0..init_len {
                let uq = sc.improved_cur[idx];
                sc.in_next[uq as usize] = 0;
                let ust = sc.q_stations[uq as usize];
                let base_t = sc.arr[uq as usize][0];
                for fp in net.footpaths_slice(ust) {
                    let vq = sc.station_to_q[fp.to_station as usize];
                    if vq != u16::MAX {
                        let t = base_t + fp.walk_s as u32;
                        if t < sc.arr[vq as usize][0] {
                            sc.arr[vq as usize][0] = t;
                            sc.choice[vq as usize][0] = LegChoice::Footpath {
                                from_q: uq,
                                walk_s: fp.walk_s as u32,
                                dist_m: fp.dist_m as u32,
                            };
                            sc.improved_cur.push(vq);
                        }
                    }
                }
            }

            let mut best_dest_arr = INF_TIME;

            for round in 1..=MAX_ROUNDS {
                let n_q = sc.q_count;
                for q in 0..n_q {
                    sc.arr[q][round] = sc.arr[q][round - 1];
                    sc.choice[q][round] = LegChoice::None;
                }

                sc.improved_next.clear();
                let cur_len = sc.improved_cur.len();
                let global_bound = if best_dest_arr < INF_TIME {
                    best_dest_arr + 1_200
                } else {
                    INF_TIME
                };

                for ci in 0..cur_len {
                    let uq = sc.improved_cur[ci];
                    if sc.is_dest_q[uq as usize] != 0 && round > 1 {
                        continue;
                    }
                    let ust = sc.q_stations[uq as usize];
                    let prev_arr = sc.arr[uq as usize][round - 1];
                    if prev_arr >= global_bound {
                        continue;
                    }
                    let transfer_buf = if round == 1 {
                        0
                    } else {
                        (net.stations[ust as usize].default_min_transfer_s as u32).clamp(120, 360)
                    };
                    let min_dep = prev_arr + transfer_buf;
                    if min_dep >= global_bound {
                        continue;
                    }

                    let edge_count = sc.q_edges[uq as usize].len();
                    for e_idx in 0..edge_count {
                        let vq = sc.q_edges[uq as usize][e_idx];
                        let cur_v_arr = sc.arr[vq as usize][round];
                        let bound = cur_v_arr.min(global_bound);
                        if min_dep >= bound {
                            continue;
                        }
                        let vst = sc.q_stations[vq as usize];
                        if let Some(conn) = earliest_direct_connection_bounded(
                            net, ust, vst, min_dep, bound, day_idx, rt_delays,
                        ) {
                            sc.arr[vq as usize][round] = conn.arr_s;
                            sc.choice[vq as usize][round] = LegChoice::Transit {
                                from_q: uq,
                                conn,
                            };
                            if sc.is_dest_q[vq as usize] != 0 && conn.arr_s < best_dest_arr {
                                best_dest_arr = conn.arr_s;
                            }
                            if sc.in_next[vq as usize] == 0 {
                                sc.in_next[vq as usize] = 1;
                                sc.improved_next.push(vq);
                            }
                        }
                    }
                }

                let next_count = sc.improved_next.len();
                for i in 0..next_count {
                    let uq = sc.improved_next[i];
                    let ust = sc.q_stations[uq as usize];
                    let base_t = sc.arr[uq as usize][round];
                    for fp in net.footpaths_slice(ust) {
                        let vq = sc.station_to_q[fp.to_station as usize];
                        if vq != u16::MAX {
                            let t = base_t + fp.walk_s as u32;
                            if t < sc.arr[vq as usize][round] && t < global_bound {
                                sc.arr[vq as usize][round] = t;
                                sc.choice[vq as usize][round] = LegChoice::Footpath {
                                    from_q: uq,
                                    walk_s: fp.walk_s as u32,
                                    dist_m: fp.dist_m as u32,
                                };
                                if sc.is_dest_q[vq as usize] != 0 && t < best_dest_arr {
                                    best_dest_arr = t;
                                }
                                if sc.in_next[vq as usize] == 0 {
                                    sc.in_next[vq as usize] = 1;
                                    sc.improved_next.push(vq);
                                }
                            }
                        }
                    }
                }

                for i in 0..sc.improved_next.len() {
                    let q = sc.improved_next[i];
                    sc.in_next[q as usize] = 0;
                }
                let QueryScratch {
                    ref mut improved_cur,
                    ref mut improved_next,
                    ..
                } = *sc;
                std::mem::swap(improved_cur, improved_next);
                if sc.improved_cur.is_empty() {
                    break;
                }
            }

            let mut out = Vec::with_capacity(4);
            let mut best_arr_so_far = INF_TIME;

            for round in 1..=MAX_ROUNDS {
                let mut best_dest: Option<(u16, u32, u32, u32)> = None;
                for j in 0..dest_len {
                    let (dq, egress_walk_s, egress_dist_m) = dest_qs[j];
                    let st_arr = sc.arr[dq as usize][round];
                    if st_arr >= INF_TIME {
                        continue;
                    }
                    if matches!(sc.choice[dq as usize][round], LegChoice::None) {
                        continue;
                    }
                    let total_arr = st_arr + egress_walk_s;
                    if best_dest.map_or(true, |b| total_arr < b.1) {
                        best_dest = Some((dq, total_arr, egress_walk_s, egress_dist_m));
                    }
                }

                if let Some((dq, total_arr, egress_walk_s, egress_dist_m)) = best_dest {
                    let allow = out.is_empty() || total_arr < best_arr_so_far;
                    if allow {
                        best_arr_so_far = best_arr_so_far.min(total_arr);
                        if let Some(it) = reconstruct_itinerary(
                            net,
                            &sc,
                            req,
                            dq,
                            round,
                            egress_walk_s,
                            egress_dist_m,
                            service_date,
                            tz_offset_s,
                        ) {
                            let dup = out.iter().any(|ex: &Itinerary| {
                                ex.departure_time_iso == it.departure_time_iso
                                    && ex.arrival_time_iso == it.arrival_time_iso
                            });
                            if !dup {
                                out.push(it);
                            }
                        }
                    }
                }
            }

            if out.is_empty() && direct_dist_m <= 2500.0 {
                let walk_s = ((direct_dist_m / 1.25).round() as u32).max(60);
                out.push(build_direct_walk_itinerary(
                    req,
                    dep_s,
                    walk_s,
                    direct_dist_m.round() as u32,
                    service_date,
                    tz_offset_s,
                ));
            }

            out
        })
    }
}

fn resolve_endpoint_candidates(net: &TransitNetwork, ep: &RouteEndpoint) -> Vec<(u32, u32, u32)> {
    let mut cands = Vec::with_capacity(8);
    if let Some(sid) = ep.station_id {
        if (sid as usize) < net.stations.len() {
            cands.push((sid, 0, 0));
            for fp in net.footpaths_slice(sid).iter().filter(|f| f.dist_m <= 180).take(3) {
                cands.push((fp.to_station, fp.walk_s as u32, fp.dist_m as u32));
            }
            return cands;
        }
    }
    let nearest = net.nearest_stations(ep.lat, ep.lon, 1_500.0, 24);
    let mut rail_added = 0usize;
    for &(sid, dist_m) in nearest.iter().take(3) {
        let d = dist_m.round() as u32;
        let walk_s = if d < 40 {
            0
        } else {
            ((dist_m / 1.25).round() as u32).max(60)
        };
        if (net.stations[sid as usize].modes_mask & 0x3f) != 0 {
            rail_added += 1;
        }
        cands.push((sid, walk_s, d));
    }
    for &(sid, dist_m) in nearest.iter().skip(3) {
        if rail_added >= 3 || dist_m > 900.0 {
            break;
        }
        if (net.stations[sid as usize].modes_mask & 0x3f) != 0 {
            let d = dist_m.round() as u32;
            let walk_s = ((dist_m / 1.25).round() as u32).max(60);
            cands.push((sid, walk_s, d));
            rail_added += 1;
        }
    }
    cands
}

fn find_bike_access(net: &TransitNetwork, ep: &RouteEndpoint) -> Option<(u32, u32, u32, u32)> {
    if ep.station_id.is_some() || net.shared_bikes.is_empty() {
        return None;
    }
    let bikes = net.nearest_bikes(ep.lat, ep.lon, 450.0, 2);
    for (bidx, dist_to_bike) in bikes {
        let b = &net.shared_bikes[bidx as usize];
        if b.vehicles_available == 0 {
            continue;
        }
        let st = &net.stations[b.nearest_station_id as usize];
        let ride_m = haversine_m(b.lat as f64, b.lon as f64, st.lat as f64, st.lon as f64);
        if ride_m < 350.0 {
            continue;
        }
        let total_m = (dist_to_bike + ride_m).round() as u32;
        let bike_s = ((dist_to_bike / 1.25) + (ride_m / 4.2) + 45.0).round() as u32;
        return Some((bidx, b.nearest_station_id, bike_s, total_m));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn reconstruct_itinerary(
    net: &TransitNetwork,
    sc: &QueryScratch,
    req: &RouteQueryRequest,
    dest_q: u16,
    final_round: usize,
    egress_walk_s: u32,
    egress_dist_m: u32,
    service_date: NaiveDate,
    tz_offset_s: i32,
) -> Option<Itinerary> {
    let mut rev_steps: Vec<(u16, usize, LegChoice)> = Vec::with_capacity(8);
    let mut cur_q = dest_q;
    let mut r = final_round;

    loop {
        let ch = sc.choice[cur_q as usize][r];
        match ch {
            LegChoice::None => {
                if r == 0 {
                    break;
                }
                r -= 1;
            }
            LegChoice::AccessWalk { .. } | LegChoice::AccessBike { .. } => {
                rev_steps.push((cur_q, r, ch));
                break;
            }
            LegChoice::Footpath { from_q, .. } => {
                rev_steps.push((cur_q, r, ch));
                cur_q = from_q;
            }
            LegChoice::Transit { from_q, .. } => {
                rev_steps.push((cur_q, r, ch));
                cur_q = from_q;
                if r == 0 {
                    break;
                }
                r -= 1;
            }
        }
        if rev_steps.len() > 16 {
            break;
        }
    }

    rev_steps.reverse();
    let mut legs: Vec<TripLeg> = Vec::with_capacity(rev_steps.len() + 1);
    let mut leg_times: Vec<(u32, u32)> = Vec::with_capacity(rev_steps.len() + 1);
    let mut total_walk_sec = 0u32;
    let mut total_walk_m = 0u32;
    let mut transit_leg_count = 0u32;
    let mut total_transit_dist_m = 0f64;

    let first_transit_dep = rev_steps.iter().find_map(|(_, _, ch)| match ch {
        LegChoice::Transit { conn, .. } => Some(conn.dep_s),
        _ => None,
    });

    for (step_idx, &(to_q, step_r, ch)) in rev_steps.iter().enumerate() {
        let leg_id = format!("leg-{}", legs.len() + 1);
        match ch {
            LegChoice::AccessWalk { dist_m, walk_s } => {
                if walk_s > 0 && dist_m >= 40 {
                    let st = &net.stations[sc.q_stations[to_q as usize] as usize];
                    let end_s = if step_idx + 1 < rev_steps.len() {
                        first_transit_dep.unwrap_or(sc.arr[to_q as usize][step_r])
                    } else {
                        sc.arr[to_q as usize][step_r]
                    };
                    let start_s = end_s.saturating_sub(walk_s);
                    total_walk_sec += walk_s;
                    total_walk_m += dist_m;
                    leg_times.push((start_s, end_s));
                    legs.push(TripLeg {
                        id: leg_id,
                        mode: "walk".to_string(),
                        mode_label: "Walk".to_string(),
                        line_short_name: None,
                        headsign: None,
                        operator: None,
                        from: RouteStopPoint {
                            name: req.origin.label.clone(),
                            lat: req.origin.lat,
                            lon: req.origin.lon,
                            time_iso: sec_to_iso_fast(service_date, start_s, tz_offset_s),
                            station_id: req.origin.station_id,
                            platform: None,
                            is_transfer: None,
                        },
                        to: RouteStopPoint {
                            name: st.name.clone(),
                            lat: st.lat as f64,
                            lon: st.lon as f64,
                            time_iso: sec_to_iso_fast(service_date, end_s, tz_offset_s),
                            station_id: Some(st.id),
                            platform: None,
                            is_transfer: Some(true),
                        },
                        intermediate_stops: Vec::new(),
                        duration_sec: walk_s,
                        distance_m: dist_m,
                        geometry: vec![[req.origin.lat, req.origin.lon], [st.lat as f64, st.lon as f64]],
                        color: "#475569".to_string(),
                        is_dashed: Some(true),
                        notes: Some("Pedestrian access to station".to_string()),
                        flight_meta: None,
                    });
                }
            }
            LegChoice::AccessBike {
                bike_idx,
                bike_s,
                dist_m,
            } => {
                let bike = &net.shared_bikes[bike_idx as usize];
                let st = &net.stations[sc.q_stations[to_q as usize] as usize];
                let end_s = first_transit_dep.unwrap_or(sc.arr[to_q as usize][step_r]);
                let start_s = end_s.saturating_sub(bike_s);
                leg_times.push((start_s, end_s));
                legs.push(TripLeg {
                    id: leg_id,
                    mode: "shared_bike".to_string(),
                    mode_label: "Shared Bike".to_string(),
                    line_short_name: Some(bike.provider.clone()),
                    headsign: None,
                    operator: Some(bike.provider.clone()),
                    from: RouteStopPoint {
                        name: req.origin.label.clone(),
                        lat: req.origin.lat,
                        lon: req.origin.lon,
                        time_iso: sec_to_iso_fast(service_date, start_s, tz_offset_s),
                        station_id: req.origin.station_id,
                        platform: None,
                        is_transfer: None,
                    },
                    to: RouteStopPoint {
                        name: st.name.clone(),
                        lat: st.lat as f64,
                        lon: st.lon as f64,
                        time_iso: sec_to_iso_fast(service_date, end_s, tz_offset_s),
                        station_id: Some(st.id),
                        platform: None,
                        is_transfer: Some(true),
                    },
                    intermediate_stops: Vec::new(),
                    duration_sec: bike_s,
                    distance_m: dist_m,
                    geometry: vec![
                        [req.origin.lat, req.origin.lon],
                        [bike.lat as f64, bike.lon as f64],
                        [st.lat as f64, st.lon as f64],
                    ],
                    color: "#059669".to_string(),
                    is_dashed: Some(false),
                    notes: Some(format!("Pick up shared bike near {}", bike.name)),
                    flight_meta: None,
                });
            }
            LegChoice::Footpath {
                from_q,
                walk_s,
                dist_m,
            } => {
                let st_from = &net.stations[sc.q_stations[from_q as usize] as usize];
                let st_to = &net.stations[sc.q_stations[to_q as usize] as usize];
                let end_s = sc.arr[to_q as usize][step_r];
                let start_s = end_s.saturating_sub(walk_s);
                total_walk_sec += walk_s;
                total_walk_m += dist_m;
                leg_times.push((start_s, end_s));
                legs.push(TripLeg {
                    id: leg_id,
                    mode: "walk".to_string(),
                    mode_label: "Walk".to_string(),
                    line_short_name: None,
                    headsign: None,
                    operator: None,
                    from: RouteStopPoint {
                        name: st_from.name.clone(),
                        lat: st_from.lat as f64,
                        lon: st_from.lon as f64,
                        time_iso: sec_to_iso_fast(service_date, start_s, tz_offset_s),
                        station_id: Some(st_from.id),
                        platform: None,
                        is_transfer: Some(true),
                    },
                    to: RouteStopPoint {
                        name: st_to.name.clone(),
                        lat: st_to.lat as f64,
                        lon: st_to.lon as f64,
                        time_iso: sec_to_iso_fast(service_date, end_s, tz_offset_s),
                        station_id: Some(st_to.id),
                        platform: None,
                        is_transfer: Some(true),
                    },
                    intermediate_stops: Vec::new(),
                    duration_sec: walk_s,
                    distance_m: dist_m,
                    geometry: vec![
                        [st_from.lat as f64, st_from.lon as f64],
                        [st_to.lat as f64, st_to.lon as f64],
                    ],
                    color: "#475569".to_string(),
                    is_dashed: Some(true),
                    notes: Some("Station transfer footpath".to_string()),
                    flight_meta: None,
                });
            }
            LegChoice::Transit { conn, .. } => {
                let p = &net.patterns[conn.pattern_id as usize];
                let route = &net.routes[p.route_id as usize];
                let agency = net.agencies.get(route.agency_id as usize);
                let stops = net.pattern_stations_slice(conn.pattern_id);
                let tm = &net.pattern_trips_slice(conn.pattern_id)[conn.trip_local as usize];

                let f_pos = conn.from_pos as usize;
                let t_pos = conn.to_pos as usize;
                let st_from = &net.stations[stops[f_pos] as usize];
                let st_to = &net.stations[stops[t_pos] as usize];

                let mut geom = Vec::with_capacity(t_pos - f_pos + 1);
                let mut interm = Vec::with_capacity((t_pos - f_pos).saturating_sub(1));
                let mut leg_dist_m = 0.0f64;

                for pos in f_pos..=t_pos {
                    let st = &net.stations[stops[pos] as usize];
                    geom.push([st.lat as f64, st.lon as f64]);
                    if pos > f_pos {
                        let prev = &net.stations[stops[pos - 1] as usize];
                        leg_dist_m += haversine_m(
                            prev.lat as f64,
                            prev.lon as f64,
                            st.lat as f64,
                            st.lon as f64,
                        );
                    }
                    if pos > f_pos && pos < t_pos {
                        let st_pair = net.trip_stop_time(p, conn.trip_local as usize, pos);
                        let plat = net
                            .trip_stop_platform(p, conn.trip_local as usize, pos)
                            .map(format_platform);
                        interm.push(RouteStopPoint {
                            name: st.name.clone(),
                            lat: st.lat as f64,
                            lon: st.lon as f64,
                            time_iso: sec_to_iso_fast(service_date, st_pair.arr_s, tz_offset_s),
                            station_id: Some(st.id),
                            platform: plat,
                            is_transfer: None,
                        });
                    }
                }

                let from_pl = net
                    .trip_stop_platform(p, conn.trip_local as usize, f_pos)
                    .map(format_platform);
                let to_pl = net
                    .trip_stop_platform(p, conn.trip_local as usize, t_pos)
                    .map(format_platform);
                let headsign = net
                    .headsigns
                    .get(tm.headsign_idx as usize)
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .or_else(|| Some(net.stations[*stops.last().unwrap_or(&stops[t_pos]) as usize].name.clone()));

                let color = if !route.color.is_empty() {
                    route.color.clone()
                } else {
                    mode_default_color(p.mode).to_string()
                };

                transit_leg_count += 1;
                total_transit_dist_m += leg_dist_m;
                leg_times.push((conn.dep_s, conn.arr_s));

                legs.push(TripLeg {
                    id: leg_id,
                    mode: mode_api_slug(p.mode).to_string(),
                    mode_label: mode_display_label(p.mode).to_string(),
                    line_short_name: if route.short_name.is_empty() {
                        None
                    } else {
                        Some(route.short_name.clone())
                    },
                    headsign,
                    operator: agency.map(|a| a.name.clone()),
                    from: RouteStopPoint {
                        name: st_from.name.clone(),
                        lat: st_from.lat as f64,
                        lon: st_from.lon as f64,
                        time_iso: sec_to_iso_fast(service_date, conn.dep_s, tz_offset_s),
                        station_id: Some(st_from.id),
                        platform: from_pl,
                        is_transfer: if legs.is_empty() { None } else { Some(true) },
                    },
                    to: RouteStopPoint {
                        name: st_to.name.clone(),
                        lat: st_to.lat as f64,
                        lon: st_to.lon as f64,
                        time_iso: sec_to_iso_fast(service_date, conn.arr_s, tz_offset_s),
                        station_id: Some(st_to.id),
                        platform: to_pl,
                        is_transfer: Some(true),
                    },
                    intermediate_stops: interm,
                    duration_sec: conn.arr_s.saturating_sub(conn.dep_s).max(60),
                    distance_m: leg_dist_m.round() as u32,
                    geometry: geom,
                    color,
                    is_dashed: None,
                    notes: None,
                    flight_meta: None,
                });
            }
            LegChoice::None => {}
        }
    }

    if legs.is_empty() {
        return None;
    }

    if egress_walk_s > 0 && egress_dist_m >= 40 {
        let last_st = &net.stations[sc.q_stations[dest_q as usize] as usize];
        let start_s = sc.arr[dest_q as usize][final_round];
        let end_s = start_s + egress_walk_s;
        total_walk_sec += egress_walk_s;
        total_walk_m += egress_dist_m;
        leg_times.push((start_s, end_s));
        legs.push(TripLeg {
            id: format!("leg-{}", legs.len() + 1),
            mode: "walk".to_string(),
            mode_label: "Walk".to_string(),
            line_short_name: None,
            headsign: None,
            operator: None,
            from: RouteStopPoint {
                name: last_st.name.clone(),
                lat: last_st.lat as f64,
                lon: last_st.lon as f64,
                time_iso: sec_to_iso_fast(service_date, start_s, tz_offset_s),
                station_id: Some(last_st.id),
                platform: None,
                is_transfer: Some(true),
            },
            to: RouteStopPoint {
                name: req.destination.label.clone(),
                lat: req.destination.lat,
                lon: req.destination.lon,
                time_iso: sec_to_iso_fast(service_date, end_s, tz_offset_s),
                station_id: req.destination.station_id,
                platform: None,
                is_transfer: None,
            },
            intermediate_stops: Vec::new(),
            duration_sec: egress_walk_s,
            distance_m: egress_dist_m,
            geometry: vec![
                [last_st.lat as f64, last_st.lon as f64],
                [req.destination.lat, req.destination.lon],
            ],
            color: "#475569".to_string(),
            is_dashed: Some(true),
            notes: Some("Pedestrian walk to destination".to_string()),
            flight_meta: None,
        });
    }

    let mut merged_legs: Vec<TripLeg> = Vec::with_capacity(legs.len());
    let mut merged_times: Vec<(u32, u32)> = Vec::with_capacity(leg_times.len());
    for (leg, times) in legs.into_iter().zip(leg_times.into_iter()) {
        if leg.mode == "walk"
            && merged_legs
                .last()
                .map(|prev| prev.mode == "walk")
                .unwrap_or(false)
        {
            if let (Some(prev), Some(prev_t)) = (merged_legs.last_mut(), merged_times.last_mut()) {
                prev.to = leg.to;
                prev.distance_m = prev.distance_m.saturating_add(leg.distance_m);
                prev_t.1 = times.1.max(prev_t.1);
                prev.duration_sec = prev_t.1.saturating_sub(prev_t.0).max(60);
                for pt in leg.geometry.into_iter().skip(1) {
                    prev.geometry.push(pt);
                }
                if leg.notes.is_some() {
                    prev.notes = leg.notes;
                }
            }
        } else {
            merged_legs.push(leg);
            merged_times.push(times);
        }
    }
    for (idx, leg) in merged_legs.iter_mut().enumerate() {
        leg.id = format!("leg-{}", idx + 1);
    }
    let mut legs = merged_legs;
    let leg_times = merged_times;

    if let Some(last) = legs.last_mut() {
        last.to.is_transfer = None;
    }

    let mut transfers = Vec::new();
    for i in 0..legs.len().saturating_sub(1) {
        let cur = &legs[i];
        let next = &legs[i + 1];
        if cur.mode != "walk" && next.mode != "walk" && cur.mode != "shared_bike" {
            let wait_s = leg_times[i + 1].0.saturating_sub(leg_times[i].1);
            transfers.push(TransferSegment {
                after_leg_id: cur.id.clone(),
                station_name: cur.to.name.clone(),
                lat: cur.to.lat,
                lon: cur.to.lon,
                duration_sec: wait_s.max(60),
                walk_distance_m: 120,
                from_platform: cur.to.platform.clone(),
                to_platform: next.from.platform.clone(),
                is_stay_seated: None,
            });
        }
    }

    let dep_iso = legs.first()?.from.time_iso.clone();
    let arr_iso = legs.last()?.to.time_iso.clone();
    let dep_sec = leg_times.first()?.0;
    let arr_sec = leg_times.last()?.1;
    let total_duration_sec = arr_sec.saturating_sub(dep_sec).max(60);

    let mut summary_title = String::with_capacity(32);
    for l in &legs {
        if l.mode != "walk" {
            if !summary_title.is_empty() {
                summary_title.push_str(" -> ");
            }
            if let Some(ref sn) = l.line_short_name {
                summary_title.push_str(sn);
            } else {
                summary_title.push_str(&l.mode_label);
            }
        }
    }
    if summary_title.is_empty() {
        summary_title.push_str("Walk");
    }

    let _ = total_transit_dist_m;

    Some(Itinerary {
        id: String::new(),
        tag: String::new(),
        summary_title,
        departure_time_iso: dep_iso,
        arrival_time_iso: arr_iso,
        total_duration_sec,
        total_walk_sec,
        total_walk_m,
        transfers_count: transit_leg_count.saturating_sub(1),
        legs,
        transfers,
        fare_estimate: 0.0,
        fare_currency: None,
        ticketing: None,
        ticketing_segments: Vec::new(),
    })
}

fn build_direct_walk_itinerary(
    req: &RouteQueryRequest,
    dep_s: u32,
    walk_s: u32,
    dist_m: u32,
    service_date: NaiveDate,
    tz_offset_s: i32,
) -> Itinerary {
    let dep_iso = sec_to_iso_fast(service_date, dep_s, tz_offset_s);
    let arr_iso = sec_to_iso_fast(service_date, dep_s + walk_s, tz_offset_s);
    Itinerary {
        id: "tp-itinerary-1".to_string(),
        tag: "Walk".to_string(),
        summary_title: "Walk".to_string(),
        departure_time_iso: dep_iso.clone(),
        arrival_time_iso: arr_iso.clone(),
        total_duration_sec: walk_s,
        total_walk_sec: walk_s,
        total_walk_m: dist_m,
        transfers_count: 0,
        legs: vec![TripLeg {
            id: "leg-1".to_string(),
            mode: "walk".to_string(),
            mode_label: "Walk".to_string(),
            line_short_name: None,
            headsign: None,
            operator: None,
            from: RouteStopPoint {
                name: req.origin.label.clone(),
                lat: req.origin.lat,
                lon: req.origin.lon,
                time_iso: dep_iso,
                station_id: req.origin.station_id,
                platform: None,
                is_transfer: None,
            },
            to: RouteStopPoint {
                name: req.destination.label.clone(),
                lat: req.destination.lat,
                lon: req.destination.lon,
                time_iso: arr_iso,
                station_id: req.destination.station_id,
                platform: None,
                is_transfer: None,
            },
            intermediate_stops: Vec::new(),
            duration_sec: walk_s,
            distance_m: dist_m,
            geometry: vec![
                [req.origin.lat, req.origin.lon],
                [req.destination.lat, req.destination.lon],
            ],
            color: "#475569".to_string(),
            is_dashed: Some(true),
            notes: Some("Direct pedestrian route".to_string()),
            flight_meta: None,
        }],
        transfers: Vec::new(),
        fare_estimate: 0.0,
        fare_currency: None,
        ticketing: None,
        ticketing_segments: Vec::new(),
    }
}

fn format_platform(raw: &str) -> String {
    let t = raw.trim();
    if t.contains(' ')
        || t.chars().take(2).all(|c| c.is_alphabetic()) && t.chars().count() >= 3
    {
        t.to_string()
    } else {
        format!("Pl. {t}")
    }
}

#[inline(always)]
fn parse_2_digits(b: &[u8], off: usize) -> Option<u32> {
    let d0 = b.get(off)?.wrapping_sub(b'0');
    let d1 = b.get(off + 1)?.wrapping_sub(b'0');
    if d0 <= 9 && d1 <= 9 {
        Some(d0 as u32 * 10 + d1 as u32)
    } else {
        None
    }
}

#[inline(always)]
fn parse_4_digits(b: &[u8], off: usize) -> Option<i32> {
    let a = parse_2_digits(b, off)? as i32;
    let c = parse_2_digits(b, off + 2)? as i32;
    Some(a * 100 + c)
}

fn parse_rfc3339_offset(tail: &[u8]) -> Option<i32> {
    if tail.len() == 6 && (tail[0] == b'+' || tail[0] == b'-') && tail[3] == b':' {
        let oh = parse_2_digits(tail, 1)?;
        let om = parse_2_digits(tail, 4)?;
        if oh <= 14 && om <= 59 {
            let secs = (oh * 3600 + om * 60) as i32;
            return Some(if tail[0] == b'-' { -secs } else { secs });
        }
    }
    None
}

fn resolve_local_offset_for_tz(nd: NaiveDate, h: u32, mi: u32, se: u32, tz_name: &str) -> i32 {
    let Ok(tz) = tz_name.parse::<Tz>() else {
        return 0;
    };
    let Some(nt) = NaiveTime::from_hms_opt(h.min(23), mi.min(59), se.min(59)) else {
        return 0;
    };
    let naive = nd.and_time(nt);
    if let Some(dt) = tz.from_local_datetime(&naive).earliest() {
        dt.offset().fix().local_minus_utc()
    } else {
        Utc::now().with_timezone(&tz).offset().fix().local_minus_utc()
    }
}

fn parse_departure_fast(
    net: &TransitNetwork,
    iso: &str,
    origin_tz: &str,
) -> (usize, u32, NaiveDate, i32) {
    let epoch = NaiveDate::parse_from_str(&net.epoch_start_date, "%Y-%m-%d")
        .unwrap_or_else(|_| NaiveDate::from_ymd_opt(2026, 12, 13).unwrap());
    let b = iso.as_bytes();
    let (mut date, dep_s, tz_offset_s) = if b.len() >= 19
        && b[4] == b'-'
        && b[7] == b'-'
        && (b[10] == b'T' || b[10] == b' ')
        && b[13] == b':'
        && b[16] == b':'
    {
        if let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(se)) = (
            parse_4_digits(b, 0),
            parse_2_digits(b, 5),
            parse_2_digits(b, 8),
            parse_2_digits(b, 11),
            parse_2_digits(b, 14),
            parse_2_digits(b, 17),
        ) {
            if let Some(nd) = NaiveDate::from_ymd_opt(y, mo, d) {
                let tail = &b[19..];
                if let Some(off_s) = parse_rfc3339_offset(tail) {
                    (nd, h * 3600 + mi * 60 + se, off_s)
                } else if tail.is_empty() {
                    let off_s = resolve_local_offset_for_tz(nd, h, mi, se, origin_tz);
                    (nd, h * 3600 + mi * 60 + se, off_s)
                } else {
                    parse_departure_fallback(iso, origin_tz)
                }
            } else {
                parse_departure_fallback(iso, origin_tz)
            }
        } else {
            parse_departure_fallback(iso, origin_tz)
        }
    } else {
        parse_departure_fallback(iso, origin_tz)
    };

    let diff = (date - epoch).num_days();
    let day_idx = if (0..384).contains(&diff) {
        diff as usize
    } else {
        let wd = date.weekday().num_days_from_monday() as i64;
        let epoch_wd = epoch.weekday().num_days_from_monday() as i64;
        let offset = ((wd - epoch_wd).rem_euclid(7)) as usize + 7;
        date = epoch + Duration::days(offset as i64);
        offset
    };

    (day_idx, dep_s, date, tz_offset_s)
}

fn parse_departure_fallback(iso: &str, origin_tz: &str) -> (NaiveDate, u32, i32) {
    let dt_utc = DateTime::parse_from_rfc3339(iso)
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    if let Ok(tz) = origin_tz.parse::<Tz>() {
        let local = dt_utc.with_timezone(&tz);
        let date = local.date_naive();
        let dep_s = local.hour() * 3600 + local.minute() * 60 + local.second();
        let tz_offset_s = local.offset().fix().local_minus_utc();
        (date, dep_s, tz_offset_s)
    } else {
        let date = dt_utc.date_naive();
        let dep_s = dt_utc.hour() * 3600 + dt_utc.minute() * 60 + dt_utc.second();
        (date, dep_s, 0)
    }
}

#[inline(always)]
fn push_2d(buf: &mut [u8], pos: usize, val: u32) {
    buf[pos] = b'0' + ((val / 10) % 10) as u8;
    buf[pos + 1] = b'0' + (val % 10) as u8;
}

#[inline(always)]
fn sec_to_iso_fast(service_date: NaiveDate, sec: u32, tz_offset_s: i32) -> String {
    let extra_days = (sec / 86_400) as i64;
    let rem = sec % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    let d = if extra_days == 0 {
        service_date
    } else {
        service_date + Duration::days(extra_days)
    };
    let y = d.year() as u32;
    let mo = d.month();
    let da = d.day();

    let mut buf = [0u8; 25];
    buf[0] = b'0' + ((y / 1000) % 10) as u8;
    buf[1] = b'0' + ((y / 100) % 10) as u8;
    buf[2] = b'0' + ((y / 10) % 10) as u8;
    buf[3] = b'0' + (y % 10) as u8;
    buf[4] = b'-';
    push_2d(&mut buf, 5, mo);
    buf[7] = b'-';
    push_2d(&mut buf, 8, da);
    buf[10] = b'T';
    push_2d(&mut buf, 11, h);
    buf[13] = b':';
    push_2d(&mut buf, 14, m);
    buf[16] = b':';
    push_2d(&mut buf, 17, s);
    let abs_off = tz_offset_s.unsigned_abs();
    buf[19] = if tz_offset_s >= 0 { b'+' } else { b'-' };
    push_2d(&mut buf, 20, abs_off / 3600);
    buf[22] = b':';
    push_2d(&mut buf, 23, (abs_off % 3600) / 60);
    String::from_utf8(buf.to_vec()).unwrap_or_default()
}
