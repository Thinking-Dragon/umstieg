use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::model::{
    AirportLiveAlert, AirportWeatherSummary, FlightLegMeta, FlightModePreference, Itinerary,
    PaymentLink, RouteEndpoint, RouteQueryRequest, RouteStopPoint, TicketingInfo, TransferSegment,
    TransitNetwork, TripLeg, UserFlightSpec, fold_text, haversine_m,
};
use crate::regions::RegionRegistry;
use crate::ticketing::TariffRegistry;
use crate::transfer_patterns::{RealtimeTripDelay, TransferPatternIndex};
use crate::walk_graph::WalkGraph;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AirportsFile {
    airports: Vec<AirportConfig>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AirportBufferDefaults {
    pub dep_domestic_carry_on: u32,
    pub dep_domestic_bag: u32,
    pub dep_intl_carry_on: u32,
    pub dep_intl_bag: u32,
    pub dep_us_preclearance_extra: u32,
    pub arr_domestic_carry_on: u32,
    pub arr_domestic_bag: u32,
    pub arr_intl_carry_on: u32,
    pub arr_intl_bag: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AirportMctDefaults {
    pub dom_to_dom: u32,
    pub dom_to_intl: u32,
    pub intl_to_dom: u32,
    pub intl_to_intl: u32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AirportConfig {
    pub iata: String,
    pub icao: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    pub timezone: String,
    pub region_id: String,
    pub lat: f64,
    pub lon: f64,
    #[serde(default)]
    pub us_preclearance: bool,
    pub fids_url: String,
    #[serde(default)]
    pub transit_station_hints: Vec<String>,
    #[serde(default = "default_terminal_walk_sec")]
    pub terminal_walk_sec: u32,
    pub default_buffers_min: AirportBufferDefaults,
    pub mct_min: AirportMctDefaults,
}

fn default_terminal_walk_sec() -> u32 {
    240
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GateCoord {
    pub gate_ref: String,
    pub terminal: Option<String>,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveFlightRecord {
    pub operating_carrier: String,
    pub flight_number: String,
    pub carrier_name: String,
    pub departure_iata: String,
    pub arrival_iata: String,
    pub scheduled_dep_utc: DateTime<Utc>,
    pub scheduled_arr_utc: DateTime<Utc>,
    pub estimated_dep_utc: Option<DateTime<Utc>>,
    pub estimated_arr_utc: Option<DateTime<Utc>>,
    pub departure_terminal: Option<String>,
    pub departure_gate: Option<String>,
    pub arrival_terminal: Option<String>,
    pub arrival_gate: Option<String>,
    pub baggage_carousel: Option<String>,
    pub status: String,
    pub codeshares: Vec<String>,
    pub data_source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorStatusInfo {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub license: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAirportInfo {
    pub iata: String,
    pub icao: String,
    pub name: String,
    pub city: String,
    pub country_code: String,
    pub timezone: String,
    pub region_id: String,
    pub lat: f64,
    pub lon: f64,
    pub us_preclearance: bool,
    pub fids_url: String,
    pub osm_gate_count: usize,
    pub sample_gates: Vec<String>,
    pub alerts: Vec<AirportLiveAlert>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<AirportWeatherSummary>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAirportsResponse {
    pub updated_at_iso: Option<String>,
    pub connectors: Vec<ConnectorStatusInfo>,
    pub airports: Vec<PublicAirportInfo>,
}

#[derive(Debug, Default, Clone)]
pub struct LiveAviationState {
    pub alerts_by_iata: FxHashMap<String, Vec<AirportLiveAlert>>,
    pub weather_by_icao: FxHashMap<String, AirportWeatherSummary>,
    pub live_flights: Vec<LiveFlightRecord>,
    pub updated_at_iso: Option<String>,
}

pub struct AirportRegistry {
    pub airports: Vec<AirportConfig>,
    by_iata: FxHashMap<String, usize>,
    gates_by_iata: FxHashMap<String, FxHashMap<String, GateCoord>>,
    pub live_state: Arc<RwLock<LiveAviationState>>,
    lh_client_id: Option<String>,
    lh_client_secret: Option<String>,
    afklm_api_key: Option<String>,
}

impl AirportRegistry {
    pub fn load_from_dirs(clean_dir: &Path, snapshot_dir: &Path) -> Self {
        let airports_path = find_file_in_candidates(
            "airports.json",
            &[
                clean_dir.join("airports.json"),
                snapshot_dir.join("airports.json"),
                PathBuf::from("regions/airports.json"),
                PathBuf::from("../regions/airports.json"),
                PathBuf::from("/app/regions/airports.json"),
            ],
        );
        let airports = airports_path
            .and_then(|p| std::fs::read_to_string(&p).ok())
            .and_then(|raw| serde_json::from_str::<AirportsFile>(&raw).ok())
            .map(|f| f.airports)
            .unwrap_or_default();

        let mut by_iata = FxHashMap::default();
        for (idx, ap) in airports.iter().enumerate() {
            by_iata.insert(ap.iata.to_uppercase(), idx);
        }

        let gates_path = find_file_in_candidates(
            "airport_gates.csv",
            &[
                clean_dir.join("airport_gates.csv"),
                snapshot_dir.join("airport_gates.csv"),
                PathBuf::from("datasets/clean/airport_gates.csv"),
                PathBuf::from("../datasets/clean/airport_gates.csv"),
            ],
        );
        let gates_by_iata = gates_path
            .map(|p| load_gates_csv(&p))
            .unwrap_or_default();

        let lh_client_id = std::env::var("UMSTIEG_LH_CLIENT_ID")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let lh_client_secret = std::env::var("UMSTIEG_LH_CLIENT_SECRET")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let afklm_api_key = std::env::var("UMSTIEG_AFKLM_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty());

        Self {
            airports,
            by_iata,
            gates_by_iata,
            live_state: Arc::new(RwLock::new(LiveAviationState::default())),
            lh_client_id,
            lh_client_secret,
            afklm_api_key,
        }
    }

    pub fn by_iata(&self, code: &str) -> Option<&AirportConfig> {
        let key = code.trim().to_uppercase();
        self.by_iata.get(&key).and_then(|&i| self.airports.get(i))
    }

    pub fn lookup_gate(&self, iata: &str, gate_raw: &str) -> Option<GateCoord> {
        let map = self.gates_by_iata.get(&iata.trim().to_uppercase())?;
        let cleaned = gate_raw
            .trim()
            .trim_start_matches("Gate ")
            .trim_start_matches("gate ")
            .trim_start_matches("Porte ")
            .trim()
            .to_uppercase();
        if let Some(g) = map.get(&cleaned) {
            return Some(g.clone());
        }
        let digits_only: String = cleaned.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        map.get(&digits_only).cloned()
    }

    pub fn gate_count(&self, iata: &str) -> usize {
        self.gates_by_iata
            .get(&iata.to_uppercase())
            .map(|m| m.len())
            .unwrap_or(0)
    }

    pub fn sample_gates(&self, iata: &str, limit: usize) -> Vec<String> {
        let Some(map) = self.gates_by_iata.get(&iata.to_uppercase()) else {
            return Vec::new();
        };
        let mut refs: Vec<String> = map.keys().cloned().collect();
        refs.sort();
        refs.into_iter().take(limit).collect()
    }

    pub fn candidate_airports(
        &self,
        lat: f64,
        lon: f64,
        max_km: f64,
        limit: usize,
    ) -> Vec<(&AirportConfig, f64)> {
        let mut scored: Vec<(&AirportConfig, f64)> = self
            .airports
            .iter()
            .filter_map(|ap| {
                let d_km = haversine_m(lat, lon, ap.lat, ap.lon) / 1000.0;
                if d_km <= max_km {
                    Some((ap, d_km))
                } else {
                    None
                }
            })
            .collect();
        scored.sort_by(|a, b| a.1.total_cmp(&b.1));
        scored.truncate(limit);
        scored
    }

    pub fn resolve_airport_station(
        &self,
        net: &TransitNetwork,
        ap: &AirportConfig,
    ) -> Option<RouteEndpoint> {
        for hint in &ap.transit_station_hints {
            let hf = fold_text(hint);
            if let Some(st) = net.stations.iter().find(|s| s.name_folded == hf) {
                return Some(RouteEndpoint {
                    label: st.name.clone(),
                    lat: st.lat as f64,
                    lon: st.lon as f64,
                    station_id: Some(st.id),
                });
            }
            if let Some(st) = net.stations.iter().find(|s| {
                s.name_folded.contains(&hf)
                    && haversine_m(ap.lat, ap.lon, s.lat as f64, s.lon as f64) <= 6_000.0
            }) {
                return Some(RouteEndpoint {
                    label: st.name.clone(),
                    lat: st.lat as f64,
                    lon: st.lon as f64,
                    station_id: Some(st.id),
                });
            }
        }
        let near = net.nearest_stations(ap.lat, ap.lon, 3_500.0, 1);
        near.first().map(|&(sid, _)| {
            let st = &net.stations[sid as usize];
            RouteEndpoint {
                label: st.name.clone(),
                lat: st.lat as f64,
                lon: st.lon as f64,
                station_id: Some(st.id),
            }
        })
    }

    pub fn connectors_status(&self) -> Vec<ConnectorStatusInfo> {
        vec![
            ConnectorStatusInfo {
                id: "ourairports_osm".to_string(),
                name: "OurAirports + OpenStreetMap Gates".to_string(),
                enabled: true,
                license: "CC0 / ODbL (Commercial OK)".to_string(),
                capabilities: vec![
                    "airports".to_string(),
                    "osm_gate_coords".to_string(),
                    "buffers".to_string(),
                ],
            },
            ConnectorStatusInfo {
                id: "faa_nas".to_string(),
                name: "FAA NAS Airport Status".to_string(),
                enabled: true,
                license: "US Gov Public Domain (Commercial OK)".to_string(),
                capabilities: vec!["ground_stops".to_string(), "airport_delays".to_string()],
            },
            ConnectorStatusInfo {
                id: "noaa_metar".to_string(),
                name: "NOAA Aviation Weather Center METAR".to_string(),
                enabled: true,
                license: "US Gov Public Domain (Commercial OK)".to_string(),
                capabilities: vec!["live_weather".to_string(), "flight_category".to_string()],
            },
            ConnectorStatusInfo {
                id: "avinor_xml".to_string(),
                name: "Avinor Norway Open Flight XML".to_string(),
                enabled: true,
                license: "Open Attribution (Commercial OK)".to_string(),
                capabilities: vec!["fids_schedules".to_string(), "live_gates".to_string()],
            },
            ConnectorStatusInfo {
                id: "lufthansa_open_api".to_string(),
                name: "Lufthansa / SWISS Open API".to_string(),
                enabled: self.lh_client_id.is_some() && self.lh_client_secret.is_some(),
                license: "Free Developer API (Commercial OK)".to_string(),
                capabilities: vec![
                    "schedules".to_string(),
                    "live_status".to_string(),
                    "live_gates".to_string(),
                ],
            },
            ConnectorStatusInfo {
                id: "airfrance_klm_open".to_string(),
                name: "Air France-KLM Open Data API".to_string(),
                enabled: self.afklm_api_key.is_some(),
                license: "Free Developer API (Commercial OK)".to_string(),
                capabilities: vec![
                    "schedules".to_string(),
                    "live_status".to_string(),
                    "live_gates".to_string(),
                ],
            },
        ]
    }

    pub fn public_airports_response(&self) -> PublicAirportsResponse {
        let state = self.live_state.read().clone();
        let airports = self
            .airports
            .iter()
            .map(|ap| PublicAirportInfo {
                iata: ap.iata.clone(),
                icao: ap.icao.clone(),
                name: ap.name.clone(),
                city: ap.city.clone(),
                country_code: ap.country_code.clone(),
                timezone: ap.timezone.clone(),
                region_id: ap.region_id.clone(),
                lat: ap.lat,
                lon: ap.lon,
                us_preclearance: ap.us_preclearance,
                fids_url: ap.fids_url.clone(),
                osm_gate_count: self.gate_count(&ap.iata),
                sample_gates: self.sample_gates(&ap.iata, 8),
                alerts: state
                    .alerts_by_iata
                    .get(&ap.iata)
                    .cloned()
                    .unwrap_or_default(),
                weather: state.weather_by_icao.get(&ap.icao).cloned(),
            })
            .collect();
        PublicAirportsResponse {
            updated_at_iso: state.updated_at_iso,
            connectors: self.connectors_status(),
            airports,
        }
    }

    pub async fn refresh_live_feeds(&self) {
        let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("Umstieg/1.0 (+https://github.com/Thinking-Dragon/umstieg)")
            .build()
        else {
            return;
        };

        let icaos: Vec<String> = self.airports.iter().map(|a| a.icao.clone()).collect();
        let (faa_alerts, noaa_weather) = tokio::join!(
            fetch_faa_nas_alerts(&client),
            fetch_noaa_metar(&client, &icaos)
        );

        let mut live_flights = Vec::new();
        if let (Some(cid), Some(csec)) = (&self.lh_client_id, &self.lh_client_secret) {
            if let Ok(lh) = fetch_lufthansa_hub_flights(&client, cid, csec, &self.airports).await {
                live_flights.extend(lh);
            }
        }
        if let Some(af_key) = &self.afklm_api_key {
            if let Ok(af) = fetch_afklm_flights(&client, af_key, &self.airports).await {
                live_flights.extend(af);
            }
        }
        for ap in &self.airports {
            if ap.country_code == "NO" {
                if let Ok(av) = fetch_avinor_airport_flights(&client, &ap.iata).await {
                    live_flights.extend(av);
                }
            }
        }

        let mut guard = self.live_state.write();
        if let Ok(alerts) = faa_alerts {
            guard.alerts_by_iata = alerts;
        }
        if let Ok(wx) = noaa_weather {
            guard.weather_by_icao = wx;
        }
        if !live_flights.is_empty() {
            guard.live_flights = live_flights;
        }
        guard.updated_at_iso = Some(Utc::now().to_rfc3339());
        info!(
            faa_airports = guard.alerts_by_iata.len(),
            metar_airports = guard.weather_by_icao.len(),
            live_flights = guard.live_flights.len(),
            "refreshed free commercial aviation feeds"
        );
    }

    pub fn spawn_background_sync(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let reg = self.clone();
        tokio::spawn(async move {
            reg.refresh_live_feeds().await;
            let mut interval = tokio::time::interval(Duration::from_secs(300));
            interval.tick().await;
            loop {
                interval.tick().await;
                reg.refresh_live_feeds().await;
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compose_flight_itineraries(
        &self,
        net: &TransitNetwork,
        tp_index: &TransferPatternIndex,
        walk_graph: Option<&WalkGraph>,
        regions: &RegionRegistry,
        tariffs: &TariffRegistry,
        req: &RouteQueryRequest,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Vec<Itinerary> {
        if self.airports.is_empty() {
            return Vec::new();
        }
        let opts = req.flight_options.clone().unwrap_or_default();
        if opts.mode == FlightModePreference::Off && opts.user_flight.is_none() {
            return Vec::new();
        }

        let direct_km = haversine_m(
            req.origin.lat,
            req.origin.lon,
            req.destination.lat,
            req.destination.lon,
        ) / 1000.0;
        let orig_region = regions.region_for_coords(req.origin.lat, req.origin.lon).map(|r| r.id.as_str());
        let dest_region = regions.region_for_coords(req.destination.lat, req.destination.lon).map(|r| r.id.as_str());
        let cross_region = orig_region.is_some() && dest_region.is_some() && orig_region != dest_region;

        let should_run = opts.user_flight.is_some()
            || opts.mode == FlightModePreference::Prefer
            || direct_km >= 180.0
            || (cross_region && direct_km >= 120.0);
        if !should_run {
            return Vec::new();
        }

        let query_dep_utc = parse_query_utc(
            &req.departure_time_iso,
            orig_region
                .and_then(|rid| regions.regions.iter().find(|r| r.id == rid))
                .map(|r| r.timezone.as_str())
                .unwrap_or("UTC"),
        );

        let live_snap = self.live_state.read().clone();

        if let Some(uf) = &opts.user_flight {
            if let Some(it) = self.build_user_flight_itinerary(
                net,
                tp_index,
                walk_graph,
                tariffs,
                req,
                uf,
                opts.has_checked_bag,
                opts.trusted_traveler,
                query_dep_utc,
                &live_snap,
                rt_delays,
            ) {
                return vec![it];
            }
            return Vec::new();
        }

        let orig_aps = self.candidate_airports(req.origin.lat, req.origin.lon, 150.0, 3);
        let dest_aps = self.candidate_airports(req.destination.lat, req.destination.lon, 150.0, 3);
        if orig_aps.is_empty() || dest_aps.is_empty() {
            return Vec::new();
        }

        let mut results: Vec<Itinerary> = Vec::new();
        let mut seen_pairs: Vec<(String, String)> = Vec::new();

        for (dep_ap, _) in &orig_aps {
            for (arr_ap, _) in &dest_aps {
                if dep_ap.iata == arr_ap.iata {
                    continue;
                }
                let air_km = haversine_m(dep_ap.lat, dep_ap.lon, arr_ap.lat, arr_ap.lon) / 1000.0;
                if air_km < 120.0 {
                    continue;
                }
                if seen_pairs.iter().any(|p| p.0 == dep_ap.iata && p.1 == arr_ap.iata) {
                    continue;
                }
                seen_pairs.push((dep_ap.iata.clone(), arr_ap.iata.clone()));

                let matching_live: Vec<&LiveFlightRecord> = live_snap
                    .live_flights
                    .iter()
                    .filter(|f| {
                        f.departure_iata == dep_ap.iata
                            && f.arrival_iata == arr_ap.iata
                            && f.scheduled_dep_utc >= query_dep_utc
                            && f.scheduled_dep_utc <= query_dep_utc + ChronoDuration::hours(18)
                    })
                    .take(2)
                    .collect();

                if !matching_live.is_empty() {
                    for lf in matching_live {
                        if let Some(it) = self.compose_single_flight(
                            net,
                            tp_index,
                            walk_graph,
                            tariffs,
                            req,
                            dep_ap,
                            arr_ap,
                            opts.has_checked_bag,
                            opts.trusted_traveler,
                            query_dep_utc,
                            Some(lf.estimated_dep_utc.unwrap_or(lf.scheduled_dep_utc)),
                            Some(lf.estimated_arr_utc.unwrap_or(lf.scheduled_arr_utc)),
                            Some(lf.flight_number.clone()),
                            Some(lf.carrier_name.clone()),
                            lf.codeshares.clone(),
                            lf.departure_terminal.clone(),
                            lf.departure_gate.clone(),
                            lf.arrival_terminal.clone(),
                            lf.arrival_gate.clone(),
                            lf.baggage_carousel.clone(),
                            lf.status.clone(),
                            "live_connector".to_string(),
                            if lf.departure_gate.is_some() {
                                "confirmed".to_string()
                            } else {
                                "tbd".to_string()
                            },
                            lf.data_source.clone(),
                            &live_snap,
                            rt_delays,
                        ) {
                            results.push(it);
                        }
                    }
                } else if let Some(it) = self.compose_single_flight(
                    net,
                    tp_index,
                    walk_graph,
                    tariffs,
                    req,
                    dep_ap,
                    arr_ap,
                    opts.has_checked_bag,
                    opts.trusted_traveler,
                    query_dep_utc,
                    None,
                    None,
                    None,
                    None,
                    Vec::new(),
                    None,
                    None,
                    None,
                    None,
                    None,
                    "scheduled_estimate".to_string(),
                    "estimated_corridor".to_string(),
                    "tbd".to_string(),
                    "Umstieg Air Corridor + FAA NAS / NOAA METAR".to_string(),
                    &live_snap,
                    rt_delays,
                ) {
                    results.push(it);
                }
            }
        }

        results.sort_by_key(|it| it.total_duration_sec);
        results.truncate(3);
        for (idx, it) in results.iter_mut().enumerate() {
            it.id = format!("flight-itinerary-{}", idx + 1);
            if idx == 0 {
                it.tag = "Flight".to_string();
            } else {
                it.tag = "Alt Airport".to_string();
            }
        }
        results
    }

    #[allow(clippy::too_many_arguments)]
    fn build_user_flight_itinerary(
        &self,
        net: &TransitNetwork,
        tp_index: &TransferPatternIndex,
        walk_graph: Option<&WalkGraph>,
        tariffs: &TariffRegistry,
        req: &RouteQueryRequest,
        uf: &UserFlightSpec,
        has_checked_bag: bool,
        trusted_traveler: bool,
        query_dep_utc: DateTime<Utc>,
        live_snap: &LiveAviationState,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Option<Itinerary> {
        let dep_ap = self.by_iata(&uf.departure_iata)?;
        let arr_ap = self.by_iata(&uf.arrival_iata)?;
        let dep_utc = parse_query_utc(&uf.departure_time_iso, &dep_ap.timezone);
        let air_km = haversine_m(dep_ap.lat, dep_ap.lon, arr_ap.lat, arr_ap.lon) / 1000.0;
        let est_block_min = estimate_block_minutes(air_km);
        let arr_utc = uf
            .arrival_time_iso
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| parse_query_utc(s, &arr_ap.timezone))
            .filter(|&a| a > dep_utc + ChronoDuration::minutes(20))
            .unwrap_or_else(|| dep_utc + ChronoDuration::minutes(est_block_min as i64));

        let live_match = uf.flight_number.as_deref().and_then(|fnum| {
            let norm = fnum.replace(' ', "").to_uppercase();
            live_snap.live_flights.iter().find(|lf| {
                lf.flight_number.replace(' ', "").to_uppercase() == norm
                    && lf.departure_iata == dep_ap.iata
                    && lf.arrival_iata == arr_ap.iata
            })
        });

        let dep_term = uf
            .departure_terminal
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| live_match.and_then(|m| m.departure_terminal.clone()));
        let dep_gate = uf
            .departure_gate
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| live_match.and_then(|m| m.departure_gate.clone()));
        let arr_term = uf
            .arrival_terminal
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| live_match.and_then(|m| m.arrival_terminal.clone()));
        let arr_gate = uf
            .arrival_gate
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| live_match.and_then(|m| m.arrival_gate.clone()));

        let gate_conf = if live_match.and_then(|m| m.departure_gate.as_ref()).is_some() {
            "confirmed".to_string()
        } else if dep_gate.is_some() {
            "user_entered".to_string()
        } else {
            "tbd".to_string()
        };

        let mut it = self.compose_single_flight(
            net,
            tp_index,
            walk_graph,
            tariffs,
            req,
            dep_ap,
            arr_ap,
            has_checked_bag,
            trusted_traveler,
            query_dep_utc.min(dep_utc - ChronoDuration::hours(6)),
            Some(dep_utc),
            Some(arr_utc),
            uf.flight_number
                .clone()
                .filter(|s| !s.trim().is_empty()),
            uf.airline_name
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| live_match.map(|m| m.carrier_name.clone())),
            live_match.map(|m| m.codeshares.clone()).unwrap_or_default(),
            dep_term,
            dep_gate,
            arr_term,
            arr_gate,
            live_match.and_then(|m| m.baggage_carousel.clone()),
            live_match
                .map(|m| m.status.clone())
                .unwrap_or_else(|| "scheduled".to_string()),
            "user_flight".to_string(),
            gate_conf,
            live_match
                .map(|m| format!("Your Flight + {}", m.data_source))
                .unwrap_or_else(|| "Your Flight + FAA NAS / NOAA METAR".to_string()),
            live_snap,
            rt_delays,
        )?;
        it.id = "flight-user-1".to_string();
        it.tag = "My Flight".to_string();
        Some(it)
    }

    #[allow(clippy::too_many_arguments)]
    fn compose_single_flight(
        &self,
        net: &TransitNetwork,
        tp_index: &TransferPatternIndex,
        walk_graph: Option<&WalkGraph>,
        tariffs: &TariffRegistry,
        req: &RouteQueryRequest,
        dep_ap: &AirportConfig,
        arr_ap: &AirportConfig,
        has_checked_bag: bool,
        trusted_traveler: bool,
        query_dep_utc: DateTime<Utc>,
        fixed_flight_dep_utc: Option<DateTime<Utc>>,
        fixed_flight_arr_utc: Option<DateTime<Utc>>,
        flight_number: Option<String>,
        carrier_name: Option<String>,
        codeshares: Vec<String>,
        departure_terminal: Option<String>,
        departure_gate: Option<String>,
        arrival_terminal: Option<String>,
        arrival_gate: Option<String>,
        baggage_carousel: Option<String>,
        status: String,
        schedule_kind: String,
        gate_confidence: String,
        data_source: String,
        live_snap: &LiveAviationState,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Option<Itinerary> {
        let dep_tz: Tz = dep_ap.timezone.parse().unwrap_or(chrono_tz::UTC);
        let arr_tz: Tz = arr_ap.timezone.parse().unwrap_or(chrono_tz::UTC);

        let is_international = dep_ap.country_code != arr_ap.country_code;
        let us_preclearance = dep_ap.us_preclearance && arr_ap.country_code == "US";

        let mut alerts: Vec<AirportLiveAlert> = Vec::new();
        if let Some(a) = live_snap.alerts_by_iata.get(&dep_ap.iata) {
            alerts.extend(a.iter().cloned());
        }
        if let Some(a) = live_snap.alerts_by_iata.get(&arr_ap.iata) {
            alerts.extend(a.iter().cloned());
        }
        let dep_delay_min: u32 = live_snap
            .alerts_by_iata
            .get(&dep_ap.iata)
            .map(|list| list.iter().filter_map(|a| a.avg_delay_min).max().unwrap_or(0))
            .unwrap_or(0);

        let (dep_buf_min, arr_buf_min) = compute_buffers_min(
            dep_ap,
            arr_ap,
            is_international,
            us_preclearance,
            has_checked_bag,
            trusted_traveler,
        );

        let dep_station_ep = self.resolve_airport_station(net, dep_ap)?;
        let arr_station_ep = self.resolve_airport_station(net, arr_ap)?;

        let orig_to_dep_ap_m = haversine_m(
            req.origin.lat,
            req.origin.lon,
            dep_station_ep.lat,
            dep_station_ep.lon,
        );
        let arr_ap_to_dest_m = haversine_m(
            arr_station_ep.lat,
            arr_station_ep.lon,
            req.destination.lat,
            req.destination.lon,
        );

        let mut access_it: Option<Itinerary> = None;
        let flight_dep_utc: DateTime<Utc>;

        if let Some(fdep) = fixed_flight_dep_utc {
            flight_dep_utc = fdep;
            let arrive_airport_deadline = fdep - ChronoDuration::minutes(dep_buf_min as i64);
            if orig_to_dep_ap_m > 450.0 {
                let earliest = (arrive_airport_deadline - ChronoDuration::hours(4)).max(query_dep_utc);
                access_it = tp_index.query_arrive_by(
                    net,
                    &req.origin,
                    &dep_station_ep,
                    arrive_airport_deadline,
                    earliest,
                    &dep_ap.timezone,
                    rt_delays,
                );
            }
        } else {
            let access_arr_utc = if orig_to_dep_ap_m > 450.0 {
                let access_req = RouteQueryRequest {
                    origin: req.origin.clone(),
                    destination: dep_station_ep.clone(),
                    departure_time_iso: query_dep_utc.with_timezone(&dep_tz).to_rfc3339(),
                    flight_options: None,
                };
                let mut cands = tp_index.route(net, &access_req, rt_delays);
                if let Some(first) = cands.drain(..).next() {
                    let arr_dt = DateTime::parse_from_rfc3339(&first.arrival_time_iso)
                        .ok()
                        .map(|d| d.with_timezone(&Utc))
                        .unwrap_or(query_dep_utc + ChronoDuration::minutes(35));
                    access_it = Some(first);
                    arr_dt
                } else {
                    query_dep_utc + ChronoDuration::minutes(30)
                }
            } else {
                query_dep_utc
            };
            let earliest_takeoff = access_arr_utc + ChronoDuration::minutes(dep_buf_min as i64);
            flight_dep_utc = ceil_to_15_min(earliest_takeoff);
        }

        let air_dist_m = haversine_m(dep_ap.lat, dep_ap.lon, arr_ap.lat, arr_ap.lon);
        let air_km = air_dist_m / 1000.0;
        let block_min = estimate_block_minutes(air_km);
        let flight_arr_utc = fixed_flight_arr_utc
            .unwrap_or_else(|| flight_dep_utc + ChronoDuration::minutes(block_min as i64));
        let flight_dur_sec = (flight_arr_utc - flight_dep_utc).num_seconds().max(1200) as u32;

        let egress_start_utc = flight_arr_utc + ChronoDuration::minutes(arr_buf_min as i64);
        let mut egress_it: Option<Itinerary> = None;
        if arr_ap_to_dest_m > 450.0 {
            let egress_req = RouteQueryRequest {
                origin: arr_station_ep.clone(),
                destination: req.destination.clone(),
                departure_time_iso: egress_start_utc.with_timezone(&arr_tz).to_rfc3339(),
                flight_options: None,
            };
            let mut cands = tp_index.route(net, &egress_req, rt_delays);
            egress_it = cands.drain(..).next();
        }

        if schedule_kind != "user_flight" {
            if orig_to_dep_ap_m > 1200.0 && access_it.is_none() {
                return None;
            }
            if arr_ap_to_dest_m > 1200.0 && egress_it.is_none() {
                return None;
            }
        }

        let mut ticketing_segments: Vec<TicketingInfo> = Vec::new();
        if let Some(ref mut a_it) = access_it {
            if let Some(wg) = walk_graph {
                wg.enhance_itinerary(a_it);
            }
            tariffs.attach_ticketing(a_it);
            if let Some(t) = a_it.ticketing.clone() {
                ticketing_segments.push(t);
            }
        }
        if let Some(ref mut e_it) = egress_it {
            if let Some(wg) = walk_graph {
                wg.enhance_itinerary(e_it);
            }
            tariffs.attach_ticketing(e_it);
        }

        let dep_gate_coord = departure_gate
            .as_deref()
            .and_then(|g| self.lookup_gate(&dep_ap.iata, g));
        let arr_gate_coord = arrival_gate
            .as_deref()
            .and_then(|g| self.lookup_gate(&arr_ap.iata, g));

        let dep_gate_lat = dep_gate_coord.as_ref().map(|g| g.lat).unwrap_or(dep_ap.lat);
        let dep_gate_lon = dep_gate_coord.as_ref().map(|g| g.lon).unwrap_or(dep_ap.lon);
        let arr_gate_lat = arr_gate_coord.as_ref().map(|g| g.lat).unwrap_or(arr_ap.lat);
        let arr_gate_lon = arr_gate_coord.as_ref().map(|g| g.lon).unwrap_or(arr_ap.lon);

        let dep_terminal_eff = departure_terminal.clone().or_else(|| {
            dep_gate_coord
                .as_ref()
                .and_then(|g| g.terminal.clone())
                .filter(|t| !t.is_empty())
        });
        let arr_terminal_eff = arrival_terminal.clone().or_else(|| {
            arr_gate_coord
                .as_ref()
                .and_then(|g| g.terminal.clone())
                .filter(|t| !t.is_empty())
        });

        let mut legs: Vec<TripLeg> = Vec::new();
        let mut transfers: Vec<TransferSegment> = Vec::new();
        let mut total_walk_sec: u32 = 0;
        let mut total_walk_m: u32 = 0;

        let dep_proc_start_utc = if let Some(ref a_it) = access_it {
            total_walk_sec += a_it.total_walk_sec;
            total_walk_m += a_it.total_walk_m;
            legs.extend(a_it.legs.iter().cloned());
            transfers.extend(a_it.transfers.iter().cloned());
            DateTime::parse_from_rfc3339(&a_it.arrival_time_iso)
                .ok()
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or(flight_dep_utc - ChronoDuration::minutes(dep_buf_min as i64))
        } else {
            flight_dep_utc - ChronoDuration::minutes(dep_buf_min as i64)
        };

        let dep_proc_dur_s = (flight_dep_utc - dep_proc_start_utc)
            .num_seconds()
            .max((dep_buf_min * 60) as i64) as u32;
        let dep_proc_walk_m = haversine_m(
            dep_station_ep.lat,
            dep_station_ep.lon,
            dep_gate_lat,
            dep_gate_lon,
        )
        .round()
        .clamp(120.0, 2500.0) as u32;

        let dep_proc_note = {
            let mut parts: Vec<&str> = Vec::new();
            if has_checked_bag {
                parts.push("Bag drop");
            }
            parts.push("Security screening");
            if us_preclearance {
                parts.push("US CBP Preclearance");
            } else if is_international {
                parts.push("Passport control");
            }
            if trusted_traveler {
                parts.push("FastTrack / NEXUS");
            }
            parts.join(" · ")
        };

        let dep_gate_label = format_gate_platform(dep_terminal_eff.as_deref(), departure_gate.as_deref());
        let arr_gate_label = format_gate_platform(arr_terminal_eff.as_deref(), arrival_gate.as_deref());

        legs.push(TripLeg {
            id: String::new(),
            mode: "airport_process".to_string(),
            mode_label: "Airport Check-in".to_string(),
            line_short_name: Some(dep_ap.iata.clone()),
            headsign: Some(if us_preclearance {
                "Security & US Preclearance".to_string()
            } else if is_international {
                "International Departures".to_string()
            } else {
                "Departures & Security".to_string()
            }),
            operator: Some(dep_ap.name.clone()),
            from: RouteStopPoint {
                name: dep_station_ep.label.clone(),
                lat: dep_station_ep.lat,
                lon: dep_station_ep.lon,
                time_iso: dep_proc_start_utc.with_timezone(&dep_tz).to_rfc3339(),
                station_id: dep_station_ep.station_id,
                platform: None,
                is_transfer: Some(true),
            },
            to: RouteStopPoint {
                name: format!("{} ({})", dep_ap.name, dep_ap.iata),
                lat: dep_gate_lat,
                lon: dep_gate_lon,
                time_iso: flight_dep_utc.with_timezone(&dep_tz).to_rfc3339(),
                station_id: None,
                platform: dep_gate_label.clone(),
                is_transfer: Some(true),
            },
            intermediate_stops: Vec::new(),
            duration_sec: dep_proc_dur_s,
            distance_m: dep_proc_walk_m,
            geometry: vec![
                [dep_station_ep.lat, dep_station_ep.lon],
                [dep_gate_lat, dep_gate_lon],
            ],
            color: "#0f766e".to_string(),
            is_dashed: Some(true),
            notes: Some(dep_proc_note),
            flight_meta: None,
        });

        let co2_kg = ((air_km * if air_km > 1500.0 { 0.092 } else { 0.118 }).round() as u32).max(18);
        let flight_line = flight_number
            .clone()
            .unwrap_or_else(|| format!("{}→{}", dep_ap.iata, arr_ap.iata));
        let dep_weather = live_snap.weather_by_icao.get(&dep_ap.icao).cloned();
        let arr_weather = live_snap.weather_by_icao.get(&arr_ap.icao).cloned();

        let effective_status = if dep_delay_min >= 15 && status == "scheduled_estimate" {
            format!("airport_delay_+{}m", dep_delay_min)
        } else {
            status
        };

        let flight_meta = FlightLegMeta {
            departure_iata: dep_ap.iata.clone(),
            arrival_iata: arr_ap.iata.clone(),
            departure_airport_name: dep_ap.name.clone(),
            arrival_airport_name: arr_ap.name.clone(),
            flight_number: flight_number.clone(),
            carrier_name: carrier_name.clone(),
            codeshares,
            departure_terminal: dep_terminal_eff,
            departure_gate: departure_gate.clone(),
            departure_gate_coord: dep_gate_coord.as_ref().map(|g| [g.lat, g.lon]),
            arrival_terminal: arr_terminal_eff,
            arrival_gate: arrival_gate.clone(),
            arrival_gate_coord: arr_gate_coord.as_ref().map(|g| [g.lat, g.lon]),
            baggage_carousel,
            status: effective_status,
            schedule_kind: schedule_kind.clone(),
            gate_confidence,
            data_source,
            is_international,
            us_preclearance,
            departure_buffer_min: dep_buf_min,
            arrival_buffer_min: arr_buf_min,
            co2_kg_estimate: Some(co2_kg),
            departure_fids_url: dep_ap.fids_url.clone(),
            arrival_fids_url: arr_ap.fids_url.clone(),
            alerts,
            departure_weather: dep_weather,
            arrival_weather: arr_weather,
            live_updated_at_iso: live_snap.updated_at_iso.clone(),
        };

        let arc_geom = great_circle_arc(dep_gate_lat, dep_gate_lon, arr_gate_lat, arr_gate_lon, 64);

        legs.push(TripLeg {
            id: String::new(),
            mode: "flight".to_string(),
            mode_label: "Flight".to_string(),
            line_short_name: Some(flight_line.clone()),
            headsign: Some(format!("{} ({})", arr_ap.city, arr_ap.iata)),
            operator: carrier_name.clone().or_else(|| {
                Some(if schedule_kind == "estimated_corridor" {
                    "Direct Air Corridor (Estimate)".to_string()
                } else {
                    "Commercial Flight".to_string()
                })
            }),
            from: RouteStopPoint {
                name: format!("{} ({})", dep_ap.name, dep_ap.iata),
                lat: dep_gate_lat,
                lon: dep_gate_lon,
                time_iso: flight_dep_utc.with_timezone(&dep_tz).to_rfc3339(),
                station_id: None,
                platform: dep_gate_label,
                is_transfer: Some(true),
            },
            to: RouteStopPoint {
                name: format!("{} ({})", arr_ap.name, arr_ap.iata),
                lat: arr_gate_lat,
                lon: arr_gate_lon,
                time_iso: flight_arr_utc.with_timezone(&arr_tz).to_rfc3339(),
                station_id: None,
                platform: arr_gate_label.clone(),
                is_transfer: Some(true),
            },
            intermediate_stops: Vec::new(),
            duration_sec: flight_dur_sec,
            distance_m: air_dist_m.round() as u32,
            geometry: arc_geom,
            color: "#0284c7".to_string(),
            is_dashed: None,
            notes: Some(if schedule_kind == "estimated_corridor" {
                "Estimated block time — enter your flight for exact times & gate pin".to_string()
            } else {
                format!("~{} kg CO2 est.", co2_kg)
            }),
            flight_meta: Some(flight_meta),
        });

        let arr_proc_end_utc = if let Some(ref e_it) = egress_it {
            DateTime::parse_from_rfc3339(&e_it.departure_time_iso)
                .ok()
                .map(|d| d.with_timezone(&Utc))
                .filter(|&dt| dt >= egress_start_utc)
                .unwrap_or(egress_start_utc)
        } else {
            egress_start_utc
        };
        let arr_proc_dur_s = (arr_proc_end_utc - flight_arr_utc)
            .num_seconds()
            .max((arr_buf_min * 60) as i64) as u32;
        let arr_proc_walk_m = haversine_m(
            arr_gate_lat,
            arr_gate_lon,
            arr_station_ep.lat,
            arr_station_ep.lon,
        )
        .round()
        .clamp(120.0, 2500.0) as u32;

        let arr_proc_note = {
            let mut parts: Vec<&str> = vec!["Deplane"];
            if is_international && !us_preclearance {
                parts.push("Immigration & Customs");
            }
            if has_checked_bag {
                parts.push("Baggage claim");
            }
            parts.push("Walk to transit");
            parts.join(" · ")
        };

        legs.push(TripLeg {
            id: String::new(),
            mode: "airport_process".to_string(),
            mode_label: "Airport Arrival".to_string(),
            line_short_name: Some(arr_ap.iata.clone()),
            headsign: Some(if is_international && !us_preclearance {
                "Customs & Arrivals".to_string()
            } else {
                "Arrivals & Transit Access".to_string()
            }),
            operator: Some(arr_ap.name.clone()),
            from: RouteStopPoint {
                name: format!("{} ({})", arr_ap.name, arr_ap.iata),
                lat: arr_gate_lat,
                lon: arr_gate_lon,
                time_iso: flight_arr_utc.with_timezone(&arr_tz).to_rfc3339(),
                station_id: None,
                platform: arr_gate_label,
                is_transfer: Some(true),
            },
            to: RouteStopPoint {
                name: arr_station_ep.label.clone(),
                lat: arr_station_ep.lat,
                lon: arr_station_ep.lon,
                time_iso: arr_proc_end_utc.with_timezone(&arr_tz).to_rfc3339(),
                station_id: arr_station_ep.station_id,
                platform: None,
                is_transfer: Some(egress_it.is_some()),
            },
            intermediate_stops: Vec::new(),
            duration_sec: arr_proc_dur_s,
            distance_m: arr_proc_walk_m,
            geometry: vec![
                [arr_gate_lat, arr_gate_lon],
                [arr_station_ep.lat, arr_station_ep.lon],
            ],
            color: "#0f766e".to_string(),
            is_dashed: Some(true),
            notes: Some(arr_proc_note),
            flight_meta: None,
        });

        let final_arr_utc = if let Some(ref e_it) = egress_it {
            total_walk_sec += e_it.total_walk_sec;
            total_walk_m += e_it.total_walk_m;
            legs.extend(e_it.legs.iter().cloned());
            transfers.extend(e_it.transfers.iter().cloned());
            DateTime::parse_from_rfc3339(&e_it.arrival_time_iso)
                .ok()
                .map(|d| d.with_timezone(&Utc))
                .unwrap_or(arr_proc_end_utc + ChronoDuration::seconds(e_it.total_duration_sec as i64))
        } else {
            arr_proc_end_utc
        };

        let travel_date = flight_dep_utc
            .with_timezone(&dep_tz)
            .format("%Y-%m-%d")
            .to_string();
        let gf_url = format!(
            "https://www.google.com/travel/flights?q=Flights+from+{}+to+{}+on+{}",
            dep_ap.iata, arr_ap.iata, travel_date
        );
        ticketing_segments.push(TicketingInfo {
            authority: format!("Air Corridor {} → {}", dep_ap.iata, arr_ap.iata),
            product_name: if let Some(ref fn_str) = flight_number {
                format!("Flight {} (Airline Ticket)", fn_str)
            } else {
                format!("Direct Flight {} → {}", dep_ap.iata, arr_ap.iata)
            },
            currency: "USD".to_string(),
            regular_fare: 0.0,
            reduced_fare: None,
            reduced_label: None,
            zones: vec![dep_ap.iata.clone(), arr_ap.iata.clone()],
            zone_tones: vec!["sky".to_string(), "sky".to_string()],
            zones_summary: format!("{} → {}", dep_ap.iata, arr_ap.iata),
            travel_date,
            valid_from_iso: flight_dep_utc.with_timezone(&dep_tz).to_rfc3339(),
            valid_until_iso: flight_arr_utc.with_timezone(&arr_tz).to_rfc3339(),
            validity_label: if us_preclearance {
                "Airline ticket required · US CBP Preclearance at departure".to_string()
            } else if is_international {
                "Airline ticket required · Passport & customs".to_string()
            } else {
                "Airline ticket required · Domestic flight".to_string()
            },
            is_estimate: true,
            payment_steps: vec![
                "Book directly with the operating airline or compare schedules via the link below.".to_string(),
                "Check live gate assignments on the official airport departures board 3-4h before takeoff.".to_string(),
            ],
            links: vec![
                PaymentLink {
                    label: format!("{} Live Departures", dep_ap.iata),
                    url: dep_ap.fids_url.clone(),
                    kind: "info".to_string(),
                },
                PaymentLink {
                    label: format!("{} Arrivals Board", arr_ap.iata),
                    url: arr_ap.fids_url.clone(),
                    kind: "info".to_string(),
                },
                PaymentLink {
                    label: "Check Fares on Google Flights".to_string(),
                    url: gf_url,
                    kind: "buy".to_string(),
                },
            ],
        });
        if let Some(ref e_it) = egress_it {
            if let Some(t) = e_it.ticketing.clone() {
                ticketing_segments.push(t);
            }
        }

        for (i, leg) in legs.iter_mut().enumerate() {
            leg.id = format!("leg-{}", i + 1);
        }
        if let Some(last) = legs.last_mut() {
            last.to.is_transfer = None;
        }

        let first_dep_iso = legs.first()?.from.time_iso.clone();
        let last_arr_iso = legs.last()?.to.time_iso.clone();
        let first_dep_utc = DateTime::parse_from_rfc3339(&first_dep_iso)
            .ok()
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or(dep_proc_start_utc);
        let total_duration_sec = (final_arr_utc - first_dep_utc).num_seconds().max(1800) as u32;

        let transit_legs_count = legs
            .iter()
            .filter(|l| l.mode != "walk" && l.mode != "airport_process")
            .count() as u32;

        let primary_ticketing = ticketing_segments.first().cloned();
        let fare_estimate = primary_ticketing.as_ref().map(|t| t.regular_fare).unwrap_or(0.0);
        let fare_currency = primary_ticketing.as_ref().map(|t| t.currency.clone());

        let summary_title = format!("{} → {} ({})", dep_ap.iata, arr_ap.iata, flight_line);

        Some(Itinerary {
            id: "flight-itinerary-1".to_string(),
            tag: "Flight".to_string(),
            summary_title,
            departure_time_iso: first_dep_iso,
            arrival_time_iso: last_arr_iso,
            total_duration_sec,
            total_walk_sec,
            total_walk_m,
            transfers_count: transit_legs_count.saturating_sub(1),
            legs,
            transfers,
            fare_estimate,
            fare_currency,
            ticketing: primary_ticketing,
            ticketing_segments,
        })
    }
}

fn find_file_in_candidates(_label: &str, candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|p| p.exists()).cloned()
}

fn load_gates_csv(path: &Path) -> FxHashMap<String, FxHashMap<String, GateCoord>> {
    let mut out: FxHashMap<String, FxHashMap<String, GateCoord>> = FxHashMap::default();
    let Ok(file) = File::open(path) else {
        return out;
    };
    let reader = BufReader::new(file);
    for (idx, line_res) in reader.lines().enumerate() {
        let Ok(line) = line_res else {
            continue;
        };
        if idx == 0 || line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 5 {
            continue;
        }
        let iata = cols[0].trim().trim_matches('"').to_uppercase();
        let gate_ref = cols[1].trim().trim_matches('"').to_uppercase();
        let term = cols[2].trim().trim_matches('"');
        let Ok(lat) = cols[3].trim().parse::<f64>() else {
            continue;
        };
        let Ok(lon) = cols[4].trim().parse::<f64>() else {
            continue;
        };
        if iata.is_empty() || gate_ref.is_empty() {
            continue;
        }
        out.entry(iata).or_default().insert(
            gate_ref.clone(),
            GateCoord {
                gate_ref,
                terminal: if term.is_empty() {
                    None
                } else {
                    Some(term.to_string())
                },
                lat,
                lon,
            },
        );
    }
    out
}

fn parse_query_utc(iso: &str, fallback_tz: &str) -> DateTime<Utc> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(iso) {
        return dt.with_timezone(&Utc);
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(iso, "%Y-%m-%dT%H:%M:%S") {
        let tz: Tz = fallback_tz.parse().unwrap_or(chrono_tz::UTC);
        if let Some(local) = tz.from_local_datetime(&naive).earliest() {
            return local.with_timezone(&Utc);
        }
    }
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(iso, "%Y-%m-%dT%H:%M") {
        let tz: Tz = fallback_tz.parse().unwrap_or(chrono_tz::UTC);
        if let Some(local) = tz.from_local_datetime(&naive).earliest() {
            return local.with_timezone(&Utc);
        }
    }
    Utc::now()
}

fn ceil_to_15_min(dt: DateTime<Utc>) -> DateTime<Utc> {
    let mins = dt.minute();
    let rem = mins % 15;
    let add = if rem == 0 && dt.second() == 0 {
        0
    } else {
        15 - rem
    };
    dt.with_second(0)
        .and_then(|d| d.with_nanosecond(0))
        .unwrap_or(dt)
        + ChronoDuration::minutes(add as i64)
}

fn estimate_block_minutes(air_km: f64) -> u32 {
    let cruise_kmh = if air_km < 600.0 {
        650.0
    } else if air_km < 2500.0 {
        790.0
    } else {
        845.0
    };
    let taxi_climb_min = if air_km < 600.0 { 32.0 } else { 40.0 };
    ((air_km / cruise_kmh) * 60.0 + taxi_climb_min).round() as u32
}

fn compute_buffers_min(
    dep_ap: &AirportConfig,
    arr_ap: &AirportConfig,
    is_international: bool,
    us_preclearance: bool,
    has_checked_bag: bool,
    trusted_traveler: bool,
) -> (u32, u32) {
    let b_dep = &dep_ap.default_buffers_min;
    let mut dep = match (is_international, has_checked_bag) {
        (false, false) => b_dep.dep_domestic_carry_on,
        (false, true) => b_dep.dep_domestic_bag,
        (true, false) => b_dep.dep_intl_carry_on,
        (true, true) => b_dep.dep_intl_bag,
    };
    if us_preclearance {
        dep = dep.saturating_add(b_dep.dep_us_preclearance_extra);
    }
    if trusted_traveler {
        dep = dep.saturating_sub(15).max(45);
    }

    let b_arr = &arr_ap.default_buffers_min;
    let arr_is_dom_like = !is_international || us_preclearance;
    let arr = match (arr_is_dom_like, has_checked_bag) {
        (true, false) => b_arr.arr_domestic_carry_on,
        (true, true) => b_arr.arr_domestic_bag,
        (false, false) => b_arr.arr_intl_carry_on,
        (false, true) => b_arr.arr_intl_bag,
    };
    (dep, arr)
}

fn format_gate_platform(terminal: Option<&str>, gate: Option<&str>) -> Option<String> {
    match (terminal.filter(|s| !s.is_empty()), gate.filter(|s| !s.is_empty())) {
        (Some(t), Some(g)) => Some(format!("T{} · Gate {}", t, g)),
        (None, Some(g)) => Some(format!("Gate {}", g)),
        (Some(t), None) => Some(format!("Terminal {}", t)),
        (None, None) => None,
    }
}

pub fn great_circle_arc(
    lat1_deg: f64,
    lon1_deg: f64,
    lat2_deg: f64,
    lon2_deg: f64,
    steps: usize,
) -> Vec<[f64; 2]> {
    let steps = steps.max(2);
    let lat1 = lat1_deg.to_radians();
    let lon1 = lon1_deg.to_radians();
    let lat2 = lat2_deg.to_radians();
    let lon2 = lon2_deg.to_radians();

    let v1 = [lat1.cos() * lon1.cos(), lat1.cos() * lon1.sin(), lat1.sin()];
    let v2 = [lat2.cos() * lon2.cos(), lat2.cos() * lon2.sin(), lat2.sin()];
    let dot = (v1[0] * v2[0] + v1[1] * v2[1] + v1[2] * v2[2]).clamp(-1.0, 1.0);
    let omega = dot.acos();

    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        let (x, y, z) = if omega < 1e-6 {
            (
                v1[0] + t * (v2[0] - v1[0]),
                v1[1] + t * (v2[1] - v1[1]),
                v1[2] + t * (v2[2] - v1[2]),
            )
        } else {
            let sin_o = omega.sin();
            let a = ((1.0 - t) * omega).sin() / sin_o;
            let b = (t * omega).sin() / sin_o;
            (
                a * v1[0] + b * v2[0],
                a * v1[1] + b * v2[1],
                a * v1[2] + b * v2[2],
            )
        };
        let lat = z.atan2((x * x + y * y).sqrt()).to_degrees();
        let lon = y.atan2(x).to_degrees();
        pts.push([lat, lon]);
    }
    pts
}

fn extract_xml_blocks<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut blocks = Vec::new();
    let mut rest = xml;
    while let Some(s) = rest.find(&open) {
        let after = &rest[s + open.len()..];
        if let Some(e) = after.find(&close) {
            blocks.push(&after[..e]);
            rest = &after[e + close.len()..];
        } else {
            break;
        }
    }
    blocks
}

fn extract_xml_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let s = block.find(&open)?;
    let after = &block[s + open.len()..];
    let e = after.find(&close)?;
    let v = after[..e].trim();
    if v.is_empty() {
        None
    } else {
        Some(v.to_string())
    }
}

fn parse_faa_minutes(text: &str) -> Option<u32> {
    let lower = text.to_lowercase();
    let mut total = 0u32;
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    for i in 0..tokens.len() {
        if let Ok(n) = tokens[i].parse::<u32>() {
            if let Some(unit) = tokens.get(i + 1) {
                if unit.starts_with("hour") {
                    total += n * 60;
                } else if unit.starts_with("min") {
                    total += n;
                }
            }
        }
    }
    if total > 0 { Some(total) } else { None }
}

async fn fetch_faa_nas_alerts(
    client: &reqwest::Client,
) -> Result<FxHashMap<String, Vec<AirportLiveAlert>>, String> {
    let resp = client
        .get("https://nasstatus.faa.gov/api/airport-status-information")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let xml = resp.text().await.map_err(|e| e.to_string())?;
    let mut map: FxHashMap<String, Vec<AirportLiveAlert>> = FxHashMap::default();

    for blk in extract_xml_blocks(&xml, "Ground_Delay") {
        let Some(arpt) = extract_xml_tag(blk, "ARPT") else {
            continue;
        };
        let reason = extract_xml_tag(blk, "Reason").unwrap_or_else(|| "traffic".to_string());
        let avg = extract_xml_tag(blk, "Avg");
        let avg_min = avg.as_deref().and_then(parse_faa_minutes);
        let summary = match &avg {
            Some(a) => format!("Ground Delay Program: avg {a} ({reason})"),
            None => format!("Ground Delay Program ({reason})"),
        };
        map.entry(arpt.clone()).or_default().push(AirportLiveAlert {
            iata: arpt,
            kind: "ground_delay".to_string(),
            summary,
            avg_delay_min: avg_min,
            source: "FAA NAS".to_string(),
        });
    }

    for blk in extract_xml_blocks(&xml, "Program") {
        let Some(arpt) = extract_xml_tag(blk, "ARPT") else {
            continue;
        };
        let reason = extract_xml_tag(blk, "Reason").unwrap_or_else(|| "ATC".to_string());
        let end = extract_xml_tag(blk, "End_Time");
        let summary = match end {
            Some(et) => format!("Ground Stop until {et} ({reason})"),
            None => format!("Ground Stop ({reason})"),
        };
        map.entry(arpt.clone()).or_default().push(AirportLiveAlert {
            iata: arpt,
            kind: "ground_stop".to_string(),
            summary,
            avg_delay_min: Some(45),
            source: "FAA NAS".to_string(),
        });
    }

    for blk in extract_xml_blocks(&xml, "Delay") {
        let Some(arpt) = extract_xml_tag(blk, "ARPT") else {
            continue;
        };
        let reason = extract_xml_tag(blk, "Reason").unwrap_or_else(|| "operations".to_string());
        let min_s = extract_xml_tag(blk, "Min");
        let max_s = extract_xml_tag(blk, "Max");
        let avg_min = min_s.as_deref().and_then(parse_faa_minutes);
        let summary = match (min_s, max_s) {
            (Some(mn), Some(mx)) => format!("Airport Delay: {mn}–{mx} ({reason})"),
            (Some(mn), None) => format!("Airport Delay: {mn} ({reason})"),
            _ => format!("Airport Delay ({reason})"),
        };
        map.entry(arpt.clone()).or_default().push(AirportLiveAlert {
            iata: arpt,
            kind: "delay".to_string(),
            summary,
            avg_delay_min: avg_min,
            source: "FAA NAS".to_string(),
        });
    }

    Ok(map)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NoaaMetarRow {
    icao_id: Option<String>,
    temp: Option<f64>,
    wspd: Option<f64>,
    flt_cat: Option<String>,
    wx_string: Option<String>,
    report_time: Option<String>,
}

async fn fetch_noaa_metar(
    client: &reqwest::Client,
    icaos: &[String],
) -> Result<FxHashMap<String, AirportWeatherSummary>, String> {
    if icaos.is_empty() {
        return Ok(FxHashMap::default());
    }
    let ids = icaos.join(",");
    let url = format!("https://aviationweather.gov/api/data/metar?ids={ids}&format=json");
    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("NOAA METAR HTTP {}", resp.status()));
    }
    let rows: Vec<NoaaMetarRow> = resp.json().await.map_err(|e| e.to_string())?;
    let mut out: FxHashMap<String, AirportWeatherSummary> = FxHashMap::default();
    for r in rows {
        let Some(icao) = r.icao_id else {
            continue;
        };
        out.insert(
            icao.clone(),
            AirportWeatherSummary {
                icao,
                temp_c: r.temp,
                wind_kt: r.wspd.map(|w| w.round() as u32),
                flight_category: r.flt_cat,
                weather_text: r.wx_string.filter(|s| !s.trim().is_empty()),
                observed_at_iso: r.report_time,
                source: "NOAA AWC".to_string(),
            },
        );
    }
    Ok(out)
}

async fn fetch_avinor_airport_flights(
    client: &reqwest::Client,
    airport_iata: &str,
) -> Result<Vec<LiveFlightRecord>, String> {
    let url = format!(
        "https://asrv.avinor.no/XmlFeed/v1.0?TimeFrom=1&TimeTo=12&airport={}",
        airport_iata.to_uppercase()
    );
    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    let xml = resp.text().await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for blk in extract_xml_blocks(&xml, "flight") {
        let arr_dep = extract_xml_tag(blk, "arr_dep").unwrap_or_default();
        if arr_dep != "D" {
            continue;
        }
        let Some(fid) = extract_xml_tag(blk, "flight_id") else {
            continue;
        };
        let Some(other_iata) = extract_xml_tag(blk, "airport") else {
            continue;
        };
        let Some(sched_s) = extract_xml_tag(blk, "schedule_time") else {
            continue;
        };
        let Ok(sched_dep) = DateTime::parse_from_rfc3339(&sched_s) else {
            continue;
        };
        let sched_dep_utc = sched_dep.with_timezone(&Utc);
        let airline = extract_xml_tag(blk, "airline").unwrap_or_else(|| fid.chars().take(2).collect());
        let gate = extract_xml_tag(blk, "gate");
        let belt = extract_xml_tag(blk, "belt");
        out.push(LiveFlightRecord {
            operating_carrier: airline.clone(),
            flight_number: fid,
            carrier_name: airline,
            departure_iata: airport_iata.to_uppercase(),
            arrival_iata: other_iata.to_uppercase(),
            scheduled_dep_utc: sched_dep_utc,
            scheduled_arr_utc: sched_dep_utc + ChronoDuration::minutes(95),
            estimated_dep_utc: None,
            estimated_arr_utc: None,
            departure_terminal: None,
            departure_gate: gate,
            arrival_terminal: None,
            arrival_gate: None,
            baggage_carousel: belt,
            status: "scheduled".to_string(),
            codeshares: Vec::new(),
            data_source: "Avinor Open XML".to_string(),
        });
    }
    Ok(out)
}

#[derive(Debug, Deserialize)]
struct LhTokenResp {
    access_token: String,
}

async fn fetch_lufthansa_hub_flights(
    client: &reqwest::Client,
    client_id: &str,
    client_secret: &str,
    airports: &[AirportConfig],
) -> Result<Vec<LiveFlightRecord>, String> {
    let token_resp = client
        .post("https://api.lufthansa.com/v1/oauth/token")
        .form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("grant_type", "client_credentials"),
        ])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !token_resp.status().is_success() {
        return Err(format!("Lufthansa token HTTP {}", token_resp.status()));
    }
    let tok: LhTokenResp = token_resp.json().await.map_err(|e| e.to_string())?;
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let mut out = Vec::new();
    let ch_hubs: Vec<&str> = airports
        .iter()
        .filter(|a| a.country_code == "CH")
        .map(|a| a.iata.as_str())
        .collect();
    let na_hubs: Vec<&str> = airports
        .iter()
        .filter(|a| a.country_code == "CA" || a.country_code == "US")
        .map(|a| a.iata.as_str())
        .collect();

    for &orig in &ch_hubs {
        for &dest in &na_hubs {
            let url = format!(
                "https://api.lufthansa.com/v1/operations/schedules/{orig}/{dest}/{today}?directFlights=1"
            );
            let Ok(res) = client
                .get(&url)
                .bearer_auth(&tok.access_token)
                .header("Accept", "application/json")
                .send()
                .await
            else {
                continue;
            };
            if !res.status().is_success() {
                continue;
            }
            if let Ok(val) = res.json::<serde_json::Value>().await {
                if let Some(scheds) = val
                    .pointer("/ScheduleResource/Schedule")
                    .and_then(|v| v.as_array())
                {
                    for s in scheds.iter().take(4) {
                        if let Some(rec) = parse_lh_schedule_item(s, orig, dest) {
                            out.push(rec);
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

fn parse_lh_schedule_item(
    item: &serde_json::Value,
    orig: &str,
    dest: &str,
) -> Option<LiveFlightRecord> {
    let fl = item.get("Flight")?;
    let dep_str = fl.pointer("/Departure/ScheduledTimeUTC/DateTime")?.as_str()?;
    let arr_str = fl.pointer("/Arrival/ScheduledTimeUTC/DateTime")?.as_str()?;
    let dep_utc = parse_query_utc(dep_str, "UTC");
    let arr_utc = parse_query_utc(arr_str, "UTC");
    let carrier = fl
        .pointer("/OperatingCarrier/AirlineID")
        .or_else(|| fl.pointer("/MarketingCarrier/AirlineID"))
        .and_then(|v| v.as_str())
        .unwrap_or("LX")
        .to_string();
    let num = fl
        .pointer("/OperatingCarrier/FlightNumber")
        .or_else(|| fl.pointer("/MarketingCarrier/FlightNumber"))
        .and_then(|v| v.as_str().map(|s| s.to_string()).or_else(|| v.as_u64().map(|n| n.to_string())))
        .unwrap_or_default();
    let dep_term = fl
        .pointer("/Departure/Terminal/Name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let arr_term = fl
        .pointer("/Arrival/Terminal/Name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    Some(LiveFlightRecord {
        operating_carrier: carrier.clone(),
        flight_number: format!("{carrier} {num}"),
        carrier_name: if carrier == "LX" {
            "SWISS".to_string()
        } else {
            carrier
        },
        departure_iata: orig.to_string(),
        arrival_iata: dest.to_string(),
        scheduled_dep_utc: dep_utc,
        scheduled_arr_utc: arr_utc,
        estimated_dep_utc: None,
        estimated_arr_utc: None,
        departure_terminal: dep_term,
        departure_gate: None,
        arrival_terminal: arr_term,
        arrival_gate: None,
        baggage_carousel: None,
        status: "scheduled".to_string(),
        codeshares: Vec::new(),
        data_source: "Lufthansa / SWISS Open API".to_string(),
    })
}

async fn fetch_afklm_flights(
    client: &reqwest::Client,
    api_key: &str,
    _airports: &[AirportConfig],
) -> Result<Vec<LiveFlightRecord>, String> {
    let start = Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let end = (Utc::now() + ChronoDuration::hours(12))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let url = format!(
        "https://api.airfranceklm.com/opendata/flightstatus/?startRange={start}&endRange={end}&pageSize=50"
    );
    let resp = client
        .get(&url)
        .header("API-Key", api_key)
        .header("Accept", "application/hal+json")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        warn!("Air France-KLM API returned HTTP {}", resp.status());
        return Ok(Vec::new());
    }
    let val: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(arr) = val.get("operationalFlights").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(legs) = item.get("flightLegs").and_then(|v| v.as_array()) else {
                continue;
            };
            let Some(leg) = legs.first() else {
                continue;
            };
            let Some(orig) = leg
                .pointer("/departureInformation/airport/code")
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let Some(dest) = leg
                .pointer("/arrivalInformation/airport/code")
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let Some(dep_s) = leg
                .pointer("/departureInformation/times/scheduled")
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let Some(arr_s) = leg
                .pointer("/arrivalInformation/times/scheduled")
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let carrier = item
                .pointer("/airline/code")
                .and_then(|v| v.as_str())
                .unwrap_or("AF")
                .to_string();
            let fnum = item
                .get("flightNumber")
                .and_then(|v| v.as_u64().map(|n| n.to_string()).or_else(|| v.as_str().map(|s| s.to_string())))
                .unwrap_or_default();
            let dep_gate = leg
                .pointer("/departureInformation/airport/places/gateNumber/0")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let dep_term = leg
                .pointer("/departureInformation/airport/places/terminalCode")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            out.push(LiveFlightRecord {
                operating_carrier: carrier.clone(),
                flight_number: format!("{carrier} {fnum}"),
                carrier_name: if carrier == "AF" {
                    "Air France".to_string()
                } else if carrier == "KL" {
                    "KLM".to_string()
                } else {
                    carrier
                },
                departure_iata: orig.to_uppercase(),
                arrival_iata: dest.to_uppercase(),
                scheduled_dep_utc: parse_query_utc(dep_s, "UTC"),
                scheduled_arr_utc: parse_query_utc(arr_s, "UTC"),
                estimated_dep_utc: leg
                    .pointer("/departureInformation/times/latestPublished")
                    .and_then(|v| v.as_str())
                    .map(|s| parse_query_utc(s, "UTC")),
                estimated_arr_utc: leg
                    .pointer("/arrivalInformation/times/latestPublished")
                    .and_then(|v| v.as_str())
                    .map(|s| parse_query_utc(s, "UTC")),
                departure_terminal: dep_term,
                departure_gate: dep_gate,
                arrival_terminal: leg
                    .pointer("/arrivalInformation/airport/places/terminalCode")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                arrival_gate: leg
                    .pointer("/arrivalInformation/airport/places/gateNumber/0")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                baggage_carousel: leg
                    .pointer("/arrivalInformation/airport/places/baggageBelt/0")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                status: item
                    .get("flightStatusPublic")
                    .and_then(|v| v.as_str())
                    .unwrap_or("scheduled")
                    .to_lowercase(),
                codeshares: Vec::new(),
                data_source: "Air France-KLM Open Data".to_string(),
            });
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlightLookupRequest {
    pub flight_number: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub departure_iata: Option<String>,
    #[serde(default)]
    pub arrival_iata: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlightLookupResponse {
    pub found_live: bool,
    pub flight_number: String,
    pub carrier_iata: String,
    pub airline_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departure_iata: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival_iata: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departure_time_iso: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival_time_iso: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_duration_min: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departure_terminal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub departure_gate: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival_terminal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrival_gate: Option<String>,
    pub status: String,
    pub data_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookedFlightLegInput {
    #[serde(default)]
    pub flight_number: String,
    pub departure_iata: String,
    pub arrival_iata: String,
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
    #[serde(default)]
    pub booking_ref: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiLegFlightRouteRequest {
    pub origin: RouteEndpoint,
    pub destination: RouteEndpoint,
    pub flights: Vec<BookedFlightLegInput>,
    #[serde(default)]
    pub has_checked_bag: bool,
    #[serde(default)]
    pub trusted_traveler: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoverValidation {
    pub after_leg_index: usize,
    pub from_iata: String,
    pub to_iata: String,
    pub layover_min: i64,
    pub mct_min: u32,
    pub status: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiLegFlightRouteResponse {
    pub query_id: String,
    pub computed_at_iso: String,
    pub layovers: Vec<LayoverValidation>,
    pub itineraries: Vec<Itinerary>,
}

fn carrier_from_flight_number(raw: &str) -> (String, String, String) {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let carrier: String = cleaned.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let code = if carrier.len() >= 2 {
        carrier[..2].to_string()
    } else {
        cleaned.chars().take(2).collect()
    };
    let name = match code.as_str() {
        "LX" => "SWISS",
        "LH" => "Lufthansa",
        "OS" => "Austrian Airlines",
        "SN" => "Brussels Airlines",
        "AC" => "Air Canada",
        "WS" => "WestJet",
        "PD" => "Porter Airlines",
        "TS" => "Air Transat",
        "AF" => "Air France",
        "KL" => "KLM",
        "BA" => "British Airways",
        "UA" => "United Airlines",
        "DL" => "Delta Air Lines",
        "AA" => "American Airlines",
        "B6" => "JetBlue",
        "AS" => "Alaska Airlines",
        "DY" => "Norwegian",
        "SK" => "SAS",
        "EK" => "Emirates",
        "QR" => "Qatar Airways",
        "TK" => "Turkish Airlines",
        "IB" => "Iberia",
        "AZ" => "ITA Airways",
        "TP" => "TAP Air Portugal",
        "EI" => "Aer Lingus",
        "FI" => "Icelandair",
        _ => "Commercial Airline",
    };
    (cleaned, code, name.to_string())
}

impl AirportRegistry {
    pub fn lookup_flight(&self, req: &FlightLookupRequest) -> FlightLookupResponse {
        let (cleaned_fn, carrier_iata, airline_name) = carrier_from_flight_number(&req.flight_number);
        let live = self.live_state.read();
        if !cleaned_fn.is_empty() {
            if let Some(rec) = live
                .live_flights
                .iter()
                .find(|f| f.flight_number.to_ascii_uppercase() == cleaned_fn)
            {
                let dep_tz: Tz = self
                    .by_iata(&rec.departure_iata)
                    .and_then(|a| a.timezone.parse().ok())
                    .unwrap_or(chrono_tz::UTC);
                let arr_tz: Tz = self
                    .by_iata(&rec.arrival_iata)
                    .and_then(|a| a.timezone.parse().ok())
                    .unwrap_or(chrono_tz::UTC);
                let dep_dt = rec.estimated_dep_utc.unwrap_or(rec.scheduled_dep_utc);
                let arr_dt = rec.estimated_arr_utc.unwrap_or(rec.scheduled_arr_utc);
                let dur_min = ((arr_dt - dep_dt).num_minutes().max(25)) as u32;
                return FlightLookupResponse {
                    found_live: true,
                    flight_number: rec.flight_number.clone(),
                    carrier_iata: rec.operating_carrier.clone(),
                    airline_name: if rec.carrier_name.is_empty() {
                        airline_name
                    } else {
                        rec.carrier_name.clone()
                    },
                    departure_iata: Some(rec.departure_iata.clone()),
                    arrival_iata: Some(rec.arrival_iata.clone()),
                    departure_time_iso: Some(dep_dt.with_timezone(&dep_tz).to_rfc3339()),
                    arrival_time_iso: Some(arr_dt.with_timezone(&arr_tz).to_rfc3339()),
                    estimated_duration_min: Some(dur_min),
                    departure_terminal: rec.departure_terminal.clone(),
                    departure_gate: rec.departure_gate.clone(),
                    arrival_terminal: rec.arrival_terminal.clone(),
                    arrival_gate: rec.arrival_gate.clone(),
                    status: rec.status.clone(),
                    data_source: rec.data_source.clone(),
                };
            }
        }
        drop(live);

        let dep_iata = req
            .departure_iata
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty());
        let arr_iata = req
            .arrival_iata
            .as_deref()
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty());
        let est_min = match (
            dep_iata.as_deref().and_then(|c| self.by_iata(c)),
            arr_iata.as_deref().and_then(|c| self.by_iata(c)),
        ) {
            (Some(d), Some(a)) => {
                let km = haversine_m(d.lat, d.lon, a.lat, a.lon) / 1000.0;
                Some(estimate_block_minutes(km))
            }
            _ => None,
        };

        FlightLookupResponse {
            found_live: false,
            flight_number: cleaned_fn,
            carrier_iata,
            airline_name,
            departure_iata: dep_iata,
            arrival_iata: arr_iata,
            departure_time_iso: None,
            arrival_time_iso: None,
            estimated_duration_min: est_min,
            departure_terminal: None,
            departure_gate: None,
            arrival_terminal: None,
            arrival_gate: None,
            status: "manual_schedule".to_string(),
            data_source: "Carrier Registry + Great-Circle Estimate".to_string(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compose_multi_leg_flight_itineraries(
        &self,
        network: &TransitNetwork,
        tp_index: &TransferPatternIndex,
        walk_graph: Option<&WalkGraph>,
        regions: &RegionRegistry,
        tariffs: &TariffRegistry,
        req: &MultiLegFlightRouteRequest,
        rt_delays: &FxHashMap<u32, RealtimeTripDelay>,
    ) -> Result<(Vec<LayoverValidation>, Vec<Itinerary>), String> {
        if req.flights.is_empty() || req.flights.len() > 6 {
            return Err("provide between 1 and 6 consecutive flight legs".to_string());
        }

        struct ResolvedFlight<'a> {
            input: &'a BookedFlightLegInput,
            dep_ap: &'a AirportConfig,
            arr_ap: &'a AirportConfig,
            dep_utc: DateTime<Utc>,
            arr_utc: DateTime<Utc>,
            dep_tz: Tz,
            arr_tz: Tz,
            air_km: f64,
            is_international: bool,
            us_preclearance: bool,
        }

        let mut resolved: Vec<ResolvedFlight> = Vec::with_capacity(req.flights.len());
        for fl in &req.flights {
            let dep_ap = self
                .by_iata(&fl.departure_iata)
                .ok_or_else(|| format!("unknown departure airport IATA: {}", fl.departure_iata))?;
            let arr_ap = self
                .by_iata(&fl.arrival_iata)
                .ok_or_else(|| format!("unknown arrival airport IATA: {}", fl.arrival_iata))?;
            if dep_ap.iata == arr_ap.iata {
                return Err(format!("flight departure and arrival airport cannot both be {}", dep_ap.iata));
            }
            let dep_tz: Tz = dep_ap.timezone.parse().unwrap_or(chrono_tz::UTC);
            let arr_tz: Tz = arr_ap.timezone.parse().unwrap_or(chrono_tz::UTC);
            let dep_utc = parse_query_utc(&fl.departure_time_iso, &dep_ap.timezone);
            let air_km = haversine_m(dep_ap.lat, dep_ap.lon, arr_ap.lat, arr_ap.lon) / 1000.0;
            let block_min = estimate_block_minutes(air_km);
            let mut arr_utc = fl
                .arrival_time_iso
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| parse_query_utc(s, &arr_ap.timezone))
                .unwrap_or_else(|| dep_utc + ChronoDuration::minutes(block_min as i64));
            if arr_utc <= dep_utc {
                arr_utc += ChronoDuration::days(1);
            }
            let is_international = dep_ap.country_code != arr_ap.country_code;
            let us_preclearance = dep_ap.us_preclearance && arr_ap.country_code == "US";
            resolved.push(ResolvedFlight {
                input: fl,
                dep_ap,
                arr_ap,
                dep_utc,
                arr_utc,
                dep_tz,
                arr_tz,
                air_km,
                is_international,
                us_preclearance,
            });
        }

        let mut layovers: Vec<LayoverValidation> = Vec::new();
        let mut inter_airport_transfers: Vec<Option<Itinerary>> = vec![None; resolved.len().saturating_sub(1)];

        let airport_ep = |ap: &AirportConfig| -> RouteEndpoint {
            self.resolve_airport_station(network, ap).unwrap_or(RouteEndpoint {
                label: format!("{} ({})", ap.name, ap.iata),
                lat: ap.lat,
                lon: ap.lon,
                station_id: None,
            })
        };

        for i in 0..resolved.len().saturating_sub(1) {
            let cur = &resolved[i];
            let next = &resolved[i + 1];
            let layover_min = (next.dep_utc - cur.arr_utc).num_minutes();
            let same_ap = cur.arr_ap.iata == next.dep_ap.iata;
            if same_ap {
                let mut mct_min = match (cur.is_international, next.is_international) {
                    (false, false) => cur.arr_ap.mct_min.dom_to_dom.max(35),
                    (false, true) => cur.arr_ap.mct_min.dom_to_intl.max(50),
                    (true, false) => cur.arr_ap.mct_min.intl_to_dom.max(55),
                    (true, true) => cur.arr_ap.mct_min.intl_to_intl.max(55),
                };
                if next.us_preclearance {
                    mct_min += 20;
                }
                let (status, message) = if layover_min < 15 {
                    (
                        "invalid".to_string(),
                        format!(
                            "Negative or impossible {} min connection at {}",
                            layover_min, cur.arr_ap.iata
                        ),
                    )
                } else if layover_min < mct_min as i64 {
                    (
                        "tight".to_string(),
                        format!(
                            "{}m layover at {} is below recommended {}m MCT",
                            layover_min, cur.arr_ap.iata, mct_min
                        ),
                    )
                } else {
                    (
                        "ok".to_string(),
                        format!(
                            "{}h {}m layover at {} · MCT OK ({}m min)",
                            layover_min / 60,
                            layover_min % 60,
                            cur.arr_ap.iata,
                            mct_min
                        ),
                    )
                };
                layovers.push(LayoverValidation {
                    after_leg_index: i,
                    from_iata: cur.arr_ap.iata.clone(),
                    to_iata: next.dep_ap.iata.clone(),
                    layover_min,
                    mct_min,
                    status,
                    message,
                });
            } else {
                let xfer_dep = cur.arr_utc + ChronoDuration::minutes(35);
                let xfer_req = RouteQueryRequest {
                    origin: airport_ep(cur.arr_ap),
                    destination: airport_ep(next.dep_ap),
                    departure_time_iso: xfer_dep.with_timezone(&cur.arr_tz).to_rfc3339(),
                    flight_options: None,
                };
                let mut xfer_its = tp_index.route(network, &xfer_req, rt_delays);
                if let Some(best_x) = xfer_its.first_mut() {
                    if let Some(wg) = walk_graph {
                        wg.enhance_itinerary(best_x);
                    }
                    tariffs.attach_ticketing(best_x);
                    inter_airport_transfers[i] = Some(best_x.clone());
                }
                let xfer_min = inter_airport_transfers[i]
                    .as_ref()
                    .map(|it| (it.total_duration_sec / 60) as u32)
                    .unwrap_or(60);
                let mct_min = xfer_min + 90;
                let status = if layover_min < mct_min as i64 {
                    "tight".to_string()
                } else {
                    "inter_airport".to_string()
                };
                layovers.push(LayoverValidation {
                    after_leg_index: i,
                    from_iata: cur.arr_ap.iata.clone(),
                    to_iata: next.dep_ap.iata.clone(),
                    layover_min,
                    mct_min,
                    status,
                    message: format!(
                        "Airport transfer {} -> {} ({}m transit + buffer, {}m available)",
                        cur.arr_ap.iata, next.dep_ap.iata, xfer_min, layover_min
                    ),
                });
            }
        }

        let first = &resolved[0];
        let last = &resolved[resolved.len() - 1];
        let (base_dep_buf, _) = compute_buffers_min(
            first.dep_ap,
            first.arr_ap,
            first.is_international,
            first.us_preclearance,
            req.has_checked_bag,
            req.trusted_traveler,
        );
        let (_, base_arr_buf) = compute_buffers_min(
            last.dep_ap,
            last.arr_ap,
            last.is_international,
            last.us_preclearance,
            req.has_checked_bag,
            req.trusted_traveler,
        );

        let dep_station_ep = airport_ep(first.dep_ap);
        let arr_station_ep = airport_ep(last.arr_ap);

        let orig_to_first_ap_m = haversine_m(
            req.origin.lat,
            req.origin.lon,
            first.dep_ap.lat,
            first.dep_ap.lon,
        );
        let last_ap_to_dest_m = haversine_m(
            last.arr_ap.lat,
            last.arr_ap.lon,
            req.destination.lat,
            req.destination.lon,
        );

        let egress_dep_utc = last.arr_utc + ChronoDuration::minutes(base_arr_buf as i64);
        let mut egress_opts: Vec<Option<Itinerary>> = Vec::new();
        if last_ap_to_dest_m > 450.0 {
            let egress_req = RouteQueryRequest {
                origin: arr_station_ep.clone(),
                destination: req.destination.clone(),
                departure_time_iso: egress_dep_utc.with_timezone(&last.arr_tz).to_rfc3339(),
                flight_options: None,
            };
            let mut found = tp_index.route(network, &egress_req, rt_delays);
            for it in found.iter_mut().take(2) {
                if let Some(wg) = walk_graph {
                    wg.enhance_itinerary(it);
                }
                tariffs.attach_ticketing(it);
                egress_opts.push(Some(it.clone()));
            }
        }
        if egress_opts.is_empty() {
            egress_opts.push(None);
        }

        let live = self.live_state.read().clone();
        let buffer_variants: &[(i64, &str)] = &[(0, "Recommended"), (30, "Extra Buffer (+30m)")];
        let mut proposals: Vec<Itinerary> = Vec::new();

        for (v_idx, &(extra_buf, variant_tag)) in buffer_variants.iter().enumerate() {
            let dep_buf_min = base_dep_buf + extra_buf as u32;
            let arrive_by_utc = first.dep_utc - ChronoDuration::minutes(dep_buf_min as i64);
            let mut access_it: Option<Itinerary> = None;
            if orig_to_first_ap_m > 450.0 {
                let earliest_utc = arrive_by_utc - ChronoDuration::hours(4);
                if let Some(mut best_a) = tp_index.query_arrive_by(
                    network,
                    &req.origin,
                    &dep_station_ep,
                    arrive_by_utc,
                    earliest_utc,
                    &first.dep_ap.timezone,
                    rt_delays,
                ) {
                    if let Some(wg) = walk_graph {
                        wg.enhance_itinerary(&mut best_a);
                    }
                    tariffs.attach_ticketing(&mut best_a);
                    access_it = Some(best_a);
                }
            }

            let egress_it = egress_opts
                .get(v_idx.min(egress_opts.len() - 1))
                .cloned()
                .flatten()
                .or_else(|| egress_opts[0].clone());

            let mut legs: Vec<TripLeg> = Vec::new();
            let mut transfers: Vec<TransferSegment> = Vec::new();
            let mut ticketing_segments: Vec<TicketingInfo> = Vec::new();
            let mut total_walk_sec = 0u32;
            let mut total_walk_m = 0u32;

            let access_arr_utc = if let Some(ref a_it) = access_it {
                total_walk_sec += a_it.total_walk_sec;
                total_walk_m += a_it.total_walk_m;
                legs.extend(a_it.legs.iter().cloned());
                transfers.extend(a_it.transfers.iter().cloned());
                if let Some(t) = a_it.ticketing.clone() {
                    ticketing_segments.push(t);
                }
                DateTime::parse_from_rfc3339(&a_it.arrival_time_iso)
                    .ok()
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or(arrive_by_utc)
            } else {
                arrive_by_utc
            };

            let first_gate = first
                .input
                .departure_gate
                .as_deref()
                .and_then(|g| self.lookup_gate(&first.dep_ap.iata, g));
            let first_gate_lat = first_gate.as_ref().map(|g| g.lat).unwrap_or(first.dep_ap.lat);
            let first_gate_lon = first_gate.as_ref().map(|g| g.lon).unwrap_or(first.dep_ap.lon);
            let dep_proc_dur_s = (first.dep_utc - access_arr_utc)
                .num_seconds()
                .max((dep_buf_min * 60) as i64) as u32;

            legs.push(TripLeg {
                id: String::new(),
                mode: "airport_process".to_string(),
                mode_label: "Airport Check-in".to_string(),
                line_short_name: Some(first.dep_ap.iata.clone()),
                headsign: Some(if first.is_international {
                    "International Departures".to_string()
                } else {
                    "Departures & Security".to_string()
                }),
                operator: Some(first.dep_ap.name.clone()),
                from: RouteStopPoint {
                    name: dep_station_ep.label.clone(),
                    lat: dep_station_ep.lat,
                    lon: dep_station_ep.lon,
                    time_iso: access_arr_utc.with_timezone(&first.dep_tz).to_rfc3339(),
                    station_id: dep_station_ep.station_id,
                    platform: None,
                    is_transfer: if legs.is_empty() { None } else { Some(true) },
                },
                to: RouteStopPoint {
                    name: format!("{} ({})", first.dep_ap.name, first.dep_ap.iata),
                    lat: first_gate_lat,
                    lon: first_gate_lon,
                    time_iso: first.dep_utc.with_timezone(&first.dep_tz).to_rfc3339(),
                    station_id: None,
                    platform: format_gate_platform(
                        first.input.departure_terminal.as_deref(),
                        first.input.departure_gate.as_deref(),
                    ),
                    is_transfer: Some(true),
                },
                intermediate_stops: Vec::new(),
                duration_sec: dep_proc_dur_s,
                distance_m: haversine_m(dep_station_ep.lat, dep_station_ep.lon, first_gate_lat, first_gate_lon)
                    .round()
                    .clamp(120.0, 2500.0) as u32,
                geometry: vec![
                    [dep_station_ep.lat, dep_station_ep.lon],
                    [first_gate_lat, first_gate_lon],
                ],
                color: "#0f766e".to_string(),
                is_dashed: Some(true),
                notes: Some(if first.us_preclearance {
                    "Check-in · Security · US CBP Preclearance".to_string()
                } else if first.is_international {
                    "Check-in · Security · Passport control".to_string()
                } else {
                    "Check-in · Security screening".to_string()
                }),
                flight_meta: None,
            });

            let mut chain_labels: Vec<String> = Vec::new();
            for (idx, fl) in resolved.iter().enumerate() {
                let (clean_fn, _carrier_iata, airline_name) =
                    carrier_from_flight_number(&fl.input.flight_number);
                let line_label = if !clean_fn.is_empty() {
                    clean_fn.clone()
                } else {
                    format!("{}→{}", fl.dep_ap.iata, fl.arr_ap.iata)
                };
                chain_labels.push(line_label.clone());

                let dep_gate_coord = fl
                    .input
                    .departure_gate
                    .as_deref()
                    .and_then(|g| self.lookup_gate(&fl.dep_ap.iata, g));
                let arr_gate_coord = fl
                    .input
                    .arrival_gate
                    .as_deref()
                    .and_then(|g| self.lookup_gate(&fl.arr_ap.iata, g));
                let d_lat = dep_gate_coord.as_ref().map(|g| g.lat).unwrap_or(fl.dep_ap.lat);
                let d_lon = dep_gate_coord.as_ref().map(|g| g.lon).unwrap_or(fl.dep_ap.lon);
                let a_lat = arr_gate_coord.as_ref().map(|g| g.lat).unwrap_or(fl.arr_ap.lat);
                let a_lon = arr_gate_coord.as_ref().map(|g| g.lon).unwrap_or(fl.arr_ap.lon);

                let dep_alerts = live.alerts_by_iata.get(&fl.dep_ap.iata).cloned().unwrap_or_default();
                let arr_alerts = live.alerts_by_iata.get(&fl.arr_ap.iata).cloned().unwrap_or_default();
                let mut alerts = dep_alerts;
                alerts.extend(arr_alerts);

                let dep_weather = live.weather_by_icao.get(&fl.dep_ap.icao).cloned();
                let arr_weather = live.weather_by_icao.get(&fl.arr_ap.icao).cloned();

                let flight_dur_s = (fl.arr_utc - fl.dep_utc).num_seconds().max(1200) as u32;
                let arc_geom = great_circle_arc(d_lat, d_lon, a_lat, a_lon, 64);
                let co2_kg = ((fl.air_km * if fl.air_km > 1500.0 { 0.092 } else { 0.118 }).round() as u32).max(18);
                let (fl_dep_buf, fl_arr_buf) = compute_buffers_min(
                    fl.dep_ap,
                    fl.arr_ap,
                    fl.is_international,
                    fl.us_preclearance,
                    req.has_checked_bag,
                    req.trusted_traveler,
                );

                legs.push(TripLeg {
                    id: String::new(),
                    mode: "flight".to_string(),
                    mode_label: "Flight".to_string(),
                    line_short_name: Some(line_label.clone()),
                    headsign: Some(format!("{} ({})", fl.arr_ap.city, fl.arr_ap.iata)),
                    operator: Some(airline_name.clone()),
                    from: RouteStopPoint {
                        name: format!("{} ({})", fl.dep_ap.name, fl.dep_ap.iata),
                        lat: d_lat,
                        lon: d_lon,
                        time_iso: fl.dep_utc.with_timezone(&fl.dep_tz).to_rfc3339(),
                        station_id: None,
                        platform: format_gate_platform(
                            fl.input.departure_terminal.as_deref(),
                            fl.input.departure_gate.as_deref(),
                        ),
                        is_transfer: Some(true),
                    },
                    to: RouteStopPoint {
                        name: format!("{} ({})", fl.arr_ap.name, fl.arr_ap.iata),
                        lat: a_lat,
                        lon: a_lon,
                        time_iso: fl.arr_utc.with_timezone(&fl.arr_tz).to_rfc3339(),
                        station_id: None,
                        platform: format_gate_platform(
                            fl.input.arrival_terminal.as_deref(),
                            fl.input.arrival_gate.as_deref(),
                        ),
                        is_transfer: Some(true),
                    },
                    intermediate_stops: Vec::new(),
                    duration_sec: flight_dur_s,
                    distance_m: (fl.air_km * 1000.0).round() as u32,
                    geometry: arc_geom,
                    color: "#0284c7".to_string(),
                    is_dashed: None,
                    notes: fl.input.booking_ref.as_deref().filter(|s| !s.is_empty()).map(|r| format!("Booking ref: {r}")),
                    flight_meta: Some(FlightLegMeta {
                        departure_iata: fl.dep_ap.iata.clone(),
                        arrival_iata: fl.arr_ap.iata.clone(),
                        departure_airport_name: fl.dep_ap.name.clone(),
                        arrival_airport_name: fl.arr_ap.name.clone(),
                        flight_number: if clean_fn.is_empty() { None } else { Some(clean_fn) },
                        carrier_name: Some(airline_name),
                        codeshares: Vec::new(),
                        departure_terminal: fl.input.departure_terminal.clone(),
                        departure_gate: fl.input.departure_gate.clone(),
                        departure_gate_coord: dep_gate_coord.as_ref().map(|g| [g.lat, g.lon]),
                        arrival_terminal: fl.input.arrival_terminal.clone(),
                        arrival_gate: fl.input.arrival_gate.clone(),
                        arrival_gate_coord: arr_gate_coord.as_ref().map(|g| [g.lat, g.lon]),
                        baggage_carousel: None,
                        status: "booked".to_string(),
                        schedule_kind: "user_flight".to_string(),
                        gate_confidence: if dep_gate_coord.is_some() {
                            "osm_gate".to_string()
                        } else if fl.input.departure_gate.is_some() {
                            "user_pinned".to_string()
                        } else {
                            "terminal_centroid".to_string()
                        },
                        data_source: "Booked Flight + FAA NAS / NOAA METAR".to_string(),
                        is_international: fl.is_international,
                        us_preclearance: fl.us_preclearance,
                        departure_buffer_min: fl_dep_buf,
                        arrival_buffer_min: fl_arr_buf,
                        co2_kg_estimate: Some(co2_kg),
                        departure_fids_url: fl.dep_ap.fids_url.clone(),
                        arrival_fids_url: fl.arr_ap.fids_url.clone(),
                        alerts,
                        departure_weather: dep_weather,
                        arrival_weather: arr_weather,
                        live_updated_at_iso: live.updated_at_iso.clone(),
                    }),
                });

                if idx + 1 < resolved.len() {
                    let next_fl = &resolved[idx + 1];
                    let lv = &layovers[idx];
                    if fl.arr_ap.iata == next_fl.dep_ap.iata {
                        let layover_s = (next_fl.dep_utc - fl.arr_utc).num_seconds().max(300) as u32;
                        let ng = next_fl
                            .input
                            .departure_gate
                            .as_deref()
                            .and_then(|g| self.lookup_gate(&next_fl.dep_ap.iata, g));
                        let n_lat = ng.as_ref().map(|g| g.lat).unwrap_or(next_fl.dep_ap.lat);
                        let n_lon = ng.as_ref().map(|g| g.lon).unwrap_or(next_fl.dep_ap.lon);
                        legs.push(TripLeg {
                            id: String::new(),
                            mode: "airport_process".to_string(),
                            mode_label: "Flight Layover".to_string(),
                            line_short_name: Some(fl.arr_ap.iata.clone()),
                            headsign: Some(format!("Connection at {}", fl.arr_ap.iata)),
                            operator: Some(fl.arr_ap.name.clone()),
                            from: RouteStopPoint {
                                name: format!("{} ({})", fl.arr_ap.name, fl.arr_ap.iata),
                                lat: a_lat,
                                lon: a_lon,
                                time_iso: fl.arr_utc.with_timezone(&fl.arr_tz).to_rfc3339(),
                                station_id: None,
                                platform: format_gate_platform(
                                    fl.input.arrival_terminal.as_deref(),
                                    fl.input.arrival_gate.as_deref(),
                                ),
                                is_transfer: Some(true),
                            },
                            to: RouteStopPoint {
                                name: format!("{} ({})", next_fl.dep_ap.name, next_fl.dep_ap.iata),
                                lat: n_lat,
                                lon: n_lon,
                                time_iso: next_fl.dep_utc.with_timezone(&next_fl.dep_tz).to_rfc3339(),
                                station_id: None,
                                platform: format_gate_platform(
                                    next_fl.input.departure_terminal.as_deref(),
                                    next_fl.input.departure_gate.as_deref(),
                                ),
                                is_transfer: Some(true),
                            },
                            intermediate_stops: Vec::new(),
                            duration_sec: layover_s,
                            distance_m: haversine_m(a_lat, a_lon, n_lat, n_lon).round().clamp(150.0, 2000.0) as u32,
                            geometry: vec![[a_lat, a_lon], [n_lat, n_lon]],
                            color: "#0f766e".to_string(),
                            is_dashed: Some(true),
                            notes: Some(lv.message.clone()),
                            flight_meta: None,
                        });
                    } else if let Some(ref xfer_it) = inter_airport_transfers[idx] {
                        total_walk_sec += xfer_it.total_walk_sec;
                        total_walk_m += xfer_it.total_walk_m;
                        legs.extend(xfer_it.legs.iter().cloned());
                        transfers.extend(xfer_it.transfers.iter().cloned());
                        if let Some(t) = xfer_it.ticketing.clone() {
                            ticketing_segments.push(t);
                        }
                    }
                }
            }

            let last_gate = last
                .input
                .arrival_gate
                .as_deref()
                .and_then(|g| self.lookup_gate(&last.arr_ap.iata, g));
            let last_gate_lat = last_gate.as_ref().map(|g| g.lat).unwrap_or(last.arr_ap.lat);
            let last_gate_lon = last_gate.as_ref().map(|g| g.lon).unwrap_or(last.arr_ap.lon);

            let arr_proc_end_utc = if let Some(ref e_it) = egress_it {
                DateTime::parse_from_rfc3339(&e_it.departure_time_iso)
                    .ok()
                    .map(|d| d.with_timezone(&Utc))
                    .unwrap_or(egress_dep_utc)
            } else {
                egress_dep_utc
            };

            legs.push(TripLeg {
                id: String::new(),
                mode: "airport_process".to_string(),
                mode_label: "Airport Arrival".to_string(),
                line_short_name: Some(last.arr_ap.iata.clone()),
                headsign: Some(if last.is_international && !last.us_preclearance {
                    "Customs & Arrivals".to_string()
                } else {
                    "Arrivals & Transit Access".to_string()
                }),
                operator: Some(last.arr_ap.name.clone()),
                from: RouteStopPoint {
                    name: format!("{} ({})", last.arr_ap.name, last.arr_ap.iata),
                    lat: last_gate_lat,
                    lon: last_gate_lon,
                    time_iso: last.arr_utc.with_timezone(&last.arr_tz).to_rfc3339(),
                    station_id: None,
                    platform: format_gate_platform(
                        last.input.arrival_terminal.as_deref(),
                        last.input.arrival_gate.as_deref(),
                    ),
                    is_transfer: Some(true),
                },
                to: RouteStopPoint {
                    name: arr_station_ep.label.clone(),
                    lat: arr_station_ep.lat,
                    lon: arr_station_ep.lon,
                    time_iso: arr_proc_end_utc.with_timezone(&last.arr_tz).to_rfc3339(),
                    station_id: arr_station_ep.station_id,
                    platform: None,
                    is_transfer: Some(egress_it.is_some()),
                },
                intermediate_stops: Vec::new(),
                duration_sec: (arr_proc_end_utc - last.arr_utc)
                    .num_seconds()
                    .max((base_arr_buf * 60) as i64) as u32,
                distance_m: haversine_m(last_gate_lat, last_gate_lon, arr_station_ep.lat, arr_station_ep.lon)
                    .round()
                    .clamp(120.0, 2500.0) as u32,
                geometry: vec![
                    [last_gate_lat, last_gate_lon],
                    [arr_station_ep.lat, arr_station_ep.lon],
                ],
                color: "#0f766e".to_string(),
                is_dashed: Some(true),
                notes: Some(if last.is_international && !last.us_preclearance {
                    "Deplane · Immigration & Customs · Walk to transit".to_string()
                } else {
                    "Deplane · Baggage claim · Walk to transit".to_string()
                }),
                flight_meta: None,
            });

            if let Some(ref e_it) = egress_it {
                total_walk_sec += e_it.total_walk_sec;
                total_walk_m += e_it.total_walk_m;
                legs.extend(e_it.legs.iter().cloned());
                transfers.extend(e_it.transfers.iter().cloned());
                if let Some(t) = e_it.ticketing.clone() {
                    ticketing_segments.push(t);
                }
            }

            for (i, leg) in legs.iter_mut().enumerate() {
                leg.id = format!("leg-{}", i + 1);
            }
            if let Some(l) = legs.last_mut() {
                l.to.is_transfer = None;
            }
            let first_dep_iso = legs.first().map(|l| l.from.time_iso.clone()).unwrap_or_default();
            let last_arr_iso = legs.last().map(|l| l.to.time_iso.clone()).unwrap_or_default();
            let f_utc = parse_query_utc(&first_dep_iso, &first.dep_ap.timezone);
            let l_utc = parse_query_utc(&last_arr_iso, &last.arr_ap.timezone);
            let total_dur_s = (l_utc - f_utc).num_seconds().max(60) as u32;
            let transit_legs = legs
                .iter()
                .filter(|l| l.mode != "walk" && l.mode != "airport_process")
                .count();
            let primary_ticketing = ticketing_segments.first().cloned();
            let fare_est = primary_ticketing.as_ref().map(|t| t.regular_fare).unwrap_or(0.0);
            let fare_cur = primary_ticketing
                .as_ref()
                .map(|t| t.currency.clone())
                .or_else(|| {
                    regions
                        .region_for_coords(req.origin.lat, req.origin.lon)
                        .map(|r| r.currency.clone())
                });

            let itin = Itinerary {
                id: format!("booked-flight-proposal-{}", v_idx + 1),
                tag: variant_tag.to_string(),
                summary_title: chain_labels.join(" · "),
                departure_time_iso: first_dep_iso,
                arrival_time_iso: last_arr_iso,
                total_duration_sec: total_dur_s,
                total_walk_sec,
                total_walk_m,
                transfers_count: transit_legs.saturating_sub(1) as u32,
                legs,
                transfers,
                fare_estimate: fare_est,
                fare_currency: fare_cur,
                ticketing: primary_ticketing,
                ticketing_segments,
            };

            let dup = proposals.iter().any(|p| {
                p.departure_time_iso == itin.departure_time_iso
                    && p.arrival_time_iso == itin.arrival_time_iso
            });
            if !dup {
                proposals.push(itin);
            }
        }

        Ok((layovers, proposals))
    }
}

