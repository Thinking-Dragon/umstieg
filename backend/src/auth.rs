use std::sync::Arc;
use std::time::Duration;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::http::HeaderMap;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, decode_header, encode};
use parking_lot::RwLock;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

use crate::db::UserStore;

const ACCESS_TOKEN_TTL_SECS: i64 = 900;
const REFRESH_TOKEN_TTL_DAYS: i64 = 30;
const OIDC_STATE_TTL_MINS: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMode {
    Disabled,
    Optional,
    Required,
}

impl AuthMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "disabled" | "off" | "none" => Self::Disabled,
            "required" | "strict" => Self::Required,
            _ => Self::Optional,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Optional => "optional",
            Self::Required => "required",
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuthConfig {
    pub mode: AuthMode,
    pub local_enabled: bool,
    pub local_allow_signup: bool,
    pub oidc_google_enabled: bool,
    pub oidc_google_client_id: String,
    pub oidc_google_client_secret: String,
    pub oidc_google_discovery_url: String,
    pub public_base_url: String,
    pub jwt_secret: Vec<u8>,
    pub secure_cookies: bool,
    pub web_push_public_key: String,
    pub web_push_private_key: String,
    pub web_push_subject: String,
    pub fcm_project_id: String,
    pub fcm_bearer_token: String,
}

fn env_bool(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(v) => matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"),
        Err(_) => default,
    }
}

fn env_string(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

impl AuthConfig {
    pub fn from_env() -> Self {
        let mode = AuthMode::parse(&env_string("UMSTIEG_AUTH_MODE", "optional"));
        let local_enabled = env_bool("UMSTIEG_AUTH_LOCAL_ENABLED", true);
        let local_allow_signup = env_bool("UMSTIEG_AUTH_LOCAL_ALLOW_SIGNUP", true);
        let oidc_google_client_id = env_string("UMSTIEG_OIDC_GOOGLE_CLIENT_ID", "");
        let oidc_google_client_secret = env_string("UMSTIEG_OIDC_GOOGLE_CLIENT_SECRET", "");
        let oidc_google_enabled = env_bool("UMSTIEG_AUTH_OIDC_GOOGLE_ENABLED", false)
            && !oidc_google_client_id.is_empty()
            && !oidc_google_client_secret.is_empty();
        let oidc_google_discovery_url = env_string(
            "UMSTIEG_OIDC_GOOGLE_DISCOVERY_URL",
            "https://accounts.google.com/.well-known/openid-configuration",
        );
        let public_base_url = env_string("UMSTIEG_OIDC_PUBLIC_BASE_URL", "http://127.0.0.1:4200");
        let secure_cookies = env_bool(
            "UMSTIEG_AUTH_SECURE_COOKIES",
            public_base_url.starts_with("https://"),
        );

        let jwt_secret = match std::env::var("UMSTIEG_JWT_SIGNING_KEY") {
            Ok(raw) if raw.trim().len() >= 16 => raw.trim().as_bytes().to_vec(),
            _ => {
                let mut key = vec![0u8; 32];
                rand::thread_rng().fill_bytes(&mut key);
                key
            }
        };

        Self {
            mode,
            local_enabled,
            local_allow_signup,
            oidc_google_enabled,
            oidc_google_client_id,
            oidc_google_client_secret,
            oidc_google_discovery_url,
            public_base_url: public_base_url.trim_end_matches('/').to_string(),
            jwt_secret,
            secure_cookies,
            web_push_public_key: env_string("UMSTIEG_WEB_PUSH_VAPID_PUBLIC_KEY", ""),
            web_push_private_key: env_string("UMSTIEG_WEB_PUSH_VAPID_PRIVATE_KEY", ""),
            web_push_subject: env_string("UMSTIEG_WEB_PUSH_SUBJECT", "mailto:admin@umstieg.local"),
            fcm_project_id: env_string("UMSTIEG_FCM_PROJECT_ID", ""),
            fcm_bearer_token: env_string("UMSTIEG_FCM_BEARER_TOKEN", ""),
        }
    }

    pub fn public_config(&self, db_ready: bool) -> PublicAuthConfig {
        let mut providers = Vec::new();
        if db_ready && self.mode != AuthMode::Disabled && self.oidc_google_enabled {
            providers.push(PublicAuthProvider {
                id: "google".to_string(),
                label: "Continue with Google".to_string(),
                start_url: "/api/v1/auth/oidc/google/start".to_string(),
            });
        }
        let effective_mode = if !db_ready {
            AuthMode::Disabled
        } else {
            self.mode
        };
        PublicAuthConfig {
            mode: effective_mode.as_str().to_string(),
            database_ready: db_ready,
            local_enabled: db_ready && effective_mode != AuthMode::Disabled && self.local_enabled,
            local_allow_signup: db_ready
                && effective_mode != AuthMode::Disabled
                && self.local_enabled
                && self.local_allow_signup,
            providers,
            web_push_public_key: if self.web_push_public_key.is_empty() {
                None
            } else {
                Some(self.web_push_public_key.clone())
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAuthProvider {
    pub id: String,
    pub label: String,
    pub start_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAuthConfig {
    pub mode: String,
    pub database_ready: bool,
    pub local_enabled: bool,
    pub local_allow_signup: bool,
    pub providers: Vec<PublicAuthProvider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_push_public_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedIdentity {
    pub provider: String,
    pub email: String,
    pub linked_at_iso: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    pub id: Uuid,
    pub email: String,
    pub email_verified: bool,
    pub display_name: String,
    pub has_password: bool,
    pub identities: Vec<LinkedIdentity>,
    pub preferences: serde_json::Value,
    pub created_at_iso: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthTokenResponse {
    pub access_token: String,
    pub expires_in_sec: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    pub user: UserProfile,
}

#[derive(Debug, Clone)]
pub struct AuthenticatedUser {
    pub user_id: Uuid,
    pub email: String,
    pub session_id: Uuid,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AccessClaims {
    sub: String,
    email: String,
    sid: String,
    iat: i64,
    exp: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct OidcDiscoveryDoc {
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    issuer: String,
}

#[derive(Debug, Clone, Deserialize)]
struct JwkKey {
    kid: Option<String>,
    kty: String,
    n: Option<String>,
    e: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct JwksDoc {
    keys: Vec<JwkKey>,
}

#[derive(Debug, Clone, Deserialize)]
struct OidcTokenResponse {
    id_token: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GoogleIdClaims {
    sub: String,
    email: Option<String>,
    email_verified: Option<bool>,
    name: Option<String>,
    nonce: Option<String>,
    iss: Option<String>,
}

struct CachedOidcMeta {
    doc: OidcDiscoveryDoc,
    jwks: Vec<JwkKey>,
    fetched_at: DateTime<Utc>,
}

pub struct AuthService {
    pub config: AuthConfig,
    pub store: Option<Arc<UserStore>>,
    http: reqwest::Client,
    oidc_cache: RwLock<Option<CachedOidcMeta>>,
}

impl AuthService {
    pub fn new(config: AuthConfig, store: Option<Arc<UserStore>>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .user_agent("Umstieg/2.0")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            config,
            store,
            http,
            oidc_cache: RwLock::new(None),
        }
    }

    pub fn is_ready(&self) -> bool {
        self.store.is_some() && self.config.mode != AuthMode::Disabled
    }

    pub fn public_config(&self) -> PublicAuthConfig {
        self.config.public_config(self.store.is_some())
    }

    fn require_store(&self) -> Result<&UserStore, (u16, String)> {
        if self.config.mode == AuthMode::Disabled {
            return Err((403, "authentication is disabled on this deployment".to_string()));
        }
        self.store
            .as_deref()
            .ok_or_else(|| (503, "user database is not configured".to_string()))
    }

    pub fn hash_password(password: &str) -> Result<String, String> {
        let mut salt_bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt_bytes);
        let salt = SaltString::encode_b64(&salt_bytes)
            .map_err(|e| format!("failed to build salt: {e}"))?;
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| format!("password hashing failed: {e}"))
    }

    pub fn verify_password(password: &str, hash: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(hash) else {
            return false;
        };
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    }

    fn random_token(bytes_len: usize) -> String {
        let mut buf = vec![0u8; bytes_len];
        rand::thread_rng().fill_bytes(&mut buf);
        URL_SAFE_NO_PAD.encode(buf)
    }

    fn sha256_bytes(input: &str) -> Vec<u8> {
        let mut hasher = Sha256::new();
        hasher.update(input.as_bytes());
        hasher.finalize().to_vec()
    }

    pub fn issue_access_token(&self, user_id: Uuid, email: &str, session_id: Uuid) -> Result<String, String> {
        let now = Utc::now().timestamp();
        let claims = AccessClaims {
            sub: user_id.to_string(),
            email: email.to_string(),
            sid: session_id.to_string(),
            iat: now,
            exp: now + ACCESS_TOKEN_TTL_SECS,
        };
        encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(&self.config.jwt_secret),
        )
        .map_err(|e| format!("jwt sign error: {e}"))
    }

    pub fn verify_access_token(&self, token: &str) -> Option<AuthenticatedUser> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = true;
        let data = decode::<AccessClaims>(
            token,
            &DecodingKey::from_secret(&self.config.jwt_secret),
            &validation,
        )
        .ok()?;
        let user_id = Uuid::parse_str(&data.claims.sub).ok()?;
        let session_id = Uuid::parse_str(&data.claims.sid).ok()?;
        Some(AuthenticatedUser {
            user_id,
            email: data.claims.email,
            session_id,
        })
    }

    pub fn extract_user(&self, headers: &HeaderMap) -> Option<AuthenticatedUser> {
        if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
            if let Some(bearer) = auth.strip_prefix("Bearer ").or_else(|| auth.strip_prefix("bearer ")) {
                if let Some(user) = self.verify_access_token(bearer.trim()) {
                    return Some(user);
                }
            }
        }
        if let Some(cookie) = read_cookie(headers, "umstieg_access") {
            if let Some(user) = self.verify_access_token(&cookie) {
                return Some(user);
            }
        }
        None
    }

    pub fn extract_refresh_token(&self, headers: &HeaderMap, body_token: Option<&str>) -> Option<String> {
        if let Some(tok) = body_token.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(tok.to_string());
        }
        read_cookie(headers, "umstieg_refresh")
    }

    pub fn build_session_cookies(&self, access: &str, refresh: &str) -> Vec<String> {
        let secure = if self.config.secure_cookies { "; Secure" } else { "" };
        vec![
            format!(
                "umstieg_access={access}; Path=/; HttpOnly; SameSite=Lax; Max-Age={ACCESS_TOKEN_TTL_SECS}{secure}"
            ),
            format!(
                "umstieg_refresh={refresh}; Path=/api/v1/auth; HttpOnly; SameSite=Lax; Max-Age={}{secure}",
                REFRESH_TOKEN_TTL_DAYS * 86400
            ),
        ]
    }

    pub fn build_clear_cookies(&self) -> Vec<String> {
        let secure = if self.config.secure_cookies { "; Secure" } else { "" };
        vec![
            format!("umstieg_access=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}"),
            format!("umstieg_refresh=; Path=/api/v1/auth; HttpOnly; SameSite=Lax; Max-Age=0{secure}"),
        ]
    }

    async fn create_session(
        &self,
        store: &UserStore,
        user_id: Uuid,
        email: &str,
        family_id: Option<Uuid>,
        client_kind: &str,
        device_name: &str,
    ) -> Result<(String, String), (u16, String)> {
        let sid = Uuid::new_v4();
        let fam = family_id.unwrap_or_else(Uuid::new_v4);
        let raw_refresh = Self::random_token(32);
        let hash = Self::sha256_bytes(&raw_refresh);
        let expires_at = Utc::now() + ChronoDuration::days(REFRESH_TOKEN_TTL_DAYS);

        sqlx::query(
            "INSERT INTO user_sessions (id, user_id, family_id, refresh_token_hash, client_kind, device_name, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(sid)
        .bind(user_id)
        .bind(fam)
        .bind(hash)
        .bind(client_kind)
        .bind(device_name)
        .bind(expires_at)
        .execute(&store.pool)
        .await
        .map_err(|e| (500, format!("failed to persist session: {e}")))?;

        let access = self
            .issue_access_token(user_id, email, sid)
            .map_err(|e| (500, e))?;
        Ok((access, raw_refresh))
    }

    pub async fn get_user_profile(&self, user_id: Uuid) -> Result<UserProfile, (u16, String)> {
        let store = self.require_store()?;
        let row = sqlx::query(
            "SELECT id, email, email_verified, display_name, password_hash, preferences, created_at
             FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_optional(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?
        .ok_or_else(|| (404, "user not found".to_string()))?;

        let id_rows = sqlx::query(
            "SELECT provider, provider_email, linked_at FROM user_identities WHERE user_id = $1 ORDER BY linked_at ASC",
        )
        .bind(user_id)
        .fetch_all(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?;

        let identities = id_rows
            .into_iter()
            .map(|r| {
                let ts: DateTime<Utc> = r.get("linked_at");
                LinkedIdentity {
                    provider: r.get("provider"),
                    email: r.get("provider_email"),
                    linked_at_iso: ts.to_rfc3339(),
                }
            })
            .collect();

        let pw_hash: Option<String> = row.get("password_hash");
        let created_at: DateTime<Utc> = row.get("created_at");
        Ok(UserProfile {
            id: row.get("id"),
            email: row.get("email"),
            email_verified: row.get("email_verified"),
            display_name: row.get("display_name"),
            has_password: pw_hash.as_deref().map(|s| !s.is_empty()).unwrap_or(false),
            identities,
            preferences: row.get("preferences"),
            created_at_iso: created_at.to_rfc3339(),
        })
    }

    pub async fn register_local(
        &self,
        email: &str,
        password: &str,
        display_name: &str,
        client_kind: &str,
        device_name: &str,
    ) -> Result<(AuthTokenResponse, String), (u16, String)> {
        let store = self.require_store()?;
        if !self.config.local_enabled || !self.config.local_allow_signup {
            return Err((403, "local account registration is disabled".to_string()));
        }
        let email_clean = email.trim();
        let email_lower = email_clean.to_ascii_lowercase();
        if !email_lower.contains('@') || email_lower.len() < 5 || email_lower.len() > 254 {
            return Err((400, "please provide a valid email address".to_string()));
        }
        if password.len() < 8 || password.len() > 128 {
            return Err((400, "password must be between 8 and 128 characters".to_string()));
        }

        let existing: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM users WHERE email_lower = $1")
                .bind(&email_lower)
                .fetch_optional(&store.pool)
                .await
                .map_err(|e| (500, format!("db error: {e}")))?;
        if existing.is_some() {
            return Err((409, "an account with this email already exists".to_string()));
        }

        let pw = password.to_string();
        let pw_hash = tokio::task::spawn_blocking(move || Self::hash_password(&pw))
            .await
            .map_err(|e| (500, format!("hash task failed: {e}")))?
            .map_err(|e| (500, e))?;

        let uid = Uuid::new_v4();
        let name = if display_name.trim().is_empty() {
            email_clean.split('@').next().unwrap_or("Traveler").to_string()
        } else {
            display_name.trim().to_string()
        };

        sqlx::query(
            "INSERT INTO users (id, email, email_lower, email_verified, display_name, password_hash)
             VALUES ($1, $2, $3, FALSE, $4, $5)",
        )
        .bind(uid)
        .bind(email_clean)
        .bind(&email_lower)
        .bind(&name)
        .bind(&pw_hash)
        .execute(&store.pool)
        .await
        .map_err(|e| (500, format!("failed to create user: {e}")))?;

        let (access, refresh) = self
            .create_session(store, uid, email_clean, None, client_kind, device_name)
            .await?;
        let user = self.get_user_profile(uid).await?;
        let include_refresh = client_kind != "web";
        Ok((
            AuthTokenResponse {
                access_token: access,
                expires_in_sec: ACCESS_TOKEN_TTL_SECS,
                refresh_token: if include_refresh {
                    Some(refresh.clone())
                } else {
                    None
                },
                user,
            },
            refresh,
        ))
    }

    pub async fn login_local(
        &self,
        email: &str,
        password: &str,
        client_kind: &str,
        device_name: &str,
    ) -> Result<(AuthTokenResponse, String), (u16, String)> {
        let store = self.require_store()?;
        if !self.config.local_enabled {
            return Err((403, "local password login is disabled".to_string()));
        }
        let email_lower = email.trim().to_ascii_lowercase();
        let row = sqlx::query(
            "SELECT id, email, password_hash FROM users WHERE email_lower = $1",
        )
        .bind(&email_lower)
        .fetch_optional(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?
        .ok_or_else(|| (401, "invalid email or password".to_string()))?;

        let pw_hash: Option<String> = row.get("password_hash");
        let Some(hash_str) = pw_hash else {
            return Err((
                401,
                "this account uses Google sign-in; continue with Google instead".to_string(),
            ));
        };

        let pw = password.to_string();
        let valid = tokio::task::spawn_blocking(move || Self::verify_password(&pw, &hash_str))
            .await
            .map_err(|e| (500, format!("verify task failed: {e}")))?;
        if !valid {
            return Err((401, "invalid email or password".to_string()));
        }

        let uid: Uuid = row.get("id");
        let user_email: String = row.get("email");
        let (access, refresh) = self
            .create_session(store, uid, &user_email, None, client_kind, device_name)
            .await?;
        let user = self.get_user_profile(uid).await?;
        let include_refresh = client_kind != "web";
        Ok((
            AuthTokenResponse {
                access_token: access,
                expires_in_sec: ACCESS_TOKEN_TTL_SECS,
                refresh_token: if include_refresh {
                    Some(refresh.clone())
                } else {
                    None
                },
                user,
            },
            refresh,
        ))
    }

    pub async fn refresh_session(
        &self,
        raw_refresh: &str,
        client_kind_hint: Option<&str>,
    ) -> Result<(AuthTokenResponse, String), (u16, String)> {
        let store = self.require_store()?;
        let hash = Self::sha256_bytes(raw_refresh);
        let row = sqlx::query(
            "SELECT s.id, s.user_id, s.family_id, s.client_kind, s.device_name, s.expires_at, s.revoked_at, u.email
             FROM user_sessions s
             JOIN users u ON u.id = s.user_id
             WHERE s.refresh_token_hash = $1",
        )
        .bind(&hash)
        .fetch_optional(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?
        .ok_or_else(|| (401, "invalid or expired session".to_string()))?;

        let sid: Uuid = row.get("id");
        let uid: Uuid = row.get("user_id");
        let family_id: Uuid = row.get("family_id");
        let revoked_at: Option<DateTime<Utc>> = row.get("revoked_at");
        let expires_at: DateTime<Utc> = row.get("expires_at");

        if revoked_at.is_some() {
            let _ = sqlx::query(
                "UPDATE user_sessions SET revoked_at = NOW() WHERE family_id = $1 AND revoked_at IS NULL",
            )
            .bind(family_id)
            .execute(&store.pool)
            .await;
            return Err((401, "session token reuse detected; please sign in again".to_string()));
        }

        if expires_at <= Utc::now() {
            return Err((401, "session expired; please sign in again".to_string()));
        }

        let _ = sqlx::query("UPDATE user_sessions SET revoked_at = NOW() WHERE id = $1")
            .bind(sid)
            .execute(&store.pool)
            .await;

        let stored_kind: String = row.get("client_kind");
        let client_kind = client_kind_hint.unwrap_or(&stored_kind);
        let device_name: String = row.get("device_name");
        let user_email: String = row.get("email");
        let (access, new_refresh) = self
            .create_session(store, uid, &user_email, Some(family_id), client_kind, &device_name)
            .await?;
        let user = self.get_user_profile(uid).await?;
        let include_refresh = client_kind != "web";
        Ok((
            AuthTokenResponse {
                access_token: access,
                expires_in_sec: ACCESS_TOKEN_TTL_SECS,
                refresh_token: if include_refresh {
                    Some(new_refresh.clone())
                } else {
                    None
                },
                user,
            },
            new_refresh,
        ))
    }

    pub async fn logout(&self, raw_refresh: Option<&str>, session_id: Option<Uuid>) -> Result<(), (u16, String)> {
        let store = self.require_store()?;
        if let Some(tok) = raw_refresh {
            let hash = Self::sha256_bytes(tok);
            let _ = sqlx::query("UPDATE user_sessions SET revoked_at = NOW() WHERE refresh_token_hash = $1")
                .bind(hash)
                .execute(&store.pool)
                .await;
        }
        if let Some(sid) = session_id {
            let _ = sqlx::query("UPDATE user_sessions SET revoked_at = NOW() WHERE id = $1")
                .bind(sid)
                .execute(&store.pool)
                .await;
        }
        Ok(())
    }

    pub async fn update_profile(
        &self,
        user_id: Uuid,
        display_name: Option<&str>,
        preferences: Option<serde_json::Value>,
    ) -> Result<UserProfile, (u16, String)> {
        let store = self.require_store()?;
        if let Some(name) = display_name {
            let trimmed = name.trim();
            if !trimmed.is_empty() && trimmed.len() <= 120 {
                sqlx::query("UPDATE users SET display_name = $1, updated_at = NOW() WHERE id = $2")
                    .bind(trimmed)
                    .bind(user_id)
                    .execute(&store.pool)
                    .await
                    .map_err(|e| (500, format!("db error: {e}")))?;
            }
        }
        if let Some(prefs) = preferences {
            sqlx::query("UPDATE users SET preferences = $1, updated_at = NOW() WHERE id = $2")
                .bind(prefs)
                .bind(user_id)
                .execute(&store.pool)
                .await
                .map_err(|e| (500, format!("db error: {e}")))?;
        }
        self.get_user_profile(user_id).await
    }

    async fn fetch_google_oidc_meta(&self) -> Result<(OidcDiscoveryDoc, Vec<JwkKey>), (u16, String)> {
        {
            let guard = self.oidc_cache.read();
            if let Some(cached) = guard.as_ref() {
                if Utc::now() - cached.fetched_at < ChronoDuration::minutes(30) {
                    return Ok((cached.doc.clone(), cached.jwks.clone()));
                }
            }
        }

        let doc: OidcDiscoveryDoc = self
            .http
            .get(&self.config.oidc_google_discovery_url)
            .send()
            .await
            .map_err(|e| (502, format!("OIDC discovery failed: {e}")))?
            .json()
            .await
            .map_err(|e| (502, format!("OIDC discovery JSON error: {e}")))?;

        let jwks_doc: JwksDoc = self
            .http
            .get(&doc.jwks_uri)
            .send()
            .await
            .map_err(|e| (502, format!("OIDC JWKS fetch failed: {e}")))?
            .json()
            .await
            .map_err(|e| (502, format!("OIDC JWKS JSON error: {e}")))?;

        *self.oidc_cache.write() = Some(CachedOidcMeta {
            doc: doc.clone(),
            jwks: jwks_doc.keys.clone(),
            fetched_at: Utc::now(),
        });
        Ok((doc, jwks_doc.keys))
    }

    pub async fn start_google_oidc(
        &self,
        client_kind: &str,
        redirect_after: &str,
        link_user_id: Option<Uuid>,
    ) -> Result<String, (u16, String)> {
        let store = self.require_store()?;
        if !self.config.oidc_google_enabled {
            return Err((403, "Google OIDC login is not enabled on this deployment".to_string()));
        }
        let (doc, _) = self.fetch_google_oidc_meta().await?;

        let state = Self::random_token(24);
        let code_verifier = Self::random_token(32);
        let code_challenge = URL_SAFE_NO_PAD.encode(Self::sha256_bytes(&code_verifier));
        let nonce = Self::random_token(16);
        let expires_at = Utc::now() + ChronoDuration::minutes(OIDC_STATE_TTL_MINS);
        let safe_redirect = if redirect_after.starts_with('/') || redirect_after.starts_with("umstieg://") {
            redirect_after
        } else {
            "/"
        };

        let _ = sqlx::query("DELETE FROM oidc_states WHERE expires_at < NOW()")
            .execute(&store.pool)
            .await;

        sqlx::query(
            "INSERT INTO oidc_states (state, provider, code_verifier, nonce, client_kind, redirect_after, link_user_id, expires_at)
             VALUES ($1, 'google', $2, $3, $4, $5, $6, $7)",
        )
        .bind(&state)
        .bind(&code_verifier)
        .bind(&nonce)
        .bind(client_kind)
        .bind(safe_redirect)
        .bind(link_user_id)
        .bind(expires_at)
        .execute(&store.pool)
        .await
        .map_err(|e| (500, format!("failed to persist OIDC state: {e}")))?;

        let callback_uri = format!("{}/api/v1/auth/oidc/google/callback", self.config.public_base_url);
        let url = format!(
            "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}&nonce={}&code_challenge={}&code_challenge_method=S256&prompt=select_account",
            doc.authorization_endpoint,
            urlencoding::encode(&self.config.oidc_google_client_id),
            urlencoding::encode(&callback_uri),
            urlencoding::encode("openid email profile"),
            urlencoding::encode(&state),
            urlencoding::encode(&nonce),
            urlencoding::encode(&code_challenge),
        );
        Ok(url)
    }

    pub async fn finish_google_oidc(
        &self,
        code: &str,
        state: &str,
    ) -> Result<(AuthTokenResponse, String, String, String), (u16, String)> {
        let store = self.require_store()?;
        if !self.config.oidc_google_enabled {
            return Err((403, "Google OIDC login is disabled".to_string()));
        }

        let state_row = sqlx::query(
            "DELETE FROM oidc_states
             WHERE state = $1 AND provider = 'google' AND expires_at > NOW()
             RETURNING code_verifier, nonce, client_kind, redirect_after, link_user_id",
        )
        .bind(state)
        .fetch_optional(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?
        .ok_or_else(|| (400, "invalid or expired OIDC state".to_string()))?;

        let code_verifier: String = state_row.get("code_verifier");
        let expected_nonce: String = state_row.get("nonce");
        let client_kind: String = state_row.get("client_kind");
        let redirect_after: String = state_row.get("redirect_after");
        let link_user_id: Option<Uuid> = state_row.get("link_user_id");

        let (doc, jwks) = self.fetch_google_oidc_meta().await?;
        let callback_uri = format!("{}/api/v1/auth/oidc/google/callback", self.config.public_base_url);

        let token_resp: OidcTokenResponse = self
            .http
            .post(&doc.token_endpoint)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("client_id", self.config.oidc_google_client_id.as_str()),
                ("client_secret", self.config.oidc_google_client_secret.as_str()),
                ("redirect_uri", callback_uri.as_str()),
                ("code_verifier", code_verifier.as_str()),
            ])
            .send()
            .await
            .map_err(|e| (502, format!("OIDC token exchange failed: {e}")))?
            .json()
            .await
            .map_err(|e| (502, format!("OIDC token JSON error: {e}")))?;

        let id_token = token_resp
            .id_token
            .ok_or_else(|| (502, "OIDC provider did not return an id_token".to_string()))?;

        let header = decode_header(&id_token)
            .map_err(|e| (401, format!("invalid id_token header: {e}")))?;
        let jwk = jwks
            .iter()
            .find(|k| k.kty == "RSA" && (header.kid.is_none() || k.kid == header.kid))
            .ok_or_else(|| (401, "matching Google JWK key not found".to_string()))?;
        let n = jwk
            .n
            .as_deref()
            .ok_or_else(|| (401, "JWK missing modulus".to_string()))?;
        let e_val = jwk
            .e
            .as_deref()
            .ok_or_else(|| (401, "JWK missing exponent".to_string()))?;
        let decoding_key = DecodingKey::from_rsa_components(n, e_val)
            .map_err(|e| (401, format!("invalid RSA JWK: {e}")))?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&[self.config.oidc_google_client_id.as_str()]);
        validation.validate_exp = true;

        let verified = decode::<GoogleIdClaims>(&id_token, &decoding_key, &validation)
            .map_err(|e| (401, format!("id_token verification failed: {e}")))?;
        let claims = verified.claims;

        if claims.nonce.as_deref() != Some(expected_nonce.as_str()) {
            return Err((401, "OIDC nonce mismatch".to_string()));
        }
        if let Some(iss) = claims.iss.as_deref() {
            if iss != doc.issuer && iss != "https://accounts.google.com" && iss != "accounts.google.com" {
                return Err((401, "unexpected OIDC issuer".to_string()));
            }
        }

        let email = claims
            .email
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| (400, "Google account did not provide an email".to_string()))?;
        let email_verified = claims.email_verified.unwrap_or(false);
        let email_lower = email.to_ascii_lowercase();
        let display_name = claims
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| email.split('@').next().unwrap_or("Traveler"));

        let user_id: Uuid = if let Some(target_uid) = link_user_id {
            sqlx::query(
                "INSERT INTO user_identities (id, user_id, provider, provider_subject, provider_email)
                 VALUES ($1, $2, 'google', $3, $4)
                 ON CONFLICT (provider, provider_subject) DO NOTHING",
            )
            .bind(Uuid::new_v4())
            .bind(target_uid)
            .bind(&claims.sub)
            .bind(email)
            .execute(&store.pool)
            .await
            .map_err(|e| (500, format!("failed to link Google identity: {e}")))?;
            target_uid
        } else if let Some(existing_uid) = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM user_identities WHERE provider = 'google' AND provider_subject = $1",
        )
        .bind(&claims.sub)
        .fetch_optional(&store.pool)
        .await
        .map_err(|e| (500, format!("db error: {e}")))?
        {
            existing_uid
        } else if email_verified {
            if let Some(existing_uid) = sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM users WHERE email_lower = $1",
            )
            .bind(&email_lower)
            .fetch_optional(&store.pool)
            .await
            .map_err(|e| (500, format!("db error: {e}")))?
            {
                sqlx::query(
                    "INSERT INTO user_identities (id, user_id, provider, provider_subject, provider_email)
                     VALUES ($1, $2, 'google', $3, $4)
                     ON CONFLICT (provider, provider_subject) DO NOTHING",
                )
                .bind(Uuid::new_v4())
                .bind(existing_uid)
                .bind(&claims.sub)
                .bind(email)
                .execute(&store.pool)
                .await
                .map_err(|e| (500, format!("failed to link identity: {e}")))?;
                existing_uid
            } else {
                let new_uid = Uuid::new_v4();
                sqlx::query(
                    "INSERT INTO users (id, email, email_lower, email_verified, display_name)
                     VALUES ($1, $2, $3, TRUE, $4)",
                )
                .bind(new_uid)
                .bind(email)
                .bind(&email_lower)
                .bind(display_name)
                .execute(&store.pool)
                .await
                .map_err(|e| (500, format!("failed to create OIDC user: {e}")))?;
                sqlx::query(
                    "INSERT INTO user_identities (id, user_id, provider, provider_subject, provider_email)
                     VALUES ($1, $2, 'google', $3, $4)",
                )
                .bind(Uuid::new_v4())
                .bind(new_uid)
                .bind(&claims.sub)
                .bind(email)
                .execute(&store.pool)
                .await
                .map_err(|e| (500, format!("failed to store OIDC identity: {e}")))?;
                new_uid
            }
        } else {
            return Err((403, "Google account email must be verified".to_string()));
        };

        let user = self.get_user_profile(user_id).await?;
        let (access, refresh) = self
            .create_session(store, user_id, &user.email, None, &client_kind, "Google OIDC")
            .await?;
        let include_refresh = client_kind != "web";
        Ok((
            AuthTokenResponse {
                access_token: access,
                expires_in_sec: ACCESS_TOKEN_TTL_SECS,
                refresh_token: if include_refresh {
                    Some(refresh.clone())
                } else {
                    None
                },
                user,
            },
            refresh,
            client_kind,
            redirect_after,
        ))
    }
}

fn read_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    for val in headers.get_all("cookie") {
        let Ok(s) = val.to_str() else {
            continue;
        };
        for part in s.split(';') {
            let trimmed = part.trim();
            if let Some(rest) = trimmed.strip_prefix(&prefix) {
                if !rest.is_empty() {
                    return Some(rest.to_string());
                }
            }
        }
    }
    None
}
