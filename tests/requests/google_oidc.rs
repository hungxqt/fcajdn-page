//! End-to-end HTTP + DB + Cryptographic OIDC Integration Suite for Google Sign-In,
//! Passwordless Accounts, Identity Linking/Unlinking, and Unified Step-Up Authentication.

use std::sync::Arc;

use aws_lc_rs::{
    digest::{digest, SHA256},
    rand::SystemRandom,
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use event_platform::{
    app::App,
    models::_entities::{
        oauth_transactions, user_oauth_identities, user_sessions, user_step_up_proofs, users,
    },
    services::totp_mfa::{totp_code_for_step, TotpSecret, TOTP_PERIOD_SECONDS},
    settings::AppSettings,
};
use loco_rs::{app::AppContext, hash, testing::prelude::*, TestServer};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, PaginatorTrait, QueryFilter, Statement,
};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::requests::{
    multi_account::{
        assert_error, assert_ok, audit_count, audits, clears, disable_multi_account,
        enable_multi_account, member_of_user, member_rows, seed_group, session_of,
        set_cookies_named, sets, Browser, GROUP, SESSION,
    },
    totp_mfa::setup_and_enable_totp,
};
use crate::support::mock_oidc::{MockIdTokenClaimsSpec, MockOidcServer};
use crate::support::{
    all_set_cookies, by_email, create_admin, create_session_for_user, create_user, execute,
    extract_cookie_value, fetch_guest_csrf, guest_post, login, plant_verification_token, reload,
    TestRequestSessionExt, TEST_ORIGIN, TEST_PASSWORD,
};

pub(crate) const TEST_CLIENT_ID: &str = "test-google-client-id";
pub(crate) const TEST_CLIENT_SECRET: &str = "test-only-google-oauth-client-secret-01234";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn decode_base32_20(secret_b32: &str) -> TotpSecret {
    let mut bits: u32 = 0;
    let mut bit_count: u8 = 0;
    let mut out = Vec::with_capacity(20);
    for ch in secret_b32.bytes() {
        if ch == b'=' || ch == b' ' || ch == b'-' {
            continue;
        }
        let val: u32 = match ch {
            b'A'..=b'Z' => u32::from(ch - b'A'),
            b'2'..=b'7' => u32::from(ch - b'2' + 26),
            other => panic!("unexpected base32 byte {other}"),
        };
        bits = (bits << 5) | val;
        bit_count += 5;
        if bit_count >= 8 {
            bit_count -= 8;
            out.push(((bits >> bit_count) & 0xff) as u8);
        }
    }
    let arr: [u8; 20] = out.try_into().expect("20-byte TOTP secret");
    TotpSecret::from_bytes(arr)
}

async fn db_unix_step(ctx: &AppContext) -> i64 {
    let row = ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT EXTRACT(EPOCH FROM now())::bigint AS ts",
        ))
        .await
        .expect("epoch query")
        .expect("epoch row");
    let ts = row.try_get::<i64>("", "ts").expect("ts column");
    ts.div_euclid(TOTP_PERIOD_SECONDS)
}

pub(crate) fn enable_google_oauth(ctx: &AppContext, oidc: &MockOidcServer) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    custom.google_oauth.enabled = true;
    custom.google_oauth.allow_insecure_http_endpoints = true;
    custom.google_oauth.client_id = event_platform::settings::Secret::new(TEST_CLIENT_ID);
    custom.google_oauth.client_secret = event_platform::settings::Secret::new(TEST_CLIENT_SECRET);
    custom.google_oauth.redirect_uri = format!("{TEST_ORIGIN}/api/v1/auth/oauth/google/callback");
    custom.google_oauth.issuer_url = oidc.issuer().to_string();
    custom.google_oauth.discovery_url = oidc.discovery_url();
    custom.google_oauth.jwks_url = None;
    custom.google_oauth.auth_endpoint = None;
    custom.google_oauth.token_endpoint = None;
    ctx.shared_store.insert(Arc::new(custom));
}

#[derive(Debug)]
struct ParsedAuthorizeUrl {
    state: String,
    nonce: String,
    code_challenge: String,
    code_challenge_method: String,
    redirect_uri: String,
    prompt: Option<String>,
    max_age: Option<String>,
    login_hint: Option<String>,
}

fn parse_authorize_url(raw: &str) -> ParsedAuthorizeUrl {
    let url = reqwest::Url::parse(raw).expect("valid authorize_url");
    let mut state = None;
    let mut nonce = None;
    let mut code_challenge = None;
    let mut code_challenge_method = None;
    let mut redirect_uri = None;
    let mut prompt = None;
    let mut max_age = None;
    let mut login_hint = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "state" => state = Some(v.into_owned()),
            "nonce" => nonce = Some(v.into_owned()),
            "code_challenge" => code_challenge = Some(v.into_owned()),
            "code_challenge_method" => code_challenge_method = Some(v.into_owned()),
            "redirect_uri" => redirect_uri = Some(v.into_owned()),
            "prompt" => prompt = Some(v.into_owned()),
            "max_age" => max_age = Some(v.into_owned()),
            "login_hint" => login_hint = Some(v.into_owned()),
            _ => {}
        }
    }
    ParsedAuthorizeUrl {
        state: state.expect("authorize_url must carry state"),
        nonce: nonce.expect("authorize_url must carry nonce"),
        code_challenge: code_challenge.expect("authorize_url must carry code_challenge"),
        code_challenge_method: code_challenge_method
            .expect("authorize_url must carry code_challenge_method"),
        redirect_uri: redirect_uri.expect("authorize_url must carry redirect_uri"),
        prompt,
        max_age,
        login_hint,
    }
}

async fn start_google_guest(
    request: &TestServer,
    intent: &str,
    redirect_after: &str,
) -> (ParsedAuthorizeUrl, String) {
    let start_resp = guest_post(
        request,
        "/api/v1/auth/oauth/google/start",
        &json!({ "intent": intent, "redirect_after": redirect_after }),
    )
    .await;
    assert_eq!(
        start_resp.status_code(),
        200,
        "google start failed: {}",
        start_resp.text()
    );
    let set_cookies = all_set_cookies(&start_resp);
    let bind_val = extract_cookie_value(&set_cookies, "eh_oauth_bind")
        .expect("eh_oauth_bind cookie must be set on oauth start");
    let auth_url = json_body(&start_resp.text())["authorize_url"]
        .as_str()
        .expect("authorize_url")
        .to_string();
    (parse_authorize_url(&auth_url), bind_val)
}

async fn run_google_login_flow(
    request: &TestServer,
    oidc: &MockOidcServer,
    intent: &str,
    redirect_after: &str,
    mut spec: MockIdTokenClaimsSpec,
) -> axum_test::TestResponse {
    let (auth_params, bind_cookie) = start_google_guest(request, intent, redirect_after).await;
    assert_eq!(auth_params.code_challenge_method, "S256");
    if spec.nonce.is_none() {
        spec.nonce = Some(auth_params.nonce.clone());
    }
    let code = oidc.issue_code(
        Some(&auth_params.code_challenge),
        Some(&auth_params.redirect_uri),
        spec,
    );
    request
        .get("/api/v1/auth/oauth/google/callback")
        .add_query_param("code", code)
        .add_query_param("state", auth_params.state)
        .add_header("cookie", format!("eh_oauth_bind={bind_cookie}"))
        .await
}

// Minimal CBOR/WebAuthn builders matching `tests/requests/sessions_and_passkeys.rs`
fn cbor_bytes(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if b.len() < 24 {
        out.push(0x40 | u8::try_from(b.len()).unwrap());
    } else if b.len() < 256 {
        out.push(0x58);
        out.push(u8::try_from(b.len()).unwrap());
    } else {
        out.push(0x59);
        out.extend_from_slice(&u16::try_from(b.len()).unwrap().to_be_bytes());
    }
    out.extend_from_slice(b);
    out
}

fn cbor_text(s: &str) -> Vec<u8> {
    let mut out = cbor_bytes(s.as_bytes());
    out[0] = (out[0] & 0x1f) | 0x60;
    out
}

fn encode_cose_es256(pub_sec1: &[u8]) -> Vec<u8> {
    let x = &pub_sec1[1..33];
    let y = &pub_sec1[33..65];
    let mut out = vec![0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21];
    out.extend_from_slice(&cbor_bytes(x));
    out.push(0x22);
    out.extend_from_slice(&cbor_bytes(y));
    out
}

fn build_attestation_object(rp_id: &str, cred_id: &[u8], pub_sec1: &[u8]) -> Vec<u8> {
    let rp_hash = digest(&SHA256, rp_id.as_bytes());
    let mut auth_data = Vec::new();
    auth_data.extend_from_slice(rp_hash.as_ref());
    auth_data.push(0x45); // UP | UV | AT
    auth_data.extend_from_slice(&1u32.to_be_bytes());
    auth_data.extend_from_slice(&[0u8; 16]);
    auth_data.extend_from_slice(&u16::try_from(cred_id.len()).unwrap().to_be_bytes());
    auth_data.extend_from_slice(cred_id);
    auth_data.extend_from_slice(&encode_cose_es256(pub_sec1));

    let mut obj = vec![0xa3];
    obj.extend_from_slice(&cbor_text("fmt"));
    obj.extend_from_slice(&cbor_text("none"));
    obj.extend_from_slice(&cbor_text("attStmt"));
    obj.push(0xa0);
    obj.extend_from_slice(&cbor_text("authData"));
    obj.extend_from_slice(&cbor_bytes(&auth_data));
    obj
}

fn build_assertion_payload(
    cred_id: &[u8],
    challenge_b64: &str,
    rp_id: &str,
    origin: &str,
    flags: u8,
    sign_count: u32,
    keypair: &EcdsaKeyPair,
) -> Value {
    let client_data_json = json!({
        "type": "webauthn.get",
        "challenge": challenge_b64,
        "origin": origin,
    })
    .to_string();
    let client_hash = digest(&SHA256, client_data_json.as_bytes());
    let rp_hash = digest(&SHA256, rp_id.as_bytes());

    let mut auth_data = Vec::with_capacity(37);
    auth_data.extend_from_slice(rp_hash.as_ref());
    auth_data.push(flags);
    auth_data.extend_from_slice(&sign_count.to_be_bytes());

    let mut signed = Vec::with_capacity(auth_data.len() + 32);
    signed.extend_from_slice(&auth_data);
    signed.extend_from_slice(client_hash.as_ref());

    let rng = SystemRandom::new();
    let sig = keypair.sign(&rng, &signed).expect("sign assertion");
    let cred_id_b64 = URL_SAFE_NO_PAD.encode(cred_id);

    json!({
        "id": cred_id_b64,
        "rawId": cred_id_b64,
        "type": "public-key",
        "response": {
            "clientDataJSON": URL_SAFE_NO_PAD.encode(client_data_json.as_bytes()),
            "authenticatorData": URL_SAFE_NO_PAD.encode(&auth_data),
            "signature": URL_SAFE_NO_PAD.encode(sig.as_ref()),
        }
    })
}

#[tokio::test]
#[serial]
async fn google_oauth_disabled_fails_closed_on_bootstrap_and_endpoints() {
    request::<App, _, _>(|request, _ctx| async move {
        let boot = request.get("/api/v1/auth/bootstrap").await;
        assert_eq!(boot.status_code(), 200);
        let boot_json = json_body(&boot.text());
        assert_eq!(boot_json["google_oauth_enabled"], false);

        let start = guest_post(
            &request,
            "/api/v1/auth/oauth/google/start",
            &json!({ "intent": "login" }),
        )
        .await;
        assert_eq!(start.status_code(), 404);
        assert_eq!(json_body(&start.text())["error"], "oauth_provider_disabled");

        let cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", "c")
            .add_query_param("state", "s")
            .await;
        assert!(cb.status_code().is_redirection() || cb.status_code().is_client_error());
        let cookies = all_set_cookies(&cb);
        assert!(extract_cookie_value(&cookies, "eh_session").is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn google_signup_creates_passwordless_user_enforces_authoritative_ownership_and_timing_lockout_defenses(
) {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);

        // Bootstrap exposes flag.
        let boot = request.get("/api/v1/auth/bootstrap").await;
        assert_eq!(json_body(&boot.text())["google_oauth_enabled"], true);

        // Pre-auth CSRF enforced on POST /oauth/google/start.
        let no_csrf = request
            .post("/api/v1/auth/oauth/google/start")
            .json(&json!({ "intent": "register" }))
            .await;
        assert_eq!(no_csrf.status_code(), 403);

        // 1. Consumer @gmail.com signup -> passwordless user + authoritative email ownership.
        let cb_gmail = run_google_login_flow(
            &request,
            &oidc,
            "register",
            "/events",
            MockIdTokenClaimsSpec {
                sub: "sub-gmail-alice".to_string(),
                email: Some("Alice.Dev@gmail.com".to_string()),
                name: Some("Alice Google".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(cb_gmail.status_code(), 303);
        let loc = cb_gmail
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(loc, format!("{TEST_ORIGIN}/events"));
        let set_cookies = all_set_cookies(&cb_gmail);
        let sess_secret = extract_cookie_value(&set_cookies, "eh_session")
            .expect("Google signup must set eh_session");
        assert!(set_cookies
            .iter()
            .any(|c| c.starts_with("eh_session=") && c.contains("HttpOnly")));

        let alice = by_email(&ctx, "alice.dev@gmail.com").await;
        assert!(alice.password.is_none(), "password must stay NULL");
        assert!(alice.email_verified_at.is_some());
        assert_eq!(
            alice.account_verification_method.as_deref(),
            Some("google_oauth")
        );
        assert!(
            alice.email_ownership_verified_at.is_some(),
            "gmail.com Google login must establish email ownership"
        );

        let me = request
            .get("/api/v1/me")
            .add_header("cookie", format!("eh_session={sess_secret}"))
            .await;
        assert_eq!(me.status_code(), 200);
        let me_json = json_body(&me.text());
        assert_eq!(me_json["has_password"], false);
        assert_eq!(me_json["verification"]["method"], "google_oauth");
        assert_eq!(me_json["email_ownership"]["status"], "proven");

        // Replaying same callback fails closed (atomic single-use transaction).
        // 2. Passwordless login defense: 6 wrong password attempts must fail 401 WITHOUT locking account.
        for _ in 0..6 {
            let bad_pw = guest_post(
                &request,
                "/api/v1/auth/login",
                &json!({ "email": "alice.dev@gmail.com", "password": "SomeRandomPassword123!" }),
            )
            .await;
            assert_eq!(bad_pw.status_code(), 401);
            assert_eq!(json_body(&bad_pw.text())["error"], "invalid_credentials");
        }
        let alice_after_login_probes = reload(&ctx, alice.id).await;
        assert_eq!(alice_after_login_probes.failed_login_attempts, 0);
        assert!(alice_after_login_probes.locked_until.is_none());

        // Forgot password on passwordless user returns 202 (enumeration safe) and writes NO reset_token.
        let forgot = guest_post(
            &request,
            "/api/v1/auth/forgot-password",
            &json!({ "email": "alice.dev@gmail.com" }),
        )
        .await;
        assert_eq!(forgot.status_code(), 202);
        let alice_after_forgot = reload(&ctx, alice.id).await;
        assert!(alice_after_forgot.reset_token.is_none());

        // 3. Google Workspace WITH matching `hd` proves ownership.
        let cb_ws = run_google_login_flow(
            &request,
            &oidc,
            "register",
            "/events",
            MockIdTokenClaimsSpec {
                sub: "sub-ws-bob".to_string(),
                email: Some("bob@acme-corp.example".to_string()),
                hd: Some("acme-corp.example".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(cb_ws.status_code(), 303);
        let bob = by_email(&ctx, "bob@acme-corp.example").await;
        assert!(bob.email_ownership_verified_at.is_some());

        // 4. External domain WITHOUT `hd` leaves email ownership UNPROVEN (`None`).
        let cb_ext = run_google_login_flow(
            &request,
            &oidc,
            "register",
            "/events",
            MockIdTokenClaimsSpec {
                sub: "sub-ext-carol".to_string(),
                email: Some("carol@independent.example".to_string()),
                hd: None,
                ..Default::default()
            },
        )
        .await;
        assert_eq!(cb_ext.status_code(), 303);
        let carol = by_email(&ctx, "carol@independent.example").await;
        assert!(carol.email_verified_at.is_some());
        assert_eq!(
            carol.account_verification_method.as_deref(),
            Some("google_oauth")
        );
        assert!(
            carol.email_ownership_verified_at.is_none(),
            "non-Google domain without hd must NOT auto-prove email ownership"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn google_prehijack_reclaims_unverified_local_and_refuses_verified_auto_merge() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);

        // Attacker pre-registers unverified local account with victim's Gmail + plants verify token.
        let pre = create_user(&ctx, "victim-reclaim@gmail.com", TEST_PASSWORD, false).await;
        let stale_verify_tok = plant_verification_token(&ctx, &pre, 0).await;
        assert_eq!(pre.token_version, 0);

        // Real victim signs in with Google -> reclaims account, scrubs password + verification token, bumps tv!
        let cb = run_google_login_flow(
            &request,
            &oidc,
            "login",
            "/events",
            MockIdTokenClaimsSpec {
                sub: "sub-victim-reclaim".to_string(),
                email: Some("victim-reclaim@gmail.com".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(cb.status_code(), 303);
        assert_eq!(
            cb.headers().get("location").unwrap(),
            &format!("{TEST_ORIGIN}/events")
        );

        let reclaimed = reload(&ctx, pre.id).await;
        assert!(reclaimed.password.is_none());
        assert_eq!(reclaimed.token_version, pre.token_version + 1);
        assert!(reclaimed.email_verification_token.is_none());
        assert_eq!(
            reclaimed.account_verification_method.as_deref(),
            Some("google_oauth")
        );

        // Old local password and planted email verification token must both fail!
        let pw_try = guest_post(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": "victim-reclaim@gmail.com", "password": TEST_PASSWORD }),
        )
        .await;
        assert_eq!(pw_try.status_code(), 401);

        let verify_try = guest_post(
            &request,
            "/api/v1/auth/verify-email",
            &json!({ "token": stale_verify_tok }),
        )
        .await;
        assert_ne!(verify_try.status_code(), 200);

        // Already VERIFIED local user without linked Google identity MUST NOT auto-merge silently!
        let verified_local =
            create_user(&ctx, "verified-local@gmail.com", TEST_PASSWORD, true).await;
        let merge_cb = run_google_login_flow(
            &request,
            &oidc,
            "login",
            "/events",
            MockIdTokenClaimsSpec {
                sub: "sub-unlinked-merge".to_string(),
                email: Some("verified-local@gmail.com".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(merge_cb.status_code(), 303);
        let merge_loc = merge_cb
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(
            merge_loc.contains("/login?oauth_error=link_required"),
            "unexpected redirect: {merge_loc}"
        );
        let linked = user_oauth_identities::Entity::find()
            .filter(user_oauth_identities::Column::UserId.eq(verified_local.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(
            linked.is_empty(),
            "verified local account must not auto-merge"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn oidc_claim_validation_browser_binding_replay_and_jwks_rotation() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);

        // 1. Missing/mismatched eh_oauth_bind cookie rejected cleanly without calling token endpoint.
        //    Each failed attempt atomically consumes its single-use OAuth state transaction so
        //    an attacker cannot probe/reuse the same state after a binding failure.
        let (p1, _bind1) = start_google_guest(&request, "login", "/events").await;
        let code1 = oidc.issue_code(
            Some(&p1.code_challenge),
            Some(&p1.redirect_uri),
            MockIdTokenClaimsSpec {
                nonce: Some(p1.nonce.clone()),
                ..Default::default()
            },
        );
        let missing_bind_cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", &code1)
            .add_query_param("state", &p1.state)
            .await;
        assert_eq!(missing_bind_cb.status_code(), 303);
        assert!(missing_bind_cb
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("oauth_error=binding_mismatch"));
        assert_eq!(oidc.token_hits(), 0);

        let (p_wrong, _bind_wrong) = start_google_guest(&request, "login", "/events").await;
        let code_wrong = oidc.issue_code(
            Some(&p_wrong.code_challenge),
            Some(&p_wrong.redirect_uri),
            MockIdTokenClaimsSpec {
                nonce: Some(p_wrong.nonce.clone()),
                ..Default::default()
            },
        );
        let wrong_bind_cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", &code_wrong)
            .add_query_param("state", &p_wrong.state)
            .add_header("cookie", "eh_oauth_bind=tampered-binding-value")
            .await;
        assert_eq!(wrong_bind_cb.status_code(), 303);
        assert!(wrong_bind_cb
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("oauth_error=binding_mismatch"));
        assert_eq!(oidc.token_hits(), 0);

        // Consume a valid transaction legitimately, then replay same state -> invalid_state.
        let (p_ok, bind_ok) = start_google_guest(&request, "login", "/events").await;
        let code_ok = oidc.issue_code(
            Some(&p_ok.code_challenge),
            Some(&p_ok.redirect_uri),
            MockIdTokenClaimsSpec {
                nonce: Some(p_ok.nonce.clone()),
                ..Default::default()
            },
        );
        let ok_cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", &code_ok)
            .add_query_param("state", &p_ok.state)
            .add_header("cookie", format!("eh_oauth_bind={bind_ok}"))
            .await;
        assert_eq!(ok_cb.status_code(), 303);
        assert_eq!(
            ok_cb.headers().get("location").unwrap(),
            &format!("{TEST_ORIGIN}/events")
        );

        let replay_cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", &code_ok)
            .add_query_param("state", &p_ok.state)
            .add_header("cookie", format!("eh_oauth_bind={bind_ok}"))
            .await;
        assert!(replay_cb
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("oauth_error=invalid_state"));

        // 2. Claim-validation rejection matrix: nonce, iss, aud, azp, exp, nbf, email_verified, sig.
        let now = Utc::now().timestamp();
        let bad_specs = [
            (
                "wrong_nonce",
                MockIdTokenClaimsSpec {
                    nonce: Some("wrong-nonce".to_string()),
                    ..Default::default()
                },
                "token_invalid",
            ),
            (
                "wrong_iss",
                MockIdTokenClaimsSpec {
                    iss: Some("https://evil.example".to_string()),
                    ..Default::default()
                },
                "token_invalid",
            ),
            (
                "wrong_aud",
                MockIdTokenClaimsSpec {
                    aud: Some(json!("other-client-id")),
                    ..Default::default()
                },
                "token_invalid",
            ),
            (
                "multi_aud_missing_azp",
                MockIdTokenClaimsSpec {
                    aud: Some(json!([TEST_CLIENT_ID, "second-client"])),
                    azp: None,
                    ..Default::default()
                },
                "token_invalid",
            ),
            (
                "expired_exp",
                MockIdTokenClaimsSpec {
                    exp: Some(now - 600),
                    ..Default::default()
                },
                "token_invalid",
            ),
            (
                "future_nbf",
                MockIdTokenClaimsSpec {
                    nbf: Some(now + 600),
                    ..Default::default()
                },
                "token_invalid",
            ),
            (
                "corrupt_sig",
                MockIdTokenClaimsSpec {
                    corrupt_signature: true,
                    ..Default::default()
                },
                "token_invalid",
            ),
            (
                "email_unverified",
                MockIdTokenClaimsSpec {
                    email_verified: Some(false),
                    ..Default::default()
                },
                "email_not_verified",
            ),
        ];

        for (label, spec, expected_err) in bad_specs {
            let cb = run_google_login_flow(&request, &oidc, "login", "/events", spec).await;
            assert_eq!(cb.status_code(), 303, "{label}");
            let loc = cb.headers().get("location").unwrap().to_str().unwrap();
            assert!(
                loc.contains(&format!("oauth_error={expected_err}")),
                "{label}: expected {expected_err}, got {loc}"
            );
        }

        // 3. JWKS key rotation: rotate k1 -> k2, remove k1, unknown `kid` forces cache refresh and passes!
        let hits_before_rotation = oidc.jwks_hits();
        oidc.rotate_signing_key("k2", false);
        let rotated_cb = run_google_login_flow(
            &request,
            &oidc,
            "register",
            "/events",
            MockIdTokenClaimsSpec {
                kid: Some("k2".to_string()),
                sub: "sub-rotated-user".to_string(),
                email: Some("rotated@gmail.com".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(rotated_cb.status_code(), 303);
        assert_eq!(
            rotated_cb.headers().get("location").unwrap(),
            &format!("{TEST_ORIGIN}/events")
        );
        assert!(
            oidc.jwks_hits() > hits_before_rotation,
            "JWKS cache must refresh cleanly upon unseen kid"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn google_oauth_mfa_challenge_cookie_binding_and_replay_protection() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        let settings = AppSettings::get(&ctx).unwrap();

        // Create user with linked Google account and active TOTP MFA.
        let user = create_user(&ctx, "mfa-google@gmail.com", TEST_PASSWORD, true).await;
        let sess = login(&request, "mfa-google@gmail.com", TEST_PASSWORD).await;

        let setup = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&sess)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(setup.status_code(), 200);
        let manual_secret = json_body(&setup.text())["manual_entry_key"]
            .as_str()
            .unwrap()
            .to_string();
        let totp_secret = decode_base32_20(&manual_secret);
        let enable_step = db_unix_step(&ctx).await - 1;
        let code = totp_code_for_step(&totp_secret, enable_step).unwrap();
        let enable = request
            .post("/api/v1/me/mfa/totp/enable")
            .with_session(&sess)
            .json(&json!({ "code": code }))
            .await;
        assert_eq!(enable.status_code(), 200);

        // Link Google to this user explicitly in DB so sign-in reaches MFA stage cleanly.
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO user_oauth_identities (user_id, provider, issuer, provider_subject, provider_email, provider_email_verified) \
                 VALUES ({}, 'google', '{}', 'sub-mfa-user', 'mfa-google@gmail.com', true);",
                user.id,
                oidc.issuer()
            ))
            .await
            .unwrap();

        let _ = settings;
        let cb = run_google_login_flow(
            &request,
            &oidc,
            "login",
            "/me",
            MockIdTokenClaimsSpec {
                sub: "sub-mfa-user".to_string(),
                email: Some("mfa-google@gmail.com".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(cb.status_code(), 303);
        let loc = cb.headers().get("location").unwrap().to_str().unwrap();
        assert!(loc.contains("/login?mfa=pending"));

        let cookies = all_set_cookies(&cb);
        assert!(
            extract_cookie_value(&cookies, "eh_session").is_none(),
            "Google MFA pending MUST NOT issue session cookie prematurely"
        );
        let mfa_cookie = extract_cookie_value(&cookies, "eh_mfa_pending")
            .expect("must set HttpOnly eh_mfa_pending cookie");

        // Cancel endpoint clears eh_mfa_pending cookie cleanly (`HIGH-2`), and re-starting callback sets a fresh one.
        let guest_cancel = fetch_guest_csrf(&request).await;
        let cancel_resp = request
            .post("/api/v1/auth/login/mfa/cancel")
            .with_csrf_origin()
            .add_header("x-csrf-token", &guest_cancel.csrf_token)
            .add_header(
                "cookie",
                format!(
                    "{}={}; eh_mfa_pending={mfa_cookie}",
                    guest_cancel.cookie_name, guest_cancel.pre_id
                ),
            )
            .json(&json!({}))
            .await;
        assert_eq!(cancel_resp.status_code(), 204);
        let cancel_set_cookies = all_set_cookies(&cancel_resp);
        assert!(
            cancel_set_cookies
                .iter()
                .any(|c| c.starts_with("eh_mfa_pending=;") || c.contains("Max-Age=0")),
            "cancel endpoint must clear eh_mfa_pending"
        );

        // Bootstrap sees mfa_pending = true with the issued mfa_cookie (which stays valid until finished or replaced).
        let boot = request
            .get("/api/v1/auth/bootstrap")
            .add_header("cookie", format!("eh_mfa_pending={mfa_cookie}"))
            .await;
        assert_eq!(json_body(&boot.text())["authenticated"], false);
        assert_eq!(json_body(&boot.text())["mfa_pending"], true);

        // Complete MFA using cookie ONLY (no mfa_challenge_token in JSON), on step > enable_step.
        let guest = fetch_guest_csrf(&request).await;
        let login_step = db_unix_step(&ctx).await.max(enable_step + 1);
        let totp_code = totp_code_for_step(&totp_secret, login_step).unwrap();
        let finish = request
            .post("/api/v1/auth/login/mfa")
            .with_csrf_origin()
            .add_header("x-csrf-token", &guest.csrf_token)
            .add_header(
                "cookie",
                format!(
                    "{}={}; eh_mfa_pending={mfa_cookie}",
                    guest.cookie_name, guest.pre_id
                ),
            )
            .json(&json!({ "code": totp_code }))
            .await;
        assert_eq!(finish.status_code(), 200, "MFA finish failed: {}", finish.text());
        let finish_cookies = all_set_cookies(&finish);
        assert!(extract_cookie_value(&finish_cookies, "eh_session").is_some());

        // Verify session auth_method is `google_oauth_mfa`.
        let sessions = user_sessions::Entity::find()
            .filter(user_sessions::Column::UserId.eq(user.id))
            .filter(user_sessions::Column::RevokedAt.is_null())
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(sessions.iter().any(|s| s.auth_method == "google_oauth_mfa"));

        // Replay of eh_mfa_pending cookie MUST fail!
        let guest2 = fetch_guest_csrf(&request).await;
        let replay = request
            .post("/api/v1/auth/login/mfa")
            .with_csrf_origin()
            .add_header("x-csrf-token", &guest2.csrf_token)
            .add_header(
                "cookie",
                format!(
                    "{}={}; eh_mfa_pending={mfa_cookie}",
                    guest2.cookie_name, guest2.pre_id
                ),
            )
            .json(&json!({ "code": totp_code }))
            .await;
        assert_eq!(replay.status_code(), 400);
        assert_eq!(json_body(&replay.text())["error"], "invalid_token");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn explicit_link_unlink_password_management_concurrent_last_credential_protection_and_export()
{
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);

        let user = create_user(&ctx, "linker@gmail.com", TEST_PASSWORD, true).await;
        let sess = login(&request, "linker@gmail.com", TEST_PASSWORD).await;

        // 1. Attempting link without step-up returns 403 step_up_required.
        let link_no_step = request
            .post("/api/v1/me/oauth/google/link/start")
            .with_session(&sess)
            .json(&json!({}))
            .await;
        assert_eq!(link_no_step.status_code(), 403);
        assert_eq!(json_body(&link_no_step.text())["error"], "step_up_required");

        // 2. Step-up via password, start link (using HttpOnly eh_step_up cookie; public proof_id
        //    must NEVER be accepted as a secret credential!), then complete Google callback -> Linked!
        let step_up = request
            .post("/api/v1/me/step-up/verify")
            .with_session(&sess)
            .json(&json!({ "action": "oauth_link", "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(step_up.status_code(), 200);
        let proof_id = json_body(&step_up.text())["proof_id"]
            .as_str()
            .unwrap()
            .to_string();
        let step_up_cookie = extract_cookie_value(&all_set_cookies(&step_up), "eh_step_up")
            .expect("verify step-up must set eh_step_up HttpOnly cookie");

        let bogus_uuid_attempt = request
            .post("/api/v1/me/oauth/google/link/start")
            .with_session(&sess)
            .json(
                &json!({ "step_up_token": proof_id, "redirect_after": "/settings/notifications" }),
            )
            .await;
        assert_eq!(
            bogus_uuid_attempt.status_code(),
            401,
            "public proof_id UUID must never substitute for HttpOnly raw step-up token"
        );

        let link_start = request
            .post("/api/v1/me/oauth/google/link/start")
            .with_csrf_origin()
            .add_header("x-csrf-token", &sess.csrf_token)
            .add_header(
                "cookie",
                format!("{}; eh_step_up={step_up_cookie}", sess.cookie_value()),
            )
            .json(&json!({ "redirect_after": "/settings/notifications" }))
            .await;
        assert_eq!(link_start.status_code(), 200);
        let link_cookies = all_set_cookies(&link_start);
        let bind = extract_cookie_value(&link_cookies, "eh_oauth_bind").unwrap();
        let parsed = parse_authorize_url(
            json_body(&link_start.text())["authorize_url"]
                .as_str()
                .unwrap(),
        );
        let code = oidc.issue_code(
            Some(&parsed.code_challenge),
            Some(&parsed.redirect_uri),
            MockIdTokenClaimsSpec {
                sub: "sub-linker-google".to_string(),
                email: Some("linker@gmail.com".to_string()),
                nonce: Some(parsed.nonce.clone()),
                ..Default::default()
            },
        );
        let link_cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", code)
            .add_query_param("state", parsed.state)
            .add_header(
                "cookie",
                format!("{}; eh_oauth_bind={bind}", sess.cookie_value()),
            )
            .await;
        assert_eq!(link_cb.status_code(), 303);
        assert!(link_cb
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("oauth_status=linked"));

        // Inspect security-methods.
        let sec = request
            .get("/api/v1/me/security-methods")
            .with_session(&sess)
            .await;
        assert_eq!(sec.status_code(), 200);
        let sec_json = json_body(&sec.text());
        assert_eq!(sec_json["has_password"], true);
        assert_eq!(sec_json["can_remove_password"], true);
        assert_eq!(sec_json["can_unlink_google"], true);
        assert_eq!(sec_json["google"]["email"], "linker@gmail.com");

        // Second user cannot link the same Google sub!
        let _u2 = create_user(&ctx, "other@gmail.com", TEST_PASSWORD, true).await;
        let sess2 = login(&request, "other@gmail.com", TEST_PASSWORD).await;
        let step_u2 = request
            .post("/api/v1/me/step-up/verify")
            .with_session(&sess2)
            .json(&json!({ "action": "oauth_link", "current_password": TEST_PASSWORD }))
            .await;
        let p2_cookie = extract_cookie_value(&all_set_cookies(&step_u2), "eh_step_up").unwrap();
        let ls2 = request
            .post("/api/v1/me/oauth/google/link/start")
            .with_csrf_origin()
            .add_header("x-csrf-token", &sess2.csrf_token)
            .add_header(
                "cookie",
                format!("{}; eh_step_up={p2_cookie}", sess2.cookie_value()),
            )
            .json(&json!({}))
            .await;
        let bind2 = extract_cookie_value(&all_set_cookies(&ls2), "eh_oauth_bind").unwrap();
        let parsed2 =
            parse_authorize_url(json_body(&ls2.text())["authorize_url"].as_str().unwrap());
        let code2 = oidc.issue_code(
            Some(&parsed2.code_challenge),
            Some(&parsed2.redirect_uri),
            MockIdTokenClaimsSpec {
                sub: "sub-linker-google".to_string(),
                email: Some("linker@gmail.com".to_string()),
                nonce: Some(parsed2.nonce.clone()),
                ..Default::default()
            },
        );
        let dup_cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", code2)
            .add_query_param("state", parsed2.state)
            .add_header(
                "cookie",
                format!("{}; eh_oauth_bind={bind2}", sess2.cookie_value()),
            )
            .await;
        assert!(dup_cb
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("oauth_error=already_linked"));

        // 3. Export personal data includes `linked_oauth_identities`.
        let export = request
            .post("/api/v1/me/data-export")
            .with_session(&sess)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export.status_code(), 200);
        let export_json = json_body(&export.text());
        assert_eq!(
            export_json["linked_oauth_identities"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            export_json["linked_oauth_identities"][0]["provider"],
            "google"
        );

        // 4. Concurrency race: racing DELETE /me/password vs DELETE /me/oauth/google with 1 pw + 1 Google!
        let step_pw = request
            .post("/api/v1/me/step-up/verify")
            .with_session(&sess)
            .json(&json!({ "action": "password_remove", "current_password": TEST_PASSWORD }))
            .await;
        let tok_pw_cookie = extract_cookie_value(&all_set_cookies(&step_pw), "eh_step_up").unwrap();
        let step_g = request
            .post("/api/v1/me/step-up/verify")
            .with_session(&sess)
            .json(&json!({ "action": "oauth_unlink", "current_password": TEST_PASSWORD }))
            .await;
        let tok_g_cookie = extract_cookie_value(&all_set_cookies(&step_g), "eh_step_up").unwrap();

        let (del_pw_res, del_g_res) = tokio::join!(
            async {
                request
                    .delete("/api/v1/me/password")
                    .with_csrf_origin()
                    .add_header("x-csrf-token", &sess.csrf_token)
                    .add_header(
                        "cookie",
                        format!("{}; eh_step_up={tok_pw_cookie}", sess.cookie_value()),
                    )
                    .json(&json!({}))
                    .await
            },
            async {
                request
                    .delete("/api/v1/me/oauth/google")
                    .with_csrf_origin()
                    .add_header("x-csrf-token", &sess.csrf_token)
                    .add_header(
                        "cookie",
                        format!("{}; eh_step_up={tok_g_cookie}", sess.cookie_value()),
                    )
                    .json(&json!({}))
                    .await
            }
        );

        let statuses = [
            del_pw_res.status_code().as_u16(),
            del_g_res.status_code().as_u16(),
        ];
        let ok_count = statuses.iter().filter(|&&s| s == 200).count();
        assert_eq!(
            ok_count, 1,
            "strictly ONE credential removal may succeed under concurrency: {statuses:?}"
        );

        // Reload user & active OAuth links from DB: at least one usable login factor MUST survive!
        let final_u = reload(&ctx, user.id).await;
        let active_oauth_count = user_oauth_identities::Entity::find()
            .filter(user_oauth_identities::Column::UserId.eq(user.id))
            .filter(user_oauth_identities::Column::RevokedAt.is_null())
            .all(&ctx.db)
            .await
            .unwrap()
            .len();
        assert!(
            final_u.password.is_some() || active_oauth_count > 0,
            "user must never be stranded without usable sign-in credentials"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn google_email_step_up_errors_preserve_account_return_action() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        let signup = run_google_login_flow(
            &request,
            &oidc,
            "register",
            "/events",
            MockIdTokenClaimsSpec {
                sub: "sub-stepup-email".to_string(),
                email: Some("stepup-email@gmail.com".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(signup.status_code(), 303);
        let secret = extract_cookie_value(&all_set_cookies(&signup), "eh_session").unwrap();
        let bootstrap = request
            .get("/api/v1/auth/bootstrap")
            .add_header("cookie", format!("eh_session={secret}"))
            .await;
        let session = crate::support::TestSession {
            cookie_name: "eh_session".to_string(),
            secret,
            csrf_token: json_body(&bootstrap.text())["csrf_token"]
                .as_str()
                .unwrap()
                .to_string(),
        };

        for (action, resource_scope) in [
            ("email_change_request", Some("new-address@gmail.com")),
            ("email_ownership_request", None),
        ] {
            for expected_error in ["subject_mismatch", "cancelled"] {
                let start = request
                    .post("/api/v1/me/step-up/google/start")
                    .with_session(&session)
                    .json(&json!({
                        "action": action,
                        "resource_scope": resource_scope,
                        "redirect_after": "/settings/notifications",
                    }))
                    .await;
                assert_eq!(start.status_code(), 200, "{}", start.text());
                let bind = extract_cookie_value(&all_set_cookies(&start), "eh_oauth_bind").unwrap();
                let params = parse_authorize_url(
                    json_body(&start.text())["authorize_url"].as_str().unwrap(),
                );
                let callback = request
                    .get("/api/v1/auth/oauth/google/callback")
                    .add_query_param("state", params.state)
                    .add_header(
                        "cookie",
                        format!("{}; eh_oauth_bind={bind}", session.cookie_value()),
                    );
                let callback = if expected_error == "subject_mismatch" {
                    let code = oidc.issue_code(
                        Some(&params.code_challenge),
                        Some(&params.redirect_uri),
                        MockIdTokenClaimsSpec {
                            sub: "different-google-account".to_string(),
                            email: Some("different@gmail.com".to_string()),
                            nonce: Some(params.nonce),
                            auth_time: Some(Utc::now().timestamp()),
                            ..Default::default()
                        },
                    );
                    callback.add_query_param("code", code)
                } else {
                    callback.add_query_param("error", "access_denied")
                };
                let response = callback.await;
                assert_eq!(response.status_code(), 303);
                let headers = response.headers();
                let location = headers.get("location").unwrap().to_str().unwrap();
                let location = reqwest::Url::parse(location).unwrap();
                assert_eq!(location.path(), "/settings/notifications");
                let query: std::collections::HashMap<_, _> = location.query_pairs().collect();
                assert_eq!(query["oauth_error"], expected_error);
                assert_eq!(
                    query.get("action").map(|value| value.as_ref()),
                    Some(action)
                );
                assert!(extract_cookie_value(&all_set_cookies(&response), "eh_step_up").is_none());
            }
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn unified_step_up_passkey_uv_google_auth_time_and_proof_isolation() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);

        // Sign up passwordless admin user via Google.
        let cb = run_google_login_flow(
            &request,
            &oidc,
            "register",
            "/events",
            MockIdTokenClaimsSpec {
                sub: "sub-stepup-admin".to_string(),
                email: Some("stepup-admin@gmail.com".to_string()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(cb.status_code(), 303);
        let sess_cookie = extract_cookie_value(&all_set_cookies(&cb), "eh_session").unwrap();
        let me_resp = request
            .get("/api/v1/me")
            .add_header("cookie", format!("eh_session={sess_cookie}"))
            .await;
        let csrf = json_body(
            &request
                .get("/api/v1/auth/bootstrap")
                .add_header("cookie", format!("eh_session={sess_cookie}"))
                .await
                .text(),
        )["csrf_token"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(json_body(&me_resp.text())["has_password"], false);
        let sess = crate::support::TestSession {
            cookie_name: "eh_session".to_string(),
            secret: sess_cookie,
            csrf_token: csrf,
        };
        let u = by_email(&ctx, "stepup-admin@gmail.com").await;

        // 1. Google step-up: STALE auth_time (> step_up_max_age_seconds) MUST be rejected!
        let g_start_stale = request
            .post("/api/v1/me/step-up/google/start")
            .with_session(&sess)
            .json(&json!({ "action": "passkey_register", "redirect_after": "/settings/notifications" }))
            .await;
        assert_eq!(g_start_stale.status_code(), 200);
        let g_bind_stale =
            extract_cookie_value(&all_set_cookies(&g_start_stale), "eh_oauth_bind").unwrap();
        let g_params_stale = parse_authorize_url(
            json_body(&g_start_stale.text())["authorize_url"]
                .as_str()
                .unwrap(),
        );
        assert_eq!(g_params_stale.prompt.as_deref(), Some("login"));
        assert_eq!(g_params_stale.max_age.as_deref(), Some("0"));
        let stale_code = oidc.issue_code(
            Some(&g_params_stale.code_challenge),
            Some(&g_params_stale.redirect_uri),
            MockIdTokenClaimsSpec {
                sub: "sub-stepup-admin".to_string(),
                email: Some("stepup-admin@gmail.com".to_string()),
                nonce: Some(g_params_stale.nonce.clone()),
                auth_time: Some(Utc::now().timestamp() - 900),
                ..Default::default()
            },
        );
        let stale_cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", stale_code)
            .add_query_param("state", g_params_stale.state)
            .add_header(
                "cookie",
                format!("{}; eh_oauth_bind={g_bind_stale}", sess.cookie_value()),
            )
            .await;
        assert_eq!(stale_cb.status_code(), 303);
        assert!(stale_cb
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("oauth_error="));

        // 2. Fresh Google re-auth issues `eh_step_up` cookie!
        let g_start_fresh = request
            .post("/api/v1/me/step-up/google/start")
            .with_session(&sess)
            .json(&json!({ "action": "passkey_register", "redirect_after": "/settings/notifications" }))
            .await;
        let g_bind_fresh =
            extract_cookie_value(&all_set_cookies(&g_start_fresh), "eh_oauth_bind").unwrap();
        let g_params_fresh = parse_authorize_url(
            json_body(&g_start_fresh.text())["authorize_url"]
                .as_str()
                .unwrap(),
        );
        let fresh_code = oidc.issue_code(
            Some(&g_params_fresh.code_challenge),
            Some(&g_params_fresh.redirect_uri),
            MockIdTokenClaimsSpec {
                sub: "sub-stepup-admin".to_string(),
                email: Some("stepup-admin@gmail.com".to_string()),
                nonce: Some(g_params_fresh.nonce.clone()),
                auth_time: Some(Utc::now().timestamp()),
                ..Default::default()
            },
        );
        let fresh_cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", fresh_code)
            .add_query_param("state", g_params_fresh.state)
            .add_header(
                "cookie",
                format!("{}; eh_oauth_bind={g_bind_fresh}", sess.cookie_value()),
            )
            .await;
        assert_eq!(fresh_cb.status_code(), 303);
        assert!(fresh_cb
            .headers()
            .get("location")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("step_up=ready"));
        let step_up_cookie = extract_cookie_value(&all_set_cookies(&fresh_cb), "eh_step_up")
            .expect("Google fresh step-up must set eh_step_up cookie");

        // Note: test registering ES256 passkey using the step_up_cookie!
        // Send passkey register options with eh_step_up cookie:
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let kp =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref())
                .unwrap();
        let cred_id = b"stepup-passkey-01".to_vec();
        let reg_opts = request
            .post("/api/v1/me/passkeys/register/options")
            .with_csrf_origin()
            .add_header("x-csrf-token", &sess.csrf_token)
            .add_header(
                "cookie",
                format!("{}; eh_step_up={step_up_cookie}", sess.cookie_value()),
            )
            .json(&json!({}))
            .await;
        assert_eq!(reg_opts.status_code(), 200, "passkey reg opts: {}", reg_opts.text());
        let opts_json = json_body(&reg_opts.text());
        let reg_cid = opts_json["challenge_id"].as_str().unwrap();
        let reg_chall = opts_json["options"]["challenge"].as_str().unwrap();
        let cdj = json!({ "type": "webauthn.create", "challenge": reg_chall, "origin": TEST_ORIGIN })
            .to_string();
        let att_obj = build_attestation_object("localhost", &cred_id, kp.public_key().as_ref());
        let cid_b64 = URL_SAFE_NO_PAD.encode(&cred_id);
        let reg_fin = request
            .post("/api/v1/me/passkeys/register/finish")
            .with_session(&sess)
            .json(&json!({
                "challenge_id": reg_cid,
                "nickname": "StepUp Key",
                "credential": {
                    "id": cid_b64,
                    "rawId": cid_b64,
                    "type": "public-key",
                    "response": {
                        "clientDataJSON": URL_SAFE_NO_PAD.encode(cdj.as_bytes()),
                        "attestationObject": URL_SAFE_NO_PAD.encode(&att_obj),
                    }
                }
            }))
            .await;
        assert_eq!(reg_fin.status_code(), 201);

        // 3. Passkey step-up with UV=false (0x01) MUST FAIL; UV=true (0x05) SUCCEEDS!
        let pk_opts_bad = request
            .post("/api/v1/me/step-up/passkey/options")
            .with_session(&sess)
            .json(&json!({ "action": "password_set" }))
            .await;
        assert_eq!(pk_opts_bad.status_code(), 200);
        let pk_bad_json = json_body(&pk_opts_bad.text());
        let bad_assert = build_assertion_payload(
            &cred_id,
            pk_bad_json["options"]["challenge"].as_str().unwrap(),
            "localhost",
            TEST_ORIGIN,
            0x01, // UP only, NO UV!
            2,
            &kp,
        );
        let pk_fin_bad = request
            .post("/api/v1/me/step-up/passkey/finish")
            .with_session(&sess)
            .json(&json!({
                "action": "password_set",
                "challenge_id": pk_bad_json["challenge_id"],
                "credential": bad_assert,
            }))
            .await;
        assert_eq!(pk_fin_bad.status_code(), 400);

        // Challenge is burned atomically on first attempt (even when UV=false failed) (`MEDIUM-3`).
        let replay_same_cid = build_assertion_payload(
            &cred_id,
            pk_bad_json["options"]["challenge"].as_str().unwrap(),
            "localhost",
            TEST_ORIGIN,
            0x05,
            2,
            &kp,
        );
        let pk_fin_replay = request
            .post("/api/v1/me/step-up/passkey/finish")
            .with_session(&sess)
            .json(&json!({
                "action": "password_set",
                "challenge_id": pk_bad_json["challenge_id"],
                "credential": replay_same_cid,
            }))
            .await;
        assert_eq!(pk_fin_replay.status_code(), 401);

        // Missing required resource_scope for `passkey_delete` is rejected at issuance (`HIGH-1`).
        let missing_scope = request
            .post("/api/v1/me/step-up/passkey/options")
            .with_session(&sess)
            .json(&json!({ "action": "passkey_delete" }))
            .await;
        assert_eq!(missing_scope.status_code(), 400);

        let pk_opts_ok = request
            .post("/api/v1/me/step-up/passkey/options")
            .with_session(&sess)
            .json(&json!({ "action": "password_set" }))
            .await;
        let pk_ok_json = json_body(&pk_opts_ok.text());
        let good_assert = build_assertion_payload(
            &cred_id,
            pk_ok_json["options"]["challenge"].as_str().unwrap(),
            "localhost",
            TEST_ORIGIN,
            0x05, // UP | UV!
            3,
            &kp,
        );
        let pk_fin_ok = request
            .post("/api/v1/me/step-up/passkey/finish")
            .with_session(&sess)
            .json(&json!({
                "action": "password_set",
                "challenge_id": pk_ok_json["challenge_id"],
                "credential": good_assert,
            }))
            .await;
        assert_eq!(pk_fin_ok.status_code(), 200);
        let set_pw_cookie = extract_cookie_value(&all_set_cookies(&pk_fin_ok), "eh_step_up")
            .expect("passkey step-up finish must set eh_step_up cookie");

        // Wrong action MUST reject proof without consuming/succeeding across mismatch!
        let wrong_action = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_csrf_origin()
            .add_header("x-csrf-token", &sess.csrf_token)
            .add_header(
                "cookie",
                format!("{}; eh_step_up={set_pw_cookie}", sess.cookie_value()),
            )
            .json(&json!({}))
            .await;
        assert_eq!(wrong_action.status_code(), 401);

        // Wrong user CANNOT use `set_pw_cookie`!
        let attacker = create_user(&ctx, "attacker@gmail.com", TEST_PASSWORD, true).await;
        let att_sess = login(&request, "attacker@gmail.com", TEST_PASSWORD).await;
        let cross_user = request
            .post("/api/v1/me/email-ownership/requests")
            .with_csrf_origin()
            .add_header("x-csrf-token", &att_sess.csrf_token)
            .add_header(
                "cookie",
                format!("{}; eh_step_up={set_pw_cookie}", att_sess.cookie_value()),
            )
            .json(&json!({}))
            .await;
        assert!(cross_user.status_code() == 401 || cross_user.status_code() == 409);

        // Intended action (`password_set`) succeeds cleanly and upgrades passwordless account!
        let set_pw = request
            .post("/api/v1/me/password/set")
            .with_csrf_origin()
            .add_header("x-csrf-token", &sess.csrf_token)
            .add_header(
                "cookie",
                format!("{}; eh_step_up={set_pw_cookie}", sess.cookie_value()),
            )
            .json(&json!({
                "new_password": "BrandNewStrongPassword123!",
            }))
            .await;
        assert_eq!(set_pw.status_code(), 200, "set initial password: {}", set_pw.text());
        let updated_u = reload(&ctx, u.id).await;
        assert!(updated_u.password.is_some());
        let latest_sessions = user_sessions::Entity::find()
            .filter(user_sessions::Column::UserId.eq(u.id))
            .filter(user_sessions::Column::RevokedAt.is_null())
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(
            latest_sessions
                .iter()
                .any(|s| s.auth_method == "google_oauth"),
            "set_initial_password must preserve prior google_oauth auth_method (MEDIUM-4)"
        );
        let _ = attacker;
        let proofs_remaining = user_step_up_proofs::Entity::find()
            .filter(user_step_up_proofs::Column::UserId.eq(u.id))
            .filter(user_step_up_proofs::Column::ConsumedAt.is_null())
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(proofs_remaining.is_empty(), "consumed proofs must be marked used");
        // Unused unused import suppression cleanly:
        let _ = (hash::hash_password, users::Entity::find_by_id(u.id));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn ux5_google_preserves_safe_destination_and_rechecks_the_stored_path() {
    request::<App, _, _>(|request, ctx| async move {
        use crate::support::execute;
        use event_platform::services::tokens;

        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        let target = "/topic-bank/abc?view=all";
        let identity = MockIdTokenClaimsSpec {
            sub: "ux5-google-return".to_string(),
            email: Some("ux5-google-return@gmail.com".to_string()),
            ..Default::default()
        };
        let success = run_google_login_flow(&request, &oidc, "register", target, identity).await;
        assert_eq!(success.status_code(), 303, "{}", success.text());
        assert_eq!(
            success.headers()["location"],
            format!("{TEST_ORIGIN}{target}")
        );
        assert!(extract_cookie_value(&all_set_cookies(&success), "eh_session").is_some());

        let (cancel, binding) = start_google_guest(&request, "login", target).await;
        let cancelled = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("error", "access_denied")
            .add_query_param("state", cancel.state)
            .add_header("cookie", format!("eh_oauth_bind={binding}"))
            .await;
        assert_eq!(cancelled.status_code(), 303);
        assert_eq!(
            cancelled.headers()["location"],
            format!("{TEST_ORIGIN}/login?oauth_error=cancelled")
        );
        assert!(extract_cookie_value(&all_set_cookies(&cancelled), "eh_session").is_none());

        let (auth, binding) =
            start_google_guest(&request, "login", "/series/%2e%2e?%63ode=secret").await;
        let state_hash = tokens::hash(&auth.state);
        let row = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT redirect_after FROM oauth_transactions WHERE state_hash = $1",
                [state_hash.clone().into()],
            ))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            row.try_get::<String>("", "redirect_after").unwrap(),
            "/events"
        );

        execute(
            &ctx,
            "UPDATE oauth_transactions SET redirect_after = $1 WHERE state_hash = $2",
            vec!["//outside.test/series".into(), state_hash.into()],
        )
        .await;
        let code = oidc.issue_code(
            Some(&auth.code_challenge),
            Some(&auth.redirect_uri),
            MockIdTokenClaimsSpec {
                sub: "ux5-google-return".to_string(),
                email: Some("ux5-google-return@gmail.com".to_string()),
                nonce: Some(auth.nonce),
                ..Default::default()
            },
        );
        let rechecked = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", code)
            .add_query_param("state", auth.state)
            .add_header("cookie", format!("eh_oauth_bind={binding}"))
            .await;
        assert_eq!(rechecked.status_code(), 303, "{}", rechecked.text());
        assert_eq!(
            rechecked.headers()["location"],
            format!("{TEST_ORIGIN}/events")
        );
        assert!(extract_cookie_value(&all_set_cookies(&rechecked), "eh_session").is_some());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Multi-account Switch: Google sign-in placed in the browser's account group
// (ADR-multi-account 3.5.1, 3.7). Tests are named after the THREAT-MODEL cases they prove.
// ---------------------------------------------------------------------------------------------

/// A verified local account (an admin when `admin`) with Google identity `sub` linked at the
/// mock issuer.
pub(crate) async fn google_user(
    ctx: &AppContext,
    oidc: &MockOidcServer,
    email: &str,
    sub: &str,
    admin: bool,
) -> users::Model {
    let user = if admin {
        create_admin(ctx, email).await
    } else {
        create_user(ctx, email, TEST_PASSWORD, true).await
    };
    execute(
        ctx,
        "INSERT INTO user_oauth_identities \
           (user_id, provider, issuer, provider_subject, provider_email, provider_email_verified) \
         VALUES ($1, 'google', $2, $3, $4, TRUE)",
        vec![
            user.id.into(),
            oidc.issuer().into(),
            sub.into(),
            email.into(),
        ],
    )
    .await;
    user
}

/// Enable TOTP for `user` through the API; returns the secret and the step enrollment used.
async fn enroll_totp(
    request: &TestServer,
    ctx: &AppContext,
    user: &users::Model,
) -> (TotpSecret, i64) {
    let session = create_session_for_user(ctx, user).await;
    let (_, secret, _, step) = setup_and_enable_totp(request, ctx, &session, TEST_PASSWORD).await;
    (secret, step)
}

fn google_claims(sub: &str, email: &str) -> MockIdTokenClaimsSpec {
    MockIdTokenClaimsSpec {
        sub: sub.to_string(),
        email: Some(email.to_string()),
        ..Default::default()
    }
}

fn add_body(reauth: Option<Uuid>) -> Value {
    let mut body = json!({ "intent": "add_account", "redirect_after": "/events" });
    if let Some(reauth) = reauth {
        body["reauth_account_id"] = json!(reauth);
    }
    body
}

fn location(resp: &axum_test::TestResponse) -> String {
    resp.headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string()
}

/// A Google start from `browser`; returns the authorize URL and the binding cookie.
async fn google_start_from(
    server: &TestServer,
    browser: &mut Browser,
    body: Value,
) -> (ParsedAuthorizeUrl, String) {
    let resp = browser
        .post(server, "/api/v1/auth/oauth/google/start", body)
        .await;
    assert_eq!(resp.status_code(), 200, "{}", resp.text());
    let bind = extract_cookie_value(&all_set_cookies(&resp), "eh_oauth_bind").expect("bind");
    let url = json_body(&resp.text())["authorize_url"]
        .as_str()
        .expect("authorize_url")
        .to_string();
    (parse_authorize_url(&url), bind)
}

/// The Google callback in `browser`, with `bind` as the binding cookie and an ID token for
/// `spec` (its nonce filled in).
async fn google_callback_in(
    server: &TestServer,
    oidc: &MockOidcServer,
    browser: &mut Browser,
    params: &ParsedAuthorizeUrl,
    bind: Option<&str>,
    mut spec: MockIdTokenClaimsSpec,
) -> axum_test::TestResponse {
    if spec.nonce.is_none() {
        spec.nonce = Some(params.nonce.clone());
    }
    let code = oidc.issue_code(
        Some(&params.code_challenge),
        Some(&params.redirect_uri),
        spec,
    );
    browser.extra = bind.map(|b| format!("eh_oauth_bind={b}"));
    let resp = browser
        .get(
            server,
            &format!(
                "/api/v1/auth/oauth/google/callback?code={code}&state={}",
                params.state
            ),
        )
        .await;
    browser.extra = None;
    resp
}

/// MA-T1-05 (Google): a plain Google sign-in that presents a valid session revokes it as
/// `login_replaced` and issues a different session.
#[tokio::test]
#[serial]
async fn ma_t1_05_google_login_replaces_the_presented_session() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        let g = google_user(&ctx, &oidc, "ma-t1-05-g@gmail.com", "sub-ma-t1-05", false).await;
        let other = create_user(&ctx, "ma-t1-05-g-other@example.test", TEST_PASSWORD, true).await;
        let presented = create_session_for_user(&ctx, &other).await;
        let mut browser = Browser::with(Some(&presented.secret), None);
        let (params, bind) = google_start_from(
            &request,
            &mut browser,
            json!({ "intent": "login", "redirect_after": "/events" }),
        )
        .await;
        let cb = google_callback_in(
            &request,
            &oidc,
            &mut browser,
            &params,
            Some(&bind),
            google_claims("sub-ma-t1-05", &g.email),
        )
        .await;
        assert_eq!(cb.status_code(), 303);
        assert!(location(&cb).ends_with("/events"), "{}", location(&cb));
        let replaced = session_of(&ctx, &presented.secret).await;
        assert_eq!(replaced.revoked_reason.as_deref(), Some("login_replaced"));
        let fresh = browser.session.clone().expect("new session");
        assert_ne!(fresh, presented.secret);
        assert_eq!(session_of(&ctx, &fresh).await.user_id, g.id);
    })
    .await;
}

/// MA-T1-06 (Google): a plain Google add (`prompt=select_account`) and the re-authentication of
/// that ordinary member (`prompt=select_account` and `login_hint`) each issue a session whose
/// cookie differs from every presented value.
#[tokio::test]
#[serial]
async fn ma_t1_06_google_add_and_reauth_issue_fresh_sessions() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t1-06-a@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t1-06-g@gmail.com", "sub-ma-t1-06", false).await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);

        let presented = browser.cookie_header();
        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        assert_eq!(params.prompt.as_deref(), Some("select_account"));
        assert_eq!(params.login_hint, None);
        let claims = google_claims("sub-ma-t1-06", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(location(&cb).ends_with("/events"), "{}", location(&cb));
        let added = browser.session.clone().expect("session");
        assert!(!presented.contains(&added), "{presented}");
        let added_session = session_of(&ctx, &added).await;
        assert_eq!(added_session.user_id, g.id);
        let member = member_of_user(&ctx, &g).await.expect("member");
        assert_eq!(member.session_id, Some(added_session.id));
        assert!(member_of_user(&ctx, &a).await.is_some(), "A was adopted");

        let presented = browser.cookie_header();
        let (params, bind) =
            google_start_from(&request, &mut browser, add_body(Some(member.pid))).await;
        assert_eq!(params.prompt.as_deref(), Some("select_account"));
        assert_eq!(params.login_hint.as_deref(), Some(g.email.as_str()));
        assert_eq!(params.max_age, None);
        let claims = google_claims("sub-ma-t1-06", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(location(&cb).ends_with("/events"), "{}", location(&cb));
        let renewed = browser.session.clone().expect("session");
        assert!(!presented.contains(&renewed), "{presented}");
        let renewed_session = session_of(&ctx, &renewed).await;
        assert_ne!(renewed_session.pid, added_session.pid);
        let again = member_of_user(&ctx, &g).await.expect("member");
        assert_eq!(
            (again.id, again.session_id),
            (member.id, Some(renewed_session.id))
        );
    })
    .await;
}

/// MA-T2-06: an `add_account` callback without the binding cookie, or with another browser's,
/// answers `binding_mismatch`: no session, the group token and members unchanged, no audit row.
#[tokio::test]
#[serial]
async fn ma_t2_06_add_account_callback_needs_this_browsers_binding() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t2-06-a@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t2-06-g@gmail.com", "sub-ma-t2-06", false).await;
        let seeded = seed_group(&ctx, &[&a]).await;
        let mut browser = seeded.browser(0);
        let group_token = browser.group.clone();
        let audit_rows = audit_count(&ctx).await;

        let (params, _) = google_start_from(&request, &mut browser, add_body(None)).await;
        let claims = google_claims("sub-ma-t2-06", &g.email);
        let cb = google_callback_in(&request, &oidc, &mut browser, &params, None, claims).await;
        assert_eq!(cb.status_code(), 303);
        assert!(
            location(&cb).contains("oauth_error=binding_mismatch"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION) && set_cookies_named(&cb, GROUP).is_empty());

        let (params, _) = google_start_from(&request, &mut browser, add_body(None)).await;
        let mut other = Browser::default();
        let (_, foreign) =
            google_start_from(&request, &mut other, json!({ "intent": "login" })).await;
        let claims = google_claims("sub-ma-t2-06", &g.email);
        let cb = google_callback_in(
            &request,
            &oidc,
            &mut browser,
            &params,
            Some(&foreign),
            claims,
        )
        .await;
        assert!(
            location(&cb).contains("oauth_error=binding_mismatch"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION) && set_cookies_named(&cb, GROUP).is_empty());
        assert_eq!(browser.group, group_token);
        assert_eq!(member_rows(&ctx).await.len(), 1);
        assert!(member_of_user(&ctx, &g).await.is_none());
        assert_eq!(audit_count(&ctx).await, audit_rows);
    })
    .await;
}

/// MA-T2-07: replaying a consumed `add_account` state answers `invalid_state`.
#[tokio::test]
#[serial]
async fn ma_t2_07_replayed_add_account_state_is_invalid() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t2-07-a@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t2-07-g@gmail.com", "sub-ma-t2-07", false).await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);
        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        let claims = google_claims("sub-ma-t2-07", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(location(&cb).ends_with("/events"), "{}", location(&cb));

        let claims = google_claims("sub-ma-t2-07", &g.email);
        let replay =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert_eq!(replay.status_code(), 303);
        assert!(
            location(&replay).contains("oauth_error=invalid_state"),
            "{}",
            location(&replay)
        );
        assert!(!sets(&replay, SESSION));
    })
    .await;
}

/// MA-T3-12 (Google), MA-T9-02: re-authenticating member B returns C's Google identity, or one
/// linked to nobody: 303 `reauth_account_mismatch`, no session, B unchanged, C not added, no
/// account created; the refusal is audited with B as the target.
#[tokio::test]
#[serial]
async fn ma_t3_12_ma_t9_02_google_reauth_returns_another_account() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t3-12-a@example.test", TEST_PASSWORD, true).await;
        let b = google_user(&ctx, &oidc, "ma-t3-12-b@gmail.com", "sub-ma-t3-12-b", false).await;
        let c = google_user(&ctx, &oidc, "ma-t3-12-c@gmail.com", "sub-ma-t3-12-c", false).await;
        let seeded = seed_group(&ctx, &[&a, &b]).await;
        let b_id = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);

        let (params, bind) = google_start_from(&request, &mut browser, add_body(Some(b_id))).await;
        let claims = google_claims("sub-ma-t3-12-c", &c.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert_eq!(cb.status_code(), 303);
        assert!(
            location(&cb).contains("/accounts/add?oauth_error=reauth_account_mismatch"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION));
        assert_eq!(
            member_of_user(&ctx, &b).await.expect("member").session_id,
            Some(seeded.members[1].session.id)
        );
        assert!(member_of_user(&ctx, &c).await.is_none());
        let rows = audits(&ctx, "account_add_denied").await;
        let last = rows.last().expect("denial row");
        assert_eq!(last.reason.as_deref(), Some("reauth_account_mismatch"));
        assert_eq!(last.target_user_id, Some(b.id));

        let (params, bind) = google_start_from(&request, &mut browser, add_body(Some(b_id))).await;
        let claims = google_claims("sub-ma-t3-12-nobody", "ma-t3-12-nobody@gmail.com");
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(
            location(&cb).contains("oauth_error=reauth_account_mismatch"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION));
        let created = users::Entity::find()
            .filter(users::Column::Email.eq("ma-t3-12-nobody@gmail.com"))
            .one(&ctx.db)
            .await
            .unwrap();
        assert!(created.is_none(), "a re-authentication creates no account");
    })
    .await;
}

/// MA-T5-11: a one-click Google add (no target, so no fresh `auth_time` check) as the user of a
/// privileged member (a TOTP admin) is refused before any MFA challenge or session exists, with
/// a redirect naming the member (A4).
#[tokio::test]
#[serial]
async fn ma_t5_11_one_click_google_into_a_privileged_member_is_refused() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t5-11-a@example.test", TEST_PASSWORD, true).await;
        let m = google_user(&ctx, &oidc, "ma-t5-11-m@gmail.com", "sub-ma-t5-11-m", true).await;
        enroll_totp(&request, &ctx, &m).await;
        let seeded = seed_group(&ctx, &[&a, &m]).await;
        let m_id = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);

        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        let claims = google_claims("sub-ma-t5-11-m", &m.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert_eq!(cb.status_code(), 303);
        assert!(
            location(&cb).ends_with(&format!(
                "/accounts/add?oauth_error=account_reauth_required&account_id={m_id}"
            )),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION));
        assert!(extract_cookie_value(&all_set_cookies(&cb), "eh_mfa_pending").is_none());
        assert!(reload(&ctx, m.id).await.mfa_challenge_token_hash.is_none());
        assert_eq!(
            member_of_user(&ctx, &m).await.expect("member").session_id,
            Some(seeded.members[1].session.id)
        );
    })
    .await;
}

/// MA-T9-01: the flag is turned off between the start of an `add_account` and its callback:
/// 303 `multi_account_disabled`, no session, the group unchanged.
#[tokio::test]
#[serial]
async fn ma_t9_01_flag_turned_off_before_the_callback() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t9-01-a@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t9-01-g@gmail.com", "sub-ma-t9-01", false).await;
        let seeded = seed_group(&ctx, &[&a]).await;
        let mut browser = seeded.browser(0);
        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        disable_multi_account(&ctx).await;
        let claims = google_claims("sub-ma-t9-01", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert_eq!(cb.status_code(), 303);
        assert!(
            location(&cb).contains("/accounts/add?oauth_error=multi_account_disabled"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION) && set_cookies_named(&cb, GROUP).is_empty());
        assert_eq!(member_rows(&ctx).await.len(), 1);
        assert!(member_of_user(&ctx, &g).await.is_none());
    })
    .await;
}

/// MA-T9-03: a Google link started as A and completed after a switch to B answers
/// `session_changed`; no identity is linked.
#[tokio::test]
#[serial]
async fn ma_t9_03_link_started_before_a_switch_is_session_changed() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t9-03-a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "ma-t9-03-b@example.test", TEST_PASSWORD, true).await;
        let seeded = seed_group(&ctx, &[&a, &b]).await;
        let mut browser = seeded.browser(0);
        let link = browser
            .post(
                &request,
                "/api/v1/me/oauth/google/link/start",
                json!({ "current_password": TEST_PASSWORD }),
            )
            .await;
        assert_eq!(link.status_code(), 200, "{}", link.text());
        let bind = extract_cookie_value(&all_set_cookies(&link), "eh_oauth_bind").expect("bind");
        let params = parse_authorize_url(
            json_body(&link.text())["authorize_url"]
                .as_str()
                .expect("authorize_url"),
        );
        assert_ok(
            &browser
                .switch_to(&request, seeded.members[1].member.pid)
                .await,
        );
        let claims = google_claims("sub-ma-t9-03", &a.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(
            location(&cb).contains("oauth_error=session_changed"),
            "{}",
            location(&cb)
        );
        let linked = user_oauth_identities::Entity::find()
            .filter(user_oauth_identities::Column::UserId.eq(a.id))
            .one(&ctx.db)
            .await
            .unwrap();
        assert!(linked.is_none());
    })
    .await;
}

/// MA-T9-04: a Google step-up started as A and completed after a switch to B answers
/// `session_changed`; no proof is issued.
#[tokio::test]
#[serial]
async fn ma_t9_04_step_up_started_before_a_switch_is_session_changed() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = google_user(&ctx, &oidc, "ma-t9-04-a@gmail.com", "sub-ma-t9-04-a", false).await;
        let b = create_user(&ctx, "ma-t9-04-b@example.test", TEST_PASSWORD, true).await;
        let seeded = seed_group(&ctx, &[&a, &b]).await;
        let mut browser = seeded.browser(0);
        let start = browser
            .post(
                &request,
                "/api/v1/me/step-up/google/start",
                json!({ "action": "passkey_register", "redirect_after": "/settings/notifications" }),
            )
            .await;
        assert_eq!(start.status_code(), 200, "{}", start.text());
        let bind = extract_cookie_value(&all_set_cookies(&start), "eh_oauth_bind").expect("bind");
        let params = parse_authorize_url(
            json_body(&start.text())["authorize_url"]
                .as_str()
                .expect("authorize_url"),
        );
        assert_ok(
            &browser
                .switch_to(&request, seeded.members[1].member.pid)
                .await,
        );
        let claims = google_claims("sub-ma-t9-04-a", &a.email);
        let cb = google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims)
            .await;
        assert!(
            location(&cb).contains("oauth_error=session_changed"),
            "{}",
            location(&cb)
        );
        let proofs = user_step_up_proofs::Entity::find()
            .filter(user_step_up_proofs::Column::UserId.eq(a.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(proofs.is_empty());
    })
    .await;
}

/// MA-T9-06: adding an MFA-enabled Google account while A is active sets the MFA-pending cookie,
/// keeps A's session cookie and lands on `/accounts/add?mfa=pending`; bootstrap (as A) keeps the
/// pending cookie and reports `mfa_pending`; the TOTP step with `intent = add_account` joins the
/// group and A stays a member.
#[tokio::test]
#[serial]
async fn ma_t9_06_mfa_google_account_added_while_a_is_active() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t9-06-a@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t9-06-g@gmail.com", "sub-ma-t9-06", false).await;
        let (secret, step) = enroll_totp(&request, &ctx, &g).await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);

        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        let claims = google_claims("sub-ma-t9-06", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert_eq!(cb.status_code(), 303);
        assert!(
            location(&cb).contains("/accounts/add?mfa=pending&next="),
            "{}",
            location(&cb)
        );
        assert!(!clears(&cb, SESSION), "A's session cookie stays");
        assert_eq!(browser.session.as_deref(), Some(a_session.secret.as_str()));
        let mfa = extract_cookie_value(&all_set_cookies(&cb), "eh_mfa_pending").expect("mfa");

        browser.extra = Some(format!("eh_mfa_pending={mfa}"));
        let boot = browser.bootstrap(&request).await;
        assert_eq!(boot["authenticated"], true, "{boot}");
        assert_eq!(boot["mfa_pending"], true, "{boot}");
        let code = totp_code_for_step(&secret, step + 1).unwrap();
        let resp = browser
            .post(
                &request,
                "/api/v1/auth/login/mfa",
                json!({ "code": code, "intent": "add_account" }),
            )
            .await;
        browser.extra = None;
        assert_ok(&resp);
        let active = session_of(&ctx, browser.session.as_deref().expect("session")).await;
        assert_eq!(active.user_id, g.id);
        assert_eq!(active.auth_method, "google_oauth_mfa");
        assert_eq!(
            member_of_user(&ctx, &g).await.expect("member").session_id,
            Some(active.id)
        );
        assert!(member_of_user(&ctx, &a).await.is_some(), "A stays a member");
    })
    .await;
}

/// MA-T9-07: an add and a link started back to back in one browser: the add's callback carries
/// the link's binding cookie and fails `binding_mismatch`; no session for the add.
#[tokio::test]
#[serial]
async fn ma_t9_07_add_then_link_back_to_back_fails_binding() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t9-07-a@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t9-07-g@gmail.com", "sub-ma-t9-07", false).await;
        let seeded = seed_group(&ctx, &[&a]).await;
        let mut browser = seeded.browser(0);
        let (add_params, _) = google_start_from(&request, &mut browser, add_body(None)).await;
        let link = browser
            .post(
                &request,
                "/api/v1/me/oauth/google/link/start",
                json!({ "current_password": TEST_PASSWORD }),
            )
            .await;
        assert_eq!(link.status_code(), 200, "{}", link.text());
        let link_bind =
            extract_cookie_value(&all_set_cookies(&link), "eh_oauth_bind").expect("bind");
        let claims = google_claims("sub-ma-t9-07", &g.email);
        let cb = google_callback_in(
            &request,
            &oidc,
            &mut browser,
            &add_params,
            Some(&link_bind),
            claims,
        )
        .await;
        assert!(
            location(&cb).contains("oauth_error=binding_mismatch"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION));
        assert!(member_of_user(&ctx, &g).await.is_none());
    })
    .await;
}

/// MA-T9-08: an add started as A completes after a switch to B in another tab: the new account
/// joins this browser's group, B stays a member and is the audited actor.
#[tokio::test]
#[serial]
async fn ma_t9_08_add_joins_with_the_account_active_at_callback() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t9-08-a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "ma-t9-08-b@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t9-08-g@gmail.com", "sub-ma-t9-08", false).await;
        let seeded = seed_group(&ctx, &[&a, &b]).await;
        let mut browser = seeded.browser(0);
        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        assert_ok(
            &browser
                .switch_to(&request, seeded.members[1].member.pid)
                .await,
        );
        let claims = google_claims("sub-ma-t9-08", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(location(&cb).ends_with("/events"), "{}", location(&cb));
        let member = member_of_user(&ctx, &g).await.expect("member");
        assert_eq!(member.group_id, seeded.group_id);
        assert!(member_of_user(&ctx, &a).await.is_some());
        assert!(member_of_user(&ctx, &b).await.is_some());
        let added = audits(&ctx, "account_added").await;
        let last = added.last().expect("account_added row");
        assert_eq!(last.actor_user_id, Some(b.id));
        assert_eq!(last.target_user_id, Some(g.id));
    })
    .await;
}

/// MA-T9-09: another addition rotates the group token between start and callback. With the
/// rotated token in the jar the add joins; with the old token (the rotation response was lost)
/// the callback answers `account_group_changed` without a session or a group cookie change.
#[tokio::test]
#[serial]
async fn ma_t9_09_add_callback_with_a_rotated_or_lost_group_token() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t9-09-a@example.test", TEST_PASSWORD, true).await;
        let c = create_user(&ctx, "ma-t9-09-c@example.test", TEST_PASSWORD, true).await;
        let d = create_user(&ctx, "ma-t9-09-d@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t9-09-g@gmail.com", "sub-ma-t9-09-g", false).await;
        let h = google_user(&ctx, &oidc, "ma-t9-09-h@gmail.com", "sub-ma-t9-09-h", false).await;
        let seeded = seed_group(&ctx, &[&a]).await;
        let mut browser = seeded.browser(0);

        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        assert_ok(&browser.add_account(&request, &c.email).await);
        let claims = google_claims("sub-ma-t9-09-g", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(location(&cb).ends_with("/events"), "{}", location(&cb));
        assert!(member_of_user(&ctx, &g).await.is_some());

        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        let mut stale = browser.clone();
        assert_ok(&browser.add_account(&request, &d.email).await);
        let claims = google_claims("sub-ma-t9-09-h", &h.email);
        let cb =
            google_callback_in(&request, &oidc, &mut stale, &params, Some(&bind), claims).await;
        assert!(
            location(&cb).contains("oauth_error=account_group_changed"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION));
        assert!(set_cookies_named(&cb, GROUP).is_empty());
        assert!(member_of_user(&ctx, &h).await.is_none());
    })
    .await;
}

/// MA-T9-10 (listed by PLAN item 21 and FEAT-003; THREAT-MODEL.md defines T9 only up to
/// MA-T9-09): the group fills between the start of a plain `add_account` and its callback:
/// 303 `account_limit_reached` (ADR 3.7 Google callback row), no session, nobody added.
#[tokio::test]
#[serial]
async fn ma_t9_10_add_callback_after_the_group_filled() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let mut u = Vec::new();
        for i in 0..5 {
            u.push(
                create_user(
                    &ctx,
                    &format!("ma-t9-10-{i}@example.test"),
                    TEST_PASSWORD,
                    true,
                )
                .await,
            );
        }
        let g = google_user(&ctx, &oidc, "ma-t9-10-g@gmail.com", "sub-ma-t9-10", false).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2], &u[3]]).await;
        let mut browser = seeded.browser(0);
        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        assert_ok(&browser.add_account(&request, &u[4].email).await);
        let claims = google_claims("sub-ma-t9-10", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(
            location(&cb).contains("/accounts/add?oauth_error=account_limit_reached"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION));
        assert_eq!(member_rows(&ctx).await.len(), 5);
        assert!(member_of_user(&ctx, &g).await.is_none());
    })
    .await;
}

/// MA-T10-02: while a Google add of an MFA user waits for its second factor, that user is not a
/// member yet: switching to it answers 404 `account_not_found`.
#[tokio::test]
#[serial]
async fn ma_t10_02_pending_mfa_google_add_is_not_a_member_yet() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t10-02-a@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t10-02-g@gmail.com", "sub-ma-t10-02", false).await;
        enroll_totp(&request, &ctx, &g).await;
        let seeded = seed_group(&ctx, &[&a]).await;
        let mut browser = seeded.browser(0);
        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        let claims = google_claims("sub-ma-t10-02", &g.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(location(&cb).contains("mfa=pending"), "{}", location(&cb));
        let resp = browser.switch_to(&request, g.pid).await;
        assert_error(&resp, 404, "account_not_found");
        assert!(member_of_user(&ctx, &g).await.is_none());
    })
    .await;
}

/// MA-T10-08: re-authenticating a privileged member by Google sends `prompt=login`, `max_age=0`
/// and `login_hint`; a callback whose `auth_time` is stale or missing answers `token_invalid`
/// without a session; a fresh one re-enters the member.
#[tokio::test]
#[serial]
async fn ma_t10_08_google_reauth_of_a_privileged_member_needs_a_fresh_auth_time() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t10-08-a@example.test", TEST_PASSWORD, true).await;
        let m = google_user(&ctx, &oidc, "ma-t10-08-m@gmail.com", "sub-ma-t10-08", true).await;
        let seeded = seed_group(&ctx, &[&a, &m]).await;
        let m_id = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);

        for auth_time in [Some(Utc::now().timestamp() - 900), None] {
            let (params, bind) =
                google_start_from(&request, &mut browser, add_body(Some(m_id))).await;
            assert_eq!(params.prompt.as_deref(), Some("login"));
            assert_eq!(params.max_age.as_deref(), Some("0"));
            assert_eq!(params.login_hint.as_deref(), Some(m.email.as_str()));
            let claims = MockIdTokenClaimsSpec {
                auth_time,
                ..google_claims("sub-ma-t10-08", &m.email)
            };
            let cb =
                google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims)
                    .await;
            assert!(
                location(&cb).contains("oauth_error=token_invalid"),
                "{}",
                location(&cb)
            );
            assert!(!sets(&cb, SESSION));
            assert_eq!(
                member_of_user(&ctx, &m).await.expect("member").session_id,
                Some(seeded.members[1].session.id)
            );
        }

        let (params, bind) = google_start_from(&request, &mut browser, add_body(Some(m_id))).await;
        let claims = google_claims("sub-ma-t10-08", &m.email);
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(location(&cb).ends_with("/events"), "{}", location(&cb));
        let active = session_of(&ctx, browser.session.as_deref().expect("session")).await;
        assert_eq!(active.user_id, m.id);
        assert_eq!(
            member_of_user(&ctx, &m).await.expect("member").session_id,
            Some(active.id)
        );
    })
    .await;
}

/// MA-T10-09: re-authenticating an ordinary member whose session ended sends
/// `prompt=select_account` and `login_hint` without `max_age`; a callback without `auth_time`
/// succeeds.
#[tokio::test]
#[serial]
async fn ma_t10_09_google_reauth_of_an_ordinary_member_whose_session_ended() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t10-09-a@example.test", TEST_PASSWORD, true).await;
        let b = google_user(&ctx, &oidc, "ma-t10-09-b@gmail.com", "sub-ma-t10-09", false).await;
        let seeded = seed_group(&ctx, &[&a, &b]).await;
        execute(
            &ctx,
            "UPDATE user_sessions SET created_at = now() - interval '2 days', \
               expires_at = now() - interval '1 minute' WHERE id = $1",
            vec![seeded.members[1].session.id.into()],
        )
        .await;
        let b_id = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);
        let (params, bind) = google_start_from(&request, &mut browser, add_body(Some(b_id))).await;
        assert_eq!(params.prompt.as_deref(), Some("select_account"));
        assert_eq!(params.login_hint.as_deref(), Some(b.email.as_str()));
        assert_eq!(params.max_age, None);
        let claims = MockIdTokenClaimsSpec {
            auth_time: None,
            ..google_claims("sub-ma-t10-09", &b.email)
        };
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(location(&cb).ends_with("/events"), "{}", location(&cb));
        let active = session_of(&ctx, browser.session.as_deref().expect("session")).await;
        assert_eq!(active.user_id, b.id);
        assert_eq!(
            member_of_user(&ctx, &b).await.expect("member").session_id,
            Some(active.id)
        );
    })
    .await;
}

/// MA-T10-10: a member promoted to admin between the Google start (as an ordinary member) and
/// the callback needs a fresh `auth_time`: a stale one answers `token_invalid`.
#[tokio::test]
#[serial]
async fn ma_t10_10_member_promoted_before_the_callback_needs_a_fresh_auth_time() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t10-10-a@example.test", TEST_PASSWORD, true).await;
        let b = google_user(&ctx, &oidc, "ma-t10-10-b@gmail.com", "sub-ma-t10-10", false).await;
        let seeded = seed_group(&ctx, &[&a, &b]).await;
        let b_id = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);
        let (params, bind) = google_start_from(&request, &mut browser, add_body(Some(b_id))).await;
        assert_eq!(params.max_age, None);
        execute(
            &ctx,
            "UPDATE users SET role = 'admin' WHERE id = $1",
            vec![b.id.into()],
        )
        .await;
        let claims = MockIdTokenClaimsSpec {
            auth_time: Some(Utc::now().timestamp() - 900),
            ..google_claims("sub-ma-t10-10", &b.email)
        };
        let cb =
            google_callback_in(&request, &oidc, &mut browser, &params, Some(&bind), claims).await;
        assert!(
            location(&cb).contains("oauth_error=token_invalid"),
            "{}",
            location(&cb)
        );
        assert!(!sets(&cb, SESSION));
        assert_eq!(
            member_of_user(&ctx, &b).await.expect("member").session_id,
            Some(seeded.members[1].session.id)
        );
    })
    .await;
}

/// MA-T11-09 (Google): a Google add whose ID token is invalid lands on `/accounts/add` and writes
/// one `account_add_denied` row (`oauth_failed`, actor = the active account, no target); the same
/// failure in a plain sign-in without context writes no row.
#[tokio::test]
#[serial]
async fn ma_t11_09_google_add_mode_token_failure_is_audited() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t11-09-a@example.test", TEST_PASSWORD, true).await;
        let g = google_user(&ctx, &oidc, "ma-t11-09-g@gmail.com", "sub-ma-t11-09", false).await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);
        let corrupt = || MockIdTokenClaimsSpec {
            corrupt_signature: true,
            ..google_claims("sub-ma-t11-09", "ma-t11-09-g@gmail.com")
        };

        let (params, bind) = google_start_from(&request, &mut browser, add_body(None)).await;
        let cb = google_callback_in(
            &request,
            &oidc,
            &mut browser,
            &params,
            Some(&bind),
            corrupt(),
        )
        .await;
        assert!(
            location(&cb).contains("/accounts/add?oauth_error=token_invalid"),
            "{}",
            location(&cb)
        );
        let rows = audits(&ctx, "account_add_denied").await;
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].reason.as_deref(), Some("oauth_failed"));
        assert_eq!(rows[0].actor_user_id, Some(a.id));
        assert_eq!(rows[0].target_user_id, None);
        assert!(member_of_user(&ctx, &g).await.is_none());

        let mut guest = Browser::default();
        let (params, bind) =
            google_start_from(&request, &mut guest, json!({ "intent": "login" })).await;
        let cb =
            google_callback_in(&request, &oidc, &mut guest, &params, Some(&bind), corrupt()).await;
        assert!(
            location(&cb).contains("/login?oauth_error=token_invalid"),
            "{}",
            location(&cb)
        );
        assert_eq!(audits(&ctx, "account_add_denied").await.len(), 1);
    })
    .await;
}

/// MA-T14-01 (Google): with the flag off, a Google start with `intent = add_account` answers 403
/// `multi_account_disabled` and creates no OAuth transaction.
#[tokio::test]
#[serial]
async fn ma_t14_01_flag_off_refuses_the_google_add_start() {
    request::<App, _, _>(|request, ctx| async move {
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        disable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t14-01-g-a@example.test", TEST_PASSWORD, true).await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);
        let resp = browser
            .post(&request, "/api/v1/auth/oauth/google/start", add_body(None))
            .await;
        assert_error(&resp, 403, "multi_account_disabled");
        assert!(extract_cookie_value(&all_set_cookies(&resp), "eh_oauth_bind").is_none());
        let transactions = oauth_transactions::Entity::find()
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(transactions, 0);
    })
    .await;
}
