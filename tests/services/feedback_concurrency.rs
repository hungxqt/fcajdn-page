//! Concurrency tests for `feedback::upsert_event_feedback` (`API-79`) and
//! `feedback::upsert_session_feedback` (`API-80`) (Plan 5 Task 2).

use std::sync::Arc;

use event_platform::{
    app::App,
    models::_entities::{event_feedbacks, speaker_session_feedbacks},
    services::{
        feedback, participation,
        speaker_submissions::{self, NewProposalInput},
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{create_admin, create_user, execute, insert_event, row, TEST_PASSWORD};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn parallel_event_and_session_feedback_upserts_never_500_and_preserve_single_row() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;

    let admin = create_admin(ctx, "fb-race-admin@example.test").await;
    let attendee = create_user(ctx, "fb-race-att@example.test", TEST_PASSWORD, true).await;
    let speaker = create_user(ctx, "fb-race-spk@example.test", TEST_PASSWORD, true).await;

    // Seed future event so apply/approve/submit/approve succeed, then shift into completed past window.
    let event_pid_str = insert_event(
        ctx,
        admin.id,
        "published",
        &[("capacity", "20"), ("speaker_applications_enabled", "true")],
    )
    .await;
    let ev = row(ctx, &event_pid_str).await;

    let (att_part, _, _) = participation::apply(
        ctx,
        &attendee.to_actor().unwrap(),
        &event_pid_str,
        "Joining concurrent feedback test.",
    )
    .await
    .unwrap();
    participation::approve(
        ctx,
        &admin.to_actor().unwrap(),
        &att_part.pid.to_string(),
        None,
    )
    .await
    .unwrap();

    let (sub, _, _, _) = speaker_submissions::submit_proposal(
        ctx,
        &speaker.to_actor().unwrap(),
        &event_pid_str,
        NewProposalInput {
            topic_title: "Concurrent Upserts in PostgreSQL".to_string(),
            topic_description: Some("Deep dive into ON CONFLICT DO UPDATE.".to_string()),
            speaker_bio: Some("Rust engineer".to_string()),
            tags: vec!["postgres".to_string()],
            estimated_duration_minutes: Some(30),
            notes_to_admin: None,
            apply_as_attendee: None,
            attendee_reason: None,
            speaker_share_slides: None,
            speaker_allow_public_slides: None,
            save_as_default_bio: None,
            topic_request_id: None,
        },
    )
    .await
    .unwrap();
    speaker_submissions::admin_approve(ctx, &admin.to_actor().unwrap(), &sub.pid.to_string(), None)
        .await
        .unwrap();

    execute(
        ctx,
        "UPDATE events \
            SET status = 'completed', \
                completed_at = now(), \
                starts_at = now() - interval '4 hours', \
                ends_at = now() - interval '2 hours' \
          WHERE id = $1",
        vec![ev.id.into()],
    )
    .await;

    let att_actor = attendee.to_actor().unwrap();

    // 1. 10-way concurrent race on `upsert_event_feedback` (`API-79`).
    let barrier = Arc::new(Barrier::new(10));
    let mut handles = Vec::with_capacity(10);
    for idx in 0..10_i64 {
        let b = Arc::clone(&barrier);
        let c = ctx.clone();
        let actor = att_actor.clone();
        let ep = event_pid_str.clone();
        handles.push(tokio::spawn(async move {
            let rating = (idx % 5) + 1;
            let comment = format!("Concurrent event feedback #{idx}");
            b.wait().await;
            feedback::upsert_event_feedback(&c, &actor, &ep, rating, Some(&comment)).await
        }));
    }

    let mut inserted_count = 0_usize;
    let mut pids = Vec::with_capacity(10);
    for h in handles {
        let (model, inserted) = h
            .await
            .expect("join task")
            .expect("upsert_event_feedback must not fail");
        if inserted {
            inserted_count += 1;
        }
        pids.push(model.pid);
    }
    assert_eq!(
        inserted_count, 1,
        "exactly 1 racer must observe inserted=true (201) and 9 must observe updated (200)"
    );
    pids.dedup();
    assert_eq!(
        pids.len(),
        1,
        "all 10 racers must converge on the same row pid"
    );

    let db_event_fb_count = event_feedbacks::Entity::find()
        .filter(event_feedbacks::Column::EventId.eq(ev.id))
        .filter(event_feedbacks::Column::UserId.eq(attendee.id))
        .count(&ctx.db)
        .await
        .unwrap();
    assert_eq!(db_event_fb_count, 1);

    // 2. 10-way concurrent race on `upsert_session_feedback` (`API-80`).
    let sub_pid_str = sub.pid.to_string();
    let barrier2 = Arc::new(Barrier::new(10));
    let mut handles2 = Vec::with_capacity(10);
    for idx in 0..10_i64 {
        let b = Arc::clone(&barrier2);
        let c = ctx.clone();
        let actor = att_actor.clone();
        let ep = event_pid_str.clone();
        let sp = sub_pid_str.clone();
        handles2.push(tokio::spawn(async move {
            let rating = (idx % 5) + 1;
            let comment = format!("Concurrent session feedback #{idx}");
            b.wait().await;
            feedback::upsert_session_feedback(&c, &actor, &ep, &sp, rating, Some(&comment)).await
        }));
    }

    let mut session_inserted_count = 0_usize;
    let mut session_pids = Vec::with_capacity(10);
    for h in handles2 {
        let (model, _, inserted) = h
            .await
            .expect("join session task")
            .expect("upsert_session_feedback must not fail");
        if inserted {
            session_inserted_count += 1;
        }
        session_pids.push(model.pid);
    }
    assert_eq!(session_inserted_count, 1);
    session_pids.dedup();
    assert_eq!(session_pids.len(), 1);

    let db_session_fb_count = speaker_session_feedbacks::Entity::find()
        .filter(speaker_session_feedbacks::Column::SubmissionId.eq(sub.id))
        .filter(speaker_session_feedbacks::Column::UserId.eq(attendee.id))
        .count(&ctx.db)
        .await
        .unwrap();
    assert_eq!(db_session_fb_count, 1);
}
