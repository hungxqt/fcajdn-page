//! Integration tests for Finding 35: multi-device session listing/revocation,
//! sliding session renewal (`max_expires_at` cap), and WebAuthn passkeys.

use aws_lc_rs::{
    digest::{digest, SHA256},
    rand::SystemRandom,
    signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use event_platform::app::App;
use loco_rs::testing::prelude::*;
use sea_orm::ConnectionTrait;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{create_user, guest_post, login, TestRequestSessionExt, TEST_PASSWORD};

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
