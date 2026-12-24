//! Google OAuth 2.0 / OpenID Connect Relying Party service (`RFC 9700`, `RFC 7636`, `OIDC Core 1.0`).
//!
//! Security properties:
//! - Server-side Authorization Code + PKCE (`S256`) + CSPRNG `state` + independent HttpOnly
//!   browser-binding cookie + CSPRNG `nonce`.
//! - Sensitive PKCE verifier is encrypted at rest in PostgreSQL (`oauth_transactions`) via
//!   AES-256-GCM bound with transaction+issuer AAD.
//! - Outbound discovery, JWKS, and token exchange use hardened `reqwest::Client` (no redirects,
//!   bounded response sizes, strict HTTPS in production).
//! - ID tokens verified via `jsonwebtoken` (`aws_lc_rs` FIPS-grade RSA/ECDSA verification — no
//!   hand-rolled signature crypto and zero `rsa 0.9`), enforcing algorithm allowlists, `iss`, `aud`,
//!   `azp`, `exp`, `nbf`, `iat`, constant-time `nonce` match, `email_verified == true`, and fresh
//!   `auth_time` on step-up.
//! - Never holds DB transactions open across external HTTP calls.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use aws_lc_rs::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    constant_time,
};
use axum::http::HeaderMap;
use chrono::{Duration as ChronoDuration, Utc};
use jsonwebtoken::{
    decode, decode_header,
    jwk::{AlgorithmParameters, EllipticCurve, Jwk, JwkSet, KeyAlgorithm, PublicKeyUse},
    Algorithm, DecodingKey, Validation,
};
use loco_rs::{app::AppContext, environment::Environment};
use oauth2::{
    basic::BasicClient, AuthUrl, ClientId, ClientSecret, CsrfToken, PkceCodeChallenge, RedirectUrl,
    Scope,
};
use rand::{rngs::OsRng, TryRngCore};
use reqwest::Url;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction, EntityTrait,
    IntoActiveModel, QueryFilter, QuerySelect,
};
use serde::Deserialize;
use tokio::sync::{Mutex, RwLock};
use validator::ValidateEmail as _;

use crate::{
    authz::{AccountStatus, Actor},
    errors::AppError,
    mailers::auth::SecurityAlertKind,
    models::{
        _entities::{oauth_transactions, users},
        account_verification_audits::{self, EventKind, VerificationMethod, VerificationSource},
        oauth_transactions as tx_model, user_oauth_identities as oauth_id_model, user_passkeys,
        user_sessions,
        user_totp_credentials::{self, TotpStatus},
    },
    services::{
        account_sessions::{self, AuditContext, AuthIntent, AuthStrength, SessionPlacement},
        begin_locking_tx, cookies, identity, step_up, tokens, webauthn,
    },
    settings::{
        is_google_authoritative_email_ownership, validate_safe_redirect_path, AppSettings,
        GoogleOAuthSettings,
    },
    workers::security_alert,
};

const DISCOVERY_MAX_BYTES: usize = 256 * 1024;
const JWKS_MAX_BYTES: usize = 512 * 1024;
const TOKEN_RESPONSE_MAX_BYTES: usize = 256 * 1024;
const JWKS_MISS_COOLDOWN: Duration = Duration::from_secs(2);
const PKCE_NONCE_BYTES: usize = 12;

#[derive(Debug, Clone, Deserialize)]
struct DiscoveryDocument {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    #[serde(default)]
    id_token_signing_alg_values_supported: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct TokenExchangeResponse {
    id_token: Option<String>,
    #[serde(default)]
    token_type: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum AudClaim {
    Single(String),
    Multiple(Vec<String>),
}

#[derive(Debug, Deserialize)]
struct GoogleIdTokenClaims {
    iss: String,
    aud: AudClaim,
    sub: String,
    #[serde(default)]
    azp: Option<String>,
    #[serde(default)]
    nonce: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    email_verified: Option<bool>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    hd: Option<String>,
    #[serde(default)]
    iat: Option<i64>,
    #[serde(default)]
    auth_time: Option<i64>,
}

#[derive(Clone)]
pub struct VerifiedOidcIdentity {
    pub issuer: String,
    pub subject: String,
    pub email: String,
    pub email_verified: bool,
    pub display_name: String,
    pub hosted_domain: Option<String>,
    pub auth_time: Option<i64>,
}

impl std::fmt::Debug for VerifiedOidcIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifiedOidcIdentity")
            .field("issuer", &self.issuer)
            .field("email_verified", &self.email_verified)
            .field("has_hd", &self.hosted_domain.is_some())
            .finish()
    }
}

#[derive(Debug, Clone)]
struct CachedJwkEntry {
    jwk: Jwk,
    key: DecodingKey,
}

#[derive(Debug, Clone)]
struct CachedJwks {
    expires_at: Instant,
    by_kid: HashMap<String, CachedJwkEntry>,
}

#[derive(Debug, Clone)]
struct CachedDiscovery {
    expires_at: Instant,
    doc: DiscoveryDocument,
}

/// Per-`AppContext` runtime holding a hardened HTTP client plus bounded discovery & JWKS caches.
#[derive(Debug)]
pub struct GoogleOidcRuntime {
    http: reqwest::Client,
    discovery_cache: RwLock<Option<CachedDiscovery>>,
    discovery_lock: Mutex<()>,
    jwks_cache: RwLock<Option<CachedJwks>>,
    jwks_lock: Mutex<()>,
    last_miss_refresh_at: Mutex<Option<Instant>>,
}

impl GoogleOidcRuntime {
    /// Construct a hardened OIDC HTTP runtime from context settings.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if TLS client initialization fails.
    pub fn from_settings(
        environment: &Environment,
        settings: &GoogleOAuthSettings,
    ) -> Result<Self, AppError> {
        let allow_http =
            *environment != Environment::Production && settings.allow_insecure_http_endpoints;
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(settings.http_timeout_seconds))
            .https_only(!allow_http)
            .user_agent("FCAJ-EventPlatform-OIDC/1.0")
            .build()
            .map_err(|e| AppError::Internal(format!("oidc http client init failed: {e}")))?;
        Ok(Self {
            http,
            discovery_cache: RwLock::new(None),
            discovery_lock: Mutex::new(()),
            jwks_cache: RwLock::new(None),
            jwks_lock: Mutex::new(()),
            last_miss_refresh_at: Mutex::new(None),
        })
    }

    pub fn get_or_init(ctx: &AppContext) -> Result<Arc<Self>, AppError> {
        if let Some(existing) = ctx.shared_store.get::<Arc<Self>>() {
            return Ok(existing);
        }
        let settings = AppSettings::get(ctx)?;
        let runtime = Arc::new(Self::from_settings(
            &ctx.environment,
            &settings.google_oauth,
        )?);
        ctx.shared_store.insert(Arc::clone(&runtime));
        Ok(runtime)
    }

    async fn resolve_endpoints(
        &self,
        environment: &Environment,
        settings: &GoogleOAuthSettings,
    ) -> Result<DiscoveryDocument, AppError> {
        let allow_http =
            *environment != Environment::Production && settings.allow_insecure_http_endpoints;

        // If all 3 endpoints are explicitly pinned (e.g., deterministic offline mock tests), use
        // them directly without requiring a discovery round-trip while still enforcing URL checks.
        if let (Some(auth), Some(token), Some(jwks)) = (
            settings.auth_endpoint.as_deref(),
            settings.token_endpoint.as_deref(),
            settings.jwks_url.as_deref(),
        ) {
            validate_discovered_url(auth, allow_http)?;
            validate_discovered_url(token, allow_http)?;
            validate_discovered_url(jwks, allow_http)?;
            return Ok(DiscoveryDocument {
                issuer: settings.issuer_url.clone(),
                authorization_endpoint: auth.to_string(),
                token_endpoint: token.to_string(),
                jwks_uri: jwks.to_string(),
                id_token_signing_alg_values_supported: vec![
                    "RS256".to_string(),
                    "ES256".to_string(),
                ],
            });
        }

        let now = Instant::now();
        {
            let guard = self.discovery_cache.read().await;
            if let Some(cached) = guard.as_ref().filter(|c| c.expires_at > now) {
                return Ok(cached.doc.clone());
            }
        }
        let _singleflight = self.discovery_lock.lock().await;
        let now = Instant::now();
        {
            let guard = self.discovery_cache.read().await;
            if let Some(cached) = guard.as_ref().filter(|c| c.expires_at > now) {
                return Ok(cached.doc.clone());
            }
        }

        validate_discovered_url(&settings.discovery_url, allow_http)?;
        let resp = self
            .http
            .get(settings.discovery_url.trim())
            .send()
            .await
            .map_err(|_| AppError::ServiceUnavailable("oidc discovery failed".into()))?;
        if !resp.status().is_success() {
            return Err(AppError::ServiceUnavailable(
                "oidc discovery non-200 status".into(),
            ));
        }
        let ttl = parse_cache_max_age(resp.headers(), settings.jwks_cache_ttl_seconds);
        let bytes = read_bounded_bytes(resp, DISCOVERY_MAX_BYTES).await?;
        let mut doc: DiscoveryDocument = serde_json::from_slice(&bytes)
            .map_err(|_| AppError::ServiceUnavailable("oidc discovery invalid JSON".into()))?;

        if doc.issuer != settings.issuer_url.trim() {
            return Err(AppError::OAuthTokenInvalid);
        }
        if let Some(auth) = settings.auth_endpoint.as_deref() {
            doc.authorization_endpoint = auth.to_string();
        }
        if let Some(token) = settings.token_endpoint.as_deref() {
            doc.token_endpoint = token.to_string();
        }
        if let Some(jwks) = settings.jwks_url.as_deref() {
            doc.jwks_uri = jwks.to_string();
        }
        validate_discovered_url(&doc.authorization_endpoint, allow_http)?;
        validate_discovered_url(&doc.token_endpoint, allow_http)?;
        validate_discovered_url(&doc.jwks_uri, allow_http)?;

        let expires_at = Instant::now() + Duration::from_secs(ttl);
        *self.discovery_cache.write().await = Some(CachedDiscovery {
            expires_at,
            doc: doc.clone(),
        });
        Ok(doc)
    }

    async fn get_jwk_for_kid(
        &self,
        jwks_uri: &str,
        kid: &str,
        settings: &GoogleOAuthSettings,
        allow_http: bool,
    ) -> Result<(Jwk, DecodingKey), AppError> {
        let now = Instant::now();
        {
            let guard = self.jwks_cache.read().await;
            if let Some(cached) = guard.as_ref().filter(|c| c.expires_at > now) {
                if let Some(entry) = cached.by_kid.get(kid) {
                    return Ok((entry.jwk.clone(), entry.key.clone()));
                }
                let miss_guard = self.last_miss_refresh_at.lock().await;
                if miss_guard.is_some_and(|t| now.saturating_duration_since(t) < JWKS_MISS_COOLDOWN)
                {
                    return Err(AppError::OAuthTokenInvalid);
                }
            }
        }

        let _singleflight = self.jwks_lock.lock().await;
        let now = Instant::now();
        let mut was_populated_miss = false;
        {
            let guard = self.jwks_cache.read().await;
            if let Some(cached) = guard.as_ref().filter(|c| c.expires_at > now) {
                if let Some(entry) = cached.by_kid.get(kid) {
                    return Ok((entry.jwk.clone(), entry.key.clone()));
                }
                was_populated_miss = true;
                let miss_guard = self.last_miss_refresh_at.lock().await;
                if miss_guard.is_some_and(|t| now.saturating_duration_since(t) < JWKS_MISS_COOLDOWN)
                {
                    return Err(AppError::OAuthTokenInvalid);
                }
            }
        }
        if was_populated_miss {
            *self.last_miss_refresh_at.lock().await = Some(now);
        }

        validate_discovered_url(jwks_uri, allow_http)?;
        let resp = self
            .http
            .get(jwks_uri)
            .send()
            .await
            .map_err(|_| AppError::ServiceUnavailable("oidc jwks fetch failed".into()))?;
        if !resp.status().is_success() {
            return Err(AppError::ServiceUnavailable(
                "oidc jwks non-200 status".into(),
            ));
        }
        let ttl = parse_cache_max_age(resp.headers(), settings.jwks_cache_ttl_seconds);
        let bytes = read_bounded_bytes(resp, JWKS_MAX_BYTES).await?;
        let jwks: JwkSet =
            serde_json::from_slice(&bytes).map_err(|_| AppError::OAuthTokenInvalid)?;

        let mut by_kid = HashMap::new();
        for jwk in jwks.keys {
            let Some(ref key_id) = jwk.common.key_id else {
                continue;
            };
            if !matches!(
                jwk.common.public_key_use,
                None | Some(PublicKeyUse::Signature)
            ) {
                continue;
            }
            if matches!(
                jwk.algorithm,
                AlgorithmParameters::OctetKey(_) | AlgorithmParameters::Other(_)
            ) {
                continue;
            }
            if let Ok(decoding_key) = DecodingKey::from_jwk(&jwk) {
                by_kid.insert(
                    key_id.clone(),
                    CachedJwkEntry {
                        jwk,
                        key: decoding_key,
                    },
                );
            }
        }

        let fetched_at = Instant::now();
        let entry = by_kid.get(kid).cloned();
        *self.jwks_cache.write().await = Some(CachedJwks {
            expires_at: fetched_at + Duration::from_secs(ttl),
            by_kid,
        });
        entry
            .map(|e| (e.jwk, e.key))
            .ok_or(AppError::OAuthTokenInvalid)
    }

    #[allow(clippy::too_many_arguments)]
    async fn exchange_and_verify_id_token(
        &self,
        environment: &Environment,
        settings: &GoogleOAuthSettings,
        doc: &DiscoveryDocument,
        code: &str,
        pkce_verifier: &str,
        expected_nonce_hash: &str,
        expected_issuer: &str,
        require_recent_auth_time: bool,
    ) -> Result<VerifiedOidcIdentity, AppError> {
        let allow_http =
            *environment != Environment::Production && settings.allow_insecure_http_endpoints;

        let form_params = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", settings.redirect_uri.trim()),
            ("client_id", settings.client_id.expose().trim()),
            ("client_secret", settings.client_secret.expose().trim()),
            ("code_verifier", pkce_verifier),
        ];
        let token_resp = self
            .http
            .post(&doc.token_endpoint)
            .form(&form_params)
            .send()
            .await
            .map_err(|_| AppError::ServiceUnavailable("oidc token exchange failed".into()))?;
        let status = token_resp.status();
        let body_bytes = read_bounded_bytes(token_resp, TOKEN_RESPONSE_MAX_BYTES).await?;
        let parsed: TokenExchangeResponse =
            serde_json::from_slice(&body_bytes).map_err(|_| AppError::OAuthTokenInvalid)?;
        if !status.is_success() || parsed.error.is_some() {
            return Err(AppError::OAuthTokenInvalid);
        }
        if let Some(ref tt) = parsed.token_type {
            if !tt.eq_ignore_ascii_case("bearer") {
                return Err(AppError::OAuthTokenInvalid);
            }
        }
        let raw_id_token = parsed.id_token.ok_or(AppError::OAuthTokenInvalid)?;

        let header = decode_header(&raw_id_token).map_err(|_| AppError::OAuthTokenInvalid)?;
        if !matches!(header.alg, Algorithm::RS256 | Algorithm::ES256) {
            return Err(AppError::OAuthTokenInvalid);
        }
        if !doc.id_token_signing_alg_values_supported.is_empty()
            && !doc
                .id_token_signing_alg_values_supported
                .iter()
                .any(|a| a == algorithm_str(header.alg))
        {
            return Err(AppError::OAuthTokenInvalid);
        }
        let kid = header
            .kid
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
            .ok_or(AppError::OAuthTokenInvalid)?;

        let (jwk, decoding_key) = self
            .get_jwk_for_kid(&doc.jwks_uri, kid, settings, allow_http)
            .await?;
        verify_jwk_matches_alg(&jwk, header.alg)?;

        let mut validation = Validation::new(header.alg);
        validation.leeway = settings.clock_skew_seconds;
        validation.validate_exp = true;
        validation.validate_nbf = true;
        validation.set_issuer(&[expected_issuer]);
        validation.set_audience(&[settings.client_id.expose().trim()]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);

        let token_data = decode::<GoogleIdTokenClaims>(&raw_id_token, &decoding_key, &validation)
            .map_err(|_| AppError::OAuthTokenInvalid)?;
        let claims = token_data.claims;

        if claims.iss != expected_issuer {
            return Err(AppError::OAuthTokenInvalid);
        }
        let expected_aud = settings.client_id.expose().trim();
        let multi_aud = match &claims.aud {
            AudClaim::Single(a) => {
                if a != expected_aud {
                    return Err(AppError::OAuthTokenInvalid);
                }
                false
            }
            AudClaim::Multiple(list) => {
                if !list.iter().any(|a| a == expected_aud) {
                    return Err(AppError::OAuthTokenInvalid);
                }
                list.len() > 1
            }
        };
        if (multi_aud || claims.azp.is_some()) && claims.azp.as_deref() != Some(expected_aud) {
            return Err(AppError::OAuthTokenInvalid);
        }

        let raw_nonce = claims
            .nonce
            .as_deref()
            .filter(|n| !n.is_empty() && n.len() <= 256)
            .ok_or(AppError::OAuthTokenInvalid)?;
        let presented_nonce_hash = tokens::hash(raw_nonce);
        if constant_time::verify_slices_are_equal(
            presented_nonce_hash.as_bytes(),
            expected_nonce_hash.as_bytes(),
        )
        .is_err()
        {
            return Err(AppError::OAuthTokenInvalid);
        }

        let now_unix = Utc::now().timestamp();
        let skew_i64 = i64::try_from(settings.clock_skew_seconds).unwrap_or(60);
        if let Some(iat) = claims.iat {
            if iat > now_unix + skew_i64 {
                return Err(AppError::OAuthTokenInvalid);
            }
        }
        if require_recent_auth_time {
            let auth_time = claims.auth_time.ok_or(AppError::OAuthTokenInvalid)?;
            if auth_time > now_unix + skew_i64
                || now_unix.saturating_sub(auth_time) > settings.step_up_max_age_seconds
            {
                return Err(AppError::OAuthTokenInvalid);
            }
        }

        let subject = claims.sub.trim().to_string();
        if subject.is_empty()
            || subject.len() > 255
            || !subject.chars().all(|c| c.is_ascii_graphic())
        {
            return Err(AppError::OAuthTokenInvalid);
        }

        if claims.email_verified != Some(true) {
            return Err(AppError::OAuthEmailNotVerified);
        }
        let normalized_email = claims
            .email
            .as_deref()
            .map(|e| e.trim().to_ascii_lowercase())
            .filter(|e| !e.contains('\0') && e.len() <= 254 && e.validate_email())
            .ok_or(AppError::OAuthEmailNotVerified)?;

        let hosted_domain = claims
            .hd
            .as_deref()
            .map(|h| h.trim().to_ascii_lowercase())
            .filter(|h| !h.is_empty() && h.len() <= 255 && !h.contains('\0'));

        let display_name = sanitize_oidc_display_name(claims.name.as_deref(), &normalized_email);

        Ok(VerifiedOidcIdentity {
            issuer: expected_issuer.to_string(),
            subject,
            email: normalized_email,
            email_verified: true,
            display_name,
            hosted_domain,
            auth_time: claims.auth_time,
        })
    }
}

fn validate_discovered_url(raw: &str, allow_http: bool) -> Result<(), AppError> {
    let parsed = Url::parse(raw.trim()).map_err(|_| AppError::OAuthTokenInvalid)?;
    let scheme_ok = parsed.scheme() == "https" || (allow_http && parsed.scheme() == "http");
    if !scheme_ok || parsed.host_str().is_none() || parsed.fragment().is_some() {
        return Err(AppError::OAuthTokenInvalid);
    }
    Ok(())
}

fn parse_cache_max_age(headers: &axum::http::HeaderMap, default_cap_secs: u64) -> u64 {
    let parsed = headers
        .get(axum::http::header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| {
            raw.split(',').find_map(|part| {
                let p = part.trim();
                p.strip_prefix("max-age=")
                    .or_else(|| p.strip_prefix("MAX-AGE="))
                    .and_then(|num| num.trim().parse::<u64>().ok())
            })
        });
    parsed
        .unwrap_or(default_cap_secs)
        .min(default_cap_secs)
        .max(60)
}

async fn read_bounded_bytes(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, AppError> {
    if let Some(len) = resp.content_length() {
        if usize::try_from(len).unwrap_or(usize::MAX) > max_bytes {
            return Err(AppError::ServiceUnavailable(
                "oidc response too large".into(),
            ));
        }
    }
    let mut out = Vec::new();
    let mut stream = resp;
    while let Some(chunk) = stream
        .chunk()
        .await
        .map_err(|_| AppError::ServiceUnavailable("oidc response read failed".into()))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err(AppError::ServiceUnavailable(
                "oidc response too large".into(),
            ));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

const fn algorithm_str(alg: Algorithm) -> &'static str {
    match alg {
        Algorithm::RS256 => "RS256",
        Algorithm::ES256 => "ES256",
        _ => "unsupported",
    }
}

fn verify_jwk_matches_alg(jwk: &Jwk, alg: Algorithm) -> Result<(), AppError> {
    if !matches!(
        jwk.common.public_key_use,
        None | Some(PublicKeyUse::Signature)
    ) {
        return Err(AppError::OAuthTokenInvalid);
    }
    match (&jwk.algorithm, alg) {
        (AlgorithmParameters::RSA(_), Algorithm::RS256) => {}
        (AlgorithmParameters::EllipticCurve(ec), Algorithm::ES256)
            if ec.curve == EllipticCurve::P256 => {}
        _ => return Err(AppError::OAuthTokenInvalid),
    }
    if let Some(ref key_alg) = jwk.common.key_algorithm {
        let matches_alg = matches!(
            (key_alg, alg),
            (KeyAlgorithm::RS256, Algorithm::RS256) | (KeyAlgorithm::ES256, Algorithm::ES256)
        );
        if !matches_alg {
            return Err(AppError::OAuthTokenInvalid);
        }
    }
    Ok(())
}

fn sanitize_oidc_display_name(raw_name: Option<&str>, fallback_email: &str) -> String {
    let cleaned = raw_name
        .map(|s| {
            s.chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .chars()
                .take(100)
                .collect::<String>()
        })
        .filter(|s| s.chars().count() >= 2);
    if let Some(name) = cleaned {
        return name;
    }
    let local = fallback_email
        .split('@')
        .next()
        .unwrap_or("Member")
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect::<String>();
    if local.chars().count() >= 2 {
        local
    } else {
        "FCAJ Member".to_string()
    }
}

fn encrypt_pkce_verifier(
    settings: &GoogleOAuthSettings,
    state_hash: &str,
    expected_issuer: &str,
    pkce_secret: &str,
) -> Result<(Vec<u8>, Vec<u8>), AppError> {
    let key_bytes = settings
        .state_encryption_key_bytes()
        .map_err(AppError::Internal)?;
    let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
        .map_err(|_| AppError::Internal("oauth state key init failed".into()))?;
    let key = LessSafeKey::new(unbound);
    let mut nonce_bytes = [0u8; PKCE_NONCE_BYTES];
    OsRng
        .try_fill_bytes(&mut nonce_bytes)
        .map_err(|_| AppError::Internal("rng unavailable".into()))?;
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    let aad_str = format!("oauth_tx:pkce:v1:{state_hash}:{expected_issuer}");
    let mut in_out = pkce_secret.as_bytes().to_vec();
    key.seal_in_place_append_tag(nonce, Aad::from(aad_str.as_bytes()), &mut in_out)
        .map_err(|_| AppError::Internal("oauth pkce encryption failed".into()))?;
    Ok((in_out, nonce_bytes.to_vec()))
}

fn decrypt_pkce_verifier(
    settings: &GoogleOAuthSettings,
    state_hash: &str,
    expected_issuer: &str,
    ciphertext: &[u8],
    nonce_slice: &[u8],
) -> Result<String, AppError> {
    let key_bytes = settings
        .state_encryption_key_bytes()
        .map_err(AppError::Internal)?;
    let nonce_arr: [u8; PKCE_NONCE_BYTES] = nonce_slice
        .try_into()
        .map_err(|_| AppError::OAuthStateInvalid)?;
    let unbound = UnboundKey::new(&AES_256_GCM, &key_bytes)
        .map_err(|_| AppError::Internal("oauth state key init failed".into()))?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::assume_unique_for_key(nonce_arr);
    let aad_str = format!("oauth_tx:pkce:v1:{state_hash}:{expected_issuer}");
    let mut buf = ciphertext.to_vec();
    let plaintext = key
        .open_in_place(nonce, Aad::from(aad_str.as_bytes()), &mut buf)
        .map_err(|_| AppError::OAuthStateInvalid)?;
    String::from_utf8(plaintext.to_vec()).map_err(|_| AppError::OAuthStateInvalid)
}

#[derive(Debug)]
pub struct StartOAuthResult {
    pub authorize_url: String,
    pub browser_binding_secret: String,
    pub cookie_name: String,
    pub ttl_seconds: u64,
}

#[derive(Debug)]
pub enum OAuthCallbackOutcome {
    Authenticated {
        session: Box<identity::LoginResult>,
        redirect_after: String,
    },
    MfaPending {
        mfa_cookie_value: String,
        mfa_cookie_name: String,
        mfa_ttl_seconds: u64,
        redirect_after: String,
        /// An `add_account` with a context in this browser: the active session stays and the
        /// second factor completes at `/accounts/add` (ADR-multi-account 3.7).
        add_account: bool,
    },
    Linked {
        redirect_after: String,
    },
    StepUpReady {
        step_up_cookie_name: String,
        step_up_cookie_value: String,
        step_up_ttl_seconds: u64,
        redirect_after: String,
    },
    ErrorRedirect {
        location: String,
    },
}

fn ensure_google_enabled(settings: &AppSettings) -> Result<(), AppError> {
    if !settings.google_oauth.enabled {
        return Err(AppError::OAuthProviderDisabled);
    }
    Ok(())
}

fn default_redirect_after(operation: &str) -> &'static str {
    match operation {
        tx_model::OP_LINK | tx_model::OP_STEP_UP => "/settings/notifications",
        _ => "/events",
    }
}

/// SPA page of Add Account; refused `add_account` callbacks return there (ADR-multi-account 3.12).
const ADD_ACCOUNT_PATH: &str = "/accounts/add";

/// Re-authentication target of a Google `add_account` start (ADR-multi-account 3.7, D13): the
/// member's current email as `login_hint`; a member privileged now also gets `prompt=login` and
/// `max_age=0`.
#[derive(Debug, Clone)]
pub struct ReauthHint {
    pub login_hint: String,
    pub privileged: bool,
}

/// Start a Google OAuth / OIDC authorization flow (`login`, `register`, `link`, `step_up`, or
/// `add_account` with the prompts of `reauth`).
///
/// # Errors
/// `OAuthProviderDisabled`, `Unauthorized`, `OAuthIdentityAlreadyLinked`, `OAuthIdentityNotLinked`,
/// `StepUpRequired`/`StepUpInvalid`, or discovery failure.
#[allow(clippy::too_many_arguments)]
pub async fn start_google_authorization(
    ctx: &AppContext,
    operation: &str,
    redirect_after_raw: Option<&str>,
    target_user_id: Option<i64>,
    target_session_id: Option<i64>,
    login_attempt_hash: Option<String>,
    step_up_action: Option<step_up::StepUpAction>,
    step_up_resource_scope: Option<&str>,
    reauth: Option<ReauthHint>,
) -> Result<StartOAuthResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_google_enabled(&settings)?;
    let oauth_cfg = &settings.google_oauth;

    let redirect_after =
        validate_safe_redirect_path(redirect_after_raw, default_redirect_after(operation));

    let runtime = GoogleOidcRuntime::get_or_init(ctx)?;
    let doc = runtime
        .resolve_endpoints(&ctx.environment, oauth_cfg)
        .await?;

    let (raw_state_tok, state_hash) = tokens::generate();
    let (raw_binding_tok, browser_binding_hash) = tokens::generate();
    let (raw_nonce_tok, nonce_hash) = tokens::generate();
    let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();

    let (pkce_ciphertext, pkce_nonce) =
        encrypt_pkce_verifier(oauth_cfg, &state_hash, &doc.issuer, pkce_verifier.secret())?;

    let auth_url = AuthUrl::new(doc.authorization_endpoint.clone())
        .map_err(|_| AppError::Internal("invalid discovered auth endpoint".into()))?;
    let redirect_url = RedirectUrl::new(oauth_cfg.redirect_uri.trim().to_string())
        .map_err(|_| AppError::Internal("invalid google_oauth redirect_uri".into()))?;
    let client = BasicClient::new(ClientId::new(
        oauth_cfg.client_id.expose().trim().to_string(),
    ))
    .set_client_secret(ClientSecret::new(
        oauth_cfg.client_secret.expose().trim().to_string(),
    ))
    .set_auth_uri(auth_url)
    .set_redirect_uri(redirect_url);

    let state_clone = raw_state_tok.expose().to_string();
    let mut auth_req = client
        .authorize_url(move || CsrfToken::new(state_clone.clone()))
        .set_pkce_challenge(pkce_challenge)
        .add_extra_param("nonce", raw_nonce_tok.expose());

    for scope in &oauth_cfg.allowed_scopes {
        auth_req = auth_req.add_scope(Scope::new(scope.clone()));
    }
    match operation {
        tx_model::OP_LINK => {
            auth_req = auth_req.add_extra_param("prompt", "select_account");
        }
        tx_model::OP_STEP_UP => {
            auth_req = auth_req
                .add_extra_param("prompt", "login")
                .add_extra_param("max_age", "0");
        }
        tx_model::OP_ADD_ACCOUNT => match &reauth {
            Some(hint) if hint.privileged => {
                auth_req = auth_req
                    .add_extra_param("prompt", "login")
                    .add_extra_param("max_age", "0")
                    .add_extra_param("login_hint", hint.login_hint.as_str());
            }
            Some(hint) => {
                auth_req = auth_req
                    .add_extra_param("prompt", "select_account")
                    .add_extra_param("login_hint", hint.login_hint.as_str());
            }
            None => {
                auth_req = auth_req.add_extra_param("prompt", "select_account");
            }
        },
        _ => {}
    }
    let (authorize_url, _) = auth_req.url();

    let now = identity::db_now(&ctx.db).await?;
    let expires_at = now + ChronoDuration::seconds(oauth_cfg.transaction_ttl_seconds);
    let step_up_resource_hash = step_up::hash_resource_scope(step_up_resource_scope);

    tx_model::ActiveModel {
        state_hash: Set(state_hash),
        browser_binding_hash: Set(browser_binding_hash),
        nonce_hash: Set(nonce_hash),
        pkce_verifier_ciphertext: Set(pkce_ciphertext),
        pkce_verifier_nonce: Set(pkce_nonce),
        provider: Set(oauth_id_model::PROVIDER_GOOGLE.to_string()),
        expected_issuer: Set(doc.issuer),
        operation: Set(operation.to_string()),
        target_user_id: Set(target_user_id),
        target_session_id: Set(target_session_id),
        login_attempt_hash: Set(login_attempt_hash),
        redirect_after: Set(redirect_after),
        step_up_action: Set(step_up_action.map(|a| a.as_str().to_string())),
        step_up_resource_hash: Set(step_up_resource_hash),
        expires_at: Set(expires_at),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await?;

    let cookie_name = oauth_cfg
        .effective_bind_cookie_name(settings.auth_session.cookie_secure)
        .to_string();
    let ttl_seconds = u64::try_from(oauth_cfg.transaction_ttl_seconds).unwrap_or(600);

    Ok(StartOAuthResult {
        authorize_url: authorize_url.into(),
        browser_binding_secret: raw_binding_tok.expose().to_string(),
        cookie_name,
        ttl_seconds,
    })
}

/// Start explicit linking of Google Sign-In onto the authenticated user's account (`OP_LINK`)
/// after verifying `OauthLink` step-up and confirming no active Google identity is already linked.
///
/// # Errors
/// `OAuthProviderDisabled`, `Unauthorized`, `EmailNotVerified`, `OAuthIdentityAlreadyLinked`,
/// `StepUpRequired`/`StepUpInvalid`, or discovery failure.
#[allow(clippy::too_many_arguments)]
pub async fn start_google_link(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
    redirect_after: Option<&str>,
) -> Result<StartOAuthResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_google_enabled(&settings)?;
    let preverified =
        identity::preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = users::Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    identity::ensure_active_status(locked.account_status()?)?;
    if locked.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    let tx_now = identity::db_now(&tx).await?;
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }

    if oauth_id_model::Model::find_active_for_user_provider_for_update(
        &tx,
        locked.id,
        oauth_id_model::PROVIDER_GOOGLE,
    )
    .await?
    .is_some()
    {
        return Err(AppError::OAuthIdentityAlreadyLinked);
    }

    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        step_up::StepUpAction::OauthLink,
        Some("google"),
        step_up_token,
        preverified.as_ref(),
    )
    .await?;
    tx.commit().await?;

    start_google_authorization(
        ctx,
        tx_model::OP_LINK,
        redirect_after,
        Some(actor.id),
        Some(session_id),
        None,
        None,
        None,
        None,
    )
    .await
}

/// Start a fresh Google OIDC re-authentication ceremony (`prompt=login&max_age=...`) to mint a
/// single-use step-up proof for `action` + optional `resource_scope`.
///
/// # Errors
/// `OAuthProviderDisabled`, `Unauthorized`, `EmailNotVerified`, `OAuthIdentityNotLinked`,
/// `StepUpRequired`, or discovery failure.
pub async fn start_google_step_up(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    action: step_up::StepUpAction,
    resource_scope: Option<&str>,
    redirect_after: Option<&str>,
) -> Result<StartOAuthResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_google_enabled(&settings)?;

    let Some(user) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
        return Err(AppError::Unauthorized);
    };
    if user.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    identity::ensure_active_status(user.account_status()?)?;
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    let (_, _, has_google, allowed) = step_up::user_allowed_methods(ctx, &user, action).await?;
    if !has_google {
        return Err(AppError::OAuthIdentityNotLinked);
    }
    if !allowed.contains(&"google_oauth") {
        return Err(AppError::StepUpRequired {
            action: action.as_str(),
            allowed_methods: allowed,
            reason: "method_not_allowed_for_action",
        });
    }
    let canonical_scope = step_up::canonicalize_resource_scope(action, resource_scope)?;

    start_google_authorization(
        ctx,
        tx_model::OP_STEP_UP,
        redirect_after,
        Some(actor.id),
        Some(session_id),
        None,
        Some(action),
        canonical_scope.as_deref(),
        None,
    )
    .await
}

/// Start a Google `add_account` authorization after the placement pre-checks of the browser's
/// cookies (ADR-multi-account 3.5.1, 3.7): flag on, group `valid` or `none`, a free slot for a
/// plain add, and for a re-authentication a member of this group, whose user becomes the
/// transaction's `target_user_id`.
///
/// # Errors
/// `OAuthProviderDisabled`, the placement pre-check errors (`MultiAccountDisabled`,
/// `AccountGroupChanged`, `AccountNotFound`, `AccountLimitReached`), or discovery failure.
pub async fn start_google_add_account(
    ctx: &AppContext,
    headers: &HeaderMap,
    audit: AuditContext,
    redirect_after: Option<&str>,
    login_attempt_hash: Option<String>,
    reauth_account_id: Option<uuid::Uuid>,
) -> Result<StartOAuthResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_google_enabled(&settings)?;
    let placement = account_sessions::resolve_placement(
        ctx,
        headers,
        audit,
        AuthIntent::AddAccount,
        reauth_account_id,
    )
    .await?;
    let (target_user_id, reauth) = match placement.reauth_target() {
        Some(target) => {
            let Some(member_user) = users::Entity::find_by_id(target.user_id)
                .one(&ctx.db)
                .await?
            else {
                return Err(AppError::AccountNotFound);
            };
            let privileged = account_sessions::is_privileged(&ctx.db, &member_user).await?;
            (
                Some(member_user.id),
                Some(ReauthHint {
                    login_hint: member_user.email,
                    privileged,
                }),
            )
        }
        None => (None, None),
    };
    start_google_authorization(
        ctx,
        tx_model::OP_ADD_ACCOUNT,
        redirect_after,
        target_user_id,
        None,
        login_attempt_hash,
        None,
        None,
        reauth,
    )
    .await
}

/// `oauth_error` code of a placement refusal at the Google callback (ADR-multi-account 3.7, 3.12).
const fn placement_oauth_error(err: &AppError) -> Option<&'static str> {
    match err {
        AppError::MultiAccountDisabled
        | AppError::AccountLimitReached
        | AppError::AccountGroupChanged
        | AppError::AccountNotFound
        | AppError::ReauthAccountMismatch
        | AppError::KioskSessionLocked => Some(err.code()),
        _ => None,
    }
}

/// A4 redirect: the existing privileged member must be re-authenticated at step-up strength.
fn reauth_required_redirect(base_url: &str, member_pid: uuid::Uuid) -> OAuthCallbackOutcome {
    OAuthCallbackOutcome::ErrorRedirect {
        location: format!(
            "{base_url}{ADD_ACCOUNT_PATH}?oauth_error=account_reauth_required&account_id={member_pid}"
        ),
    }
}

/// A provider-side failure of a sign-in callback: in add mode with a valid context it writes
/// `account_add_denied` with reason `oauth_failed` (ADR-multi-account 3.11).
async fn deny_oauth_failure(ctx: &AppContext, placement: Option<&SessionPlacement>) {
    if let Some(placement) = placement {
        account_sessions::deny_placement(ctx, placement, "oauth_failed", None).await;
    }
}

/// Complete `GET /api/v1/auth/oauth/google/callback` end-to-end safely. Sign-in transactions
/// (`login`, `register`, `add_account`) are placed from the callback's own cookies
/// (ADR-multi-account 3.5.1, 3.7); `audit` carries the request's blinded IP and request id.
pub async fn handle_google_callback(
    ctx: &AppContext,
    headers: &HeaderMap,
    audit: AuditContext,
    state_param: Option<&str>,
    code_param: Option<&str>,
    provider_error: Option<&str>,
    device_label: Option<&str>,
) -> Result<OAuthCallbackOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    ensure_google_enabled(&settings)?;
    let base_url = settings.frontend_url.trim_end_matches('/');

    let error_redirect = |dest: &str, err_code: &str| {
        let sep = if dest.contains('?') { '&' } else { '?' };
        OAuthCallbackOutcome::ErrorRedirect {
            location: format!("{base_url}{dest}{sep}oauth_error={err_code}"),
        }
    };

    let Some(raw_state) = state_param
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 256)
    else {
        return Ok(error_redirect("/login", "invalid_state"));
    };
    let state_hash = tokens::hash(raw_state);

    // Always consume the OAuth transaction atomically first (even on provider error) so state
    // cannot be replayed later and no DB transaction stays open across HTTP calls.
    let Some(tx_row) = tx_model::Model::consume_by_state_hash(&ctx.db, &state_hash).await? else {
        return Ok(error_redirect("/login", "invalid_state"));
    };

    // A refused `add_account` returns to `/accounts/add`, or to `/login` when the browser has
    // neither a valid session nor a valid group (ADR-multi-account 3.12).
    let sign_in_path = if tx_row.operation == tx_model::OP_ADD_ACCOUNT
        && account_sessions::has_sign_in_context(ctx, headers).await?
    {
        ADD_ACCOUNT_PATH
    } else {
        "/login"
    };
    let transaction_error = |code: &str| match tx_row.operation.as_str() {
        tx_model::OP_STEP_UP => google_step_up_error_redirect(base_url, &tx_row, code),
        tx_model::OP_LINK => error_redirect("/settings/notifications", code),
        _ => error_redirect(sign_in_path, code),
    };

    if provider_error.is_some() {
        return Ok(transaction_error("cancelled"));
    }
    let Some(code) = code_param
        .map(str::trim)
        .filter(|c| !c.is_empty() && c.len() <= 2048)
    else {
        return Ok(transaction_error("exchange_failed"));
    };

    let bind_cookie_name = settings
        .google_oauth
        .effective_bind_cookie_name(settings.auth_session.cookie_secure);
    let Ok(Some(raw_binding)) = cookies::read_cookie(headers, bind_cookie_name) else {
        return Ok(transaction_error("binding_mismatch"));
    };
    let presented_binding_hash = tokens::hash(raw_binding.trim());
    if constant_time::verify_slices_are_equal(
        presented_binding_hash.as_bytes(),
        tx_row.browser_binding_hash.as_bytes(),
    )
    .is_err()
    {
        return Ok(transaction_error("binding_mismatch"));
    }

    // For authenticated flows (`link`, `step_up`), ensure the current browser STILL owns the exact
    // active session before exchanging the authorization code.
    if matches!(
        tx_row.operation.as_str(),
        tx_model::OP_LINK | tx_model::OP_STEP_UP
    ) {
        let Ok(current_session_id) =
            step_up::require_current_session_id(ctx, headers, tx_row.target_user_id.unwrap_or(-1))
                .await
        else {
            return Ok(error_redirect("/login", "session_changed"));
        };
        if Some(current_session_id) != tx_row.target_session_id {
            return Ok(error_redirect("/login", "session_changed"));
        }
    }

    // Placement from the callback's own cookies: the browser's session and group now, and for a
    // re-authentication the transaction's `target_user_id` (ADR-multi-account 3.5.1, 3.7).
    let placement = match tx_row.operation.as_str() {
        tx_model::OP_LOGIN | tx_model::OP_REGISTER | tx_model::OP_ADD_ACCOUNT => {
            let intent = if tx_row.operation == tx_model::OP_ADD_ACCOUNT {
                AuthIntent::AddAccount
            } else {
                AuthIntent::Login
            };
            match account_sessions::resolve_placement_for_target_user(
                ctx,
                headers,
                audit,
                intent,
                tx_row.target_user_id,
            )
            .await
            {
                Ok(placement) => Some(placement),
                Err(err) => {
                    let Some(code) = placement_oauth_error(&err) else {
                        return Err(err);
                    };
                    tracing::warn!(
                        oauth_error = code,
                        "google sign-in refused by its placement"
                    );
                    return Ok(transaction_error(code));
                }
            }
        }
        _ => None,
    };

    let Ok(pkce_verifier) = decrypt_pkce_verifier(
        &settings.google_oauth,
        &tx_row.state_hash,
        &tx_row.expected_issuer,
        &tx_row.pkce_verifier_ciphertext,
        &tx_row.pkce_verifier_nonce,
    ) else {
        return Ok(transaction_error("invalid_state"));
    };

    let runtime = GoogleOidcRuntime::get_or_init(ctx)?;
    let doc = match runtime
        .resolve_endpoints(&ctx.environment, &settings.google_oauth)
        .await
    {
        Ok(d) => d,
        Err(_) => {
            deny_oauth_failure(ctx, placement.as_ref()).await;
            return Ok(transaction_error("provider_unavailable"));
        }
    };
    if doc.issuer != tx_row.expected_issuer {
        deny_oauth_failure(ctx, placement.as_ref()).await;
        return Ok(transaction_error("token_invalid"));
    }

    // A fresh `auth_time` is required for step-up, and for the re-authentication of a member that
    // is privileged at callback time (ADR-multi-account 3.7, MA-T10-10).
    let reauth_needs_fresh_auth = match &placement {
        Some(placement) => account_sessions::privileged_reauth_user(&ctx.db, placement)
            .await?
            .is_some(),
        None => false,
    };
    let require_auth_time = tx_row.operation == tx_model::OP_STEP_UP || reauth_needs_fresh_auth;
    let verified = match runtime
        .exchange_and_verify_id_token(
            &ctx.environment,
            &settings.google_oauth,
            &doc,
            code,
            &pkce_verifier,
            &tx_row.nonce_hash,
            &tx_row.expected_issuer,
            require_auth_time,
        )
        .await
    {
        Ok(v) => v,
        Err(AppError::OAuthEmailNotVerified) => {
            deny_oauth_failure(ctx, placement.as_ref()).await;
            return Ok(transaction_error("email_not_verified"));
        }
        Err(AppError::ServiceUnavailable(_)) => {
            deny_oauth_failure(ctx, placement.as_ref()).await;
            return Ok(transaction_error("provider_unavailable"));
        }
        Err(_) => {
            deny_oauth_failure(ctx, placement.as_ref()).await;
            return Ok(transaction_error("token_invalid"));
        }
    };

    let redirect_after = validate_safe_redirect_path(
        Some(&tx_row.redirect_after),
        default_redirect_after(&tx_row.operation),
    );

    match tx_row.operation.as_str() {
        tx_model::OP_LOGIN | tx_model::OP_REGISTER | tx_model::OP_ADD_ACCOUNT => {
            let Some(placement) = placement else {
                return Ok(error_redirect("/login", "invalid_state"));
            };
            complete_google_login_or_signup(
                ctx,
                &settings,
                &tx_row,
                &verified,
                redirect_after,
                &placement,
                require_auth_time,
                sign_in_path,
                device_label,
            )
            .await
        }
        tx_model::OP_LINK => {
            complete_google_link(ctx, &settings, &tx_row, &verified, redirect_after).await
        }
        tx_model::OP_STEP_UP => {
            complete_google_step_up(ctx, &settings, &tx_row, &verified, redirect_after).await
        }
        _ => Ok(error_redirect("/login", "invalid_state")),
    }
}

/// Why a Google sign-in is refused before any MFA challenge or session exists.
enum JoinRefusal {
    /// The authenticated account is not the member a re-authentication expects (MA-T9-02).
    Mismatch,
    /// A4: `user_id` already is the privileged member `member_pid` of this group (MA-T5-11).
    ReauthRequired {
        user_id: i64,
        member_pid: uuid::Uuid,
    },
}

/// The refusals of [`JoinRefusal`] for the authenticated `user`. An existing privileged member
/// is accepted only from an `add_account` transaction that targeted it and passed the fresh
/// `auth_time` check (A4).
async fn join_refusal(
    tx: &DatabaseTransaction,
    tx_row: &oauth_transactions::Model,
    placement: &SessionPlacement,
    user: &users::Model,
    fresh_auth: bool,
) -> Result<Option<JoinRefusal>, AppError> {
    if tx_row
        .target_user_id
        .is_some_and(|expected| expected != user.id)
    {
        return Ok(Some(JoinRefusal::Mismatch));
    }
    let Some(member_pid) = account_sessions::privileged_member_of(tx, placement, user).await?
    else {
        return Ok(None);
    };
    let targeted = tx_row.operation == tx_model::OP_ADD_ACCOUNT
        && tx_row.target_user_id == Some(user.id)
        && fresh_auth;
    Ok((!targeted).then_some(JoinRefusal::ReauthRequired {
        user_id: user.id,
        member_pid,
    }))
}

/// Answer a [`JoinRefusal`]; the caller already rolled its transaction back, so the denial row
/// cannot wait on its locks.
async fn refuse_google_join(
    ctx: &AppContext,
    settings: &AppSettings,
    placement: &SessionPlacement,
    refusal: JoinRefusal,
    error_path: &str,
) -> OAuthCallbackOutcome {
    let base_url = settings.frontend_url.trim_end_matches('/');
    match refusal {
        JoinRefusal::Mismatch => {
            account_sessions::deny_placement(
                ctx,
                placement,
                "reauth_account_mismatch",
                placement.reauth_target().map(|target| target.user_id),
            )
            .await;
            tracing::warn!("google re-authentication returned another account");
            OAuthCallbackOutcome::ErrorRedirect {
                location: format!("{base_url}{error_path}?oauth_error=reauth_account_mismatch"),
            }
        }
        JoinRefusal::ReauthRequired {
            user_id,
            member_pid,
        } => {
            account_sessions::deny_placement(
                ctx,
                placement,
                "account_reauth_required",
                Some(user_id),
            )
            .await;
            tracing::warn!(
                "google sign-in into a privileged member needs a fresh re-authentication"
            );
            reauth_required_redirect(base_url, member_pid)
        }
    }
}

/// Place the session of a Google sign-in inside its transaction (ADR-multi-account 3.5.1). A
/// placement refusal rolls the transaction back and redirects with its `oauth_error`.
#[allow(clippy::too_many_arguments)]
async fn place_google_session(
    ctx: &AppContext,
    settings: &AppSettings,
    tx: DatabaseTransaction,
    placement: &SessionPlacement,
    user: users::Model,
    strength: AuthStrength,
    device_label: Option<&str>,
    tx_row: &oauth_transactions::Model,
    redirect_after: &str,
    error_path: &str,
) -> Result<OAuthCallbackOutcome, AppError> {
    let base_url = settings.frontend_url.trim_end_matches('/');
    let user_id = user.id;
    match account_sessions::place_new_session_in_tx(
        &tx,
        ctx,
        placement,
        user,
        user_sessions::AUTH_METHOD_GOOGLE_OAUTH,
        strength,
        device_label,
        tx_row.login_attempt_hash.as_deref(),
    )
    .await
    {
        Ok(placed) => {
            tx.commit().await?;
            Ok(OAuthCallbackOutcome::Authenticated {
                session: Box::new(placed.finish(ctx)),
                redirect_after: format!("{base_url}{redirect_after}"),
            })
        }
        Err(err) => {
            drop(tx);
            account_sessions::record_placement_failure(ctx, placement, &err, user_id).await;
            if let AppError::AccountJoinReauthRequired { account_id } = err {
                return Ok(reauth_required_redirect(base_url, account_id));
            }
            let Some(code) = placement_oauth_error(&err) else {
                return Err(err);
            };
            tracing::warn!(
                oauth_error = code,
                "google sign-in refused by its placement"
            );
            Ok(OAuthCallbackOutcome::ErrorRedirect {
                location: format!("{base_url}{error_path}?oauth_error={code}"),
            })
        }
    }
}

/// Sign in, register or add an account with a verified Google identity, placed by `placement`.
/// `fresh_auth` is true when the callback required and passed the `auth_time` check;
/// `error_path` is the SPA page of refusals (`/login` or `/accounts/add`).
#[allow(clippy::too_many_arguments)]
async fn complete_google_login_or_signup(
    ctx: &AppContext,
    settings: &AppSettings,
    tx_row: &oauth_transactions::Model,
    verified: &VerifiedOidcIdentity,
    redirect_after: String,
    placement: &SessionPlacement,
    fresh_auth: bool,
    error_path: &str,
    device_label: Option<&str>,
) -> Result<OAuthCallbackOutcome, AppError> {
    let base_url = settings.frontend_url.trim_end_matches('/');
    let err_dest = |code: &str| OAuthCallbackOutcome::ErrorRedirect {
        location: format!("{base_url}{error_path}?oauth_error={code}"),
    };
    let strength = if fresh_auth {
        AuthStrength::GoogleFresh
    } else {
        AuthStrength::GoogleLogin
    };

    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = identity::db_now(&tx).await?;

    // 1. Existing active linked Google identity -> sign in strictly by (provider, issuer, sub).
    // Lock `users` FOR UPDATE BEFORE `user_oauth_identities` to preserve global lock ordering
    // (`MEDIUM-1`: avoid `40P01` deadlock with concurrent unlink/step-up flows).
    if let Some(existing_ro) = oauth_id_model::Model::find_active_by_subject(
        &tx,
        oauth_id_model::PROVIDER_GOOGLE,
        &verified.issuer,
        &verified.subject,
    )
    .await?
    {
        let Some(locked_user) =
            users::Model::find_by_id_for_update(&tx, existing_ro.user_id).await?
        else {
            return Err(AppError::Internal("oauth identity orphaned user".into()));
        };
        let Some(existing_link) = oauth_id_model::Model::find_active_by_subject_for_update(
            &tx,
            oauth_id_model::PROVIDER_GOOGLE,
            &verified.issuer,
            &verified.subject,
        )
        .await?
        .filter(|l| l.user_id == locked_user.id) else {
            return Ok(err_dest("session_changed"));
        };
        if locked_user.status == AccountStatus::Suspended.as_str() {
            return Ok(err_dest("account_suspended"));
        }
        if locked_user.status == AccountStatus::Deactivated.as_str() {
            return Ok(err_dest("account_deactivated"));
        }
        if locked_user.email_verified_at.is_none() {
            return Ok(err_dest("email_not_verified"));
        }

        // The account a re-authentication expects, and A4, before any MFA challenge or session.
        if let Some(refusal) =
            join_refusal(&tx, tx_row, placement, &locked_user, fresh_auth).await?
        {
            drop(tx);
            return Ok(refuse_google_join(ctx, settings, placement, refusal, error_path).await);
        }

        let identity_id = existing_link.id;
        let mut link_am: oauth_id_model::ActiveModel = existing_link.into();
        link_am.provider_email = Set(Some(verified.email.clone()));
        link_am.provider_email_verified = Set(verified.email_verified);
        link_am.hosted_domain = Set(verified.hosted_domain.clone());
        link_am.last_authenticated_at = Set(Some(tx_now));
        link_am.updated_at = Set(tx_now);
        link_am.update(&tx).await?;

        let mfa_cred = user_totp_credentials::Model::find_for_user_for_update(&tx, locked_user.id)
            .await?
            .filter(|c| c.parsed_status() == Some(TotpStatus::Active));
        if locked_user.mfa_enabled_at.is_some() {
            let Some(cred) = mfa_cred else {
                return Err(AppError::Internal("corrupt mfa state".into()));
            };
            let _ = cred;
            let (raw_challenge, challenge_hash) = tokens::generate();
            let (raw_binding, binding_hash) = tokens::generate();
            let ttl_secs = settings.auth.mfa_challenge_ttl_seconds;
            let expires_at = tx_now + ChronoDuration::seconds(ttl_secs);
            let mut uam = locked_user.clone().into_active_model();
            uam.failed_login_attempts = Set(0);
            uam.mfa_challenge_token_hash = Set(Some(challenge_hash));
            uam.mfa_challenge_expires_at = Set(Some(expires_at));
            uam.mfa_challenge_auth_method = Set(Some("google_oauth".to_string()));
            uam.mfa_challenge_binding_hash = Set(Some(binding_hash));
            uam.mfa_challenge_oauth_identity_id = Set(Some(identity_id));
            uam.mfa_challenge_token_version = Set(Some(locked_user.token_version));
            uam.updated_at = Set(tx_now);
            uam.update(&tx).await?;
            tx.commit().await?;

            let mfa_cookie_name = settings
                .google_oauth
                .effective_mfa_pending_cookie_name(settings.auth_session.cookie_secure)
                .to_string();
            return Ok(OAuthCallbackOutcome::MfaPending {
                mfa_cookie_value: format!("{}.{}", raw_challenge.expose(), raw_binding.expose()),
                mfa_cookie_name,
                mfa_ttl_seconds: u64::try_from(ttl_secs).unwrap_or(300),
                redirect_after,
                add_account: error_path == ADD_ACCOUNT_PATH,
            });
        }

        let mut uam = locked_user.into_active_model();
        uam.failed_login_attempts = Set(0);
        uam.last_login_at = Set(Some(tx_now));
        uam.updated_at = Set(tx_now);
        users::Model::clear_mfa_challenge(&mut uam);
        let updated_user = uam.update(&tx).await?;

        return place_google_session(
            ctx,
            settings,
            tx,
            placement,
            updated_user,
            strength,
            device_label,
            tx_row,
            &redirect_after,
            error_path,
        )
        .await;
    }

    // 2. No active Google identity for `sub`. A re-authentication expects an existing account
    //    with this Google identity, so another one never re-enters (or creates) anyone.
    if tx_row.target_user_id.is_some() {
        drop(tx);
        return Ok(
            refuse_google_join(ctx, settings, placement, JoinRefusal::Mismatch, error_path).await,
        );
    }

    // Look up local account by email `FOR UPDATE`.
    let ownership_proven = is_google_authoritative_email_ownership(
        &verified.email,
        verified.email_verified,
        verified.hosted_domain.as_deref(),
    );
    let existing_by_email = users::Entity::find()
        .filter(users::Column::Email.eq(&verified.email))
        .lock_exclusive()
        .one(&tx)
        .await?;

    let target_user = match existing_by_email {
        Some(existing) if existing.status == AccountStatus::Suspended.as_str() => {
            return Ok(err_dest("account_suspended"));
        }
        Some(existing) if existing.status == AccountStatus::Deactivated.as_str() => {
            return Ok(err_dest("account_deactivated"));
        }
        Some(existing) if existing.email_verified_at.is_some() => {
            // Defense against pre-hijacking & unauthorized account merging:
            // NEVER silently auto-link a verified local account merely by matching email!
            return Ok(err_dest("link_required"));
        }
        Some(unverified) => {
            // Reclaim stale/unverified email signup safely: scrub any squatter password, tokens,
            // passkeys, or pending MFA before converting to verified passwordless Google account.
            let next_tv = identity::checked_next_i32(unverified.token_version, "token_version")?;
            let next_ev_gen = identity::checked_next_i32(
                unverified.email_verification_generation,
                "email_verification_generation",
            )?;
            let next_pr_gen = identity::checked_next_i32(
                unverified.password_reset_generation,
                "password_reset_generation",
            )?;
            let next_ec_gen = identity::checked_next_i32(
                unverified.email_change_generation,
                "email_change_generation",
            )?;
            let user_id = unverified.id;

            user_passkeys::Model::revoke_all_for_user(&tx, user_id).await?;
            oauth_id_model::Model::revoke_all_for_user_in_tx(&tx, user_id, tx_now).await?;
            user_sessions::revoke_all_for_user(
                &tx,
                user_id,
                user_sessions::REASON_PASSWORD_REMOVED,
            )
            .await?;

            let mut am = unverified.into_active_model();
            am.pid = Set(uuid::Uuid::new_v4());
            am.password = Set(None);
            am.name = Set(verified.display_name.clone());
            am.email_verified_at = Set(Some(tx_now));
            am.account_verification_method =
                Set(Some(VerificationMethod::GoogleOauth.as_str().to_string()));
            am.email_ownership_verified_at = Set(ownership_proven.then_some(tx_now));
            am.email_verification_token = Set(None);
            am.email_verification_sent_at = Set(None);
            am.email_verification_purpose = Set(None);
            am.email_ownership_request_tv = Set(None);
            am.email_verification_generation = Set(next_ev_gen);
            am.reset_token = Set(None);
            am.reset_sent_at = Set(None);
            am.reset_requested_at = Set(None);
            am.password_reset_generation = Set(next_pr_gen);
            am.failed_login_attempts = Set(0);
            am.locked_until = Set(None);
            am.token_version = Set(next_tv);
            am.last_login_at = Set(Some(tx_now));
            am.updated_at = Set(tx_now);
            users::Model::clear_email_change_challenge(&mut am, next_ec_gen);
            users::Model::clear_mfa_challenge(&mut am);
            let reclaimed = am.update(&tx).await?;
            record_google_verification_audits(&tx, reclaimed.id, None, tx_now, ownership_proven)
                .await?;
            reclaimed
        }
        None => {
            // Create brand new passwordless user.
            let inserted = users::ActiveModel {
                email: Set(verified.email.clone()),
                password: Set(None),
                name: Set(verified.display_name.clone()),
                role: Set("user".to_string()),
                status: Set("active".to_string()),
                email_verified_at: Set(Some(tx_now)),
                account_verification_method: Set(Some(
                    VerificationMethod::GoogleOauth.as_str().to_string(),
                )),
                email_ownership_verified_at: Set(ownership_proven.then_some(tx_now)),
                last_login_at: Set(Some(tx_now)),
                ..Default::default()
            }
            .insert(&tx)
            .await?;
            record_google_verification_audits(&tx, inserted.id, None, tx_now, ownership_proven)
                .await?;
            inserted
        }
    };

    // A4 for an account that already is a member of this group (ADR-multi-account 15).
    if let Some(refusal) = join_refusal(&tx, tx_row, placement, &target_user, fresh_auth).await? {
        drop(tx);
        return Ok(refuse_google_join(ctx, settings, placement, refusal, error_path).await);
    }

    oauth_id_model::ActiveModel {
        user_id: Set(target_user.id),
        provider: Set(oauth_id_model::PROVIDER_GOOGLE.to_string()),
        issuer: Set(verified.issuer.clone()),
        provider_subject: Set(verified.subject.clone()),
        provider_email: Set(Some(verified.email.clone())),
        provider_email_verified: Set(verified.email_verified),
        hosted_domain: Set(verified.hosted_domain.clone()),
        last_authenticated_at: Set(Some(tx_now)),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    place_google_session(
        ctx,
        settings,
        tx,
        placement,
        target_user,
        strength,
        device_label,
        tx_row,
        &redirect_after,
        error_path,
    )
    .await
}

async fn complete_google_link(
    ctx: &AppContext,
    settings: &AppSettings,
    tx_row: &oauth_transactions::Model,
    verified: &VerifiedOidcIdentity,
    redirect_after: String,
) -> Result<OAuthCallbackOutcome, AppError> {
    let base_url = settings.frontend_url.trim_end_matches('/');
    let err_dest = |code: &str| OAuthCallbackOutcome::ErrorRedirect {
        location: format!("{base_url}/settings/notifications?oauth_error={code}"),
    };
    let Some(target_user_id) = tx_row.target_user_id else {
        return Ok(err_dest("invalid_state"));
    };

    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = identity::db_now(&tx).await?;
    let Some(locked_user) = users::Model::find_by_id_for_update(&tx, target_user_id).await? else {
        return Ok(err_dest("session_changed"));
    };
    if locked_user.status != AccountStatus::Active.as_str()
        || locked_user.email_verified_at.is_none()
    {
        return Ok(err_dest("session_changed"));
    }

    if oauth_id_model::Model::find_active_by_subject_for_update(
        &tx,
        oauth_id_model::PROVIDER_GOOGLE,
        &verified.issuer,
        &verified.subject,
    )
    .await?
    .is_some()
    {
        return Ok(err_dest("already_linked"));
    }
    if oauth_id_model::Model::find_active_for_user_provider_for_update(
        &tx,
        locked_user.id,
        oauth_id_model::PROVIDER_GOOGLE,
    )
    .await?
    .is_some()
    {
        return Ok(err_dest("already_linked"));
    }

    oauth_id_model::ActiveModel {
        user_id: Set(locked_user.id),
        provider: Set(oauth_id_model::PROVIDER_GOOGLE.to_string()),
        issuer: Set(verified.issuer.clone()),
        provider_subject: Set(verified.subject.clone()),
        provider_email: Set(Some(verified.email.clone())),
        provider_email_verified: Set(verified.email_verified),
        hosted_domain: Set(verified.hosted_domain.clone()),
        last_authenticated_at: Set(Some(tx_now)),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    // If account previously lacked email ownership proof and linked Google identity is for the
    // exact account email with Google-authoritative proof (gmail/Workspace hd), establish ownership!
    if locked_user.email_ownership_verified_at.is_none()
        && verified.email == locked_user.email
        && is_google_authoritative_email_ownership(
            &verified.email,
            verified.email_verified,
            verified.hosted_domain.as_deref(),
        )
    {
        let user_id = locked_user.id;
        let mut uam = locked_user.into_active_model();
        uam.email_ownership_verified_at = Set(Some(tx_now));
        uam.updated_at = Set(tx_now);
        uam.update(&tx).await?;
        account_verification_audits::Model::record_in_tx(
            &tx,
            account_verification_audits::NewAudit {
                target_user_id: user_id,
                event_kind: EventKind::OwnershipEstablished,
                actor_user_id: Some(user_id),
                method: VerificationMethod::GoogleOauth,
                source: VerificationSource::GoogleOauth,
                verified_at: tx_now,
                reason: None,
            },
        )
        .await?;
    }

    tx.commit().await?;
    let _ = security_alert::enqueue_security_alert(
        ctx,
        target_user_id,
        SecurityAlertKind::GoogleLinked,
    )
    .await;

    let sep = if redirect_after.contains('?') {
        '&'
    } else {
        '?'
    };
    Ok(OAuthCallbackOutcome::Linked {
        redirect_after: format!("{base_url}{redirect_after}{sep}oauth_status=linked"),
    })
}

fn google_step_up_error_redirect(
    base_url: &str,
    tx_row: &oauth_transactions::Model,
    code: &str,
) -> OAuthCallbackOutcome {
    let mut location = format!("{base_url}/settings/notifications?oauth_error={code}");
    if let Some(action) = tx_row
        .step_up_action
        .as_deref()
        .and_then(|action| step_up::StepUpAction::parse_input(action).ok())
    {
        location.push_str("&action=");
        location.push_str(action.as_str());
    }
    OAuthCallbackOutcome::ErrorRedirect { location }
}

async fn complete_google_step_up(
    ctx: &AppContext,
    settings: &AppSettings,
    tx_row: &oauth_transactions::Model,
    verified: &VerifiedOidcIdentity,
    redirect_after: String,
) -> Result<OAuthCallbackOutcome, AppError> {
    let base_url = settings.frontend_url.trim_end_matches('/');
    let err_dest = |code| google_step_up_error_redirect(base_url, tx_row, code);
    let (Some(target_user_id), Some(target_session_id), Some(action_str)) = (
        tx_row.target_user_id,
        tx_row.target_session_id,
        tx_row.step_up_action.as_ref(),
    ) else {
        return Ok(err_dest("invalid_state"));
    };
    let action = step_up::StepUpAction::parse_input(action_str)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = identity::db_now(&tx).await?;
    let Some(locked_user) = users::Model::find_by_id_for_update(&tx, target_user_id).await? else {
        return Ok(err_dest("session_changed"));
    };
    if locked_user.status != AccountStatus::Active.as_str()
        || locked_user.email_verified_at.is_none()
    {
        return Ok(err_dest("session_changed"));
    }

    let Some(linked) = oauth_id_model::Model::find_active_for_user_provider_for_update(
        &tx,
        locked_user.id,
        oauth_id_model::PROVIDER_GOOGLE,
    )
    .await?
    else {
        return Ok(err_dest("subject_mismatch"));
    };
    if linked.issuer != verified.issuer || linked.provider_subject != verified.subject {
        return Ok(err_dest("subject_mismatch"));
    }

    let mut lam: oauth_id_model::ActiveModel = linked.into();
    lam.last_authenticated_at = Set(Some(tx_now));
    lam.updated_at = Set(tx_now);
    lam.update(&tx).await?;

    let (_, raw_proof, ttl_secs) = step_up::issue_proof_in_conn(
        &tx,
        settings,
        locked_user.id,
        target_session_id,
        locked_user.token_version,
        step_up::StepUpMethod::GoogleOauth,
        action,
        tx_row.step_up_resource_hash.clone(),
    )
    .await?;
    tx.commit().await?;

    let sep = if redirect_after.contains('?') {
        '&'
    } else {
        '?'
    };
    let cookie_name = settings
        .google_oauth
        .effective_step_up_cookie_name(settings.auth_session.cookie_secure)
        .to_string();
    Ok(OAuthCallbackOutcome::StepUpReady {
        step_up_cookie_name: cookie_name,
        step_up_cookie_value: raw_proof.expose().to_string(),
        step_up_ttl_seconds: ttl_secs,
        redirect_after: format!(
            "{base_url}{redirect_after}{sep}step_up=ready&action={}",
            action.as_str()
        ),
    })
}

async fn record_google_verification_audits(
    tx: &DatabaseTransaction,
    user_id: i64,
    actor_user_id: Option<i64>,
    verified_at: chrono::DateTime<chrono::FixedOffset>,
    ownership_proven: bool,
) -> Result<(), AppError> {
    if account_verification_audits::Model::find_by_target_and_kind(
        tx,
        user_id,
        EventKind::AccountVerified,
    )
    .await?
    .is_none()
    {
        account_verification_audits::Model::record_in_tx(
            tx,
            account_verification_audits::NewAudit {
                target_user_id: user_id,
                event_kind: EventKind::AccountVerified,
                actor_user_id,
                method: VerificationMethod::GoogleOauth,
                source: VerificationSource::GoogleOauth,
                verified_at,
                reason: None,
            },
        )
        .await?;
    }
    if ownership_proven
        && account_verification_audits::Model::find_by_target_and_kind(
            tx,
            user_id,
            EventKind::OwnershipEstablished,
        )
        .await?
        .is_none()
    {
        account_verification_audits::Model::record_in_tx(
            tx,
            account_verification_audits::NewAudit {
                target_user_id: user_id,
                event_kind: EventKind::OwnershipEstablished,
                actor_user_id,
                method: VerificationMethod::GoogleOauth,
                source: VerificationSource::GoogleOauth,
                verified_at,
                reason: None,
            },
        )
        .await?;
    }
    Ok(())
}

/// Unlink the user's linked Google account under an atomic lock, enforcing the last-usable-credential
/// invariant and revoking existing sessions + alerting via email.
///
/// # Errors
/// `Unauthorized`, `OAuthIdentityNotLinked`, `LastCredentialProtected`, `StepUpRequired`/`StepUpInvalid`.
#[allow(clippy::too_many_arguments)]
pub async fn unlink_google_identity(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    current_session_auth_method: &str,
    device_label: Option<&str>,
    step_up_token: Option<&str>,
    preverified_password_user: Option<&users::Model>,
) -> Result<identity::LoginResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = users::Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    let calling = account_sessions::lock_calling_session_in_tx(&tx, session_id).await?;
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    identity::ensure_active_status(locked.account_status()?)?;
    let tx_now = identity::db_now(&tx).await?;
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }

    let Some(linked) = oauth_id_model::Model::find_active_for_user_provider_for_update(
        &tx,
        locked.id,
        oauth_id_model::PROVIDER_GOOGLE,
    )
    .await?
    else {
        return Err(AppError::OAuthIdentityNotLinked);
    };

    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        step_up::StepUpAction::OauthUnlink,
        Some("google"),
        step_up_token,
        preverified_password_user,
    )
    .await?;

    // Atomic last-usable-credential protection across concurrent removals.
    let active_passkeys = user_passkeys::Model::count_active_for_user(&tx, locked.id).await?;
    if locked.password.is_none() && active_passkeys == 0 {
        return Err(AppError::LastCredentialProtected);
    }

    let has_password = locked.password.is_some();
    let replacement_auth_method = if current_session_auth_method
        == user_sessions::AUTH_METHOD_PASSKEY
        || current_session_auth_method == user_sessions::AUTH_METHOD_PASSWORD
        || current_session_auth_method == user_sessions::AUTH_METHOD_PASSWORD_MFA
    {
        current_session_auth_method
    } else if has_password {
        user_sessions::AUTH_METHOD_PASSWORD
    } else {
        user_sessions::AUTH_METHOD_PASSKEY
    };

    linked.revoke_in_tx(&tx, tx_now).await?;
    let next_tv = identity::checked_next_i32(locked.token_version, "token_version")?;
    let mut am = locked.into_active_model();
    am.token_version = Set(next_tv);
    am.updated_at = Set(tx_now);
    let updated_user = am.update(&tx).await?;

    user_sessions::revoke_all_for_user(&tx, updated_user.id, user_sessions::REASON_OAUTH_UNLINKED)
        .await?;
    let new_session = identity::issue_session_in_conn_with_meta(
        &tx,
        ctx,
        updated_user,
        replacement_auth_method,
        device_label,
    )
    .await?;
    account_sessions::repoint_member_in_tx(&tx, &calling, new_session.session_id).await?;
    tx.commit().await?;

    let _ =
        security_alert::enqueue_security_alert(ctx, actor.id, SecurityAlertKind::GoogleUnlinked)
            .await;

    Ok(new_session)
}

/// Complete WebAuthn Passkey step-up (`UV = true`) and mint a single-use `user_step_up_proofs` row.
///
/// Reuses `webauthn` assertion verification while strictly enforcing User Verification (`UV = 1`)
/// and binding the resulting proof to `(user_id, session_id, token_version, action, resource)`.
#[allow(clippy::too_many_arguments)]
pub async fn finish_passkey_step_up(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    action: step_up::StepUpAction,
    resource_scope: Option<&str>,
    challenge_id: uuid::Uuid,
    credential: &webauthn::AuthenticationCredentialPayload,
) -> Result<
    (
        crate::models::_entities::user_step_up_proofs::Model,
        tokens::RawToken,
        u64,
    ),
    AppError,
> {
    let settings = AppSettings::get(ctx)?;
    let (_, passkey_count, has_google, allowed) = step_up::user_allowed_methods(
        ctx,
        &users::Entity::find_by_id(actor.id)
            .one(&ctx.db)
            .await?
            .ok_or(AppError::Unauthorized)?,
        action,
    )
    .await?;
    let _ = (passkey_count, has_google);
    if !allowed.contains(&"passkey") {
        return Err(AppError::StepUpRequired {
            action: action.as_str(),
            allowed_methods: allowed,
            reason: "method_not_allowed_for_action",
        });
    }

    let verified_user =
        webauthn::verify_user_step_up_assertion(ctx, actor.id, actor_tv, challenge_id, credential)
            .await?;
    let resource_hash = step_up::hash_resource_scope(resource_scope);
    step_up::issue_proof_in_conn(
        &ctx.db,
        &settings,
        verified_user.id,
        session_id,
        verified_user.token_version,
        step_up::StepUpMethod::Passkey,
        action,
        resource_hash,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{default_redirect_after, tx_model, validate_safe_redirect_path};

    #[test]
    fn rejected_google_destination_keeps_the_operation_fallback() {
        for (operation, fallback) in [
            ("login", "/events"),
            ("register", "/events"),
            (tx_model::OP_LINK, "/settings/notifications"),
            (tx_model::OP_STEP_UP, "/settings/notifications"),
        ] {
            let default = default_redirect_after(operation);
            assert_eq!(
                validate_safe_redirect_path(Some("/topic-bank/%2e%2e"), default),
                fallback
            );
            assert_eq!(
                validate_safe_redirect_path(Some("/series/abc?view=events"), default),
                "/series/abc?view=events"
            );
        }
    }
}
