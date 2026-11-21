//! Cutover-safe & unscanned-event-safe attendance insight model tests (Plan 4 Task 1).

use chrono::{Duration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{event_participations, users},
        event_check_ins::{
            CheckInMethod, Model as CheckInModel, UserAttendanceOutcome,
            UserAttendanceOutcomeFilter, UserAttendanceSummary,
        },
        event_tickets::Model as TicketModel,
    },
    services::begin_locking_tx,
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, registration_insert_sql, row, TEST_PASSWORD,
};

async fn seed_participation(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
    with_ticket: bool,
) -> (event_participations::Model, Option<TicketModel>) {
    let ptype_sql = format!("'{participation_type}'");
    let initial_status = if participation_type == "attendee" {
        "'registered'"
    } else {
        "'approved'"
    };
    let sql = format!(
        "{} RETURNING pid::text AS pid",
        registration_insert_sql(
            event_id,
            user_id,
            &[
                ("participation_type", ptype_sql.as_str()),
                ("status", initial_status),
            ],
        )
    );
    let rec = ctx
        .db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("insert participation query")
        .expect("returned participation pid");
    let pid = Uuid::parse_str(&rec.try_get::<String>("", "pid").expect("pid col")).expect("uuid");
    let part = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await
        .expect("find part")
        .expect("part row");

    let ticket = if with_ticket {
        let tx = begin_locking_tx(&ctx.db).await.expect("tx");
        let t = TicketModel::issue_in_tx(&tx, &part)
            .await
            .expect("issue ticket");
        tx.commit().await.expect("commit");
        Some(t)
    } else {
        None
    };

    if (participation_type == "attendee" && status != "registered")
        || (participation_type == "speaker" && status != "approved")
    {
        let cancelled = if matches!(status, "cancelled" | "withdrawn") {
            "now()"
        } else {
            "NULL"
        };
        execute(
            ctx,
            &format!(
                "UPDATE event_participations SET status = $1, capacity_source = NULL, cancelled_at = {cancelled} WHERE id = $2"
            ),
            vec![status.into(), part.id.into()],
        )
        .await;
    }

    let refreshed = event_participations::Entity::find_by_id(part.id)
        .one(&ctx.db)
        .await
        .expect("reload part")
        .expect("part exists");
    (refreshed, ticket)
}

async fn insert_raw_check_in(
    ctx: &AppContext,
    event_id: i64,
    ticket_id: i64,
    user_id: i64,
    admin_id: i64,
    method: CheckInMethod,
    checked_in_offset_minutes: i64,
) {
    let ts = (Utc::now() + Duration::minutes(checked_in_offset_minutes)).fixed_offset();
    execute(
        ctx,
        "INSERT INTO event_check_ins (pid, event_id, ticket_id, user_id, checked_in_by, method, checked_in_at) \
         VALUES (gen_random_uuid(), $1, $2, $3, $4, $5, $6)",
        vec![
            event_id.into(),
            ticket_id.into(),
            user_id.into(),
            admin_id.into(),
            method.as_str().into(),
            ts.into(),
        ],
    )
    .await;
}

#[tokio::test]
#[serial]
async fn batch_summaries_and_history_respect_cutover_and_unscanned_event_rules() {
    let boot = boot_test::<App>().await.expect("boot_test");
    let ctx = &boot.app_context;
    {
        let admin: users::Model = create_admin(ctx, "ins-admin@example.test").await;
        let user_a = create_user(ctx, "ins-a@example.test", TEST_PASSWORD, true).await;
        let user_b = create_user(ctx, "ins-b@example.test", TEST_PASSWORD, true).await;
        let user_c = create_user(ctx, "ins-c@example.test", TEST_PASSWORD, true).await;
        let user_d = create_user(ctx, "ins-d@example.test", TEST_PASSWORD, true).await;
        let user_e = create_user(ctx, "ins-e@example.test", TEST_PASSWORD, true).await;
        let brand_new = create_user(ctx, "ins-new@example.test", TEST_PASSWORD, true).await;
        let pre_cutover_scanned =
            create_user(ctx, "ins-pre-helper@example.test", TEST_PASSWORD, true).await;

        // 1. Pre-cutover completed event: user_b has `attendee/registered` WITHOUT `event_tickets` row,
        // even though another participant on the same event has a synthetic ticket + check-in.
        let ev_pre_pid = insert_event(
            ctx,
            admin.id,
            "completed",
            &[
                ("starts_at", "now() - interval '10 days'"),
                ("ends_at", "now() - interval '10 days' + interval '2 hours'"),
                ("registered_count", "2"),
            ],
        )
        .await;
        let ev_pre = row(ctx, &ev_pre_pid).await;
        let _ =
            seed_participation(ctx, ev_pre.id, user_b.id, "attendee", "registered", false).await;
        let (_, helper_ticket) = seed_participation(
            ctx,
            ev_pre.id,
            pre_cutover_scanned.id,
            "attendee",
            "registered",
            true,
        )
        .await;
        insert_raw_check_in(
            ctx,
            ev_pre.id,
            helper_ticket.expect("ticket").id,
            pre_cutover_scanned.id,
            admin.id,
            CheckInMethod::Qr,
            -14_400,
        )
        .await;

        let pre_map = CheckInModel::batch_user_attendance_summaries(&ctx.db, &[user_b.id])
            .await
            .expect("pre_map");
        assert_eq!(
            pre_map.get(&user_b.id).copied().unwrap_or_default(),
            UserAttendanceSummary::default(),
            "pre-cutover registration without ticket must never count as tracked or no-show"
        );

        // 2. Unscanned / online completed event: user_b has `attendee/registered` WITH `event_tickets`,
        // but ZERO `event_check_ins` rows exist on the entire event.
        let ev_online_pid = insert_event(
            ctx,
            admin.id,
            "completed",
            &[
                ("starts_at", "now() - interval '7 days'"),
                ("ends_at", "now() - interval '7 days' + interval '2 hours'"),
                ("registered_count", "1"),
            ],
        )
        .await;
        let ev_online = row(ctx, &ev_online_pid).await;
        let _ =
            seed_participation(ctx, ev_online.id, user_b.id, "attendee", "registered", true).await;

        let online_map = CheckInModel::batch_user_attendance_summaries(&ctx.db, &[user_b.id])
            .await
            .expect("online_map");
        assert_eq!(
            online_map.get(&user_b.id).copied().unwrap_or_default(),
            UserAttendanceSummary::default(),
            "unscanned/online completed event must never produce false-positive no-shows"
        );

        // 3. Tracked completed event with check-in operated:
        //    A = registered + checked in, B = registered + NOT checked in (no_show!),
        //    C = cancelled before event, D = pending attendee + approved speaker without check-in,
        //    E = speaker/approved + checked in.
        let ev_tracked_pid = insert_event(
            ctx,
            admin.id,
            "completed",
            &[
                ("starts_at", "now() - interval '3 days'"),
                ("ends_at", "now() - interval '3 days' + interval '2 hours'"),
                ("registered_count", "2"),
            ],
        )
        .await;
        let ev_tracked = row(ctx, &ev_tracked_pid).await;
        let (_, ticket_a_completed) = seed_participation(
            ctx,
            ev_tracked.id,
            user_a.id,
            "attendee",
            "registered",
            true,
        )
        .await;
        let (part_b_tracked, _) = seed_participation(
            ctx,
            ev_tracked.id,
            user_b.id,
            "attendee",
            "registered",
            true,
        )
        .await;
        let _ =
            seed_participation(ctx, ev_tracked.id, user_c.id, "attendee", "cancelled", true).await;
        let _ =
            seed_participation(ctx, ev_tracked.id, user_d.id, "attendee", "pending", false).await;
        let _ =
            seed_participation(ctx, ev_tracked.id, user_d.id, "speaker", "approved", true).await;
        let (part_e_speaker, ticket_e_speaker) =
            seed_participation(ctx, ev_tracked.id, user_e.id, "speaker", "approved", true).await;

        insert_raw_check_in(
            ctx,
            ev_tracked.id,
            ticket_a_completed.expect("ticket A").id,
            user_a.id,
            admin.id,
            CheckInMethod::Qr,
            -4_300,
        )
        .await;
        insert_raw_check_in(
            ctx,
            ev_tracked.id,
            ticket_e_speaker.expect("ticket E").id,
            user_e.id,
            admin.id,
            CheckInMethod::Manual,
            -4_290,
        )
        .await;

        // 4. Ongoing `published` event where User A already checked in and User B has not arrived yet,
        //    plus User D waitlisted: User B still has only 1 no_show (from ev_tracked), NOT 2!
        let ev_live_pid = insert_event(
            ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '15 minutes'"),
                ("ends_at", "now() + interval '135 minutes'"),
                ("registered_count", "2"),
            ],
        )
        .await;
        let ev_live = row(ctx, &ev_live_pid).await;
        let (_, ticket_a_live) =
            seed_participation(ctx, ev_live.id, user_a.id, "attendee", "registered", true).await;
        let _ =
            seed_participation(ctx, ev_live.id, user_b.id, "attendee", "registered", true).await;
        let _ =
            seed_participation(ctx, ev_live.id, user_d.id, "attendee", "waitlisted", false).await;
        insert_raw_check_in(
            ctx,
            ev_live.id,
            ticket_a_live.expect("ticket A live").id,
            user_a.id,
            admin.id,
            CheckInMethod::Qr,
            -5,
        )
        .await;

        // 5. Single-query batch summary across all 6 users.
        let summaries = CheckInModel::batch_user_attendance_summaries(
            &ctx.db,
            &[
                user_a.id,
                user_b.id,
                user_c.id,
                user_d.id,
                user_e.id,
                brand_new.id,
            ],
        )
        .await
        .expect("batch summaries");
        assert_eq!(summaries.len(), 6);

        let sa = summaries[&user_a.id];
        assert_eq!(sa.checked_in_attendee_count, 2);
        assert_eq!(sa.checked_in_speaker_count, 0);
        assert_eq!(sa.checked_in_count(), 2);
        assert_eq!(sa.tracked_completed_registered_count, 1);
        assert_eq!(sa.no_show_count, 0);
        assert!(sa.last_checked_in_at.is_some());

        let sb = summaries[&user_b.id];
        assert_eq!(sb.checked_in_attendee_count, 0);
        assert_eq!(sb.checked_in_speaker_count, 0);
        assert_eq!(sb.tracked_completed_registered_count, 1);
        assert_eq!(sb.no_show_count, 1);
        assert!(sb.last_checked_in_at.is_none());

        for uid in [user_c.id, brand_new.id] {
            assert_eq!(summaries[&uid], UserAttendanceSummary::default());
        }

        assert_eq!(summaries[&user_d.id].tracked_completed_registered_count, 1);
        assert_eq!(summaries[&user_d.id].no_show_count, 1);

        let se = summaries[&user_e.id];
        assert_eq!(se.checked_in_attendee_count, 0);
        assert_eq!(se.checked_in_speaker_count, 1);
        assert_eq!(se.checked_in_count(), 1);
        assert_eq!(se.tracked_completed_registered_count, 1);
        assert_eq!(se.no_show_count, 0);
        assert!(se.last_checked_in_at.is_some());

        for s in summaries.values() {
            assert!(s.no_show_count <= s.tracked_completed_registered_count);
        }

        // Roster helpers on ev_tracked: 1 attendee check-in (speaker check-in excluded from attendee count).
        let att_ci_count = CheckInModel::count_event_attendee_check_ins(&ctx.db, ev_tracked.id)
            .await
            .expect("count attendee check-ins");
        assert_eq!(att_ci_count, 1);
        let ci_map = CheckInModel::event_attendee_check_ins_map(
            &ctx.db,
            ev_tracked.id,
            &[user_a.id, user_b.id],
        )
        .await
        .expect("ci_map");
        assert!(ci_map.contains_key(&user_a.id));
        assert!(!ci_map.contains_key(&user_b.id));

        // Paginated user attendance history (`API-77` model query):
        // User B sees ONLY the 1 tracked completed no-show (pre-cutover, unscanned, and live published omitted!).
        let b_all = CheckInModel::find_user_attendance_page(
            &ctx.db,
            user_b.id,
            UserAttendanceOutcomeFilter::All,
            1,
            20,
        )
        .await
        .expect("b_all");
        assert_eq!(b_all.meta.total_items, 1);
        assert_eq!(b_all.page[0].participation_pid, part_b_tracked.pid);
        assert_eq!(b_all.page[0].outcome, UserAttendanceOutcome::NoShow);
        assert!(b_all.page[0].checked_in_at.is_none());

        let b_ci = CheckInModel::find_user_attendance_page(
            &ctx.db,
            user_b.id,
            UserAttendanceOutcomeFilter::CheckedIn,
            1,
            20,
        )
        .await
        .expect("b_ci");
        assert_eq!(b_ci.meta.total_items, 0);

        // User E sees speaker check-in in `all` and `checked_in`, zero in `no_show`.
        let e_ci = CheckInModel::find_user_attendance_page(
            &ctx.db,
            user_e.id,
            UserAttendanceOutcomeFilter::CheckedIn,
            1,
            20,
        )
        .await
        .expect("e_ci");
        assert_eq!(e_ci.meta.total_items, 1);
        assert_eq!(e_ci.page[0].participation_pid, part_e_speaker.pid);
        assert_eq!(e_ci.page[0].participation_type, "speaker");
        assert_eq!(e_ci.page[0].outcome, UserAttendanceOutcome::CheckedIn);
        assert_eq!(e_ci.page[0].check_in_method.as_deref(), Some("manual"));

        // Verify `ix_event_check_ins_user_time` exists and is chosen by PostgreSQL under `enable_seqscan = off`.
        let tx = begin_locking_tx(&ctx.db).await.expect("explain tx");
        tx.execute_unprepared("SET LOCAL enable_seqscan = off")
            .await
            .expect("disable seqscan");
        let explain_rows = tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "EXPLAIN (FORMAT TEXT) \
                     SELECT id, checked_in_at FROM event_check_ins \
                     WHERE user_id = $1 ORDER BY checked_in_at DESC, id DESC LIMIT 20",
                [user_a.id.into()],
            ))
            .await
            .expect("explain query");
        let plan_text: String = explain_rows
            .iter()
            .map(|r| r.try_get::<String>("", "QUERY PLAN").unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            plan_text.contains("ix_event_check_ins_user_time"),
            "expected ix_event_check_ins_user_time in plan, got:\n{plan_text}"
        );
        tx.commit().await.expect("commit explain");
    }
}
