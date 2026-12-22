//! No secret of the account flows leaks into logs, response bodies or metrics (Multi-account
//! Switch level B, ADR-multi-account 3.11, THREAT-MODEL T11, location "L"), and the nginx
//! template keeps auth responses out of caches and query strings out of the access log.

use std::sync::Arc;

use event_platform::{
    app::App,
    services::{metrics::MetricsSnapshotCache, totp_mfa::totp_code_for_step},
};
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

use crate::{
    requests::{
        google_oidc::{enable_google_oauth, google_user, TEST_CLIENT_ID, TEST_CLIENT_SECRET},
        multi_account::{account_id, assert_ok, enable_multi_account, Browser, GROUP, SESSION},
        sessions_and_passkeys::{passkey_sign_in, TestPasskey},
        totp_mfa::{mfa_step, password_step, totp_user},
    },
    support::{
        all_set_cookies, create_admin, create_session_for_user, create_user, log_capture,
        mock_oidc::{MockIdTokenClaimsSpec, MockOidcServer},
        TEST_PASSWORD,
    },
};

const FLAG: &str = "/api/v1/admin/settings/multi-account";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

/// Everything a flow handed out that must never be logged, and the response bodies to check.
#[derive(Default)]
struct Secrets {
    /// Long random values (tokens, cookie values, codes, passwords): never in the logs.
    values: Vec<String>,
    /// Raw session and group tokens from `Set-Cookie`: never in a response body either (MA-T11-03).
    cookie_tokens: Vec<String>,
    /// Six-digit TOTP codes: never logged as a value (quoted, or after `=` or `: `).
    codes: Vec<String>,
    bodies: Vec<String>,
}

impl Secrets {
    fn value(&mut self, value: &str) {
        if value.len() >= 8 && !self.values.iter().any(|v| v == value) {
            self.values.push(value.to_string());
        }
    }

    fn cookie_token(&mut self, value: &str) {
        self.value(value);
        if !self.cookie_tokens.iter().any(|v| v == value) {
            self.cookie_tokens.push(value.to_string());
        }
    }

    /// What the jar holds after a step: cookie values and the CSRF token.
    fn jar(&mut self, browser: &Browser) {
        for token in [&browser.session, &browser.group].into_iter().flatten() {
            self.cookie_token(token);
        }
        for value in [&browser.pre, &browser.csrf, &browser.extra]
            .into_iter()
            .flatten()
        {
            self.value(value);
        }
    }

    /// Record a response: its cookie values, token fields of its body, and the body itself.
    fn response(&mut self, response: &axum_test::TestResponse, browser: &Browser) {
        for raw in all_set_cookies(response) {
            let Some((name, value)) = raw.split(';').next().and_then(|p| p.split_once('=')) else {
                continue;
            };
            if value.is_empty() {
                continue;
            }
            if name == SESSION || name == GROUP {
                self.cookie_token(value);
            } else {
                self.value(value);
            }
        }
        let body = response.text();
        if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
            for key in ["csrf_token", "mfa_challenge_token", "step_up_token"] {
                if let Some(value) = parsed.get(key).and_then(Value::as_str) {
                    self.value(value);
                }
            }
        }
        self.bodies.push(body);
        self.jar(browser);
    }

    fn assert_absent_from(&self, logs: &str) {
        assert!(!logs.is_empty(), "the capture recorded the flows");
        for value in &self.values {
            assert!(
                !logs.contains(value.as_str()),
                "a secret starting {:?} reached the logs",
                &value[..6]
            );
        }
        for code in &self.codes {
            for shape in [
                format!("\"{code}\""),
                format!("={code}"),
                format!(": {code}"),
            ] {
                assert!(!logs.contains(&shape), "a TOTP code reached the logs");
            }
        }
        for token in &self.cookie_tokens {
            for body in &self.bodies {
                assert!(
                    !body.contains(token.as_str()),
                    "a Set-Cookie token appears in a response body: {body}"
                );
            }
        }
    }
}

/// A Google `add_account` round trip from `browser` at the mock issuer; returns the callback.
async fn google_add(
    server: &loco_rs::TestServer,
    oidc: &MockOidcServer,
    browser: &mut Browser,
    secrets: &mut Secrets,
    sub: &str,
    email: &str,
) -> axum_test::TestResponse {
    let start = browser
        .post(
            server,
            "/api/v1/auth/oauth/google/start",
            json!({ "intent": "add_account", "redirect_after": "/events" }),
        )
        .await;
    assert_ok(&start);
    secrets.response(&start, browser);
    let bind = all_set_cookies(&start)
        .iter()
        .find_map(|c| c.strip_prefix("eh_oauth_bind="))
        .and_then(|rest| rest.split(';').next())
        .expect("binding cookie")
        .to_string();
    let url = reqwest::Url::parse(
        json_body(&start.text())["authorize_url"]
            .as_str()
            .expect("authorize_url"),
    )
    .expect("authorize url");
    let param = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
            .unwrap_or_else(|| panic!("authorize_url carries {key}"))
    };
    let (state, nonce) = (param("state"), param("nonce"));
    let code = oidc.issue_code(
        Some(&param("code_challenge")),
        Some(&param("redirect_uri")),
        MockIdTokenClaimsSpec {
            sub: sub.to_string(),
            email: Some(email.to_string()),
            nonce: Some(nonce),
            ..Default::default()
        },
    );
    for value in [&bind, &state, &code] {
        secrets.value(value);
    }
    browser.extra = Some(format!("eh_oauth_bind={bind}"));
    let callback = browser
        .get(
            server,
            &format!("/api/v1/auth/oauth/google/callback?code={code}&state={state}"),
        )
        .await;
    browser.extra = None;
    secrets.response(&callback, browser);
    callback
}

/// MA-T11-01, MA-T11-03: tracing output captured at TRACE over Add Account by password, by
/// password + TOTP, by passkey and by Google, a switch carrying a step-up cookie, Remove, Logout
/// Current, a context mismatch, Logout All Accounts, Regroup and the flag toggle holds no session,
/// group, CSRF, step-up or MFA-challenge token, no password, TOTP or recovery code, no OAuth
/// `code` or `state`, and no other cookie value; no response body carries a session or group
/// token from `Set-Cookie`.
#[tokio::test]
#[serial]
async fn ma_t11_01_ma_t11_03_account_flows_leak_no_secret() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let oidc = MockOidcServer::start(TEST_CLIENT_ID, TEST_CLIENT_SECRET).await;
        enable_google_oauth(&ctx, &oidc);
        let admin = create_admin(&ctx, "ma-t11-01-admin@example.test").await;
        let a = create_user(&ctx, "ma-t11-01-a@example.test", TEST_PASSWORD, true).await;
        let p = create_user(&ctx, "ma-t11-01-p@example.test", TEST_PASSWORD, true).await;
        let t = create_user(&ctx, "ma-t11-01-t@example.test", TEST_PASSWORD, true).await;
        let (t, totp_secret, recovery_codes, step) = totp_user(&server, &ctx, t).await;
        let k = create_user(&ctx, "ma-t11-01-k@example.test", TEST_PASSWORD, true).await;
        let mut key = TestPasskey::insert(&ctx, &k, "ma-t11-01").await;
        let g = google_user(&ctx, &oidc, "ma-t11-01-g@gmail.com", "sub-ma-t11-01", false).await;

        let mut secrets = Secrets::default();
        secrets.value(TEST_PASSWORD);
        for code in &recovery_codes {
            secrets.value(code);
        }

        log_capture::start();

        // Add Account by password, password + TOTP, passkey and Google.
        let mut browser = Browser::default();
        let resp = browser.login(&server, &a.email, None, None).await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);
        let resp = browser.add_account(&server, &p.email).await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);
        let challenge =
            password_step(&mut browser, &server, &t.email, Some("add_account"), None).await;
        secrets.value(&challenge);
        let code = totp_code_for_step(&totp_secret, step + 1).unwrap();
        secrets.codes.push(code.clone());
        let resp = mfa_step(
            &mut browser,
            &server,
            &challenge,
            &code,
            Some("add_account"),
            None,
        )
        .await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);
        let resp = passkey_sign_in(
            &mut browser,
            &server,
            &mut key,
            true,
            Some("add_account"),
            None,
        )
        .await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);
        let resp = google_add(
            &server,
            &oidc,
            &mut browser,
            &mut secrets,
            "sub-ma-t11-01",
            &g.email,
        )
        .await;
        assert_eq!(resp.status_code(), 303, "{}", resp.text());

        // A switch while a step-up proof is in the jar (the switch clears it).
        let resp = browser
            .post(
                &server,
                "/api/v1/me/step-up/verify",
                json!({ "action": "totp_setup", "current_password": TEST_PASSWORD }),
            )
            .await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);
        let step_up = all_set_cookies(&resp)
            .iter()
            .find_map(|c| c.strip_prefix("eh_step_up="))
            .and_then(|rest| rest.split(';').next())
            .expect("step-up cookie")
            .to_string();
        browser.extra = Some(format!("eh_step_up={step_up}"));
        let list = browser.get(&server, "/api/v1/auth/accounts").await;
        assert_ok(&list);
        secrets.response(&list, &browser);
        let list = json_body(&list.text());
        assert_eq!(list["accounts"].as_array().unwrap().len(), 5, "{list}");
        let resp = browser.switch_to(&server, account_id(&list, &a)).await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);
        browser.extra = None;

        // Remove, Logout Current, a switch from the chooser, a context mismatch.
        let resp = browser.remove(&server, account_id(&list, &p)).await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);
        let resp = browser.logout(&server).await;
        assert_eq!(resp.status_code(), 204, "{}", resp.text());
        secrets.response(&resp, &browser);
        let resp = browser.switch_to(&server, account_id(&list, &t)).await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);
        let resp = browser
            .req(server.get("/api/v1/me"))
            .add_header("x-account-context", a.pid.to_string())
            .await;
        assert_eq!(resp.status_code(), 409, "{}", resp.text());
        secrets.response(&resp, &browser);

        // Logout All Accounts.
        let resp = browser.logout_all_accounts(&server).await;
        assert_ok(&resp);
        secrets.response(&resp, &browser);

        // Regroup after a lost group token.
        let mut second = Browser::default();
        let resp = second.login(&server, &a.email, None, None).await;
        assert_ok(&resp);
        secrets.response(&resp, &second);
        let resp = second.add_account(&server, &p.email).await;
        assert_ok(&resp);
        secrets.response(&resp, &second);
        second.group = None;
        let resp = second.regroup(&server).await;
        assert_ok(&resp);
        secrets.response(&resp, &second);

        // Flag toggle.
        let admin_session = create_session_for_user(&ctx, &admin).await;
        let mut admin_browser = Browser::with(Some(&admin_session.secret), None);
        for enabled in [false, true] {
            admin_browser.refresh_csrf(&server).await;
            let resp = admin_browser
                .req(server.patch(FLAG))
                .add_header(
                    "x-csrf-token",
                    admin_browser.csrf.clone().unwrap_or_default(),
                )
                .json(&json!({ "enabled": enabled }))
                .await;
            assert_ok(&resp);
            secrets.response(&resp, &admin_browser);
        }

        let logs = log_capture::stop();
        secrets.assert_absent_from(&logs);
    })
    .await;
}

/// MA-T11-07: after account operations, `/_metrics` exports the two account metric families and
/// no user pid or email in any label.
#[tokio::test]
#[serial]
async fn ma_t11_07_account_metrics_carry_no_user_identifier() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let a = create_user(&ctx, "ma-t11-07-a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "ma-t11-07-b@example.test", TEST_PASSWORD, true).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &a.email, None, None).await);
        assert_ok(&browser.add_account(&server, &b.email).await);
        let (_, list) = browser.list(&server).await;
        let a_id = account_id(&list, &a);
        assert_ok(&browser.switch_to(&server, a_id).await);
        let mismatch = browser
            .req(server.get("/api/v1/me"))
            .add_header("x-account-context", b.pid.to_string())
            .await;
        assert_eq!(mismatch.status_code(), 409, "{}", mismatch.text());

        if let Some(cache) = ctx.shared_store.get::<Arc<MetricsSnapshotCache>>() {
            cache.invalidate().await;
        }
        let metrics = server.get("/_metrics").await;
        assert_eq!(metrics.status_code(), 200, "{}", metrics.text());
        let text = metrics.text();
        for family in [
            "event_platform_auth_account_ops_total{",
            "event_platform_auth_account_context_mismatch_total{",
        ] {
            assert!(text.contains(family), "missing {family}");
        }
        assert!(
            text.contains("op=\"switch\",outcome=\"success\""),
            "switch counted"
        );
        for user in [&a, &b] {
            assert!(
                !text.contains(&user.pid.to_string()),
                "a user pid in /_metrics"
            );
            assert!(!text.contains(&user.email), "an email in /_metrics");
        }
        assert!(
            !text.contains(&a_id.to_string()),
            "a member pid in /_metrics"
        );
        assert!(!text.contains("@example.test"));
    })
    .await;
}

/// The `location /api/v1/auth/ { ... }` block of the nginx template. Its `${PROXY_*}` placeholders
/// hold braces too, so the block ends at the first line that is only `}`.
fn auth_location_block(nginx: &str) -> &str {
    let start = nginx
        .find("location /api/v1/auth/ {")
        .expect("location /api/v1/auth/ block");
    let block = &nginx[start..];
    let mut end = 0;
    for line in block.split_inclusive('\n') {
        if line.trim() == "}" {
            return &block[..end];
        }
        end += line.len();
    }
    panic!("unterminated location /api/v1/auth/ block");
}

/// MA-T11-04 (config part): nginx never caches `/api/v1/auth/` responses (where the account
/// endpoints live) and its access log format records `$uri`, without query string or headers.
#[test]
fn ma_t11_04_nginx_keeps_auth_out_of_caches_and_queries_out_of_logs() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("deploy/nginx/nginx.conf.template");
    let nginx = std::fs::read_to_string(path).expect("read nginx.conf.template");
    let auth = auth_location_block(&nginx);
    assert!(auth.contains("proxy_no_cache 1;"), "{auth}");
    assert!(auth.contains("proxy_cache_bypass 1;"), "{auth}");

    let format_start = nginx.find("log_format safe").expect("log_format safe");
    let format_end = nginx[format_start..].find(';').expect("log_format end") + format_start;
    let format = &nginx[format_start..format_end];
    assert!(format.contains("$uri"), "{format}");
    for leaky in [
        "$request_uri",
        "$args",
        "$query_string",
        "$request ",
        "$http_",
    ] {
        assert!(
            !format.contains(leaky),
            "log_format safe uses {leaky}: {format}"
        );
    }
    assert!(nginx.contains("access_log /dev/stdout safe;"));
}
