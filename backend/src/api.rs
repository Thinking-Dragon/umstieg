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
use crate::engine::RoutingEngine;
use crate::model::{RouteQueryRequest, StationSearchHit};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HealthResponse {
    status: &'static str,
    stations: usize,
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
struct InvalidateResponse {
    cache_epoch: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ClusterStateResponse {
    metadata: ClusterMetadata,
    health: ClusterHealthSnapshot,
}

pub fn build_router(engine: Arc<RoutingEngine>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/api/v1/routes", post(handle_routes))
        .route("/api/v1/stations/search", get(handle_station_search))
        .route("/api/v1/health", get(handle_health))
        .route("/api/v1/cluster/state", get(handle_cluster_state))
        .route("/api/v1/cluster/invalidate", post(handle_invalidate_cache))
        .route("/api/v1/cluster/delays", post(handle_set_delay))
        .layer(CompressionLayer::new())
        .layer(cors)
        .with_state(engine)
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
    let limit = params.limit.clamp(1, 50);
    Json(engine.network.search_stations(&params.q, limit))
}

async fn handle_health(State(engine): State<Arc<RoutingEngine>>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        stations: engine.network.stations.len(),
        patterns: engine.network.patterns.len(),
        trips: engine.network.pattern_trips.len(),
        hubs: engine.tp_index.num_hubs,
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
