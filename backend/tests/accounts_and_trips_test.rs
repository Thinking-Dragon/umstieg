use std::sync::Arc;

use uuid::Uuid;

use umstieg_backend::auth::{AuthConfig, AuthMode, AuthService};
use umstieg_backend::db::UserStore;
use umstieg_backend::flights::{AirportRegistry, FlightLookupRequest};
use umstieg_backend::model::{Itinerary, RouteEndpoint};
use umstieg_backend::trips::{CreateSavedTripRequest, TripService, UpdateSavedTripRequest};

#[test]
fn auth_mode_parsing_and_argon2_jwt_roundtrip() {
    assert_eq!(AuthMode::parse("disabled"), AuthMode::Disabled);
    assert_eq!(AuthMode::parse("required"), AuthMode::Required);
    assert_eq!(AuthMode::parse("optional"), AuthMode::Optional);
    assert_eq!(AuthMode::parse("unknown"), AuthMode::Optional);

    let hash = AuthService::hash_password("SwissRailways2026!").expect("hash password");
    assert!(AuthService::verify_password("SwissRailways2026!", &hash));
    assert!(!AuthService::verify_password("WrongPassword", &hash));

    let cfg = AuthConfig::from_env();
    let svc = AuthService::new(cfg, None);
    let uid = Uuid::new_v4();
    let sid = Uuid::new_v4();
    let token = svc
        .issue_access_token(uid, "rider@example.com", sid)
        .expect("issue jwt");
    let claims = svc.verify_access_token(&token).expect("verify jwt");
    assert_eq!(claims.user_id, uid);
    assert_eq!(claims.session_id, sid);
    assert_eq!(claims.email, "rider@example.com");
}

#[test]
fn flight_lookup_resolves_carrier_and_block_estimate() {
    let reg = AirportRegistry::load_from_dirs(
        std::path::Path::new("../datasets/clean"),
        std::path::Path::new("../datasets/clean"),
    );
    let resp = reg.lookup_flight(&FlightLookupRequest {
        flight_number: "LX 87".to_string(),
        date: "2026-12-31".to_string(),
        departure_iata: Some("YUL".to_string()),
        arrival_iata: Some("ZRH".to_string()),
    });
    assert_eq!(resp.carrier_iata, "LX");
    assert_eq!(resp.airline_name, "SWISS");
    assert!(resp.estimated_duration_min.unwrap_or(0) > 350);
}

#[tokio::test]
async fn postgres_auth_rotation_and_saved_trips_lifecycle() {
    let Ok(db_url) = std::env::var("UMSTIEG_DATABASE_URL") else {
        return;
    };
    let store = Arc::new(
        UserStore::connect_and_migrate(&db_url)
            .await
            .expect("connect test postgres"),
    );
    assert!(store.health_ok().await);

    let cfg = AuthConfig::from_env();
    let auth = AuthService::new(cfg.clone(), Some(store.clone()));
    let trips = TripService::new(Some(store), cfg);

    let email = format!("unit-{}@example.com", Uuid::new_v4().simple());
    let (reg, r1) = auth
        .register_local(&email, "UnitTestPass99!", "Unit Rider", "android", "TestPhone")
        .await
        .expect("register");
    assert!(reg.refresh_token.is_some());

    let (rot, r2) = auth
        .refresh_session(&r1, Some("android"))
        .await
        .expect("rotate refresh");
    assert_ne!(r1, r2);
    assert_eq!(rot.user.id, reg.user.id);

    let reuse = auth.refresh_session(&r1, Some("android")).await;
    assert!(reuse.is_err());

    let sample_it = Itinerary {
        id: "it-test-1".to_string(),
        tag: "Fastest".to_string(),
        summary_title: "IC 1".to_string(),
        departure_time_iso: "2027-01-10T09:15:00+01:00".to_string(),
        arrival_time_iso: "2027-01-10T10:11:00+01:00".to_string(),
        total_duration_sec: 3360,
        total_walk_sec: 120,
        total_walk_m: 140,
        transfers_count: 0,
        legs: Vec::new(),
        transfers: Vec::new(),
        fare_estimate: 25.0,
        fare_currency: Some("CHF".to_string()),
        ticketing: None,
        ticketing_segments: Vec::new(),
    };

    let saved = trips
        .create_trip(
            reg.user.id,
            CreateSavedTripRequest {
                title: "Zürich to Bern".to_string(),
                origin_point: RouteEndpoint {
                    label: "Zürich HB".to_string(),
                    lat: 47.3779,
                    lon: 8.5402,
                    station_id: None,
                },
                destination_point: RouteEndpoint {
                    label: "Bern".to_string(),
                    lat: 46.9488,
                    lon: 7.4391,
                    station_id: None,
                },
                origin_timezone: Some("Europe/Zurich".to_string()),
                itinerary: sample_it,
                alert_lead_minutes: Some(vec![1440, 60, 15]),
                notes: "Platform 31".to_string(),
                flights: Vec::new(),
            },
        )
        .await
        .expect("create saved trip");

    let list = trips.list_trips(reg.user.id).await.expect("list trips");
    assert_eq!(list.len(), 1);

    let updated = trips
        .update_trip(
            reg.user.id,
            saved.id,
            UpdateSavedTripRequest {
                title: Some("Zürich HB → Bern".to_string()),
                status: None,
                itinerary: None,
                alert_lead_minutes: Some(vec![90, 20]),
                notes: Some("Car 4".to_string()),
                offline_pinned: Some(true),
                flights: None,
            },
        )
        .await
        .expect("update trip");
    assert_eq!(updated.title, "Zürich HB → Bern");
    assert_eq!(updated.alert_lead_minutes, vec![90, 20]);

    trips
        .delete_trip(reg.user.id, saved.id)
        .await
        .expect("delete trip");
    let after = trips.list_trips(reg.user.id).await.expect("list after");
    assert!(after.is_empty());
}
