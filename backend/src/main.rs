use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use umstieg_backend::api::build_router_with_services;
use umstieg_backend::auth::{AuthConfig, AuthMode, AuthService};
use umstieg_backend::cache::RouteCache;
use umstieg_backend::cluster::{ClusterConfig, ClusterNode};
use umstieg_backend::db::UserStore;
use umstieg_backend::engine::{RoutingEngine, load_snapshot_bundle};
use umstieg_backend::trips::TripService;

#[derive(Parser, Debug)]
#[command(name = "umstieg-backend", version, about = "HA public transit geo-routing server")]
struct Args {
    #[arg(long, env = "UMSTIEG_HTTP_BIND", default_value = "0.0.0.0:8080")]
    http_bind: SocketAddr,

    #[arg(long, env = "UMSTIEG_QUORIUM_BIND", default_value = "0.0.0.0:9100")]
    quorium_bind: SocketAddr,

    #[arg(long, env = "UMSTIEG_QUORIUM_ADVERTISE")]
    quorium_advertise: Option<String>,

    #[arg(long, env = "UMSTIEG_PEERS", value_delimiter = ',')]
    peers: Vec<SocketAddr>,

    #[arg(long, env = "UMSTIEG_K8S_SERVICE")]
    k8s_service: Option<String>,

    #[arg(long, env = "UMSTIEG_K8S_NAMESPACE")]
    k8s_namespace: Option<String>,

    #[arg(long, env = "UMSTIEG_DATA_DIR", default_value = "./data/quorium-node")]
    data_dir: PathBuf,

    #[arg(long, env = "UMSTIEG_CLEAN_DIR", default_value = "../datasets/clean")]
    clean_dir: PathBuf,

    #[arg(long, env = "UMSTIEG_SNAPSHOT_DIR", default_value = "../datasets/clean")]
    snapshot_dir: PathBuf,

    #[arg(long, env = "UMSTIEG_DATASET_VERSION")]
    dataset_version: Option<String>,

    #[arg(long, env = "UMSTIEG_HUBS", default_value_t = 512)]
    hubs: usize,

    #[arg(long, env = "UMSTIEG_REPLICAS", default_value_t = 3)]
    replicas: usize,

    #[arg(long, env = "UMSTIEG_SHARDS", default_value_t = 4)]
    shards: u64,

    #[arg(long, env = "UMSTIEG_SINGLE_NODE", default_value_t = true)]
    single_node: bool,

    #[arg(long, env = "UMSTIEG_DATACENTER", default_value = "default")]
    datacenter: String,

    #[arg(long, env = "UMSTIEG_CACHE_CAPACITY", default_value_t = 65536)]
    cache_capacity: usize,

    #[arg(long, env = "UMSTIEG_CACHE_TTL_SECS", default_value_t = 600)]
    cache_ttl_secs: u64,

    #[arg(long, env = "UMSTIEG_ENABLE_L2_CACHE", default_value_t = false)]
    enable_l2_cache: bool,

    #[arg(long, env = "UMSTIEG_SYNC_POLL_SECS", default_value_t = 5)]
    sync_poll_secs: u64,

    #[arg(long, env = "UMSTIEG_DATABASE_URL")]
    database_url: Option<String>,

    #[arg(long, default_value_t = false)]
    build_snapshot_only: bool,
}

async fn resolve_advertise(raw: Option<&str>) -> Option<SocketAddr> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(addr) = s.parse::<SocketAddr>() {
        return Some(addr);
    }
    tokio::net::lookup_host(s).await.ok()?.next()
}

fn prepare_quorium_data_dir(data_dir: &PathBuf, advertise: Option<SocketAddr>) {
    let Some(addr) = advertise else {
        return;
    };
    let marker = data_dir.join(".advertise_addr");
    let current = addr.to_string();
    let prev = std::fs::read_to_string(&marker).ok();
    let changed = match prev.as_deref().map(str::trim) {
        Some(old) => old != current,
        None => std::fs::read_dir(data_dir)
            .map(|rd| {
                rd.flatten()
                    .any(|e| e.file_name().to_str() != Some("lost+found"))
            })
            .unwrap_or(false),
    };
    if changed {
        if let Ok(entries) = std::fs::read_dir(data_dir) {
            for entry in entries.flatten() {
                if entry.file_name().to_str() == Some("lost+found") {
                    continue;
                }
                let p = entry.path();
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(&p);
                } else {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        tracing::info!(
            advertise = %current,
            prev = prev.as_deref().unwrap_or("none"),
            "reset stale quorium state for updated pod advertise address"
        );
    }
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(&marker, &current);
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
    let (network, tp_index, walk_graph) =
        load_snapshot_bundle(&args.clean_dir, &args.snapshot_dir, args.hubs)
            .map_err(|e| format!("failed to load transit bundle: {e}"))?;
    let total_load_ms = t0.elapsed().as_millis();
    let walk_nodes = walk_graph.as_ref().map(|g| g.node_lats.len()).unwrap_or(0);

    tracing::info!(
        stations = network.stations.len(),
        places = network.places.len(),
        walk_nodes,
        patterns = network.patterns.len(),
        trips = network.pattern_trips.len(),
        hubs = tp_index.num_hubs,
        total_load_ms,
        "transit graph and transfer patterns ready"
    );

    if args.build_snapshot_only {
        return Ok(());
    }

    let advertise = resolve_advertise(args.quorium_advertise.as_deref()).await;
    if !args.single_node {
        prepare_quorium_data_dir(&args.data_dir, advertise);
    }
    let cluster = ClusterNode::start(ClusterConfig {
        data_dir: args.data_dir,
        bind: args.quorium_bind,
        advertise,
        peers: args.peers,
        k8s_service: args.k8s_service,
        k8s_namespace: args.k8s_namespace,
        replicas: args.replicas,
        shards: args.shards,
        single_node: args.single_node,
        datacenter: args.datacenter,
    })
    .await
    .map_err(|e| format!("cluster startup failed: {e}"))?;

    let dataset_version = args.dataset_version.unwrap_or_else(|| {
        format!(
            "ds-{}-{}",
            network.epoch_start_date,
            network.pattern_trips.len()
        )
    });

    let _ = cluster
        .publish_dataset_metadata(
            dataset_version.clone(),
            args.clean_dir.to_string_lossy().into_owned(),
            args.snapshot_dir.to_string_lossy().into_owned(),
            network.stations.len() as u32,
            network.pattern_trips.len() as u32,
            tp_index.num_hubs as u32,
        )
        .await;

    let cache = Arc::new(RouteCache::new(
        args.cache_capacity,
        Duration::from_secs(args.cache_ttl_secs),
    ));

    let engine = Arc::new(RoutingEngine::with_version(
        dataset_version,
        args.clean_dir,
        args.snapshot_dir,
        Arc::new(network),
        Arc::new(tp_index),
        walk_graph.map(Arc::new),
        cache,
        cluster.clone(),
        args.enable_l2_cache,
        args.hubs,
    ));

    let auth_config = AuthConfig::from_env();
    let user_store = match args.database_url.as_deref().map(str::trim) {
        Some(url) if !url.is_empty() && auth_config.mode != AuthMode::Disabled => {
            match UserStore::connect_and_migrate(url).await {
                Ok(store) => {
                    tracing::info!("PostgreSQL user store connected and migrated");
                    Some(Arc::new(store))
                }
                Err(err) => {
                    tracing::warn!(error = %err, "PostgreSQL unavailable; running in guest-only mode");
                    None
                }
            }
        }
        _ => None,
    };

    let auth = Arc::new(AuthService::new(auth_config.clone(), user_store.clone()));
    let trips = Arc::new(TripService::new(user_store, auth_config));

    let sync_handle = RoutingEngine::spawn_cluster_sync_watcher(
        engine.clone(),
        Duration::from_secs(args.sync_poll_secs.max(1)),
    );
    let flight_sync_handle = engine.active_snapshot().airports.spawn_background_sync();
    let watchdog_handle = trips.spawn_watchdog(engine.clone());

    let router = build_router_with_services(engine, auth, trips);
    let listener = TcpListener::bind(args.http_bind).await?;
    tracing::info!(addr = %args.http_bind, "HTTP API listening");

    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;

    watchdog_handle.abort();
    flight_sync_handle.abort();
    sync_handle.abort();
    cluster.shutdown().await;
    Ok(())
}
