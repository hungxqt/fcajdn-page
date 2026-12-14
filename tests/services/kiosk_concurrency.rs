//! Multi-station kiosk check-in concurrency & offline sync reconciliation tests (`P3-F02-T11`).

use std::sync::Arc;

use chrono::{SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{event_check_ins, event_participations},
        event_check_ins::{
            CheckInMethod, Model as CheckInModel, SyncCheckInItemInput, SyncOutcomeKind,
        },
        event_tickets::Model as TicketModel,
    },
    services::participation,
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{create_admin, create_user, insert_event, row, TEST_PASSWORD};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn multi_station_kiosk_check_in_race_and_offline_sync_reconciliation() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;

    let station1 = create_admin(ctx, "kiosk-st1@example.test").await;
    let station2 = create_admin(ctx, "kiosk-st2@example.test").await;

    for round in 0..4 {
        let guest = create_user(
            ctx,
            &format!("kiosk-race-guest-{round}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let event_pid_str = insert_event(
            ctx,
            station1.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '150 minutes'"),
                ("capacity", "30"),
            ],
        )
        .await;
        let ev = row(ctx, &event_pid_str).await;

        let (part, _, _) = participation::apply(
            ctx,
            &guest.to_actor().unwrap(),
            &event_pid_str,
            "Multi-station kiosk check-in concurrency.",
        )
        .await
        .unwrap();
        participation::approve(
            ctx,
            &station1.to_actor().unwrap(),
            &part.pid.to_string(),
            None,
        )
        .await
        .unwrap();

        let part_row = event_participations::Entity::find_by_id(part.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let ticket = TicketModel::find_by_participation_id(&ctx.db, part_row.id)
            .await
            .unwrap()
            .unwrap();

        let barrier = Arc::new(Barrier::new(2));

        let b1 = barrier.clone();
        let db1 = ctx.db.clone();
        let act1 = station1.to_actor().unwrap();
        let tv1 = station1.token_version;
        let ev_pid = ev.pid;
        let code1 = ticket.ticket_code.clone();
        let h1 = tokio::spawn(async move {
            b1.wait().await;
            CheckInModel::admit_for_view(&db1, &act1, tv1, ev_pid, &code1, CheckInMethod::Qr).await
        });

        let b2 = barrier.clone();
        let db2 = ctx.db.clone();
        let act2 = station2.to_actor().unwrap();
        let tv2 = station2.token_version;
        let part_pid = part_row.pid;
        let h2 = tokio::spawn(async move {
            b2.wait().await;
            CheckInModel::admit_participation_for_view(&db2, &act2, tv2, ev_pid, part_pid).await
        });

        let r1 = h1.await.unwrap().expect("station 1 admit succeeds");
        let r2 = h2.await.unwrap().expect("station 2 admit succeeds");
        let new_count = usize::from(r1.outcome.is_new()) + usize::from(r2.outcome.is_new());
        assert_eq!(
            new_count, 1,
            "uq_event_check_ins_person allows only one new check-in"
        );
        assert_eq!(
            r1.outcome.model().checked_in_at,
            r2.outcome.model().checked_in_at
        );

        let persisted = event_check_ins::Entity::find()
            .filter(event_check_ins::Column::EventId.eq(ev.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(persisted.len(), 1);

        // Station 3 offline outbox syncs the same ticket -> idempotently reconciles as AlreadyCheckedIn.
        let sync = CheckInModel::sync_batch_at(
            &ctx.db,
            &station1.to_actor().unwrap(),
            station1.token_version,
            ev.pid,
            vec![SyncCheckInItemInput {
                ticket_id: ticket.ticket_code.clone(),
                method: CheckInMethod::Qr,
                scanned_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            }],
            Utc::now(),
        )
        .await
        .unwrap();
        assert_eq!(sync.checked_in_count, 0);
        assert_eq!(sync.already_checked_in_count, 1);
        assert_eq!(sync.conflict_count, 0);
        assert_eq!(sync.results[0].outcome, SyncOutcomeKind::AlreadyCheckedIn);
    }
}
