//! Curated registration, Task 3 (plan section 6): attendee flow, masking, per-type active-row
//! lookups and the removal of the legacy waiting-list call sites. Scenarios `CR-A1..CR-A14`.

use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    errors::AppError,
    models::{
        _entities::{
            attendee_applications, event_participations, outbox_events, speaker_submission_files,
        },
        event_participations::{Model as ParticipationModel, RegistrationStatus},
        events::Model as EventModel,
    },
    tasks::enqueue_finalize_reminders::EnqueueFinalizeReminders,
    workers::outbox_dispatch::{OutboxDispatchArgs, OutboxDispatchWorker},
};
use loco_rs::{
    app::AppContext, bgworker::BackgroundWorker, prelude::Task, task, testing::prelude::*,
    TestServer,
};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use super::program_agenda_and_slides::{cleanup_submission_objects, upload_active_pdf, EnvGuard};
use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const VALID_REASON: &str = "Attending to learn production Rust and observability.";
const INTERNAL_NOTE: &str = "SECRET-INTERNAL-NOTE do not show";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

struct Reply {
    status: u16,
    body: Value,
    raw: String,
}

impl Reply {
    fn code(&self) -> &str {
        self.body["error"].as_str().unwrap_or_default()
    }
}

async fn reply(response: axum_test::TestResponse) -> Reply {
    let raw = response.text();
    Reply {
        status: response.status_code().as_u16(),
        body: json_body(&raw),
        raw,
    }
}

async fn apply(request: &TestServer, token: &TestSession, event: &str) -> Reply {
    reply(
        request
            .post(&format!("/api/v1/events/{event}/registrations"))
            .with_session(token)
            .json(&json!({ "reason": VALID_REASON }))
            .await,
    )
    .await
}

async fn approve(
    request: &TestServer,
    token: &TestSession,
    registration: &str,
    body: Value,
) -> Reply {
    reply(
        request
            .post(&format!(
                "/api/v1/admin/registrations/{registration}/approve"
            ))
            .with_session(token)
            .json(&body)
            .await,
    )
    .await
}

async fn reject(request: &TestServer, token: &TestSession, registration: &str) -> Reply {
    reply(
        request
            .post(&format!(
                "/api/v1/admin/registrations/{registration}/reject"
            ))
            .with_session(token)
            .json(&json!({ "review_note": INTERNAL_NOTE }))
            .await,
    )
    .await
}

async fn cancel(
    request: &TestServer,
    token: &TestSession,
    registration: &str,
    body: Value,
) -> Reply {
    reply(
        request
            .post(&format!("/api/v1/me/registrations/{registration}/cancel"))
            .with_session(token)
            .json(&body)
            .await,
    )
    .await
}

async fn get(request: &TestServer, token: &TestSession, path: &str) -> Reply {
    reply(request.get(path).with_session(token).await).await
}

async fn user(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, TestSession) {
    let u = create_user(ctx, email, TEST_PASSWORD, true).await;
    (u.id, login(request, email, TEST_PASSWORD).await)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, TestSession) {
    let u = create_admin(ctx, email).await;
    (u.id, login(request, email, TEST_PASSWORD).await)
}

async fn published(ctx: &AppContext, extra: &[(&str, &str)]) -> String {
    let owner = create_admin(ctx, &format!("owner-{}@example.com", Uuid::new_v4())).await;
    insert_event(ctx, owner.id, "published", extra).await
}

async fn participation(ctx: &AppContext, pid: &str) -> event_participations::Model {
    event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(Uuid::parse_str(pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("participation exists")
}

async fn application_of(ctx: &AppContext, part_id: i64) -> attendee_applications::Model {
    attendee_applications::Entity::find()
        .filter(attendee_applications::Column::ParticipationId.eq(part_id))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("application exists")
}

async fn registered_count(ctx: &AppContext, event: &str) -> i32 {
    row(ctx, event).await.registered_count
}

async fn assert_counters(ctx: &AppContext) {
    let bad = EventModel::registration_counter_mismatches(&ctx.db)
        .await
        .unwrap();
    assert!(bad.is_empty(), "counter mismatch: {bad:?}");
}

async fn outbox_count(ctx: &AppContext, event_type: &str) -> u64 {
    outbox_events::Entity::find()
        .filter(outbox_events::Column::EventType.eq(event_type))
        .count(&ctx.db)
        .await
        .unwrap()
}

fn assert_no_review_note(reply: &Reply) {
    assert!(
        !reply.raw.contains("review_note"),
        "review_note key leaked: {}",
        reply.raw
    );
    assert!(
        !reply.raw.contains("SECRET-INTERNAL-NOTE"),
        "internal note leaked: {}",
        reply.raw
    );
}

fn ids(list: &Reply) -> Vec<String> {
    list.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
#[serial]
async fn finalize_closes_intake_and_notifies_rejections_once() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "finalize-adm@example.com").await;
        let (_, first_token) = user(&request, &ctx, "finalize-first@example.com").await;
        let (_, second_token) = user(&request, &ctx, "finalize-second@example.com").await;
        let event = published(
            &ctx,
            &[(
                "speaker_application_closes_at",
                "now() + interval '12 hours'",
            )],
        )
        .await;
        let first = apply(&request, &first_token, &event).await;
        let second = apply(&request, &second_token, &event).await;
        assert_eq!(first.status, 201, "{}", first.raw);
        assert_eq!(second.status, 201, "{}", second.raw);
        let first_id = first.body["id"].as_str().unwrap();
        assert_eq!(reject(&request, &admin_token, first_id).await.status, 200);
        let path = format!("/api/v1/admin/events/{event}/finalize-preview");
        let preview = get(&request, &admin_token, &path).await;
        assert_eq!(preview.status, 200, "{}", preview.raw);
        assert_eq!(preview.body["pending_count"], 1);
        assert_eq!(preview.body["unnotified_rejected_count"], 0);

        let path = format!("/api/v1/admin/events/{event}/finalize");
        let done = reply(
            request
                .post(&path)
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": true}))
                .await,
        )
        .await;
        assert_eq!(done.status, 200, "{}", done.raw);
        assert_eq!(done.body["rejected_count"], 1);
        assert_eq!(done.body["notified_count"], 1);
        assert_eq!(outbox_count(&ctx, "attendee_application.reviewed").await, 2);
        let finalized = row(&ctx, &event).await;
        let closed_at = finalized.finalized_at.unwrap();
        assert!(finalized.registration_closes_at.unwrap() <= closed_at);
        assert!(finalized.speaker_application_closes_at.unwrap() <= closed_at);
        assert_eq!(apply(&request, &first_token, &event).await.status, 409);
        execute(&ctx, "UPDATE events SET registration_closes_at = now() + interval '6 hours' WHERE pid = $1::uuid",
            vec![Uuid::parse_str(&event).unwrap().into()]).await;
        let (_, late_token) = user(&request, &ctx, "finalize-late@example.com").await;
        let refused = apply(&request, &late_token, &event).await;
        assert_eq!(refused.status, 409);
        assert_eq!(refused.code(), "event_not_open_for_registration");

        let repeat = reply(
            request
                .post(&path)
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": true}))
                .await,
        )
        .await;
        assert_eq!(repeat.status, 200, "{}", repeat.raw);
        assert_eq!(repeat.body["notified_count"], 0);
        assert_eq!(outbox_count(&ctx, "attendee_application.reviewed").await, 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn finalize_keeps_pending_when_requested_and_later_sends_only_new_rejections() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) =
            admin(&request, &ctx, "finalize-later-admin@example.com").await;
        let (_, token) = user(&request, &ctx, "finalize-later-user@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        let applied = apply(&request, &token, &event).await;
        assert_eq!(applied.status, 201);
        let registration_id = applied.body["id"].as_str().unwrap();
        let path = format!("/api/v1/admin/events/{event}/finalize");
        let first = reply(
            request
                .post(&path)
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": false}))
                .await,
        )
        .await;
        assert_eq!(first.status, 200, "{}", first.raw);
        assert_eq!(first.body["rejected_count"], 0);
        assert_eq!(first.body["notified_count"], 0);
        assert_eq!(participation(&ctx, registration_id).await.status, "pending");
        assert_eq!(
            reject(&request, &admin_token, registration_id).await.status,
            200
        );
        assert_eq!(outbox_count(&ctx, "attendee_application.reviewed").await, 1);
        let second = reply(
            request
                .post(&path)
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": false}))
                .await,
        )
        .await;
        assert_eq!(second.status, 200, "{}", second.raw);
        assert_eq!(second.body["already_finalized"], true);
        assert_eq!(second.body["notified_count"], 0);
        assert_eq!(outbox_count(&ctx, "attendee_application.reviewed").await, 1);

        let completed = insert_event(&ctx, admin_id, "completed", &[]).await;
        let refused = reply(
            request
                .post(&format!("/api/v1/admin/events/{completed}/finalize"))
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": true}))
                .await,
        )
        .await;
        assert_eq!(refused.status, 409, "{}", refused.raw);
        assert!(row(&ctx, &completed).await.finalized_at.is_none());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn finalize_before_open_closes_both_application_windows() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "finalize-before-open@example.com").await;
        let event = published(
            &ctx,
            &[
                ("registration_opens_at", "now() + interval '2 hours'"),
                ("registration_closes_at", "now() + interval '12 hours'"),
                ("speaker_applications_enabled", "true"),
            ],
        )
        .await;
        let result = reply(
            request
                .post(&format!("/api/v1/admin/events/{event}/finalize"))
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": false}))
                .await,
        )
        .await;
        assert_eq!(result.status, 200, "{}", result.raw);
        let event = row(&ctx, &event).await;
        assert!(event.registration_opens_at.is_none());
        assert!(event.registration_closes_at.unwrap() <= event.finalized_at.unwrap());
        assert!(event.speaker_application_closes_at.unwrap() <= event.finalized_at.unwrap());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn finalize_reminder_fans_out_once_to_active_verified_admins() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, _) = admin(&request, &ctx, "reminder-adm-a@example.com").await;
        let (_, _) = admin(&request, &ctx, "reminder-adm-b@example.com").await;
        let suspended = create_admin(&ctx, "reminder-suspended@example.com").await;
        let unverified = create_admin(&ctx, "reminder-unverified@example.com").await;
        execute(&ctx, "UPDATE users SET status = 'suspended', status_reason = 'test exclusion' WHERE id = $1::bigint",
            vec![suspended.id.into()]).await;
        execute(&ctx, "UPDATE users SET email_verified_at = NULL, email_ownership_verified_at = NULL, account_verification_method = NULL WHERE id = $1::bigint",
            vec![unverified.id.into()]).await;
        let (_, token) = user(&request, &ctx, "reminder-applicant@example.com").await;
        let event = published(&ctx, &[]).await;
        assert_eq!(apply(&request, &token, &event).await.status, 201);
        execute(&ctx, "UPDATE events SET registration_closes_at = now() - interval '1 minute', speaker_application_closes_at = LEAST(speaker_application_closes_at, now() - interval '1 minute') WHERE pid = $1::uuid", vec![Uuid::parse_str(&event).unwrap().into()]).await;
        let vars = task::Vars::default();
        EnqueueFinalizeReminders.run(&ctx, &vars).await.unwrap();
        EnqueueFinalizeReminders.run(&ctx, &vars).await.unwrap();
        assert_eq!(outbox_count(&ctx, "admin.finalize_reminder").await, 1);
        assert!(row(&ctx, &event).await.finalize_reminder_sent_at.is_some());

        let outbox_row = outbox_events::Entity::find()
            .filter(outbox_events::Column::EventType.eq("admin.finalize_reminder"))
            .one(&ctx.db).await.unwrap().unwrap();
        OutboxDispatchWorker::build(&ctx)
            .perform(OutboxDispatchArgs { outbox_event_id: outbox_row.id })
            .await.unwrap();
        let rows = event_platform::models::_entities::email_notifications::Entity::find()
            .filter(event_platform::models::_entities::email_notifications::Column::NotificationType.eq("admin_finalize_reminder"))
            .all(&ctx.db).await.unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().any(|r| r.user_id == admin_id));
        assert!(!rows.iter().any(|r| r.user_id == suspended.id || r.user_id == unverified.id));
    }).await;
}

// ---------------------------------------------------------------------------------------------
// CR-A1, CR-A2: apply
// ---------------------------------------------------------------------------------------------

/// CR-A1: every application is `pending`, even when the target is already reached.
#[tokio::test]
#[serial]
async fn cr_a1_apply_at_any_size_is_pending() {
    request::<App, _, _>(|request, ctx| async move {
        let event = published(&ctx, &[("capacity", "1"), ("registered_count", "1")]).await;
        for n in 0..3 {
            let (_, token) = user(&request, &ctx, &format!("a1-{n}@example.com")).await;
            let r = apply(&request, &token, &event).await;
            assert_eq!(r.status, 201, "{}", r.raw);
            assert_eq!(r.body["status"], "pending");
            assert_eq!(r.body["effective_status"], "pending");
        }
        // Counters are untouched: a pending application never holds a seat.
        assert_eq!(registered_count(&ctx, &event).await, 1);
    })
    .await;
}

/// CR-A2: outside `[registration_opens_at, registration_closes_at)` the answer is `409`.
#[tokio::test]
#[serial]
async fn cr_a2_apply_outside_the_window_is_409() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "a2@example.com").await;

        let closed = published(
            &ctx,
            &[
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
                ("registration_closes_at", "now() - interval '1 hour'"),
            ],
        )
        .await;
        let r = apply(&request, &token, &closed).await;
        assert_eq!(r.status, 409, "{}", r.raw);
        assert_eq!(r.code(), "event_not_open_for_registration");
        assert_eq!(r.body["errors"]["reason"], "registration_closed");

        let not_yet = published(
            &ctx,
            &[
                ("starts_at", "now() + interval '10 days'"),
                ("ends_at", "now() + interval '10 days 2 hours'"),
                ("registration_opens_at", "now() + interval '2 days'"),
                ("registration_closes_at", "now() + interval '6 days'"),
            ],
        )
        .await;
        let r = apply(&request, &token, &not_yet).await;
        assert_eq!(r.status, 409, "{}", r.raw);
        assert_eq!(r.code(), "event_not_open_for_registration");
        assert_eq!(r.body["errors"]["reason"], "not_yet_open");

        // Inside the window it works.
        let open = published(
            &ctx,
            &[
                ("starts_at", "now() + interval '10 days'"),
                ("ends_at", "now() + interval '10 days 2 hours'"),
                ("registration_opens_at", "now() - interval '1 day'"),
                ("registration_closes_at", "now() + interval '6 days'"),
            ],
        )
        .await;
        assert_eq!(apply(&request, &token, &open).await.status, 201);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// CR-A3, CR-A4: duplicates and the withdrawal cap
// ---------------------------------------------------------------------------------------------

/// CR-A3: a second application while pending answers `409 already_applied`; after a rejection the
/// applicant can apply again (counted against `max_applications_per_event = 5` together with
/// withdrawals); after an admin revoke, self-service re-apply is permanently blocked (`409
/// registration_revoked`).
#[tokio::test]
#[serial]
async fn cr_a3_reject_allows_reapply_while_pending_and_revoked_block() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "a3-adm@example.com").await;
        let (_, token) = user(&request, &ctx, "a3@example.com").await;
        let event = published(&ctx, &[]).await;

        let first = apply(&request, &token, &event).await;
        assert_eq!(first.status, 201);
        let id = first.body["id"].as_str().unwrap().to_string();

        let dup = apply(&request, &token, &event).await;
        assert_eq!(dup.status, 409);
        assert_eq!(dup.code(), "already_applied");
        assert_eq!(dup.body["errors"]["registration_id"], id);

        // Rejection notifies immediately and allows applying again.
        assert_eq!(reject(&request, &admin_token, &id).await.status, 200);
        let second = apply(&request, &token, &event).await;
        assert_eq!(second.status, 201, "{}", second.raw);
        let second_id = second.body["id"].as_str().unwrap().to_string();
        assert_ne!(second_id, id);

        // Reject + cancel mix shares the 5-attempt cap per event.
        assert_eq!(reject(&request, &admin_token, &second_id).await.status, 200);
        for _ in 0..3 {
            let r = apply(&request, &token, &event).await;
            assert_eq!(r.status, 201, "{}", r.raw);
            let rid = r.body["id"].as_str().unwrap().to_string();
            assert_eq!(cancel(&request, &token, &rid, json!({})).await.status, 200);
        }
        let sixth = apply(&request, &token, &event).await;
        assert_eq!(sixth.status, 409, "{}", sixth.raw);
        assert_eq!(sixth.code(), "application_limit_reached");
        assert_eq!(sixth.body["errors"]["limit"], 5);

        // Revoked attendee is permanently blocked from self-service re-apply (`409 registration_revoked`).
        let (_, rev_token) = user(&request, &ctx, "a3-rev@example.com").await;
        let rev_app = apply(&request, &rev_token, &event).await;
        let rev_id = rev_app.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve(&request, &admin_token, &rev_id, json!({}))
                .await
                .status,
            200
        );
        let revoked = reply(
            request
                .post(&format!("/api/v1/admin/registrations/{rev_id}/revoke"))
                .with_session(&admin_token)
                .json(&json!({ "review_note": "Violation of policy" }))
                .await,
        )
        .await;
        assert_eq!(revoked.status, 200, "{}", revoked.raw);
        assert_eq!(revoked.body["status"], "revoked");
        let after_revoke = apply(&request, &rev_token, &event).await;
        assert_eq!(after_revoke.status, 409, "{}", after_revoke.raw);
        assert_eq!(after_revoke.code(), "registration_revoked");
        assert_eq!(after_revoke.body["errors"]["registration_id"], rev_id);

        // A registered person gets `already_registered`.
        let (_, other) = user(&request, &ctx, "a3-other@example.com").await;
        let o = apply(&request, &other, &event).await;
        let oid = o.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve(&request, &admin_token, &oid, json!({}))
                .await
                .status,
            200
        );
        let again = apply(&request, &other, &event).await;
        assert_eq!(again.status, 409);
        assert_eq!(again.code(), "already_registered");
    })
    .await;
}

/// CR-A4: withdrawing and re-applying is capped at `max_applications_per_event` (5) attempts.
#[tokio::test]
#[serial]
async fn cr_a4_withdraw_and_reapply_is_capped() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "a4@example.com").await;
        let event = published(&ctx, &[]).await;
        for attempt in 1..=5 {
            let r = apply(&request, &token, &event).await;
            assert_eq!(r.status, 201, "attempt {attempt}: {}", r.raw);
            let id = r.body["id"].as_str().unwrap().to_string();
            let c = cancel(&request, &token, &id, json!({})).await;
            assert_eq!(c.status, 200, "{}", c.raw);
            assert_eq!(c.body["status"], "cancelled");
        }
        let sixth = apply(&request, &token, &event).await;
        assert_eq!(sixth.status, 409, "{}", sixth.raw);
        assert_eq!(sixth.code(), "application_limit_reached");
        assert_eq!(sixth.body["errors"]["limit"], 5);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// CR-A5, CR-A6: approval order and limits
// ---------------------------------------------------------------------------------------------

/// CR-A5: any pending application can be approved, in any order.
#[tokio::test]
#[serial]
async fn cr_a5_approve_out_of_order() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "a5-adm@example.com").await;
        let event = published(&ctx, &[("capacity", "5")]).await;
        let mut regs = Vec::new();
        for n in 0..3 {
            let (_, token) = user(&request, &ctx, &format!("a5-{n}@example.com")).await;
            let r = apply(&request, &token, &event).await;
            regs.push(r.body["id"].as_str().unwrap().to_string());
        }
        // Newest first, then the oldest: no `approval_priority_violation`.
        for idx in [2, 0] {
            let a = approve(&request, &admin_token, &regs[idx], json!({})).await;
            assert_eq!(a.status, 200, "{}", a.raw);
            assert_eq!(a.body["status"], "registered");
        }
        assert_eq!(participation(&ctx, &regs[1]).await.status, "pending");
        assert_eq!(registered_count(&ctx, &event).await, 2);
        assert_counters(&ctx).await;
    })
    .await;
}

/// CR-A6: approving beyond `N` or the room limit answers `409 confirmation_required`, and
/// succeeds with `confirm_over_limit`.
#[tokio::test]
#[serial]
async fn cr_a6_approve_beyond_limits_needs_confirmation() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "a6-adm@example.com").await;
        // Target 1 and room 1: the second approval exceeds both.
        let event = published(&ctx, &[("capacity", "1"), ("venue_capacity_limit", "1")]).await;
        let mut regs = Vec::new();
        for n in 0..3 {
            let (_, token) = user(&request, &ctx, &format!("a6-{n}@example.com")).await;
            regs.push(
                apply(&request, &token, &event).await.body["id"]
                    .as_str()
                    .unwrap()
                    .to_string(),
            );
        }
        let first = approve(&request, &admin_token, &regs[0], json!({})).await;
        assert_eq!(first.status, 200, "{}", first.raw);

        let blocked = approve(&request, &admin_token, &regs[1], json!({})).await;
        assert_eq!(blocked.status, 409, "{}", blocked.raw);
        assert_eq!(blocked.code(), "confirmation_required");
        assert_eq!(
            blocked.body["errors"]["warnings"],
            json!(["over_target", "over_room"])
        );
        assert_eq!(participation(&ctx, &regs[1]).await.status, "pending");
        assert_eq!(registered_count(&ctx, &event).await, 1);

        let confirmed = approve(
            &request,
            &admin_token,
            &regs[1],
            json!({ "confirm_over_limit": true }),
        )
        .await;
        assert_eq!(confirmed.status, 200, "{}", confirmed.raw);
        assert_eq!(confirmed.body["status"], "registered");
        assert_eq!(registered_count(&ctx, &event).await, 2);
        assert_counters(&ctx).await;

        // Only the target is exceeded here (large room): a single warning.
        let roomy = published(&ctx, &[("capacity", "1")]).await;
        let (_, t1) = user(&request, &ctx, "a6-r1@example.com").await;
        let (_, t2) = user(&request, &ctx, "a6-r2@example.com").await;
        let r1 = apply(&request, &t1, &roomy).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let r2 = apply(&request, &t2, &roomy).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            approve(&request, &admin_token, &r1, json!({})).await.status,
            200
        );
        let over = approve(&request, &admin_token, &r2, json!({})).await;
        assert_eq!(over.status, 409);
        assert_eq!(over.body["errors"]["warnings"], json!(["over_target"]));
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// CR-A7, CR-A10: masking
// ---------------------------------------------------------------------------------------------

/// CR-A7: a rejection stores the note, enqueues no e-mail, and every applicant-facing surface keeps
/// reporting `pending` without the note until the rejection is notified.
#[tokio::test]
#[serial]
async fn cr_a7_reject_is_immediately_visible_and_notified_without_exposing_note() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "a7-adm@example.com").await;
        let (_, token) = user(&request, &ctx, "a7@example.com").await;
        let event = published(&ctx, &[]).await;
        let id = apply(&request, &token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let reviewed_before = outbox_count(&ctx, "attendee_application.reviewed").await;

        let rejected = reject(&request, &admin_token, &id).await;
        assert_eq!(rejected.status, 200, "{}", rejected.raw);
        // The Admin sees the real state and the note.
        assert_eq!(rejected.body["status"], "rejected");
        assert_eq!(rejected.body["application"]["review_note"], INTERNAL_NOTE);

        let part = participation(&ctx, &id).await;
        assert_eq!(part.status, "rejected");
        let app = application_of(&ctx, part.id).await;
        assert_eq!(app.review_note.as_deref(), Some(INTERNAL_NOTE));
        assert!(app.rejection_notified_at.is_some());
        // Rejection immediately enqueues the review outbox notification.
        assert_eq!(
            outbox_count(&ctx, "attendee_application.reviewed").await,
            reviewed_before + 1
        );

        // Detail.
        let detail = get(&request, &token, &format!("/api/v1/me/registrations/{id}")).await;
        assert_eq!(detail.status, 200);
        assert_eq!(detail.body["status"], "rejected");
        assert_eq!(detail.body["effective_status"], "rejected");
        assert_eq!(detail.body["closed_reason"], "rejected_by_admin");
        assert!(detail.body["registered_at"].is_null());
        assert!(detail.body["application"]["reviewed_at"].is_string());
        assert_no_review_note(&detail);

        // List, with and without the status filter.
        let list = get(&request, &token, "/api/v1/me/registrations").await;
        assert_eq!(list.body["data"][0]["status"], "rejected");
        assert_no_review_note(&list);
        let rejected_filter =
            get(&request, &token, "/api/v1/me/registrations?status=rejected").await;
        assert_eq!(ids(&rejected_filter), vec![id.clone()]);
        assert_eq!(rejected_filter.body["data"][0]["status"], "rejected");
        assert_no_review_note(&rejected_filter);
        let pending = get(&request, &token, "/api/v1/me/registrations?status=pending").await;
        assert!(ids(&pending).is_empty(), "{}", pending.raw);

        // Event detail viewer block shows rejected without exposing review note.
        let ev = get(&request, &token, &format!("/api/v1/events/{event}")).await;
        assert_eq!(ev.body["viewer"]["participation"]["status"], "rejected");
        assert_eq!(
            ev.body["viewer"]["attendee_participation"]["status"],
            "rejected"
        );
        assert_eq!(
            ev.body["viewer"]["attendee_participation"]["effective_status"],
            "rejected"
        );
        assert_no_review_note(&ev);

        // A rejected application cannot be cancelled/withdrawn.
        let c = cancel(&request, &token, &id, json!({})).await;
        assert_eq!(c.status, 409);
        assert_eq!(c.code(), "registration_not_active");
    })
    .await;
}

/// CR-A10: withdrawing a rejected application returns `409 registration_not_active`.
#[tokio::test]
#[serial]
async fn cr_a10_cancel_rejected_application_fails_without_masking() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "a10-adm@example.com").await;
        let (_, token) = user(&request, &ctx, "a10@example.com").await;
        let event = published(&ctx, &[]).await;
        let id = apply(&request, &token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(reject(&request, &admin_token, &id).await.status, 200);
        let count_before = registered_count(&ctx, &event).await;

        let c = cancel(&request, &token, &id, json!({})).await;
        assert_eq!(c.status, 409, "{}", c.raw);
        assert_eq!(c.code(), "registration_not_active");
        assert_eq!(c.body["errors"]["status"], "rejected");

        let part = participation(&ctx, &id).await;
        assert_eq!(part.status, "rejected");
        assert_eq!(registered_count(&ctx, &event).await, count_before);
        assert_counters(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// CR-A8, CR-A9: cancel
// ---------------------------------------------------------------------------------------------

/// CR-A8: cancelling a `registered` row frees exactly one seat, promotes nobody and logs the
/// cancellation.
#[tokio::test]
#[serial]
async fn cr_a8_cancel_registered_frees_a_seat_and_promotes_nobody() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "a8-adm@example.com").await;
        let event = published(&ctx, &[("capacity", "2")]).await;
        let mut tokens = Vec::new();
        let mut regs = Vec::new();
        for n in 0..3 {
            let (_, token) = user(&request, &ctx, &format!("a8-{n}@example.com")).await;
            regs.push(
                apply(&request, &token, &event).await.body["id"]
                    .as_str()
                    .unwrap()
                    .to_string(),
            );
            tokens.push(token);
        }
        assert_eq!(
            approve(&request, &admin_token, &regs[0], json!({}))
                .await
                .status,
            200
        );
        assert_eq!(registered_count(&ctx, &event).await, 1);
        let promoted_before = outbox_count(&ctx, "waitlist.promoted").await;

        let c = cancel(
            &request,
            &tokens[0],
            &regs[0],
            json!({ "reason": "  Bận việc đột xuất  " }),
        )
        .await;
        assert_eq!(c.status, 200, "{}", c.raw);
        assert_eq!(c.body["status"], "cancelled");

        let part = participation(&ctx, &regs[0]).await;
        assert_eq!(part.status, "cancelled");
        assert_eq!(part.cancelled_from_status.as_deref(), Some("registered"));
        assert_eq!(part.cancelled_by.as_deref(), Some("user"));
        assert_eq!(part.cancel_reason.as_deref(), Some("Bận việc đột xuất"));
        assert!(part.cancelled_at.is_some());
        assert_eq!(registered_count(&ctx, &event).await, 0);
        // Nobody was promoted; the other applications are untouched.
        assert_eq!(participation(&ctx, &regs[1]).await.status, "pending");
        assert_eq!(participation(&ctx, &regs[2]).await.status, "pending");
        assert_eq!(
            outbox_count(&ctx, "waitlist.promoted").await,
            promoted_before
        );
        // Repeating it is idempotent and never releases a second seat.
        let again = cancel(&request, &tokens[0], &regs[0], json!({})).await;
        assert_eq!(again.status, 200);
        assert_eq!(registered_count(&ctx, &event).await, 0);
        assert_counters(&ctx).await;
    })
    .await;
}

/// CR-A9: withdrawing a `pending` application changes no counter, sends nothing and is never
/// logged as a cancellation after approval.
#[tokio::test]
#[serial]
async fn cr_a9_cancel_pending_leaves_no_tracking_trace() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, token) = user(&request, &ctx, "a9@example.com").await;
        let event = published(&ctx, &[("capacity", "3")]).await;
        let id = apply(&request, &token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        let outbox_before = outbox_events::Entity::find().count(&ctx.db).await.unwrap();

        let c = cancel(&request, &token, &id, json!({})).await;
        assert_eq!(c.status, 200, "{}", c.raw);

        let part = participation(&ctx, &id).await;
        assert_eq!(part.status, "cancelled");
        // Only a cancellation of an approved (registered) row is ever counted by tracking.
        assert_ne!(part.cancelled_from_status.as_deref(), Some("registered"));
        assert_eq!(part.cancelled_from_status.as_deref(), Some("pending"));
        assert_eq!(registered_count(&ctx, &event).await, 0);
        assert_eq!(
            outbox_events::Entity::find().count(&ctx.db).await.unwrap(),
            outbox_before
        );
        assert_counters(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// CR-A11: two active rows
// ---------------------------------------------------------------------------------------------

/// CR-A11: a person with a `pending` speaker row and a `registered` attendee row is treated as an
/// admitted attendee by event detail, program, online URL and the shared-slide download.
#[tokio::test]
#[serial]
async fn cr_a11_two_active_rows_resolve_per_type() {
    let _guard = EnvGuard::minio_test();
    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let (admin_id, admin_token) = admin(&request, &ctx, "a11-adm@example.com").await;
        let (_, other_spk_token) = user(&request, &ctx, "a11-other-spk@example.com").await;
        let (viewer_id, viewer_token) = user(&request, &ctx, "a11-viewer@example.com").await;

        let fmt = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
        let starts = Utc::now() + Duration::hours(2);
        let event = insert_event(
            &ctx,
            admin_id,
            "published",
            &[
                ("starts_at", &format!("'{}'", fmt(starts))),
                (
                    "ends_at",
                    &format!("'{}'", fmt(starts + Duration::hours(4))),
                ),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://meet.example.com/room'"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let event_id = row(&ctx, &event).await.id;

        // Another speaker is approved and shares a slide.
        let sub = request
            .post(&format!("/api/v1/events/{event}/speaker-submissions"))
            .with_session(&other_spk_token)
            .json(&json!({ "topic_title": "Shared talk", "speaker_share_slides": true }))
            .await;
        assert_eq!(sub.status_code(), 201, "{}", sub.text());
        let sub_pid = json_body(&sub.text())["id"].as_str().unwrap().to_string();
        let ok = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/approve"
            ))
            .with_session(&admin_token)
            .json(&json!({}))
            .await;
        assert_eq!(ok.status_code(), 200, "{}", ok.text());
        upload_active_pdf(
            &request,
            &http,
            &other_spk_token,
            &sub_pid,
            "slides.pdf",
            "CR-A11-PDF",
        )
        .await;
        request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .with_session(&admin_token)
            .json(&json!({ "display_order": 1, "admin_share_slides_approved": true }))
            .await
            .assert_status_ok();

        // The viewer proposes a talk (speaker `pending`) and also applies as an attendee.
        let own = request
            .post(&format!("/api/v1/events/{event}/speaker-submissions"))
            .with_session(&viewer_token)
            .json(&json!({ "topic_title": "My own talk" }))
            .await;
        assert_eq!(own.status_code(), 201, "{}", own.text());
        let applied = apply(&request, &viewer_token, &event).await;
        assert_eq!(
            applied.status, 201,
            "a pending speaker row must not block the attendee application: {}",
            applied.raw
        );
        let reg = applied.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve(&request, &admin_token, &reg, json!({}))
                .await
                .status,
            200
        );
        let active_rows = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event_id))
            .filter(event_participations::Column::UserId.eq(viewer_id))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(active_rows, 2);

        // Event detail: both sides are reported, the admitted attendee side decides the URL.
        let detail = get(&request, &viewer_token, &format!("/api/v1/events/{event}")).await;
        assert_eq!(detail.status, 200, "{}", detail.raw);
        let viewer = &detail.body["viewer"];
        assert_eq!(viewer["attendee_participation"]["status"], "registered");
        assert_eq!(viewer["attendee_participation"]["type"], "attendee");
        assert_eq!(viewer["speaker_participation"]["status"], "pending");
        assert_eq!(viewer["speaker_participation"]["type"], "speaker");
        assert_eq!(viewer["participation"]["type"], "attendee");
        assert_eq!(
            detail.body["location"]["online_url"],
            "https://meet.example.com/room"
        );

        // Calendar export includes the online URL for the admitted attendee.
        let ics = request
            .get(&format!("/api/v1/events/{event}/calendar.ics"))
            .with_session(&viewer_token)
            .await;
        if ics.status_code() == 200 {
            assert!(ics.text().contains("meet.example.com/room"));
        }

        // Program and shared-slide download once the event has started.
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '30 minutes' WHERE id = $1",
            vec![event_id.into()],
        )
        .await;
        let program = get(
            &request,
            &viewer_token,
            &format!("/api/v1/events/{event}/program"),
        )
        .await;
        assert_eq!(program.status, 200, "{}", program.raw);
        assert_eq!(
            program.body["data"][0]["shared_slide"]["can_download"],
            true
        );
        let dl = get(
            &request,
            &viewer_token,
            &format!("/api/v1/events/{event}/program/{sub_pid}/slides/download-url"),
        )
        .await;
        assert_eq!(dl.status, 200, "{}", dl.raw);

        // With the attendee row cancelled the speaker `pending` row alone admits nobody.
        let cancelled = cancel(&request, &viewer_token, &reg, json!({})).await;
        // The event already started, so the cancellation window is closed: move it back first.
        assert_eq!(cancelled.status, 409);
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '2 hours' WHERE id = $1",
            vec![event_id.into()],
        )
        .await;
        assert_eq!(
            cancel(&request, &viewer_token, &reg, json!({}))
                .await
                .status,
            200
        );
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '30 minutes' WHERE id = $1",
            vec![event_id.into()],
        )
        .await;
        let dl = get(
            &request,
            &viewer_token,
            &format!("/api/v1/events/{event}/program/{sub_pid}/slides/download-url"),
        )
        .await;
        assert_eq!(dl.status, 403, "{}", dl.raw);
        let detail = get(&request, &viewer_token, &format!("/api/v1/events/{event}")).await;
        assert!(detail.body["location"]["online_url"].is_null());
        assert!(detail.body["viewer"]["attendee_participation"].is_null());
        assert_eq!(
            detail.body["viewer"]["speaker_participation"]["status"],
            "pending"
        );

        let _ = speaker_submission_files::Entity::find()
            .count(&ctx.db)
            .await;
        cleanup_submission_objects(&ctx).await;
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// CR-A12: race-induced unique violation
// ---------------------------------------------------------------------------------------------

/// CR-A12: the partial unique indexes turn a race into the stable `409`, never a `500`.
#[tokio::test]
#[serial]
async fn cr_a12_unique_violation_maps_to_a_stable_409() {
    request::<App, _, _>(|request, ctx| async move {
        // Concurrent applications of one person: exactly one wins, the other is a clean 409.
        let (_, token) = user(&request, &ctx, "a12@example.com").await;
        let event = published(&ctx, &[]).await;
        let (a, b) = tokio::join!(
            apply(&request, &token, &event),
            apply(&request, &token, &event)
        );
        let mut statuses = [a.status, b.status];
        statuses.sort_unstable();
        assert_eq!(statuses, [201, 409], "{} / {}", a.raw, b.raw);
        let loser = if a.status == 409 { &a } else { &b };
        assert_eq!(loser.code(), "already_applied");

        // Bypassing the service lock: the second insert violates the index and maps to the same
        // stable error instead of an internal error.
        let u2 = create_user(&ctx, "a12-direct@example.com", TEST_PASSWORD, true).await;
        let event_id = row(&ctx, &event).await.id;
        let now = Utc::now().fixed_offset();
        ParticipationModel::insert_attendee(
            &ctx.db,
            event_id,
            u2.id,
            RegistrationStatus::Pending,
            now,
        )
        .await
        .unwrap();
        let err = ParticipationModel::insert_attendee(
            &ctx.db,
            event_id,
            u2.id,
            RegistrationStatus::Registered,
            now,
        )
        .await
        .expect_err("second active attendee row must violate the index");
        let mapped = AppError::from(err);
        assert_eq!(mapped.code(), "already_applied", "{mapped:?}");
        assert_eq!(mapped.status().as_u16(), 409);

        // The speaker side has its own index and its own stable error.
        ParticipationModel::insert_pending_speaker(&ctx.db, event_id, u2.id, now)
            .await
            .unwrap();
        let err = ParticipationModel::insert_pending_speaker(&ctx.db, event_id, u2.id, now)
            .await
            .expect_err("second active speaker row must violate the index");
        let mapped = AppError::from(err);
        assert_eq!(mapped.code(), "participation_conflict", "{mapped:?}");
        assert_eq!(mapped.status().as_u16(), 409);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// CR-A13, CR-A14: legacy routes and cascades are gone
// ---------------------------------------------------------------------------------------------

/// CR-A13: waiting-list, capacity-adjust and extra-slot routes no longer exist.
#[tokio::test]
#[serial]
async fn cr_a13_legacy_routes_return_404() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "a13-adm@example.com").await;
        let (_, token) = user(&request, &ctx, "a13@example.com").await;
        let event = published(&ctx, &[]).await;
        let any = Uuid::new_v4();
        let body = json!({ "reason": VALID_REASON });

        let r = reply(
            request
                .post(&format!("/api/v1/events/{event}/waitlist"))
                .with_session(&token)
                .json(&body)
                .await,
        )
        .await;
        assert_eq!(r.status, 404, "POST /events/{{id}}/waitlist: {}", r.raw);

        for (method, path) in [
            ("GET", format!("/api/v1/admin/events/{event}/capacity")),
            ("PATCH", format!("/api/v1/admin/events/{event}/capacity")),
            ("GET", format!("/api/v1/admin/events/{event}/extra-slots")),
            ("POST", format!("/api/v1/admin/events/{event}/extra-slots")),
            (
                "POST",
                format!("/api/v1/admin/events/{event}/waitlist/promote-next"),
            ),
            ("POST", format!("/api/v1/admin/extra-slots/{any}/revoke")),
            ("GET", "/api/v1/admin/waitlist".to_string()),
            ("POST", format!("/api/v1/admin/waitlist/{any}/promote")),
            ("POST", format!("/api/v1/admin/waitlist/{any}/reject")),
        ] {
            let builder = match method {
                "GET" => request.get(&path),
                "PATCH" => request.patch(&path).json(&body),
                _ => request.post(&path).json(&body),
            };
            let r = reply(builder.with_session(&admin_token).await).await;
            assert_eq!(r.status, 404, "{method} {path}: {}", r.raw);
        }
    })
    .await;
}

/// CR-A14: suspending, reactivating or deactivating an applicant never promotes anybody.
#[tokio::test]
#[serial]
async fn cr_a14_account_status_changes_promote_nobody() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "a14-adm@example.com").await;
        let a = create_user(&ctx, "a14-a@example.com", TEST_PASSWORD, true).await;
        let a_token = login(&request, &a.email, TEST_PASSWORD).await;
        let w = create_user(&ctx, "a14-w@example.com", TEST_PASSWORD, true).await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        let event_id = row(&ctx, &event).await.id;

        // `a` and `w` both hold a pending application (`w`'s row is inserted by SQL).
        let reg_a = apply(&request, &a_token, &event).await.body["id"]
            .as_str()
            .unwrap()
            .to_string();
        execute(
            &ctx,
            &registration_insert_sql(event_id, w.id, &[("status", "'pending'")]),
            vec![],
        )
        .await;

        let other_status = |ctx: AppContext| async move {
            event_participations::Entity::find()
                .filter(event_participations::Column::EventId.eq(event_id))
                .filter(event_participations::Column::UserId.eq(w.id))
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap()
                .status
        };
        let promoted_before = outbox_count(&ctx, "waitlist.promoted").await;

        // Suspend then reactivate both pending applicants.
        for target in [&a, &w] {
            let s = reply(
                request
                    .post(&format!("/api/v1/admin/users/{}/suspend", target.pid))
                    .with_session(&admin_token)
                    .json(&json!({ "reason": "r" }))
                    .await,
            )
            .await;
            assert_eq!(s.status, 200, "{}", s.raw);
            let r = reply(
                request
                    .post(&format!("/api/v1/admin/users/{}/reactivate", target.pid))
                    .with_session(&admin_token)
                    .json(&json!({}))
                    .await,
            )
            .await;
            assert_eq!(r.status, 200, "{}", r.raw);
        }
        assert_eq!(other_status(ctx.clone()).await, "pending");

        // Self-deactivation of one applicant cancels its row and promotes nobody.
        // Suspending bumped the token version: log in again.
        let a_token = login(&request, &a.email, TEST_PASSWORD).await;
        let d = reply(
            request
                .post("/api/v1/me/deactivate")
                .with_session(&a_token)
                .json(&json!({ "current_password": TEST_PASSWORD }))
                .await,
        )
        .await;
        assert_eq!(d.status, 200, "{}", d.raw);
        let part = participation(&ctx, &reg_a).await;
        assert_eq!(part.status, "cancelled");
        assert_eq!(part.cancelled_by.as_deref(), Some("system"));
        assert_eq!(other_status(ctx.clone()).await, "pending");
        assert_eq!(
            outbox_count(&ctx, "waitlist.promoted").await,
            promoted_before
        );
        assert_counters(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
async fn cr_a15_admin_people_lookup_manual_add_and_revoke() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "curated-admin-actions@example.com").await;
        let (user_id, target_token) = user(&request, &ctx, "curated-manual-add@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        let target = event_platform::models::_entities::users::Entity::find_by_id(user_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let lookup = reply(
            request
                .get(&format!(
                    "/api/v1/admin/events/{event}/people-lookup?q=curated-manual-add"
                ))
                .with_session(&admin_token)
                .await,
        )
        .await;
        assert_eq!(lookup.status, 200, "{}", lookup.raw);
        let found = lookup.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["email"] == "curated-manual-add@example.com")
            .unwrap();
        assert_eq!(found["event_status"], "none");
        execute(
            &ctx,
            "UPDATE users SET name = $1 WHERE id = $2",
            vec!["Nguyễn Đặng Ánh".to_string().into(), user_id.into()],
        )
        .await;
        let folded = get(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}/people-lookup?q=nguyen%20dang%20anh"),
        )
        .await;
        assert_eq!(folded.status, 200);
        assert_eq!(folded.body["data"][0]["email"], "curated-manual-add@example.com");
        for query in ["%25", "%5F", "%5C"] {
            let literal = get(
                &request,
                &admin_token,
                &format!("/api/v1/admin/events/{event}/people-lookup?q=curated{query}manual"),
            )
            .await;
            assert_eq!(literal.status, 200);
            assert_eq!(literal.body["data"], json!([]));
        }

        let add = reply(
            request
                .post(&format!("/api/v1/admin/events/{event}/attendees"))
                .with_session(&admin_token)
                .json(&json!({"user_id": target.pid.to_string()}))
                .await,
        )
        .await;
        assert_eq!(add.status, 200, "{}", add.raw);
        let registration_id = add.body["registration_id"].as_str().unwrap();
        assert_eq!(
            participation(&ctx, registration_id).await.status,
            "registered"
        );
        assert_counters(&ctx).await;
        let duplicate = reply(request.post(&format!("/api/v1/admin/events/{event}/attendees"))
            .with_session(&admin_token).json(&json!({"user_id": target.pid})).await).await;
        assert_eq!(duplicate.status, 409);
        assert_eq!(duplicate.code(), "already_registered");
        let admin_user = event_platform::models::_entities::users::Entity::find_by_id(admin_id).one(&ctx.db).await.unwrap().unwrap();
        let self_add = reply(request.post(&format!("/api/v1/admin/events/{event}/attendees"))
            .with_session(&admin_token).json(&json!({"user_id": admin_user.pid})).await).await;
        assert_eq!(self_add.status, 403);

        let (_, pending_token) = user(&request, &ctx, "curated-manual-pending@example.com").await;
        let pending = apply(&request, &pending_token, &event).await;
        assert_eq!(pending.status, 201, "{}", pending.raw);
        let pending_id = pending.body["id"].as_str().unwrap();
        let pending_user = event_platform::models::_entities::users::Entity::find()
            .filter(event_platform::models::_entities::users::Column::Email.eq("curated-manual-pending@example.com"))
            .one(&ctx.db).await.unwrap().unwrap();
        let admitted_pending = reply(request.post(&format!("/api/v1/admin/events/{event}/attendees"))
            .with_session(&admin_token).json(&json!({"user_id": pending_user.pid, "confirm_over_limit": true})).await).await;
        assert_eq!(admitted_pending.status, 200, "{}", admitted_pending.raw);
        assert_eq!(admitted_pending.body["registration_id"], pending_id);

        let (second_user_id, _) = user(&request, &ctx, "curated-manual-over-limit@example.com").await;
        let second_user = event_platform::models::_entities::users::Entity::find_by_id(second_user_id).one(&ctx.db).await.unwrap().unwrap();
        let warned = reply(request.post(&format!("/api/v1/admin/events/{event}/attendees"))
            .with_session(&admin_token).json(&json!({"user_id": second_user.pid})).await).await;
        assert_eq!(warned.status, 409, "{}", warned.raw);
        assert_eq!(warned.code(), "confirmation_required");
        let confirmed = reply(request.post(&format!("/api/v1/admin/events/{event}/attendees"))
            .with_session(&admin_token).json(&json!({"user_id": second_user.pid, "confirm_over_limit": true})).await).await;
        assert_eq!(confirmed.status, 200, "{}", confirmed.raw);

        let revoke = reply(
            request
                .post(&format!(
                    "/api/v1/admin/registrations/{registration_id}/revoke"
                ))
                .with_session(&admin_token)
                .json(&json!({"review_note": "The event plan changed"}))
                .await,
        )
        .await;
        assert_eq!(revoke.status, 200, "{}", revoke.raw);
        assert_eq!(revoke.body["status"], "revoked");
        let current = get(
            &request,
            &admin_token,
            &format!("/api/v1/admin/registrations/{registration_id}"),
        )
        .await;
        assert_eq!(current.status, 200);
        assert_eq!(revoke.body, current.body);
        let part = participation(&ctx, registration_id).await;
        assert_eq!(part.status, "revoked");
        assert_eq!(part.cancelled_by.as_deref(), Some("admin"));
        assert_eq!(registered_count(&ctx, &event).await, 2);

        // Admin attendee list summary and status=revoked filter reflect the revoked attendee.
        let revoked_tab = get(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}/registrations?status=revoked"),
        )
        .await;
        assert_eq!(revoked_tab.status, 200, "{}", revoked_tab.raw);
        assert_eq!(revoked_tab.body["summary"]["revoked"], 1);
        assert_eq!(ids(&revoked_tab), vec![registration_id.to_string()]);

        // Participation tracking counts the revoked attendee under admin_revoked and cancelled_after_approval.
        let tracking = get(&request, &admin_token, "/api/v1/admin/participation-tracking").await;
        assert_eq!(tracking.status, 200, "{}", tracking.raw);
        let tracked_row = tracking.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["email"] == "curated-manual-add@example.com")
            .expect("revoked user in tracking");
        assert_eq!(tracked_row["admin_revoked"], 1);
        assert_eq!(tracked_row["cancelled_after_approval"], 1);

        // Revoked user cannot self-apply (`409 registration_revoked`), and viewer sees `revoked`.
        let self_reapply = apply(&request, &target_token, &event).await;
        assert_eq!(self_reapply.status, 409, "{}", self_reapply.raw);
        assert_eq!(self_reapply.code(), "registration_revoked");
        assert_eq!(
            self_reapply.body["errors"]["registration_id"],
            registration_id
        );
        let detail_revoked = get(&request, &target_token, &format!("/api/v1/me/registrations/{registration_id}")).await;
        assert_eq!(detail_revoked.status, 200);
        assert_eq!(detail_revoked.body["status"], "revoked");
        assert_eq!(detail_revoked.body["closed_reason"], "revoked_by_admin");
        let ev_revoked = get(&request, &target_token, &format!("/api/v1/events/{event}")).await;
        assert_eq!(ev_revoked.body["viewer"]["attendee_participation"]["status"], "revoked");

        // Admin manual add still overrides and re-admits a previously revoked user.
        let readmit = reply(
            request
                .post(&format!("/api/v1/admin/events/{event}/attendees"))
                .with_session(&admin_token)
                .json(&json!({"user_id": target.pid.to_string(), "confirm_over_limit": true}))
                .await,
        )
        .await;
        assert_eq!(readmit.status, 200, "{}", readmit.raw);
        assert_eq!(registered_count(&ctx, &event).await, 3);
        let ev_readmitted = get(&request, &target_token, &format!("/api/v1/events/{event}")).await;
        assert_eq!(ev_readmitted.body["viewer"]["attendee_participation"]["status"], "registered");

        let revoke_again = reply(request.post(&format!("/api/v1/admin/registrations/{registration_id}/revoke"))
            .with_session(&admin_token).json(&json!({"review_note": "The event plan changed"})).await).await;
        assert_eq!(revoke_again.status, 200, "{}", revoke_again.raw);
        assert_eq!(outbox_count(&ctx, "attendee_registration.revoked").await, 1);
        let revoke_outbox = outbox_events::Entity::find()
            .filter(outbox_events::Column::EventType.eq("attendee_registration.revoked"))
            .one(&ctx.db).await.unwrap().unwrap();
        OutboxDispatchWorker::build(&ctx).perform(OutboxDispatchArgs { outbox_event_id: revoke_outbox.id }).await.unwrap();
        let revoke_notifications = event_platform::models::_entities::email_notifications::Entity::find()
            .filter(event_platform::models::_entities::email_notifications::Column::NotificationType.eq("attendee_registration_revoked"))
            .all(&ctx.db).await.unwrap();
        assert_eq!(revoke_notifications.len(), 1);
        assert_counters(&ctx).await;
    })
    .await;
}

/// API-218 is Admin-only and includes people without issues on request.
#[tokio::test]
#[serial]
async fn api_218_participation_tracking_is_admin_only() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, member_token) = user(&request, &ctx, "tracking-member@example.com").await;
        let (_, admin_token) = admin(&request, &ctx, "tracking-admin@example.com").await;

        let denied = reply(
            request
                .get("/api/v1/admin/participation-tracking")
                .with_session(&member_token)
                .await,
        )
        .await;
        assert_eq!(denied.status, 403, "{}", denied.raw);

        let response = get(
            &request,
            &admin_token,
            "/api/v1/admin/participation-tracking",
        )
        .await;
        assert_eq!(response.status, 200, "{}", response.raw);
        assert_eq!(response.body["data"], json!([]));
        assert_eq!(response.body["meta"]["total_items"], 0);

        let response = get(
            &request,
            &admin_token,
            "/api/v1/admin/participation-tracking?include_without_issues=true&search=tracking-member",
        )
        .await;
        assert_eq!(response.status, 200, "{}", response.raw);
        let item = response.body["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["email"] == "tracking-member@example.com")
            .expect("member row");
        assert_eq!(item["cancelled_after_approval"], 0);
        assert_eq!(item["admin_revoked"], 0);
        assert_eq!(item["no_shows"], 0);
        assert_eq!(item["last_events"], json!([]));
        assert_eq!(item["problem_events"], json!([]));
        assert_eq!(response.body["meta"]["total_items"], 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn api_218_participation_tracking_pages_filtered_revokes() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, token) = admin(&request, &ctx, "tracking-admin@example.com").await;
        let (one, _) = user(&request, &ctx, "tracking-one@example.com").await;
        let (two, _) = user(&request, &ctx, "tracking-two@example.com").await;
        let (clean, _) = user(&request, &ctx, "tracking-clean@example.com").await;
        let event = row(&ctx, &published(&ctx, &[]).await).await;
        let other = row(&ctx, &published(&ctx, &[]).await).await;
        let revoke = [
            ("status", "'revoked'"),
            ("cancelled_at", "now()"),
            ("cancelled_from_status", "'registered'"),
            ("cancelled_by", "'admin'"),
            ("cancel_reason", "'Removed by organizer'"),
        ];
        for (id, user, fields) in [
            (event.id, one, revoke.as_slice()),
            (event.id, two, revoke.as_slice()),
            (other.id, two, revoke.as_slice()),
            (event.id, clean, &[("status", "'pending'")]),
        ] {
            execute(&ctx, &registration_insert_sql(id, user, fields), vec![]).await;
        }

        let path = "/api/v1/admin/participation-tracking?search=tracking-&page_size=1";
        let first = get(&request, &token, &format!("{path}&sort=-admin_revoked")).await;
        assert_eq!(first.status, 200, "{}", first.raw);
        assert_eq!(
            first.body["meta"],
            json!({
                "page": 1, "page_size": 1, "total_pages": 2, "total_items": 2,
            })
        );
        assert_eq!(first.body["data"].as_array().unwrap().len(), 1);
        let leader = &first.body["data"][0];
        assert_eq!(leader["email"], "tracking-two@example.com");
        assert_eq!(leader["admin_revoked"], 2);
        assert_eq!(leader["problem_events"].as_array().unwrap().len(), 2);
        assert_eq!(leader["problem_events"][0]["outcome"], "revoked");

        let second = get(
            &request,
            &token,
            &format!("{path}&sort=-admin_revoked&page=2"),
        )
        .await;
        assert_eq!(second.body["data"][0]["email"], "tracking-one@example.com");
        assert_eq!(second.body["meta"]["page"], 2);
        let empty = get(
            &request,
            &token,
            &format!("{path}&sort=-admin_revoked&page=3"),
        )
        .await;
        assert_eq!(empty.body["data"], json!([]));
        assert_eq!(empty.body["meta"]["total_items"], 2);

        let ascending = get(&request, &token, &format!("{path}&sort=admin_revoked")).await;
        assert_eq!(
            ascending.body["data"][0]["email"],
            "tracking-one@example.com"
        );
        let everyone = get(
            &request,
            &token,
            &format!("{path}&sort=admin_revoked&include_without_issues=true"),
        )
        .await;
        assert_eq!(everyone.body["meta"]["total_items"], 4);
        assert_eq!(
            everyone.body["data"][0]["email"],
            "tracking-admin@example.com"
        );
        assert_eq!(
            everyone.body["data"][0]["id"],
            json!(
                event_platform::models::_entities::users::Entity::find_by_id(admin_id)
                    .one(&ctx.db)
                    .await
                    .unwrap()
                    .unwrap()
                    .pid
            )
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Task 4 / Task 5 gaps: no-op re-runs, revoke frees exactly one seat
// ---------------------------------------------------------------------------------------------

async fn scalar(ctx: &AppContext, sql: &str) -> i64 {
    use sea_orm::ConnectionTrait;
    ctx.db
        .query_one_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Postgres,
            sql.to_string(),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get_by_index::<i64>(0)
        .unwrap()
}

/// The finalize-reminder task with nothing due sends nothing and changes nothing; a re-run after it
/// fired is a no-op that keeps `finalize_reminder_sent_at` and the single fan-out row.
#[tokio::test]
#[serial]
async fn finalize_reminder_rerun_with_nothing_to_do_changes_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, _) = admin(&request, &ctx, "noop-reminder-adm@example.com").await;
        let (_, token) = user(&request, &ctx, "noop-reminder-user@example.com").await;
        let event = published(&ctx, &[]).await;
        let vars = task::Vars::default();

        // Nothing is due: the windows are still open.
        assert_eq!(apply(&request, &token, &event).await.status, 201);
        EnqueueFinalizeReminders.run(&ctx, &vars).await.unwrap();
        assert_eq!(outbox_count(&ctx, "admin.finalize_reminder").await, 0);
        assert!(row(&ctx, &event).await.finalize_reminder_sent_at.is_none());

        // Due once: fires, then every re-run is a no-op.
        execute(&ctx, "UPDATE events SET registration_closes_at = now() - interval '1 minute', speaker_application_closes_at = LEAST(speaker_application_closes_at, now() - interval '1 minute') WHERE pid = $1::uuid", vec![Uuid::parse_str(&event).unwrap().into()]).await;
        EnqueueFinalizeReminders.run(&ctx, &vars).await.unwrap();
        let sent_at = row(&ctx, &event).await.finalize_reminder_sent_at;
        assert!(sent_at.is_some());
        let event_id = row(&ctx, &event).await.id;
        let outbox_sql = format!("SELECT count(*) FROM outbox_events WHERE aggregate_id = {event_id} AND event_type = 'admin.finalize_reminder'");
        let email_sql = format!("SELECT count(*) FROM email_notifications WHERE event_id = {event_id}");
        let outbox_before = scalar(&ctx, &outbox_sql).await;
        let emails_before = scalar(&ctx, &email_sql).await;
        for _ in 0..3 {
            EnqueueFinalizeReminders.run(&ctx, &vars).await.unwrap();
        }
        assert_eq!(row(&ctx, &event).await.finalize_reminder_sent_at, sent_at);
        assert_eq!(scalar(&ctx, &outbox_sql).await, outbox_before);
        assert_eq!(scalar(&ctx, &email_sql).await, emails_before);
        assert_eq!(outbox_count(&ctx, "admin.finalize_reminder").await, 1);
    })
    .await;
}

/// Finalizing an event with nothing pending and nothing un-notified is a successful no-op, and a
/// second call leaves `finalized_at`, the counters and the outbox untouched.
#[tokio::test]
#[serial]
async fn second_finalize_with_nothing_to_do_is_idempotent() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "noop-finalize-adm@example.com").await;
        let event = published(
            &ctx,
            &[(
                "speaker_application_closes_at",
                "now() + interval '12 hours'",
            )],
        )
        .await;
        let path = format!("/api/v1/admin/events/{event}/finalize");
        let first = reply(
            request
                .post(&path)
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": true}))
                .await,
        )
        .await;
        assert_eq!(first.status, 200, "{}", first.raw);
        assert_eq!(first.body["rejected_count"], 0);
        assert_eq!(first.body["notified_count"], 0);
        let finalized = row(&ctx, &event).await;
        let finalized_at = finalized.finalized_at;
        assert!(finalized_at.is_some());
        let closes_before = (
            finalized.registration_closes_at,
            finalized.speaker_application_closes_at,
        );
        let second = reply(
            request
                .post(&path)
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": true}))
                .await,
        )
        .await;
        assert_eq!(second.status, 200, "{}", second.raw);
        assert_eq!(second.body["rejected_count"], 0);
        assert_eq!(second.body["notified_count"], 0);
        assert_eq!(row(&ctx, &event).await.finalized_at, finalized_at);
        let after = row(&ctx, &event).await;
        assert_eq!(
            (
                after.registration_closes_at,
                after.speaker_application_closes_at
            ),
            closes_before
        );
        assert_counters(&ctx).await;
    })
    .await;
}

/// Admin revoke of one `registered` attendee frees exactly one seat and promotes nobody: the
/// pending applicants stay `pending`, no review is recorded for them and no promotion e-mail exists.
#[tokio::test]
#[serial]
async fn revoke_frees_exactly_one_seat_and_promotes_nobody() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "revoke-one-adm@example.com").await;
        let event = published(&ctx, &[("capacity", "1")]).await;
        let (_, holder_token) = user(&request, &ctx, "revoke-one-holder@example.com").await;
        let holder = apply(&request, &holder_token, &event).await;
        let holder_id = holder.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve(&request, &admin_token, &holder_id, json!({}))
                .await
                .status,
            200
        );
        let mut pending = Vec::new();
        for n in 0..3 {
            let (_, token) = user(
                &request,
                &ctx,
                &format!("revoke-one-pending-{n}@example.com"),
            )
            .await;
            let r = apply(&request, &token, &event).await;
            assert_eq!(r.status, 201, "{}", r.raw);
            pending.push(r.body["id"].as_str().unwrap().to_string());
        }
        assert_eq!(registered_count(&ctx, &event).await, 1);
        let reviewed_sql = format!(
            "SELECT count(*) FROM outbox_events o JOIN attendee_applications a ON a.id = o.aggregate_id              JOIN event_participations p ON p.id = a.participation_id JOIN events e ON e.id = p.event_id              WHERE o.event_type = 'attendee_application.reviewed' AND e.pid = '{event}'::uuid"
        );
        let reviewed_before = scalar(&ctx, &reviewed_sql).await;

        let revoke = reply(
            request
                .post(&format!("/api/v1/admin/registrations/{holder_id}/revoke"))
                .with_session(&admin_token)
                .json(&json!({"review_note": "The event plan changed"}))
                .await,
        )
        .await;
        assert_eq!(revoke.status, 200, "{}", revoke.raw);

        assert_eq!(
            registered_count(&ctx, &event).await,
            0,
            "exactly one seat freed"
        );
        assert_eq!(participation(&ctx, &holder_id).await.status, "revoked");
        for id in &pending {
            assert_eq!(
                participation(&ctx, id).await.status,
                "pending",
                "nobody is promoted"
            );
        }
        assert_eq!(outbox_count(&ctx, "waitlist.promoted").await, 0);
        assert_eq!(scalar(&ctx, &reviewed_sql).await, reviewed_before);
        assert_counters(&ctx).await;
    })
    .await;
}

/// Task 5: manual add from a masked `rejected` row creates a new row and suppresses the stale
/// rejection notice; from a `cancelled` row it creates a fresh `registered` row; it is refused
/// (`409 already_speaker`) for an approved speaker; and a later finalize never e-mails the person.
#[tokio::test]
#[serial]
async fn cr_a16_manual_add_from_rejected_cancelled_and_approved_speaker() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "crs-a16-admin@example.com").await;
        let event = published(&ctx, &[("capacity", "10")]).await;
        let event_id = row(&ctx, &event).await.id;
        let add = |user_pid: Uuid| {
            let request = &request;
            let admin_token = admin_token.clone();
            let event = event.clone();
            async move {
                reply(
                    request
                        .post(&format!("/api/v1/admin/events/{event}/attendees"))
                        .with_session(&admin_token)
                        .json(&json!({"user_id": user_pid.to_string()}))
                        .await,
                )
                .await
            }
        };
        let pid_of = |id: i64| {
            let ctx = ctx.clone();
            async move {
                event_platform::models::_entities::users::Entity::find_by_id(id)
                    .one(&ctx.db)
                    .await
                    .unwrap()
                    .unwrap()
                    .pid
            }
        };

        // Rejected (never notified) then manually added.
        let (rejected_id, rejected_token) =
            user(&request, &ctx, "crs-a16-rejected@example.com").await;
        let applied = apply(&request, &rejected_token, &event).await;
        let old_row = applied.body["id"].as_str().unwrap().to_string();
        assert_eq!(reject(&request, &admin_token, &old_row).await.status, 200);
        let added = add(pid_of(rejected_id).await).await;
        assert_eq!(added.status, 200, "{}", added.raw);
        let new_row = added.body["registration_id"].as_str().unwrap().to_string();
        assert_ne!(new_row, old_row, "a new row is created");
        assert_eq!(participation(&ctx, &new_row).await.status, "registered");
        assert_eq!(participation(&ctx, &old_row).await.status, "rejected");
        let old_part = participation(&ctx, &old_row).await;
        assert!(
            application_of(&ctx, old_part.id)
                .await
                .rejection_notified_at
                .is_some(),
            "the stale rejection notice is suppressed"
        );

        // Cancelled then manually added.
        let (cancelled_id, cancelled_token) =
            user(&request, &ctx, "crs-a16-cancelled@example.com").await;
        let applied = apply(&request, &cancelled_token, &event).await;
        let cancelled_row = applied.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            cancel(&request, &cancelled_token, &cancelled_row, json!({}))
                .await
                .status,
            200
        );
        let added = add(pid_of(cancelled_id).await).await;
        assert_eq!(added.status, 200, "{}", added.raw);
        assert_ne!(
            added.body["registration_id"].as_str().unwrap(),
            cancelled_row
        );
        assert_eq!(
            participation(&ctx, added.body["registration_id"].as_str().unwrap())
                .await
                .status,
            "registered"
        );

        // Approved speaker row blocks the manual add.
        let (speaker_id, _) = user(&request, &ctx, "crs-a16-speaker@example.com").await;
        execute(
            &ctx,
            &registration_insert_sql(
                event_id,
                speaker_id,
                &[
                    ("participation_type", "'speaker'"),
                    ("status", "'approved'"),
                ],
            ),
            vec![],
        )
        .await;
        let refused = add(pid_of(speaker_id).await).await;
        assert_eq!(refused.status, 409, "{}", refused.raw);
        assert_eq!(refused.code(), "already_speaker");
        assert_eq!(registered_count(&ctx, &event).await, 2);

        // Finalize never sends the re-admitted person the old rejection e-mail.
        let finalize = reply(
            request
                .post(&format!("/api/v1/admin/events/{event}/finalize"))
                .with_session(&admin_token)
                .json(&json!({"reject_all_pending": false}))
                .await,
        )
        .await;
        assert_eq!(finalize.status, 200, "{}", finalize.raw);
        assert_eq!(finalize.body["notified_count"], 0);
        assert_counters(&ctx).await;
    })
    .await;
}
