//! Integration tests for App-Layer HTTP Rate Limiting (`Wave 4 — Finding 28`):
//! - Campus-NAT fairness (`auth_ip: 60/m burst 20` vs `auth_email: 5/m burst 3`)
//! - IPv6 `/64` prefix canonicalization + HMAC key privacy (zero plaintext email/IP in DB)
//! - Authenticated `sensitive_account`, `registrations_and_submissions`, `feedback`, and public
//!   `certificate_verify` & `unsubscribe` rate limits with `Retry-After` & `Cache-Control: no-store`
//! - `API-71` unlocked invalid-credential precheck + `check_in_invalid` limiter + Finding 23 `403`
//! - `/_metrics` counter export + `purge_history` cleanup.

use std::sync::Arc;

use axum::http::header;
use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::event_participations, event_tickets::Model as TicketModel,
        http_rate_limits::Model as HttpRateLimitModel,
    },
    services::{metrics::MetricsSnapshotCache, ops},
    settings::{AppSettings, BucketRule},
};
use loco_rs::testing::prelude::*;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Statement, TransactionTrait,
};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, fetch_guest_csrf, insert_event, login,
    TestRequestSessionExt, TEST_PASSWORD,
};

async fn guest_post_with_headers<B: serde::Serialize>(
    request: &loco_rs::TestServer,
    path: &str,
    body: &B,
    headers: &[(&str, &str)],
) -> axum_test::TestResponse {
    let guest = fetch_guest_csrf(request).await;
    let mut req = request.post(path).with_guest_csrf(&guest);
    for &(name, value) in headers {
        let h_name = axum::http::header::HeaderName::from_bytes(name.as_bytes()).unwrap();
        let h_val = axum::http::header::HeaderValue::from_str(value).unwrap();
        req = req.add_header(h_name, h_val);
    }
    req.json(body).await
}

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn overwrite_rate_limits(
    ctx: &loco_rs::app::AppContext,
    mutate: impl FnOnce(&mut event_platform::settings::HttpRateLimitSettings),
) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    mutate(&mut custom.http_rate_limit);
    ctx.shared_store.insert(Arc::new(custom));
}

#[tokio::test]
#[serial]
async fn campus_nat_fairness_and_multi_ip_email_blocking_preserve_privacy() {
    request::<App, _, _>(|request, ctx| async move {
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.enforce_unresolved_ip = false;
            rl.auth_ip = BucketRule::new(60, 20);
            rl.auth_email = BucketRule::new(5, 3);
        });

        let target_email = "target-nat-victim@example.test";
        let _u = create_user(&ctx, target_email, TEST_PASSWORD, true).await;

        // 15 distinct students behind ONE shared campus NAT IP all succeed (`burst=20`).
        for i in 0..15 {
            let email = format!("nat-student-{i}@example.test");
            let resp = guest_post_with_headers(
                &request,
                "/api/v1/auth/register",
                &json!({
                    "email": email,
                    "password": TEST_PASSWORD,
                    "name": format!("Student {i}")
                }),
                &[("X-Forwarded-For", "203.0.113.50")],
            )
            .await;
            assert_eq!(resp.status_code(), 202, "student {i}: {}", resp.text());
        }

        // Distributed brute-force across 4 DIFFERENT IPs targeting ONE email -> 4th gets `429 rate_limited`.
        for i in 1..=3 {
            let ip = format!("198.51.100.{i}");
            let resp = guest_post_with_headers(
                &request,
                "/api/v1/auth/login",
                &json!({ "email": target_email, "password": "WrongPassword123!" }),
                &[("X-Forwarded-For", &ip)],
            )
            .await;
            assert_eq!(resp.status_code(), 401, "attempt {i}: {}", resp.text());
        }

        let blocked = guest_post_with_headers(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": target_email, "password": "WrongPassword123!" }),
            &[("X-Forwarded-For", "198.51.100.4")],
        )
        .await;
        assert_eq!(blocked.status_code(), 429, "{}", blocked.text());
        assert_eq!(json_body(&blocked.text())["error"], "rate_limited");
        let retry_after: u64 = blocked
            .header(header::RETRY_AFTER)
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(retry_after >= 1);
        assert_eq!(
            blocked.header(header::CACHE_CONTROL).to_str().unwrap(),
            "no-store"
        );

        // Zero plaintext emails or raw IPs in `http_rate_limits`.
        let rows = ctx
            .db
            .query_all_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Postgres,
                "SELECT bucket_key FROM http_rate_limits".to_string(),
            ))
            .await
            .unwrap();
        let keys: Vec<String> = rows
            .into_iter()
            .map(|r| r.try_get("", "bucket_key").unwrap())
            .collect();
        assert!(!keys.is_empty());
        for k in &keys {
            assert!(!k.contains("nat-victim"), "plaintext email leaked in {k}");
            assert!(!k.contains("203.0.113.50"), "plaintext IP leaked in {k}");
            assert!(!k.contains("198.51.100."), "plaintext IP leaked in {k}");
            assert!(
                k.starts_with("ip_hmac:")
                    || k.starts_with("email_hmac:")
                    || k.starts_with("metric:rl_429"),
                "unexpected bucket key prefix: {k}"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn ipv6_64_canonicalization_and_sensitive_user_and_domain_scopes() {
    request::<App, _, _>(|request, ctx| async move {
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.auth_ip = BucketRule::new(60, 20);
            rl.auth_token_ip = BucketRule::new(5, 2);
            rl.sensitive_account = BucketRule::new(5, 1);
            rl.registrations_and_submissions = BucketRule::new(10, 1);
            rl.feedback = BucketRule::new(10, 1);
            rl.certificate_verify = BucketRule::new(10, 1);
            rl.unsubscribe = BucketRule::new(10, 1);
        });

        let admin = create_admin(&ctx, "rl-admin@example.test").await;
        let user = create_user(&ctx, "rl-user@example.test", TEST_PASSWORD, true).await;
        let user_token = login(&request, &user.email, TEST_PASSWORD).await;
        let ev_pid = insert_event(&ctx, admin.id, "published", &[]).await;

        // IPv6 /64 SLAAC siblings share one bucket (`2001:db8:aaaa:bbbb::1` + `::ffff`).
        for host in ["2001:db8:aaaa:bbbb::1", "2001:db8:aaaa:bbbb::2"] {
            let r = guest_post_with_headers(
                &request,
                "/api/v1/auth/verify-email",
                &json!({ "token": "bad-token-1" }),
                &[("X-Forwarded-For", host)],
            )
            .await;
            assert_eq!(r.status_code(), 400);
        }
        let v6_same_prefix_429 = guest_post_with_headers(
            &request,
            "/api/v1/auth/verify-email",
            &json!({ "token": "bad-token-3" }),
            &[("X-Forwarded-For", "2001:db8:aaaa:bbbb::dead:beef")],
        )
        .await;
        assert_eq!(v6_same_prefix_429.status_code(), 429);

        // Different `/64` prefix gets an independent bucket.
        let v6_other_prefix = guest_post_with_headers(
            &request,
            "/api/v1/auth/verify-email",
            &json!({ "token": "bad-token-4" }),
            &[("X-Forwarded-For", "2001:db8:aaaa:cccc::1")],
        )
        .await;
        assert_eq!(v6_other_prefix.status_code(), 400);

        // `sensitive_account` (`burst = 1`): 1st `/me/mfa/totp/setup` OK/401, 2nd -> 429.
        let s1 = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&user_token)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_ne!(s1.status_code(), 429);
        let s2 = request
            .post("/api/v1/me/mfa/totp/setup")
            .with_session(&user_token)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(s2.status_code(), 429);

        // `registrations_and_submissions` (`burst = 1`): 1st succeeds, 2nd gets 429.
        let reg1 = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&user_token)
            .json(&json!({ "reason": "Attending the cloud conference for networking." }))
            .await;
        assert_eq!(reg1.status_code(), 201, "{}", reg1.text());
        let reg2 = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&user_token)
            .json(&json!({ "topic_title": "Valid Rate Limited Proposal" }))
            .await;
        assert_eq!(reg2.status_code(), 429);

        // `certificate_verify` (`burst = 1`): 1st hits 404, 2nd from same IP gets 429.
        let xff = axum::http::header::HeaderName::from_static("x-forwarded-for");
        let c1 = request
            .get("/api/v1/certificates/CERT-2026-NONE01")
            .add_header(
                xff.clone(),
                axum::http::HeaderValue::from_static("203.0.113.77"),
            )
            .await;
        assert_eq!(c1.status_code(), 404);
        let c2 = request
            .get("/api/v1/certificates/CERT-2026-NONE02")
            .add_header(xff, axum::http::HeaderValue::from_static("203.0.113.77"))
            .await;
        assert_eq!(c2.status_code(), 429);

        // `feedback` (`burst = 1`): approve user + set event ended -> 1st succeeds, 2nd hits 429.
        let ev_row = crate::support::row(&ctx, &ev_pid).await;
        let reg_pid = json_body(&reg1.text())["id"].as_str().unwrap().to_string();
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                .with_session(&admin_token)
                .await
                .status_code(),
            200
        );
        let ended_at = Utc::now() - Duration::hours(1);
        execute(
            &ctx,
            "UPDATE events SET starts_at = $1, ends_at = $2 WHERE id = $3",
            vec![
                (ended_at - Duration::hours(2)).into(),
                ended_at.into(),
                ev_row.id.into(),
            ],
        )
        .await;
        let fb1 = request
            .put(&format!("/api/v1/events/{ev_pid}/my-feedback"))
            .with_session(&user_token)
            .json(&json!({ "overall_rating": 5, "comment": "Great!" }))
            .await;
        assert_eq!(fb1.status_code(), 201, "{}", fb1.text());
        let fb2 = request
            .put(&format!("/api/v1/events/{ev_pid}/my-feedback"))
            .with_session(&user_token)
            .json(&json!({ "overall_rating": 4 }))
            .await;
        assert_eq!(fb2.status_code(), 429, "{}", fb2.text());

        // `unsubscribe` (`burst = 1`): 1st hits 400 invalid_token, 2nd from same IP gets 429.
        let u1 = guest_post_with_headers(
            &request,
            "/api/v1/notification-preferences/unsubscribe",
            &json!({ "token": "bad-unsub" }),
            &[("X-Forwarded-For", "203.0.113.88")],
        )
        .await;
        assert_eq!(u1.status_code(), 400);
        let u2 = guest_post_with_headers(
            &request,
            "/api/v1/notification-preferences/unsubscribe",
            &json!({ "token": "bad-unsub" }),
            &[("X-Forwarded-For", "203.0.113.88")],
        )
        .await;
        assert_eq!(u2.status_code(), 429);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api71_invalid_check_in_precheck_preserves_403_anti_oracle_metrics_and_purge() {
    request::<App, _, _>(|request, ctx| async move {
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.check_in_invalid = BucketRule::new(10, 2);
        });

        let admin = create_admin(&ctx, "ci-rl-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let unassigned_staff = create_user(&ctx, "ci-rl-outsider@example.test", TEST_PASSWORD, true).await;
        let unassigned_token = login(&request, &unassigned_staff.email, TEST_PASSWORD).await;
        let attendee = create_user(&ctx, "ci-rl-att@example.test", TEST_PASSWORD, true).await;
        let att_token = login(&request, &attendee.email, TEST_PASSWORD).await;

        let ev_pid = insert_event(&ctx, admin.id, "draft", &[]).await;
        let ev = crate::support::row(&ctx, &ev_pid).await;
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/publish"))
                .with_session(&admin_token)
                .await
                .status_code(),
            200
        );

        let apply = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&att_token)
            .json(&json!({ "reason": "Checking in cleanly before invalid scan storm." }))
            .await;
        assert_eq!(apply.status_code(), 201, "{}", apply.text());
        let reg_pid = json_body(&apply.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                .with_session(&admin_token)
                .await
                .status_code(),
            200
        );

        let now = Utc::now();
        execute(
            &ctx,
            "UPDATE events SET starts_at = $1, ends_at = $2 WHERE id = $3",
            vec![
                (now - Duration::minutes(10)).into(),
                (now + Duration::hours(2)).into(),
                ev.id.into(),
            ],
        )
        .await;
        let part = event_participations::Entity::find()
            .filter(event_participations::Column::Pid.eq(Uuid::parse_str(&reg_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let valid_code = TicketModel::find_by_participation_id(&ctx.db, part.id)
            .await
            .unwrap()
            .unwrap()
            .ticket_code;

        // Unassigned user still receives `403 forbidden`, NOT 404/429 oracle leak.
        let unauth = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins"))
            .with_session(&unassigned_token)
            .json(&json!({ "method": "manual", "ticket_id": "00000000000000000000" }))
            .await;
        assert_eq!(unauth.status_code(), 403);

        // Two nonexistent scans (`burst = 2`): first gets 404, second gets 404, third hits `429`.
        for _ in 0..2 {
            let nf = request
                .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "manual", "ticket_id": "FFFFFFFFFFFFFFFFFFFF" }))
                .await;
            assert_eq!(nf.status_code(), 404, "{}", nf.text());
        }
        let gated_429 = request
            .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins"))
            .with_session(&admin_token)
            .json(&json!({ "method": "manual", "ticket_id": valid_code }))
            .await;
        assert_eq!(gated_429.status_code(), 429, "{}", gated_429.text());

        // Clear rate limit bucket for `admin.id`: valid scan must consume ZERO `check_in_invalid` tokens.
        execute(&ctx, "DELETE FROM http_rate_limits WHERE bucket_key LIKE 'checkin_invalid:%'", vec![]).await;
        for _ in 0..3 {
            let ok = request
                .post(&format!("/api/v1/admin/events/{ev_pid}/check-ins"))
                .with_session(&admin_token)
                .json(&json!({ "method": "manual", "ticket_id": valid_code }))
                .await;
            assert!(matches!(ok.status_code().as_u16(), 200 | 201));
        }

        // `/_metrics` exposes rejection counters and `ops_report` remains healthy.
        if let Some(cache) = ctx.shared_store.get::<Arc<MetricsSnapshotCache>>() {
            cache.invalidate().await;
        }
        let metrics_body = request.get("/_metrics").await.text();
        assert!(metrics_body.contains("event_platform_http_rate_limited_1h 1"), "{metrics_body}");
        assert!(
            metrics_body.contains("event_platform_http_rate_limit_rejected_total{scope=\"check_in_invalid\"} 1"),
            "{metrics_body}"
        );
        let snap = ops::collect_snapshot(&ctx).await.unwrap();
        assert!(snap.breaches().is_empty(), "{snap:?}");

        // Purge expired bucket rows while preserving cumulative metrics rows.
        execute(
            &ctx,
            "INSERT INTO http_rate_limits (bucket_key, tokens, updated_at, expires_at)
             VALUES ('expired-rl-test', 1.0, now() - interval '2 hours', now() - interval '1 hour')",
            vec![],
        )
        .await;
        assert_eq!(HttpRateLimitModel::purge_expired(&ctx.db, 100).await.unwrap(), 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn shared_nat_100_users_complete_bootstrap_and_login_while_bruteforce_and_reset_isolate() {
    request::<App, _, _>(|request, ctx| async move {
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.enforce_unresolved_ip = false;
            rl.auth_init_ip = BucketRule::new(300, 100);
            rl.auth_ip = BucketRule::new(120, 60);
            rl.auth_register_ip = BucketRule::new(30, 10);
            rl.auth_forgot_password_ip = BucketRule::new(20, 5);
            rl.auth_token_ip = BucketRule::new(60, 20);
            rl.auth_email = BucketRule::new(5, 3);
        });

        let nat_ip = "203.0.113.200";
        let shared_pw_hash = loco_rs::hash::hash_password(TEST_PASSWORD).unwrap();
        let now = Utc::now().fixed_offset();

        // Bulk-create 100 verified accounts and run all 100 through bootstrap + login behind ONE NAT IP.
        for i in 0..100 {
            let email = format!("nat-100-{i}@example.test");
            execute(
                &ctx,
                "INSERT INTO users (email, password, name, pid, api_key, role, status, email_verified_at, account_verification_method, email_ownership_verified_at)
                 VALUES ($1, $2, $3, gen_random_uuid(), $4, 'user', 'active', $5, 'email_link', $5)",
                vec![
                    email.clone().into(),
                    shared_pw_hash.clone().into(),
                    format!("Attendee {i}").into(),
                    format!("k-nat100-{i}").into(),
                    now.into(),
                ],
            )
            .await;

            // Simulate 35 seconds of arrival spacing midway so 100 NAT users arrive within the
            // 1-minute shared-NAT event window (`auth_ip: 120/m, burst=60` = 2 logins/s + 60 burst).
            if i == 50 {
                execute(
                    &ctx,
                    "UPDATE http_rate_limits SET updated_at = updated_at - interval '35 seconds' WHERE bucket_key LIKE '%:auth_ip'",
                    vec![],
                )
                .await;
            }

            let boot = request
                .get("/api/v1/auth/bootstrap")
                .add_header("X-Forwarded-For", nat_ip)
                .await;
            assert_eq!(boot.status_code(), 200, "bootstrap user {i}: {}", boot.text());
            let set_cookies = crate::support::all_set_cookies(&boot);
            let pre_id = crate::support::extract_cookie_value(&set_cookies, "eh_csrf_pre").unwrap();
            let boot_json = json_body(&boot.text());
            let csrf = boot_json["csrf_token"].as_str().unwrap().to_string();

            let login_resp = request
                .post("/api/v1/auth/login")
                .add_header("X-Forwarded-For", nat_ip)
                .add_header("Origin", crate::support::TEST_ORIGIN)
                .add_header("Cookie", format!("eh_csrf_pre={pre_id}"))
                .add_header("X-CSRF-Token", csrf)
                .json(&json!({ "email": email, "password": TEST_PASSWORD }))
                .await;
            assert_eq!(login_resp.status_code(), 200, "login user {i}: {}", login_resp.text());
        }

        // Single-account brute-force from distributed IPs STILL hits strict auth_login_email (burst=3 -> 4th 429) with Retry-After JSON + header.
        let _victim = create_user(&ctx, "nat-victim@example.test", TEST_PASSWORD, true).await;
        for i in 1..=3 {
            let ip = format!("198.51.100.{}", 10 + i);
            let resp = guest_post_with_headers(
                &request,
                "/api/v1/auth/login",
                &json!({ "email": "nat-victim@example.test", "password": "WrongPassword123!" }),
                &[("X-Forwarded-For", &ip)],
            )
            .await;
            assert_eq!(resp.status_code(), 401, "attempt {i}: {}", resp.text());
        }
        let blocked = guest_post_with_headers(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": "nat-victim@example.test", "password": "WrongPassword123!" }),
            &[("X-Forwarded-For", "198.51.100.99")],
        )
        .await;
        assert_eq!(blocked.status_code(), 429, "{}", blocked.text());
        assert!(blocked.headers().contains_key(header::RETRY_AFTER));
        let blocked_json = json_body(&blocked.text());
        assert_eq!(blocked_json["error"], "rate_limited");
        assert!(blocked_json["errors"]["retry_after_seconds"].as_u64().unwrap_or(0) >= 1);

        // Forgot-password spam from a separate IP exhausts auth_forgot_password_ip (burst=5 -> 6th 429) WITHOUT blocking login from that IP!
        let spam_ip = "203.0.113.222";
        for i in 0..5 {
            let r = guest_post_with_headers(
                &request,
                "/api/v1/auth/forgot-password",
                &json!({ "email": format!("spam-fp-{i}@example.test") }),
                &[("X-Forwarded-For", spam_ip)],
            )
            .await;
            assert_eq!(r.status_code(), 202, "forgot-pw {i}: {}", r.text());
        }
        let fp_429 = guest_post_with_headers(
            &request,
            "/api/v1/auth/forgot-password",
            &json!({ "email": "spam-fp-5@example.test" }),
            &[("X-Forwarded-For", spam_ip)],
        )
        .await;
        assert_eq!(fp_429.status_code(), 429);

        // Even after hitting auth_forgot_password_ip on spam_ip, normal login & bootstrap on spam_ip still work!
        let innocent = create_user(&ctx, "innocent-same-nat@example.test", TEST_PASSWORD, true).await;
        let ok_login = guest_post_with_headers(
            &request,
            "/api/v1/auth/login",
            &json!({ "email": innocent.email, "password": TEST_PASSWORD }),
            &[("X-Forwarded-For", spam_ip)],
        )
        .await;
        assert_eq!(ok_login.status_code(), 200, "{}", ok_login.text());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn check_in_guest_search_rejects_invalid_ids_without_event_lock_and_shares_ticket_rate_limit()
{
    request::<App, _, _>(|request, ctx| async move {
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.check_in_invalid = BucketRule::new(10, 2);
        });

        let admin = create_admin(&ctx, "guest-rl-admin@example.test").await;
        let token = login(&request, &admin.email, TEST_PASSWORD).await;
        let event_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let event = crate::support::row(&ctx, &event_pid).await;
        let base = format!("/api/v1/admin/events/{event_pid}");
        let missing = format!("{base}/check-in/participations/{}", Uuid::new_v4());

        let malformed = request
            .post(&format!("{base}/check-in/participations/invalid"))
            .with_session(&token)
            .await;
        assert_eq!(malformed.status_code(), 400, "{}", malformed.text());

        let tx = ctx.db.begin().await.unwrap();
        tx.query_one_raw(Statement::from_sql_and_values(
            ctx.db.get_database_backend(),
            "SELECT id FROM events WHERE id = $1 FOR UPDATE",
            [event.id.into()],
        ))
        .await
        .unwrap()
        .expect("event row locked");
        let unlocked = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            request.post(&missing).with_session(&token).await
        })
        .await;
        tx.rollback().await.unwrap();
        let absent =
            unlocked.expect("unknown participation should return while the event is locked");
        assert_eq!(absent.status_code(), 404, "{}", absent.text());

        let blocked_ticket = request
            .post(&format!("{base}/check-ins"))
            .with_session(&token)
            .json(&json!({ "method": "manual", "ticket_id": "FFFFFFFFFFFFFFFFFFFF" }))
            .await;
        assert_eq!(
            blocked_ticket.status_code(),
            429,
            "{}",
            blocked_ticket.text()
        );
        let blocked_participation = request.post(&missing).with_session(&token).await;
        assert_eq!(
            blocked_participation.status_code(),
            429,
            "{}",
            blocked_participation.text()
        );
    })
    .await;
}
