//! Endpoints #43 to #45 (design 8.8) and the end-to-end flow of an opted-in recipient
//! (opt-in, publish, `email_notifications` row, `sent` through the stub mailer).

use event_platform::{
    app::App,
    models::{
        _entities::{email_notifications, outbox_events},
        email_notifications::Model as Email,
    },
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, email_notification_insert_sql, execute, fetch_guest_csrf,
    insert_event, login, preference_insert_sql, row, TestRequestSessionExt, TestSession,
    TEST_PASSWORD,
};

const LIST: &str = "/api/v1/admin/email-notifications";
const UNKNOWN: &str = "00000000-0000-4000-8000-000000000000";

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, TestSession) {
    let admin = create_admin(ctx, email).await;
    (admin.id, login(request, email, TEST_PASSWORD).await)
}

async fn get(request: &TestServer, token: &TestSession, path: &str) -> (u16, Value) {
    let r = request.get(path).with_session(token).await;
    (r.status_code().as_u16(), json_body(&r.text()))
}

async fn list(request: &TestServer, token: &TestSession, query: &[(&str, &str)]) -> (u16, Value) {
    let mut req = request.get(LIST).with_session(token);
    for (k, v) in query {
        req = req.add_query_param(k, v);
    }
    let r = req.await;
    (r.status_code().as_u16(), json_body(&r.text()))
}

async fn retry(request: &TestServer, token: &TestSession, id: &str) -> (u16, Value) {
    let r = request
        .post(&format!("{LIST}/{id}/retry"))
        .with_session(token)
        .await;
    (r.status_code().as_u16(), json_body(&r.text()))
}

async fn summary(request: &TestServer, token: &TestSession, event: &str) -> (u16, Value) {
    get(
        request,
        token,
        &format!("/api/v1/admin/events/{event}/notification-summary"),
    )
    .await
}

/// Insert an `email_notifications` row (raw SQL) and return its `pid`.
async fn email_row(
    ctx: &AppContext,
    user_id: i64,
    event_id: i64,
    recipient: &str,
    overrides: &[(&str, &str)],
) -> String {
    let event = event_id.to_string();
    let literal = format!("'{recipient}'");
    let mut all: Vec<(&str, &str)> = vec![
        ("event_id", event.as_str()),
        ("recipient_email", literal.as_str()),
    ];
    all.extend_from_slice(overrides);
    let sql = format!(
        "{} RETURNING pid::text AS pid",
        email_notification_insert_sql(user_id, &all)
    );
    let r = ctx
        .db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            sql,
        ))
        .await
        .expect("insert email")
        .expect("row");
    r.try_get::<String>("", "pid").unwrap()
}

async fn email_by_pid(ctx: &AppContext, pid: &str) -> Email {
    email_notifications::Entity::find()
        .filter(email_notifications::Column::Pid.eq(Uuid::parse_str(pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("email row")
}

const FAILED: &[(&str, &str)] = &[
    ("status", "'failed'"),
    ("attempts", "5"),
    ("failed_at", "now()"),
    ("last_error_code", "'smtp_permanent'"),
    ("last_error", "'smtp_permanent'"),
];

fn deliveries(ctx: &AppContext) -> usize {
    ctx.mailer
        .as_ref()
        .expect("mailer")
        .deliveries()
        .messages
        .len()
}

// ---------------------------------------------------------------------------------------------
// access control
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn every_route_needs_an_admin() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, _) = admin(&request, &ctx, "boss@example.com").await;
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let event = insert_event(&ctx, boss, "published", &[]).await;
        let paths = [
            (
                "GET",
                format!("/api/v1/admin/events/{event}/notification-summary"),
            ),
            ("GET", LIST.to_string()),
            ("POST", format!("{LIST}/{UNKNOWN}/retry")),
        ];
        let guest = fetch_guest_csrf(&request).await;
        for (method, path) in &paths {
            let anonymous = if *method == "GET" {
                request.get(path).await
            } else {
                request.post(path).with_guest_csrf(&guest).await
            };
            assert_eq!(anonymous.status_code().as_u16(), 401, "{method} {path}");
        }
        let token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        for (method, path) in &paths {
            let r = if *method == "GET" {
                request.get(path).with_session(&token).await
            } else {
                request.post(path).with_session(&token).await
            };
            assert_eq!(r.status_code().as_u16(), 403, "plain: {method} {path}");
            assert_eq!(json_body(&r.text())["error"], "forbidden");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #43 notification summary
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn summary_has_exactly_the_documented_keys_and_the_counts() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        let user = create_user(&ctx, "rcpt@example.com", TEST_PASSWORD, true).await;
        let pid = insert_event(&ctx, boss, "published", &[]).await;
        let other = insert_event(&ctx, boss, "published", &[]).await;
        let event_id = row(&ctx, &pid).await.id;
        let other_id = row(&ctx, &other).await.id;

        let key = format!("'event.published:{event_id}'");
        let outbox_sql = crate::support::outbox_insert_sql(
            event_id,
            &[
                ("dedupe_key", key.as_str()),
                ("attempts", "2"),
                ("fanout_cursor", "40"),
                ("fanout_upper_bound", "1234"),
                ("recipients_created", "9"),
            ],
        );
        execute(&ctx, &outbox_sql, vec![]).await;

        let sending: &[(&str, &str)] = &[
            ("status", "'sending'"),
            ("lease_token", "gen_random_uuid()"),
            ("lease_expires_at", "now() + interval '1 minute'"),
        ];
        let sent: &[(&str, &str)] = &[("status", "'sent'"), ("sent_at", "now()")];
        let skipped: &[(&str, &str)] =
            &[("status", "'skipped'"), ("skipped_reason", "'opted_out'")];
        for (n, overrides) in [
            (2, &[][..]),
            (1, sending),
            (3, sent),
            (2, FAILED),
            (1, skipped),
        ] {
            for i in 0..n {
                email_row(
                    &ctx,
                    user.id,
                    event_id,
                    &format!("r{i}@example.com"),
                    overrides,
                )
                .await;
            }
        }
        // Another event's rows are not counted.
        email_row(&ctx, user.id, other_id, "x@example.com", sent).await;

        let (status, body) = summary(&request, &token, &pid).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            body,
            json!({
                "event_id": pid,
                "outbox_status": "pending",
                "outbox_attempts": 2,
                "fanout_cursor": 40,
                "fanout_upper_bound": 1234,
                "recipients_created": 9,
                "total": 9,
                "pending": 2,
                "sending": 1,
                "sent": 3,
                "failed": 2,
                "skipped": 1
            })
        );
        assert_eq!(body.as_object().unwrap().len(), 12);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn summary_of_an_event_without_outbox_has_null_outbox_fields_and_zero_counts() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;
        // A draft is visible to admins.
        let pid = insert_event(&ctx, boss, "draft", &[]).await;
        let (status, body) = summary(&request, &token, &pid).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            body,
            json!({
                "event_id": pid,
                "outbox_status": null,
                "outbox_attempts": null,
                "fanout_cursor": null,
                "fanout_upper_bound": null,
                "recipients_created": null,
                "total": 0, "pending": 0, "sending": 0, "sent": 0, "failed": 0, "skipped": 0
            })
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn tc_noti_09_summary_of_published_event_with_purged_outbox_and_emails_returns_null_outbox_and_counts(
) {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "noti09-boss@example.com").await;
        let user = create_user(&ctx, "noti09-user@example.com", TEST_PASSWORD, true).await;

        let pid = insert_event(&ctx, boss, "published", &[]).await;
        let event_id = row(&ctx, &pid).await.id;
        let other_pid = insert_event(&ctx, boss, "published", &[]).await;
        let other_id = row(&ctx, &other_pid).await.id;

        // No outbox_events row exists for `event_id` (simulating purged outbox retention),
        // while 3 email_notifications rows remain (2 sent, 1 failed).
        email_row(
            &ctx,
            user.id,
            event_id,
            "s1@example.com",
            &[("status", "'sent'"), ("sent_at", "now()")],
        )
        .await;
        email_row(
            &ctx,
            user.id,
            event_id,
            "s2@example.com",
            &[("status", "'sent'"), ("sent_at", "now()")],
        )
        .await;
        email_row(&ctx, user.id, event_id, "f1@example.com", FAILED).await;
        // Another event's email row must not be included.
        email_row(&ctx, user.id, other_id, "other@example.com", FAILED).await;

        let (status, body) = summary(&request, &token, &pid).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(
            body,
            json!({
                "event_id": pid,
                "outbox_status": null,
                "outbox_attempts": null,
                "fanout_cursor": null,
                "fanout_upper_bound": null,
                "recipients_created": null,
                "total": 3,
                "pending": 0,
                "sending": 0,
                "sent": 2,
                "failed": 1,
                "skipped": 0
            })
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn summary_of_an_unknown_or_malformed_event_is_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = admin(&request, &ctx, "boss@example.com").await;
        for id in [UNKNOWN, "not-a-uuid", "12345"] {
            let (status, body) = summary(&request, &token, id).await;
            assert_eq!(status, 404, "{id}: {body}");
            assert_eq!(body["error"], "not_found");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #44 list
// ---------------------------------------------------------------------------------------------

struct Fixture {
    token: TestSession,
    user_id: i64,
    event_a: (String, i64),
    event_b: (String, i64),
}

async fn fixture(request: &TestServer, ctx: &AppContext) -> Fixture {
    let (boss, token) = admin(request, ctx, "boss@example.com").await;
    let user = create_user(ctx, "lan.nguyen@rcpt.test", TEST_PASSWORD, true).await;
    let a = insert_event(ctx, boss, "published", &[("title", "'Event A'")]).await;
    let b = insert_event(ctx, boss, "published", &[("title", "'Event B'")]).await;
    let a_id = row(ctx, &a).await.id;
    let b_id = row(ctx, &b).await.id;
    Fixture {
        token,
        user_id: user.id,
        event_a: (a, a_id),
        event_b: (b, b_id),
    }
}

fn ids(body: &Value) -> Vec<String> {
    body["data"]
        .as_array()
        .expect("data")
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
#[serial]
async fn list_defaults_to_failed_masks_the_address_and_shows_the_event() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;
        let failed = email_row(
            &ctx,
            f.user_id,
            f.event_a.1,
            "lan.nguyen@rcpt.test",
            &[
                ("status", "'failed'"),
                ("attempts", "5"),
                ("failed_at", "now()"),
                ("last_error_code", "'smtp_permanent'"),
                ("last_error", "'smtp_permanent'"),
                ("message_id", "'<en-secret@example.test>'"),
            ],
        )
        .await;
        email_row(&ctx, f.user_id, f.event_a.1, "p@rcpt.test", &[]).await;
        email_row(
            &ctx,
            f.user_id,
            f.event_a.1,
            "s@rcpt.test",
            &[("status", "'sent'"), ("sent_at", "now()")],
        )
        .await;

        let r = request.get(LIST).with_session(&f.token).await;
        let text = r.text();
        assert_eq!(r.status_code().as_u16(), 200, "{text}");
        let body = json_body(&text);
        assert_eq!(ids(&body), vec![failed.clone()]);
        let item = &body["data"][0];
        let mut keys: Vec<&str> = item
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "attempts",
                "created_at",
                "event",
                "failed_at",
                "id",
                "last_error",
                "last_error_code",
                "notification_type",
                "recipient_email",
                "sent_at",
                "skipped_reason",
                "status"
            ]
        );
        assert_eq!(item["notification_type"], "event_published");
        assert_eq!(item["status"], "failed");
        assert_eq!(item["recipient_email"], "l***@rcpt.test");
        assert_eq!(item["attempts"], 5);
        assert_eq!(item["last_error_code"], "smtp_permanent");
        assert_eq!(
            item["event"],
            json!({"id": f.event_a.0, "title": "Event A"})
        );
        assert!(item["created_at"].is_string() && item["failed_at"].is_string());
        assert!(item["sent_at"].is_null());
        assert_eq!(body["meta"]["total_items"], 1);
        // Never the unmasked address, the message id, or numeric ids.
        assert!(!text.contains("lan.nguyen"), "{text}");
        assert!(
            !text.contains("message_id") && !text.contains("secret@"),
            "{text}"
        );
        assert!(
            !text.contains("user_id") && !text.contains("event_id"),
            "{text}"
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_filters_by_status_and_rejects_an_unknown_one() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;
        let sent = email_row(
            &ctx,
            f.user_id,
            f.event_a.1,
            "a@rcpt.test",
            &[("status", "'sent'"), ("sent_at", "now()")],
        )
        .await;
        let skipped = email_row(
            &ctx,
            f.user_id,
            f.event_a.1,
            "b@rcpt.test",
            &[("status", "'skipped'"), ("skipped_reason", "'opted_out'")],
        )
        .await;
        let pending = email_row(&ctx, f.user_id, f.event_a.1, "c@rcpt.test", &[]).await;
        let failed = email_row(&ctx, f.user_id, f.event_a.1, "d@rcpt.test", FAILED).await;

        for (status, expected) in [
            ("sent", &sent),
            ("skipped", &skipped),
            ("pending", &pending),
            ("failed", &failed),
        ] {
            let (code, body) = list(&request, &f.token, &[("status", status)]).await;
            assert_eq!(code, 200, "{status}: {body}");
            assert_eq!(ids(&body), vec![expected.clone()], "{status}");
        }
        let (code, body) = list(&request, &f.token, &[("status", "sending")]).await;
        assert_eq!((code, body["data"].as_array().unwrap().len()), (200, 0));

        let (code, body) = list(&request, &f.token, &[("status", "bogus")]).await;
        assert_eq!(code, 400, "{body}");
        assert_eq!(body["error"], "validation_failed");
        assert_eq!(body["errors"]["status"][0]["code"], "invalid_status");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_filters_by_event_unknown_is_empty_malformed_is_400() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;
        let in_a = email_row(&ctx, f.user_id, f.event_a.1, "a@rcpt.test", FAILED).await;
        let in_b = email_row(&ctx, f.user_id, f.event_b.1, "b@rcpt.test", FAILED).await;

        let (_, all) = list(&request, &f.token, &[]).await;
        let mut got = ids(&all);
        got.sort();
        let mut want = vec![in_a.clone(), in_b.clone()];
        want.sort();
        assert_eq!(got, want);
        // Events are batch-loaded: each row names its own event.
        for item in all["data"].as_array().unwrap() {
            let (pid, title) = if item["id"] == json!(in_a) {
                (&f.event_a.0, "Event A")
            } else {
                (&f.event_b.0, "Event B")
            };
            assert_eq!(item["event"], json!({"id": pid, "title": title}));
        }

        let (code, body) = list(&request, &f.token, &[("event_id", &f.event_b.0)]).await;
        assert_eq!(code, 200);
        assert_eq!(ids(&body), vec![in_b]);

        let (code, body) = list(&request, &f.token, &[("event_id", UNKNOWN)]).await;
        assert_eq!(code, 200, "{body}");
        assert_eq!(body["data"], json!([]));
        assert_eq!(body["meta"]["total_items"], 0);

        let (code, body) = list(&request, &f.token, &[("event_id", "nope")]).await;
        assert_eq!(code, 400, "{body}");
        assert_eq!(body["error"], "validation_failed");
        assert_eq!(body["errors"]["event_id"][0]["code"], "invalid_event_id");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_sorts_by_created_at_or_failed_at_with_id_tiebreak() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;
        // Fixed timestamps; `d` ties with `c` on both, so the larger id comes first.
        let mk = |tag: &'static str, created: &'static str, failed: &'static str| {
            let ctx = ctx.clone();
            let (user, event) = (f.user_id, f.event_a.1);
            async move {
                email_row(
                    &ctx,
                    user,
                    event,
                    &format!("{tag}@rcpt.test"),
                    &[
                        ("status", "'failed'"),
                        ("failed_at", failed),
                        ("created_at", created),
                    ],
                )
                .await
            }
        };
        let a = mk("a", "'2026-01-01 08:00:00+00'", "'2026-01-01 08:30:00+00'").await;
        let b = mk("b", "'2026-01-01 09:00:00+00'", "'2026-01-01 08:50:00+00'").await;
        let c = mk("c", "'2026-01-01 10:00:00+00'", "'2026-01-01 08:40:00+00'").await;
        let d_pid = mk("d", "'2026-01-01 10:00:00+00'", "'2026-01-01 08:40:00+00'").await;

        let (_, default) = list(&request, &f.token, &[]).await;
        assert_eq!(
            ids(&default),
            vec![d_pid.clone(), c.clone(), b.clone(), a.clone()]
        );
        let (_, by_created) = list(&request, &f.token, &[("sort", "-created_at")]).await;
        assert_eq!(ids(&by_created), ids(&default));
        let (_, by_failed) = list(&request, &f.token, &[("sort", "-failed_at")]).await;
        assert_eq!(ids(&by_failed), vec![b, d_pid, c, a]);

        let (code, body) = list(&request, &f.token, &[("sort", "created_at")]).await;
        assert_eq!(code, 400, "{body}");
        assert_eq!(body["errors"]["sort"][0]["code"], "invalid_sort");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn list_paginates() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;
        for i in 0..5 {
            email_row(
                &ctx,
                f.user_id,
                f.event_a.1,
                &format!("p{i}@rcpt.test"),
                &[
                    ("status", "'failed'"),
                    ("failed_at", "now()"),
                    ("created_at", &format!("now() - interval '{i} minutes'")),
                ],
            )
            .await;
        }
        let (_, all) = list(&request, &f.token, &[("page_size", "100")]).await;
        let order = ids(&all);
        assert_eq!(order.len(), 5);

        let (code, p1) = list(&request, &f.token, &[("page_size", "2")]).await;
        assert_eq!(code, 200);
        assert_eq!(ids(&p1), order[..2]);
        assert_eq!(p1["meta"]["total_items"], 5);
        assert_eq!(p1["meta"]["total_pages"], 3);
        let (_, p3) = list(&request, &f.token, &[("page_size", "2"), ("page", "3")]).await;
        assert_eq!(ids(&p3), order[4..]);
        let (_, p4) = list(&request, &f.token, &[("page_size", "2"), ("page", "4")]).await;
        assert!(p4["data"].as_array().unwrap().is_empty());

        for query in [[("page_size", "101")], [("page", "0")]] {
            let (code, body) = list(&request, &f.token, &query).await;
            assert_eq!(code, 400, "{body}");
            assert_eq!(body["error"], "validation_failed");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// #45 retry
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn retry_of_a_failed_email_answers_202_pending_then_the_job_sends_it() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;
        // A recipient that can really be sent to: verified, opted in, event published.
        let user = create_user(&ctx, "lan.real@rcpt.test", TEST_PASSWORD, true).await;
        execute(&ctx, &preference_insert_sql(user.id, &[]), vec![]).await;
        let pid = email_row(&ctx, user.id, f.event_a.1, "lan.real@rcpt.test", FAILED).await;

        let before = deliveries(&ctx);
        let (status, body) = retry(&request, &f.token, &pid).await;
        assert_eq!(status, 202, "{body}");
        // The response is the reset row, whatever the (inline) worker did next.
        assert_eq!(body["id"], pid);
        assert_eq!(body["notification_type"], "event_published");
        assert_eq!(body["status"], "pending");
        assert_eq!(body["attempts"], 0);
        assert!(body["last_error_code"].is_null() && body["last_error"].is_null());
        assert!(body["failed_at"].is_null());
        assert_eq!(body["recipient_email"], "l***@rcpt.test");
        assert_eq!(
            body["event"],
            json!({"id": f.event_a.0, "title": "Event A"})
        );

        // ForegroundBlocking ran the job inline: the row is now sent through the stub mailer.
        let after = email_by_pid(&ctx, &pid).await;
        assert_eq!(after.status, "sent");
        assert_eq!(after.attempts, 1);
        assert!(after.sent_at.is_some() && after.failed_at.is_none());
        assert_eq!(deliveries(&ctx), before + 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn retry_of_a_row_that_is_not_failed_is_409_and_changes_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;
        let sending: &[(&str, &str)] = &[
            ("status", "'sending'"),
            ("lease_token", "gen_random_uuid()"),
            ("lease_expires_at", "now() + interval '1 minute'"),
        ];
        let cases: [(&str, &[(&str, &str)]); 4] = [
            ("pending", &[]),
            ("sending", sending),
            ("sent", &[("status", "'sent'"), ("sent_at", "now()")]),
            (
                "skipped",
                &[("status", "'skipped'"), ("skipped_reason", "'opted_out'")],
            ),
        ];
        let before = deliveries(&ctx);
        for (name, overrides) in cases {
            let pid = email_row(&ctx, f.user_id, f.event_a.1, "z@rcpt.test", overrides).await;
            let snapshot = email_by_pid(&ctx, &pid).await;
            let (status, body) = retry(&request, &f.token, &pid).await;
            assert_eq!(status, 409, "{name}: {body}");
            assert_eq!(body["error"], "invalid_state_transition", "{name}");
            assert_eq!(
                body["errors"],
                json!({"from": name, "to": "pending"}),
                "{name}: the {{from, to}} contract"
            );
            assert_eq!(
                email_by_pid(&ctx, &pid).await,
                snapshot,
                "{name}: unchanged"
            );
        }
        assert_eq!(deliveries(&ctx), before, "nothing was sent");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn retry_of_an_unknown_or_malformed_id_is_404() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;
        for id in [UNKNOWN, "not-a-uuid", "7"] {
            let (status, body) = retry(&request, &f.token, id).await;
            assert_eq!(status, 404, "{id}: {body}");
            assert_eq!(body["error"], "not_found");
        }
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// end to end
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn opted_in_signup_then_publish_sends_one_email_and_the_summary_shows_it() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "boss@example.com").await;

        // Two verified signups through the API: one opted in, one not.
        let guest = fetch_guest_csrf(&request).await;
        for (email, opt_in) in [("yes.user@rcpt.test", true), ("no.user@rcpt.test", false)] {
            let r = request
                .post("/api/v1/auth/register")
                .with_guest_csrf(&guest)
                .json(&json!({
                    "email": email, "password": TEST_PASSWORD, "name": "Rcpt User",
                    "subscribe_event_announcements": opt_in
                }))
                .await;
            assert_eq!(r.status_code().as_u16(), 202);
            execute(
                &ctx,
                "UPDATE users SET email_verified_at = now(), account_verification_method = 'email_link', email_ownership_verified_at = now() WHERE email = $1",
                vec![email.into()],
            )
            .await;
        }
        let pid = insert_event(&ctx, boss, "draft", &[("title", "'Launch Day'")]).await;
        let event_id = row(&ctx, &pid).await.id;
        let before = deliveries(&ctx);

        let r = request
            .post(&format!("/api/v1/admin/events/{pid}/publish"))
            .with_session(&token)
            .await;
        assert_eq!(r.status_code().as_u16(), 200, "{}", r.text());

        // Outbox processed, exactly one row for the opted-in user, none for the other.
        let outbox = outbox_events::Entity::find()
            .filter(outbox_events::Column::AggregateId.eq(event_id))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("outbox row");
        assert_eq!(outbox.status, "processed");
        assert_eq!(outbox.recipients_created, 1);
        let emails = email_notifications::Entity::find()
            .filter(email_notifications::Column::EventId.eq(event_id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(emails.len(), 1, "only the opted-in user gets a row");
        assert_eq!(emails[0].recipient_email, "yes.user@rcpt.test");
        assert_eq!(emails[0].status, "sent");
        assert_eq!(emails[0].attempts, 1);
        assert_eq!(deliveries(&ctx), before + 1, "one mail through the stub");

        // #43 agrees.
        let (status, summary) = summary(&request, &token, &pid).await;
        assert_eq!(status, 200, "{summary}");
        assert_eq!(summary["outbox_status"], "processed");
        assert_eq!(summary["recipients_created"], 1);
        assert_eq!(summary["total"], 1);
        assert_eq!(summary["sent"], 1);
        assert_eq!(summary["failed"], 0);
        // #44 shows it under `sent`, masked.
        let (_, listed) = list(&request, &token, &[("status", "sent"), ("event_id", &pid)]).await;
        assert_eq!(listed["data"][0]["notification_type"], "event_published");
        assert_eq!(listed["data"][0]["recipient_email"], "y***@rcpt.test");
        assert_eq!(listed["data"][0]["event"]["title"], "Launch Day");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn summary_excludes_attendee_application_emails_and_list_reports_notification_type() {
    request::<App, _, _>(|request, ctx| async move {
        let f = fixture(&request, &ctx).await;

        let dedupe = format!("'event.published:{}'", f.event_a.1);
        let outbox_sql = crate::support::outbox_insert_sql(
            f.event_a.1,
            &[
                ("dedupe_key", dedupe.as_str()),
                ("status", "'processed'"),
                ("processed_at", "now()"),
                ("recipients_created", "1"),
            ],
        );
        execute(&ctx, &outbox_sql, vec![]).await;

        // One broadcast event_published row (sent) plus two transactional attendee_application_* rows.
        email_row(
            &ctx,
            f.user_id,
            f.event_a.1,
            "pub@rcpt.test",
            &[("status", "'sent'"), ("sent_at", "now()")],
        )
        .await;
        email_row(
            &ctx,
            f.user_id,
            f.event_a.1,
            "recv@rcpt.test",
            &[
                ("notification_type", "'attendee_application_received'"),
                ("dedupe_key", "'attendee_application_received:9001'"),
                ("status", "'sent'"),
                ("sent_at", "now()"),
            ],
        )
        .await;
        let rev_failed_pid = email_row(
            &ctx,
            f.user_id,
            f.event_a.1,
            "rev@rcpt.test",
            &[
                ("notification_type", "'attendee_application_reviewed'"),
                (
                    "dedupe_key",
                    "'attendee_application_reviewed:9001:rejected'",
                ),
                ("status", "'failed'"),
                ("attempts", "3"),
                ("failed_at", "now()"),
                ("last_error_code", "'smtp_permanent'"),
                ("last_error", "'smtp_permanent'"),
            ],
        )
        .await;

        // Summary (#43) counts strictly `event_published`, unaffected by transactional emails.
        let (status, sum_body) = summary(&request, &f.token, &f.event_a.0).await;
        assert_eq!(status, 200, "{sum_body}");
        assert_eq!(sum_body["recipients_created"], 1);
        assert_eq!(sum_body["total"], 1);
        assert_eq!(sum_body["sent"], 1);
        assert_eq!(sum_body["failed"], 0);
        assert_eq!(sum_body["pending"], 0);
        assert_eq!(sum_body["sending"], 0);
        assert_eq!(sum_body["skipped"], 0);

        // Email list (#44) exposes `notification_type` for both broadcast and transactional rows.
        let (code, failed_list) = list(
            &request,
            &f.token,
            &[("status", "failed"), ("event_id", &f.event_a.0)],
        )
        .await;
        assert_eq!(code, 200, "{failed_list}");
        assert_eq!(ids(&failed_list), vec![rev_failed_pid]);
        assert_eq!(
            failed_list["data"][0]["notification_type"],
            "attendee_application_reviewed"
        );

        let (code, sent_list) = list(
            &request,
            &f.token,
            &[("status", "sent"), ("event_id", &f.event_a.0)],
        )
        .await;
        assert_eq!(code, 200, "{sent_list}");
        let mut types: Vec<&str> = sent_list["data"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["notification_type"].as_str().unwrap())
            .collect();
        types.sort_unstable();
        assert_eq!(types, ["attendee_application_received", "event_published"]);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api47_status_all_and_notification_type_filter_across_all_12_types() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "api47-boss@example.com").await;
        let user = create_user(&ctx, "api47-rcpt@example.com", TEST_PASSWORD, true).await;
        let event_pid = insert_event(&ctx, boss, "published", &[]).await;
        let event_id = row(&ctx, &event_pid).await.id;

        let all_types = [
            ("event_published", "'sent'", "now()", "NULL"),
            ("attendee_application_received", "'sent'", "now()", "NULL"),
            ("attendee_application_reviewed", "'failed'", "NULL", "now()"),
            ("attendee_registration_revoked", "'pending'", "NULL", "NULL"),
            ("speaker_submission_revoked", "'sending'", "NULL", "NULL"),
            (
                "speaker_submission_revision_requested",
                "'skipped'",
                "NULL",
                "NULL",
            ),
            ("speaker_submission_received", "'sent'", "now()", "NULL"),
            ("speaker_submission_reviewed", "'failed'", "NULL", "now()"),
            ("event_cancelled", "'sent'", "now()", "NULL"),
            ("event_schedule_changed", "'skipped'", "NULL", "NULL"),
            ("event_reminder_24h", "'sent'", "now()", "NULL"),
            ("admin_finalize_reminder", "'sent'", "now()", "NULL"),
        ];

        for (i, (nt, st, sent_at, failed_at)) in all_types.iter().enumerate() {
            let nt_lit = format!("'{nt}'");
            let dk_lit = format!("'api47:{nt}:{i}'");
            let mut ov: Vec<(&str, &str)> = vec![
                ("notification_type", nt_lit.as_str()),
                ("dedupe_key", dk_lit.as_str()),
                ("status", st),
                ("sent_at", sent_at),
                ("failed_at", failed_at),
            ];
            if *st == "'failed'" {
                ov.extend_from_slice(&[
                    ("attempts", "3"),
                    ("last_error_code", "'smtp_permanent'"),
                    ("last_error", "'smtp_permanent'"),
                ]);
            } else if *st == "'sending'" {
                ov.extend_from_slice(&[
                    ("lease_token", "gen_random_uuid()"),
                    ("lease_expires_at", "now() + interval '1 minute'"),
                ]);
            } else if *st == "'skipped'" {
                ov.push(("skipped_reason", "'event_already_started'"));
            }
            email_row(&ctx, user.id, event_id, &format!("u{i}@example.com"), &ov).await;
        }

        // 1. Omitted `status` preserves backward compatibility: defaults strictly to `failed` (2 rows).
        let (code, default_list) = list(&request, &token, &[("event_id", &event_pid)]).await;
        assert_eq!(code, 200, "{default_list}");
        assert_eq!(default_list["meta"]["total_items"], 2);
        for item in default_list["data"].as_array().unwrap() {
            assert_eq!(item["status"], "failed");
        }

        // 2. `status=all` returns all 12 rows across every status, including NULL `failed_at` rows under `-failed_at`.
        let (code, all_list) = list(
            &request,
            &token,
            &[
                ("status", "all"),
                ("event_id", &event_pid),
                ("page_size", "50"),
            ],
        )
        .await;
        assert_eq!(code, 200, "{all_list}");
        assert_eq!(all_list["meta"]["total_items"], 12);
        assert_eq!(all_list["data"].as_array().unwrap().len(), 12);

        // 3. `notification_type` filters cleanly for each of the 12 supported types.
        for (nt, expected_status_lit, _, _) in &all_types {
            let (code, filtered) = list(
                &request,
                &token,
                &[
                    ("status", "all"),
                    ("event_id", &event_pid),
                    ("notification_type", nt),
                ],
            )
            .await;
            assert_eq!(code, 200, "{nt}: {filtered}");
            assert_eq!(filtered["meta"]["total_items"], 1, "{nt}");
            assert_eq!(filtered["data"][0]["notification_type"], *nt);
            assert_eq!(
                filtered["data"][0]["status"],
                expected_status_lit.trim_matches('\'')
            );
        }

        // 4. Unknown `notification_type` returns `400 validation_failed` (`invalid_notification_type`).
        let (code, bad_nt) = list(
            &request,
            &token,
            &[("status", "all"), ("notification_type", "bogus_type")],
        )
        .await;
        assert_eq!(code, 400, "{bad_nt}");
        assert_eq!(bad_nt["error"], "validation_failed");
        assert_eq!(
            bad_nt["errors"]["notification_type"][0]["code"],
            "invalid_notification_type"
        );
        // Retired waitlist, fallback, extra-slot and stalled-alert types are no longer filters.
        for retired in [
            "waitlist_joined",
            "waitlist_promoted",
            "speaker_fallback_unavailable",
            "extra_slot_allocated",
            "admin_stalled_pending_alert",
        ] {
            let (code, body) = list(
                &request,
                &token,
                &[("status", "all"), ("notification_type", retired)],
            )
            .await;
            assert_eq!(code, 400, "{retired}: {body}");
            assert_eq!(
                body["errors"]["notification_type"][0]["code"], "invalid_notification_type",
                "{retired}"
            );
        }

        // 5. `API-37` summary counts ONLY `event_published` (`total = 1`, `sent = 1`).
        let (code, sum) = summary(&request, &token, &event_pid).await;
        assert_eq!(code, 200, "{sum}");
        assert_eq!(sum["total"], 1);
        assert_eq!(sum["sent"], 1);
        assert_eq!(sum["failed"], 0);
        assert_eq!(sum["skipped"], 0);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api47_keyset_cursor_pagination_and_validation() {
    request::<App, _, _>(|request, ctx| async move {
        let (boss, token) = admin(&request, &ctx, "cursor47-boss@example.com").await;
        let user = create_user(&ctx, "cursor47-u@example.com", TEST_PASSWORD, true).await;
        let event_pid = insert_event(&ctx, boss, "published", &[]).await;
        let event_id = row(&ctx, &event_pid).await.id;

        // Insert 5 failed rows sharing an identical `created_at` and `failed_at` timestamp to test `id DESC` tie-breaking.
        let fixed_ts = "'2026-11-20T10:00:00Z'::timestamptz";
        for i in 0..5 {
            let dk = format!("'cursor47:{i}'");
            email_row(
                &ctx,
                user.id,
                event_id,
                &format!("c{i}@example.com"),
                &[
                    ("dedupe_key", dk.as_str()),
                    ("status", "'failed'"),
                    ("attempts", "3"),
                    ("created_at", fixed_ts),
                    ("failed_at", fixed_ts),
                    ("last_error_code", "'smtp_permanent'"),
                    ("last_error", "'smtp_permanent'"),
                ],
            )
            .await;
        }

        let (code, p1) = list(&request, &token, &[("page_size", "2")]).await;
        assert_eq!(code, 200, "{p1}");
        let cur1 = p1["next_cursor"]
            .as_str()
            .expect("p1 next_cursor")
            .to_string();

        // Walk page 2 and page 3 using cursor (skips COUNT(*), exposes meta.has_more).
        let (code, p2) = list(&request, &token, &[("page_size", "2"), ("cursor", &cur1)]).await;
        assert_eq!(code, 200, "{p2}");
        assert_eq!(p2["meta"], json!({ "page_size": 2, "has_more": true }));
        let cur2 = p2["next_cursor"]
            .as_str()
            .expect("p2 next_cursor")
            .to_string();

        let (code, p3) = list(&request, &token, &[("page_size", "2"), ("cursor", &cur2)]).await;
        assert_eq!(code, 200, "{p3}");
        assert_eq!(p3["meta"], json!({ "page_size": 2, "has_more": false }));
        assert!(p3.get("next_cursor").is_none());

        let mut seen = Vec::new();
        for p in [&p1, &p2, &p3] {
            for row in p["data"].as_array().unwrap() {
                seen.push(row["id"].as_str().unwrap().to_string());
            }
        }
        assert_eq!(seen.len(), 5);
        seen.sort();
        seen.dedup();
        assert_eq!(
            seen.len(),
            5,
            "zero duplicates or skipped rows across identical timestamps"
        );

        // Conflict with explicit `page > 1`, wrong sort cursor, and malformed cursor.
        let (code, conflict) = list(
            &request,
            &token,
            &[("cursor", &cur1), ("page", "2"), ("page_size", "2")],
        )
        .await;
        assert_eq!(code, 400);
        assert_eq!(
            conflict["errors"]["cursor"][0]["code"],
            "cursor_conflicts_with_page"
        );

        let (code, unsupported) = list(
            &request,
            &token,
            &[("cursor", &cur1), ("sort", "-failed_at"), ("status", "all")],
        )
        .await;
        assert_eq!(code, 400);
        assert_eq!(
            unsupported["errors"]["cursor"][0]["code"],
            "cursor_unsupported_for_sort"
        );

        let (code, wrong_scope) = list(
            &request,
            &token,
            &[
                ("cursor", &cur1),
                ("sort", "-failed_at"),
                ("status", "failed"),
            ],
        )
        .await;
        assert_eq!(code, 400);
        assert_eq!(wrong_scope["errors"]["cursor"][0]["code"], "invalid_cursor");
    })
    .await;
}
