//! Integration tests for Finding 35: multi-device session listing/revocation,
//! sliding session renewal (`max_expires_at` cap), and WebAuthn passkeys.

use aws_lc_rs::{
    digest::{digest, SHA256},
    rand::SystemRandom,
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use event_platform::{
    app::App,
    models::_entities::{users, webauthn_challenges},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    requests::multi_account::{
        assert_error, assert_ok, audits, disable_multi_account, enable_multi_account,
        member_of_user, seed_group, session_of, sets, Browser, SESSION,
    },
    support::{
        create_admin, create_session_for_user, create_user, execute, guest_post, login,
        TestRequestSessionExt, TEST_PASSWORD,
    },
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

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
    auth_data.extend_from_slice(&[0u8; 16]); // aaguid
    auth_data.extend_from_slice(&u16::try_from(cred_id.len()).unwrap().to_be_bytes());
    auth_data.extend_from_slice(cred_id);
    auth_data.extend_from_slice(&encode_cose_es256(pub_sec1));

    // CBOR map(3): {"fmt": "none", "attStmt": {}, "authData": bstr}
    let mut obj = vec![0xa3];
    obj.extend_from_slice(&cbor_text("fmt"));
    obj.extend_from_slice(&cbor_text("none"));
    obj.extend_from_slice(&cbor_text("attStmt"));
    obj.push(0xa0);
    obj.extend_from_slice(&cbor_text("authData"));
    obj.extend_from_slice(&cbor_bytes(&auth_data));
    obj
}

#[tokio::test]
#[serial]
async fn multi_device_sessions_list_revoke_and_sliding_renewal_ceiling() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "sessions@example.com", TEST_PASSWORD, true).await;
        let sess1 = login(&request, "sessions@example.com", TEST_PASSWORD).await;
        let sess2 = login(&request, "sessions@example.com", TEST_PASSWORD).await;

        let res = request.get("/api/v1/me/sessions").with_session(&sess1).await;
        assert_eq!(res.status_code(), 200);
        let body = json_body(&res.text());
        let list = body["data"].as_array().unwrap();
        assert_eq!(list.len(), 2);
        let current = list.iter().find(|item| item["is_current"] == true).unwrap();
        let other = list.iter().find(|item| item["is_current"] == false).unwrap();
        assert_eq!(current["auth_method"], "password");
        let current_pid = current["id"].as_str().unwrap().to_string();
        let other_pid = other["id"].as_str().unwrap().to_string();

        // Cannot revoke self via DELETE /me/sessions/{id}
        let self_del = request
            .delete(&format!("/api/v1/me/sessions/{current_pid}"))
            .with_session(&sess1)
            .await;
        assert_eq!(self_del.status_code(), 409);

        // Revoke the second device session cleanly
        let other_del = request
            .delete(&format!("/api/v1/me/sessions/{other_pid}"))
            .with_session(&sess1)
            .await;
        assert_eq!(other_del.status_code(), 204);

        let after_revoke = request.get("/api/v1/me").with_session(&sess2).await;
        assert_eq!(after_revoke.status_code(), 401);

        // Move expires_at back by 1 hour so sliding renewal extends it cleanly up to max_expires_at
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE user_sessions SET expires_at = now() + interval '1 hour' WHERE user_id = {} AND revoked_at IS NULL",
                user.id
            ))
            .await
            .unwrap();
        let renew_res = request.post("/api/v1/auth/renew").with_session(&sess1).await;
        assert_eq!(renew_res.status_code(), 200);
        let renew_body = json_body(&renew_res.text());
        assert!(renew_body["expires_in"].as_u64().unwrap() > 4000);

        // Force expires_at == max_expires_at: further renewal returns 409 session_cannot_renew
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE user_sessions SET max_expires_at = expires_at WHERE user_id = {} AND revoked_at IS NULL",
                user.id
            ))
            .await
            .unwrap();
        let capped = request.post("/api/v1/auth/renew").with_session(&sess1).await;
        assert_eq!(capped.status_code(), 409);
        assert_eq!(json_body(&capped.text())["error"], "session_cannot_renew");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn passkey_register_authenticate_rename_and_revoke_flow() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "passkey@example.com", TEST_PASSWORD, true).await;
        let session = login(&request, "passkey@example.com", TEST_PASSWORD).await;

        // 1. Un-stepped passkey registration fails closed with 403 step_up_required, then
        // succeeds when current_password step-up is supplied.
        let denied_opts = request
            .post("/api/v1/me/passkeys/register/options")
            .with_session(&session)
            .json(&json!({}))
            .await;
        assert_eq!(denied_opts.status_code(), 403);
        assert_eq!(json_body(&denied_opts.text())["error"], "step_up_required");

        let opts_res = request
            .post("/api/v1/me/passkeys/register/options")
            .with_session(&session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(opts_res.status_code(), 200);
        let opts_body = json_body(&opts_res.text());
        let challenge_id = opts_body["challengeId"]
            .as_str()
            .or_else(|| opts_body["challenge_id"].as_str())
            .unwrap()
            .to_string();
        let challenge_b64 = opts_body["options"]["challenge"].as_str().unwrap();
        let user_id_b64 = opts_body["options"]["user"]["id"].as_str().unwrap();
        assert_eq!(user_id_b64, URL_SAFE_NO_PAD.encode(user.pid.as_bytes()));

        // 2. Synthesize P-256 authenticator keypair + attestationObject + clientDataJSON
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref()).unwrap();
        let cred_id = b"test-cred-id-wave5-001";
        let cred_id_b64 = URL_SAFE_NO_PAD.encode(cred_id);
        let att_obj = build_attestation_object("localhost", cred_id, kp.public_key().as_ref());
        let reg_cd = json!({
            "type": "webauthn.create",
            "challenge": challenge_b64,
            "origin": "http://localhost:3000",
            "crossOrigin": false
        })
        .to_string();

        let fin_res = request
            .post("/api/v1/me/passkeys/register/finish")
            .with_session(&session)
            .json(&json!({
                "challenge_id": challenge_id,
                "nickname": "Work YubiKey",
                "credential": {
                    "id": cred_id_b64,
                    "rawId": cred_id_b64,
                    "type": "public-key",
                    "response": {
                        "clientDataJSON": URL_SAFE_NO_PAD.encode(reg_cd.as_bytes()),
                        "attestationObject": URL_SAFE_NO_PAD.encode(&att_obj),
                        "transports": ["usb"]
                    }
                }
            }))
            .await;
        assert_eq!(fin_res.status_code(), 201, "{}", fin_res.text());
        let passkey_pid = json_body(&fin_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // 3. List + rename passkey
        let rename_res = request
            .patch(&format!("/api/v1/me/passkeys/{passkey_pid}"))
            .with_session(&session)
            .json(&json!({ "nickname": "Primary Security Key" }))
            .await;
        assert_eq!(rename_res.status_code(), 200);
        assert_eq!(
            json_body(&rename_res.text())["nickname"],
            "Primary Security Key"
        );

        // 4. Sign in via passkey in a guest session
        let auth_opts =
            guest_post(&request, "/api/v1/auth/passkeys/login/options", &json!({})).await;
        assert_eq!(auth_opts.status_code(), 200);
        let auth_opts_body = json_body(&auth_opts.text());
        let auth_cid = auth_opts_body["challenge_id"].as_str().unwrap().to_string();
        let auth_challenge_b64 = auth_opts_body["options"]["challenge"].as_str().unwrap();

        let assert_cd = json!({
            "type": "webauthn.get",
            "challenge": auth_challenge_b64,
            "origin": "http://localhost:3000",
            "crossOrigin": false
        })
        .to_string();
        let rp_hash = digest(&SHA256, b"localhost");
        let mut auth_data = Vec::new();
        auth_data.extend_from_slice(rp_hash.as_ref());
        auth_data.push(0x05); // UP | UV
        auth_data.extend_from_slice(&2u32.to_be_bytes());
        let cd_hash = digest(&SHA256, assert_cd.as_bytes());
        let mut signed = Vec::new();
        signed.extend_from_slice(&auth_data);
        signed.extend_from_slice(cd_hash.as_ref());
        let sig = kp.sign(&rng, &signed).unwrap();

        let auth_fin = guest_post(
            &request,
            "/api/v1/auth/passkeys/login/finish",
            &json!({
                "challenge_id": auth_cid,
                "credential": {
                    "id": cred_id_b64,
                    "rawId": cred_id_b64,
                    "type": "public-key",
                    "response": {
                        "clientDataJSON": URL_SAFE_NO_PAD.encode(assert_cd.as_bytes()),
                        "authenticatorData": URL_SAFE_NO_PAD.encode(&auth_data),
                        "signature": URL_SAFE_NO_PAD.encode(sig.as_ref()),
                        "userHandle": user_id_b64
                    }
                }
            }),
        )
        .await;
        assert_eq!(auth_fin.status_code(), 200, "{}", auth_fin.text());
        let auth_fin_body = json_body(&auth_fin.text());
        assert_eq!(auth_fin_body["user"]["email"], "passkey@example.com");

        // 5. Revoking passkey without step-up fails closed with 403 step_up_required, then succeeds with password
        let denied_del = request
            .delete(&format!("/api/v1/me/passkeys/{passkey_pid}"))
            .with_session(&session)
            .await;
        assert_eq!(denied_del.status_code(), 403);
        assert_eq!(json_body(&denied_del.text())["error"], "step_up_required");

        let del_res = request
            .delete(&format!("/api/v1/me/passkeys/{passkey_pid}"))
            .with_session(&session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(del_res.status_code(), 204);

        let list_res = request
            .get("/api/v1/me/passkeys")
            .with_session(&session)
            .await;
        assert_eq!(list_res.status_code(), 200);
        assert!(json_body(&list_res.text())["data"]
            .as_array()
            .unwrap()
            .is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn passkey_login_endpoints_enforce_csrf_and_bootstrap_attempt_correlation() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "pk-resilient@example.test", TEST_PASSWORD, true).await;
        let session = login(&request, &user.email, TEST_PASSWORD).await;

        // 1. Both passkey login endpoints reject POST without CSRF header.
        for path in [
            "/api/v1/auth/passkeys/login/options",
            "/api/v1/auth/passkeys/login/finish",
        ] {
            let rejected = request.post(path).with_csrf_origin().json(&json!({})).await;
            assert_eq!(
                rejected.status_code(),
                403,
                "{path} must enforce CSRF protection: {}",
                rejected.text()
            );
            assert_eq!(json_body(&rejected.text())["error"], "csrf_invalid");
        }

        // 2. Enroll passkey with step-up, then sign in with X-Login-Attempt-Id and verify /bootstrap returns attempt_matched: true.
        let reg_opts = request
            .post("/api/v1/me/passkeys/register/options")
            .with_session(&session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(reg_opts.status_code(), 200);
        let reg_opts_body = json_body(&reg_opts.text());
        let reg_cid = reg_opts_body["challenge_id"].as_str().unwrap().to_string();
        let reg_challenge_b64 = reg_opts_body["options"]["challenge"].as_str().unwrap();
        let user_id_b64 = reg_opts_body["options"]["user"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref()).unwrap();
        let cred_id = b"pk-resilient-cred-1".to_vec();
        let cred_id_b64 = URL_SAFE_NO_PAD.encode(&cred_id);
        let att_obj = build_attestation_object("localhost", &cred_id, kp.public_key().as_ref());
        let reg_cd = json!({
            "type": "webauthn.create",
            "challenge": reg_challenge_b64,
            "origin": "http://localhost:3000",
            "crossOrigin": false
        })
        .to_string();

        assert_eq!(
            request
                .post("/api/v1/me/passkeys/register/finish")
                .with_session(&session)
                .json(&json!({
                    "challenge_id": reg_cid,
                    "nickname": "Resilient Key",
                    "credential": {
                        "id": cred_id_b64,
                        "rawId": cred_id_b64,
                        "type": "public-key",
                        "response": {
                            "clientDataJSON": URL_SAFE_NO_PAD.encode(reg_cd.as_bytes()),
                            "attestationObject": URL_SAFE_NO_PAD.encode(&att_obj),
                            "transports": ["usb"]
                        }
                    }
                }))
                .await
                .status_code(),
            201
        );

        let guest = crate::support::fetch_guest_csrf(&request).await;
        let auth_opts = request
            .post("/api/v1/auth/passkeys/login/options")
            .with_guest_csrf(&guest)
            .json(&json!({}))
            .await;
        assert_eq!(auth_opts.status_code(), 200);
        let auth_opts_body = json_body(&auth_opts.text());
        let auth_cid = auth_opts_body["challenge_id"].as_str().unwrap().to_string();
        let auth_challenge_b64 = auth_opts_body["options"]["challenge"].as_str().unwrap();

        let assert_cd = json!({
            "type": "webauthn.get",
            "challenge": auth_challenge_b64,
            "origin": "http://localhost:3000",
            "crossOrigin": false
        })
        .to_string();
        let rp_hash = digest(&SHA256, b"localhost");
        let mut auth_data = Vec::new();
        auth_data.extend_from_slice(rp_hash.as_ref());
        auth_data.push(0x05);
        auth_data.extend_from_slice(&2u32.to_be_bytes());
        let cd_hash = digest(&SHA256, assert_cd.as_bytes());
        let mut signed = Vec::new();
        signed.extend_from_slice(&auth_data);
        signed.extend_from_slice(cd_hash.as_ref());
        let sig = kp.sign(&rng, &signed).unwrap();

        let attempt_id = "passkey-attempt-correlation-123";
        let auth_fin = request
            .post("/api/v1/auth/passkeys/login/finish")
            .with_guest_csrf(&guest)
            .add_header("x-login-attempt-id", attempt_id)
            .json(&json!({
                "challenge_id": auth_cid,
                "credential": {
                    "id": cred_id_b64,
                    "rawId": cred_id_b64,
                    "type": "public-key",
                    "response": {
                        "clientDataJSON": URL_SAFE_NO_PAD.encode(assert_cd.as_bytes()),
                        "authenticatorData": URL_SAFE_NO_PAD.encode(&auth_data),
                        "signature": URL_SAFE_NO_PAD.encode(sig.as_ref()),
                        "userHandle": user_id_b64
                    }
                }
            }))
            .await;
        assert_eq!(auth_fin.status_code(), 200, "{}", auth_fin.text());
        let pk_session =
            crate::support::extract_session_from_login_response(&auth_fin, "eh_session");

        let boot_matched = request
            .get("/api/v1/auth/bootstrap")
            .add_header("cookie", pk_session.cookie_value())
            .add_header("x-login-attempt-id", attempt_id)
            .await;
        assert_eq!(boot_matched.status_code(), 200);
        assert_eq!(json_body(&boot_matched.text())["attempt_matched"], true);

        let boot_other = request
            .get("/api/v1/auth/bootstrap")
            .add_header("cookie", pk_session.cookie_value())
            .add_header("x-login-attempt-id", "passkey-attempt-mismatch-999")
            .await;
        assert_eq!(json_body(&boot_other.text())["attempt_matched"], false);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Multi-account Switch: passkey sign-in placed in the browser's account group
// (ADR-multi-account 3.5.1, 3.7). Tests are named after the THREAT-MODEL cases they prove.
// ---------------------------------------------------------------------------------------------

const PASSKEY_OPTIONS: &str = "/api/v1/auth/passkeys/login/options";
const PASSKEY_FINISH: &str = "/api/v1/auth/passkeys/login/finish";

/// An ES256 passkey stored for a user; assertions are signed here, with or without the UV flag.
pub(crate) struct TestPasskey {
    keypair: EcdsaKeyPair,
    cred_id: Vec<u8>,
    user_handle: String,
    sign_count: u32,
}

impl TestPasskey {
    pub(crate) async fn insert(ctx: &AppContext, user: &users::Model, tag: &str) -> Self {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let keypair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref()).unwrap();
        let cred_id = format!("ma-passkey-{tag}").into_bytes();
        let cose = encode_cose_es256(keypair.public_key().as_ref());
        execute(
            ctx,
            "INSERT INTO user_passkeys \
               (pid, user_id, credential_id, credential_id_b64url, public_key_cose, nickname) \
             VALUES (gen_random_uuid(), $1, $2, $3, $4, 'Test key')",
            vec![
                user.id.into(),
                cred_id.clone().into(),
                URL_SAFE_NO_PAD.encode(&cred_id).into(),
                cose.into(),
            ],
        )
        .await;
        Self {
            keypair,
            cred_id,
            user_handle: URL_SAFE_NO_PAD.encode(user.pid.as_bytes()),
            sign_count: 0,
        }
    }

    fn id(&self) -> String {
        URL_SAFE_NO_PAD.encode(&self.cred_id)
    }

    /// A signed assertion for `challenge_b64` (`UP`, plus `UV` when `uv`).
    fn assertion(&mut self, challenge_b64: &str, uv: bool) -> Value {
        self.sign_count += 1;
        let client_data = json!({
            "type": "webauthn.get",
            "challenge": challenge_b64,
            "origin": "http://localhost:3000",
            "crossOrigin": false
        })
        .to_string();
        let mut auth_data = digest(&SHA256, b"localhost").as_ref().to_vec();
        auth_data.push(if uv { 0x05 } else { 0x01 });
        auth_data.extend_from_slice(&self.sign_count.to_be_bytes());
        let mut signed = auth_data.clone();
        signed.extend_from_slice(digest(&SHA256, client_data.as_bytes()).as_ref());
        let sig = self.keypair.sign(&SystemRandom::new(), &signed).unwrap();
        json!({
            "id": self.id(),
            "rawId": self.id(),
            "type": "public-key",
            "response": {
                "clientDataJSON": URL_SAFE_NO_PAD.encode(client_data.as_bytes()),
                "authenticatorData": URL_SAFE_NO_PAD.encode(&auth_data),
                "signature": URL_SAFE_NO_PAD.encode(sig.as_ref()),
                "userHandle": self.user_handle
            }
        })
    }
}

/// `(challenge_id, challenge)` of an options response.
fn challenge_of(resp: &axum_test::TestResponse) -> (String, String) {
    assert_eq!(resp.status_code(), 200, "{}", resp.text());
    let body = json_body(&resp.text());
    (
        body["challenge_id"]
            .as_str()
            .expect("challenge_id")
            .to_string(),
        body["options"]["challenge"]
            .as_str()
            .expect("challenge")
            .to_string(),
    )
}

async fn passkey_finish(
    browser: &mut Browser,
    server: &TestServer,
    challenge_id: &str,
    credential: Value,
    intent: Option<&str>,
    reauth: Option<Uuid>,
) -> axum_test::TestResponse {
    let mut body = json!({ "challenge_id": challenge_id, "credential": credential });
    if let Some(intent) = intent {
        body["intent"] = json!(intent);
    }
    if let Some(reauth) = reauth {
        body["reauth_account_id"] = json!(reauth);
    }
    browser.post(server, PASSKEY_FINISH, body).await
}

/// Discoverable options, then an assertion of `passkey` (with UV when `uv`).
pub(crate) async fn passkey_sign_in(
    browser: &mut Browser,
    server: &TestServer,
    passkey: &mut TestPasskey,
    uv: bool,
    intent: Option<&str>,
    reauth: Option<Uuid>,
) -> axum_test::TestResponse {
    let opts = browser.post(server, PASSKEY_OPTIONS, json!({})).await;
    let (challenge_id, challenge) = challenge_of(&opts);
    let credential = passkey.assertion(&challenge, uv);
    passkey_finish(browser, server, &challenge_id, credential, intent, reauth).await
}

/// MA-T1-05 (passkey): a plain passkey sign-in that presents a valid session revokes it as
/// `login_replaced` and issues a different session.
#[tokio::test]
#[serial]
async fn ma_t1_05_passkey_login_replaces_the_presented_session() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "ma-t1-05-pk@example.test", TEST_PASSWORD, true).await;
        let mut key = TestPasskey::insert(&ctx, &user, "t1-05").await;
        let other = create_user(&ctx, "ma-t1-05-pk-other@example.test", TEST_PASSWORD, true).await;
        let presented = create_session_for_user(&ctx, &other).await;
        let mut browser = Browser::with(Some(&presented.secret), None);
        assert_ok(&passkey_sign_in(&mut browser, &request, &mut key, true, None, None).await);
        let replaced = session_of(&ctx, &presented.secret).await;
        assert_eq!(replaced.revoked_reason.as_deref(), Some("login_replaced"));
        let fresh = browser.session.clone().expect("new session");
        assert_ne!(fresh, presented.secret);
        assert_eq!(session_of(&ctx, &fresh).await.user_id, user.id);
    })
    .await;
}

/// MA-T1-06 (passkey): Add Account and the re-authentication of that member by passkey each
/// issue a session whose cookie differs from every presented value.
#[tokio::test]
#[serial]
async fn ma_t1_06_passkey_add_and_reauth_issue_fresh_sessions() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t1-06-pk-a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "ma-t1-06-pk-b@example.test", TEST_PASSWORD, true).await;
        let mut key = TestPasskey::insert(&ctx, &b, "t1-06").await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);

        let presented = browser.cookie_header();
        let resp = passkey_sign_in(
            &mut browser,
            &request,
            &mut key,
            false,
            Some("add_account"),
            None,
        )
        .await;
        assert_ok(&resp);
        let added = browser.session.clone().expect("session");
        assert!(!presented.contains(&added), "{presented}");
        let added_session = session_of(&ctx, &added).await;
        assert_eq!(added_session.user_id, b.id);
        let member = member_of_user(&ctx, &b).await.expect("member");
        assert_eq!(member.session_id, Some(added_session.id));

        let presented = browser.cookie_header();
        let resp = passkey_sign_in(
            &mut browser,
            &request,
            &mut key,
            false,
            Some("add_account"),
            Some(member.pid),
        )
        .await;
        assert_ok(&resp);
        let renewed = browser.session.clone().expect("session");
        assert!(!presented.contains(&renewed), "{presented}");
        let renewed_session = session_of(&ctx, &renewed).await;
        assert_ne!(renewed_session.pid, added_session.pid);
        let again = member_of_user(&ctx, &b).await.expect("member");
        assert_eq!(
            (again.id, again.session_id),
            (member.id, Some(renewed_session.id))
        );
    })
    .await;
}

/// MA-T3-12 (passkey): re-authenticating member B with C's passkey answers 409
/// `reauth_account_mismatch`; no session, B's member row unchanged, C not added.
#[tokio::test]
#[serial]
async fn ma_t3_12_passkey_reauth_with_another_accounts_passkey_is_409() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t3-12-pk-a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "ma-t3-12-pk-b@example.test", TEST_PASSWORD, true).await;
        let c = create_user(&ctx, "ma-t3-12-pk-c@example.test", TEST_PASSWORD, true).await;
        let mut c_key = TestPasskey::insert(&ctx, &c, "t3-12").await;
        let seeded = seed_group(&ctx, &[&a, &b]).await;
        let b_id = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);
        let resp = passkey_sign_in(
            &mut browser,
            &request,
            &mut c_key,
            true,
            Some("add_account"),
            Some(b_id),
        )
        .await;
        assert_error(&resp, 409, "reauth_account_mismatch");
        assert!(!sets(&resp, SESSION));
        assert_eq!(
            member_of_user(&ctx, &b).await.expect("member").session_id,
            Some(seeded.members[1].session.id)
        );
        assert!(member_of_user(&ctx, &c).await.is_none());
        let rows = audits(&ctx, "account_add_denied").await;
        assert_eq!(
            rows.last().and_then(|r| r.reason.as_deref()),
            Some("reauth_account_mismatch")
        );
        assert_eq!(rows.last().and_then(|r| r.target_user_id), Some(b.id));
    })
    .await;
}

/// MA-T5-12: adding a privileged member's account again by passkey without the UV flag answers
/// 409 `account_reauth_required {reason: privileged, account_id}` and rolls the sign-in back; with
/// UV it succeeds and the member is repointed (A4).
#[tokio::test]
#[serial]
async fn ma_t5_12_passkey_add_into_a_privileged_member_needs_uv() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t5-12-a@example.test", TEST_PASSWORD, true).await;
        let m = create_admin(&ctx, "ma-t5-12-admin@example.test").await;
        let mut key = TestPasskey::insert(&ctx, &m, "t5-12").await;
        let seeded = seed_group(&ctx, &[&a, &m]).await;
        let m_id = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);

        let resp = passkey_sign_in(
            &mut browser,
            &request,
            &mut key,
            false,
            Some("add_account"),
            None,
        )
        .await;
        assert_error(&resp, 409, "account_reauth_required");
        let errors = &json_body(&resp.text())["errors"];
        assert_eq!(errors["reason"], "privileged", "{errors}");
        assert_eq!(errors["account_id"], m_id.to_string(), "{errors}");
        assert!(!sets(&resp, SESSION));
        assert_eq!(
            member_of_user(&ctx, &m).await.expect("member").session_id,
            Some(seeded.members[1].session.id)
        );

        let resp = passkey_sign_in(
            &mut browser,
            &request,
            &mut key,
            true,
            Some("add_account"),
            None,
        )
        .await;
        assert_ok(&resp);
        let active = session_of(&ctx, browser.session.as_deref().expect("session")).await;
        assert_eq!(active.user_id, m.id);
        assert_eq!(
            member_of_user(&ctx, &m).await.expect("member").session_id,
            Some(active.id)
        );
    })
    .await;
}

/// MA-T10-05, MA-T15-06 (passkey part): a member locked out by failed passwords cannot be
/// switched to (403 `{locked}`), but a passkey re-authentication still works (passkey sign-in
/// does not check `locked_until`, existing policy).
#[tokio::test]
#[serial]
async fn ma_t10_05_ma_t15_06_locked_member_reauthenticates_by_passkey() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t10-05-pk-a@example.test", TEST_PASSWORD, true).await;
        let v = create_user(&ctx, "ma-t10-05-pk-v@example.test", TEST_PASSWORD, true).await;
        let mut key = TestPasskey::insert(&ctx, &v, "t10-05").await;
        let seeded = seed_group(&ctx, &[&a, &v]).await;
        let v_id = seeded.members[1].member.pid;
        execute(
            &ctx,
            "UPDATE users SET locked_until = now() + interval '15 minutes' WHERE id = $1",
            vec![v.id.into()],
        )
        .await;
        let mut browser = seeded.browser(0);
        let resp = browser.switch_to(&request, v_id).await;
        assert_error(&resp, 403, "account_reauth_required");
        assert_eq!(json_body(&resp.text())["errors"]["reason"], "locked");

        let resp = passkey_sign_in(
            &mut browser,
            &request,
            &mut key,
            false,
            Some("add_account"),
            Some(v_id),
        )
        .await;
        assert_ok(&resp);
        let active = session_of(&ctx, browser.session.as_deref().expect("session")).await;
        assert_eq!(active.user_id, v.id);
        assert_eq!(
            member_of_user(&ctx, &v).await.expect("member").session_id,
            Some(active.id)
        );
    })
    .await;
}

/// MA-T10-07, MA-T11-09 (passkey): options for a privileged member bind the challenge to its
/// user with UV required and list its passkeys; an assertion without UV is 400
/// `invalid_webauthn_response` (one `account_add_denied` row); a discoverable challenge finished
/// with `reauth_account_id` is 401 `webauthn_challenge_invalid`; neither creates a session. An
/// ordinary member accepts a discoverable challenge.
#[tokio::test]
#[serial]
async fn ma_t10_07_ma_t11_09_privileged_reauth_needs_a_bound_uv_challenge() {
    request::<App, _, _>(|request, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t10-07-a@example.test", TEST_PASSWORD, true).await;
        let m = create_admin(&ctx, "ma-t10-07-admin@example.test").await;
        let b = create_user(&ctx, "ma-t10-07-b@example.test", TEST_PASSWORD, true).await;
        let mut m_key = TestPasskey::insert(&ctx, &m, "t10-07-m").await;
        let mut b_key = TestPasskey::insert(&ctx, &b, "t10-07-b").await;
        let seeded = seed_group(&ctx, &[&a, &m, &b]).await;
        let m_id = seeded.members[1].member.pid;
        let b_id = seeded.members[2].member.pid;
        let mut browser = seeded.browser(0);

        let opts = browser
            .post(
                &request,
                PASSKEY_OPTIONS,
                json!({ "reauth_account_id": m_id }),
            )
            .await;
        let (challenge_id, challenge) = challenge_of(&opts);
        let options = &json_body(&opts.text())["options"];
        assert_eq!(options["userVerification"], "required", "{options}");
        let allowed: Vec<&str> = options["allowCredentials"]
            .as_array()
            .expect("allowCredentials")
            .iter()
            .filter_map(|d| d["id"].as_str())
            .collect();
        assert_eq!(allowed, vec![m_key.id().as_str()]);
        let row = webauthn_challenges::Entity::find()
            .filter(
                webauthn_challenges::Column::ChallengeId
                    .eq(Uuid::parse_str(&challenge_id).unwrap()),
            )
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("challenge row");
        assert_eq!(row.user_id, Some(m.id));
        assert_eq!(row.user_verification, "required");
        assert_eq!(row.kind, "authentication");

        let credential = m_key.assertion(&challenge, false);
        let resp = passkey_finish(
            &mut browser,
            &request,
            &challenge_id,
            credential,
            Some("add_account"),
            Some(m_id),
        )
        .await;
        assert_error(&resp, 400, "invalid_webauthn_response");
        assert!(!sets(&resp, SESSION));
        let rows = audits(&ctx, "account_add_denied").await;
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].reason.as_deref(), Some("invalid_webauthn_response"));
        assert_eq!(rows[0].actor_user_id, Some(a.id));
        assert_eq!(rows[0].target_user_id, None);

        let resp = passkey_sign_in(
            &mut browser,
            &request,
            &mut m_key,
            true,
            Some("add_account"),
            Some(m_id),
        )
        .await;
        assert_error(&resp, 401, "webauthn_challenge_invalid");
        assert!(!sets(&resp, SESSION));
        assert_eq!(
            member_of_user(&ctx, &m).await.expect("member").session_id,
            Some(seeded.members[1].session.id)
        );

        let resp = passkey_sign_in(
            &mut browser,
            &request,
            &mut b_key,
            false,
            Some("add_account"),
            Some(b_id),
        )
        .await;
        assert_ok(&resp);
        assert_eq!(
            session_of(&ctx, browser.session.as_deref().expect("session"))
                .await
                .user_id,
            b.id
        );
    })
    .await;
}

/// MA-T14-01 (passkey): with the flag off, options with `reauth_account_id` and a finish with
/// `intent = add_account` answer 403 `multi_account_disabled` before the assertion is checked:
/// the challenge stays usable for a plain sign-in.
#[tokio::test]
#[serial]
async fn ma_t14_01_flag_off_refuses_passkey_add_before_the_assertion() {
    request::<App, _, _>(|request, ctx| async move {
        disable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t14-01-pk-a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "ma-t14-01-pk-b@example.test", TEST_PASSWORD, true).await;
        let mut key = TestPasskey::insert(&ctx, &b, "t14-01").await;
        let a_session = create_session_for_user(&ctx, &a).await;
        let mut browser = Browser::with(Some(&a_session.secret), None);

        let resp = browser
            .post(
                &request,
                PASSKEY_OPTIONS,
                json!({ "reauth_account_id": Uuid::new_v4() }),
            )
            .await;
        assert_error(&resp, 403, "multi_account_disabled");

        let opts = browser.post(&request, PASSKEY_OPTIONS, json!({})).await;
        let (challenge_id, challenge) = challenge_of(&opts);
        let credential = key.assertion(&challenge, true);
        let resp = passkey_finish(
            &mut browser,
            &request,
            &challenge_id,
            credential,
            Some("add_account"),
            None,
        )
        .await;
        assert_error(&resp, 403, "multi_account_disabled");
        assert!(!sets(&resp, SESSION));

        let credential = key.assertion(&challenge, true);
        let resp = passkey_finish(
            &mut browser,
            &request,
            &challenge_id,
            credential,
            None,
            None,
        )
        .await;
        assert_ok(&resp);
        assert_eq!(
            session_of(&ctx, browser.session.as_deref().expect("session"))
                .await
                .user_id,
            b.id
        );
    })
    .await;
}
