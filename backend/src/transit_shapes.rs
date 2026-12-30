use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::model::{Itinerary, RouteStopPoint, haversine_m};

const TRANSIT_SHAPES_MAGIC: &[u8; 8] = b"UMSSHP01";

pub const SHAPE_MODE_RAIL: u8 = 0;
pub const SHAPE_MODE_SUBWAY: u8 = 1;
pub const SHAPE_MODE_TRAM: u8 = 2;
pub const SHAPE_MODE_BUS: u8 = 3;
pub const SHAPE_MODE_FERRY: u8 = 4;
pub const SHAPE_MODE_CABLE: u8 = 5;

#[inline(always)]
pub fn shape_mode_group(mode: &str) -> Option<u8> {
    match mode {
        "high_speed_rail" | "intercity_rail" | "regional_rail" | "rack_rail" | "funicular" => {
            Some(SHAPE_MODE_RAIL)
        }
        "suburban_rail" | "metro" => Some(SHAPE_MODE_SUBWAY),
        "tram" => Some(SHAPE_MODE_TRAM),
        "bus" | "coach" | "demand_responsive" => Some(SHAPE_MODE_BUS),
        "ferry" => Some(SHAPE_MODE_FERRY),
        "cable_car" => Some(SHAPE_MODE_CABLE),
        _ => None,
    }
}

#[inline(always)]
pub fn pack_hop_key(mode_group: u8, from_station: u32, to_station: u32) -> u64 {
    ((mode_group as u64) << 56)
        | (((from_station as u64) & 0x0FFF_FFFF) << 28)
        | ((to_station as u64) & 0x0FFF_FFFF)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransitShapeStore {
    pub keys: Vec<u64>,
    pub offsets: Vec<u32>,
    pub lats: Vec<f32>,
    pub lons: Vec<f32>,
}

impl TransitShapeStore {
    pub fn from_hops(mut hops: Vec<(u64, Vec<(f32, f32)>)>) -> Self {
        hops.sort_unstable_by_key(|(k, _)| *k);
        let mut keys = Vec::with_capacity(hops.len());
        let mut offsets = Vec::with_capacity(hops.len() + 1);
        let total_pts: usize = hops.iter().map(|(_, pts)| pts.len()).sum();
        let mut lats = Vec::with_capacity(total_pts);
        let mut lons = Vec::with_capacity(total_pts);
        offsets.push(0u32);

        for (k, pts) in hops {
            if pts.is_empty() {
                continue;
            }
            if keys.last().copied() == Some(k) {
                continue;
            }
            keys.push(k);
            for (lat, lon) in pts {
                lats.push(lat);
                lons.push(lon);
            }
            offsets.push(lats.len() as u32);
        }

        Self {
            keys,
            offsets,
            lats,
            lons,
        }
    }

    pub fn hop_count(&self) -> usize {
        self.keys.len()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let f = File::create(path)
            .map_err(|e| format!("failed to create {}: {e}", path.display()))?;
        let mut w = BufWriter::new(f);
        w.write_all(TRANSIT_SHAPES_MAGIC)
            .map_err(|e| format!("failed to write header: {e}"))?;
        bincode::serialize_into(&mut w, self)
            .map_err(|e| format!("failed to serialize transit shapes: {e}"))?;
        w.flush()
            .map_err(|e| format!("failed to flush transit shapes: {e}"))?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let f = File::open(path)
            .map_err(|e| format!("failed to open {}: {e}", path.display()))?;
        let mut r = BufReader::new(f);
        let mut magic = [0u8; 8];
        r.read_exact(&mut magic)
            .map_err(|e| format!("failed to read magic: {e}"))?;
        if &magic != TRANSIT_SHAPES_MAGIC {
            return Err("invalid transit shapes magic header".to_string());
        }
        bincode::deserialize_from(&mut r)
            .map_err(|e| format!("failed to deserialize transit shapes: {e}"))
    }

    pub fn load_optional(snapshot_dir: &Path, clean_dir: &Path) -> Option<Self> {
        let candidates = [
            snapshot_dir.join("umstieg_transit_shapes.bin"),
            clean_dir.join("umstieg_transit_shapes.bin"),
        ];
        for path in candidates {
            if path.exists() {
                match Self::load(&path) {
                    Ok(store) => {
                        tracing::info!(
                            path = %path.display(),
                            hops = store.keys.len(),
                            points = store.lats.len(),
                            "loaded transit shape store"
                        );
                        return Some(store);
                    }
                    Err(err) => {
                        tracing::warn!(
                            path = %path.display(),
                            error = %err,
                            "failed to load transit shape store"
                        );
                    }
                }
            }
        }
        None
    }

    #[inline(always)]
    fn lookup_exact(&self, mode_group: u8, from_st: u32, to_st: u32) -> Option<(usize, usize)> {
        let key = pack_hop_key(mode_group, from_st, to_st);
        let idx = self.keys.binary_search(&key).ok()?;
        let start = self.offsets[idx] as usize;
        let end = self.offsets[idx + 1] as usize;
        if end > start {
            Some((start, end))
        } else {
            None
        }
    }

    fn lookup_hop(&self, mode_group: u8, from_st: u32, to_st: u32) -> Option<(usize, usize, bool)> {
        if let Some((s, e)) = self.lookup_exact(mode_group, from_st, to_st) {
            return Some((s, e, false));
        }
        if let Some((s, e)) = self.lookup_exact(mode_group, to_st, from_st) {
            return Some((s, e, true));
        }
        let alt_mode = match mode_group {
            SHAPE_MODE_SUBWAY => Some(SHAPE_MODE_RAIL),
            SHAPE_MODE_RAIL => Some(SHAPE_MODE_SUBWAY),
            _ => None,
        };
        if let Some(alt) = alt_mode {
            if let Some((s, e)) = self.lookup_exact(alt, from_st, to_st) {
                return Some((s, e, false));
            }
            if let Some((s, e)) = self.lookup_exact(alt, to_st, from_st) {
                return Some((s, e, true));
            }
        }
        None
    }

    pub fn enhance_itinerary(&self, itinerary: &mut Itinerary) {
        if self.keys.is_empty() {
            return;
        }
        for leg in &mut itinerary.legs {
            let Some(mode_group) = shape_mode_group(&leg.mode) else {
                continue;
            };

            let mut stops: Vec<&RouteStopPoint> =
                Vec::with_capacity(leg.intermediate_stops.len() + 2);
            stops.push(&leg.from);
            for s in &leg.intermediate_stops {
                stops.push(s);
            }
            stops.push(&leg.to);

            if stops.len() < 2 {
                continue;
            }

            let mut new_geom: Vec<[f64; 2]> = Vec::with_capacity(stops.len() * 8);
            new_geom.push([stops[0].lat, stops[0].lon]);
            let mut enhanced = false;

            for w in stops.windows(2) {
                let a = w[0];
                let b = w[1];
                if let (Some(sid_a), Some(sid_b)) = (a.station_id, b.station_id) {
                    if sid_a != sid_b {
                        if let Some((start, end, rev)) = self.lookup_hop(mode_group, sid_a, sid_b) {
                            enhanced = true;
                            if rev {
                                for idx in (start..end).rev() {
                                    push_dedup(
                                        &mut new_geom,
                                        [self.lats[idx] as f64, self.lons[idx] as f64],
                                    );
                                }
                            } else {
                                for idx in start..end {
                                    push_dedup(
                                        &mut new_geom,
                                        [self.lats[idx] as f64, self.lons[idx] as f64],
                                    );
                                }
                            }
                        }
                    }
                }
                push_dedup(&mut new_geom, [b.lat, b.lon]);
            }

            if enhanced && new_geom.len() >= 2 {
                let mut dist_m = 0.0f64;
                for w in new_geom.windows(2) {
                    dist_m += haversine_m(w[0][0], w[0][1], w[1][0], w[1][1]);
                }
                leg.geometry = new_geom;
                if dist_m > 1.0 {
                    leg.distance_m = dist_m.round() as u32;
                }
            }
        }
    }
}

#[inline(always)]
fn push_dedup(out: &mut Vec<[f64; 2]>, pt: [f64; 2]) {
    if let Some(prev) = out.last() {
        if (prev[0] - pt[0]).abs() < 1e-6 && (prev[1] - pt[1]).abs() < 1e-6 {
            return;
        }
    }
    out.push(pt);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Itinerary, RouteStopPoint, TripLeg};

    fn dummy_stop(id: u32, lat: f64, lon: f64) -> RouteStopPoint {
        RouteStopPoint {
            name: format!("S{id}"),
            lat,
            lon,
            time_iso: "2026-12-30T10:00:00+01:00".to_string(),
            station_id: Some(id),
            platform: None,
            is_transfer: None,
        }
    }

    #[test]
    fn enhances_forward_reverse_and_cross_rail_hops() {
        let store = TransitShapeStore::from_hops(vec![
            (
                pack_hop_key(SHAPE_MODE_RAIL, 10, 20),
                vec![(47.30, 8.50), (47.25, 8.55)],
            ),
            (
                pack_hop_key(SHAPE_MODE_RAIL, 30, 20),
                vec![(47.15, 8.48), (47.20, 8.52)],
            ),
        ]);

        let mut it = Itinerary {
            id: "t1".to_string(),
            tag: "Fastest".to_string(),
            summary_title: "S2".to_string(),
            departure_time_iso: "2026-12-30T10:00:00+01:00".to_string(),
            arrival_time_iso: "2026-12-30T10:30:00+01:00".to_string(),
            total_duration_sec: 1800,
            total_walk_sec: 0,
            total_walk_m: 0,
            transfers_count: 0,
            transfers: Vec::new(),
            fare_estimate: 0.0,
            fare_currency: None,
            ticketing: None,
            ticketing_segments: Vec::new(),
            legs: vec![TripLeg {
                id: "l1".to_string(),
                mode: "suburban_rail".to_string(),
                mode_label: "S-Bahn".to_string(),
                line_short_name: Some("S2".to_string()),
                headsign: None,
                operator: None,
                from: dummy_stop(10, 47.37, 8.54),
                to: dummy_stop(30, 47.05, 8.31),
                intermediate_stops: vec![dummy_stop(20, 47.22, 8.57)],
                duration_sec: 1800,
                distance_m: 100,
                geometry: vec![[47.37, 8.54], [47.22, 8.57], [47.05, 8.31]],
                color: "#eb0000".to_string(),
                is_dashed: None,
                notes: None,
                flight_meta: None,
            }],
        };

        store.enhance_itinerary(&mut it);
        let geom = &it.legs[0].geometry;
        assert_eq!(geom.len(), 7);
        assert!((geom[1][0] - 47.30).abs() < 1e-4);
        assert!((geom[4][0] - 47.20).abs() < 1e-4);
        assert!((geom[5][0] - 47.15).abs() < 1e-4);
        assert!(it.legs[0].distance_m > 30_000);
    }
}
