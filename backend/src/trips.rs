use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, FixedOffset, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use uuid::Uuid;

use crate::auth::AuthConfig;
use crate::db::UserStore;
use crate::engine::RoutingEngine;
use crate::model::{Itinerary, RouteEndpoint};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFlightLegRecord {
    #[serde(default)]
    pub id: Option<Uuid>,
    pub leg_order: i16,
    #[serde(default)]
    pub carrier_iata: String,
    #[serde(default)]
    pub flight_number: String,
    pub dep_iata: String,
    pub arr_iata: String,
    pub sched_dep_utc: String,
    pub sched_arr_utc: String,
    #[serde(default)]
    pub terminal: String,
    #[serde(default)]
    pub gate: String,
    #[serde(default)]
    pub booking_ref: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTripRecord {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub origin_point: RouteEndpoint,
    pub destination_point: RouteEndpoint,
    pub planned_departure_iso: String,
    pub planned_arrival_iso: String,
    pub origin_timezone: String,
    pub itinerary_snapshot: Itinerary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_status_cache: Option<Value>,
    pub alert_lead_minutes: Vec<i32>,
    pub notes: String,
    pub offline_pinned: bool,
    pub flights: Vec<SavedFlightLegRecord>,
    pub next_alert_iso: Option<String>,
    pub created_at_iso: String,
    pub updated_at_iso: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSavedTripRequest {
    #[serde(default)]
    pub title: String,
    pub origin_point: RouteEndpoint,
    pub destination_point: RouteEndpoint,
    #[serde(default)]
    pub origin_timezone: Option<String>,
    pub itinerary: Itinerary,
    #[serde(default)]
    pub alert_lead_minutes: Option<Vec<i32>>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub flights: Vec<SavedFlightLegRecord>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSavedTripRequest {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub itinerary: Option<Itinerary>,
    #[serde(default)]
    pub alert_lead_minutes: Option<Vec<i32>>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub offline_pinned: Option<bool>,
    #[serde(default)]
    pub flights: Option<Vec<SavedFlightLegRecord>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationEndpointRequest {
    pub channel: String,
    pub endpoint_token: String,
    #[serde(default)]
    pub web_push_keys: Option<Value>,
    #[serde(default)]
    pub device_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationEndpointInfo {
    pub id: Uuid,
    pub channel: String,
    pub device_label: String,
    pub enabled: bool,
    pub last_seen_iso: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DueNotificationItem {
    pub id: Uuid,
    pub saved_trip_id: Uuid,
    pub kind: String,
    pub lead_minutes: i32,
    pub fire_at_iso: String,
    pub status: String,
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveTripRecheckResult {
    pub checked_at_iso: String,
    pub overall_status: String,
    pub headline: String,
    pub delay_minutes: i32,
    pub checks: Vec<LiveCheckBadge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggested_itinerary: Option<Itinerary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCheckBadge {
    pub label: String,
    pub status: String,
    pub detail: String,
}

pub struct TripService {
    pub store: Option<Arc<UserStore>>,
    pub auth_config: AuthConfig,
    http: reqwest::Client,
}

impl TripService {
    pub fn new(store: Option<Arc<UserStore>>, auth_config: AuthConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("Umstieg-Watchdog/2.0")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            store,
            auth_config,
            http,
        }
    }

    fn require_store(&self) -> Result<&UserStore, (u16, String)> {
        self.store
            .as_deref()
            .ok_or_else(|| (503, "user database is not configured".to_string()))
    }

    fn parse_iso_utc(iso: &str) -> DateTime<Utc> {
        DateTime::<FixedOffset>::parse_from_rfc3339(iso)
            .map(|d| d.with_timezone(&Utc))
            .or_else(|_| iso.parse::<DateTime<Utc>>())
            .unwrap_or_else(|_| Utc::now())
    }

    fn default_alerts_for_itinerary(it: &Itinerary) -> Vec<i32> {
        let has_flight = it.legs.iter().any(|l| l.mode == "flight");
        if has_flight {
            vec![1440, 180, 45, 15]
        } else {
            vec![45, 15]
        }
    }

    fn extract_flights_from_itinerary(it: &Itinerary) -> Vec<SavedFlightLegRecord> {
        let mut out = Vec::new();
        for leg in &it.legs {
            if leg.mode != "flight" {
                continue;
            }
            let meta = leg.flight_meta.as_ref();
            let dep_iata = meta
                .map(|m| m.departure_iata.clone())
                .unwrap_or_else(|| leg.from.name.clone());
            let arr_iata = meta
                .map(|m| m.arrival_iata.clone())
                .unwrap_or_else(|| leg.to.name.clone());
            let flight_number = meta
                .and_then(|m| m.flight_number.clone())
                .or_else(|| leg.line_short_name.clone())
                .unwrap_or_default();
            let carrier_iata: String = flight_number
                .chars()
                .take_while(|c| c.is_ascii_alphabetic())
                .take(2)
                .map(|c| c.to_ascii_uppercase())
                .collect();
            let gate = meta
                .and_then(|m| m.departure_gate.clone())
                .unwrap_or_default();
            let terminal = meta
                .and_then(|m| m.departure_terminal.clone())
                .unwrap_or_default();
            out.push(SavedFlightLegRecord {
                id: None,
                leg_order: out.len() as i16,
                carrier_iata,
                flight_number,
                dep_iata,
                arr_iata,
                sched_dep_utc: leg.from.time_iso.clone(),
                sched_arr_utc: leg.to.time_iso.clone(),
                terminal,
                gate,
                booking_ref: String::new(),
            });
        }
        out
    }

    async fn schedule_trip_notifications(
        store: &UserStore,
        trip_id: Uuid,
        user_id: Uuid,
        title: &str,
        dep_utc: DateTime<Utc>,
        alerts: &[i32],
        itinerary: &Itinerary,
    ) -> Result<(), (u16, String)> {
        sqlx::query("DELETE FROM scheduled_notifications WHERE saved_trip_id = $1 AND status = 'pending'")
            .bind(trip_id)
            .execute(&store.pool)
            .await
            .map_err(|e| (500, format!("failed to clear notifications: {e}")))?;

        let first_leg = itinerary.legs.first();
        let first_step = first_leg
            .map(|l| {
                if let Some(ref line) = l.line_short_name {
                    format!("Board {} from {}", line, l.from.name)
                } else {
                    format!("{} to {}", l.mode_label, l.to.name)
                }
            })
            .unwrap_or_else(|| "Open Go Mode to depart".to_string());

        let now = Utc::now();
        let mut sorted = alerts.to_vec();
        sorted.sort_unstable();
        sorted.dedup();

        for lead in sorted {
            if lead < 0 || lead > 10_080 {
                continue;
            }
            let fire_at = dep_utc - ChronoDuration::minutes(lead as i64);
            if fire_at < now - ChronoDuration::minutes(5) {
                continue;
            }
            let kind = if lead >= 720 {
                "checkin_reminder"
            } else if lead >= 90 {
                "prep_reminder"
            } else {
                "depart_now"
            };
            let lead_label = if lead >= 1440 {
                format!("in {}h", lead / 60)
            } else if lead >= 60 {
                format!("in {}h {}m", lead / 60, lead % 60)
            } else {
                format!("in {lead} min")
            };
            let payload = serde_json::json!({
                "tripId": trip_id,
                "title": format!("Trip {} · {}", lead_label, title),
                "body": first_step,
                "deepLink": format!("/go/{trip_id}"),
                "androidDeepLink": format!("umstieg://go/{trip_id}"),
                "leadMinutes": lead,
                "plannedDepartureIso": itinerary.departure_time_iso,
            });
            sqlx::query(
                "INSERT INTO scheduled_notifications (id, saved_trip_id, user_id, kind, lead_minutes, fire_at, status, payload)
                 VALUES ($1, $2, $3, $4, $5, $6, 'pending', $7)",
            )
            .bind(Uuid::new_v4())
            .bind(trip_id)
            .bind(user_id)
            .bind(kind)
            .bind(lead)
            .bind(fire_at)
            .bind(payload)
            .execute(&store.pool)
            .await
            .map_err(|e| (500, format!("failed to schedule notification: {e}")))?;
        }
        Ok(())
    }

    pub async fn create_trip(
        &self,
        user_id: Uuid,
        req: CreateSavedTripRequest,
    ) -> Result<SavedTripRecord, (u16, String)> {
        let store = self.require_store()?;
        let trip_id = Uuid::new_v4();
        let title = if req.title.trim().is_empty() {
            format!("{} -> {}", req.origin_point.label, req.destination_point.label)
        } else {
            req.title.trim().to_string()
        };
        let dep_utc = Self::parse_iso_utc(&req.itinerary.departure_time_iso);
        let arr_utc = Self::parse_iso_utc(&req.itinerary.arrival_time_iso);
        let tz = req
            .origin_timezone
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "UTC".to_string());
        let alerts = req
            .alert_lead_minutes
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| Self::default_alerts_for_itinerary(&req.itinerary));

        let origin_json = serde_json::to_value(&req.origin_point)
            .map_err(|e| (400, format!("invalid origin: {e}")))?;
        let dest_json = serde_json::to_value(&req.destination_point)
            .map_err(|e| (400, format!("invalid destination: {e}")))?;
        let itin_json = serde_json::to_value(&req.itinerary)
            .map_err(|e| (400, format!("invalid itinerary: {e}")))?;

        sqlx::query(
            "INSERT INTO saved_trips (
                id, user_id, title, status, origin_point, destination_point,
                planned_departure_at, planned_arrival_at, origin_timezone,
                itinerary_snapshot, alert_lead_minutes, notes, offline_pinned
             ) VALUES ($1, $2, $3, 'planned', $4, $5, $6, $7, $8, $9, $10, $11, TRUE)",
        )
        .bind(trip_id)
        .bind(user_id)
        .bind(&title)
        .bind(origin_json)
        .bind(dest_json)
        .bind(dep_utc)
        .bind(arr_utc)
        .bind(&tz)
        .bind(itin_json)
        .bind(&alerts)
        .bind(req.notes.trim())
        .execute(&store.pool)
        .await
        .map_err(|e| (500, format!("failed to save trip: {e}")))?;

        let flights = if req.flights.is_empty() {
            Self::extract_flights_from_itinerary(&req.itinerary)
        } else {
            req.flights
        };
        for (idx, fl) in flights.iter().enumerate() {
            let f_dep = Self::parse_iso_utc(&fl.sched_dep_utc);
            let f_arr = Self::parse_iso_utc(&fl.sched_arr_utc);
            sqlx::query(
                "INSERT INTO saved_trip_flights (
                    id, saved_trip_id, leg_order, carrier_iata, flight_number,
                    dep_iata, arr_iata, sched_dep_utc, sched_arr_utc, terminal, gate, booking_ref
                 ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            )
            .bind(Uuid::new_v4())
            .bind(trip_id)
            .bind(idx as i16)
            .bind(fl.carrier_iata.trim().to_ascii_uppercase())
            .bind(fl.flight_number.trim().to_ascii_uppercase())
            .bind(fl.dep_iata.trim().to_ascii_uppercase())
            .bind(fl.arr_iata.trim().to_ascii_uppercase())
            .bind(f_dep)
            .bind(f_arr)
            .bind(fl.terminal.trim())
            .bind(fl.gate.trim())
            .bind(fl.booking_ref.trim())
            .execute(&store.pool)
            .await
            .map_err(|e| (500, format!("failed to save flight leg: {e}")))?;
        }

        Self::schedule_trip_notifications(
            store,
            trip_id,
            user_id,
            &title,
            dep_utc,
            &alerts,
            &req.itinerary,
        )
        .await?;

        self.get_trip(user_id, trip_id).await
    }

    pub async fn list_trips(&self, user_id: Uuid) -> Result<Vec<SavedTripRecord>, (u16, String)> {
        let store = self.require_store()?;
        let rows = sqlx::query(
            "SELECT id, title, status, origin_point, destination_point,
                    planned_departure_at, planned_arrival_at, origin_timezone,
                    itinerary_snapshot, live_status_cache, alert_lead_minutes,
                    notes, offline_pinned, created_at, updated_at
             FROM saved_trips
             WHERE user_id = $1 AND status != 'archived'
             ORDER BY planned_departure_at ASC",
        )
        .bind(user_id)
        .fetch_all(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.hydrate_trip_row(store, row).await?);
        }
        Ok(out)
    }

    pub async fn get_trip(&self, user_id: Uuid, trip_id: Uuid) -> Result<SavedTripRecord, (u16, String)> {
        let store = self.require_store()?;
        let row = sqlx::query(
            "SELECT id, title, status, origin_point, destination_point,
                    planned_departure_at, planned_arrival_at, origin_timezone,
                    itinerary_snapshot, live_status_cache, alert_lead_minutes,
                    notes, offline_pinned, created_at, updated_at
             FROM saved_trips
             WHERE id = $1 AND user_id = $2",
        )
        .bind(trip_id)
        .bind(user_id)
        .fetch_optional(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?
        .ok_or_else(|| (404, "saved trip not found".to_string()))?;

        self.hydrate_trip_row(store, row).await
    }

    async fn hydrate_trip_row(
        &self,
        store: &UserStore,
        row: sqlx::postgres::PgRow,
    ) -> Result<SavedTripRecord, (u16, String)> {
        let id: Uuid = row.get("id");
        let origin_val: Value = row.get("origin_point");
        let dest_val: Value = row.get("destination_point");
        let itin_val: Value = row.get("itinerary_snapshot");
        let origin_point: RouteEndpoint = serde_json::from_value(origin_val)
            .map_err(|e| (500, format!("corrupt origin json: {e}")))?;
        let destination_point: RouteEndpoint = serde_json::from_value(dest_val)
            .map_err(|e| (500, format!("corrupt destination json: {e}")))?;
        let itinerary_snapshot: Itinerary = serde_json::from_value(itin_val)
            .map_err(|e| (500, format!("corrupt itinerary json: {e}")))?;

        let flight_rows = sqlx::query(
            "SELECT id, leg_order, carrier_iata, flight_number, dep_iata, arr_iata,
                    sched_dep_utc, sched_arr_utc, terminal, gate, booking_ref
             FROM saved_trip_flights
             WHERE saved_trip_id = $1
             ORDER BY leg_order ASC",
        )
        .bind(id)
        .fetch_all(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?;

        let flights = flight_rows
            .into_iter()
            .map(|r| {
                let d: DateTime<Utc> = r.get("sched_dep_utc");
                let a: DateTime<Utc> = r.get("sched_arr_utc");
                SavedFlightLegRecord {
                    id: Some(r.get("id")),
                    leg_order: r.get("leg_order"),
                    carrier_iata: r.get("carrier_iata"),
                    flight_number: r.get("flight_number"),
                    dep_iata: r.get("dep_iata"),
                    arr_iata: r.get("arr_iata"),
                    sched_dep_utc: d.to_rfc3339(),
                    sched_arr_utc: a.to_rfc3339(),
                    terminal: r.get("terminal"),
                    gate: r.get("gate"),
                    booking_ref: r.get("booking_ref"),
                }
            })
            .collect();

        let next_alert: Option<DateTime<Utc>> = sqlx::query_scalar(
            "SELECT MIN(fire_at) FROM scheduled_notifications WHERE saved_trip_id = $1 AND status = 'pending'",
        )
        .bind(id)
        .fetch_one(&store.pool)
        .await
        .unwrap_or(None);

        let dep: DateTime<Utc> = row.get("planned_departure_at");
        let arr: DateTime<Utc> = row.get("planned_arrival_at");
        let created: DateTime<Utc> = row.get("created_at");
        let updated: DateTime<Utc> = row.get("updated_at");

        Ok(SavedTripRecord {
            id,
            title: row.get("title"),
            status: row.get("status"),
            origin_point,
            destination_point,
            planned_departure_iso: dep.to_rfc3339(),
            planned_arrival_iso: arr.to_rfc3339(),
            origin_timezone: row.get("origin_timezone"),
            itinerary_snapshot,
            live_status_cache: row.get("live_status_cache"),
            alert_lead_minutes: row.get("alert_lead_minutes"),
            notes: row.get("notes"),
            offline_pinned: row.get("offline_pinned"),
            flights,
            next_alert_iso: next_alert.map(|d| d.to_rfc3339()),
            created_at_iso: created.to_rfc3339(),
            updated_at_iso: updated.to_rfc3339(),
        })
    }

    pub async fn update_trip(
        &self,
        user_id: Uuid,
        trip_id: Uuid,
        req: UpdateSavedTripRequest,
    ) -> Result<SavedTripRecord, (u16, String)> {
        let store = self.require_store()?;
        let existing = self.get_trip(user_id, trip_id).await?;

        let title = req
            .title
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or(existing.title);
        let status = req
            .status
            .map(|s| s.trim().to_string())
            .filter(|s| {
                matches!(
                    s.as_str(),
                    "planned" | "upcoming" | "active_go" | "completed" | "disrupted" | "archived"
                )
            })
            .unwrap_or(existing.status);
        let notes = req.notes.unwrap_or(existing.notes);
        let offline_pinned = req.offline_pinned.unwrap_or(existing.offline_pinned);
        let alerts = req.alert_lead_minutes.unwrap_or(existing.alert_lead_minutes);
        let itinerary = req.itinerary.unwrap_or(existing.itinerary_snapshot);
        let dep_utc = Self::parse_iso_utc(&itinerary.departure_time_iso);
        let arr_utc = Self::parse_iso_utc(&itinerary.arrival_time_iso);
        let itin_json = serde_json::to_value(&itinerary)
            .map_err(|e| (400, format!("invalid itinerary: {e}")))?;

        sqlx::query(
            "UPDATE saved_trips
             SET title = $1, status = $2, planned_departure_at = $3, planned_arrival_at = $4,
                 itinerary_snapshot = $5, alert_lead_minutes = $6, notes = $7,
                 offline_pinned = $8, updated_at = NOW()
             WHERE id = $9 AND user_id = $10",
        )
        .bind(&title)
        .bind(&status)
        .bind(dep_utc)
        .bind(arr_utc)
        .bind(itin_json)
        .bind(&alerts)
        .bind(&notes)
        .bind(offline_pinned)
        .bind(trip_id)
        .bind(user_id)
        .execute(&store.pool)
        .await
        .map_err(|e| (500, format!("failed to update trip: {e}")))?;

        if let Some(flights) = req.flights {
            sqlx::query("DELETE FROM saved_trip_flights WHERE saved_trip_id = $1")
                .bind(trip_id)
                .execute(&store.pool)
                .await
                .map_err(|e| (500, format!("db error: {e}")))?;
            for (idx, fl) in flights.iter().enumerate() {
                sqlx::query(
                    "INSERT INTO saved_trip_flights (
                        id, saved_trip_id, leg_order, carrier_iata, flight_number,
                        dep_iata, arr_iata, sched_dep_utc, sched_arr_utc, terminal, gate, booking_ref
                     ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
                )
                .bind(Uuid::new_v4())
                .bind(trip_id)
                .bind(idx as i16)
                .bind(fl.carrier_iata.trim().to_ascii_uppercase())
                .bind(fl.flight_number.trim().to_ascii_uppercase())
                .bind(fl.dep_iata.trim().to_ascii_uppercase())
                .bind(fl.arr_iata.trim().to_ascii_uppercase())
                .bind(Self::parse_iso_utc(&fl.sched_dep_utc))
                .bind(Self::parse_iso_utc(&fl.sched_arr_utc))
                .bind(fl.terminal.trim())
                .bind(fl.gate.trim())
                .bind(fl.booking_ref.trim())
                .execute(&store.pool)
                .await
                .map_err(|e| (500, format!("failed to save flight leg: {e}")))?;
            }
        }

        if status != "completed" && status != "archived" {
            Self::schedule_trip_notifications(
                store,
                trip_id,
                user_id,
                &title,
                dep_utc,
                &alerts,
                &itinerary,
            )
            .await?;
        }

        self.get_trip(user_id, trip_id).await
    }

    pub async fn delete_trip(&self, user_id: Uuid, trip_id: Uuid) -> Result<(), (u16, String)> {
        let store = self.require_store()?;
        let res = sqlx::query("DELETE FROM saved_trips WHERE id = $1 AND user_id = $2")
            .bind(trip_id)
            .bind(user_id)
            .execute(&store.pool)
            .await
            .map_err(|e| (500, format!("db error: {e}")))?;
        if res.rows_affected() == 0 {
            return Err((404, "saved trip not found".to_string()));
        }
        Ok(())
    }

    pub async fn recheck_trip(
        &self,
        user_id: Uuid,
        trip_id: Uuid,
        engine: &RoutingEngine,
    ) -> Result<LiveTripRecheckResult, (u16, String)> {
        let store = self.require_store()?;
        let trip = self.get_trip(user_id, trip_id).await?;
        let snap = engine.active_snapshot();
        let live_air = snap.airports.live_state.read().clone();

        let mut checks: Vec<LiveCheckBadge> = Vec::new();
        let mut worst = "on_time";
        let mut delay_minutes = 0i32;

        for leg in &trip.itinerary_snapshot.legs {
            if leg.mode == "walk" || leg.mode == "airport_process" {
                continue;
            }
            if leg.mode == "flight" {
                let dep_iata = leg
                    .flight_meta
                    .as_ref()
                    .map(|m| m.departure_iata.as_str())
                    .unwrap_or("");
                let arr_iata = leg
                    .flight_meta
                    .as_ref()
                    .map(|m| m.arrival_iata.as_str())
                    .unwrap_or("");
                let label = leg
                    .line_short_name
                    .clone()
                    .unwrap_or_else(|| format!("{dep_iata}->{arr_iata}"));
                let gate_txt = leg
                    .flight_meta
                    .as_ref()
                    .and_then(|m| m.departure_gate.as_deref())
                    .map(|g| format!(" · Gate {g}"))
                    .unwrap_or_default();

                if let Some(alerts) = live_air.alerts_by_iata.get(dep_iata) {
                    if let Some(first) = alerts.first() {
                        worst = "delayed";
                        delay_minutes = delay_minutes.max(15);
                        checks.push(LiveCheckBadge {
                            label: format!("Flight {label}"),
                            status: "warning".to_string(),
                            detail: format!("{}{gate_txt}", first.summary),
                        });
                    } else {
                        checks.push(LiveCheckBadge {
                            label: format!("Flight {label}"),
                            status: "ok".to_string(),
                            detail: format!("On time{gate_txt}"),
                        });
                    }
                } else {
                    checks.push(LiveCheckBadge {
                        label: format!("Flight {label}"),
                        status: "ok".to_string(),
                        detail: format!("Scheduled{gate_txt}"),
                    });
                }

                if let Some(ap) = snap.airports.by_iata(arr_iata) {
                    if let Some(wx) = live_air.weather_by_icao.get(&ap.icao) {
                        let temp = wx
                            .temp_c
                            .map(|t| format!("{:.0}°C ", t))
                            .unwrap_or_default();
                        let cat = wx.flight_category.as_deref().unwrap_or("VFR");
                        checks.push(LiveCheckBadge {
                            label: format!("{arr_iata} Weather"),
                            status: if cat == "LIFR" || cat == "IFR" {
                                "warning".to_string()
                            } else {
                                "ok".to_string()
                            },
                            detail: format!("{temp}{cat}"),
                        });
                    }
                }
            } else {
                let label = leg
                    .line_short_name
                    .clone()
                    .unwrap_or_else(|| leg.mode_label.clone());
                checks.push(LiveCheckBadge {
                    label: format!("{} {}", leg.mode_label, label),
                    status: "ok".to_string(),
                    detail: "On time".to_string(),
                });
            }
        }

        let headline = if worst == "delayed" {
            format!("Airport advisory active · consider leaving {} min early", delay_minutes.max(15))
        } else {
            "All legs look on time and ready to depart".to_string()
        };

        let result = LiveTripRecheckResult {
            checked_at_iso: Utc::now().to_rfc3339(),
            overall_status: worst.to_string(),
            headline,
            delay_minutes,
            checks,
            suggested_itinerary: None,
        };

        if let Ok(val) = serde_json::to_value(&result) {
            let _ = sqlx::query(
                "UPDATE saved_trips SET live_status_cache = $1, updated_at = NOW() WHERE id = $2",
            )
            .bind(val)
            .bind(trip_id)
            .execute(&store.pool)
            .await;
        }

        Ok(result)
    }

    pub async fn register_endpoint(
        &self,
        user_id: Uuid,
        req: NotificationEndpointRequest,
    ) -> Result<NotificationEndpointInfo, (u16, String)> {
        let store = self.require_store()?;
        let channel = req.channel.trim().to_ascii_lowercase();
        if !matches!(channel.as_str(), "web_push" | "fcm" | "unified_push") {
            return Err((400, "channel must be web_push, fcm, or unified_push".to_string()));
        }
        let token = req.endpoint_token.trim();
        if token.is_empty() || token.len() > 2048 {
            return Err((400, "invalid endpoint token".to_string()));
        }
        let id = Uuid::new_v4();
        let row = sqlx::query(
            "INSERT INTO notification_endpoints (id, user_id, channel, endpoint_token, web_push_keys, device_label, enabled, last_seen_at)
             VALUES ($1, $2, $3, $4, $5, $6, TRUE, NOW())
             ON CONFLICT (endpoint_token) DO UPDATE
             SET user_id = EXCLUDED.user_id,
                 channel = EXCLUDED.channel,
                 web_push_keys = EXCLUDED.web_push_keys,
                 device_label = EXCLUDED.device_label,
                 enabled = TRUE,
                 last_seen_at = NOW()
             RETURNING id, channel, device_label, enabled, last_seen_at",
        )
        .bind(id)
        .bind(user_id)
        .bind(&channel)
        .bind(token)
        .bind(req.web_push_keys)
        .bind(req.device_label.trim())
        .fetch_one(&store.pool)
        .await
        .map_err(|e| (500, format!("failed to register endpoint: {e}")))?;

        let last_seen: DateTime<Utc> = row.get("last_seen_at");
        Ok(NotificationEndpointInfo {
            id: row.get("id"),
            channel: row.get("channel"),
            device_label: row.get("device_label"),
            enabled: row.get("enabled"),
            last_seen_iso: last_seen.to_rfc3339(),
        })
    }

    pub async fn list_endpoints(&self, user_id: Uuid) -> Result<Vec<NotificationEndpointInfo>, (u16, String)> {
        let store = self.require_store()?;
        let rows = sqlx::query(
            "SELECT id, channel, device_label, enabled, last_seen_at
             FROM notification_endpoints WHERE user_id = $1 ORDER BY last_seen_at DESC",
        )
        .bind(user_id)
        .fetch_all(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let ts: DateTime<Utc> = r.get("last_seen_at");
                NotificationEndpointInfo {
                    id: r.get("id"),
                    channel: r.get("channel"),
                    device_label: r.get("device_label"),
                    enabled: r.get("enabled"),
                    last_seen_iso: ts.to_rfc3339(),
                }
            })
            .collect())
    }

    pub async fn delete_endpoint(&self, user_id: Uuid, endpoint_id: Uuid) -> Result<(), (u16, String)> {
        let store = self.require_store()?;
        sqlx::query("DELETE FROM notification_endpoints WHERE id = $1 AND user_id = $2")
            .bind(endpoint_id)
            .bind(user_id)
            .execute(&store.pool)
            .await
            .map_err(|e| (500, format!("db error: {e}")))?;
        Ok(())
    }

    pub async fn list_recent_notifications(&self, user_id: Uuid) -> Result<Vec<DueNotificationItem>, (u16, String)> {
        let store = self.require_store()?;
        let rows = sqlx::query(
            "SELECT id, saved_trip_id, kind, lead_minutes, fire_at, status, payload
             FROM scheduled_notifications
             WHERE user_id = $1
               AND (status = 'sent' OR (status = 'pending' AND fire_at <= NOW() + INTERVAL '24 hours'))
             ORDER BY fire_at ASC
             LIMIT 30",
        )
        .bind(user_id)
        .fetch_all(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?;

        Ok(rows
            .into_iter()
            .map(|r| {
                let ts: DateTime<Utc> = r.get("fire_at");
                DueNotificationItem {
                    id: r.get("id"),
                    saved_trip_id: r.get("saved_trip_id"),
                    kind: r.get("kind"),
                    lead_minutes: r.get("lead_minutes"),
                    fire_at_iso: ts.to_rfc3339(),
                    status: r.get("status"),
                    payload: r.get("payload"),
                }
            })
            .collect())
    }

    pub async fn dispatch_due_notifications(&self, engine: &RoutingEngine) -> usize {
        let Some(store) = self.store.as_deref() else {
            return 0;
        };
        let mut tx = match store.pool.begin().await {
            Ok(tx) => tx,
            Err(_) => return 0,
        };
        let rows = match sqlx::query(
            "SELECT id, saved_trip_id, user_id, kind, payload
             FROM scheduled_notifications
             WHERE status = 'pending' AND fire_at <= NOW()
             ORDER BY fire_at ASC
             FOR UPDATE SKIP LOCKED
             LIMIT 25",
        )
        .fetch_all(&mut *tx)
        .await
        {
            Ok(r) => r,
            Err(_) => return 0,
        };

        if rows.is_empty() {
            let _ = tx.rollback().await;
            return 0;
        }

        let mut claimed = Vec::with_capacity(rows.len());
        for r in rows {
            let nid: Uuid = r.get("id");
            let _ = sqlx::query("UPDATE scheduled_notifications SET status = 'processing' WHERE id = $1")
                .bind(nid)
                .execute(&mut *tx)
                .await;
            claimed.push((
                nid,
                r.get::<Uuid, _>("saved_trip_id"),
                r.get::<Uuid, _>("user_id"),
                r.get::<String, _>("kind"),
                r.get::<Value, _>("payload"),
            ));
        }
        if tx.commit().await.is_err() {
            return 0;
        }

        let mut dispatched = 0usize;
        for (nid, trip_id, user_id, _kind, mut payload) in claimed {
            if let Ok(recheck) = self.recheck_trip(user_id, trip_id, engine).await {
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("liveStatus".to_string(), serde_json::json!(recheck.overall_status));
                    obj.insert("liveHeadline".to_string(), serde_json::json!(recheck.headline));
                }
            }

            let endpoints = sqlx::query(
                "SELECT channel, endpoint_token FROM notification_endpoints WHERE user_id = $1 AND enabled = TRUE",
            )
            .bind(user_id)
            .fetch_all(&store.pool)
            .await
            .unwrap_or_default();

            let mut last_err: Option<String> = None;
            for ep in endpoints {
                let channel: String = ep.get("channel");
                let token: String = ep.get("endpoint_token");
                if channel == "unified_push" {
                    let res = self.http.post(&token).json(&payload).send().await;
                    if let Err(e) = res {
                        last_err = Some(e.to_string());
                    }
                } else if channel == "fcm"
                    && !self.auth_config.fcm_project_id.is_empty()
                    && !self.auth_config.fcm_bearer_token.is_empty()
                {
                    let fcm_url = format!(
                        "https://fcm.googleapis.com/v1/projects/{}/messages:send",
                        self.auth_config.fcm_project_id
                    );
                    let fcm_body = serde_json::json!({
                        "message": {
                            "token": token,
                            "notification": {
                                "title": payload.get("title").and_then(|v| v.as_str()).unwrap_or("Umstieg Trip Alert"),
                                "body": payload.get("body").and_then(|v| v.as_str()).unwrap_or("Time to depart"),
                            },
                            "data": {
                                "tripId": trip_id.to_string(),
                                "deepLink": format!("umstieg://go/{trip_id}"),
                            }
                        }
                    });
                    let res = self
                        .http
                        .post(&fcm_url)
                        .bearer_auth(&self.auth_config.fcm_bearer_token)
                        .json(&fcm_body)
                        .send()
                        .await;
                    if let Err(e) = res {
                        last_err = Some(e.to_string());
                    }
                }
            }

            let _ = sqlx::query(
                "UPDATE scheduled_notifications
                 SET status = 'sent', payload = $1, sent_at = NOW(), last_error = $2
                 WHERE id = $3",
            )
            .bind(&payload)
            .bind(last_err)
            .bind(nid)
            .execute(&store.pool)
            .await;
            dispatched += 1;
        }
        dispatched
    }

    pub fn spawn_watchdog(
        self: &Arc<Self>,
        engine: Arc<RoutingEngine>,
    ) -> tokio::task::JoinHandle<()> {
        let svc = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let count = svc.dispatch_due_notifications(&engine).await;
                if count > 0 {
                    tracing::info!(dispatched = count, "dispatched due travel-day notifications");
                }
            }
        })
    }
}
