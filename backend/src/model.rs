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
pub const MODE_FLIGHT: u8 = 14;
pub const MODE_AIRPORT_PROCESS: u8 = 15;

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
        "flight" => MODE_FLIGHT,
        "airport_process" => MODE_AIRPORT_PROCESS,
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
        MODE_FLIGHT => "flight",
        MODE_AIRPORT_PROCESS => "airport_process",
        _ => "bus",
    }
}

pub fn mode_display_label(mode: u8) -> &'static str {
    match mode {
        MODE_HIGH_SPEED_RAIL => "High-Speed Rail",
        MODE_INTERCITY_RAIL => "InterCity Rail",
        MODE_REGIONAL_RAIL | MODE_RACK_RAIL => "Regional Rail",
        MODE_SUBURBAN_RAIL => "Suburban Rail",
        MODE_METRO => "Metro",
        MODE_TRAM => "Tram / Light Rail",
        MODE_BUS | MODE_COACH | MODE_DEMAND_RESPONSIVE => "Bus",
        MODE_FERRY => "Ferry",
        MODE_CABLE_CAR => "Cable Car",
        MODE_FUNICULAR => "Funicular",
        MODE_FLIGHT => "Flight",
        MODE_AIRPORT_PROCESS => "Airport",
        _ => "Transit",
    }
}

pub fn mode_default_color(mode: u8) -> &'static str {
    match mode {
        MODE_HIGH_SPEED_RAIL => "#b91c1c",
        MODE_INTERCITY_RAIL => "#dc0018",
        MODE_REGIONAL_RAIL | MODE_RACK_RAIL => "#1d4ed8",
        MODE_SUBURBAN_RAIL => "#1e3a8a",
        MODE_METRO => "#0095e6",
        MODE_TRAM => "#0284c7",
        MODE_BUS | MODE_COACH | MODE_DEMAND_RESPONSIVE => "#d97706",
        MODE_FERRY => "#0e7490",
        MODE_CABLE_CAR => "#15803d",
        MODE_FUNICULAR => "#166534",
        MODE_FLIGHT => "#0284c7",
        MODE_AIRPORT_PROCESS => "#0f766e",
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
    pub region_id: String,
    pub timezone: String,
    pub rank: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Agency {
    pub id: u32,
    pub name: String,
    pub timezone: String,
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
    pub cell_deg: f32,
    pub cell_keys: Vec<i64>,
    pub cell_offsets: Vec<u32>,
    pub item_ids: Vec<u32>,
}

#[inline(always)]
fn pack_cell_key(r: i32, c: i32) -> i64 {
    ((r as i64) << 32) | ((c as u32) as i64)
}

impl GeoGrid {
    pub fn build<F>(count: usize, coords: F, cell_deg: f32) -> Self
    where
        F: Fn(usize) -> (f32, f32),
    {
        let mut pairs: Vec<(i64, u32)> = Vec::with_capacity(count);
        for i in 0..count {
            let (lat, lon) = coords(i);
            let r = (lat / cell_deg).floor() as i32;
            let c = (lon / cell_deg).floor() as i32;
            pairs.push((pack_cell_key(r, c), i as u32));
        }
        pairs.sort_unstable_by_key(|p| p.0);

        let mut cell_keys = Vec::new();
        let mut cell_offsets = Vec::new();
        let mut item_ids = Vec::with_capacity(count);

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

        Self {
            cell_deg,
            cell_keys,
            cell_offsets,
            item_ids,
        }
    }

    pub fn query_radius<F>(&self, lat: f64, lon: f64, radius_m: f64, coords: F, max_results: usize) -> Vec<(u32, f64)>
    where
        F: Fn(u32) -> (f32, f32),
    {
        if self.cell_keys.is_empty() {
            return Vec::new();
        }
        let deg_lat = (radius_m / 111_000.0) as f32;
        let deg_lon = (radius_m / (111_000.0 * lat.to_radians().cos().abs().max(0.2))) as f32;

        let r0 = ((lat as f32 - deg_lat) / self.cell_deg).floor() as i32;
        let r1 = ((lat as f32 + deg_lat) / self.cell_deg).floor() as i32;
        let c0 = ((lon as f32 - deg_lon) / self.cell_deg).floor() as i32;
        let c1 = ((lon as f32 + deg_lon) / self.cell_deg).floor() as i32;

        let mut results = Vec::with_capacity(max_results * 2);
        for r in r0..=r1 {
            for c in c0..=c1 {
                let key = pack_cell_key(r, c);
                if let Ok(cell) = self.cell_keys.binary_search(&key) {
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
    pub places: Vec<PlaceRecord>,
    pub station_grid: GeoGrid,
    pub bike_grid: GeoGrid,
    pub rank_order: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaceRecord {
    pub id: u32,
    pub name: String,
    pub name_folded: String,
    pub category: String,
    pub locality: String,
    pub locality_folded: String,
    pub region: String,
    pub lat: f32,
    pub lon: f32,
    pub importance: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceSearchHit {
    pub id: u32,
    pub name: String,
    pub category: String,
    pub locality: String,
    pub region: String,
    pub lat: f64,
    pub lon: f64,
    pub importance: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<u32>,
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

    pub fn search_stations(
        &self,
        query: &str,
        user_lat: Option<f64>,
        user_lon: Option<f64>,
        limit: usize,
    ) -> Vec<StationSearchHit> {
        let folded = fold_text(query);
        if folded.is_empty() {
            if let (Some(ulat), Some(ulon)) = (user_lat, user_lon) {
                let near = self.nearest_stations(ulat, ulon, 25_000.0, limit);
                if !near.is_empty() {
                    return near
                        .into_iter()
                        .map(|(id, dist)| {
                            StationSearchHit::from_station(
                                &self.stations[id as usize],
                                Some(dist.round() as u32),
                            )
                        })
                        .collect();
                }
            }
            return self
                .rank_order
                .iter()
                .take(limit)
                .map(|&id| StationSearchHit::from_station(&self.stations[id as usize], None))
                .collect();
        }
        let tokens: Vec<&str> = folded.split_whitespace().collect();
        let space_folded = format!(" {folded}");
        let mut scored: Vec<(i64, u32, Option<u32>)> = Vec::with_capacity(64);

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
            } else if nf.contains(&space_folded) {
                score += 1200;
            }
            if (st.modes_mask & 0x3f) != 0 {
                score += 900;
            }
            let dist_opt = if let (Some(ulat), Some(ulon)) = (user_lat, user_lon) {
                let d = haversine_m(ulat, ulon, st.lat as f64, st.lon as f64);
                if d < 15_000.0 {
                    score += 1500 + ((1.0 - d / 15_000.0) * 2500.0) as i64;
                } else if d < 60_000.0 {
                    score += ((1.0 - d / 60_000.0) * 1200.0) as i64;
                } else if d > 250_000.0 {
                    score -= 1800;
                }
                Some(d.round() as u32)
            } else {
                None
            };
            scored.push((score, st.id, dist_opt));
        }

        scored.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, id, dist)| StationSearchHit::from_station(&self.stations[id as usize], dist))
            .collect()
    }

    pub fn search_places(
        &self,
        query: &str,
        user_lat: Option<f64>,
        user_lon: Option<f64>,
        limit: usize,
    ) -> Vec<PlaceSearchHit> {
        if self.places.is_empty() || limit == 0 {
            return Vec::new();
        }
        let folded = fold_text(query);
        if folded.is_empty() {
            if let (Some(ulat), Some(ulon)) = (user_lat, user_lon) {
                let mut nearby: Vec<(i64, usize, u32)> = Vec::new();
                for (idx, p) in self.places.iter().enumerate() {
                    if p.importance < 70 {
                        continue;
                    }
                    if (p.lat as f64 - ulat).abs() > 0.15 || (p.lon as f64 - ulon).abs() > 0.2 {
                        continue;
                    }
                    let d = haversine_m(ulat, ulon, p.lat as f64, p.lon as f64);
                    if d <= 12_000.0 {
                        let score = (p.importance as i64) * 20 - (d as i64 / 15);
                        nearby.push((score, idx, d.round() as u32));
                    }
                }
                nearby.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
                return nearby
                    .into_iter()
                    .take(limit)
                    .map(|(_, idx, dist)| {
                        let p = &self.places[idx];
                        PlaceSearchHit {
                            id: p.id,
                            name: p.name.clone(),
                            category: p.category.clone(),
                            locality: p.locality.clone(),
                            region: p.region.clone(),
                            lat: ((p.lat as f64) * 100_000.0).round() / 100_000.0,
                            lon: ((p.lon as f64) * 100_000.0).round() / 100_000.0,
                            importance: p.importance,
                            distance_m: Some(dist),
                        }
                    })
                    .collect();
            }
            return self
                .places
                .iter()
                .take(limit)
                .map(|p| PlaceSearchHit {
                    id: p.id,
                    name: p.name.clone(),
                    category: p.category.clone(),
                    locality: p.locality.clone(),
                    region: p.region.clone(),
                    lat: ((p.lat as f64) * 100_000.0).round() / 100_000.0,
                    lon: ((p.lon as f64) * 100_000.0).round() / 100_000.0,
                    importance: p.importance,
                    distance_m: None,
                })
                .collect();
        }

        let tokens: Vec<&str> = folded.split_whitespace().collect();
        let space_folded = format!(" {folded}");
        let mut scored: Vec<(i64, usize, Option<u32>)> = Vec::with_capacity(64);

        for (idx, p) in self.places.iter().enumerate() {
            let nf = &p.name_folded;
            let lf = &p.locality_folded;
            let mut name_hits = 0usize;
            let mut all_ok = true;
            for tok in &tokens {
                if nf.contains(tok) {
                    name_hits += 1;
                } else if !lf.contains(tok) {
                    all_ok = false;
                    break;
                }
            }
            if !all_ok || name_hits == 0 {
                continue;
            }

            let cat_bonus: i64 = match p.category.as_str() {
                "city" => 1600,
                "borough" => 1300,
                "town" => 1100,
                "neighborhood" => 1000,
                "airport" | "university" | "mall" | "museum" | "hospital" => 500,
                _ => 0,
            };
            let mut score = (p.importance as i64) * 40 + cat_bonus + (name_hits as i64) * 350;
            if nf == &folded {
                score += 4200;
            } else if nf.starts_with(&folded) {
                score += 2400;
            } else if nf.contains(&space_folded) {
                score += 2100;
            } else if tokens.len() > 1 && nf.starts_with(tokens[0]) {
                score += 1400;
            }

            let dist_opt = if let (Some(ulat), Some(ulon)) = (user_lat, user_lon) {
                let d = haversine_m(ulat, ulon, p.lat as f64, p.lon as f64);
                if d < 10_000.0 {
                    score += 1400 + ((1.0 - d / 10_000.0) * 2800.0) as i64;
                } else if d < 40_000.0 {
                    score += ((1.0 - d / 40_000.0) * 1400.0) as i64;
                } else if d > 200_000.0 {
                    score -= 2200;
                }
                Some(d.round() as u32)
            } else {
                None
            };

            scored.push((score, idx, dist_opt));
        }

        scored.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, idx, dist)| {
                let p = &self.places[idx];
                PlaceSearchHit {
                    id: p.id,
                    name: p.name.clone(),
                    category: p.category.clone(),
                    locality: p.locality.clone(),
                    region: p.region.clone(),
                    lat: ((p.lat as f64) * 100_000.0).round() / 100_000.0,
                    lon: ((p.lon as f64) * 100_000.0).round() / 100_000.0,
                    importance: p.importance,
                    distance_m: dist,
                }
            })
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
    pub region_id: String,
    pub timezone: String,
    pub rank: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<u32>,
}

impl StationSearchHit {
    pub fn from_station(st: &Station, distance_m: Option<u32>) -> Self {
        Self {
            id: st.id,
            name: st.name.clone(),
            lat: ((st.lat as f64) * 100_000.0).round() / 100_000.0,
            lon: ((st.lon as f64) * 100_000.0).round() / 100_000.0,
            modes_mask: st.modes_mask,
            region_id: st.region_id.clone(),
            timezone: st.timezone.clone(),
            rank: st.rank,
            distance_m,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum FlightModePreference {
    #[default]
    Auto,
    Off,
    Prefer,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct UserFlightSpec {
    pub departure_iata: String,
    pub arrival_iata: String,
    #[serde(default)]
    pub flight_number: Option<String>,
    #[serde(default)]
    pub airline_name: Option<String>,
    pub departure_time_iso: String,
    #[serde(default)]
    pub arrival_time_iso: Option<String>,
    #[serde(default)]
    pub departure_terminal: Option<String>,
    #[serde(default)]
    pub departure_gate: Option<String>,
    #[serde(default)]
    pub arrival_terminal: Option<String>,
    #[serde(default)]
    pub arrival_gate: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct FlightQueryOptions {
    #[serde(default)]
    pub mode: FlightModePreference,
    #[serde(default)]
    pub has_checked_bag: bool,
    #[serde(default)]
    pub trusted_traveler: bool,
    #[serde(default)]
    pub user_flight: Option<UserFlightSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteQueryRequest {
    pub origin: RouteEndpoint,
    pub destination: RouteEndpoint,
    pub departure_time_iso: String,
    #[serde(default)]
    pub flight_options: Option<FlightQueryOptions>,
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
pub struct AirportLiveAlert {
    pub iata: String,
    pub kind: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_delay_min: Option<u32>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AirportWeatherSummary {
    pub icao: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind_kt: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flight_category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed_at_iso: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlightLegMeta {
    pub departure_iata: String,
    pub arrival_iata: String,
    pub departure_airport_name: String,
    pub arrival_airport_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flight_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carrier_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codeshares: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departure_terminal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departure_gate: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departure_gate_coord: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival_terminal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival_gate: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival_gate_coord: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baggage_carousel: Option<String>,
    pub status: String,
    pub schedule_kind: String,
    pub gate_confidence: String,
    pub data_source: String,
    pub is_international: bool,
    pub us_preclearance: bool,
    pub departure_buffer_min: u32,
    pub arrival_buffer_min: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub co2_kg_estimate: Option<u32>,
    pub departure_fids_url: String,
    pub arrival_fids_url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<AirportLiveAlert>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departure_weather: Option<AirportWeatherSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival_weather: Option<AirportWeatherSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_updated_at_iso: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flight_meta: Option<FlightLegMeta>,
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
pub struct PaymentLink {
    pub label: String,
    pub url: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketingInfo {
    pub authority: String,
    pub product_name: String,
    pub currency: String,
    pub regular_fare: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduced_fare: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduced_label: Option<String>,
    pub zones: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zone_tones: Vec<String>,
    pub zones_summary: String,
    pub travel_date: String,
    pub valid_from_iso: String,
    pub valid_until_iso: String,
    pub validity_label: String,
    pub is_estimate: bool,
    pub payment_steps: Vec<String>,
    pub links: Vec<PaymentLink>,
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
    pub fare_estimate: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fare_currency: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticketing: Option<TicketingInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ticketing_segments: Vec<TicketingInfo>,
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
        for lc in ch.to_lowercase() {
            match lc {
                'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
                'ë' | 'è' | 'é' | 'ê' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => out.push('e'),
                'ï' | 'ì' | 'í' | 'î' | 'ĩ' | 'ī' | 'į' | 'ı' => out.push('i'),
                'ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ø' | 'ō' | 'ő' => out.push('o'),
                'ü' | 'ù' | 'ú' | 'û' | 'ũ' | 'ū' | 'ů' | 'ű' | 'ų' => out.push('u'),
                'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
                'ñ' | 'ń' | 'ņ' | 'ň' => out.push('n'),
                'ý' | 'ÿ' => out.push('y'),
                'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => out.push('s'),
                'ź' | 'ż' | 'ž' => out.push('z'),
                'ł' | 'ĺ' | 'ļ' | 'ľ' => out.push('l'),
                'ŕ' | 'ŗ' | 'ř' => out.push('r'),
                'ď' | 'đ' | 'ð' => out.push('d'),
                'ţ' | 'ť' | 'ț' => out.push('t'),
                'ğ' | 'ĝ' | 'ġ' | 'ģ' => out.push('g'),
                'ß' => out.push_str("ss"),
                'æ' => out.push_str("ae"),
                'œ' => out.push_str("oe"),
                'þ' => out.push_str("th"),
                c if c.is_alphanumeric() => out.push(c),
                _ => out.push(' '),
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}
