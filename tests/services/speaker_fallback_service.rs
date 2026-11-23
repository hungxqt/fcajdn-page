//! v1.7 attendee fallback of speaker submissions (design 2.6.1, 9.13.2; D4, D5, D6).
//!
//! Opt-in on API-21, edit/uncheck on API-24, supersede on API-40, cancel on API-25 and the
//! activation on API-41 (Case A pending, Case B waitlisted, Case C unavailable), called directly
//! on the service layer with raw-SQL fixtures.

use event_platform::{
    authz::Actor,
    errors::AppError,
    models::{
        _entities::{event_participations, speaker_submissions},
        outbox_events::{
            attendee_application_received_dedupe_key, speaker_fallback_unavailable_dedupe_key,
            waitlist_joined_dedupe_key,
        },
    },
    services::{
        registrations,
        speaker_submissions::{
            self as spk, FallbackSnapshot, NewProposalInput, UpdateProposalInput,
        },
    },
};
use sea_orm::{ConnectionTrait, EntityTrait};
use serial_test::serial;

use super::waitlist_service::{exec, scalar, world, World, VALID_REASON};

const FALLBACK_REASON: &str = "Nếu đề xuất bị từ chối, tôi vẫn muốn tham dự để học hỏi.";
const SPEAKER_EVENT: &[(&str, &str)] = &[("speaker_applications_enabled", "true")];

fn proposal(requested: Option<bool>, reason: Option<&str>) -> NewProposalInput {
    NewProposalInput {
        topic_title: "Outbox patterns".into(),
        topic_description: None,
        speaker_bio: None,
        tags: vec![],
        estimated_duration_minutes: None,
        notes_to_admin: None,
        attendee_fallback_requested: requested,
        attendee_fallback_reason: reason.map(ToString::to_string),
        attendee_fallback_answers: vec![],
        speaker_share_slides: None,
        save_as_default_bio: None,
    }
}

fn patch(requested: Option<bool>, reason: Option<&str>) -> UpdateProposalInput {
    UpdateProposalInput {
        attendee_fallback_requested: requested,
        attendee_fallback_reason: reason.map(ToString::to_string),
        ..Default::default()
    }
}

fn assert_field_error(err: &AppError, field: &str) {
    match err {
        AppError::ValidationFailed(v) => {
            assert!(v.get(field).is_some(), "expected {field} in {v}");
        }
        other => panic!("expected validation_failed on {field}, got {other:?}"),
    }
}

impl World {
    async fn submit(
        &self,
        actor: &Actor,
        event_pid: &str,
        requested: Option<bool>,
        reason: Option<&str>,
    ) -> (speaker_submissions::Model, FallbackSnapshot) {
        let (sub, _, _, snap) =
            spk::submit_proposal(&self.ctx, actor, event_pid, proposal(requested, reason))
                .await
                .expect("submit proposal");
        (sub, snap)
    }

    async fn attendee_rows(&self, event_id: i64, user_id: i64) -> i64 {
        scalar(
            &self.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_participations \
                 WHERE event_id = {event_id} AND user_id = {user_id} AND participation_type = 'attendee'"
            ),
        )
        .await
    }

    /// `n` historical (`cancelled`) attendee rows with applications, so quota checks can be
    /// exercised without any active row.
    async fn seed_attendee_history(&self, event_id: i64, user_id: i64, n: i32) {
        for _ in 0..n {
            exec(
                &self.ctx,
                &format!(
                    "INSERT INTO event_participations \
                       (pid, event_id, user_id, participation_type, status, cancelled_at) \
                     VALUES (gen_random_uuid(), {event_id}, {user_id}, 'attendee', 'cancelled', now())"
                ),
            )
            .await;
        }
        exec(
            &self.ctx,
            &format!(
                "INSERT INTO attendee_applications \
                   (pid, participation_id, participation_type, reason, submitted_at) \
                 SELECT gen_random_uuid(), p.id, 'attendee', 'Lý do lịch sử đủ dài để hợp lệ', p.registered_at \
                 FROM event_participations p \
                 WHERE p.event_id = {event_id} AND p.user_id = {user_id} AND p.participation_type = 'attendee' \
                   AND NOT EXISTS (SELECT 1 FROM attendee_applications a WHERE a.participation_id = p.id)"
            ),
        )
        .await;
    }

    async fn reject_submission(
        &self,
        sub: &speaker_submissions::Model,
    ) -> Result<FallbackSnapshot, AppError> {
        spk::admin_reject(
            &self.ctx,
            &self.admin_actor,
            &sub.pid.to_string(),
            "Không phù hợp chủ đề".into(),
        )
        .await
        .map(|(_, _, _, _, _, snap)| snap)
    }
}

// ---------------------------------------------------------------------------------------------
// API-21 opt-in
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn submit_with_fallback_records_intent_without_touching_attendee_state() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let users = w.users("spk", 4).await;
    // a full event: the fallback opt-in has no event_full check
    let (pid, id) = w.event(1, &holders, SPEAKER_EVENT).await;

    let (_, snap) = w
        .submit(&users[0], &pid, Some(true), Some(FALLBACK_REASON))
        .await;
    let fb = snap.fallback.expect("fallback row");
    assert_eq!(fb.intent_status, "requested");
    assert_eq!(fb.attendee_reason, FALLBACK_REASON);
    assert!(fb.outcome_reason.is_none());
    assert!(fb.resolved_at.is_none());
    assert!(fb.activated_participation_id.is_none());
    assert_eq!(w.attendee_rows(id, users[0].id).await, 0);
    assert_eq!(w.event_row(&pid).await.registered_count, 1);

    // no fallback requested -> no row
    let (_, snap) = w.submit(&users[1], &pid, None, None).await;
    assert!(snap.fallback.is_none());
    let (_, snap) = w.submit(&users[2], &pid, Some(false), None).await;
    assert!(snap.fallback.is_none());
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn submit_fallback_validation_window_and_quota() {
    let w = world().await;
    let users = w.users("spk", 6).await;
    let (pid, id) = w.event(5, &[], SPEAKER_EVENT).await;

    // requested=true needs a valid reason (field attendee_fallback_reason)
    for reason in [None, Some("   "), Some("ngắn")] {
        let err = spk::submit_proposal(&w.ctx, &users[0], &pid, proposal(Some(true), reason))
            .await
            .unwrap_err();
        assert_field_error(&err, "attendee_fallback_reason");
    }
    // a reason without the flag (or with false) is rejected
    for requested in [None, Some(false)] {
        let err = spk::submit_proposal(
            &w.ctx,
            &users[0],
            &pid,
            proposal(requested, Some(FALLBACK_REASON)),
        )
        .await
        .unwrap_err();
        assert_field_error(&err, "attendee_fallback_reason");
    }
    // nothing was created by the failed attempts
    assert_eq!(
        scalar(
            &w.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_participations WHERE event_id = {id} AND user_id = {}",
                users[0].id
            )
        )
        .await,
        0
    );

    // quota: max_applications_per_event (5) attendee rows already exist
    w.seed_attendee_history(id, users[1].id, 5).await;
    let err = spk::submit_proposal(
        &w.ctx,
        &users[1],
        &pid,
        proposal(Some(true), Some(FALLBACK_REASON)),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        AppError::ApplicationLimitReached { limit: 5 }
    ));
    // ... but a plain submission still works
    w.submit(&users[1], &pid, None, None).await;

    // window closed: opt-in refused, plain submission still possible
    w.set_event(id, "registration_closes_at = now() - interval '1 minute'")
        .await;
    let err = spk::submit_proposal(
        &w.ctx,
        &users[2],
        &pid,
        proposal(Some(true), Some(FALLBACK_REASON)),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::RegistrationWindowClosedForFallback));
    let (_, snap) = w.submit(&users[2], &pid, None, None).await;
    assert!(snap.fallback.is_none());
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// API-24 edit
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn edit_fallback_check_uncheck_and_recheck() {
    let w = world().await;
    let users = w.users("spk", 2).await;
    let (pid, id) = w.event(5, &[], SPEAKER_EVENT).await;
    let (sub, snap) = w.submit(&users[0], &pid, None, None).await;
    assert!(snap.fallback.is_none());
    let sub_pid = sub.pid.to_string();

    // a reason without the flag -> 400; flag without a reason on an absent row -> 400
    let err = spk::edit_pending_proposal(
        &w.ctx,
        &users[0],
        &sub_pid,
        patch(None, Some(FALLBACK_REASON)),
    )
    .await
    .unwrap_err();
    assert_field_error(&err, "attendee_fallback_reason");
    let err = spk::edit_pending_proposal(&w.ctx, &users[0], &sub_pid, patch(Some(true), None))
        .await
        .unwrap_err();
    assert_field_error(&err, "attendee_fallback_reason");
    let err = spk::edit_pending_proposal(
        &w.ctx,
        &users[0],
        &sub_pid,
        patch(Some(false), Some(FALLBACK_REASON)),
    )
    .await
    .unwrap_err();
    assert_field_error(&err, "attendee_fallback_reason");

    // opt in
    let (_, _, _, snap) = spk::edit_pending_proposal(
        &w.ctx,
        &users[0],
        &sub_pid,
        patch(Some(true), Some(FALLBACK_REASON)),
    )
    .await
    .unwrap();
    let fb = snap.fallback.expect("row created");
    assert_eq!(fb.intent_status, "requested");
    let first_requested_at = fb.requested_at;

    // omitted flag keeps it; requested + no reason keeps the reason and requested_at
    let (_, _, _, snap) =
        spk::edit_pending_proposal(&w.ctx, &users[0], &sub_pid, UpdateProposalInput::default())
            .await
            .unwrap();
    assert_eq!(snap.fallback.unwrap().intent_status, "requested");
    let (_, _, _, snap) =
        spk::edit_pending_proposal(&w.ctx, &users[0], &sub_pid, patch(Some(true), None))
            .await
            .unwrap();
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.attendee_reason, FALLBACK_REASON);
    assert_eq!(fb.requested_at, first_requested_at);

    // reason update keeps requested_at
    let (_, _, _, snap) = spk::edit_pending_proposal(
        &w.ctx,
        &users[0],
        &sub_pid,
        patch(Some(true), Some("Lý do mới đủ dài để hợp lệ nhé.")),
    )
    .await
    .unwrap();
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.attendee_reason, "Lý do mới đủ dài để hợp lệ nhé.");
    assert_eq!(fb.requested_at, first_requested_at);
    assert_eq!(fb.intent_status, "requested");

    // uncheck
    let (_, _, _, snap) =
        spk::edit_pending_proposal(&w.ctx, &users[0], &sub_pid, patch(Some(false), None))
            .await
            .unwrap();
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.intent_status, "cancelled");
    assert_eq!(fb.outcome_reason.as_deref(), Some("user_unchecked"));
    assert!(fb.resolved_at.is_some());
    // unchecking again is a no-op
    let (_, _, _, snap) =
        spk::edit_pending_proposal(&w.ctx, &users[0], &sub_pid, patch(Some(false), None))
            .await
            .unwrap();
    assert_eq!(snap.fallback.unwrap().intent_status, "cancelled");

    // re-check needs a reason again, then resets the row
    let err = spk::edit_pending_proposal(&w.ctx, &users[0], &sub_pid, patch(Some(true), None))
        .await
        .unwrap_err();
    assert_field_error(&err, "attendee_fallback_reason");
    let (_, _, _, snap) = spk::edit_pending_proposal(
        &w.ctx,
        &users[0],
        &sub_pid,
        patch(Some(true), Some(FALLBACK_REASON)),
    )
    .await
    .unwrap();
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.intent_status, "requested");
    assert!(fb.outcome_reason.is_none());
    assert!(fb.resolved_at.is_none());
    assert!(fb.requested_at >= first_requested_at);
    // still exactly one fallback row for the submission
    assert_eq!(
        scalar(
            &w.ctx,
            &format!(
                "SELECT count(*) AS n FROM speaker_submission_fallbacks WHERE submission_id = {}",
                sub.id
            )
        )
        .await,
        1
    );

    // window closed: reason updates on a requested row stay possible ...
    w.set_event(id, "registration_closes_at = now() - interval '1 minute'")
        .await;
    let (_, _, _, snap) = spk::edit_pending_proposal(
        &w.ctx,
        &users[0],
        &sub_pid,
        patch(Some(true), Some("Cập nhật sau hạn đăng ký vẫn được.")),
    )
    .await
    .unwrap();
    assert_eq!(
        snap.fallback.unwrap().attendee_reason,
        "Cập nhật sau hạn đăng ký vẫn được."
    );
    // ... but a cancelled row cannot be reopened, nor a new one created
    spk::edit_pending_proposal(&w.ctx, &users[0], &sub_pid, patch(Some(false), None))
        .await
        .unwrap();
    let err = spk::edit_pending_proposal(
        &w.ctx,
        &users[0],
        &sub_pid,
        patch(Some(true), Some(FALLBACK_REASON)),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::RegistrationWindowClosedForFallback));
    w.set_event(id, "registration_closes_at = NULL").await;

    // quota on edit: absent row, five attendee rows already exist
    let (sub2, _) = w.submit(&users[1], &pid, None, None).await;
    w.seed_attendee_history(id, users[1].id, 5).await;
    let err = spk::edit_pending_proposal(
        &w.ctx,
        &users[1],
        &sub2.pid.to_string(),
        patch(Some(true), Some(FALLBACK_REASON)),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        AppError::ApplicationLimitReached { limit: 5 }
    ));
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// API-40 approve / API-25 withdraw
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn approve_supersedes_and_withdraw_cancels_without_attendee_rows() {
    let w = world().await;
    let users = w.users("spk", 2).await;
    let (pid, id) = w.event(5, &[], SPEAKER_EVENT).await;
    let (approved_sub, _) = w
        .submit(&users[0], &pid, Some(true), Some(FALLBACK_REASON))
        .await;
    let (withdrawn_sub, _) = w
        .submit(&users[1], &pid, Some(true), Some(FALLBACK_REASON))
        .await;

    let (_, part, _, _, _, snap) =
        spk::admin_approve(&w.ctx, &w.admin_actor, &approved_sub.pid.to_string(), None)
            .await
            .unwrap();
    assert_eq!(part.status, "approved");
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.intent_status, "superseded_approved");
    assert_eq!(fb.outcome_reason.as_deref(), Some("speaker_approved"));
    assert!(fb.resolved_at.is_some());
    assert_eq!(w.attendee_rows(id, users[0].id).await, 0);
    // idempotent repeat
    let (_, _, _, _, _, snap) =
        spk::admin_approve(&w.ctx, &w.admin_actor, &approved_sub.pid.to_string(), None)
            .await
            .unwrap();
    assert_eq!(snap.fallback.unwrap().intent_status, "superseded_approved");

    let (_, part, _, snap) =
        spk::withdraw_proposal(&w.ctx, &users[1], &withdrawn_sub.pid.to_string())
            .await
            .unwrap();
    assert_eq!(part.status, "withdrawn");
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.intent_status, "cancelled");
    assert_eq!(fb.outcome_reason.as_deref(), Some("speaker_withdrawn"));
    assert_eq!(w.attendee_rows(id, users[1].id).await, 0);
    let (_, _, _, snap) = spk::withdraw_proposal(&w.ctx, &users[1], &withdrawn_sub.pid.to_string())
        .await
        .unwrap();
    assert_eq!(snap.fallback.unwrap().intent_status, "cancelled");
    assert_eq!(w.outbox_type_count("speaker_fallback.unavailable").await, 0);
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// API-41 activation
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn reject_case_a_creates_pending_attendee_application_once() {
    let w = world().await;
    let users = w.users("spk", 1).await;
    let (pid, id) = w.event(5, &[], SPEAKER_EVENT).await;
    // some earlier history of the same user still leaves quota
    w.seed_attendee_history(id, users[0].id, 2).await;
    let (sub, _) = w
        .submit(&users[0], &pid, Some(true), Some(FALLBACK_REASON))
        .await;

    let snap = w.reject_submission(&sub).await.unwrap();
    let fb = snap.fallback.expect("fallback");
    assert_eq!(fb.intent_status, "activated");
    assert_eq!(fb.outcome_reason.as_deref(), Some("created_pending"));
    assert!(fb.resolved_at.is_some());
    let part = snap
        .activated_participation
        .expect("activated participation");
    assert_eq!(fb.activated_participation_id, Some(part.id));
    assert_eq!(part.status, "pending");
    assert_eq!(part.participation_type, "attendee");
    assert_eq!(part.user_id, users[0].id);

    let app = w.app_of(&part.pid.to_string()).await;
    assert_eq!(app.source_type, "speaker_fallback");
    assert_eq!(app.source_speaker_submission_id, Some(sub.id));
    assert_eq!(app.reason, FALLBACK_REASON);
    assert!(app.waitlisted_at.is_none());
    assert!(app.promoted_at.is_none());
    // Case A reuses attendee_application.received exactly once
    assert_eq!(
        w.outbox_count(
            "attendee_application.received",
            &attendee_application_received_dedupe_key(app.id)
        )
        .await,
        1
    );
    assert_eq!(w.outbox_type_count("waitlist.joined").await, 0);
    assert_eq!(w.event_row(&pid).await.registered_count, 0);

    // the speaker participation is rejected, the attendee one is the only active row
    let speaker_status = event_participations::Entity::find_by_id(
        speaker_submissions::Entity::find_by_id(sub.id)
            .one(&w.ctx.db)
            .await
            .unwrap()
            .unwrap()
            .participation_id,
    )
    .one(&w.ctx.db)
    .await
    .unwrap()
    .unwrap()
    .status;
    assert_eq!(speaker_status, "rejected");

    // repeat reject: 200, no second attendee row, no second outbox row
    let again = w.reject_submission(&sub).await.unwrap();
    assert_eq!(again.fallback.unwrap().intent_status, "activated");
    assert_eq!(w.attendee_rows(id, users[0].id).await, 3);
    assert_eq!(
        w.outbox_type_count("attendee_application.received").await,
        1
    );

    // the view helper returns the pair for rendering (D6)
    let map = spk::load_fallback_view_data(&w.ctx.db, &[sub.id])
        .await
        .unwrap();
    let (fb, activated) = map.get(&sub.id).expect("view data");
    assert_eq!(fb.intent_status, "activated");
    assert_eq!(activated.as_ref().unwrap().pid, part.pid);

    // approving the activated application counts one seat
    registrations::approve(&w.ctx, &w.admin_actor, &part.pid.to_string(), None)
        .await
        .unwrap();
    assert_eq!(w.event_row(&pid).await.registered_count, 1);
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn reject_case_b_waitlists_when_full_or_when_a_waiting_list_exists() {
    let w = world().await;
    let holders = w.users("hold", 1).await;
    let users = w.users("spk", 2).await;
    let waiter = w.users("wait", 1).await;
    let (pid, id) = w.event(1, &holders, SPEAKER_EVENT).await;

    // full event
    let (sub, _) = w
        .submit(&users[0], &pid, Some(true), Some(FALLBACK_REASON))
        .await;
    let snap = w.reject_submission(&sub).await.unwrap();
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.intent_status, "activated");
    assert_eq!(fb.outcome_reason.as_deref(), Some("created_waitlisted"));
    let part = snap.activated_participation.unwrap();
    assert_eq!(part.status, "waitlisted");
    let app = w.app_of(&part.pid.to_string()).await;
    assert_eq!(app.source_type, "speaker_fallback");
    assert_eq!(app.source_speaker_submission_id, Some(sub.id));
    assert!(app.waitlisted_at.is_some());
    assert_eq!(
        w.outbox_count("waitlist.joined", &waitlist_joined_dedupe_key(app.id))
            .await,
        1
    );
    assert_eq!(
        w.outbox_type_count("attendee_application.received").await,
        0
    );
    // repeat reject: no duplicate activation
    w.reject_submission(&sub).await.unwrap();
    assert_eq!(w.attendee_rows(id, users[0].id).await, 1);
    assert_eq!(w.outbox_type_count("waitlist.joined").await, 1);
    assert_eq!(w.event_row(&pid).await.registered_count, 1);

    // free seat but an eligible entry is waiting: the fallback must queue behind it (no overtaking)
    let waiting_reg = w.join(&waiter[0], &pid).await;
    w.set_event(id, "capacity = 3").await;
    let (sub2, _) = w
        .submit(&users[1], &pid, Some(true), Some(FALLBACK_REASON))
        .await;
    let snap = w.reject_submission(&sub2).await.unwrap();
    assert_eq!(
        snap.fallback.unwrap().outcome_reason.as_deref(),
        Some("created_waitlisted")
    );
    assert_eq!(snap.activated_participation.unwrap().status, "waitlisted");
    assert_eq!(w.status_of(&waiting_reg).await, "waitlisted");
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn reject_case_c_marks_fallback_unavailable_but_always_rejects() {
    let w = world().await;
    let users = w.users("spk", 4).await;
    let (pid, id) = w.event(5, &[], SPEAKER_EVENT).await;
    let mut subs = Vec::new();
    for user in &users {
        let (sub, _) = w
            .submit(user, &pid, Some(true), Some(FALLBACK_REASON))
            .await;
        subs.push(sub);
    }

    // applicant suspended
    w.suspend(&users[0]).await;
    let snap = w.reject_submission(&subs[0]).await.unwrap();
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.intent_status, "unavailable");
    assert_eq!(fb.outcome_reason.as_deref(), Some("applicant_not_active"));
    assert!(snap.activated_participation.is_none());
    assert_eq!(w.attendee_rows(id, users[0].id).await, 0);
    assert_eq!(
        w.outbox_count(
            "speaker_fallback.unavailable",
            &speaker_fallback_unavailable_dedupe_key(fb.id)
        )
        .await,
        1
    );

    // quota reached while the speaker row was pending
    w.seed_attendee_history(id, users[1].id, 5).await;
    let snap = w.reject_submission(&subs[1]).await.unwrap();
    assert_eq!(
        snap.fallback.unwrap().outcome_reason.as_deref(),
        Some("application_limit_reached")
    );
    assert_eq!(w.attendee_rows(id, users[1].id).await, 5);

    // event started
    w.set_event(
        id,
        "starts_at = now() - interval '1 minute', registration_closes_at = NULL",
    )
    .await;
    let snap = w.reject_submission(&subs[2]).await.unwrap();
    assert_eq!(
        snap.fallback.unwrap().outcome_reason.as_deref(),
        Some("event_started")
    );
    assert_eq!(w.attendee_rows(id, users[2].id).await, 0);
    assert_eq!(w.outbox_type_count("speaker_fallback.unavailable").await, 3);

    // repeat reject: no second outbox row, same terminal state
    let again = w.reject_submission(&subs[2]).await.unwrap();
    assert_eq!(again.fallback.unwrap().intent_status, "unavailable");
    assert_eq!(w.outbox_type_count("speaker_fallback.unavailable").await, 3);
    // the rejection itself committed for all of them
    assert_eq!(
        scalar(
            &w.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_participations \
                 WHERE event_id = {id} AND participation_type = 'speaker' AND status = 'rejected'"
            )
        )
        .await,
        3
    );
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn activation_is_grandfathered_after_registration_closes_at() {
    let w = world().await;
    let users = w.users("spk", 1).await;
    let (pid, id) = w
        .event(
            5,
            &[],
            &[
                ("speaker_applications_enabled", "true"),
                ("registration_closes_at", "now() + interval '1 hour'"),
            ],
        )
        .await;
    let (sub, snap) = w
        .submit(&users[0], &pid, Some(true), Some(FALLBACK_REASON))
        .await;
    assert!(snap.fallback.is_some());
    // the window closes before the Admin decides
    w.set_event(id, "registration_closes_at = now() - interval '1 minute'")
        .await;
    let snap = w.reject_submission(&sub).await.unwrap();
    let fb = snap.fallback.unwrap();
    assert_eq!(fb.intent_status, "activated");
    assert_eq!(fb.outcome_reason.as_deref(), Some("created_pending"));
    assert_eq!(snap.activated_participation.unwrap().status, "pending");
    w.assert_invariant().await;
}

#[tokio::test]
#[serial]
async fn reject_without_fallback_creates_nothing_and_self_review_is_forbidden() {
    let w = world().await;
    let users = w.users("spk", 1).await;
    let admins = w.admins("adm", 1).await;
    let (pid, id) = w.event(5, &[], SPEAKER_EVENT).await;
    let (sub, snap) = w.submit(&users[0], &pid, None, None).await;
    assert!(snap.fallback.is_none());
    let snap = w.reject_submission(&sub).await.unwrap();
    assert!(snap.fallback.is_none());
    assert!(snap.activated_participation.is_none());
    assert_eq!(w.attendee_rows(id, users[0].id).await, 0);

    // an admin cannot review their own proposal, so cannot activate their own fallback either
    let (own, _) = w
        .submit(&admins[0], &pid, Some(true), Some(FALLBACK_REASON))
        .await;
    let err = spk::admin_reject(
        &w.ctx,
        &admins[0],
        &own.pid.to_string(),
        "tự từ chối".into(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::Forbidden));
    assert_eq!(w.attendee_rows(id, admins[0].id).await, 0);
    w.assert_invariant().await;
}

// ---------------------------------------------------------------------------------------------
// DB safety nets
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn duplicate_activation_hits_the_unique_indexes_and_maps_to_conflict() {
    let w = world().await;
    let users = w.users("spk", 2).await;
    let (pid, id) = w.event(5, &[], SPEAKER_EVENT).await;
    let (sub, _) = w
        .submit(&users[0], &pid, Some(true), Some(FALLBACK_REASON))
        .await;
    let snap = w.reject_submission(&sub).await.unwrap();
    assert!(snap.activated_participation.is_some());

    // a second application pointing at the same submission violates
    // uq_attendee_applications_source_submission -> 409 participation_conflict, never 500
    exec(
        &w.ctx,
        &format!(
            "INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, cancelled_at) \
             VALUES (gen_random_uuid(), {id}, {}, 'attendee', 'cancelled', now())",
            users[1].id
        ),
    )
    .await;
    let err = w
        .ctx
        .db
        .execute_unprepared(&format!(
            "INSERT INTO attendee_applications \
               (pid, participation_id, participation_type, reason, submitted_at, source_type, source_speaker_submission_id) \
             SELECT gen_random_uuid(), p.id, 'attendee', '{VALID_REASON}', now(), 'speaker_fallback', {} \
             FROM event_participations p WHERE p.event_id = {id} AND p.user_id = {}",
            sub.id, users[1].id
        ))
        .await
        .unwrap_err();
    assert!(matches!(
        AppError::from(err),
        AppError::ParticipationConflict { .. }
    ));

    // a second fallback row for the same submission -> uq_speaker_submission_fallbacks_submission
    let err = w
        .ctx
        .db
        .execute_unprepared(&format!(
            "INSERT INTO speaker_submission_fallbacks (pid, submission_id, attendee_reason) \
             VALUES (gen_random_uuid(), {}, '{FALLBACK_REASON}')",
            sub.id
        ))
        .await
        .unwrap_err();
    assert!(matches!(
        AppError::from(err),
        AppError::ParticipationConflict { .. }
    ));
}
