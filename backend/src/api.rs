use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};

use crate::cache::CacheStats;
use crate::cluster::{ClusterHealthSnapshot, ClusterMetadata, RealtimeOverlay};
use crate::engine::{DatasetReloadResult, RoutingEngine};
use crate::flights::PublicAirportsResponse;
use crate::model::{PlaceSearchHit, RouteQueryRequest, StationSearchHit};
use crate::regions::PublicAppConfig;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    status: &'static str,
    dataset_version: String,
    stations: usize,
    places: usize,
    walk_nodes: usize,
    transit_shape_hops: usize,
    patterns: usize,
    trips: usize,
    hubs: usize,
    cluster: ClusterHealthSnapshot,
    cache: CacheStats,
}

#[derive(Debug, Deserialize)]
struct StationSearchParams {
    #[serde(default)]
    q: String,
    #[serde(default)]
    lat: Option<f64>,
    #[serde(default)]
    lon: Option<f64>,
    #[serde(default = "default_search_limit")]
    limit: usize,
}

#[derive(Debug, Deserialize)]
struct PlaceSearchParams {
    #[serde(default)]
    q: String,
    #[serde(default)]
    lat: Option<f64>,
    #[serde(default)]
    lon: Option<f64>,
    #[serde(default = "default_search_limit")]
    limit: usize,
}

fn default_search_limit() -> usize {
    12
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DelayUpdateRequest {
    trip_id: u32,
    delay_s: i32,
    #[serde(default)]
    canceled: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchDelayResponse {
    applied: usize,
    cache_epoch: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DatasetReloadRequest {
    dataset_version: String,
    #[serde(default)]
    clean_dir: Option<String>,
    #[serde(default)]
    snapshot_dir: Option<String>,
    #[serde(default)]
    hubs: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InvalidateResponse {
    cache_epoch: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClusterStateResponse {
    metadata: ClusterMetadata,
    health: ClusterHealthSnapshot,
}

#[derive(Debug, Serialize)]
struct StationCatalogResponse {
    version: String,
    count: usize,
    stations: Vec<(u32, String, f64, f64, u16, String, String, u32)>,
}

pub fn build_router(engine: Arc<RoutingEngine>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/api/v1/config", get(handle_config))
        .route("/api/v1/flights/airports", get(handle_flight_airports))
        .route("/api/v1/routes", post(handle_routes))
        .route("/api/v1/stations/search", get(handle_station_search))
        .route("/api/v1/stations/catalog", get(handle_station_catalog))
        .route("/api/v1/places/search", get(handle_place_search))
        .route("/api/v1/health", get(handle_health))
        .route("/api/v1/cluster/state", get(handle_cluster_state))
        .route("/api/v1/cluster/invalidate", post(handle_invalidate_cache))
        .route("/api/v1/cluster/delays", post(handle_set_delay))
        .route("/api/v1/cluster/delays/batch", post(handle_set_delays_batch))
        .route("/api/v1/cluster/dataset/reload", post(handle_dataset_reload))
        .layer(CompressionLayer::new())
        .layer(cors)
        .with_state(engine)
}

async fn handle_config(State(engine): State<Arc<RoutingEngine>>) -> Json<PublicAppConfig> {
    let snap = engine.active_snapshot();
    Json(snap.regions.public_config())
}

async fn handle_flight_airports(
    State(engine): State<Arc<RoutingEngine>>,
) -> Json<PublicAirportsResponse> {
    let snap = engine.active_snapshot();
    Json(snap.airports.public_airports_response())
}

async fn handle_routes(
    State(engine): State<Arc<RoutingEngine>>,
    Json(req): Json<RouteQueryRequest>,
) -> impl IntoResponse {
    let exec = engine.query(&req).await;
    let mut headers = HeaderMap::new();
    headers.insert("X-Umstieg-Cache", HeaderValue::from_static(exec.cache_tier));
    if let Ok(v) = HeaderValue::from_str(&exec.compute_us.to_string()) {
        headers.insert("X-Umstieg-Compute-Us", v);
    }
    if let Ok(v) = HeaderValue::from_str(&engine.cluster.raw().status().id.to_string()) {
        headers.insert("X-Umstieg-Node-Id", v);
    }
    (StatusCode::OK, headers, Json(exec.response))
}

async fn handle_station_search(
    State(engine): State<Arc<RoutingEngine>>,
    Query(params): Query<StationSearchParams>,
) -> Json<Vec<StationSearchHit>> {
    let snap = engine.active_snapshot();
    let limit = params.limit.clamp(1, 50);
    Json(
        snap.network
            .search_stations(&params.q, params.lat, params.lon, limit),
    )
}

async fn handle_place_search(
    State(engine): State<Arc<RoutingEngine>>,
    Query(params): Query<PlaceSearchParams>,
) -> Json<Vec<PlaceSearchHit>> {
    let snap = engine.active_snapshot();
    let limit = params.limit.clamp(1, 30);
    Json(
        snap.network
            .search_places(&params.q, params.lat, params.lon, limit),
    )
}

async fn handle_station_catalog(
    State(engine): State<Arc<RoutingEngine>>,
) -> Json<StationCatalogResponse> {
    let snap = engine.active_snapshot();
    let stations: Vec<(u32, String, f64, f64, u16, String, String, u32)> = snap
        .network
        .rank_order
        .iter()
        .map(|&id| {
            let st = &snap.network.stations[id as usize];
            (
                st.id,
                st.name.clone(),
                ((st.lat as f64) * 100_000.0).round() / 100_000.0,
                ((st.lon as f64) * 100_000.0).round() / 100_000.0,
                st.modes_mask,
                st.region_id.clone(),
                st.timezone.clone(),
                st.rank,
            )
        })
        .collect();
    let count = stations.len();
    Json(StationCatalogResponse {
        version: snap.version.clone(),
        count,
        stations,
    })
}

async fn handle_health(State(engine): State<Arc<RoutingEngine>>) -> Json<HealthResponse> {
    let snap = engine.active_snapshot();
    Json(HealthResponse {
        status: "ok",
        dataset_version: snap.version.clone(),
        stations: snap.network.stations.len(),
        places: snap.network.places.len(),
        walk_nodes: snap
            .walk_graph
            .as_ref()
            .map(|g| g.node_lats.len())
            .unwrap_or(0),
        transit_shape_hops: snap
            .transit_shapes
            .as_ref()
            .map(|s| s.hop_count())
            .unwrap_or(0),
        patterns: snap.network.patterns.len(),
        trips: snap.network.pattern_trips.len(),
        hubs: snap.tp_index.num_hubs,
        cluster: engine.cluster.health_snapshot(),
        cache: engine.cache.stats(),
    })
}

async fn handle_cluster_state(
    State(engine): State<Arc<RoutingEngine>>,
) -> Result<Json<ClusterStateResponse>, (StatusCode, String)> {
    let metadata = engine
        .cluster
        .get_metadata()
        .await
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    Ok(Json(ClusterStateResponse {
        metadata,
        health: engine.cluster.health_snapshot(),
    }))
}

async fn handle_invalidate_cache(
    State(engine): State<Arc<RoutingEngine>>,
) -> Result<Json<InvalidateResponse>, (StatusCode, String)> {
    let cache_epoch = engine
        .cluster
        .bump_cache_epoch()
        .await
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    Ok(Json(InvalidateResponse { cache_epoch }))
}

async fn handle_set_delay(
    State(engine): State<Arc<RoutingEngine>>,
    Json(req): Json<DelayUpdateRequest>,
) -> Result<Json<RealtimeOverlay>, (StatusCode, String)> {
    let overlay = engine
        .cluster
        .set_trip_delay(req.trip_id, req.delay_s, req.canceled)
        .await
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    Ok(Json(overlay))
}

async fn handle_set_delays_batch(
    State(engine): State<Arc<RoutingEngine>>,
    Json(reqs): Json<Vec<DelayUpdateRequest>>,
) -> Result<Json<BatchDelayResponse>, (StatusCode, String)> {
    let tuples: Vec<(u32, i32, bool)> = reqs
        .into_iter()
        .map(|r| (r.trip_id, r.delay_s, r.canceled))
        .collect();
    let (applied, cache_epoch) = engine
        .cluster
        .set_trip_delays_batch(&tuples)
        .await
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    Ok(Json(BatchDelayResponse {
        applied,
        cache_epoch,
    }))
}

async fn handle_dataset_reload(
    State(engine): State<Arc<RoutingEngine>>,
    Json(req): Json<DatasetReloadRequest>,
) -> Result<Json<DatasetReloadResult>, (StatusCode, String)> {
    let current = engine.active_snapshot();
    let clean_dir = req
        .clean_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| current.clean_dir.clone());
    let snapshot_dir = req
        .snapshot_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| current.snapshot_dir.clone());
    let hubs = req.hubs.unwrap_or(engine.default_hubs);

    let result = engine
        .trigger_cluster_reload(req.dataset_version, clean_dir, snapshot_dir, hubs)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(result))
}
