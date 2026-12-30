use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{Path, Query, State};
use axum::http::header::{SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};
use uuid::Uuid;

use crate::auth::{
    AuthConfig, AuthMode, AuthService, AuthenticatedUser, PublicAuthConfig, UserProfile,
};
use crate::cache::CacheStats;
use crate::cluster::{ClusterHealthSnapshot, ClusterMetadata, RealtimeOverlay};
use crate::engine::{DatasetReloadResult, RoutingEngine};
use crate::flights::{
    FlightLookupRequest, FlightLookupResponse, MultiLegFlightRouteRequest,
    MultiLegFlightRouteResponse, PublicAirportsResponse,
};
use crate::model::{PlaceSearchHit, RouteQueryRequest, StationSearchHit};
use crate::regions::PublicAppConfig;
use crate::trips::{
    CreateSavedTripRequest, DueNotificationItem, LiveTripRecheckResult, NotificationEndpointInfo,
    NotificationEndpointRequest, SavedTripRecord, TripService, UpdateSavedTripRequest,
};

#[derive(Clone)]
pub struct ApiState {
    pub engine: Arc<RoutingEngine>,
    pub auth: Arc<AuthService>,
    pub trips: Arc<TripService>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiErrorBody {
    error: String,
}

fn api_error(status: u16, message: impl Into<String>) -> Response {
    let code = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (
        code,
        Json(ApiErrorBody {
            error: message.into(),
        }),
    )
        .into_response()
}

fn attach_cookies(headers: &mut HeaderMap, cookies: &[String]) {
    for cookie in cookies {
        if let Ok(val) = HeaderValue::from_str(cookie) {
            headers.append(SET_COOKIE, val);
        }
    }
}

fn require_user(state: &ApiState, headers: &HeaderMap) -> Result<AuthenticatedUser, Response> {
    if state.auth.config.mode == AuthMode::Disabled {
        return Err(api_error(403, "accounts are disabled on this deployment"));
    }
    state
        .auth
        .extract_user(headers)
        .ok_or_else(|| api_error(401, "authentication required"))
}

fn enforce_required_mode(state: &ApiState, headers: &HeaderMap) -> Result<(), Response> {
    if state.auth.config.mode == AuthMode::Required && state.auth.extract_user(headers).is_none() {
        return Err(api_error(401, "sign in required to use this deployment"));
    }
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigResponse {
    #[serde(flatten)]
    app: PublicAppConfig,
    auth: PublicAuthConfig,
}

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
    database_ready: bool,
    auth_mode: &'static str,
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegisterRequest {
    email: String,
    password: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    client_kind: Option<String>,
    #[serde(default)]
    device_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LoginRequest {
    email: String,
    password: String,
    #[serde(default)]
    client_kind: Option<String>,
    #[serde(default)]
    device_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RefreshRequest {
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    client_kind: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LogoutRequest {
    #[serde(default)]
    refresh_token: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProfileRequest {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    preferences: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct OidcStartParams {
    #[serde(default = "default_client_kind")]
    client: String,
    #[serde(default = "default_redirect")]
    redirect: String,
    #[serde(default)]
    link: bool,
}

fn default_client_kind() -> String {
    "web".to_string()
}

fn default_redirect() -> String {
    "/".to_string()
}

#[derive(Debug, Deserialize)]
struct OidcCallbackParams {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

fn client_device_label(headers: &HeaderMap, explicit: Option<&str>) -> String {
    if let Some(d) = explicit {
        let trimmed = d.trim();
        if !trimmed.is_empty() {
            return trimmed.chars().take(120).collect();
        }
    }
    headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.chars().take(120).collect())
        .unwrap_or_else(|| "Umstieg Client".to_string())
}

pub fn build_router(engine: Arc<RoutingEngine>) -> Router {
    let auth_config = AuthConfig::from_env();
    let auth = Arc::new(AuthService::new(auth_config.clone(), None));
    let trips = Arc::new(TripService::new(None, auth_config));
    build_router_with_services(engine, auth, trips)
}

pub fn build_router_with_services(
    engine: Arc<RoutingEngine>,
    auth: Arc<AuthService>,
    trips: Arc<TripService>,
) -> Router {
    let state = ApiState {
        engine,
        auth,
        trips,
    };

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers(Any);

    Router::new()
        .route("/api/v1/config", get(handle_config))
        .route("/api/v1/health", get(handle_health))
        .route("/api/v1/auth/register", post(handle_auth_register))
        .route("/api/v1/auth/login", post(handle_auth_login))
        .route("/api/v1/auth/refresh", post(handle_auth_refresh))
        .route("/api/v1/auth/logout", post(handle_auth_logout))
        .route("/api/v1/auth/oidc/google/start", get(handle_oidc_google_start))
        .route(
            "/api/v1/auth/oidc/google/callback",
            get(handle_oidc_google_callback),
        )
        .route("/api/v1/me", get(handle_me_get).patch(handle_me_patch))
        .route("/api/v1/flights/airports", get(handle_flight_airports))
        .route("/api/v1/flights/lookup", post(handle_flight_lookup))
        .route("/api/v1/routes", post(handle_routes))
        .route(
            "/api/v1/routes/from-flights",
            post(handle_routes_from_flights),
        )
        .route("/api/v1/trips", get(handle_trips_list).post(handle_trips_create))
        .route(
            "/api/v1/trips/{id}",
            get(handle_trip_get)
                .patch(handle_trip_update)
                .delete(handle_trip_delete),
        )
        .route("/api/v1/trips/{id}/recheck", post(handle_trip_recheck))
        .route(
            "/api/v1/notifications/endpoints",
            get(handle_notification_endpoints_list).post(handle_notification_endpoints_register),
        )
        .route(
            "/api/v1/notifications/endpoints/{id}",
            delete(handle_notification_endpoints_delete),
        )
        .route(
            "/api/v1/notifications/upcoming",
            get(handle_notifications_upcoming),
        )
        .route("/api/v1/stations/search", get(handle_station_search))
        .route("/api/v1/stations/catalog", get(handle_station_catalog))
        .route("/api/v1/places/search", get(handle_place_search))
        .route("/api/v1/cluster/state", get(handle_cluster_state))
        .route("/api/v1/cluster/invalidate", post(handle_invalidate_cache))
        .route("/api/v1/cluster/delays", post(handle_set_delay))
        .route("/api/v1/cluster/delays/batch", post(handle_set_delays_batch))
        .route("/api/v1/cluster/dataset/reload", post(handle_dataset_reload))
        .layer(CompressionLayer::new())
        .layer(cors)
        .with_state(state)
}

async fn handle_config(State(state): State<ApiState>) -> Json<ConfigResponse> {
    let snap = state.engine.active_snapshot();
    Json(ConfigResponse {
        app: snap.regions.public_config(),
        auth: state.auth.public_config(),
    })
}

async fn handle_auth_register(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<RegisterRequest>,
) -> Response {
    let client_kind = req
        .client_kind
        .as_deref()
        .unwrap_or("web")
        .trim()
        .to_ascii_lowercase();
    let device_name = client_device_label(&headers, req.device_name.as_deref());
    match state
        .auth
        .register_local(
            &req.email,
            &req.password,
            &req.display_name,
            &client_kind,
            &device_name,
        )
        .await
    {
        Ok((resp, raw_refresh)) => {
            let mut out_headers = HeaderMap::new();
            if client_kind == "web" {
                let cookies = state
                    .auth
                    .build_session_cookies(&resp.access_token, &raw_refresh);
                attach_cookies(&mut out_headers, &cookies);
            }
            (StatusCode::CREATED, out_headers, Json(resp)).into_response()
        }
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_auth_login(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Response {
    let client_kind = req
        .client_kind
        .as_deref()
        .unwrap_or("web")
        .trim()
        .to_ascii_lowercase();
    let device_name = client_device_label(&headers, req.device_name.as_deref());
    match state
        .auth
        .login_local(&req.email, &req.password, &client_kind, &device_name)
        .await
    {
        Ok((resp, raw_refresh)) => {
            let mut out_headers = HeaderMap::new();
            if client_kind == "web" {
                let cookies = state
                    .auth
                    .build_session_cookies(&resp.access_token, &raw_refresh);
                attach_cookies(&mut out_headers, &cookies);
            }
            (StatusCode::OK, out_headers, Json(resp)).into_response()
        }
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_auth_refresh(
    State(state): State<ApiState>,
    headers: HeaderMap,
    body: Option<Json<RefreshRequest>>,
) -> Response {
    let (body_token, client_kind_hint) = match body {
        Some(Json(req)) => (req.refresh_token, req.client_kind),
        None => (None, None),
    };
    let Some(raw_refresh) = state
        .auth
        .extract_refresh_token(&headers, body_token.as_deref())
    else {
        return api_error(401, "missing refresh token");
    };
    match state
        .auth
        .refresh_session(&raw_refresh, client_kind_hint.as_deref())
        .await
    {
        Ok((resp, new_refresh)) => {
            let mut out_headers = HeaderMap::new();
            if resp.refresh_token.is_none() {
                let cookies = state
                    .auth
                    .build_session_cookies(&resp.access_token, &new_refresh);
                attach_cookies(&mut out_headers, &cookies);
            }
            (StatusCode::OK, out_headers, Json(resp)).into_response()
        }
        Err((code, msg)) => {
            let mut out_headers = HeaderMap::new();
            attach_cookies(&mut out_headers, &state.auth.build_clear_cookies());
            let status = StatusCode::from_u16(code).unwrap_or(StatusCode::UNAUTHORIZED);
            (status, out_headers, Json(ApiErrorBody { error: msg })).into_response()
        }
    }
}

async fn handle_auth_logout(
    State(state): State<ApiState>,
    headers: HeaderMap,
    body: Option<Json<LogoutRequest>>,
) -> Response {
    let body_token = body.and_then(|Json(r)| r.refresh_token);
    let raw_refresh = state
        .auth
        .extract_refresh_token(&headers, body_token.as_deref());
    let session_id = state.auth.extract_user(&headers).map(|u| u.session_id);
    let _ = state
        .auth
        .logout(raw_refresh.as_deref(), session_id)
        .await;
    let mut out_headers = HeaderMap::new();
    attach_cookies(&mut out_headers, &state.auth.build_clear_cookies());
    (StatusCode::NO_CONTENT, out_headers).into_response()
}

async fn handle_oidc_google_start(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(params): Query<OidcStartParams>,
) -> Response {
    let link_user_id = if params.link {
        state.auth.extract_user(&headers).map(|u| u.user_id)
    } else {
        None
    };
    let client_kind = if params.client.eq_ignore_ascii_case("android") {
        "android"
    } else {
        "web"
    };
    match state
        .auth
        .start_google_oidc(client_kind, &params.redirect, link_user_id)
        .await
    {
        Ok(auth_url) => Redirect::temporary(&auth_url).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_oidc_google_callback(
    State(state): State<ApiState>,
    Query(params): Query<OidcCallbackParams>,
) -> Response {
    if let Some(err) = params.error {
        let target = format!("/?authError={}", urlencoding::encode(&err));
        return Redirect::temporary(&target).into_response();
    }
    let (Some(code), Some(oidc_state)) = (params.code, params.state) else {
        return api_error(400, "missing OIDC code or state");
    };
    match state.auth.finish_google_oidc(&code, &oidc_state).await {
        Ok((resp, raw_refresh, client_kind, redirect_after)) => {
            if client_kind == "android" {
                let target = format!(
                    "umstieg://auth/callback#accessToken={}&refreshToken={}",
                    urlencoding::encode(&resp.access_token),
                    urlencoding::encode(&raw_refresh),
                );
                return Redirect::temporary(&target).into_response();
            }
            let mut out_headers = HeaderMap::new();
            let cookies = state
                .auth
                .build_session_cookies(&resp.access_token, &raw_refresh);
            attach_cookies(&mut out_headers, &cookies);
            let target = if redirect_after.starts_with('/') {
                redirect_after
            } else {
                "/".to_string()
            };
            (out_headers, Redirect::temporary(&target)).into_response()
        }
        Err((code, msg)) => {
            let target = format!(
                "/?authError={}&authCode={}",
                urlencoding::encode(&msg),
                code
            );
            Redirect::temporary(&target).into_response()
        }
    }
}

async fn handle_me_get(State(state): State<ApiState>, headers: HeaderMap) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.auth.get_user_profile(user.user_id).await {
        Ok(profile) => Json::<UserProfile>(profile).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_me_patch(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<UpdateProfileRequest>,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state
        .auth
        .update_profile(user.user_id, req.display_name.as_deref(), req.preferences)
        .await
    {
        Ok(profile) => Json::<UserProfile>(profile).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_flight_airports(
    State(state): State<ApiState>,
) -> Json<PublicAirportsResponse> {
    let snap = state.engine.active_snapshot();
    Json(snap.airports.public_airports_response())
}

async fn handle_flight_lookup(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<FlightLookupRequest>,
) -> Response {
    if let Err(r) = enforce_required_mode(&state, &headers) {
        return r;
    }
    let snap = state.engine.active_snapshot();
    Json::<FlightLookupResponse>(snap.airports.lookup_flight(&req)).into_response()
}

async fn handle_routes(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<RouteQueryRequest>,
) -> Response {
    if let Err(r) = enforce_required_mode(&state, &headers) {
        return r;
    }
    let exec = state.engine.query(&req).await;
    let mut out_headers = HeaderMap::new();
    out_headers.insert("X-Umstieg-Cache", HeaderValue::from_static(exec.cache_tier));
    if let Ok(v) = HeaderValue::from_str(&exec.compute_us.to_string()) {
        out_headers.insert("X-Umstieg-Compute-Us", v);
    }
    if let Ok(v) = HeaderValue::from_str(&state.engine.cluster.raw().status().id.to_string()) {
        out_headers.insert("X-Umstieg-Node-Id", v);
    }
    (StatusCode::OK, out_headers, Json(exec.response)).into_response()
}

async fn handle_routes_from_flights(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<MultiLegFlightRouteRequest>,
) -> Response {
    if let Err(r) = enforce_required_mode(&state, &headers) {
        return r;
    }
    let t0 = Instant::now();
    let snap = state.engine.active_snapshot();
    let rt_handle = state.engine.cluster.rt_overlays_handle();
    let composed = {
        let rt_guard = rt_handle.read();
        snap.airports.compose_multi_leg_flight_itineraries(
            &snap.network,
            &snap.tp_index,
            snap.walk_graph.as_deref(),
            &snap.regions,
            &snap.tariffs,
            &req,
            &rt_guard,
        )
    };
    match composed {
        Ok((layovers, mut itineraries)) => {
            if let Some(ts) = &snap.transit_shapes {
                for it in &mut itineraries {
                    ts.enhance_itinerary(it);
                }
            }
            let resp = MultiLegFlightRouteResponse {
                query_id: format!("flt-{}", Uuid::new_v4().simple()),
                computed_at_iso: Utc::now().to_rfc3339(),
                layovers,
                itineraries,
            };
            let mut out_headers = HeaderMap::new();
            if let Ok(v) = HeaderValue::from_str(&t0.elapsed().as_micros().to_string()) {
                out_headers.insert("X-Umstieg-Compute-Us", v);
            }
            (StatusCode::OK, out_headers, Json(resp)).into_response()
        }
        Err(msg) => api_error(400, msg),
    }
}

async fn handle_trips_list(State(state): State<ApiState>, headers: HeaderMap) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.list_trips(user.user_id).await {
        Ok(items) => Json::<Vec<SavedTripRecord>>(items).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_trips_create(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<CreateSavedTripRequest>,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.create_trip(user.user_id, req).await {
        Ok(trip) => (StatusCode::CREATED, Json::<SavedTripRecord>(trip)).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_trip_get(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.get_trip(user.user_id, id).await {
        Ok(trip) => Json::<SavedTripRecord>(trip).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_trip_update(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateSavedTripRequest>,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.update_trip(user.user_id, id, req).await {
        Ok(trip) => Json::<SavedTripRecord>(trip).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_trip_delete(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.delete_trip(user.user_id, id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_trip_recheck(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state
        .trips
        .recheck_trip(user.user_id, id, &state.engine)
        .await
    {
        Ok(result) => Json::<LiveTripRecheckResult>(result).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_notification_endpoints_list(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.list_endpoints(user.user_id).await {
        Ok(items) => Json::<Vec<NotificationEndpointInfo>>(items).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_notification_endpoints_register(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(req): Json<NotificationEndpointRequest>,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.register_endpoint(user.user_id, req).await {
        Ok(ep) => (StatusCode::CREATED, Json::<NotificationEndpointInfo>(ep)).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_notification_endpoints_delete(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.delete_endpoint(user.user_id, id).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_notifications_upcoming(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Response {
    let user = match require_user(&state, &headers) {
        Ok(u) => u,
        Err(r) => return r,
    };
    match state.trips.list_recent_notifications(user.user_id).await {
        Ok(items) => Json::<Vec<DueNotificationItem>>(items).into_response(),
        Err((code, msg)) => api_error(code, msg),
    }
}

async fn handle_station_search(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(params): Query<StationSearchParams>,
) -> Response {
    if let Err(r) = enforce_required_mode(&state, &headers) {
        return r;
    }
    let snap = state.engine.active_snapshot();
    let limit = params.limit.clamp(1, 50);
    Json::<Vec<StationSearchHit>>(
        snap.network
            .search_stations(&params.q, params.lat, params.lon, limit),
    )
    .into_response()
}

async fn handle_place_search(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(params): Query<PlaceSearchParams>,
) -> Response {
    if let Err(r) = enforce_required_mode(&state, &headers) {
        return r;
    }
    let snap = state.engine.active_snapshot();
    let limit = params.limit.clamp(1, 30);
    Json::<Vec<PlaceSearchHit>>(
        snap.network
            .search_places(&params.q, params.lat, params.lon, limit),
    )
    .into_response()
}

async fn handle_station_catalog(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = enforce_required_mode(&state, &headers) {
        return r;
    }
    let snap = state.engine.active_snapshot();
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
    .into_response()
}

async fn handle_health(State(state): State<ApiState>) -> Json<HealthResponse> {
    let snap = state.engine.active_snapshot();
    let database_ready = match &state.auth.store {
        Some(store) => store.health_ok().await,
        None => false,
    };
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
        database_ready,
        auth_mode: state.auth.config.mode.as_str(),
        cluster: state.engine.cluster.health_snapshot(),
        cache: state.engine.cache.stats(),
    })
}

async fn handle_cluster_state(
    State(state): State<ApiState>,
) -> Result<Json<ClusterStateResponse>, (StatusCode, String)> {
    let metadata = state
        .engine
        .cluster
        .get_metadata()
        .await
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    Ok(Json(ClusterStateResponse {
        metadata,
        health: state.engine.cluster.health_snapshot(),
    }))
}

async fn handle_invalidate_cache(
    State(state): State<ApiState>,
) -> Result<Json<InvalidateResponse>, (StatusCode, String)> {
    let cache_epoch = state
        .engine
        .cluster
        .bump_cache_epoch()
        .await
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    Ok(Json(InvalidateResponse { cache_epoch }))
}

async fn handle_set_delay(
    State(state): State<ApiState>,
    Json(req): Json<DelayUpdateRequest>,
) -> Result<Json<RealtimeOverlay>, (StatusCode, String)> {
    let overlay = state
        .engine
        .cluster
        .set_trip_delay(req.trip_id, req.delay_s, req.canceled)
        .await
        .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    Ok(Json(overlay))
}

async fn handle_set_delays_batch(
    State(state): State<ApiState>,
    Json(reqs): Json<Vec<DelayUpdateRequest>>,
) -> Result<Json<BatchDelayResponse>, (StatusCode, String)> {
    let tuples: Vec<(u32, i32, bool)> = reqs
        .into_iter()
        .map(|r| (r.trip_id, r.delay_s, r.canceled))
        .collect();
    let (applied, cache_epoch) = state
        .engine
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
    State(state): State<ApiState>,
    Json(req): Json<DatasetReloadRequest>,
) -> Result<Json<DatasetReloadResult>, (StatusCode, String)> {
    let current = state.engine.active_snapshot();
    let clean_dir = req
        .clean_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| current.clean_dir.clone());
    let snapshot_dir = req
        .snapshot_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| current.snapshot_dir.clone());
    let hubs = req.hubs.unwrap_or(state.engine.default_hubs);

    let result = state
        .engine
        .trigger_cluster_reload(req.dataset_version, clean_dir, snapshot_dir, hubs)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(result))
}
