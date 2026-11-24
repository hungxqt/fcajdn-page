//! Notification security (design 10.1, 10.6, 10.10, 11.13, 8.4, 8.8):
//!
//! * `pg_loco_queue.task_data` of the outbox and email jobs holds only the internal id, and no
//!   row contains an address, a token or a mail body;
//! * everything the process logs (TRACE, every target) across publish, fan-out, send, a permanent
//!   failure, a transient failure and an unsubscribe contains no full address, no unsubscribe
//!   token and no mail body;
//! * #43, #44 and #45 show no unmasked address, no `message_id` and no numeric id other than the
//!   two fan-out positions;
//! * unsubscribe tokens cannot be forged;
//! * no notification view has a secret-looking key.

use std::time::Duration;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use event_platform::{app::App, services::unsubscribe_tokens, settings::AppSettings};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use regex::Regex;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;

use crate::{
    support::{
        create_admin, create_user, email_notification_insert_sql, execute, fake_smtp::Reply,
        fetch_guest_csrf, insert_event, log_capture, login, outbox_insert_sql,
        preference_insert_sql, queue_harness::QueueHarness, row, TestRequestSessionExt,
        TestSession, TEST_PASSWORD,
    },
    workers::outbox::{bulk_users, int},
};

const UNSUBSCRIBE: &str = "/api/v1/notification-preferences/unsubscribe";
const PREFS: &str = "/api/v1/me/notification-preferences";
const LIST: &str = "/api/v1/admin/email-notifications";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn secret(ctx: &AppContext) -> String {
    AppSettings::get(ctx)
        .unwrap()
        .notifications
        .unsubscribe_token_secret
        .expose()
        .to_string()
}

/// Every key of a JSON value, at any depth.
fn all_keys(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                out.push(k.clone());
                all_keys(v, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| all_keys(v, out)),
        _ => {}
    }
}

/// `(key, number)` for every numeric leaf. An array element is attributed to its array's key.
fn numbers(value: &Value, key: &str, out: &mut Vec<(String, Value)>) {
    match value {
        Value::Object(map) => map.iter().for_each(|(k, v)| numbers(v, k, out)),
        Value::Array(items) => items.iter().for_each(|v| numbers(v, key, out)),
        Value::Number(_) => out.push((key.to_string(), value.clone())),
        _ => {}
    }
}

fn strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => map.values().for_each(|v| strings(v, out)),
        Value::Array(items) => items.iter().for_each(|v| strings(v, out)),
        Value::String(s) => out.push(s.clone()),
        _ => {}
    }
}

/// Keys that suggest a credential or an internal reference.
fn secret_looking(key: &str) -> bool {
    Regex::new(r"(?i)token|secret|password|hash|lease|api_?key|dedupe|message_id|jwt|hmac|mac$")
        .unwrap()
        .is_match(key)
}

fn assert_no_secret_keys(what: &str, body: &Value) {
    let mut keys = Vec::new();
    all_keys(body, &mut keys);
    for key in keys {
        assert!(
            !secret_looking(&key),
            "{what}: secret-looking key {key:?} in {body}"
        );
    }
}

/// An address may appear only masked (`l***@domain`).
fn assert_only_masked_addresses(what: &str, body: &Value) {
    let masked = Regex::new(r"^[^@*\s]\*\*\*@[^@\s]+$").unwrap();
    let mut all = Vec::new();
    strings(body, &mut all);
    for s in all.iter().filter(|s| s.contains('@')) {
        assert!(
            masked.is_match(s),
            "{what}: unmasked address {s:?} in {body}"
        );
    }
}

fn assert_numbers_only_under(what: &str, body: &Value, allowed: &[&str]) {
    let mut found = Vec::new();
    numbers(body, "", &mut found);
    for (key, n) in found {
        assert!(
            allowed.contains(&key.as_str()),
            "{what}: numeric value {n} under key {key:?} (a database id?) in {body}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// queue payloads and logs: the whole flow
// ---------------------------------------------------------------------------------------------

/// Publish, fan-out, one mail sent, one refused by the server (550, permanent), one deferred by
/// the server (451, transient), then an unsubscribe: `pg_loco_queue` holds only ids and the log
/// holds no address, token or body.
#[tokio::test]
#[serial]
async fn the_whole_flow_keeps_addresses_tokens_and_bodies_out_of_the_queue_and_the_logs() {
    log_capture::start();
    let mut h = QueueHarness::boot(vec![
        Reply::Accept250,
        Reply::Permanent550,
        Reply::Transient451,
    ])
    .await;
    let ctx = h.ctx.clone();
    let title = "Quarterly Confidential Roadmap Review";
    let admin_email = "flow.admin@example.test";
    let admin = create_admin(&ctx, admin_email).await;
    bulk_users(&ctx, "flw", 1, 3, "'ok'").await;
    let addresses = [
        admin_email.to_string(),
        "flw1@bulk.test".to_string(),
        "flw2@bulk.test".to_string(),
        "flw3@bulk.test".to_string(),
    ];
    let pid = insert_event(&ctx, admin.id, "draft", &[("title", &format!("'{title}'"))]).await;
    let event_id = row(&ctx, &pid).await.id;
    let access = login(&h.server, admin_email, TEST_PASSWORD).await;

    let response = h
        .server
        .post(&format!("/api/v1/admin/events/{pid}/publish"))
        .with_session(&access)
        .await;
    assert_eq!(response.status_code(), 200, "{}", response.text());

    // The outbox job is queued before any worker runs: its payload is the id and nothing else.
    let queued = h.rows().await;
    let job = queued
        .iter()
        .find(|r| r.name == "OutboxDispatchWorker")
        .expect("outbox job queued");
    let outbox_id = int(&ctx, "SELECT id FROM outbox_events").await;
    assert_eq!(job.task_data, json!({ "outbox_event_id": outbox_id }));

    h.start_worker();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let attempted = int(
            &ctx,
            &format!(
                "SELECT count(*) FROM email_notifications WHERE event_id = {event_id} \
                 AND attempts >= 1 AND status <> 'sending'"
            ),
        )
        .await;
        if attempted == 3 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the three mails were not attempted in time"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let statuses = h
        .ctx
        .db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT status, last_error_code FROM email_notifications \
                 WHERE event_id = {event_id} ORDER BY id"
            ),
        ))
        .await
        .unwrap()
        .iter()
        .map(|r| {
            (
                r.try_get::<String>("", "status").unwrap(),
                r.try_get::<Option<String>>("", "last_error_code").unwrap(),
            )
        })
        .collect::<Vec<_>>();
    // Which recipient gets which reply depends on the order the jobs run, so compare the set.
    let mut statuses = statuses;
    statuses.sort();
    assert_eq!(
        statuses,
        vec![
            ("failed".to_string(), Some("smtp_permanent".to_string())),
            ("pending".to_string(), Some("smtp_transient".to_string())),
            ("sent".to_string(), None),
        ],
        "one sent, one permanently failed, one retrying"
    );

    // Every queue row (outbox job and the three email jobs): an id and nothing else.
    let rows = h.rows().await;
    let email_jobs = rows
        .iter()
        .filter(|r| r.name == "SendEmailNotificationWorker")
        .count();
    assert!(email_jobs >= 3, "the email jobs were queued: {rows:#?}");
    for r in &rows {
        let key = match r.name.as_str() {
            "OutboxDispatchWorker" => "outbox_event_id",
            "SendEmailNotificationWorker" => "email_notification_id",
            other => panic!("unexpected job {other}"),
        };
        let object = r.task_data.as_object().expect("object payload");
        assert_eq!(object.len(), 1, "only one key: {}", r.raw);
        assert!(object[key].is_i64(), "{key} is an integer id: {}", r.raw);
        for forbidden in ["@", "unsubscribe", "token", "Hi ", title] {
            assert!(
                !r.raw.contains(forbidden),
                "{forbidden:?} found in a pg_loco_queue row: {}",
                r.raw
            );
        }
    }

    // The unsubscribe link of a delivered mail works, and its token goes nowhere else.
    let messages = h.smtp.messages();
    assert_eq!(messages.len(), 3);
    let plain = messages[0].part("text/plain");
    let token = Regex::new(r"unsubscribe\?token=([A-Za-z0-9_.-]+)")
        .unwrap()
        .captures(&plain)
        .expect("unsubscribe link")[1]
        .to_string();
    let guest = fetch_guest_csrf(&h.server).await;
    let response = h
        .server
        .post(UNSUBSCRIBE)
        .with_guest_csrf(&guest)
        .json(&json!({ "token": token }))
        .await;
    assert_eq!(response.status_code(), 200, "{}", response.text());
    let logs = log_capture::stop();

    // Evidence that the whole flow was logged, including both failure paths.
    for needle in [
        "outbox dispatch finished",
        "email notification run finished",
        "outcome=\"sent\"",
        "outcome=\"failed\"",
        "outcome=\"retry\"",
    ] {
        assert!(logs.contains(needle), "expected {needle:?} in the logs");
    }
    // Nothing sensitive: no address, no token, no body.
    let body_lines: Vec<&str> = plain
        .lines()
        .filter(|l| l.starts_with("A new FCAJ Da Nang event") || l.contains("unsubscribe"))
        .collect();
    assert!(!body_lines.is_empty());
    let mut forbidden: Vec<&str> = addresses.iter().map(String::as_str).collect();
    forbidden.extend([
        token.as_str(),
        title,
        "Hi ",
        "You're receiving this email because",
    ]);
    forbidden.extend(body_lines);
    for needle in forbidden {
        assert!(!logs.contains(needle), "{needle:?} found in the logs");
    }
}

// ---------------------------------------------------------------------------------------------
// #43 / #44 / #45 responses
// ---------------------------------------------------------------------------------------------

async fn admin_get(request: &TestServer, token: &TestSession, path: &str) -> (u16, Value) {
    let r = request.get(path).with_session(token).await;
    (r.status_code().as_u16(), json_body(&r.text()))
}

#[tokio::test]
#[serial]
async fn admin_responses_show_no_unmasked_address_no_message_id_and_no_database_id() {
    request::<App, _, _>(|request, ctx| async move {
        let boss = create_admin(&ctx, "sec.boss@example.test").await;
        let token = login(&request, "sec.boss@example.test", TEST_PASSWORD).await;
        let user = create_user(&ctx, "lan.nguyen@rcpt.test", TEST_PASSWORD, true).await;
        execute(&ctx, &preference_insert_sql(user.id, &[]), vec![]).await;
        let pid = insert_event(&ctx, boss.id, "published", &[]).await;
        let event_id = row(&ctx, &pid).await.id;
        let key = format!("'event.published:{event_id}'");
        execute(
            &ctx,
            &outbox_insert_sql(
                event_id,
                &[
                    ("dedupe_key", key.as_str()),
                    ("attempts", "1"),
                    ("fanout_cursor", "4242"),
                    ("fanout_upper_bound", "4343"),
                    ("recipients_created", "5"),
                ],
            ),
            vec![],
        )
        .await;
        let event = event_id.to_string();
        let message_id = "'<en-0a1b2c3d-secret@mail.example.test>'";
        let literal = "'lan.nguyen@rcpt.test'";
        let failed: &[(&str, &str)] = &[
            ("status", "'failed'"),
            ("attempts", "5"),
            ("failed_at", "now()"),
            ("last_error_code", "'smtp_permanent'"),
            ("last_error", "'smtp_permanent'"),
            ("message_id", message_id),
        ];
        let sent: &[(&str, &str)] = &[
            ("status", "'sent'"),
            ("sent_at", "now()"),
            ("message_id", message_id),
        ];
        let skipped: &[(&str, &str)] =
            &[("status", "'skipped'"), ("skipped_reason", "'opted_out'")];
        let sending: &[(&str, &str)] = &[
            ("status", "'sending'"),
            ("lease_token", "gen_random_uuid()"),
            ("lease_expires_at", "now() + interval '1 minute'"),
            ("message_id", message_id),
        ];
        for overrides in [failed, sent, skipped, sending, &[][..]] {
            let mut all: Vec<(&str, &str)> =
                vec![("event_id", event.as_str()), ("recipient_email", literal)];
            all.extend_from_slice(overrides);
            execute(&ctx, &email_notification_insert_sql(user.id, &all), vec![]).await;
        }
        let failed_pid: String = {
            let r = ctx
                .db
                .query_one_raw(Statement::from_string(
                    DbBackend::Postgres,
                    "SELECT pid::text AS pid FROM email_notifications WHERE status = 'failed'",
                ))
                .await
                .unwrap()
                .unwrap();
            r.try_get("", "pid").unwrap()
        };

        // #43: the two fan-out positions are the only numbers that are not counters.
        let (status, summary) = admin_get(
            &request,
            &token,
            &format!("/api/v1/admin/events/{pid}/notification-summary"),
        )
        .await;
        assert_eq!(status, 200, "{summary}");
        assert_eq!(summary["fanout_cursor"], 4242);
        assert_eq!(summary["fanout_upper_bound"], 4343);
        assert_numbers_only_under(
            "#43",
            &summary,
            &[
                "outbox_attempts",
                "fanout_cursor",
                "fanout_upper_bound",
                "recipients_created",
                "total",
                "pending",
                "sending",
                "sent",
                "failed",
                "skipped",
            ],
        );
        assert_no_secret_keys("#43", &summary);
        assert_only_masked_addresses("#43", &summary);

        // #44 for every status filter (and the default).
        let mut bodies = vec![admin_get(&request, &token, LIST).await];
        for st in ["pending", "sending", "sent", "failed", "skipped"] {
            bodies.push(
                admin_get(&request, &token, &format!("{LIST}?status={st}&page_size=2")).await,
            );
        }
        let mut listed = 0;
        for (status, body) in &bodies {
            assert_eq!(*status, 200, "{body}");
            listed += body["data"].as_array().unwrap().len();
            for item in body["data"].as_array().unwrap() {
                assert_eq!(item["recipient_email"], "l***@rcpt.test");
            }
            let text = body.to_string();
            assert!(!text.contains("secret@mail"), "message_id leaked: {text}");
            assert!(!text.contains("<en-"), "message_id leaked: {text}");
            assert!(
                !text.contains("lan.nguyen"),
                "unmasked address leaked: {text}"
            );
            assert_no_secret_keys("#44", body);
            assert_only_masked_addresses("#44", body);
            assert_numbers_only_under(
                "#44",
                body,
                &[
                    "attempts",
                    "page",
                    "page_size",
                    "total_items",
                    "total_pages",
                ],
            );
        }
        assert!(
            listed >= 5,
            "the filters listed the fixture rows ({listed})"
        );

        // #45: the reset row.
        let r = request
            .post(&format!("{LIST}/{failed_pid}/retry"))
            .with_session(&token)
            .await;
        assert_eq!(r.status_code().as_u16(), 202);
        let retried = json_body(&r.text());
        let text = retried.to_string();
        assert!(
            !text.contains("<en-") && !text.contains("lan.nguyen"),
            "{text}"
        );
        assert_no_secret_keys("#45", &retried);
        assert_only_masked_addresses("#45", &retried);
        assert_numbers_only_under("#45", &retried, &["attempts"]);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn preference_views_have_no_secret_looking_keys_or_ids() {
    request::<App, _, _>(|request, ctx| async move {
        let user = create_user(&ctx, "views@example.test", TEST_PASSWORD, true).await;
        let access = login(&request, "views@example.test", TEST_PASSWORD).await;

        let get = request.get(PREFS).with_session(&access).await;
        assert_eq!(get.status_code().as_u16(), 200);
        let put = request
            .put(PREFS)
            .with_session(&access)
            .json(&json!({"preferences": [{"type": "event_published", "email_enabled": true}]}))
            .await;
        assert_eq!(put.status_code().as_u16(), 200);
        let token = unsubscribe_tokens::issue(&secret(&ctx), user.pid, "event_published");
        let guest = fetch_guest_csrf(&request).await;
        let unsub = request
            .post(UNSUBSCRIBE)
            .with_guest_csrf(&guest)
            .json(&json!({ "token": token }))
            .await;
        assert_eq!(unsub.status_code().as_u16(), 200);
        let bad = request
            .post(UNSUBSCRIBE)
            .with_guest_csrf(&guest)
            .json(&json!({ "token": "x.y" }))
            .await;
        assert_eq!(bad.status_code().as_u16(), 400);

        for (what, response) in [
            ("#11", get),
            ("#12", put),
            ("#13", unsub),
            ("#13 error", bad),
        ] {
            let body = json_body(&response.text());
            assert_no_secret_keys(what, &body);
            assert_only_masked_addresses(what, &body);
            assert_numbers_only_under(what, &body, &[]);
            assert!(!body.to_string().contains(&token), "{what}: token echoed");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// unsubscribe tokens cannot be forged
// ---------------------------------------------------------------------------------------------

async fn preference_snapshot(ctx: &AppContext) -> String {
    ctx.db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT COALESCE(string_agg(row_to_json(p)::text, ' ' ORDER BY id), '') AS t \
             FROM notification_preferences p",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "t")
        .unwrap()
}

fn flip_bit(bytes: &[u8], bit: usize) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out[bit / 8] ^= 1 << (bit % 8);
    out
}

#[tokio::test]
#[serial]
async fn forged_unsubscribe_tokens_are_invalid_token_and_change_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let a = create_user(&ctx, "forge.a@example.test", TEST_PASSWORD, true).await;
        let b = create_user(&ctx, "forge.b@example.test", TEST_PASSWORD, true).await;
        for u in [&a, &b] {
            execute(&ctx, &preference_insert_sql(u.id, &[]), vec![]).await;
        }
        let secret = secret(&ctx);
        let token_a = unsubscribe_tokens::issue(&secret, a.pid, "event_published");
        let token_b = unsubscribe_tokens::issue(&secret, b.pid, "event_published");
        let (payload_a, tag_a) = token_a.split_once('.').unwrap();
        let (_, tag_b) = token_b.split_once('.').unwrap();
        let tag_bytes = URL_SAFE_NO_PAD.decode(tag_a).unwrap();
        let payload_bytes = URL_SAFE_NO_PAD.decode(payload_a).unwrap();
        let before = preference_snapshot(&ctx).await;

        // Every single-bit flip of the MAC and of the payload fails verification (service level).
        for bit in 0..tag_bytes.len() * 8 {
            let forged = format!(
                "{payload_a}.{}",
                URL_SAFE_NO_PAD.encode(flip_bit(&tag_bytes, bit))
            );
            assert!(
                unsubscribe_tokens::verify(&secret, &forged).is_err(),
                "tag bit {bit}"
            );
        }
        for bit in 0..payload_bytes.len() * 8 {
            let forged = format!(
                "{}.{tag_a}",
                URL_SAFE_NO_PAD.encode(flip_bit(&payload_bytes, bit))
            );
            assert!(
                unsubscribe_tokens::verify(&secret, &forged).is_err(),
                "payload bit {bit}"
            );
        }

        // The same through the endpoint, for a spread of cases.
        let b_payload_a_mac = format!(
            "{}.{tag_a}",
            URL_SAFE_NO_PAD.encode(format!("{}:event_published", b.pid))
        );
        let mut cases: Vec<(String, String)> = vec![
            ("another user's pid with A's MAC".into(), b_payload_a_mac),
            (
                "A's payload with B's MAC".into(),
                format!("{payload_a}.{tag_b}"),
            ),
            (
                "signed with the wrong secret".into(),
                unsubscribe_tokens::issue(
                    "another-secret-another-secret-00",
                    a.pid,
                    "event_published",
                ),
            ),
            (
                "signed with the wrong secret for B".into(),
                unsubscribe_tokens::issue(
                    "another-secret-another-secret-00",
                    b.pid,
                    "event_published",
                ),
            ),
            ("empty MAC".into(), format!("{payload_a}.")),
            ("no payload".into(), format!(".{tag_a}")),
        ];
        for bit in [0, 1, 7, 8, 100, 255] {
            cases.push((
                format!("MAC bit {bit} flipped"),
                format!(
                    "{payload_a}.{}",
                    URL_SAFE_NO_PAD.encode(flip_bit(&tag_bytes, bit))
                ),
            ));
        }
        for bit in [0, 9, 64, payload_bytes.len() * 8 - 1] {
            cases.push((
                format!("payload bit {bit} flipped"),
                format!(
                    "{}.{tag_a}",
                    URL_SAFE_NO_PAD.encode(flip_bit(&payload_bytes, bit))
                ),
            ));
        }
        let guest = fetch_guest_csrf(&request).await;
        for (name, forged) in cases {
            let r = request
                .post(UNSUBSCRIBE)
                .with_guest_csrf(&guest)
                .json(&json!({ "token": forged }))
                .await;
            let body = json_body(&r.text());
            assert_eq!(r.status_code().as_u16(), 400, "{name}: {body}");
            assert_eq!(body["error"], "invalid_token", "{name}: {body}");
            assert!(
                !body.to_string().contains(&forged) || forged.is_empty(),
                "{name}: the token is never echoed"
            );
            assert_eq!(
                preference_snapshot(&ctx).await,
                before,
                "{name}: the database changed"
            );
        }

        // Control: the genuine token still works, and only for its own user.
        let r = request
            .post(UNSUBSCRIBE)
            .with_guest_csrf(&guest)
            .json(&json!({ "token": token_a }))
            .await;
        assert_eq!(r.status_code().as_u16(), 200, "{}", r.text());
        let enabled = |uid: i64| {
            let ctx = ctx.clone();
            async move {
                int(
                    &ctx,
                    &format!(
                        "SELECT count(*) FROM notification_preferences \
                         WHERE user_id = {uid} AND email_enabled"
                    ),
                )
                .await
            }
        };
        assert_eq!(enabled(a.id).await, 0);
        assert_eq!(enabled(b.id).await, 1, "B is untouched");
    })
    .await;
}
