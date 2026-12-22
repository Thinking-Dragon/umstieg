use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use umstieg_backend::api::build_router;
use umstieg_backend::cache::RouteCache;
use umstieg_backend::cluster::{ClusterConfig, ClusterNode};
use umstieg_backend::engine::RoutingEngine;
use umstieg_backend::loader::load_or_build_network;
use umstieg_backend::transfer_patterns::TransferPatternIndex;

#[derive(Parser, Debug)]
#[command(name = "umstieg-backend", version, about = "HA public transit geo-routing server")]
struct Args {
    #[arg(long, env = "UMSTIEG_HTTP_BIND", default_value = "0.0.0.0:8080")]
    http_bind: SocketAddr,

    #[arg(long, env = "UMSTIEG_QUORIUM_BIND", default_value = "127.0.0.1:9100")]
    quorium_bind: SocketAddr,

    #[arg(long, env = "UMSTIEG_QUORIUM_ADVERTISE")]
    quorium_advertise: Option<SocketAddr>,

    #[arg(long, env = "UMSTIEG_PEERS", value_delimiter = ',')]
    peers: Vec<SocketAddr>,

    #[arg(long, env = "UMSTIEG_DATA_DIR", default_value = "./data/quorium-node")]
    data_dir: PathBuf,

    #[arg(long, env = "UMSTIEG_CLEAN_DIR", default_value = "../datasets/clean")]
    clean_dir: PathBuf,

    #[arg(long, env = "UMSTIEG_SNAPSHOT_DIR", default_value = "../datasets/clean")]
    snapshot_dir: PathBuf,

    #[arg(long, env = "UMSTIEG_HUBS", default_value_t = 512)]
    hubs: usize,

    #[arg(long, env = "UMSTIEG_REPLICAS", default_value_t = 3)]
    replicas: usize,

    #[arg(long, env = "UMSTIEG_SHARDS", default_value_t = 4)]
    shards: u64,

    #[arg(long, env = "UMSTIEG_SINGLE_NODE", default_value_t = true)]
    single_node: bool,

    #[arg(long, env = "UMSTIEG_DATACENTER", default_value = "ch-zh-1")]
    datacenter: String,

    #[arg(long, env = "UMSTIEG_CACHE_CAPACITY", default_value_t = 65536)]
    cache_capacity: usize,

    #[arg(long, env = "UMSTIEG_CACHE_TTL_SECS", default_value_t = 600)]
    cache_ttl_secs: u64,

    #[arg(long, env = "UMSTIEG_ENABLE_L2_CACHE", default_value_t = true)]
    enable_l2_cache: bool,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();

    let t0 = Instant::now();
    let net_snap = args.snapshot_dir.join("umstieg_network.bin");
    let network = Arc::new(
        load_or_build_network(&args.clean_dir, Some(&net_snap))
            .map_err(|e| format!("failed to load transit network: {e}"))?,
    );
    let load_ms = t0.elapsed().as_millis();

    let t1 = Instant::now();
    let tp_snap = args.snapshot_dir.join(format!("umstieg_tp_{}.bin", args.hubs));
    let tp_index = Arc::new(
        TransferPatternIndex::load_or_build(&network, args.hubs, Some(&tp_snap))
            .map_err(|e| format!("failed to build transfer patterns: {e}"))?,
    );
    let tp_ms = t1.elapsed().as_millis();

    tracing::info!(
        stations = network.stations.len(),
        patterns = network.patterns.len(),
        trips = network.pattern_trips.len(),
        hubs = tp_index.num_hubs,
        load_ms,
        tp_ms,
        "transit graph and transfer patterns ready"
    );

    let cluster = ClusterNode::start(ClusterConfig {
        data_dir: args.data_dir,
        bind: args.quorium_bind,
        advertise: args.quorium_advertise,
        peers: args.peers,
        replicas: args.replicas,
        shards: args.shards,
        single_node: args.single_node,
        datacenter: args.datacenter,
    })
    .await
    .map_err(|e| format!("cluster startup failed: {e}"))?;

    let dataset_version = format!(
        "ch-{}-{}",
        network.epoch_start_date,
        network.pattern_trips.len()
    );
    let _ = cluster
        .publish_dataset_metadata(
            dataset_version,
            network.stations.len() as u32,
            network.pattern_trips.len() as u32,
            tp_index.num_hubs as u32,
        )
        .await;

    let cache = Arc::new(RouteCache::new(
        args.cache_capacity,
        Duration::from_secs(args.cache_ttl_secs),
    ));

    let engine = Arc::new(RoutingEngine::new(
        network,
        tp_index,
        cache,
        cluster.clone(),
        args.enable_l2_cache,
    ));

    let router = build_router(engine);
    let listener = TcpListener::bind(args.http_bind).await?;
    tracing::info!(addr = %args.http_bind, "HTTP API listening");

    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;

    cluster.shutdown().await;
    Ok(())
}
