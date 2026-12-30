use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

pub struct UserStore {
    pub pool: PgPool,
}

const SCHEMA_STATEMENTS: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS users (
        id UUID PRIMARY KEY,
        email TEXT NOT NULL,
        email_lower TEXT NOT NULL UNIQUE,
        email_verified BOOLEAN NOT NULL DEFAULT FALSE,
        display_name TEXT NOT NULL DEFAULT '',
        password_hash TEXT,
        preferences JSONB NOT NULL DEFAULT '{}'::jsonb,
        created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )",
    "CREATE TABLE IF NOT EXISTS user_identities (
        id UUID PRIMARY KEY,
        user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        provider TEXT NOT NULL,
        provider_subject TEXT NOT NULL,
        provider_email TEXT NOT NULL DEFAULT '',
        linked_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        UNIQUE (provider, provider_subject)
    )",
    "CREATE INDEX IF NOT EXISTS idx_user_identities_user ON user_identities(user_id)",
    "CREATE TABLE IF NOT EXISTS user_sessions (
        id UUID PRIMARY KEY,
        user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        family_id UUID NOT NULL,
        refresh_token_hash BYTEA NOT NULL UNIQUE,
        client_kind TEXT NOT NULL DEFAULT 'web',
        device_name TEXT NOT NULL DEFAULT '',
        expires_at TIMESTAMPTZ NOT NULL,
        revoked_at TIMESTAMPTZ,
        created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )",
    "CREATE INDEX IF NOT EXISTS idx_user_sessions_user ON user_sessions(user_id)",
    "CREATE INDEX IF NOT EXISTS idx_user_sessions_family ON user_sessions(family_id)",
    "CREATE TABLE IF NOT EXISTS oidc_states (
        state TEXT PRIMARY KEY,
        provider TEXT NOT NULL,
        code_verifier TEXT NOT NULL,
        nonce TEXT NOT NULL,
        client_kind TEXT NOT NULL DEFAULT 'web',
        redirect_after TEXT NOT NULL DEFAULT '/',
        link_user_id UUID,
        expires_at TIMESTAMPTZ NOT NULL,
        created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )",
    "CREATE INDEX IF NOT EXISTS idx_oidc_states_expires ON oidc_states(expires_at)",
    "CREATE TABLE IF NOT EXISTS saved_trips (
        id UUID PRIMARY KEY,
        user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        title TEXT NOT NULL,
        status TEXT NOT NULL DEFAULT 'planned',
        origin_point JSONB NOT NULL,
        destination_point JSONB NOT NULL,
        planned_departure_at TIMESTAMPTZ NOT NULL,
        planned_arrival_at TIMESTAMPTZ NOT NULL,
        origin_timezone TEXT NOT NULL DEFAULT 'UTC',
        itinerary_snapshot JSONB NOT NULL,
        live_status_cache JSONB,
        alert_lead_minutes INT[] NOT NULL DEFAULT ARRAY[45, 15],
        notes TEXT NOT NULL DEFAULT '',
        offline_pinned BOOLEAN NOT NULL DEFAULT TRUE,
        created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )",
    "CREATE INDEX IF NOT EXISTS idx_saved_trips_user_dep ON saved_trips(user_id, planned_departure_at)",
    "CREATE TABLE IF NOT EXISTS saved_trip_flights (
        id UUID PRIMARY KEY,
        saved_trip_id UUID NOT NULL REFERENCES saved_trips(id) ON DELETE CASCADE,
        leg_order SMALLINT NOT NULL,
        carrier_iata TEXT NOT NULL DEFAULT '',
        flight_number TEXT NOT NULL DEFAULT '',
        dep_iata TEXT NOT NULL,
        arr_iata TEXT NOT NULL,
        sched_dep_utc TIMESTAMPTZ NOT NULL,
        sched_arr_utc TIMESTAMPTZ NOT NULL,
        terminal TEXT NOT NULL DEFAULT '',
        gate TEXT NOT NULL DEFAULT '',
        booking_ref TEXT NOT NULL DEFAULT ''
    )",
    "CREATE INDEX IF NOT EXISTS idx_saved_trip_flights_trip ON saved_trip_flights(saved_trip_id, leg_order)",
    "CREATE TABLE IF NOT EXISTS notification_endpoints (
        id UUID PRIMARY KEY,
        user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        channel TEXT NOT NULL,
        endpoint_token TEXT NOT NULL UNIQUE,
        web_push_keys JSONB,
        device_label TEXT NOT NULL DEFAULT '',
        enabled BOOLEAN NOT NULL DEFAULT TRUE,
        created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
        last_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
    )",
    "CREATE INDEX IF NOT EXISTS idx_notification_endpoints_user ON notification_endpoints(user_id)",
    "CREATE TABLE IF NOT EXISTS scheduled_notifications (
        id UUID PRIMARY KEY,
        saved_trip_id UUID NOT NULL REFERENCES saved_trips(id) ON DELETE CASCADE,
        user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
        kind TEXT NOT NULL,
        lead_minutes INT NOT NULL DEFAULT 15,
        fire_at TIMESTAMPTZ NOT NULL,
        status TEXT NOT NULL DEFAULT 'pending',
        payload JSONB NOT NULL DEFAULT '{}'::jsonb,
        sent_at TIMESTAMPTZ,
        last_error TEXT
    )",
    "CREATE INDEX IF NOT EXISTS idx_scheduled_notifications_due ON scheduled_notifications(status, fire_at)",
    "CREATE INDEX IF NOT EXISTS idx_scheduled_notifications_trip ON scheduled_notifications(saved_trip_id)",
];

impl UserStore {
    pub async fn connect_and_migrate(database_url: &str) -> Result<Self, String> {
        let pool = PgPoolOptions::new()
            .max_connections(16)
            .acquire_timeout(Duration::from_secs(10))
            .connect(database_url)
            .await
            .map_err(|e| format!("failed to connect to PostgreSQL: {e}"))?;

        let store = Self { pool };
        store.migrate().await?;
        Ok(store)
    }

    pub async fn migrate(&self) -> Result<(), String> {
        for stmt in SCHEMA_STATEMENTS {
            sqlx::query(stmt)
                .execute(&self.pool)
                .await
                .map_err(|e| format!("database migration failed: {e}"))?;
        }
        Ok(())
    }

    pub async fn health_ok(&self) -> bool {
        sqlx::query_scalar::<_, i32>("SELECT 1")
            .fetch_one(&self.pool)
            .await
            .is_ok()
    }
}
