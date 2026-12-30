use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::time::Duration;

use tempfile::tempdir;

use umstieg_backend::api::build_router;
use umstieg_backend::cache::RouteCache;
use umstieg_backend::cluster::{ClusterConfig, ClusterNode};
use umstieg_backend::engine::RoutingEngine;
use umstieg_backend::loader::save_snapshot;
use umstieg_backend::model::{
    Agency, FootpathEdge, GeoGrid, LinePattern, PlaceRecord, PlaceSearchHit, RouteEndpoint,
    RouteInfo, RouteQueryRequest, RouteQueryResponse, ServiceBitset, Station, StationPatternRef,
    StopTimePair, TransitNetwork, TripMeta, fold_text,
};
use umstieg_backend::transfer_patterns::TransferPatternIndex;

fn free_addr() -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap()
}

fn synthetic_network(extra_station: bool) -> TransitNetwork {
    let mut stations = vec![
        Station {
            id: 0,
            name: "Zürich HB".to_string(),
            name_folded: fold_text("Zürich HB"),
            lat: 47.3779,
            lon: 8.5402,
            default_min_transfer_s: 180,
            modes_mask: 2,
            region_id: "CH".to_string(),
            timezone: "Europe/Zurich".to_string(),
            rank: 1000,
        },
        Station {
            id: 1,
            name: "Bern".to_string(),
            name_folded: fold_text("Bern"),
            lat: 46.9488,
            lon: 7.4391,
            default_min_transfer_s: 180,
            modes_mask: 2,
            region_id: "CH".to_string(),
            timezone: "Europe/Zurich".to_string(),
            rank: 900,
        },
        Station {
            id: 2,
            name: "Genève".to_string(),
            name_folded: fold_text("Genève"),
            lat: 46.2102,
            lon: 6.1424,
            default_min_transfer_s: 180,
            modes_mask: 2,
            region_id: "CH".to_string(),
            timezone: "Europe/Zurich".to_string(),
            rank: 850,
        },
    ];
    if extra_station {
        stations.push(Station {
            id: 3,
            name: "Lausanne".to_string(),
            name_folded: fold_text("Lausanne"),
            lat: 46.5168,
            lon: 6.6291,
            default_min_transfer_s: 180,
            modes_mask: 2,
            region_id: "CH".to_string(),
            timezone: "Europe/Zurich".to_string(),
            rank: 800,
        });
    }
    let agencies = vec![Agency {
        id: 0,
        name: "SBB CFF FFS".to_string(),
        timezone: "Europe/Zurich".to_string(),
    }];
    let routes = vec![
        RouteInfo {
            id: 0,
            agency_id: 0,
            short_name: "IC 1".to_string(),
            mode: 1,
            color: "#dc0018".to_string(),
        },
        RouteInfo {
            id: 1,
            agency_id: 0,
            short_name: "IR 15".to_string(),
            mode: 2,
            color: "#1d4ed8".to_string(),
        },
    ];
    let services = vec![ServiceBitset {
        words: [u64::MAX; 6],
    }];
    let patterns = vec![
        LinePattern {
            route_id: 0,
            mode: 1,
            stops_start: 0,
            stops_len: 2,
            trips_start: 0,
            trips_len: 2,
            times_start: 0,
        },
        LinePattern {
            route_id: 1,
            mode: 2,
            stops_start: 2,
            stops_len: 2,
            trips_start: 2,
            trips_len: 2,
            times_start: 4,
        },
    ];
    let pattern_stations = vec![0, 1, 1, 2];
    let pattern_trips = vec![
        TripMeta {
            trip_id: 10,
            service_id: 0,
            first_dep_s: 28_800,
            headsign_idx: 1,
        },
        TripMeta {
            trip_id: 11,
            service_id: 0,
            first_dep_s: 32_400,
            headsign_idx: 1,
        },
        TripMeta {
            trip_id: 20,
            service_id: 0,
            first_dep_s: 32_700,
            headsign_idx: 2,
        },
        TripMeta {
            trip_id: 21,
            service_id: 0,
            first_dep_s: 36_300,
            headsign_idx: 2,
        },
    ];
    let pattern_times = vec![
        StopTimePair { arr_s: 28_800, dep_s: 28_800 },
        StopTimePair { arr_s: 32_160, dep_s: 32_160 },
        StopTimePair { arr_s: 32_400, dep_s: 32_400 },
        StopTimePair { arr_s: 35_760, dep_s: 35_760 },
        StopTimePair { arr_s: 32_700, dep_s: 32_700 },
        StopTimePair { arr_s: 39_000, dep_s: 39_000 },
        StopTimePair { arr_s: 36_300, dep_s: 36_300 },
        StopTimePair { arr_s: 42_600, dep_s: 42_600 },
    ];
    let pattern_platforms = vec![1, 2, 1, 2, 2, 1, 2, 1];
    let mut station_patterns_offsets = vec![0, 1, 3, 4];
    if extra_station {
        station_patterns_offsets.push(4);
    }
    let station_patterns = vec![
        StationPatternRef { pattern_id: 0, stop_pos: 0 },
        StationPatternRef { pattern_id: 0, stop_pos: 1 },
        StationPatternRef { pattern_id: 1, stop_pos: 0 },
        StationPatternRef { pattern_id: 1, stop_pos: 1 },
    ];
    let footpaths_offsets = vec![0; stations.len() + 1];
    let footpaths: Vec<FootpathEdge> = Vec::new();
    let station_grid = GeoGrid::build(
        stations.len(),
        |i| (stations[i].lat, stations[i].lon),
        0.05,
    );
    let bike_grid = GeoGrid::build(0, |_| (47.0, 8.0), 0.05);
    let rank_order: Vec<u32> = (0..stations.len() as u32).collect();

    TransitNetwork {
        epoch_start_date: "2026-12-13".to_string(),
        stations,
        agencies,
        routes,
        services,
        headsigns: vec!["".to_string(), "Bern".to_string(), "Genève".to_string()],
        platforms: vec!["".to_string(), "7".to_string(), "3".to_string()],
        patterns,
        pattern_stations,
        pattern_trips,
        pattern_times,
        pattern_platforms,
        station_patterns_offsets,
        station_patterns,
        footpaths_offsets,
        footpaths,
        shared_bikes: Vec::new(),
        places: vec![
            PlaceRecord {
                id: 0,
                name: "Migros".to_string(),
                name_folded: fold_text("Migros"),
                category: "supermarket".to_string(),
                locality: "Zürich".to_string(),
                locality_folded: fold_text("Zürich switzerland schweiz suisse"),
                region: "CH".to_string(),
                lat: 47.3752,
                lon: 8.5361,
                importance: 78,
            },
            PlaceRecord {
                id: 1,
                name: "Le Plateau-Mont-Royal".to_string(),
                name_folded: fold_text("Le Plateau-Mont-Royal"),
                category: "neighborhood".to_string(),
                locality: "Montréal".to_string(),
                locality_folded: fold_text("Montréal montreal quebec canada"),
                region: "CA-QC".to_string(),
                lat: 45.5218,
                lon: -73.5821,
                importance: 88,
            },
        ],
        station_grid,
        bike_grid,
        rank_order,
    }
}

#[tokio::test]
async fn three_node_quorium_cluster_and_http_api() {
    let dir1 = tempdir().unwrap();
    let dir2 = tempdir().unwrap();
    let dir3 = tempdir().unwrap();
    let release_v2_dir = tempdir().unwrap();

    let a1 = free_addr();
    let a2 = free_addr();
    let a3 = free_addr();
    let peers = vec![a1, a2, a3];

    let (n1, n2, n3) = tokio::join!(
        ClusterNode::start(ClusterConfig {
            data_dir: dir1.path().to_path_buf(),
            bind: a1,
            advertise: Some(a1),
            peers: peers.clone(),
            k8s_service: None,
            k8s_namespace: None,
            replicas: 3,
            shards: 2,
            single_node: false,
            datacenter: "dc1".to_string(),
        }),
        ClusterNode::start(ClusterConfig {
            data_dir: dir2.path().to_path_buf(),
            bind: a2,
            advertise: Some(a2),
            peers: peers.clone(),
            k8s_service: None,
            k8s_namespace: None,
            replicas: 3,
            shards: 2,
            single_node: false,
            datacenter: "dc1".to_string(),
        }),
        ClusterNode::start(ClusterConfig {
            data_dir: dir3.path().to_path_buf(),
            bind: a3,
            advertise: Some(a3),
            peers: peers.clone(),
            k8s_service: None,
            k8s_namespace: None,
            replicas: 3,
            shards: 2,
            single_node: false,
            datacenter: "dc1".to_string(),
        }),
    );

    let n1 = n1.expect("node 1 start");
    let n2 = n2.expect("node 2 start");
    let n3 = n3.expect("node 3 start");

    assert!(n1.wait_for_leader(Duration::from_secs(15)).await);
    assert!(n2.wait_for_leader(Duration::from_secs(15)).await);
    assert!(n3.wait_for_leader(Duration::from_secs(15)).await);

    let published = n1
        .publish_dataset_metadata(
            "ch-test-v1".to_string(),
            String::new(),
            String::new(),
            3,
            4,
            3,
        )
        .await
        .expect("publish metadata");
    assert_eq!(published.dataset_version, "ch-test-v1");

    let seen_on_n2 = n2.get_metadata().await.expect("read metadata on node 2");
    assert_eq!(seen_on_n2.dataset_version, "ch-test-v1");
    assert_eq!(seen_on_n2.stations_count, 3);

    let epoch_before = seen_on_n2.cache_epoch;
    let new_epoch = n3.bump_cache_epoch().await.expect("bump epoch on node 3");
    assert!(new_epoch > epoch_before);
    let seen_on_n1 = n1.get_metadata().await.expect("read bumped epoch on node 1");
    assert_eq!(seen_on_n1.cache_epoch, new_epoch);

    let net_v1 = Arc::new(synthetic_network(false));
    let tp_v1 = Arc::new(TransferPatternIndex::build(&net_v1, 3));
    let engine1 = Arc::new(RoutingEngine::with_version(
        "ch-test-v1".to_string(),
        release_v2_dir.path().to_path_buf(),
        release_v2_dir.path().to_path_buf(),
        net_v1.clone(),
        tp_v1.clone(),
        None,
        Arc::new(RouteCache::new(1024, Duration::from_secs(60))),
        n1.clone(),
        true,
        3,
    ));
    let engine2 = Arc::new(RoutingEngine::with_version(
        "ch-test-v1".to_string(),
        release_v2_dir.path().to_path_buf(),
        release_v2_dir.path().to_path_buf(),
        net_v1,
        tp_v1,
        None,
        Arc::new(RouteCache::new(1024, Duration::from_secs(60))),
        n2.clone(),
        true,
        3,
    ));

    let watcher2 = RoutingEngine::spawn_cluster_sync_watcher(
        engine2.clone(),
        Duration::from_millis(100),
    );

    let req = RouteQueryRequest {
        origin: RouteEndpoint {
            label: "Zürich HB".to_string(),
            lat: 47.3779,
            lon: 8.5402,
            station_id: Some(0),
        },
        destination: RouteEndpoint {
            label: "Genève".to_string(),
            lat: 46.2102,
            lon: 6.1424,
            station_id: Some(2),
        },
        departure_time_iso: "2026-12-22T07:50:00+01:00".to_string(),
        flight_options: None,
    };

    let exec1 = engine1.query(&req).await;
    assert_eq!(exec1.cache_tier, "MISS");
    assert!(!exec1.response.itineraries.is_empty());
    assert_eq!(exec1.response.itineraries[0].transfers_count, 1);

    let exec2 = engine1.query(&req).await;
    assert_eq!(exec2.cache_tier, "L1");

    let net_v2 = synthetic_network(true);
    let tp_v2 = TransferPatternIndex::build(&net_v2, 3);
    save_snapshot(&net_v2, &release_v2_dir.path().join("umstieg_network.bin")).unwrap();
    tp_v2
        .save_snapshot(&release_v2_dir.path().join("umstieg_tp_3.bin"))
        .unwrap();

    let reload = engine1
        .trigger_cluster_reload(
            "ch-test-v2".to_string(),
            release_v2_dir.path().to_path_buf(),
            release_v2_dir.path().to_path_buf(),
            3,
        )
        .await
        .expect("trigger cluster reload");
    assert_eq!(reload.dataset_version, "ch-test-v2");
    assert_eq!(reload.stations, 4);

    let mut synced = false;
    for _ in 0..30 {
        if engine2.active_snapshot().version == "ch-test-v2" {
            synced = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(synced);
    assert_eq!(engine2.active_snapshot().network.stations.len(), 4);

    let router = build_router(engine1);
    let http_addr = free_addr();
    let listener = tokio::net::TcpListener::bind(http_addr).await.unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut stream = tokio::net::TcpStream::connect(http_addr).await.unwrap();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let body = serde_json::to_string(&req).unwrap();
    let raw_http = format!(
        "POST /api/v1/routes HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(raw_http.as_bytes()).await.unwrap();
    let mut resp_bytes = Vec::new();
    stream.read_to_end(&mut resp_bytes).await.unwrap();
    let resp_str = String::from_utf8_lossy(&resp_bytes);
    assert!(resp_str.starts_with("HTTP/1.1 200 OK"));
    let json_part = resp_str.split("\r\n\r\n").nth(1).unwrap();
    let parsed: RouteQueryResponse = serde_json::from_str(json_part).unwrap();
    assert_eq!(parsed.source, "backend");
    assert!(!parsed.itineraries.is_empty());

    let mut place_stream = tokio::net::TcpStream::connect(http_addr).await.unwrap();
    let place_http = "GET /api/v1/places/search?q=migros+zurich&limit=5 HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
    place_stream.write_all(place_http.as_bytes()).await.unwrap();
    let mut place_bytes = Vec::new();
    place_stream.read_to_end(&mut place_bytes).await.unwrap();
    let place_str = String::from_utf8_lossy(&place_bytes);
    assert!(place_str.starts_with("HTTP/1.1 200 OK"));
    let place_json = place_str.split("\r\n\r\n").nth(1).unwrap();
    let place_hits: Vec<PlaceSearchHit> = serde_json::from_str(place_json).unwrap();
    assert_eq!(place_hits.len(), 1);
    assert_eq!(place_hits[0].name, "Migros");
    assert_eq!(place_hits[0].category, "supermarket");

    watcher2.abort();
    server.abort();
    n1.shutdown().await;
    n2.shutdown().await;
    n3.shutdown().await;
}

#[test]
fn walk_graph_follows_street_corner() {
    use umstieg_backend::walk_graph::{NO_GEOM, WalkChunk, WalkGraph};

    let chunk = WalkChunk {
        node_lats: vec![45.5000, 45.5000, 45.5020],
        node_lons: vec![-73.5700, -73.5680, -73.5680],
        edge_u: vec![0, 1],
        edge_v: vec![1, 2],
        edge_dist_dm: vec![1560, 2220],
        edge_cost_dm: vec![1560, 2220],
        edge_geom_id: vec![0, NO_GEOM],
        geom_offsets: vec![0, 1],
        geom_lats: vec![45.5001],
        geom_lons: vec![-73.5690],
    };

    let graph = WalkGraph::from_chunks(vec![chunk]);
    let dir = tempdir().unwrap();
    let snap = dir.path().join("umstieg_walk_graph.bin");
    graph.save_snapshot(&snap).unwrap();
    let loaded = WalkGraph::load_snapshot(&snap).unwrap();

    let path = loaded
        .route_street(45.5000, -73.5700, 45.5020, -73.5680, 5000.0)
        .expect("street path found");
    assert!(path.geometry.len() >= 4);
    assert!(path.distance_m > 340);
    assert!(path.distance_m < 420);
}

#[test]
fn ticketing_computes_artm_and_swiss_zones() {
    use std::path::Path;
    use umstieg_backend::model::{Itinerary, RouteStopPoint, TripLeg, fold_text};
    use umstieg_backend::ticketing::TariffRegistry;

    let tariffs = TariffRegistry::load_from_dirs(Path::new("../regions"), Path::new("../regions"));
    assert!(tariffs.systems.len() >= 2);

    let mut rem_ab = Itinerary {
        id: "rem-ab".to_string(),
        tag: "Fastest".to_string(),
        summary_title: "REM".to_string(),
        departure_time_iso: "2026-12-28T09:00:00-05:00".to_string(),
        arrival_time_iso: "2026-12-28T09:18:00-05:00".to_string(),
        total_duration_sec: 1080,
        total_walk_sec: 0,
        total_walk_m: 0,
        transfers_count: 0,
        legs: vec![TripLeg {
            id: "leg-1".to_string(),
            mode: "tram".to_string(),
            mode_label: "Tram / Light Rail".to_string(),
            line_short_name: Some("A1".to_string()),
            headsign: Some("Brossard".to_string()),
            operator: Some("Réseau express métropolitain".to_string()),
            from: RouteStopPoint {
                name: "Station Gare Centrale".to_string(),
                lat: 45.4998,
                lon: -73.5671,
                time_iso: "2026-12-28T09:00:00-05:00".to_string(),
                station_id: None,
                platform: None,
                is_transfer: None,
            },
            to: RouteStopPoint {
                name: "Station Brossard".to_string(),
                lat: 45.4366,
                lon: -73.4316,
                time_iso: "2026-12-28T09:18:00-05:00".to_string(),
                station_id: None,
                platform: None,
                is_transfer: None,
            },
            intermediate_stops: Vec::new(),
            duration_sec: 1080,
            distance_m: 14000,
            geometry: vec![[45.4998, -73.5671], [45.4366, -73.4316]],
            color: "#72bf44".to_string(),
            is_dashed: None,
            notes: None,
            flight_meta: None,
        }],
        transfers: Vec::new(),
        fare_estimate: 0.0,
        fare_currency: None,
        ticketing: None,
        ticketing_segments: Vec::new(),
    };
    tariffs.attach_ticketing(&mut rem_ab);
    let t_ab = rem_ab.ticketing.as_ref().expect("artm ab ticketing");
    assert_eq!(t_ab.authority, "ARTM");
    assert_eq!(t_ab.product_name, "1-trip, All Modes AB");
    assert_eq!(t_ab.regular_fare, 5.0);
    assert_eq!(t_ab.zones, vec!["Zone A", "Zone B"]);
    assert_eq!(t_ab.links[0].url, "https://chronoapp.quebec/en");
    assert_eq!(rem_ab.fare_currency.as_deref(), Some("CAD"));

    let mut yul = rem_ab.clone();
    yul.legs[0].mode = "bus".to_string();
    yul.legs[0].line_short_name = Some("747".to_string());
    yul.legs[0].to.name = "YUL Aéroport Montréal-Trudeau".to_string();
    yul.legs[0].to.lat = 45.4576;
    yul.legs[0].to.lon = -73.7511;
    tariffs.attach_ticketing(&mut yul);
    let t_yul = yul.ticketing.expect("747 ticketing");
    assert_eq!(t_yul.regular_fare, 11.25);
    assert_eq!(t_yul.zones, vec!["Zone A"]);

    let mut zvv = rem_ab.clone();
    zvv.departure_time_iso = "2026-12-28T09:00:00+01:00".to_string();
    zvv.legs[0].from.name = "Zürich HB".to_string();
    zvv.legs[0].from.lat = 47.3779;
    zvv.legs[0].from.lon = 8.5402;
    zvv.legs[0].from.time_iso = "2026-12-28T09:00:00+01:00".to_string();
    zvv.legs[0].to.name = "Zürich Flughafen".to_string();
    zvv.legs[0].to.lat = 47.4504;
    zvv.legs[0].to.lon = 8.5623;
    zvv.legs[0].to.time_iso = "2026-12-28T09:10:00+01:00".to_string();
    tariffs.attach_ticketing(&mut zvv);
    let t_zvv = zvv.ticketing.expect("zvv ticketing");
    assert_eq!(t_zvv.authority, "ZVV");
    assert_eq!(t_zvv.currency, "CHF");
    assert_eq!(t_zvv.regular_fare, 7.40);
    assert_eq!(t_zvv.reduced_fare, Some(3.70));
    assert_eq!(t_zvv.zones, vec!["ZVV 110", "ZVV 121"]);

    let mut tokyo = rem_ab.clone();
    tokyo.departure_time_iso = "2026-12-28T09:00:00+09:00".to_string();
    tokyo.legs[0].from.name = "東京駅".to_string();
    tokyo.legs[0].from.lat = 35.6812;
    tokyo.legs[0].from.lon = 139.7671;
    tokyo.legs[0].to.name = "新宿駅".to_string();
    tokyo.legs[0].to.lat = 35.6896;
    tokyo.legs[0].to.lon = 139.7006;
    tariffs.attach_ticketing(&mut tokyo);
    assert!(tokyo.ticketing.is_none());
    assert_eq!(tokyo.fare_estimate, 0.0);
    assert!(tokyo.fare_currency.is_none());
    assert_eq!(fold_text("東京駅 Łódź"), "東京駅 lodz");
}

#[test]
fn flight_registry_and_great_circle_arc_work() {
    use std::path::Path;
    use umstieg_backend::flights::{AirportRegistry, great_circle_arc};

    let reg = AirportRegistry::load_from_dirs(
        Path::new("../datasets/clean"),
        Path::new("../regions"),
    );
    assert!(reg.airports.len() >= 12);
    let yul = reg.by_iata("YUL").expect("YUL airport");
    let yvr = reg.by_iata("YVR").expect("YVR airport");
    assert!(yul.us_preclearance);
    assert!(yvr.us_preclearance);
    assert!(reg.gate_count("YUL") > 0);
    assert!(reg.gate_count("YVR") > 0);
    assert!(reg.gate_count("ZRH") > 0);

    let sample = reg.sample_gates("YVR", 1);
    assert!(!sample.is_empty());
    let g = reg.lookup_gate("YVR", &sample[0]).expect("YVR gate lookup");
    assert!((g.lat - yvr.lat).abs() < 0.05);

    let arc = great_circle_arc(yul.lat, yul.lon, yvr.lat, yvr.lon, 32);
    assert_eq!(arc.len(), 33);
    assert!(arc[16][0] > yul.lat && arc[16][0] > yvr.lat);
}



