//! Local ephemeral OpenID Connect provider on `127.0.0.1` for production-faithful
//! integration testing without outbound network traffic.
//!
//! Features:
//! - Generates real RSA-2048 keys via `aws_lc_rs::rsa::KeyPair` and publishes JWK sets.
//! - Supports signing-key rotation (`rotate_signing_key`, `publish_key`, `remove_key`).
//! - Serves `/.well-known/openid-configuration`, `/jwks`, and `/token`.
//! - Enforces PKCE `S256` verification, client credentials, redirect URI matching, and
//!   single-use authorization code consumption in `POST /token`.
#![allow(dead_code)]

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
};

use aws_lc_rs::{
    rand::SystemRandom,
    rsa::{KeyPair as RsaKeyPair, KeySize},
    signature::{KeyPair, RSA_PKCS1_SHA256},
};
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use base64::{
    engine::general_purpose::{STANDARD as BASE64_STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use chrono::Utc;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::{net::TcpListener, task::JoinHandle};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct MockIdTokenClaimsSpec {
    pub kid: Option<String>,
    pub iss: Option<String>,
    pub sub: String,
    pub aud: Option<Value>,
    pub azp: Option<String>,
    pub nonce: Option<String>,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub hd: Option<String>,
    pub name: Option<String>,
    pub picture: Option<String>,
    pub exp: Option<i64>,
    pub nbf: Option<i64>,
    pub iat: Option<i64>,
    pub auth_time: Option<i64>,
    pub corrupt_signature: bool,
    pub alg_override: Option<String>,
}

impl Default for MockIdTokenClaimsSpec {
    fn default() -> Self {
        let now = Utc::now().timestamp();
        Self {
            kid: None,
            iss: None,
            sub: format!("google-sub-{}", Uuid::new_v4().simple()),
            aud: None,
            azp: None,
            nonce: None,
            email: Some("google-user@gmail.com".to_string()),
            email_verified: Some(true),
            hd: None,
            name: Some("Google Test User".to_string()),
            picture: None,
            exp: Some(now + 600),
            nbf: None,
            iat: Some(now),
            auth_time: Some(now),
            corrupt_signature: false,
            alg_override: None,
        }
    }
}

#[derive(Debug, Clone)]
struct AuthCodeEntry {
    expected_code_challenge: Option<String>,
    expected_redirect_uri: Option<String>,
    claims: MockIdTokenClaimsSpec,
}

struct SigningKey {
    kid: String,
    keypair: RsaKeyPair,
    n_b64: String,
    e_b64: String,
}

impl SigningKey {
    fn generate(kid: impl Into<String>) -> Self {
        let keypair =
            RsaKeyPair::generate(KeySize::Rsa2048).expect("generate ephemeral RSA-2048 test key");
        let n_b64 = URL_SAFE_NO_PAD.encode(
            keypair
                .public_key()
                .modulus()
                .big_endian_without_leading_zero(),
        );
        let e_b64 = URL_SAFE_NO_PAD.encode(
            keypair
                .public_key()
                .exponent()
                .big_endian_without_leading_zero(),
        );
        Self {
            kid: kid.into(),
            keypair,
            n_b64,
            e_b64,
        }
    }

    fn sign_rs256(&self, alg_header: &str, payload: &Value, corrupt: bool) -> String {
        let header = json!({
            "alg": alg_header,
            "typ": "JWT",
            "kid": self.kid,
        });
        let header_b64 =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header).expect("serialize jwt header"));
        let payload_b64 =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(payload).expect("serialize jwt claims"));
        let signing_input = format!("{header_b64}.{payload_b64}");

        let rng = SystemRandom::new();
        let mut sig = vec![0u8; self.keypair.public_modulus_len()];
        self.keypair
            .sign(&RSA_PKCS1_SHA256, &rng, signing_input.as_bytes(), &mut sig)
            .expect("sign test RS256 ID token");
        if corrupt && !sig.is_empty() {
            sig[0] ^= 0xff;
        }
        format!("{signing_input}.{}", URL_SAFE_NO_PAD.encode(&sig))
    }
}

struct MockOidcInner {
    issuer: String,
    expected_client_id: String,
    expected_client_secret: String,
    active_kid: Mutex<String>,
    keys: Mutex<HashMap<String, Arc<SigningKey>>>,
    codes: Mutex<HashMap<String, AuthCodeEntry>>,
    forced_token_error: Mutex<Option<(StatusCode, String)>>,
    discovery_hits: AtomicUsize,
    jwks_hits: AtomicUsize,
    token_hits: AtomicUsize,
}

#[derive(Clone)]
pub struct MockOidcServer {
    inner: Arc<MockOidcInner>,
    server_handle: Arc<JoinHandle<()>>,
}

impl Drop for MockOidcServer {
    fn drop(&mut self) {
        if Arc::strong_count(&self.server_handle) == 1 {
            self.server_handle.abort();
        }
    }
}

impl MockOidcServer {
    pub async fn start(client_id: &str, client_secret: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral 127.0.0.1 OIDC listener");
        let addr = listener.local_addr().expect("mock OIDC local addr");
        let issuer = format!("http://{addr}");

        let key1 = Arc::new(SigningKey::generate("k1"));
        let mut keys = HashMap::new();
        keys.insert("k1".to_string(), key1);

        let inner = Arc::new(MockOidcInner {
            issuer,
            expected_client_id: client_id.to_string(),
            expected_client_secret: client_secret.to_string(),
            active_kid: Mutex::new("k1".to_string()),
            keys: Mutex::new(keys),
            codes: Mutex::new(HashMap::new()),
            forced_token_error: Mutex::new(None),
            discovery_hits: AtomicUsize::new(0),
            jwks_hits: AtomicUsize::new(0),
            token_hits: AtomicUsize::new(0),
        });

        let app = Router::new()
            .route("/.well-known/openid-configuration", get(discovery_handler))
            .route("/jwks", get(jwks_handler))
            .route("/token", post(token_handler))
            .with_state(Arc::clone(&inner));

        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self {
            inner,
            server_handle: Arc::new(handle),
        }
    }

    #[must_use]
    pub fn issuer(&self) -> &str {
        &self.inner.issuer
    }

    #[must_use]
    pub fn discovery_url(&self) -> String {
        format!("{}/.well-known/openid-configuration", self.inner.issuer)
    }

    #[must_use]
    pub fn jwks_url(&self) -> String {
        format!("{}/jwks", self.inner.issuer)
    }

    #[must_use]
    pub fn authorization_endpoint(&self) -> String {
        format!("{}/authorize", self.inner.issuer)
    }

    #[must_use]
    pub fn token_endpoint(&self) -> String {
        format!("{}/token", self.inner.issuer)
    }

    pub fn rotate_signing_key(&self, new_kid: &str, keep_previous: bool) {
        let next = Arc::new(SigningKey::generate(new_kid));
        {
            let mut keys = self.inner.keys.lock().unwrap();
            if !keep_previous {
                keys.clear();
            }
            keys.insert(new_kid.to_string(), next);
        }
        *self.inner.active_kid.lock().unwrap() = new_kid.to_string();
    }

    pub fn set_forced_token_error(&self, err: Option<(StatusCode, &str)>) {
        *self.inner.forced_token_error.lock().unwrap() = err.map(|(s, m)| (s, m.to_string()));
    }

    pub fn issue_code(
        &self,
        expected_code_challenge: Option<&str>,
        expected_redirect_uri: Option<&str>,
        claims: MockIdTokenClaimsSpec,
    ) -> String {
        let code = format!("auth-code-{}", Uuid::new_v4().simple());
        self.inner.codes.lock().unwrap().insert(
            code.clone(),
            AuthCodeEntry {
                expected_code_challenge: expected_code_challenge.map(ToString::to_string),
                expected_redirect_uri: expected_redirect_uri.map(ToString::to_string),
                claims,
            },
        );
        code
    }

    #[must_use]
    pub fn jwks_hits(&self) -> usize {
        self.inner.jwks_hits.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn token_hits(&self) -> usize {
        self.inner.token_hits.load(Ordering::SeqCst)
    }
}

async fn discovery_handler(State(state): State<Arc<MockOidcInner>>) -> impl IntoResponse {
    state.discovery_hits.fetch_add(1, Ordering::SeqCst);
    Json(json!({
        "issuer": state.issuer,
        "authorization_endpoint": format!("{}/authorize", state.issuer),
        "token_endpoint": format!("{}/token", state.issuer),
        "jwks_uri": format!("{}/jwks", state.issuer),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256"],
        "code_challenge_methods_supported": ["S256"]
    }))
}

async fn jwks_handler(State(state): State<Arc<MockOidcInner>>) -> impl IntoResponse {
    state.jwks_hits.fetch_add(1, Ordering::SeqCst);
    let keys = state.keys.lock().unwrap();
    let jwks: Vec<Value> = keys
        .values()
        .map(|k| {
            json!({
                "kty": "RSA",
                "use": "sig",
                "alg": "RS256",
                "kid": k.kid,
                "n": k.n_b64,
                "e": k.e_b64,
            })
        })
        .collect();
    Json(json!({ "keys": jwks }))
}

fn decode_basic_auth(headers: &HeaderMap) -> Option<(String, String)> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let encoded = raw.strip_prefix("Basic ")?;
    let bytes = BASE64_STANDARD.decode(encoded.trim()).ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    let (id, secret) = decoded.split_once(':')?;
    let id = url_decode_form_value(id);
    let secret = url_decode_form_value(secret);
    Some((id, secret))
}

fn url_decode_form_value(raw: &str) -> String {
    reqwest::Url::parse(&format!("http://dummy.local/?v={raw}"))
        .ok()
        .and_then(|u| u.query_pairs().next().map(|(_, v)| v.into_owned()))
        .unwrap_or_else(|| raw.to_string())
}

async fn token_handler(
    State(state): State<Arc<MockOidcInner>>,
    headers: HeaderMap,
    body: String,
) -> impl IntoResponse {
    state.token_hits.fetch_add(1, Ordering::SeqCst);

    if let Some((status, error_code)) = state.forced_token_error.lock().unwrap().clone() {
        return (status, Json(json!({ "error": error_code }))).into_response();
    }

    let form: HashMap<String, String> = reqwest::Url::parse(&format!("http://dummy.local/?{body}"))
        .map(|u| {
            u.query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect()
        })
        .unwrap_or_default();

    let (client_id, client_secret) = decode_basic_auth(&headers).unwrap_or_else(|| {
        (
            form.get("client_id").cloned().unwrap_or_default(),
            form.get("client_secret").cloned().unwrap_or_default(),
        )
    });
    if client_id != state.expected_client_id || client_secret != state.expected_client_secret {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid_client" })),
        )
            .into_response();
    }

    let Some(code) = form.get("code") else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_request" })),
        )
            .into_response();
    };
    let Some(entry) = state.codes.lock().unwrap().remove(code) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        )
            .into_response();
    };

    if let Some(ref expected_redirect) = entry.expected_redirect_uri {
        let actual_redirect = form.get("redirect_uri").map(String::as_str).unwrap_or("");
        if actual_redirect != expected_redirect {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid_grant", "detail": "redirect_uri_mismatch" })),
            )
                .into_response();
        }
    }

    if let Some(ref expected_challenge) = entry.expected_code_challenge {
        let verifier = form.get("code_verifier").map(String::as_str).unwrap_or("");
        let actual_challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        if &actual_challenge != expected_challenge {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "invalid_grant", "detail": "pkce_mismatch" })),
            )
                .into_response();
        }
    }

    let spec = entry.claims;
    let active_kid = state.active_kid.lock().unwrap().clone();
    let target_kid = spec.kid.clone().unwrap_or(active_kid);
    let key = {
        let keys = state.keys.lock().unwrap();
        keys.get(&target_kid)
            .cloned()
            .unwrap_or_else(|| Arc::new(SigningKey::generate(target_kid)))
    };

    let mut payload = serde_json::Map::new();
    payload.insert(
        "iss".to_string(),
        Value::String(spec.iss.unwrap_or_else(|| state.issuer.clone())),
    );
    payload.insert("sub".to_string(), Value::String(spec.sub));
    payload.insert(
        "aud".to_string(),
        spec.aud
            .unwrap_or_else(|| Value::String(state.expected_client_id.clone())),
    );
    if let Some(azp) = spec.azp {
        payload.insert("azp".to_string(), Value::String(azp));
    }
    if let Some(nonce) = spec.nonce {
        payload.insert("nonce".to_string(), Value::String(nonce));
    }
    if let Some(email) = spec.email {
        payload.insert("email".to_string(), Value::String(email));
    }
    if let Some(email_verified) = spec.email_verified {
        payload.insert("email_verified".to_string(), Value::Bool(email_verified));
    }
    if let Some(hd) = spec.hd {
        payload.insert("hd".to_string(), Value::String(hd));
    }
    if let Some(name) = spec.name {
        payload.insert("name".to_string(), Value::String(name));
    }
    if let Some(picture) = spec.picture {
        payload.insert("picture".to_string(), Value::String(picture));
    }
    if let Some(exp) = spec.exp {
        payload.insert("exp".to_string(), json!(exp));
    }
    if let Some(nbf) = spec.nbf {
        payload.insert("nbf".to_string(), json!(nbf));
    }
    if let Some(iat) = spec.iat {
        payload.insert("iat".to_string(), json!(iat));
    }
    if let Some(auth_time) = spec.auth_time {
        payload.insert("auth_time".to_string(), json!(auth_time));
    }

    let alg = spec.alg_override.as_deref().unwrap_or("RS256");
    let id_token = key.sign_rs256(alg, &Value::Object(payload), spec.corrupt_signature);

    (
        StatusCode::OK,
        Json(json!({
            "access_token": format!("mock-access-{}", Uuid::new_v4().simple()),
            "token_type": "Bearer",
            "expires_in": 3600,
            "id_token": id_token
        })),
    )
        .into_response()
}
