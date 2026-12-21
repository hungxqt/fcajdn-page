//! Contribution ledger core (ADR-056, FEAT-001): automatic awards from the hooked flows, reversal
//! and re-award, skip reasons, reruns, hook failure markers, event deletion, the READ COMMITTED
//! guard and test isolation (design 2.4 AC 1-9, 29, 36, 38).

use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    errors::AppError,
    models::{
        _entities::contribution_entries,
        contribution_ledger_state,
        event_check_ins::{CheckInMethod, Model as CheckInModel, SyncCheckInItemInput},
        event_volunteer_assignments::VolunteerCompletionOutcome,
        events, users,
    },
    services::{
        begin_locking_tx,
        contributions::{
            evidence_sources,
            locks::EventLocks,
            reconcile::{self, ApplyOptions, EventScope, SkipReason},
            rules::RuleTimeline,
            ContributionKind,
        },
        event_qa::{self, ModerateQuestionInput},
        events as event_service,
        topic_bank::{self, ModerateTopicInput},
        volunteers,
    },
};
use loco_rs::{
    app::{AppContext, Hooks},
    testing::prelude::*,
};
use sea_orm::{
    AccessMode, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, IsolationLevel,
    QueryOrder, Statement, TransactionTrait, Value,
};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{create_admin, create_user, insert_event, row, TEST_PASSWORD};

// ---------------------------------------------------------------------------------------------
// Fixtures (shared with `contributions_concurrency`).
// ---------------------------------------------------------------------------------------------

pub(crate) async fn exec(ctx: &AppContext, sql: &str, values: Vec<Value>) {
    ctx.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            values,
        ))
        .await
        .unwrap_or_else(|e| panic!("{e}: {sql}"));
}

pub(crate) async fn scalar_i64(ctx: &AppContext, sql: &str, values: Vec<Value>) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            values,
        ))
        .await
        .unwrap_or_else(|e| panic!("{e}: {sql}"))
        .unwrap_or_else(|| panic!("no row: {sql}"))
        .try_get_by_index::<i64>(0)
        .unwrap()
}

pub(crate) async fn member(ctx: &AppContext, email: &str) -> users::Model {
    create_user(ctx, email, TEST_PASSWORD, true).await
}

/// A published event that started 3 hours ago and ended 1 hour ago, so the completion task
/// picks it up. Returns `(id, pid)`.
pub(crate) async fn past_published_event(ctx: &AppContext, admin_id: i64) -> (i64, Uuid) {
    let pid = insert_event(
        ctx,
        admin_id,
        "published",
        &[
            ("starts_at", "now() - interval '3 hours'"),
            ("ends_at", "now() - interval '1 hour'"),
        ],
    )
    .await;
    let ev = row(ctx, &pid).await;
    (ev.id, ev.pid)
}

/// A completed event (started 3 days ago). Returns `(id, pid)`.
pub(crate) async fn completed_event(ctx: &AppContext, admin_id: i64) -> (i64, Uuid) {
    let pid = insert_event(ctx, admin_id, "completed", &[]).await;
    let ev = row(ctx, &pid).await;
    (ev.id, ev.pid)
}

pub(crate) async fn participation(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    participation_type: &str,
    status: &str,
) -> i64 {
    scalar_i64(
        ctx,
        "INSERT INTO event_participations
           (pid, event_id, user_id, participation_type, status, registered_at, created_at, updated_at)
         VALUES (gen_random_uuid(), $1, $2, $3, $4, now(), now(), now())
         RETURNING id",
        vec![
            event_id.into(),
            user_id.into(),
            participation_type.into(),
            status.into(),
        ],
    )
    .await
}

/// Issue a ticket and return `(ticket_id, ticket_code)`.
pub(crate) async fn ticket(ctx: &AppContext, participation_id: i64) -> (i64, String) {
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO event_tickets (pid, participation_id, ticket_code)
             VALUES (gen_random_uuid(), $1, upper(substr(md5(random()::text || $1::text), 1, 20)))
             RETURNING id, ticket_code",
            [participation_id.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    (
        row.try_get("", "id").unwrap(),
        row.try_get("", "ticket_code").unwrap(),
    )
}

pub(crate) async fn check_in(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    ticket_id: i64,
    by: i64,
) -> i64 {
    scalar_i64(
        ctx,
        "INSERT INTO event_check_ins
           (pid, ticket_id, event_id, user_id, checked_in_by, checked_in_at, method)
         VALUES (gen_random_uuid(), $1, $2, $3, $4, now() - interval '150 minutes', 'qr')
         RETURNING id",
        vec![ticket_id.into(), event_id.into(), user_id.into(), by.into()],
    )
    .await
}

/// An attendee with a ticket and a door check-in. Returns the check-in id.
pub(crate) async fn checked_in_attendee(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    by: i64,
) -> i64 {
    let part = participation(ctx, event_id, user_id, "attendee", "registered").await;
    let (ticket_id, _) = ticket(ctx, part).await;
    check_in(ctx, event_id, user_id, ticket_id, by).await
}

/// A volunteer assignment with `status`, confirmed by `confirmed_by`. Returns `(id, pid)`.
pub(crate) async fn volunteer(
    ctx: &AppContext,
    event_id: i64,
    user_id: i64,
    admin_id: i64,
    status: &str,
    confirmed_by: Option<i64>,
) -> (i64, Uuid) {
    let role_id = scalar_i64(
        ctx,
        "INSERT INTO event_volunteer_roles
           (pid, event_id, title, description, capacity, approved_count, status, display_order, created_by)
         VALUES (gen_random_uuid(), $1, 'Check-in desk', '', 5, 0, 'open', 0, $2)
         RETURNING id",
        vec![event_id.into(), admin_id.into()],
    )
    .await;
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO event_volunteer_assignments
               (event_id, role_id, user_id, status, reviewed_by, reviewed_at, confirmed_by, confirmed_at)
             VALUES ($1, $2, $3, $4, $5, now(), $6, CASE WHEN $6::bigint IS NULL THEN NULL ELSE now() END)
             RETURNING id, pid",
            [
                event_id.into(),
                role_id.into(),
                user_id.into(),
                status.into(),
                admin_id.into(),
                confirmed_by.into(),
            ],
        ))
        .await
        .unwrap()
        .unwrap();
    (
        row.try_get("", "id").unwrap(),
        row.try_get("", "pid").unwrap(),
    )
}

/// A question; `answered_by = Some(..)` stores it as answered. Returns `(id, pid)`.
pub(crate) async fn question(
    ctx: &AppContext,
    event_id: i64,
    author_id: i64,
    anonymous: bool,
    answered_by: Option<i64>,
) -> (i64, Uuid) {
    let status = if answered_by.is_some() {
        "answered"
    } else {
        "open"
    };
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO event_questions
               (pid, event_id, author_user_id, body, is_anonymous, status, answered_at, answered_by, created_at)
             VALUES (gen_random_uuid(), $1, $2, 'How does the ledger work?', $3, $4,
                     CASE WHEN $5::bigint IS NULL THEN NULL ELSE now() END, $5,
                     now() - interval '2 hours')
             RETURNING id, pid",
            [
                event_id.into(),
                author_id.into(),
                anonymous.into(),
                status.into(),
                answered_by.into(),
            ],
        ))
        .await
        .unwrap()
        .unwrap();
    (
        row.try_get("", "id").unwrap(),
        row.try_get("", "pid").unwrap(),
    )
}

pub(crate) async fn topic(ctx: &AppContext, author_id: i64, status: &str) -> (i64, Uuid) {
    let row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO community_topic_requests (pid, author_user_id, title, status)
             VALUES (gen_random_uuid(), $1, 'Serverless at scale', $2)
             RETURNING id, pid",
            [author_id.into(), status.into()],
        ))
        .await
        .unwrap()
        .unwrap();
    (
        row.try_get("", "id").unwrap(),
        row.try_get("", "pid").unwrap(),
    )
}

pub(crate) async fn entries(ctx: &AppContext) -> Vec<contribution_entries::Model> {
    contribution_entries::Entity::find()
        .order_by_asc(contribution_entries::Column::Id)
        .all(&ctx.db)
        .await
        .unwrap()
}

pub(crate) fn summary(rows: &[contribution_entries::Model]) -> Vec<(i64, String, String, i32)> {
    rows.iter()
        .map(|r| {
            (
                r.member_user_id,
                r.kind.clone(),
                r.entry_type.clone(),
                r.points,
            )
        })
        .collect()
}

pub(crate) async fn complete(ctx: &AppContext) -> events::CompletedEventsOutcome {
    events::Model::complete_past_with_outbox(&ctx.db)
        .await
        .expect("complete past events")
}

pub(crate) async fn moderate_question(
    ctx: &AppContext,
    admin: &users::Model,
    event_pid: Uuid,
    question_pid: Uuid,
    status: &str,
) {
    event_qa::admin_moderate(
        ctx,
        &admin.to_actor().unwrap(),
        &event_pid.to_string(),
        &question_pid.to_string(),
        ModerateQuestionInput {
            is_pinned: None,
            status: Some(status.to_string()),
        },
    )
    .await
    .expect("moderate question");
}

pub(crate) async fn moderate_topic(
    ctx: &AppContext,
    admin: &users::Model,
    topic_pid: Uuid,
    status: &str,
) -> Result<(), AppError> {
    topic_bank::admin_moderate(
        ctx,
        &admin.to_actor().unwrap(),
        &topic_pid.to_string(),
        ModerateTopicInput {
            status: Some(status.to_string()),
            target_event_id: None,
            moderation_note: None,
        },
    )
    .await
    .map(|_| ())
}

/// Re-run the reconciler over `event_ids` as the repair task would; returns the rows written.
pub(crate) async fn rerun_events(ctx: &AppContext, event_ids: &[i64]) -> usize {
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let locks = EventLocks::key_share(&tx, event_ids).await.unwrap();
    let (changes, _) = reconcile::run_events(
        &tx,
        &locks,
        event_ids,
        EventScope::AllMembers,
        ApplyOptions::repair(),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    changes.rows_written
}

pub(crate) async fn rerun_topics(ctx: &AppContext, topic_ids: &[i64]) -> usize {
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let (changes, _) = reconcile::run_topics(&tx, topic_ids, ApplyOptions::repair())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    changes.rows_written
}

/// A second connection holding the ledger lock until the returned transaction ends.
pub(crate) async fn hold_ledger_lock(ctx: &AppContext) -> DatabaseTransaction {
    let tx = ctx.db.begin().await.unwrap();
    tx.execute_unprepared("SELECT revision FROM contribution_ledger_state WHERE id = 1 FOR UPDATE")
        .await
        .unwrap();
    tx
}

async fn queue_rows(ctx: &AppContext) -> Vec<(String, i64, String, Option<String>)> {
    ctx.db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT scope_type, scope_id, hook, error_code FROM contribution_reconcile_queue ORDER BY id",
        ))
        .await
        .unwrap()
        .into_iter()
        .map(|r| {
            (
                r.try_get("", "scope_type").unwrap(),
                r.try_get("", "scope_id").unwrap(),
                r.try_get("", "hook").unwrap(),
                r.try_get("", "error_code").unwrap(),
            )
        })
        .collect()
}

async fn crafted_admin_operation(ctx: &AppContext, admin_id: i64) -> i64 {
    scalar_i64(
        ctx,
        "INSERT INTO contribution_operations
           (operation_type, actor_user_id, idempotency_key, request_hash, internal_reason, result)
         VALUES ('reversal', $1, gen_random_uuid(), repeat('a', 64), 'Crafted for a test', '{}'::jsonb)
         RETURNING id",
        vec![admin_id.into()],
    )
    .await
}

// ---------------------------------------------------------------------------------------------
// AC 1: attendance on completion; reruns write nothing; the generation index is a backstop.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac1_check_in_on_completion_awards_attendance_once() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac1-admin@example.test").await;
    let alice = member(ctx, "lb-ac1-alice@example.test").await;
    let (event_id, event_pid) = past_published_event(ctx, admin.id).await;
    let check_in_id = checked_in_attendee(ctx, event_id, alice.id, admin.id).await;

    let outcome = complete(ctx).await;
    assert_eq!(outcome.completed_count, 1);
    assert_eq!(outcome.contribution_changes.rows_written, 1);
    assert_eq!(outcome.contribution_changes.member_ids, vec![alice.id]);
    assert!(
        outcome.contribution_changes.public_member_ids.is_empty(),
        "nobody opted in"
    );

    let rows = entries(ctx).await;
    assert_eq!(
        summary(&rows),
        vec![(alice.id, "event_attendance".into(), "award".into(), 10)]
    );
    let award = &rows[0];
    assert_eq!(award.contributed_at, checked_in_at(ctx, check_in_id).await);
    assert_eq!(award.source_type.as_deref(), Some("event_check_in"));
    assert_eq!(award.source_id, Some(check_in_id));
    assert_eq!(award.source_generation, Some(1));
    assert_eq!(award.event_id, Some(event_id));
    assert_eq!(award.event_pid, Some(event_pid));
    assert_eq!(award.event_title_snapshot.as_deref(), Some("Rust meetup"));
    assert_eq!(award.system_reason.as_deref(), Some("event_completed"));
    assert_eq!(award.origin, "system");
    assert_eq!(award.revision, 1);
    let state = contribution_ledger_state::Model::current(&ctx.db)
        .await
        .unwrap();
    assert_eq!((state.revision, state.public_revision), (1, 0));

    // Reruns of the completion and of the reconciler write nothing and bump nothing.
    assert_eq!(complete(ctx).await.contribution_changes.rows_written, 0);
    assert_eq!(rerun_events(ctx, &[event_id]).await, 0);
    assert_eq!(entries(ctx).await.len(), 1);
    let state = contribution_ledger_state::Model::current(&ctx.db)
        .await
        .unwrap();
    assert_eq!(state.revision, 1);

    // A forced duplicate of the same generation is rejected by the unique index.
    let err = ctx
        .db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO contribution_entries
               (member_user_id, entry_type, kind, points, source_type, source_id, source_generation,
                event_id, event_pid, contributed_at, origin, system_reason, revision)
             SELECT member_user_id, entry_type, kind, points, source_type, source_id, source_generation,
                    event_id, event_pid, contributed_at, origin, system_reason, 2
               FROM contribution_entries WHERE id = $1",
            [award.id.into()],
        ))
        .await
        .expect_err("duplicate generation rejected");
    assert!(
        err.to_string()
            .contains("uq_contribution_entries_source_generation"),
        "{err}"
    );
}

async fn checked_in_at(ctx: &AppContext, id: i64) -> chrono::DateTime<chrono::FixedOffset> {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT checked_in_at FROM event_check_ins WHERE id = $1",
            [id.into()],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "checked_in_at")
        .unwrap()
}
// ---------------------------------------------------------------------------------------------
// AC 2: presence tiers and the no-show rule.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac2_talks_take_the_presence_tier_and_no_shows_earn_nothing() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac2-admin@example.test").await;
    let speaker = member(ctx, "lb-ac2-speaker@example.test").await;
    let co = member(ctx, "lb-ac2-co@example.test").await;
    let no_show = member(ctx, "lb-ac2-noshow@example.test").await;
    let online = member(ctx, "lb-ac2-online@example.test").await;

    // Door event: the main speaker and the co-speaker scanned in, a second speaker did not.
    let (door_id, _) = past_published_event(ctx, admin.id).await;
    for (user, kind) in [(&speaker, "speaker"), (&co, "co_speaker")] {
        let part = participation(ctx, door_id, user.id, kind, "approved").await;
        let (ticket_id, _) = ticket(ctx, part).await;
        check_in(ctx, door_id, user.id, ticket_id, admin.id).await;
    }
    let part = participation(ctx, door_id, no_show.id, "speaker", "approved").await;
    ticket(ctx, part).await;

    // Event without any check-in: approval plus completion are enough.
    let (online_id, _) = past_published_event(ctx, admin.id).await;
    let part = participation(ctx, online_id, online.id, "speaker", "approved").await;
    ticket(ctx, part).await;

    complete(ctx).await;
    let rows = entries(ctx).await;
    let mut got = summary(&rows);
    got.sort();
    let mut want = vec![
        (
            speaker.id,
            "speaker_talk".to_string(),
            "award".to_string(),
            50,
        ),
        (
            co.id,
            "co_speaker_talk".to_string(),
            "award".to_string(),
            30,
        ),
        (
            online.id,
            "speaker_talk".to_string(),
            "award".to_string(),
            50,
        ),
    ];
    want.sort();
    assert_eq!(
        got, want,
        "no attendance beside a talk, nothing for the no-show"
    );

    // The planner reports the no-show.
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let timeline = RuleTimeline::load(&tx).await.unwrap();
    let plan = reconcile::plan_events(&tx, &[door_id], &timeline)
        .await
        .unwrap();
    assert!(plan.is_empty());
    assert_eq!(
        plan.stats
            .skipped(ContributionKind::SpeakerTalk, SkipReason::SpeakerNoShow),
        1
    );
    tx.rollback().await.unwrap();
}

// ---------------------------------------------------------------------------------------------
// AC 3: volunteer tasks add to the presence tier; the volunteer hook on a completed event.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac3_completed_volunteer_tasks_add_to_attendance() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac3-admin@example.test").await;
    let vol = member(ctx, "lb-ac3-vol@example.test").await;
    let late = member(ctx, "lb-ac3-late@example.test").await;

    let (event_id, event_pid) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, vol.id, admin.id).await;
    volunteer(ctx, event_id, vol.id, admin.id, "completed", Some(admin.id)).await;
    // Approved but not yet confirmed: completed after the event completed, through the service.
    let (_, late_pid) = volunteer(ctx, event_id, late.id, admin.id, "approved", None).await;

    complete(ctx).await;
    let mut got = summary(&entries(ctx).await);
    got.sort();
    assert_eq!(
        got,
        vec![
            (vol.id, "event_attendance".into(), "award".into(), 10),
            (vol.id, "volunteer_task".into(), "award".into(), 25),
        ]
    );

    volunteers::batch_complete_assignments(
        ctx,
        &admin.to_actor().unwrap(),
        &event_pid.to_string(),
        &[late_pid],
        VolunteerCompletionOutcome::Completed,
    )
    .await
    .expect("complete the late volunteer");
    let rows = entries(ctx).await;
    let last = rows.last().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(last.member_user_id, late.id);
    assert_eq!(last.kind, "volunteer_task");
    assert_eq!(last.system_reason.as_deref(), Some("volunteer_completed"));
}

// ---------------------------------------------------------------------------------------------
// AC 4: Q&A answered, reopened, answered again; author-admin re-answer; anonymous questions.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac4_question_moderation_awards_reverses_and_re_awards() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let author = create_admin(ctx, "lb-ac4-author@example.test").await;
    let moderator = create_admin(ctx, "lb-ac4-mod@example.test").await;
    let other = create_admin(ctx, "lb-ac4-other@example.test").await;
    let anon = member(ctx, "lb-ac4-anon@example.test").await;
    let (event_id, event_pid) = completed_event(ctx, moderator.id).await;
    let (_, q_pid) = question(ctx, event_id, author.id, false, None).await;
    let (_, anon_pid) = question(ctx, event_id, anon.id, true, None).await;

    moderate_question(ctx, &moderator, event_pid, q_pid, "answered").await;
    moderate_question(ctx, &moderator, event_pid, anon_pid, "answered").await;
    assert_eq!(
        summary(&entries(ctx).await),
        vec![(author.id, "qa_question".into(), "award".into(), 2)],
        "anonymous questions are never credited"
    );

    moderate_question(ctx, &moderator, event_pid, q_pid, "open").await;
    moderate_question(ctx, &moderator, event_pid, q_pid, "answered").await;
    let rows = entries(ctx).await;
    assert_eq!(
        summary(&rows),
        vec![
            (author.id, "qa_question".into(), "award".into(), 2),
            (author.id, "qa_question".into(), "reversal".into(), -2),
            (author.id, "qa_question".into(), "award".into(), 2),
        ]
    );
    assert_eq!(rows[1].reverses_entry_id, Some(rows[0].id));
    assert_eq!(rows[1].system_reason.as_deref(), Some("source_invalidated"));
    assert_eq!(rows[2].source_generation, Some(2));
    assert_eq!(rows[2].system_reason.as_deref(), Some("qa_moderated"));

    // A different admin re-answering keeps the award.
    moderate_question(ctx, &other, event_pid, q_pid, "answered").await;
    assert_eq!(entries(ctx).await.len(), 3);
    // The author re-answering makes it self-verified: one reversal.
    moderate_question(ctx, &author, event_pid, q_pid, "answered").await;
    let rows = entries(ctx).await;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[3].entry_type, "reversal");
    assert_eq!(rows[3].reverses_entry_id, Some(rows[2].id));
    // Hiding an unawarded question writes nothing.
    moderate_question(ctx, &other, event_pid, q_pid, "hidden").await;
    assert_eq!(entries(ctx).await.len(), 4);
}

// ---------------------------------------------------------------------------------------------
// AC 5 and AC 38: topic approvals.
// ---------------------------------------------------------------------------------------------

async fn active_topic_award(
    ctx: &AppContext,
    topic_id: i64,
) -> Option<contribution_entries::Model> {
    let rows = entries(ctx).await;
    rows.iter()
        .filter(|r| {
            r.source_type.as_deref() == Some("topic_request") && r.source_id == Some(topic_id)
        })
        .filter(|r| r.entry_type == "award")
        .find(|a| !rows.iter().any(|r| r.reverses_entry_id == Some(a.id)))
        .cloned()
}

async fn backfill_view_of_topic(
    ctx: &AppContext,
    topic_id: i64,
) -> Option<(chrono::DateTime<chrono::FixedOffset>, i64)> {
    evidence_sources::topic_approval(&ctx.db, &[topic_id])
        .await
        .unwrap()
        .pop()
        .and_then(|t| t.approval)
        .map(|a| (a.approved_at, a.approver_user_id))
}

#[tokio::test]
#[serial]
async fn ac5_ac38_topic_awards_follow_the_first_approval_after_the_last_reopen() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac5-admin@example.test").await;
    let author = member(ctx, "lb-ac5-author@example.test").await;

    // Sequence 1: approve, schedule, archive by completion.
    let (topic_a, topic_a_pid) = topic(ctx, author.id, "open").await;
    moderate_topic(ctx, &admin, topic_a_pid, "accepted_for_cfp")
        .await
        .unwrap();
    let first = active_topic_award(ctx, topic_a)
        .await
        .expect("award after approval");
    assert_eq!(first.event_id, None);
    assert_eq!(first.event_pid, None);
    assert_eq!(first.points, 5);
    assert_eq!(first.system_reason.as_deref(), Some("topic_moderated"));
    moderate_topic(ctx, &admin, topic_a_pid, "scheduled")
        .await
        .unwrap();
    exec(
        ctx,
        "UPDATE community_topic_requests SET status = 'archived' WHERE id = $1",
        vec![topic_a.into()],
    )
    .await;
    assert_eq!(
        rerun_topics(ctx, &[topic_a]).await,
        0,
        "archiving keeps the award"
    );
    let kept = active_topic_award(ctx, topic_a).await.unwrap();
    assert_eq!(kept.id, first.id);
    assert_eq!(
        backfill_view_of_topic(ctx, topic_a).await,
        Some((kept.contributed_at, admin.id)),
        "live hook and backfill agree"
    );

    // Sequence 2: approve, reopen, approve again.
    let (topic_b, topic_b_pid) = topic(ctx, author.id, "open").await;
    moderate_topic(ctx, &admin, topic_b_pid, "accepted_for_cfp")
        .await
        .unwrap();
    let before = entries(ctx).await.len();
    moderate_topic(ctx, &admin, topic_b_pid, "open")
        .await
        .unwrap();
    let rows = entries(ctx).await;
    assert_eq!(rows.len(), before + 1);
    assert_eq!(rows.last().unwrap().entry_type, "reversal");
    assert!(active_topic_award(ctx, topic_b).await.is_none());
    moderate_topic(ctx, &admin, topic_b_pid, "accepted_for_cfp")
        .await
        .unwrap();
    let second = active_topic_award(ctx, topic_b).await.expect("re-awarded");
    assert_eq!(second.source_generation, Some(2));
    assert_eq!(
        backfill_view_of_topic(ctx, topic_b).await,
        Some((second.contributed_at, admin.id)),
        "the time is the first approval after the last reopen"
    );
    assert_eq!(rerun_topics(ctx, &[topic_a, topic_b]).await, 0);

    // A self-verified topic (an admin approving their own proposal) earns nothing.
    let (topic_c, topic_c_pid) = topic(ctx, admin.id, "open").await;
    moderate_topic(ctx, &admin, topic_c_pid, "accepted_for_cfp")
        .await
        .unwrap();
    assert!(active_topic_award(ctx, topic_c).await.is_none());
}

// ---------------------------------------------------------------------------------------------
// AC 6: event deletion.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac6_event_deletion_reverses_sourced_awards_and_keeps_manual_rows() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac6-admin@example.test").await;
    let alice = member(ctx, "lb-ac6-alice@example.test").await;
    let bob = member(ctx, "lb-ac6-bob@example.test").await;
    let (event_id, event_pid) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
    let part = participation(ctx, event_id, bob.id, "speaker", "approved").await;
    let (bob_ticket, _) = ticket(ctx, part).await;
    complete(ctx).await;
    // Bob is a no-show; an admin credited the talk (admin-origin sourced award), and recorded
    // an organizer duty (no source) and an adjustment linked to the event.
    let _ = bob_ticket;
    let op = crafted_admin_operation(ctx, admin.id).await;
    exec(
        ctx,
        "INSERT INTO contribution_entries
           (member_user_id, entry_type, kind, points, source_type, source_id, source_generation,
            event_id, event_pid, event_title_snapshot, contributed_at, origin, created_by_user_id,
            operation_id, revision)
         VALUES
           ($1, 'award', 'speaker_talk', 50, 'event_participation', $2, 1, $3, $4, 'Rust meetup', now(), 'admin', $5, $6, 2),
           ($1, 'award', 'organizer_duty', 40, NULL, NULL, NULL, $3, $4, 'Rust meetup', now(), 'admin', $5, $6, 2),
           ($1, 'adjustment', 'adjustment', -5, NULL, NULL, NULL, $3, $4, 'Rust meetup', now(), 'admin', $5, $6, 2)",
        vec![
            bob.id.into(),
            part.into(),
            event_id.into(),
            event_pid.into(),
            admin.id.into(),
            op.into(),
        ],
    )
    .await;
    exec(
        ctx,
        "UPDATE contribution_ledger_state SET revision = 2",
        vec![],
    )
    .await;

    event_service::delete(ctx, &admin.to_actor().unwrap(), &event_pid.to_string())
        .await
        .expect("delete the event");

    let rows = entries(ctx).await;
    let reversals: Vec<_> = rows.iter().filter(|r| r.entry_type == "reversal").collect();
    assert_eq!(reversals.len(), 2, "{:?}", summary(&rows));
    for r in &reversals {
        assert_eq!(r.system_reason.as_deref(), Some("event_deleted"));
        assert_eq!(r.origin, "system");
        assert_eq!(r.event_id, None);
        assert_eq!(r.event_pid, Some(event_pid));
        assert_eq!(r.event_title_snapshot.as_deref(), Some("Rust meetup"));
    }
    let mut reversed_kinds: Vec<&str> = reversals.iter().map(|r| r.kind.as_str()).collect();
    reversed_kinds.sort_unstable();
    assert_eq!(reversed_kinds, vec!["event_attendance", "speaker_talk"]);
    let organizer = rows.iter().find(|r| r.kind == "organizer_duty").unwrap();
    assert_eq!(organizer.event_id, None, "the FK cleared the link");
    assert_eq!(
        organizer.event_title_snapshot.as_deref(),
        Some("Rust meetup")
    );
    assert!(rows
        .iter()
        .all(|r| r.reverses_entry_id != Some(organizer.id)));
    assert!(rows.iter().any(|r| r.kind == "adjustment"));
}

#[tokio::test]
#[serial]
async fn ac6_deletion_answers_503_and_deletes_nothing_when_the_ledger_lock_times_out() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac6b-admin@example.test").await;
    let alice = member(ctx, "lb-ac6b-alice@example.test").await;
    let (event_id, event_pid) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
    complete(ctx).await;

    let holder = hold_ledger_lock(ctx).await;
    let err = event_service::delete(ctx, &admin.to_actor().unwrap(), &event_pid.to_string())
        .await
        .expect_err("deletion must fail");
    holder.rollback().await.unwrap();
    assert!(matches!(err, AppError::ServiceUnavailable(_)), "{err:?}");
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM events WHERE id = $1",
            vec![event_id.into()]
        )
        .await,
        1
    );
    assert_eq!(entries(ctx).await.len(), 1);
}

// ---------------------------------------------------------------------------------------------
// AC 8: the first synced check-in after completion re-plans the whole event.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac8_first_synced_check_in_turns_unscanned_speakers_into_no_shows() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac8-admin@example.test").await;
    let speaker = member(ctx, "lb-ac8-speaker@example.test").await;
    let attendee = member(ctx, "lb-ac8-att@example.test").await;
    let late = member(ctx, "lb-ac8-late@example.test").await;
    let (event_id, event_pid) = past_published_event(ctx, admin.id).await;
    let part = participation(ctx, event_id, speaker.id, "speaker", "approved").await;
    ticket(ctx, part).await;
    let part = participation(ctx, event_id, attendee.id, "attendee", "registered").await;
    let (_, code) = ticket(ctx, part).await;
    let part = participation(ctx, event_id, late.id, "attendee", "registered").await;
    let (_, late_code) = ticket(ctx, part).await;
    complete(ctx).await;
    assert_eq!(
        summary(&entries(ctx).await),
        vec![(speaker.id, "speaker_talk".into(), "award".into(), 50)],
        "no door check-in yet: approval plus completion"
    );

    let scanned_at =
        (Utc::now() - Duration::minutes(90)).to_rfc3339_opts(SecondsFormat::Secs, true);
    let sync = |code: String| {
        let scanned_at = scanned_at.clone();
        let admin = admin.clone();
        async move {
            CheckInModel::sync_batch_at(
                &ctx.db,
                &admin.to_actor().unwrap(),
                admin.token_version,
                event_pid,
                vec![SyncCheckInItemInput {
                    ticket_id: code,
                    method: CheckInMethod::Qr,
                    scanned_at,
                }],
                Utc::now(),
            )
            .await
            .expect("sync")
        }
    };
    let outcome = sync(code.clone()).await;
    assert_eq!(outcome.checked_in_count, 1);
    let receipt = outcome.results[0].receipt.as_ref().unwrap();
    assert_eq!(receipt.contribution_changes.rows_written, 2);
    let rows = entries(ctx).await;
    let mut got = summary(&rows);
    got.sort();
    let mut want = vec![
        (
            speaker.id,
            "speaker_talk".to_string(),
            "award".to_string(),
            50,
        ),
        (
            speaker.id,
            "speaker_talk".to_string(),
            "reversal".to_string(),
            -50,
        ),
        (
            attendee.id,
            "event_attendance".to_string(),
            "award".to_string(),
            10,
        ),
    ];
    want.sort();
    assert_eq!(got, want);
    let reversal = rows.iter().find(|r| r.entry_type == "reversal").unwrap();
    assert_eq!(
        reversal.system_reason.as_deref(),
        Some("source_invalidated")
    );
    let award = rows.iter().find(|r| r.kind == "event_attendance").unwrap();
    assert_eq!(award.system_reason.as_deref(), Some("check_in_synced"));

    // Resending the same batch adds nothing; a later scan re-plans only that member.
    let again = sync(code).await;
    assert_eq!(again.already_checked_in_count, 1);
    assert_eq!(entries(ctx).await.len(), 3);
    sync(late_code).await;
    let rows = entries(ctx).await;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[3].member_user_id, late.id);
}

// ---------------------------------------------------------------------------------------------
// AC 9: prospective rule versions and disabled kinds.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac9_rule_versions_apply_prospectively_and_disabled_kinds_award_nothing() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac9-admin@example.test").await;
    let old = member(ctx, "lb-ac9-old@example.test").await;
    let new = member(ctx, "lb-ac9-new@example.test").await;

    // An award contributed 3 days ago under the seed rule.
    let (old_event, _) = completed_event(ctx, admin.id).await;
    let part = participation(ctx, old_event, old.id, "attendee", "registered").await;
    let (ticket_id, _) = ticket(ctx, part).await;
    scalar_i64(
        ctx,
        "INSERT INTO event_check_ins (pid, ticket_id, event_id, user_id, checked_in_by, checked_in_at, method)
         VALUES (gen_random_uuid(), $1, $2, $3, $4, now() - interval '3 days', 'qr') RETURNING id",
        vec![ticket_id.into(), old_event.into(), old.id.into(), admin.id.into()],
    )
    .await;
    assert_eq!(rerun_events(ctx, &[old_event]).await, 1);

    // New versions: attendance 15 from two days ago, Q&A disabled from two days ago.
    exec(
        ctx,
        "INSERT INTO contribution_rules (kind, points, enabled, effective_from, created_by, reason)
         VALUES ('event_attendance', 15, TRUE, now() - interval '2 days', $1, 'Second season scoring'),
                ('qa_question', 2, FALSE, now() - interval '2 days', $1, 'Pause Q&A points')",
        vec![admin.id.into()],
    )
    .await;

    let (new_event, _) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, new_event, new.id, admin.id).await;
    question(ctx, new_event, new.id, false, Some(admin.id)).await;
    complete(ctx).await;
    assert_eq!(rerun_events(ctx, &[old_event, new_event]).await, 0);

    let rows = entries(ctx).await;
    assert_eq!(
        summary(&rows),
        vec![
            (old.id, "event_attendance".into(), "award".into(), 10),
            (new.id, "event_attendance".into(), "award".into(), 15),
        ],
        "the old row is unchanged and the disabled kind awards nothing"
    );
    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let timeline = RuleTimeline::load(&tx).await.unwrap();
    let plan = reconcile::plan_events(&tx, &[new_event], &timeline)
        .await
        .unwrap();
    assert_eq!(
        plan.stats
            .skipped(ContributionKind::QaQuestion, SkipReason::KindDisabled),
        1
    );
    tx.rollback().await.unwrap();
}

// ---------------------------------------------------------------------------------------------
// Skip reasons and admin stickiness.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn every_skip_reason_is_reported_and_admin_reversals_stay_sticky() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-skip-admin@example.test").await;
    let a = member(ctx, "lb-skip-a@example.test").await;
    let b = member(ctx, "lb-skip-b@example.test").await;
    let c = member(ctx, "lb-skip-c@example.test").await;
    let (event_id, _) = completed_event(ctx, admin.id).await;
    let (published_id, _) = past_published_event(ctx, admin.id).await;

    // a: checked in, with an admin-reversed attendance award (sticky).
    let check_in_id = checked_in_attendee(ctx, event_id, a.id, admin.id).await;
    // b: approved speaker with a ticket and no scan at a door event (no-show).
    let part = participation(ctx, event_id, b.id, "speaker", "approved").await;
    ticket(ctx, part).await;
    // c: an anonymous answered question, a self-answered question, a self-confirmed volunteer
    // task, and a volunteer task while the kind is disabled.
    question(ctx, event_id, c.id, true, Some(admin.id)).await;
    question(ctx, event_id, c.id, false, Some(c.id)).await;
    volunteer(ctx, event_id, c.id, admin.id, "completed", Some(c.id)).await;
    let other = member(ctx, "lb-skip-d@example.test").await;
    volunteer(
        ctx,
        event_id,
        other.id,
        admin.id,
        "completed",
        Some(admin.id),
    )
    .await;
    exec(
        ctx,
        "INSERT INTO contribution_rules (kind, points, enabled, effective_from, created_by, reason)
         VALUES ('volunteer_task', 25, FALSE, now() - interval '10 days', $1, 'Pause volunteer points')",
        vec![admin.id.into()],
    )
    .await;
    // An archived topic that was never approved.
    let (topic_id, _) = topic(ctx, c.id, "archived").await;

    assert_eq!(rerun_events(ctx, &[event_id]).await, 1, "a's attendance");
    let award = entries(ctx).await.pop().unwrap();
    assert_eq!(award.source_id, Some(check_in_id));
    let op = crafted_admin_operation(ctx, admin.id).await;
    exec(
        ctx,
        "INSERT INTO contribution_entries
           (member_user_id, entry_type, kind, points, source_type, source_id, event_id, event_pid,
            event_title_snapshot, contributed_at, origin, created_by_user_id, operation_id,
            reverses_entry_id, internal_reason, revision)
         SELECT member_user_id, 'reversal', kind, -points, source_type, source_id, event_id, event_pid,
                event_title_snapshot, contributed_at, 'admin', $2, $3, id, 'Not actually there', 2
           FROM contribution_entries WHERE id = $1",
        vec![award.id.into(), admin.id.into(), op.into()],
    )
    .await;
    exec(
        ctx,
        "UPDATE contribution_ledger_state SET revision = 2",
        vec![],
    )
    .await;

    assert_eq!(
        rerun_events(ctx, &[event_id, published_id]).await,
        0,
        "sticky: no re-award"
    );
    assert_eq!(rerun_topics(ctx, &[topic_id]).await, 0);

    let tx = begin_locking_tx(&ctx.db).await.unwrap();
    let timeline = RuleTimeline::load(&tx).await.unwrap();
    let plan = reconcile::plan_events(&tx, &[event_id, published_id], &timeline)
        .await
        .unwrap();
    let topics = reconcile::plan_topics(&tx, &[topic_id], &timeline)
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    assert!(plan.is_empty() && topics.is_empty());
    let s = &plan.stats;
    assert_eq!(
        s.skipped(ContributionKind::EventAttendance, SkipReason::AdminSticky),
        1
    );
    assert_eq!(
        s.skipped(ContributionKind::SpeakerTalk, SkipReason::SpeakerNoShow),
        1
    );
    assert_eq!(
        s.skipped(ContributionKind::QaQuestion, SkipReason::AnonymousQuestion),
        1
    );
    assert_eq!(
        s.skipped(ContributionKind::QaQuestion, SkipReason::SelfVerified),
        1
    );
    assert_eq!(
        s.skipped(ContributionKind::VolunteerTask, SkipReason::SelfVerified),
        1
    );
    assert_eq!(
        s.skipped(ContributionKind::VolunteerTask, SkipReason::KindDisabled),
        1
    );
    assert_eq!(s.events_not_completed, 1);
    assert_eq!(
        topics.stats.skipped(
            ContributionKind::TopicProposal,
            SkipReason::NoApprovalEvidence
        ),
        1
    );
}

// ---------------------------------------------------------------------------------------------
// AC 29 (first bullet) and the failing marker insert.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac29_a_hook_that_times_out_still_lets_the_completion_commit_and_leaves_a_marker() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-ac29-admin@example.test").await;
    let alice = member(ctx, "lb-ac29-alice@example.test").await;
    let (event_id, _) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;

    let holder = hold_ledger_lock(ctx).await;
    let outcome = complete(ctx).await;
    holder.rollback().await.unwrap();

    assert_eq!(outcome.completed_count, 1, "the completion committed");
    assert!(outcome.contribution_changes.is_empty());
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM events WHERE id = $1 AND status = 'completed'",
            vec![event_id.into()]
        )
        .await,
        1
    );
    assert!(entries(ctx).await.is_empty());
    assert_eq!(
        queue_rows(ctx).await,
        vec![(
            "event".to_string(),
            event_id,
            "event_completed".to_string(),
            Some("55P03".to_string())
        )]
    );
    // The repair input is intact: a rerun writes the missing row.
    assert_eq!(rerun_events(ctx, &[event_id]).await, 1);
}

#[tokio::test]
#[serial]
async fn a_failing_marker_insert_fails_the_source_action() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-enq-admin@example.test").await;
    let alice = member(ctx, "lb-enq-alice@example.test").await;
    let (event_id, _) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;

    exec(
        ctx,
        "ALTER TABLE contribution_reconcile_queue RENAME TO contribution_reconcile_queue_off",
        vec![],
    )
    .await;
    let holder = hold_ledger_lock(ctx).await;
    let result = events::Model::complete_past_with_outbox(&ctx.db).await;
    holder.rollback().await.unwrap();
    exec(
        ctx,
        "ALTER TABLE contribution_reconcile_queue_off RENAME TO contribution_reconcile_queue",
        vec![],
    )
    .await;

    assert!(result.is_err(), "the completion must fail: {result:?}");
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM events WHERE id = $1 AND status = 'published'",
            vec![event_id.into()]
        )
        .await,
        1,
        "nothing committed"
    );
}

// ---------------------------------------------------------------------------------------------
// AC 36 and test isolation.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac36_ledger_lock_refuses_repeatable_read_writers() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadWrite),
        )
        .await
        .unwrap();
    let err = contribution_ledger_state::Model::lock_for_write(&tx, &EventLocks::default())
        .await
        .expect_err("refused");
    tx.rollback().await.unwrap();
    assert!(
        matches!(&err, AppError::Internal(msg) if msg.contains("READ COMMITTED")),
        "{err:?}"
    );
    let state = contribution_ledger_state::Model::current(&ctx.db)
        .await
        .unwrap();
    assert_eq!(state.revision, 0);
    assert!(entries(ctx).await.is_empty());
}

#[tokio::test]
#[serial]
async fn truncate_twice_keeps_the_seed_rules_and_resets_the_counters() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-trunc-admin@example.test").await;
    let alice = member(ctx, "lb-trunc-alice@example.test").await;
    let (event_id, _) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, event_id, alice.id, admin.id).await;
    complete(ctx).await;
    exec(
        ctx,
        "INSERT INTO contribution_rules (kind, points, enabled, effective_from, created_by, reason)
         VALUES ('event_attendance', 12, TRUE, now(), $1, 'Admin-created version')",
        vec![admin.id.into()],
    )
    .await;
    exec(
        ctx,
        "INSERT INTO member_leaderboard_settings (user_id, opted_in, opted_in_at) VALUES ($1, TRUE, now())",
        vec![alice.id.into()],
    )
    .await;

    App::truncate(ctx).await.expect("first truncate");
    App::truncate(ctx).await.expect("second truncate");
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_rules WHERE created_by IS NULL",
            vec![]
        )
        .await,
        8
    );
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_rules",
            vec![]
        )
        .await,
        8
    );
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM contribution_entries",
            vec![]
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            ctx,
            "SELECT COUNT(*)::bigint FROM member_leaderboard_settings",
            vec![]
        )
        .await,
        0
    );
    let state = contribution_ledger_state::Model::current(&ctx.db)
        .await
        .unwrap();
    assert_eq!((state.revision, state.public_revision), (0, 0));
}

// ---------------------------------------------------------------------------------------------
// Public eligibility and the public revision counter.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn writes_for_publicly_eligible_members_bump_the_public_revision() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "lb-pub-admin@example.test").await;
    let public = member(ctx, "lb-pub-public@example.test").await;
    let private = member(ctx, "lb-pub-private@example.test").await;
    exec(
        ctx,
        "UPDATE users SET public_profile_enabled = TRUE WHERE id = ANY($1)",
        vec![Value::from(vec![public.id, private.id])],
    )
    .await;
    exec(
        ctx,
        "INSERT INTO member_leaderboard_settings (user_id, opted_in, opted_in_at) VALUES ($1, TRUE, now())",
        vec![public.id.into()],
    )
    .await;

    let (first, _) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, first, private.id, admin.id).await;
    let outcome = complete(ctx).await;
    assert!(outcome.contribution_changes.public_member_ids.is_empty());
    let state = contribution_ledger_state::Model::current(&ctx.db)
        .await
        .unwrap();
    assert_eq!((state.revision, state.public_revision), (1, 0));

    let (second, _) = past_published_event(ctx, admin.id).await;
    checked_in_attendee(ctx, second, public.id, admin.id).await;
    let outcome = complete(ctx).await;
    assert_eq!(
        outcome.contribution_changes.public_member_ids,
        vec![public.id]
    );
    assert_eq!(
        outcome.contribution_changes.public_member_pids,
        vec![public.pid]
    );
    let state = contribution_ledger_state::Model::current(&ctx.db)
        .await
        .unwrap();
    assert_eq!((state.revision, state.public_revision), (2, 1));
}
