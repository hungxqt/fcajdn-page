//! `speaker_submission_fallbacks` model helpers, status/outcome enums versus the DB CHECKs, row
//! locking, and `App::truncate` ordering (design 6.6.1, 19.2.6).

use event_platform::{
    app::App,
    errors::{db_sqlstate, AppError},
    models::{
        _entities::{event_participations, events, speaker_submissions},
        speaker_submission_fallbacks::{
            ActiveModel, Entity, IntentStatus, Model as FallbackModel, OutcomeReason,
        },
    },
};
use loco_rs::{
    app::{AppContext, Hooks},
    testing::prelude::*,
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, EntityTrait, IntoActiveModel,
    TransactionTrait,
};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{create_admin, create_user, event_insert_sql, TEST_PASSWORD};

const ALL_OUTCOMES: [OutcomeReason; 11] = [
    OutcomeReason::UserUnchecked,
    OutcomeReason::SpeakerWithdrawn,
    OutcomeReason::SpeakerApproved,
    OutcomeReason::CreatedPending,
    OutcomeReason::CreatedWaitlisted,
    OutcomeReason::EventStarted,
    OutcomeReason::EventCancelled,
    OutcomeReason::EventCompleted,
    OutcomeReason::ApplicantNotActive,
    OutcomeReason::ApplicationLimitReached,
    OutcomeReason::ActiveConflict,
];

async fn speaker_submission(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    title: &str,
) -> speaker_submissions::Model {
    let now = chrono::Utc::now().fixed_offset();
    let participation = event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event_id),
        user_id: Set(user_id),
        participation_type: Set("speaker".to_string()),
        status: Set("pending".to_string()),
        registered_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert speaker participation");
    speaker_submissions::ActiveModel {
        participation_id: Set(participation.id),
        participation_type: Set("speaker".to_string()),
        topic_title: Set(title.to_string()),
        tags: Set(Vec::new()),
        submitted_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert speaker submission")
}

async fn fallback_for(ctx: &AppContext, submission_id: i64) -> FallbackModel {
    ActiveModel {
        submission_id: Set(submission_id),
        attendee_reason: Set("Fallback attendee reason text".to_string()),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert fallback")
}

#[test]
fn intent_status_and_outcome_reason_round_trip_strings() {
    for status in [
        IntentStatus::Requested,
        IntentStatus::Cancelled,
        IntentStatus::SupersededApproved,
        IntentStatus::Activated,
        IntentStatus::Unavailable,
    ] {
        assert_eq!(status.as_str().parse::<IntentStatus>().unwrap(), status);
    }
    for reason in ALL_OUTCOMES {
        assert_eq!(reason.as_str().parse::<OutcomeReason>().unwrap(), reason);
    }
    assert!(matches!(
        "bogus".parse::<IntentStatus>(),
        Err(AppError::Internal(_))
    ));
    assert!(matches!(
        "bogus".parse::<OutcomeReason>(),
        Err(AppError::Internal(_))
    ));
    // `requested` has no outcome reason; each reason pins exactly one non-requested status.
    assert!(ALL_OUTCOMES
        .iter()
        .all(|r| r.intent_status() != IntentStatus::Requested));
}

#[tokio::test]
#[serial]
async fn enums_agree_with_db_checks_hooks_finders_and_truncate() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;

    let admin = create_admin(ctx, "admin-fbk@example.test").await;
    let s1 = create_user(ctx, "s1-fbk@example.test", TEST_PASSWORD, true).await;
    let s2 = create_user(ctx, "s2-fbk@example.test", TEST_PASSWORD, true).await;
    let s3 = create_user(ctx, "s3-fbk@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[("status", "'published'"), ("published_at", "now()")],
    ))
    .await
    .unwrap();
    let event = events::Entity::find().one(db).await.unwrap().unwrap();

    let sub1 = speaker_submission(ctx, event.id, s1.id, "Topic one").await;
    let sub2 = speaker_submission(ctx, event.id, s2.id, "Topic two").await;
    let sub3 = speaker_submission(ctx, event.id, s3.id, "Topic three (none)").await;

    // Insert hook: pid is regenerated as a v4 UUID; DB defaults give a `requested` intent.
    let caller_pid = Uuid::nil();
    let fb1 = ActiveModel {
        pid: Set(caller_pid),
        submission_id: Set(sub1.id),
        attendee_reason: Set("Fallback attendee reason text".to_string()),
        ..Default::default()
    }
    .insert(db)
    .await
    .unwrap();
    assert_ne!(fb1.pid, caller_pid);
    assert_eq!(fb1.pid.get_version_num(), 4);
    assert_eq!(
        fb1.intent_status.parse::<IntentStatus>().unwrap(),
        IntentStatus::Requested
    );
    assert!(fb1.outcome_reason.is_none() && fb1.resolved_at.is_none());
    assert!(fb1.activated_participation_id.is_none());
    let fb2 = fallback_for(ctx, sub2.id).await;

    // Update hook advances `updated_at` and preserves `pid`.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let mut active = fb1.clone().into_active_model();
    active.attendee_reason = Set("Edited fallback attendee reason".to_string());
    let updated = active.update(db).await.unwrap();
    assert_eq!(updated.pid, fb1.pid);
    assert!(updated.updated_at > fb1.updated_at);
    assert_eq!(updated.requested_at, fb1.requested_at);

    // Every enum value is accepted by the DB CHECK in its own status, and only there.
    for reason in ALL_OUTCOMES {
        let status = reason.intent_status();
        let activated = if status == IntentStatus::Activated {
            // `activated_participation_id` is required exactly when `activated`.
            sub1.participation_id.to_string()
        } else {
            "NULL".to_string()
        };
        db.execute_unprepared(&format!(
            "UPDATE speaker_submission_fallbacks SET intent_status = '{}', outcome_reason = '{}', \
                    resolved_at = now(), activated_participation_id = {activated} WHERE id = {}",
            status.as_str(),
            reason.as_str(),
            fb2.id
        ))
        .await
        .unwrap_or_else(|e| panic!("{status:?}/{reason:?} rejected by DB: {e}"));
        let other = if status == IntentStatus::Cancelled {
            IntentStatus::Unavailable
        } else {
            IntentStatus::Cancelled
        };
        let err = db
            .execute_unprepared(&format!(
                "UPDATE speaker_submission_fallbacks SET intent_status = '{}', outcome_reason = '{}', \
                        resolved_at = now(), activated_participation_id = NULL WHERE id = {}",
                other.as_str(),
                reason.as_str(),
                fb2.id
            ))
            .await
            .expect_err("mismatched status/outcome must be rejected");
        assert_eq!(db_sqlstate(&err).as_deref(), Some("23514"));
    }
    // Leave fb2 as an unresolved `requested` row again for the finders below.
    db.execute_unprepared(&format!(
        "UPDATE speaker_submission_fallbacks SET intent_status = 'requested', outcome_reason = NULL, \
                resolved_at = NULL, activated_participation_id = NULL WHERE id = {}",
        fb2.id
    ))
    .await
    .unwrap();

    // Finders and batch loader.
    assert_eq!(
        FallbackModel::find_by_submission_id(db, sub1.id)
            .await
            .unwrap()
            .map(|f| f.id),
        Some(fb1.id)
    );
    assert!(FallbackModel::find_by_submission_id(db, sub3.id)
        .await
        .unwrap()
        .is_none());
    let map = FallbackModel::find_map_by_submission_ids(db, &[sub1.id, sub2.id, sub3.id, 999_999])
        .await
        .unwrap();
    assert_eq!(map.len(), 2);
    assert_eq!(map.get(&sub1.id).map(|f| f.id), Some(fb1.id));
    assert_eq!(map.get(&sub2.id).map(|f| f.id), Some(fb2.id));
    assert!(!map.contains_key(&sub3.id));
    assert!(FallbackModel::find_map_by_submission_ids(db, &[])
        .await
        .unwrap()
        .is_empty());

    // `find_by_submission_id_for_update` holds a row lock until the transaction ends.
    let tx = db.begin().await.unwrap();
    let locked = FallbackModel::find_by_submission_id_for_update(&tx, sub1.id)
        .await
        .unwrap()
        .expect("fallback row locked");
    assert_eq!(locked.id, fb1.id);
    assert!(
        FallbackModel::find_by_submission_id_for_update(&tx, sub3.id)
            .await
            .unwrap()
            .is_none()
    );
    let probe = db.begin().await.unwrap();
    let err = probe
        .execute_unprepared(&format!(
            "SELECT 1 FROM speaker_submission_fallbacks WHERE id = {} FOR UPDATE NOWAIT",
            fb1.id
        ))
        .await
        .unwrap_err();
    assert_eq!(db_sqlstate(&err).as_deref(), Some("55P03"));
    probe.rollback().await.unwrap();
    // A different row is not blocked.
    let probe = db.begin().await.unwrap();
    probe
        .execute_unprepared(&format!(
            "SELECT 1 FROM speaker_submission_fallbacks WHERE id = {} FOR UPDATE NOWAIT",
            fb2.id
        ))
        .await
        .expect("unrelated fallback row is not locked");
    probe.rollback().await.unwrap();
    tx.commit().await.unwrap();

    // `App::truncate` deletes fallbacks before speaker_submissions / event_participations.
    App::truncate(ctx)
        .await
        .expect("App::truncate deletes speaker_submission_fallbacks before parent tables");
    assert!(Entity::find().all(db).await.unwrap().is_empty());
    assert!(speaker_submissions::Entity::find()
        .all(db)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
#[serial]
async fn fallback_lifecycle_helpers_insert_update_cancel_reactivate_and_resolve() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let db = &ctx.db;

    let admin = create_admin(ctx, "admin-fbk-helpers@example.test").await;
    let spk1 = create_user(ctx, "s1-fbk-helpers@example.test", TEST_PASSWORD, true).await;
    let spk2 = create_user(ctx, "s2-fbk-helpers@example.test", TEST_PASSWORD, true).await;
    db.execute_unprepared(&event_insert_sql(
        admin.id,
        &[("status", "'published'"), ("published_at", "now()")],
    ))
    .await
    .unwrap();
    let event = events::Entity::find().one(db).await.unwrap().unwrap();
    let sub1 = speaker_submission(ctx, event.id, spk1.id, "Fallback Helper Topic 1").await;
    let sub2 = speaker_submission(ctx, event.id, spk2.id, "Fallback Helper Topic 2").await;

    let tx = db.begin().await.unwrap();

    // 1. insert_requested -> update_reason -> resolve_if_requested (UserUnchecked) -> no-op when non-requested -> reactivate_cancelled
    let fb1 = FallbackModel::insert_requested(
        &tx,
        sub1.id,
        "Initial reason to attend as attendee if talk is not selected".to_string(),
    )
    .await
    .unwrap();
    assert_eq!(fb1.submission_id, sub1.id);
    assert_eq!(fb1.intent_status, IntentStatus::Requested.as_str());
    assert!(fb1.outcome_reason.is_none());
    assert!(fb1.resolved_at.is_none());

    tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    let fb1_edited = fb1
        .clone()
        .into_active_model()
        .update_reason(
            &tx,
            "Updated reason preserving original requested_at timestamp".to_string(),
        )
        .await
        .unwrap();
    assert_eq!(fb1_edited.requested_at, fb1.requested_at);
    assert!(fb1_edited.updated_at > fb1.updated_at);
    assert_eq!(
        fb1_edited.attendee_reason,
        "Updated reason preserving original requested_at timestamp"
    );

    let fb1_cancelled =
        FallbackModel::resolve_if_requested(&tx, Some(fb1_edited), OutcomeReason::UserUnchecked)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(
        fb1_cancelled.intent_status,
        IntentStatus::Cancelled.as_str()
    );
    assert_eq!(
        fb1_cancelled.outcome_reason.as_deref(),
        Some(OutcomeReason::UserUnchecked.as_str())
    );
    assert!(fb1_cancelled.resolved_at.is_some());

    // resolve_if_requested leaves non-requested and None untouched
    let untouched = FallbackModel::resolve_if_requested(
        &tx,
        Some(fb1_cancelled.clone()),
        OutcomeReason::SpeakerApproved,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(untouched.intent_status, IntentStatus::Cancelled.as_str());
    assert_eq!(
        untouched.outcome_reason.as_deref(),
        Some(OutcomeReason::UserUnchecked.as_str())
    );
    assert!(
        FallbackModel::resolve_if_requested(&tx, None, OutcomeReason::SpeakerWithdrawn)
            .await
            .unwrap()
            .is_none()
    );

    tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    let fb1_reactivated = untouched
        .into_active_model()
        .reactivate_cancelled(&tx, "Re-opted back in before deadline".to_string())
        .await
        .unwrap();
    assert_eq!(
        fb1_reactivated.intent_status,
        IntentStatus::Requested.as_str()
    );
    assert!(fb1_reactivated.outcome_reason.is_none());
    assert!(fb1_reactivated.resolved_at.is_none());
    assert!(fb1_reactivated.activated_participation_id.is_none());
    assert!(fb1_reactivated.requested_at > fb1.requested_at);
    assert_eq!(
        fb1_reactivated.attendee_reason,
        "Re-opted back in before deadline"
    );

    // 2. resolve_with_outcome handles Activated with activated_participation_id
    let fb2 = FallbackModel::insert_requested(
        &tx,
        sub2.id,
        "Backup attendee request for activation test".to_string(),
    )
    .await
    .unwrap();
    // Terminate the speaker participation first so `uq_event_participations_active` permits the
    // activated attendee row for the same `(event_id, user_id)`.
    event_participations::Entity::find_by_id(sub2.participation_id)
        .one(&tx)
        .await
        .unwrap()
        .unwrap()
        .into_active_model()
        .mark_speaker_rejected(&tx, chrono::Utc::now().fixed_offset())
        .await
        .unwrap();
    let attendee_part = event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        user_id: Set(spk2.id),
        participation_type: Set("attendee".to_string()),
        status: Set("pending".to_string()),
        registered_at: Set(chrono::Utc::now().fixed_offset()),
        ..Default::default()
    }
    .insert(&tx)
    .await
    .unwrap();
    let fb2_activated = fb2
        .into_active_model()
        .resolve_with_outcome(&tx, OutcomeReason::CreatedPending, Some(attendee_part.id))
        .await
        .unwrap();
    assert_eq!(
        fb2_activated.intent_status,
        IntentStatus::Activated.as_str()
    );
    assert_eq!(
        fb2_activated.outcome_reason.as_deref(),
        Some(OutcomeReason::CreatedPending.as_str())
    );
    assert_eq!(
        fb2_activated.activated_participation_id,
        Some(attendee_part.id)
    );
    assert!(fb2_activated.resolved_at.is_some());

    tx.commit().await.unwrap();
    App::truncate(ctx).await.unwrap();
}
