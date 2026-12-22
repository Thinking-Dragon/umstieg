use serde::{Deserialize, Serialize};

pub const MODE_HIGH_SPEED_RAIL: u8 = 0;
pub const MODE_INTERCITY_RAIL: u8 = 1;
pub const MODE_REGIONAL_RAIL: u8 = 2;
pub const MODE_SUBURBAN_RAIL: u8 = 3;
pub const MODE_RACK_RAIL: u8 = 4;
pub const MODE_METRO: u8 = 5;
pub const MODE_TRAM: u8 = 6;
pub const MODE_BUS: u8 = 7;
pub const MODE_COACH: u8 = 8;
pub const MODE_DEMAND_RESPONSIVE: u8 = 9;
pub const MODE_FERRY: u8 = 10;
pub const MODE_CABLE_CAR: u8 = 11;
pub const MODE_FUNICULAR: u8 = 12;
pub const MODE_OTHER: u8 = 13;

pub fn parse_mode(s: &str) -> u8 {
    match s {
        "high_speed_rail" => MODE_HIGH_SPEED_RAIL,
        "intercity_rail" => MODE_INTERCITY_RAIL,
        "regional_rail" => MODE_REGIONAL_RAIL,
        "suburban_rail" => MODE_SUBURBAN_RAIL,
        "rack_rail" => MODE_RACK_RAIL,
        "metro" => MODE_METRO,
        "tram" => MODE_TRAM,
        "bus" => MODE_BUS,
        "coach" => MODE_COACH,
        "demand_responsive" => MODE_DEMAND_RESPONSIVE,
        "ferry" => MODE_FERRY,
        "cable_car" => MODE_CABLE_CAR,
        "funicular" => MODE_FUNICULAR,
        _ => MODE_OTHER,
    }
}

pub fn mode_api_slug(mode: u8) -> &'static str {
    match mode {
        MODE_HIGH_SPEED_RAIL => "high_speed_rail",
        MODE_INTERCITY_RAIL => "intercity_rail",
        MODE_REGIONAL_RAIL | MODE_RACK_RAIL => "regional_rail",
        MODE_SUBURBAN_RAIL | MODE_METRO => "suburban_rail",
        MODE_TRAM => "tram",
        MODE_BUS | MODE_COACH | MODE_DEMAND_RESPONSIVE => "bus",
        MODE_FERRY => "ferry",
        MODE_CABLE_CAR => "cable_car",
        MODE_FUNICULAR => "funicular",
        _ => "bus",
    }
}

pub fn mode_display_label(mode: u8) -> &'static str {
    match mode {
        MODE_HIGH_SPEED_RAIL => "ICE / TGV",
        MODE_INTERCITY_RAIL => "InterCity",
        MODE_REGIONAL_RAIL | MODE_RACK_RAIL => "RegioExpress",
        MODE_SUBURBAN_RAIL | MODE_METRO => "S-Bahn",
        MODE_TRAM => "Tram",
        MODE_BUS | MODE_COACH | MODE_DEMAND_RESPONSIVE => "Bus",
        MODE_FERRY => "Ferry",
        MODE_CABLE_CAR => "Cable Car",
        MODE_FUNICULAR => "Funicular",
        _ => "Transit",
    }
}

pub fn mode_default_color(mode: u8) -> &'static str {
    match mode {
        MODE_HIGH_SPEED_RAIL => "#b91c1c",
        MODE_INTERCITY_RAIL => "#dc0018",
        MODE_REGIONAL_RAIL | MODE_RACK_RAIL => "#1d4ed8",
        MODE_SUBURBAN_RAIL | MODE_METRO => "#1e3a8a",
        MODE_TRAM => "#0284c7",
        MODE_BUS | MODE_COACH | MODE_DEMAND_RESPONSIVE => "#d97706",
        MODE_FERRY => "#0e7490",
        MODE_CABLE_CAR => "#15803d",
        MODE_FUNICULAR => "#166534",
        _ => "#475569",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Station {
    pub id: u32,
    pub name: String,
    pub name_folded: String,
    pub lat: f32,
    pub lon: f32,
    pub default_min_transfer_s: u16,
    pub modes_mask: u16,
    pub in_switzerland: bool,
    pub rank: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agency {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteInfo {
    pub id: u32,
    pub agency_id: u32,
    pub short_name: String,
    pub mode: u8,
    pub color: String,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ServiceBitset {
    pub words: [u64; 6],
}

impl ServiceBitset {
    #[inline(always)]
    pub fn is_active(&self, day_idx: usize) -> bool {
        if day_idx >= 384 {
            return true;
        }
        ((self.words[day_idx >> 6] >> (day_idx & 63)) & 1) != 0
    }

    pub fn from_hex(hex: &str) -> Self {
        let mut words = [0u64; 6];
        let bytes = hex.as_bytes();
        let len = bytes.len();
        for (rev_idx, &b) in bytes.iter().rev().enumerate() {
            let val = match b {
                b'0'..=b'9' => (b - b'0') as u64,
                b'a'..=b'f' => (b - b'a' + 10) as u64,
                b'A'..=b'F' => (b - b'A' + 10) as u64,
                _ => 0,
            };
            let bit_pos = rev_idx * 4;
            if bit_pos < 384 {
                words[bit_pos >> 6] |= val << (bit_pos & 63);
            }
            if rev_idx >= len {
                break;
            }
        }
        Self { words }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LinePattern {
    pub route_id: u32,
    pub mode: u8,
    pub stops_start: u32,
    pub stops_len: u16,
    pub trips_start: u32,
    pub trips_len: u32,
    pub times_start: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct TripMeta {
    pub trip_id: u32,
    pub service_id: u32,
    pub first_dep_s: u32,
    pub headsign_idx: u32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct StopTimePair {
    pub arr_s: u32,
    pub dep_s: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct StationPatternRef {
    pub pattern_id: u32,
    pub stop_pos: u16,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FootpathEdge {
    pub to_station: u32,
    pub walk_s: u16,
    pub dist_m: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedBikeStation {
    pub name: String,
    pub provider: String,
    pub lat: f32,
    pub lon: f32,
    pub vehicles_available: u16,
    pub nearest_station_id: u32,
    pub walk_to_station_s: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeoGrid {
    pub lat_min: f32,
    pub lon_min: f32,
    pub cell_deg: f32,
    pub rows: u32,
    pub cols: u32,
    pub cell_offsets: Vec<u32>,
    pub item_ids: Vec<u32>,
}

impl GeoGrid {
    pub fn build<F>(count: usize, coords: F, cell_deg: f32) -> Self
    where
        F: Fn(usize) -> (f32, f32),
    {
        let lat_min = 45.3f32;
        let lat_max = 48.4f32;
        let lon_min = 5.3f32;
        let lon_max = 11.1f32;
        let rows = (((lat_max - lat_min) / cell_deg).ceil() as u32).max(1);
        let cols = (((lon_max - lon_min) / cell_deg).ceil() as u32).max(1);
        let total_cells = (rows * cols) as usize;
        let mut counts = vec![0u32; total_cells];

        for i in 0..count {
            let (lat, lon) = coords(i);
            let r = (((lat - lat_min) / cell_deg).floor() as i32).clamp(0, rows as i32 - 1) as u32;
            let c = (((lon - lon_min) / cell_deg).floor() as i32).clamp(0, cols as i32 - 1) as u32;
            counts[(r * cols + c) as usize] += 1;
        }

        let mut cell_offsets = vec![0u32; total_cells + 1];
        for i in 0..total_cells {
            cell_offsets[i + 1] = cell_offsets[i] + counts[i];
        }

        let mut item_ids = vec![0u32; count];
        let mut cursor = cell_offsets[..total_cells].to_vec();
        for i in 0..count {
            let (lat, lon) = coords(i);
            let r = (((lat - lat_min) / cell_deg).floor() as i32).clamp(0, rows as i32 - 1) as u32;
            let c = (((lon - lon_min) / cell_deg).floor() as i32).clamp(0, cols as i32 - 1) as u32;
            let idx = (r * cols + c) as usize;
            let pos = cursor[idx] as usize;
            item_ids[pos] = i as u32;
            cursor[idx] += 1;
        }

        Self {
            lat_min,
            lon_min,
            cell_deg,
            rows,
            cols,
            cell_offsets,
            item_ids,
        }
    }

    pub fn query_radius<F>(&self, lat: f64, lon: f64, radius_m: f64, coords: F, max_results: usize) -> Vec<(u32, f64)>
    where
        F: Fn(u32) -> (f32, f32),
    {
        let deg_lat = (radius_m / 111_000.0) as f32;
        let deg_lon = (radius_m / (111_000.0 * lat.to_radians().cos().abs().max(0.2))) as f32;

        let r0 = ((((lat as f32 - deg_lat) - self.lat_min) / self.cell_deg).floor() as i32).clamp(0, self.rows as i32 - 1) as u32;
        let r1 = ((((lat as f32 + deg_lat) - self.lat_min) / self.cell_deg).floor() as i32).clamp(0, self.rows as i32 - 1) as u32;
        let c0 = ((((lon as f32 - deg_lon) - self.lon_min) / self.cell_deg).floor() as i32).clamp(0, self.cols as i32 - 1) as u32;
        let c1 = ((((lon as f32 + deg_lon) - self.lon_min) / self.cell_deg).floor() as i32).clamp(0, self.cols as i32 - 1) as u32;

        let mut results = Vec::with_capacity(max_results * 2);
        for r in r0..=r1 {
            let row_base = r * self.cols;
            for c in c0..=c1 {
                let cell = (row_base + c) as usize;
                let s = self.cell_offsets[cell] as usize;
                let e = self.cell_offsets[cell + 1] as usize;
                for &id in &self.item_ids[s..e] {
                    let (ilat, ilon) = coords(id);
                    let dist = haversine_m(lat, lon, ilat as f64, ilon as f64);
                    if dist <= radius_m {
                        results.push((id, dist));
                    }
                }
            }
        }
        results.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));
        results.truncate(max_results);
        results
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransitNetwork {
    pub epoch_start_date: String,
    pub stations: Vec<Station>,
    pub agencies: Vec<Agency>,
    pub routes: Vec<RouteInfo>,
    pub services: Vec<ServiceBitset>,
    pub headsigns: Vec<String>,
    pub platforms: Vec<String>,
    pub patterns: Vec<LinePattern>,
    pub pattern_stations: Vec<u32>,
    pub pattern_trips: Vec<TripMeta>,
    pub pattern_times: Vec<StopTimePair>,
    pub pattern_platforms: Vec<u16>,
    pub station_patterns_offsets: Vec<u32>,
    pub station_patterns: Vec<StationPatternRef>,
    pub footpaths_offsets: Vec<u32>,
    pub footpaths: Vec<FootpathEdge>,
    pub shared_bikes: Vec<SharedBikeStation>,
    pub station_grid: GeoGrid,
    pub bike_grid: GeoGrid,
    pub rank_order: Vec<u32>,
}

impl TransitNetwork {
    #[inline(always)]
    pub fn station_patterns_slice(&self, station_id: u32) -> &[StationPatternRef] {
        let s = self.station_patterns_offsets[station_id as usize] as usize;
        let e = self.station_patterns_offsets[station_id as usize + 1] as usize;
        &self.station_patterns[s..e]
    }

    #[inline(always)]
    pub fn footpaths_slice(&self, station_id: u32) -> &[FootpathEdge] {
        let s = self.footpaths_offsets[station_id as usize] as usize;
        let e = self.footpaths_offsets[station_id as usize + 1] as usize;
        &self.footpaths[s..e]
    }

    #[inline(always)]
    pub fn pattern_stations_slice(&self, pattern_id: u32) -> &[u32] {
        let p = &self.patterns[pattern_id as usize];
        let s = p.stops_start as usize;
        &self.pattern_stations[s..s + p.stops_len as usize]
    }

    #[inline(always)]
    pub fn pattern_trips_slice(&self, pattern_id: u32) -> &[TripMeta] {
        let p = &self.patterns[pattern_id as usize];
        let s = p.trips_start as usize;
        &self.pattern_trips[s..s + p.trips_len as usize]
    }

    #[inline(always)]
    pub fn trip_stop_time(&self, pattern: &LinePattern, trip_local: usize, stop_pos: usize) -> StopTimePair {
        let idx = pattern.times_start as usize + trip_local * pattern.stops_len as usize + stop_pos;
        self.pattern_times[idx]
    }

    #[inline(always)]
    pub fn trip_stop_platform(&self, pattern: &LinePattern, trip_local: usize, stop_pos: usize) -> Option<&str> {
        let idx = pattern.times_start as usize + trip_local * pattern.stops_len as usize + stop_pos;
        let pidx = self.pattern_platforms[idx] as usize;
        if pidx == 0 {
            None
        } else {
            self.platforms.get(pidx).map(|s| s.as_str())
        }
    }

    pub fn nearest_stations(&self, lat: f64, lon: f64, radius_m: f64, max_results: usize) -> Vec<(u32, f64)> {
        let mut found = self.station_grid.query_radius(
            lat,
            lon,
            radius_m,
            |id| {
                let st = &self.stations[id as usize];
                (st.lat, st.lon)
            },
            max_results,
        );
        if found.is_empty() {
            found = self.station_grid.query_radius(
                lat,
                lon,
                radius_m * 5.0,
                |id| {
                    let st = &self.stations[id as usize];
                    (st.lat, st.lon)
                },
                max_results,
            );
        }
        found
    }

    pub fn nearest_bikes(&self, lat: f64, lon: f64, radius_m: f64, max_results: usize) -> Vec<(u32, f64)> {
        self.bike_grid.query_radius(
            lat,
            lon,
            radius_m,
            |id| {
                let b = &self.shared_bikes[id as usize];
                (b.lat, b.lon)
            },
            max_results,
        )
    }

    pub fn search_stations(&self, query: &str, limit: usize) -> Vec<StationSearchHit> {
        let folded = fold_text(query);
        if folded.is_empty() {
            return self
                .rank_order
                .iter()
                .take(limit)
                .map(|&id| StationSearchHit::from_station(&self.stations[id as usize]))
                .collect();
        }
        let tokens: Vec<&str> = folded.split_whitespace().collect();
        let mut scored: Vec<(i64, u32)> = Vec::with_capacity(64);

        for st in &self.stations {
            let nf = &st.name_folded;
            if !tokens.iter().all(|t| nf.contains(t)) {
                continue;
            }
            let mut score = (st.rank.min(2000) as i64) * 2;
            if nf == &folded {
                score += if st.rank >= 20 { 5000 } else { 800 };
            } else if nf.starts_with(&folded) {
                score += 2200;
            } else if nf.contains(&format!(" {folded}")) {
                score += 1200;
            }
            if (st.modes_mask & 0x0f) != 0 {
                score += 900;
            }
            if st.in_switzerland {
                score += 300;
            }
            scored.push((score, st.id));
        }

        scored.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, id)| StationSearchHit::from_station(&self.stations[id as usize]))
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StationSearchHit {
    pub id: u32,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub modes_mask: u16,
    pub rank: u32,
}

impl StationSearchHit {
    pub fn from_station(st: &Station) -> Self {
        Self {
            id: st.id,
            name: st.name.clone(),
            lat: st.lat as f64,
            lon: st.lon as f64,
            modes_mask: st.modes_mask,
            rank: st.rank,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteEndpoint {
    pub label: String,
    pub lat: f64,
    pub lon: f64,
    #[serde(default)]
    pub station_id: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteQueryRequest {
    pub origin: RouteEndpoint,
    pub destination: RouteEndpoint,
    pub departure_time_iso: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteStopPoint {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub time_iso: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub station_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_transfer: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TripLeg {
    pub id: String,
    pub mode: String,
    pub mode_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_short_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headsign: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operator: Option<String>,
    pub from: RouteStopPoint,
    pub to: RouteStopPoint,
    pub intermediate_stops: Vec<RouteStopPoint>,
    pub duration_sec: u32,
    pub distance_m: u32,
    pub geometry: Vec<[f64; 2]>,
    pub color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_dashed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferSegment {
    pub after_leg_id: String,
    pub station_name: String,
    pub lat: f64,
    pub lon: f64,
    pub duration_sec: u32,
    pub walk_distance_m: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_stay_seated: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Itinerary {
    pub id: String,
    pub tag: String,
    pub summary_title: String,
    pub departure_time_iso: String,
    pub arrival_time_iso: String,
    pub total_duration_sec: u32,
    pub total_walk_sec: u32,
    pub total_walk_m: u32,
    pub transfers_count: u32,
    pub legs: Vec<TripLeg>,
    pub transfers: Vec<TransferSegment>,
    pub fare_estimate_chf: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteQueryResponse {
    pub query_id: String,
    pub source: String,
    pub computed_at_iso: String,
    pub itineraries: Vec<Itinerary>,
}

#[inline(always)]
pub fn haversine_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const R: f64 = 6_371_000.0;
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon * 0.5).sin().powi(2);
    2.0 * R * a.sqrt().asin()
}

pub fn fold_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let lower = ch.to_lowercase();
        for lc in lower {
            let mapped = match lc {
                'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' => 'a',
                'ë' | 'è' | 'é' | 'ê' => 'e',
                'ï' | 'ì' | 'í' | 'î' => 'i',
                'ö' | 'ò' | 'ó' | 'ô' | 'õ' => 'o',
                'ü' | 'ù' | 'ú' | 'û' => 'u',
                'ç' => 'c',
                'ñ' => 'n',
                'ß' => {
                    out.push('s');
                    's'
                }
                c if c.is_alphanumeric() => c,
                _ => ' ',
            };
            out.push(mapped);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
