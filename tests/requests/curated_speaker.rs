//! Curated registration, Task 6 (plan section 6): speaker independence and the atomic
//! speaker-to-attendee transfer. Scenarios `CR-S3..CR-S12` (`CR-S1` and `CR-S2` live in
//! `speaker_submissions.rs`).

use event_platform::{
    app::App,
    models::_entities::{event_participations, speaker_submissions},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    valid_event_body, TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const REASON: &str = "Attending to learn production Rust and observability.";
const PRIVATE_NOTE: &str = "SECRET-PRIVATE-NOTE for admins only";
const SPEAKER_EVENT: [(&str, &str); 2] = [
    ("speaker_applications_enabled", "true"),
    ("max_speakers", "5"),
];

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
    let body = if raw.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&raw).unwrap_or(Value::Null)
    };
    Reply {
        status: response.status_code().as_u16(),
        body,
        raw,
    }
}

async fn scalar(ctx: &AppContext, sql: &str) -> i64 {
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

async fn user(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, TestSession) {
    let u = create_user(ctx, email, TEST_PASSWORD, true).await;
    (u.id, login(request, email, TEST_PASSWORD).await)
}

async fn admin(request: &TestServer, ctx: &AppContext, email: &str) -> (i64, TestSession) {
    let u = create_admin(ctx, email).await;
    (u.id, login(request, email, TEST_PASSWORD).await)
}

async fn event_of(ctx: &AppContext, admin_id: i64, extra: &[(&str, &str)]) -> String {
    let mut all: Vec<(&str, &str)> = SPEAKER_EVENT.to_vec();
    all.extend_from_slice(extra);
    insert_event(ctx, admin_id, "published", &all).await
}

async fn apply(request: &TestServer, token: &TestSession, event: &str) -> Reply {
    reply(
        request
            .post(&format!("/api/v1/events/{event}/registrations"))
            .with_session(token)
            .json(&json!({ "reason": REASON }))
            .await,
    )
    .await
}

async fn submit(request: &TestServer, token: &TestSession, event: &str, body: Value) -> Reply {
    reply(
        request
            .post(&format!("/api/v1/events/{event}/speaker-submissions"))
            .with_session(token)
            .json(&body)
            .await,
    )
    .await
}

async fn post_admin(request: &TestServer, token: &TestSession, path: &str, body: Value) -> Reply {
    reply(request.post(path).with_session(token).json(&body).await).await
}

async fn approve_attendee(request: &TestServer, token: &TestSession, id: &str) -> Reply {
    post_admin(
        request,
        token,
        &format!("/api/v1/admin/registrations/{id}/approve"),
        json!({}),
    )
    .await
}

async fn approve_speaker(
    request: &TestServer,
    token: &TestSession,
    sub: &str,
    body: Value,
) -> Reply {
    post_admin(
        request,
        token,
        &format!("/api/v1/admin/speaker-submissions/{sub}/approve"),
        body,
    )
    .await
}

async fn ticket(request: &TestServer, token: &TestSession, participation: &str) -> Reply {
    reply(
        request
            .get(&format!("/api/v1/me/participations/{participation}/ticket"))
            .with_session(token)
            .await,
    )
    .await
}

async fn part(ctx: &AppContext, pid: &str) -> event_participations::Model {
    event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(Uuid::parse_str(pid).unwrap()))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("participation exists")
}

async fn registered_count(ctx: &AppContext, event: &str) -> i32 {
    row(ctx, event).await.registered_count
}

async fn approved_speakers(ctx: &AppContext, event: &str) -> i32 {
    row(ctx, event).await.approved_speaker_count
}

async fn tickets_of(ctx: &AppContext, user_id: i64, kind: &str) -> i64 {
    scalar(
        ctx,
        &format!(
            "SELECT count(*) FROM event_tickets t JOIN event_participations p ON p.id = t.participation_id \
             WHERE p.user_id = {user_id} AND p.participation_type = '{kind}'"
        ),
    )
    .await
}

/// CR-S3: the attendee window is closed (not open yet) while the speaker window is open; the
/// submit with `apply_as_attendee` is refused with `409` and creates nothing.
#[tokio::test]
#[serial]
async fn cr_s3_submit_with_attendee_flag_while_registration_is_closed_creates_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, _) = admin(&request, &ctx, "crs3-admin@example.com").await;
        let (user_id, token) = user(&request, &ctx, "crs3-user@example.com").await;
        let event = event_of(
            &ctx,
            admin_id,
            &[
                ("starts_at", "now() + interval '5 days'"),
                ("ends_at", "now() + interval '5 days 2 hours'"),
                ("registration_opens_at", "now() + interval '2 days'"),
            ],
        )
        .await;
        let refused = submit(
            &request,
            &token,
            &event,
            json!({"topic_title": "Closed window", "apply_as_attendee": true, "attendee_reason": REASON}),
        )
        .await;
        assert_eq!(refused.status, 409, "{}", refused.raw);
        assert_eq!(refused.code(), "event_not_open_for_registration");
        assert_eq!(
            scalar(
                &ctx,
                &format!("SELECT count(*) FROM event_participations WHERE user_id = {user_id}")
            )
            .await,
            0
        );
        assert_eq!(
            speaker_submissions::Entity::find()
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            0
        );
        // Without the flag the same proposal is accepted: only the attendee half was refused.
        let plain = submit(
            &request,
            &token,
            &event,
            json!({"topic_title": "Closed window"}),
        )
        .await;
        assert_eq!(plain.status, 201, "{}", plain.raw);
    })
    .await;
}

/// CR-S4: rejecting the speaker proposal leaves the attendee row untouched and creates no
/// fallback artifact; the reason is stored for the (separately tested) rejection e-mail.
#[tokio::test]
#[serial]
async fn cr_s4_reject_speaker_leaves_the_attendee_row_untouched() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs4-admin@example.com").await;
        let (user_id, token) = user(&request, &ctx, "crs4-user@example.com").await;
        let event = event_of(&ctx, admin_id, &[]).await;
        let sub = submit(
            &request,
            &token,
            &event,
            json!({"topic_title": "Will be rejected", "apply_as_attendee": true, "attendee_reason": REASON}),
        )
        .await;
        assert_eq!(sub.status, 201, "{}", sub.raw);
        let sub_id = sub.body["id"].as_str().unwrap();
        let attendee = scalar(
            &ctx,
            &format!("SELECT id FROM event_participations WHERE user_id = {user_id} AND participation_type = 'attendee'"),
        )
        .await;
        let fallback_sql =
            "SELECT count(*) FROM outbox_events WHERE event_type = 'speaker_fallback.unavailable'";
        let before = scalar(&ctx, fallback_sql).await;

        let rejected = post_admin(
            &request,
            &admin_token,
            &format!("/api/v1/admin/speaker-submissions/{sub_id}/reject"),
            json!({"review_note": "Topic overlaps another session"}),
        )
        .await;
        assert_eq!(rejected.status, 200, "{}", rejected.raw);
        let stored = speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::Pid.eq(Uuid::parse_str(sub_id).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            stored.review_note.as_deref(),
            Some("Topic overlaps another session")
        );
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*) FROM event_participations WHERE id = {attendee} AND status = 'pending'"
                )
            )
            .await,
            1,
            "the attendee application is untouched"
        );
        assert_eq!(scalar(&ctx, fallback_sql).await, before);
        assert_eq!(
            scalar(
                &ctx,
                "SELECT count(*) FROM outbox_events WHERE event_type = 'speaker_submission.reviewed'"
            )
            .await,
            1
        );
        assert_eq!(registered_count(&ctx, &event).await, 0);
    })
    .await;
}

/// CR-S5: approving a speaker whose attendee application is `pending` cancels it (system),
/// leaves the counters alone and issues exactly one speaker ticket.
#[tokio::test]
#[serial]
async fn cr_s5_approve_speaker_with_pending_attendee_cancels_it() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs5-admin@example.com").await;
        let (user_id, token) = user(&request, &ctx, "crs5-user@example.com").await;
        let event = event_of(&ctx, admin_id, &[]).await;
        let pending = apply(&request, &token, &event).await;
        let attendee_id = pending.body["id"].as_str().unwrap().to_string();
        let sub = submit(
            &request,
            &token,
            &event,
            json!({"topic_title": "Approve me"}),
        )
        .await;
        assert_eq!(sub.status, 201, "{}", sub.raw);
        let sub_id = sub.body["id"].as_str().unwrap();

        let approved = approve_speaker(&request, &admin_token, sub_id, json!({})).await;
        assert_eq!(approved.status, 200, "{}", approved.raw);
        let cancelled = part(&ctx, &attendee_id).await;
        assert_eq!(cancelled.status, "cancelled");
        assert_eq!(cancelled.cancelled_by.as_deref(), Some("system"));
        assert_eq!(cancelled.cancelled_from_status.as_deref(), Some("pending"));
        assert_eq!(registered_count(&ctx, &event).await, 0);
        assert_eq!(approved_speakers(&ctx, &event).await, 1);
        assert_eq!(tickets_of(&ctx, user_id, "speaker").await, 1);
        assert_eq!(tickets_of(&ctx, user_id, "attendee").await, 0);
        // Approving again changes nothing and still holds one ticket.
        assert_eq!(
            approve_speaker(&request, &admin_token, sub_id, json!({}))
                .await
                .status,
            200
        );
        assert_eq!(approved_speakers(&ctx, &event).await, 1);
        assert_eq!(tickets_of(&ctx, user_id, "speaker").await, 1);
    })
    .await;
}

/// CR-S6: approving a speaker whose attendee row is `registered` releases the seat exactly once,
/// the attendee QR becomes inadmissible and the speaker QR admissible.
#[tokio::test]
#[serial]
async fn cr_s6_approve_speaker_with_registered_attendee_releases_the_seat_once() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs6-admin@example.com").await;
        let (_, token) = user(&request, &ctx, "crs6-user@example.com").await;
        let event = event_of(&ctx, admin_id, &[("capacity", "2")]).await;
        let attendee = apply(&request, &token, &event).await;
        let attendee_id = attendee.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve_attendee(&request, &admin_token, &attendee_id)
                .await
                .status,
            200
        );
        assert_eq!(registered_count(&ctx, &event).await, 1);
        assert_eq!(
            ticket(&request, &token, &attendee_id).await.body["admission_status"],
            "eligible"
        );

        let sub = submit(&request, &token, &event, json!({"topic_title": "Transfer"})).await;
        assert_eq!(sub.status, 201, "{}", sub.raw);
        let sub_id = sub.body["id"].as_str().unwrap();
        let speaker_part = sub.body["participation_id"].as_str().unwrap().to_string();
        let approved = approve_speaker(&request, &admin_token, sub_id, json!({})).await;
        assert_eq!(approved.status, 200, "{}", approved.raw);

        assert_eq!(
            registered_count(&ctx, &event).await,
            0,
            "the seat is released"
        );
        assert_eq!(part(&ctx, &attendee_id).await.status, "cancelled");
        let old = ticket(&request, &token, &attendee_id).await;
        assert_eq!(old.body["admission_status"], "ineligible", "{}", old.raw);
        assert_eq!(old.body["blocked_reason"], "participation_ineligible");
        let new = ticket(&request, &token, &speaker_part).await;
        assert_eq!(new.body["admission_status"], "eligible", "{}", new.raw);

        // A repeat approval must not release a second seat.
        assert_eq!(
            approve_speaker(&request, &admin_token, sub_id, json!({}))
                .await
                .status,
            200
        );
        assert_eq!(registered_count(&ctx, &event).await, 0);
        assert!(
            event_platform::models::events::Model::registration_counter_mismatches(&ctx.db)
                .await
                .unwrap()
                .is_empty()
        );
    })
    .await;
}

/// CR-S7: approving a speaker whose attendee row is already checked in is refused with
/// `409 attendee_already_checked_in` and nothing changes.
#[tokio::test]
#[serial]
async fn cr_s7_approve_speaker_with_checked_in_attendee_is_409_and_changes_nothing() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs7-admin@example.com").await;
        let (user_id, token) = user(&request, &ctx, "crs7-user@example.com").await;
        let event = event_of(
            &ctx,
            admin_id,
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
                ("capacity", "5"),
            ],
        )
        .await;
        let attendee = apply(&request, &token, &event).await;
        let attendee_id = attendee.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve_attendee(&request, &admin_token, &attendee_id)
                .await
                .status,
            200
        );
        let code = ticket(&request, &token, &attendee_id).await.body["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        let check_in = post_admin(
            &request,
            &admin_token,
            &format!("/api/v1/admin/events/{event}/check-ins"),
            json!({"method": "manual", "ticket_id": code}),
        )
        .await;
        assert_eq!(check_in.status, 201, "{}", check_in.raw);
        let sub = submit(
            &request,
            &token,
            &event,
            json!({"topic_title": "Too late to switch"}),
        )
        .await;
        assert_eq!(sub.status, 201, "{}", sub.raw);
        let sub_id = sub.body["id"].as_str().unwrap();

        let refused = approve_speaker(
            &request,
            &admin_token,
            sub_id,
            json!({"confirm_over_limit": true}),
        )
        .await;
        assert_eq!(refused.status, 409, "{}", refused.raw);
        assert_eq!(refused.code(), "attendee_already_checked_in");

        assert_eq!(part(&ctx, &attendee_id).await.status, "registered");
        assert_eq!(registered_count(&ctx, &event).await, 1);
        assert_eq!(approved_speakers(&ctx, &event).await, 0);
        assert_eq!(tickets_of(&ctx, user_id, "speaker").await, 0);
        let stored = speaker_submissions::Entity::find()
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(
            stored.reviewed_by.is_none(),
            "the proposal is still unreviewed"
        );
        assert_eq!(
            scalar(
                &ctx,
                "SELECT count(*) FROM event_participations WHERE participation_type = 'speaker' AND status = 'approved'"
            )
            .await,
            0
        );
        assert_eq!(
            scalar(
                &ctx,
                "SELECT count(*) FROM outbox_events WHERE event_type = 'speaker_submission.reviewed'"
            )
            .await,
            0
        );
    })
    .await;
}

async fn check_in(request: &TestServer, token: &TestSession, event: &str, code: &str) -> Reply {
    post_admin(
        request,
        token,
        &format!("/api/v1/admin/events/{event}/check-ins"),
        json!({"method": "manual", "ticket_id": code}),
    )
    .await
}

/// BUG-03: once checked in, the attendee cannot cancel (`API-20`) and the approved speaker cannot
/// withdraw (`API-25`); both get `409 attendee_already_checked_in` and nothing changes.
#[tokio::test]
#[serial]
async fn bug03_checked_in_attendee_and_speaker_cannot_cancel_or_withdraw() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "bug03-admin@example.com").await;
        let (_, att_token) = user(&request, &ctx, "bug03-att@example.com").await;
        let (_, spk_token) = user(&request, &ctx, "bug03-spk@example.com").await;
        let event = event_of(
            &ctx,
            admin_id,
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
                ("capacity", "5"),
            ],
        )
        .await;

        // Attendee: approve, check in, then try to cancel.
        let attendee = apply(&request, &att_token, &event).await;
        let attendee_id = attendee.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve_attendee(&request, &admin_token, &attendee_id)
                .await
                .status,
            200
        );
        let att_code = ticket(&request, &att_token, &attendee_id).await.body["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            check_in(&request, &admin_token, &event, &att_code)
                .await
                .status,
            201
        );
        let cancelled = reply(
            request
                .post(&format!("/api/v1/me/registrations/{attendee_id}/cancel"))
                .with_session(&att_token)
                .json(&json!({}))
                .await,
        )
        .await;
        assert_eq!(cancelled.status, 409, "{}", cancelled.raw);
        assert_eq!(cancelled.code(), "attendee_already_checked_in");
        assert_eq!(part(&ctx, &attendee_id).await.status, "registered");
        assert_eq!(registered_count(&ctx, &event).await, 1);

        // Speaker: approve, check in, then try to withdraw.
        let sub = submit(
            &request,
            &spk_token,
            &event,
            json!({"topic_title": "Checked in speaker"}),
        )
        .await;
        assert_eq!(sub.status, 201, "{}", sub.raw);
        let sub_id = sub.body["id"].as_str().unwrap().to_string();
        let spk_part = sub.body["participation_id"].as_str().unwrap().to_string();
        assert_eq!(
            approve_speaker(&request, &admin_token, &sub_id, json!({}))
                .await
                .status,
            200
        );
        let spk_code = ticket(&request, &spk_token, &spk_part).await.body["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            check_in(&request, &admin_token, &event, &spk_code)
                .await
                .status,
            201
        );
        let withdrawn = reply(
            request
                .post(&format!("/api/v1/me/speaker-submissions/{sub_id}/withdraw"))
                .with_session(&spk_token)
                .await,
        )
        .await;
        assert_eq!(withdrawn.status, 409, "{}", withdrawn.raw);
        assert_eq!(withdrawn.code(), "attendee_already_checked_in");
        assert_eq!(part(&ctx, &spk_part).await.status, "approved");
        assert_eq!(approved_speakers(&ctx, &event).await, 1);
    })
    .await;
}

/// CR-S8: revoking an approved speaker does not bring the cancelled attendee row back.
#[tokio::test]
#[serial]
async fn cr_s8_revoke_speaker_does_not_restore_the_attendee_row() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs8-admin@example.com").await;
        let (user_id, token) = user(&request, &ctx, "crs8-user@example.com").await;
        let event = event_of(&ctx, admin_id, &[("capacity", "2")]).await;
        let attendee = apply(&request, &token, &event).await;
        let attendee_id = attendee.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve_attendee(&request, &admin_token, &attendee_id)
                .await
                .status,
            200
        );
        let sub = submit(
            &request,
            &token,
            &event,
            json!({"topic_title": "Revoked later"}),
        )
        .await;
        let sub_id = sub.body["id"].as_str().unwrap();
        assert_eq!(
            approve_speaker(&request, &admin_token, sub_id, json!({}))
                .await
                .status,
            200
        );
        assert_eq!(registered_count(&ctx, &event).await, 0);

        let revoked = post_admin(
            &request,
            &admin_token,
            &format!("/api/v1/admin/speaker-submissions/{sub_id}/revoke"),
            json!({"review_note": "Speaker withdrew from the programme"}),
        )
        .await;
        assert_eq!(revoked.status, 200, "{}", revoked.raw);
        assert_eq!(approved_speakers(&ctx, &event).await, 0);
        assert_eq!(part(&ctx, &attendee_id).await.status, "cancelled");
        assert_eq!(registered_count(&ctx, &event).await, 0);
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*) FROM event_participations WHERE user_id = {user_id} \
                     AND participation_type = 'attendee' AND status IN ('pending','registered')"
                )
            )
            .await,
            0
        );
    })
    .await;
}

/// CR-S9: a speaker deadline later than the attendee registration deadline is `400`.
#[tokio::test]
#[serial]
async fn cr_s9_speaker_deadline_after_the_attendee_deadline_is_400() {
    request::<App, _, _>(|request, ctx| async move {
        let (_, admin_token) = admin(&request, &ctx, "crs9-admin@example.com").await;
        let title = format!("CR-S9 deadline order {}", Uuid::new_v4());
        let titled = format!("SELECT count(*) FROM events WHERE title = '{title}'");
        let mut body = valid_event_body();
        body["title"] = json!(title);
        let starts = chrono::Utc::now() + chrono::Duration::days(7);
        let fmt =
            |t: chrono::DateTime<chrono::Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        body["starts_at"] = json!(fmt(starts));
        body["ends_at"] = json!(fmt(starts + chrono::Duration::hours(2)));
        body["registration_closes_at"] = json!(fmt(starts - chrono::Duration::days(2)));
        body["speaker_applications_enabled"] = json!(true);
        body["speaker_application_closes_at"] = json!(fmt(starts - chrono::Duration::days(1)));
        let r = post_admin(&request, &admin_token, "/api/v1/admin/events", body.clone()).await;
        assert_eq!(r.status, 400, "{}", r.raw);
        assert_eq!(r.code(), "validation_failed");
        assert_eq!(
            r.body["errors"]["speaker_application_closes_at"][0]["code"],
            "after_registration_closes_at",
            "{}",
            r.raw
        );
        assert_eq!(scalar(&ctx, &titled).await, 0);

        body["speaker_application_closes_at"] = json!(fmt(starts - chrono::Duration::days(3)));
        let ok = post_admin(&request, &admin_token, "/api/v1/admin/events", body).await;
        assert_eq!(ok.status, 201, "{}", ok.raw);
        assert_eq!(scalar(&ctx, &titled).await, 1);
    })
    .await;
}

/// CR-S10: private notes never appear in any applicant-facing payload.
#[tokio::test]
#[serial]
async fn cr_s10_private_notes_never_reach_the_applicant() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs10-admin@example.com").await;
        let (_, token) = user(&request, &ctx, "crs10-user@example.com").await;
        let event = event_of(&ctx, admin_id, &[]).await;
        let sub = submit(&request, &token, &event, json!({"topic_title": "Noted"})).await;
        let sub_id = sub.body["id"].as_str().unwrap().to_string();
        let noted = reply(
            request
                .patch(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_id}/private-notes"
                ))
                .with_session(&admin_token)
                .json(&json!({"private_notes": PRIVATE_NOTE}))
                .await,
        )
        .await;
        assert_eq!(noted.status, 200, "{}", noted.raw);
        let admin_view = reply(
            request
                .get(&format!("/api/v1/admin/speaker-submissions/{sub_id}"))
                .with_session(&admin_token)
                .await,
        )
        .await;
        assert!(
            admin_view.raw.contains(PRIVATE_NOTE),
            "admins see their own notes"
        );

        assert_eq!(
            approve_speaker(&request, &admin_token, &sub_id, json!({}))
                .await
                .status,
            200
        );
        for path in [
            format!("/api/v1/me/speaker-submissions/{sub_id}"),
            "/api/v1/me/speaker-submissions".to_string(),
            format!("/api/v1/events/{event}"),
            "/api/v1/me/registrations".to_string(),
        ] {
            let r = reply(request.get(&path).with_session(&token).await).await;
            assert_eq!(r.status, 200, "{path}: {}", r.raw);
            assert!(
                !r.raw.contains(PRIVATE_NOTE),
                "{path} leaked the private note: {}",
                r.raw
            );
            assert!(
                !r.raw.contains("private_notes"),
                "{path} exposes the private_notes key"
            );
        }
        let public = reply(request.get(&format!("/api/v1/events/{event}")).await).await;
        assert!(!public.raw.contains(PRIVATE_NOTE));
    })
    .await;
}

/// CR-S11: an approved speaker cannot apply as attendee, and re-approving an approved speaker
/// cancels any live attendee row that appeared in the meantime.
#[tokio::test]
#[serial]
async fn cr_s11_approved_speaker_cannot_apply_and_reapproval_cancels_a_live_attendee_row() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs11-admin@example.com").await;
        let (user_id, token) = user(&request, &ctx, "crs11-user@example.com").await;
        let event = event_of(&ctx, admin_id, &[]).await;
        let sub = submit(
            &request,
            &token,
            &event,
            json!({"topic_title": "Approved first"}),
        )
        .await;
        let sub_id = sub.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve_speaker(&request, &admin_token, &sub_id, json!({}))
                .await
                .status,
            200
        );

        let attempt = apply(&request, &token, &event).await;
        assert_eq!(attempt.status, 409, "{}", attempt.raw);
        assert_eq!(attempt.code(), "participation_conflict");

        // Plant a live attendee row behind the service (a legacy or racing writer).
        let event_id = row(&ctx, &event).await.id;
        execute(
            &ctx,
            &registration_insert_sql(event_id, user_id, &[("status", "'pending'")]),
            vec![],
        )
        .await;
        let planted = scalar(
            &ctx,
            &format!("SELECT id FROM event_participations WHERE user_id = {user_id} AND participation_type = 'attendee'"),
        )
        .await;
        assert_eq!(
            approve_speaker(&request, &admin_token, &sub_id, json!({}))
                .await
                .status,
            200
        );
        assert_eq!(
            scalar(
                &ctx,
                &format!(
                    "SELECT count(*) FROM event_participations WHERE id = {planted} AND status = 'cancelled'"
                )
            )
            .await,
            1
        );
        assert_eq!(approved_speakers(&ctx, &event).await, 1);
    })
    .await;
}

/// CR-S12: approving beyond the speaker limit needs confirmation and never ends in a database error.
#[tokio::test]
#[serial]
async fn cr_s12_over_the_speaker_limit_needs_confirmation() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs12-admin@example.com").await;
        let event = insert_event(
            &ctx,
            admin_id,
            "published",
            &[
                ("speaker_applications_enabled", "true"),
                ("max_speakers", "1"),
            ],
        )
        .await;
        let mut subs = Vec::new();
        for n in 0..2 {
            let (_, token) = user(&request, &ctx, &format!("crs12-user-{n}@example.com")).await;
            let sub = submit(
                &request,
                &token,
                &event,
                json!({"topic_title": format!("Talk {n}")}),
            )
            .await;
            assert_eq!(sub.status, 201, "{}", sub.raw);
            subs.push(sub.body["id"].as_str().unwrap().to_string());
        }
        assert_eq!(
            approve_speaker(&request, &admin_token, &subs[0], json!({}))
                .await
                .status,
            200
        );
        let warned = approve_speaker(&request, &admin_token, &subs[1], json!({})).await;
        assert_eq!(warned.status, 409, "{}", warned.raw);
        assert_eq!(warned.code(), "confirmation_required");
        assert_eq!(approved_speakers(&ctx, &event).await, 1);
        let confirmed = approve_speaker(
            &request,
            &admin_token,
            &subs[1],
            json!({"confirm_over_limit": true}),
        )
        .await;
        assert_eq!(confirmed.status, 200, "{}", confirmed.raw);
        assert_eq!(approved_speakers(&ctx, &event).await, 2);
    })
    .await;
}

async fn my_registrations(request: &TestServer, token: &TestSession, event: &str) -> Reply {
    reply(
        request
            .get(&format!("/api/v1/me/registrations?event_id={event}"))
            .with_session(token)
            .await,
    )
    .await
}

/// Approving a speaker closes the attendee row as `converted_to_speaker`; a plain withdrawal is
/// `withdrawn`; nobody else (other users, guests, admin payloads) sees the field.
#[tokio::test]
#[serial]
async fn closed_reason_tells_a_conversion_from_a_withdrawal_without_leaking() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crcr-admin@example.com").await;
        let (_, token) = user(&request, &ctx, "crcr-user@example.com").await;
        let (_, other_token) = user(&request, &ctx, "crcr-other@example.com").await;
        let (_, withdrawer_token) = user(&request, &ctx, "crcr-withdraw@example.com").await;
        let event = event_of(&ctx, admin_id, &[]).await;

        let attendee = apply(&request, &token, &event).await;
        let attendee_id = attendee.body["id"].as_str().unwrap().to_string();
        assert!(attendee.body["closed_reason"].is_null());
        let withdrawn = apply(&request, &withdrawer_token, &event).await;
        let withdrawn_id = withdrawn.body["id"].as_str().unwrap().to_string();

        let sub = submit(
            &request,
            &token,
            &event,
            json!({"topic_title": "Converted"}),
        )
        .await;
        let sub_id = sub.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve_speaker(&request, &admin_token, &sub_id, json!({}))
                .await
                .status,
            200
        );
        let cancelled = reply(
            request
                .post(&format!("/api/v1/me/registrations/{withdrawn_id}/cancel"))
                .with_session(&withdrawer_token)
                .json(&json!({}))
                .await,
        )
        .await;
        assert_eq!(cancelled.status, 200, "{}", cancelled.raw);

        let mine = my_registrations(&request, &token, &event).await;
        let row = &mine.body["data"][0];
        assert_eq!(row["id"], attendee_id.as_str());
        assert_eq!(row["status"], "cancelled");
        assert_eq!(row["closed_reason"], "converted_to_speaker");
        assert!(!mine.raw.contains("Converted to speaker"));
        assert!(!mine.raw.contains("review_note"));

        let theirs = my_registrations(&request, &withdrawer_token, &event).await;
        assert_eq!(theirs.body["data"][0]["closed_reason"], "withdrawn");

        // Another user never sees the converted row, nor its reason.
        let others = my_registrations(&request, &other_token, &event).await;
        assert_eq!(others.body["data"].as_array().unwrap().len(), 0);
        let foreign = reply(
            request
                .get(&format!("/api/v1/me/registrations/{attendee_id}"))
                .with_session(&other_token)
                .await,
        )
        .await;
        assert_eq!(foreign.status, 404, "{}", foreign.raw);
        assert!(!foreign.raw.contains("closed_reason"));

        // Guests are refused; admin payloads do not carry the field.
        let guest = reply(request.get("/api/v1/me/registrations").await).await;
        assert_eq!(guest.status, 401);
        let admin_view = reply(
            request
                .get(&format!("/api/v1/admin/registrations/{attendee_id}"))
                .with_session(&admin_token)
                .await,
        )
        .await;
        assert_eq!(admin_view.status, 200, "{}", admin_view.raw);
        assert!(!admin_view.raw.contains("closed_reason"));
    })
    .await;
}

/// Submitting a speaker proposal with `apply_as_attendee: true` fails closed (`409
/// registration_revoked`) if the user's attendee registration was revoked, while `apply_as_attendee:
/// false` still succeeds independently, and `rejected` attendee history allows re-applying via
/// `apply_as_attendee: true`.
#[tokio::test]
#[serial]
async fn cr_s13_speaker_proposal_apply_as_attendee_respects_revoked_vs_rejected() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin_id, admin_token) = admin(&request, &ctx, "crs13-admin@example.com").await;
        let (_, revoked_token) = user(&request, &ctx, "crs13-rev@example.com").await;
        let (_, rejected_token) = user(&request, &ctx, "crs13-rej@example.com").await;
        let event = event_of(&ctx, admin_id, &[]).await;

        // Revoked attendee cannot submit speaker proposal with apply_as_attendee=true.
        let reg_r = apply(&request, &revoked_token, &event).await;
        let reg_r_id = reg_r.body["id"].as_str().unwrap().to_string();
        assert_eq!(
            approve_attendee(&request, &admin_token, &reg_r_id)
                .await
                .status,
            200
        );
        let rev = post_admin(
            &request,
            &admin_token,
            &format!("/api/v1/admin/registrations/{reg_r_id}/revoke"),
            json!({ "review_note": "Confirmed policy breach." }),
        )
        .await;
        assert_eq!(rev.status, 200, "{}", rev.raw);

        let blocked = submit(
            &request,
            &revoked_token,
            &event,
            json!({
                "topic_title": "Should not open attendee",
                "apply_as_attendee": true,
                "attendee_reason": REASON,
            }),
        )
        .await;
        assert_eq!(blocked.status, 409, "{}", blocked.raw);
        assert_eq!(blocked.code(), "registration_revoked");
        assert_eq!(blocked.body["errors"]["registration_id"], reg_r_id);

        // Cross-role revocation: submitting strictly as speaker (apply_as_attendee: false) is also blocked!
        let speaker_only = submit(
            &request,
            &revoked_token,
            &event,
            json!({
                "topic_title": "Speaker proposal also blocked by attendee revoke",
                "apply_as_attendee": false,
            }),
        )
        .await;
        assert_eq!(speaker_only.status, 409, "{}", speaker_only.raw);
        assert_eq!(speaker_only.code(), "registration_revoked");
        assert_eq!(speaker_only.body["errors"]["registration_id"], reg_r_id);

        // Rejected attendee can re-apply via apply_as_attendee=true.
        let reg_j = apply(&request, &rejected_token, &event).await;
        let reg_j_id = reg_j.body["id"].as_str().unwrap().to_string();
        let rej = post_admin(
            &request,
            &admin_token,
            &format!("/api/v1/admin/registrations/{reg_j_id}/reject"),
            json!({ "review_note": "Please refine your registration note." }),
        )
        .await;
        assert_eq!(rej.status, 200, "{}", rej.raw);

        let ok = submit(
            &request,
            &rejected_token,
            &event,
            json!({
                "topic_title": "Speaker plus attendee retry",
                "apply_as_attendee": true,
                "attendee_reason": REASON,
            }),
        )
        .await;
        assert_eq!(ok.status, 201, "{}", ok.raw);
        assert_eq!(ok.body["attendee_application_result"], "created");
    })
    .await;
}
