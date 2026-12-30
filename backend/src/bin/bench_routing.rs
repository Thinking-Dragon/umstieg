use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rayon::prelude::*;
use rustc_hash::FxHashMap;

use umstieg_backend::cache::{RouteCache, RouteCacheKey};
use umstieg_backend::cluster::{ClusterConfig, ClusterNode};
use umstieg_backend::engine::RoutingEngine;
use umstieg_backend::loader::{load_from_clean_csv, load_snapshot, save_snapshot};
use umstieg_backend::model::{RouteEndpoint, RouteQueryRequest, TransitNetwork};
use umstieg_backend::transfer_patterns::TransferPatternIndex;

fn find_station_endpoint(net: &TransitNetwork, query: &str) -> RouteEndpoint {
    let hits = net.search_stations(query, None, None, 1);
    let h = &hits[0];
    RouteEndpoint {
        label: h.name.clone(),
        lat: h.lat,
        lon: h.lon,
        station_id: Some(h.id),
    }
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 * p) as usize).min(sorted.len() - 1);
    sorted[idx]
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let clean_dir = PathBuf::from("../datasets/clean");
    let net_snap = clean_dir.join("umstieg_network.bin");
    let tp_snap = clean_dir.join("umstieg_tp_512.bin");

    let t_csv = Instant::now();
    let net = if net_snap.exists() {
        load_snapshot(&net_snap)?
    } else {
        let loaded = load_from_clean_csv(&clean_dir)?;
        let csv_ms = t_csv.elapsed().as_secs_f64() * 1000.0;
        println!("cold_csv_load_ms={csv_ms:.1}");
        save_snapshot(&loaded, &net_snap)?;
        loaded
    };
    let t_warm = Instant::now();
    let net = Arc::new(load_snapshot(&net_snap).unwrap_or(net));
    let warm_ms = t_warm.elapsed().as_secs_f64() * 1000.0;
    println!(
        "warm_snapshot_load_ms={warm_ms:.1} stations={} patterns={} trips={} stop_times={}",
        net.stations.len(),
        net.patterns.len(),
        net.pattern_trips.len(),
        net.pattern_times.len()
    );

    let t_tp = Instant::now();
    let tp = if tp_snap.exists() {
        let loaded = TransferPatternIndex::load_snapshot(&tp_snap)?;
        println!(
            "warm_tp_load_ms={:.1} hubs={}",
            t_tp.elapsed().as_secs_f64() * 1000.0,
            loaded.num_hubs
        );
        Arc::new(loaded)
    } else {
        let built = TransferPatternIndex::build(&net, 512);
        let build_ms = t_tp.elapsed().as_secs_f64() * 1000.0;
        println!("tp_precompute_ms={build_ms:.1} hubs={}", built.num_hubs);
        built.save_snapshot(&tp_snap)?;
        Arc::new(built)
    };

    let od_specs: Vec<(&str, &str, bool)> = vec![
        ("Zürich HB", "Genève", false),
        ("Basel SBB", "Lugano", false),
        ("Bern", "St. Gallen", false),
        ("Lausanne", "Luzern", false),
        ("Winterthur", "Fribourg/Freiburg", false),
        ("Zürich HB", "Chur", false),
        ("Genève", "Brig", false),
        ("Basel SBB", "Zürich Flughafen", false),
        ("Aarau", "Zug", false),
        ("Thun", "Biel/Bienne", false),
        ("Zürich, Paradeplatz", "Zürich, ETH/Universitätsspital", false),
        ("Bern", "Interlaken Ost", false),
        ("Zürich HB", "Genève", true),
        ("Basel SBB", "Lugano", true),
        ("Lausanne", "Bern", true),
    ];

    let mut requests = Vec::with_capacity(od_specs.len());
    for (i, (orig_q, dest_q, geo_only)) in od_specs.iter().enumerate() {
        let mut o = find_station_endpoint(&net, orig_q);
        let mut d = find_station_endpoint(&net, dest_q);
        if *geo_only {
            o.station_id = None;
            o.lat += 0.0018;
            o.lon += 0.0012;
            d.station_id = None;
            d.lat -= 0.0015;
            d.lon += 0.0010;
        }
        let hour = 7 + (i % 11);
        let min = (i * 7) % 60;
        requests.push(RouteQueryRequest {
            origin: o,
            destination: d,
            departure_time_iso: format!("2026-12-22T{hour:02}:{min:02}:00+01:00"),
            flight_options: None,
        });
    }

    let empty_rt = FxHashMap::default();
    for req in &requests {
        let _ = tp.route(&net, req, &empty_rt);
    }

    println!("\n--- Sample Route Verification ---");
    for (idx, req) in requests.iter().enumerate() {
        let t0 = Instant::now();
        let its = tp.route(&net, req, &empty_rt);
        let us = t0.elapsed().as_micros();
        if let Some(first) = its.first() {
            println!(
                "[{:02}] {} -> {} (geo={}) | {} itineraries | best: {} ({}s, {} xfer) | {} us",
                idx + 1,
                req.origin.label,
                req.destination.label,
                req.origin.station_id.is_none(),
                its.len(),
                first.summary_title,
                first.total_duration_sec,
                first.transfers_count,
                us
            );
        } else {
            println!(
                "[{:02}] {} -> {} | NO ROUTE | {} us",
                idx + 1,
                req.origin.label,
                req.destination.label,
                us
            );
        }
    }

    let rounds = 40usize;
    let mut uncached_us = Vec::with_capacity(rounds * requests.len());
    let t_uncached_all = Instant::now();
    for _ in 0..rounds {
        for req in &requests {
            let t0 = Instant::now();
            let its = tp.route(&net, req, &empty_rt);
            std::hint::black_box(its);
            uncached_us.push(t0.elapsed().as_micros() as u64);
        }
    }
    let uncached_total_s = t_uncached_all.elapsed().as_secs_f64();
    uncached_us.sort_unstable();
    let mean_us = uncached_us.iter().sum::<u64>() as f64 / uncached_us.len() as f64;
    let qps_1t = uncached_us.len() as f64 / uncached_total_s;

    println!("\n--- Uncached Transfer Pattern Routing (Single-Thread, {} queries) ---", uncached_us.len());
    println!(
        "min={} us | p50={} us | p95={} us | p99={} us | max={} us | mean={:.1} us | throughput={:.1} qps",
        uncached_us[0],
        percentile(&uncached_us, 0.50),
        percentile(&uncached_us, 0.95),
        percentile(&uncached_us, 0.99),
        *uncached_us.last().unwrap(),
        mean_us,
        qps_1t
    );

    let par_queries = 600usize;
    let t_par = Instant::now();
    let par_lat: Vec<u64> = (0..par_queries)
        .into_par_iter()
        .map(|i| {
            let req = &requests[i % requests.len()];
            let t0 = Instant::now();
            let its = tp.route(&net, req, &empty_rt);
            std::hint::black_box(its);
            t0.elapsed().as_micros() as u64
        })
        .collect();
    let par_s = t_par.elapsed().as_secs_f64();
    let mut par_sorted = par_lat;
    par_sorted.sort_unstable();
    println!(
        "\n--- Uncached Parallel Routing ({} threads, {} queries) ---",
        rayon::current_num_threads(),
        par_queries
    );
    println!(
        "p50={} us | p95={} us | p99={} us | throughput={:.1} qps",
        percentile(&par_sorted, 0.50),
        percentile(&par_sorted, 0.95),
        percentile(&par_sorted, 0.99),
        par_queries as f64 / par_s
    );

    let cache = Arc::new(RouteCache::new(65536, Duration::from_secs(600)));
    for req in &requests {
        let tz = req
            .origin
            .station_id
            .and_then(|sid| net.stations.get(sid as usize))
            .map(|s| s.timezone.as_str())
            .unwrap_or("UTC");
        let key = RouteCacheKey::from_request(req, 1, tz);
        let its = Arc::new(tp.route(&net, req, &empty_rt));
        cache.put_l1(key, its);
    }

    let l1_iters = 50_000usize;
    let mut l1_ns = Vec::with_capacity(l1_iters);
    let t_l1 = Instant::now();
    for i in 0..l1_iters {
        let req = &requests[i % requests.len()];
        let tz = req
            .origin
            .station_id
            .and_then(|sid| net.stations.get(sid as usize))
            .map(|s| s.timezone.as_str())
            .unwrap_or("UTC");
        let t0 = Instant::now();
        let key = RouteCacheKey::from_request(req, 1, tz);
        let hit = cache.get_l1(&key);
        std::hint::black_box(hit);
        l1_ns.push(t0.elapsed().as_nanos() as u64);
    }
    let l1_s = t_l1.elapsed().as_secs_f64();
    l1_ns.sort_unstable();
    println!("\n--- L1 Sharded Cache Lookup ({} queries) ---", l1_iters);
    println!(
        "p50={} ns | p95={} ns | p99={} ns | throughput={:.0} qps",
        percentile(&l1_ns, 0.50),
        percentile(&l1_ns, 0.95),
        percentile(&l1_ns, 0.99),
        l1_iters as f64 / l1_s
    );

    let tmp_dir = std::env::temp_dir().join(format!("umstieg-bench-node-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let cluster = ClusterNode::start(ClusterConfig {
        data_dir: tmp_dir.clone(),
        bind: "127.0.0.1:0".parse()?,
        advertise: None,
        peers: Vec::new(),
        k8s_service: None,
        k8s_namespace: None,
        replicas: 1,
        shards: 2,
        single_node: true,
        datacenter: "ch-bench".to_string(),
    })
    .await?;

    let engine = Arc::new(RoutingEngine::new(
        net.clone(),
        tp.clone(),
        cache.clone(),
        cluster.clone(),
        false,
    ));

    let mut engine_miss_us = Vec::new();
    let mut engine_hit_us = Vec::new();
    for req in &requests {
        let mut r_miss = req.clone();
        r_miss.departure_time_iso = "2026-12-22T08:15:00+01:00".to_string();
        let ex1 = engine.query(&r_miss).await;
        engine_miss_us.push(ex1.compute_us);
        let ex2 = engine.query(&r_miss).await;
        engine_hit_us.push(ex2.compute_us);
    }
    engine_miss_us.sort_unstable();
    engine_hit_us.sort_unstable();
    println!("\n--- Full Engine (Quorium + Cache + TP) ---");
    println!(
        "MISS p50={} us p99={} us | HIT p50={} us p99={} us",
        percentile(&engine_miss_us, 0.50),
        percentile(&engine_miss_us, 0.99),
        percentile(&engine_hit_us, 0.50),
        percentile(&engine_hit_us, 0.99),
    );

    let router = umstieg_backend::api::build_router(engine.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let http_addr = listener.local_addr()?;
    let srv = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    tokio::time::sleep(Duration::from_millis(30)).await;

    let mut http_hit_us = Vec::with_capacity(200);
    let body = serde_json::to_string(&RouteQueryRequest {
        origin: requests[0].origin.clone(),
        destination: requests[0].destination.clone(),
        departure_time_iso: "2026-12-22T08:15:00+01:00".to_string(),
        flight_options: None,
    })?;
    let raw_req = format!(
        "POST /api/v1/routes HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    for _ in 0..200 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let t0 = Instant::now();
        let mut stream = tokio::net::TcpStream::connect(http_addr).await?;
        stream.write_all(raw_req.as_bytes()).await?;
        let mut buf = Vec::with_capacity(4096);
        stream.read_to_end(&mut buf).await?;
        http_hit_us.push(t0.elapsed().as_micros() as u64);
    }
    http_hit_us.sort_unstable();
    println!("\n--- Live HTTP API POST /api/v1/routes (200 sequential requests) ---");
    println!(
        "p50={} us | p95={} us | p99={} us",
        percentile(&http_hit_us, 0.50),
        percentile(&http_hit_us, 0.95),
        percentile(&http_hit_us, 0.99),
    );

    srv.abort();
    cluster.shutdown().await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    Ok(())
}
