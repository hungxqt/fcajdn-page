//! Concurrency and race tests for `event_check_ins::Model::admit` (Plan Task 2).

use std::sync::Arc;

use event_platform::{
    app::App,
    models::{
        _entities::{event_check_ins, event_participations},
        event_check_ins::{CheckInMethod, CheckInOutcome, Model as CheckInModel},
        event_tickets::Model as TicketModel,
    },
    services::{
        admin_users, events as event_service, participation,
        speaker_submissions::{self, NewProposalInput},
    },
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{create_admin, create_user, insert_event, row, TEST_PASSWORD};

async fn create_open_event_for_races(ctx: &AppContext, created_by: i64) -> (uuid::Uuid, String) {
    //Note: `starts_at` is 30 minutes in the future so:
    //  1) Check-in window `[starts_at - 2h, ends_at)` IS ALREADY OPEN (`now > starts_at - 2h`), AND
    //  2) `events::cancel`, `participation::cancel_with_application`, and
    //     `speaker_submissions::withdraw_proposal` (`now < starts_at`) ARE ALSO ALLOWED!
    let pid_str = insert_event(
        ctx,
        created_by,
        "published",
        &[
            ("starts_at", "now() + interval '30 minutes'"),
            ("ends_at", "now() + interval '150 minutes'"),
            ("capacity", "20"),
        ],
    )
    .await;
    let ev = row(ctx, &pid_str).await;
    (ev.pid, pid_str)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn check_in_concurrent_qr_and_manual() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let admin1 = create_admin(ctx, "race-a1@example.test").await;
    let admin2 = create_admin(ctx, "race-a2@example.test").await;

    for round in 0..6 {
        let attendee = create_user(
            ctx,
            &format!("race-att-{round}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let (event_pid, event_pid_str) = create_open_event_for_races(ctx, admin1.id).await;
        let (part, _, _) = participation::apply(
            ctx,
            &attendee.to_actor().unwrap(),
            &event_pid_str,
            "Concurrent QR and manual check-in test.",
        )
        .await
        .unwrap();
        participation::approve(
            ctx,
            &admin1.to_actor().unwrap(),
            &part.pid.to_string(),
            None,
        )
        .await
        .unwrap();
        let ticket = TicketModel::find_by_participation_id(&ctx.db, part.id)
            .await
            .unwrap()
            .unwrap();
        let event_before = row(ctx, &event_pid_str).await;

        let barrier = Arc::new(Barrier::new(2));
        let b1 = barrier.clone();
        let db1 = ctx.db.clone();
        let act1 = admin1.to_actor().unwrap();
        let tv1 = admin1.token_version;
        let code1 = ticket.ticket_code.clone();
        let h1 = tokio::spawn(async move {
            b1.wait().await;
            CheckInModel::admit(&db1, &act1, tv1, event_pid, &code1, CheckInMethod::Qr).await
        });

        let b2 = barrier.clone();
        let db2 = ctx.db.clone();
        let act2 = admin2.to_actor().unwrap();
        let tv2 = admin2.token_version;
        let code2 = ticket.ticket_code.clone();
        let h2 = tokio::spawn(async move {
            b2.wait().await;
            CheckInModel::admit(&db2, &act2, tv2, event_pid, &code2, CheckInMethod::Manual).await
        });

        let o1 = h1.await.unwrap().expect("qr check-in must not error");
        let o2 = h2.await.unwrap().expect("manual check-in must not error");

        let new_count = usize::from(o1.is_new()) + usize::from(o2.is_new());
        assert_eq!(
            new_count, 1,
            "exactly one CheckedIn and one AlreadyCheckedIn: {o1:?} vs {o2:?}"
        );

        let (first_receipt, retry_receipt) = match (&o1, &o2) {
            (CheckInOutcome::CheckedIn(w), CheckInOutcome::AlreadyCheckedIn(l))
            | (CheckInOutcome::AlreadyCheckedIn(l), CheckInOutcome::CheckedIn(w)) => (w, l),
            _ => unreachable!(),
        };

        let persisted_rows = event_check_ins::Entity::find()
            .filter(event_check_ins::Column::EventId.eq(event_before.id))
            .all(&ctx.db)
            .await
            .unwrap();
        let event_after = row(ctx, &event_pid_str).await;

        assert_eq!(persisted_rows.len(), 1);
        assert_eq!(first_receipt.checked_in_at, retry_receipt.checked_in_at);
        assert_eq!(first_receipt.checked_in_by, retry_receipt.checked_in_by);
        assert_eq!(first_receipt.method, retry_receipt.method);
        assert_eq!(event_before.registered_count, event_after.registered_count);
        assert_eq!(
            event_before.approved_speaker_count,
            event_after.approved_speaker_count
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn check_in_vs_event_cancel() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "evc-admin@example.test").await;

    for round in 0..6 {
        let u = create_user(
            ctx,
            &format!("evc-u-{round}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let (event_pid, event_pid_str) = create_open_event_for_races(ctx, admin.id).await;
        let (part, _, _) = participation::apply(
            ctx,
            &u.to_actor().unwrap(),
            &event_pid_str,
            "Attendee racing event cancellation.",
        )
        .await
        .unwrap();
        participation::approve(ctx, &admin.to_actor().unwrap(), &part.pid.to_string(), None)
            .await
            .unwrap();
        let ticket = TicketModel::find_by_participation_id(&ctx.db, part.id)
            .await
            .unwrap()
            .unwrap();
        let ev_id = row(ctx, &event_pid_str).await.id;

        let barrier = Arc::new(Barrier::new(2));
        let b1 = barrier.clone();
        let db1 = ctx.db.clone();
        let act1 = admin.to_actor().unwrap();
        let tv1 = admin.token_version;
        let code1 = ticket.ticket_code.clone();
        let h_admit = tokio::spawn(async move {
            b1.wait().await;
            CheckInModel::admit(&db1, &act1, tv1, event_pid, &code1, CheckInMethod::Qr).await
        });

        let b2 = barrier.clone();
        let ctx2 = ctx.clone();
        let act2 = admin.to_actor().unwrap();
        let pid2 = event_pid_str.clone();
        let h_cancel = tokio::spawn(async move {
            b2.wait().await;
            event_service::cancel(&ctx2, &act2, &pid2, "Venue flooded".to_string()).await
        });

        let admit_res = h_admit.await.unwrap();
        let cancel_res = h_cancel.await.unwrap();
        assert!(
            cancel_res.is_ok(),
            "event cancel must succeed: {cancel_res:?}"
        );

        let rows = event_check_ins::Entity::find()
            .filter(event_check_ins::Column::EventId.eq(ev_id))
            .all(&ctx.db)
            .await
            .unwrap();
        match admit_res {
            Ok(CheckInOutcome::CheckedIn(_)) => {
                // Check-in serialized BEFORE cancellation; historical check-in survives event cancel!
                assert_eq!(rows.len(), 1);
            }
            Err(err) => {
                // Cancellation committed first -> check-in blocked with `check_in_unavailable`!
                assert_eq!(err.code(), "check_in_unavailable", "{err:?}");
                assert_eq!(rows.len(), 0);
            }
            other => panic!("unexpected outcome: {other:?}"),
        }

        // Subsequent check-in after cancellation committed ALWAYS fails!
        let after_err = CheckInModel::admit(
            &ctx.db,
            &admin.to_actor().unwrap(),
            admin.token_version,
            event_pid,
            &ticket.ticket_code,
            CheckInMethod::Manual,
        )
        .await
        .unwrap_err();
        assert_eq!(after_err.code(), "check_in_unavailable");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn check_in_vs_participation_cancel_or_withdraw() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "pcw-admin@example.test").await;

    for round in 0..4 {
        let att = create_user(
            ctx,
            &format!("pcw-att-{round}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let spk = create_user(
            ctx,
            &format!("pcw-spk-{round}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let (event_pid, event_pid_str) = create_open_event_for_races(ctx, admin.id).await;

        // Attendee cancel vs check-in
        let (att_part, _, _) = participation::apply(
            ctx,
            &att.to_actor().unwrap(),
            &event_pid_str,
            "Attendee racing own cancellation.",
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
        let att_ticket = TicketModel::find_by_participation_id(&ctx.db, att_part.id)
            .await
            .unwrap()
            .unwrap();

        let barrier = Arc::new(Barrier::new(2));
        let b1 = barrier.clone();
        let db1 = ctx.db.clone();
        let act_admin = admin.to_actor().unwrap();
        let tv = admin.token_version;
        let code = att_ticket.ticket_code.clone();
        let h_admit = tokio::spawn(async move {
            b1.wait().await;
            CheckInModel::admit(&db1, &act_admin, tv, event_pid, &code, CheckInMethod::Qr).await
        });

        let b2 = barrier.clone();
        let ctx2 = ctx.clone();
        let act_att = att.to_actor().unwrap();
        let reg_pid = att_part.pid.to_string();
        let h_cancel = tokio::spawn(async move {
            b2.wait().await;
            participation::cancel_with_application(&ctx2, &act_att, &reg_pid).await
        });

        let admit_res = h_admit.await.unwrap();
        let cancel_res = h_cancel.await.unwrap();
        // Exactly one side wins (BUG-03): a committed check-in blocks the cancellation with
        // `attendee_already_checked_in`; a committed cancellation blocks the check-in.
        match (&admit_res, &cancel_res) {
            (Ok(_), Err(e)) => assert_eq!(e.code(), "attendee_already_checked_in"),
            (Err(e), Ok(_)) => assert_eq!(e.code(), "participation_ineligible"),
            other => panic!("check-in vs cancel must have one winner: {other:?}"),
        }
        if admit_res.is_ok() {
            // Checked in: the registration stays and a repeated scan is idempotent.
            let reloaded = event_participations::Entity::find_by_id(att_part.id)
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(reloaded.status, "registered");
        } else {
            // Once cancelled, any subsequent admission attempt MUST fail!
            let post_cancel = CheckInModel::admit(
                &ctx.db,
                &admin.to_actor().unwrap(),
                admin.token_version,
                event_pid,
                &att_ticket.ticket_code,
                CheckInMethod::Manual,
            )
            .await
            .unwrap_err();
            assert_eq!(post_cancel.code(), "participation_ineligible");
        }

        // Speaker withdraw vs check-in
        let (sub, spk_part, _, _) = speaker_submissions::submit_proposal(
            ctx,
            &spk.to_actor().unwrap(),
            &event_pid_str,
            NewProposalInput {
                topic_title: "Speaker racing withdrawal".to_string(),
                topic_description: None,
                speaker_bio: None,
                tags: vec![],
                estimated_duration_minutes: None,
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
        speaker_submissions::admin_approve(
            ctx,
            &admin.to_actor().unwrap(),
            &sub.pid.to_string(),
            None,
        )
        .await
        .unwrap();
        let spk_ticket = TicketModel::find_by_participation_id(&ctx.db, spk_part.id)
            .await
            .unwrap()
            .unwrap();

        let barrier_s = Arc::new(Barrier::new(2));
        let bs1 = barrier_s.clone();
        let dbs1 = ctx.db.clone();
        let act_admin2 = admin.to_actor().unwrap();
        let spk_code = spk_ticket.ticket_code.clone();
        let hs_admit = tokio::spawn(async move {
            bs1.wait().await;
            CheckInModel::admit(
                &dbs1,
                &act_admin2,
                tv,
                event_pid,
                &spk_code,
                CheckInMethod::Qr,
            )
            .await
        });

        let bs2 = barrier_s.clone();
        let ctxs2 = ctx.clone();
        let act_spk = spk.to_actor().unwrap();
        let sub_pid = sub.pid.to_string();
        let hs_wd = tokio::spawn(async move {
            bs2.wait().await;
            speaker_submissions::withdraw_proposal(&ctxs2, &act_spk, &sub_pid).await
        });

        let spk_admit_res = hs_admit.await.unwrap();
        let wd_res = hs_wd.await.unwrap();
        match (&spk_admit_res, &wd_res) {
            (Ok(_), Err(e)) => assert_eq!(e.code(), "attendee_already_checked_in"),
            (Err(e), Ok(_)) => assert_eq!(e.code(), "participation_ineligible"),
            other => panic!("check-in vs withdraw must have one winner: {other:?}"),
        }
        let reloaded_spk_part = event_participations::Entity::find_by_id(spk_part.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        if spk_admit_res.is_ok() {
            assert_eq!(reloaded_spk_part.status, "approved");
            continue;
        }
        let post_wd = CheckInModel::admit(
            &ctx.db,
            &admin.to_actor().unwrap(),
            admin.token_version,
            event_pid,
            &spk_ticket.ticket_code,
            CheckInMethod::Manual,
        )
        .await
        .unwrap_err();
        assert_eq!(post_wd.code(), "participation_ineligible");
        assert_eq!(reloaded_spk_part.status, "withdrawn");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn check_in_vs_user_suspension() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "usp-admin@example.test").await;
    let admin2 = create_admin(ctx, "usp-admin2@example.test").await;

    for round in 0..5 {
        let u = create_user(
            ctx,
            &format!("usp-u-{round}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let (event_pid, event_pid_str) = create_open_event_for_races(ctx, admin.id).await;
        let (part, _, _) = participation::apply(
            ctx,
            &u.to_actor().unwrap(),
            &event_pid_str,
            "Attendee racing user suspension.",
        )
        .await
        .unwrap();
        participation::approve(ctx, &admin.to_actor().unwrap(), &part.pid.to_string(), None)
            .await
            .unwrap();
        let ticket = TicketModel::find_by_participation_id(&ctx.db, part.id)
            .await
            .unwrap()
            .unwrap();

        let barrier = Arc::new(Barrier::new(2));
        let b1 = barrier.clone();
        let db1 = ctx.db.clone();
        let act1 = admin.to_actor().unwrap();
        let tv1 = admin.token_version;
        let code1 = ticket.ticket_code.clone();
        let h_admit = tokio::spawn(async move {
            b1.wait().await;
            CheckInModel::admit(&db1, &act1, tv1, event_pid, &code1, CheckInMethod::Qr).await
        });

        let b2 = barrier.clone();
        let ctx2 = ctx.clone();
        let act2 = admin2.to_actor().unwrap();
        let u_pid = u.pid.to_string();
        let h_susp = tokio::spawn(async move {
            b2.wait().await;
            admin_users::suspend(&ctx2, &act2, &u_pid, "Suspended at door".to_string()).await
        });

        let admit_res = h_admit.await.unwrap();
        h_susp.await.unwrap().expect("suspend must succeed");
        if let Err(err) = &admit_res {
            assert_eq!(err.code(), "participant_suspended", "{err:?}");
        }

        // Once suspended, admission MUST be rejected with `participant_suspended`!
        let post_susp = CheckInModel::admit(
            &ctx.db,
            &admin.to_actor().unwrap(),
            admin.token_version,
            event_pid,
            &ticket.ticket_code,
            CheckInMethod::Manual,
        )
        .await
        .unwrap_err();
        assert_eq!(post_susp.code(), "participant_suspended");
    }
}
