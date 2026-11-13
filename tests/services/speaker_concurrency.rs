//! Speaker workflow under concurrency (design 5.6, 7.10.1, 9.3, TC-SPK-01, TC-SPK-02,
//! TC-SPK-CON-01 (b)) and the `lock_timeout` path of the admin actions (3 s, `503`).
//!
//! Requests are released together by a `Barrier`, each on its own task and database connection
//! (`database.max_connections: 25` in `config/test.yaml`). No request may end in a 5xx: a lock
//! timeout (`503`) or a deadlock (`40P01`, `500`) would show up as one. Every round asserts the
//! final database state, so a lost update fails the test.

use std::{sync::Arc, time::Duration};

use event_platform::{
    app::App,
    models::_entities::{speaker_applications, speaker_profiles},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DbBackend, EntityTrait,
    PaginatorTrait, QueryFilter, Statement, TransactionTrait,
};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::support::{
    app_server, create_admin, create_speaker, create_user, login, reload, valid_application,
    TEST_PASSWORD,
};

const APPLICATIONS: &str = "/api/v1/me/speaker-applications";
const ADMIN_APPLICATIONS: &str = "/api/v1/admin/speaker-applications";
const ADMIN_USERS: &str = "/api/v1/admin/users";

struct Reply {
    status: u16,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    fn error_code(&self) -> String {
        self.json()["error"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn summary(&self) -> (u16, String) {
        (self.status, self.error_code())
    }
}

struct Call {
    path: String,
    token: String,
    body: Value,
}

fn call(path: impl Into<String>, token: &str, body: Value) -> Call {
    Call {
        path: path.into(),
        token: token.to_string(),
        body,
    }
}

/// Send these authenticated POSTs at the same moment. `TestServer` futures are not `Send`, so the
/// requests run as local tasks of one thread; the database work is still concurrent (own
/// connection per request).
async fn fire_all(server: &Arc<TestServer>, calls: Vec<Call>) -> Vec<Reply> {
    let local = tokio::task::LocalSet::new();
    let server = server.clone();
    local
        .run_until(async move {
            let barrier = Arc::new(Barrier::new(calls.len()));
            let handles: Vec<_> = calls
                .into_iter()
                .map(|c| {
                    let (server, barrier) = (server.clone(), barrier.clone());
                    tokio::task::spawn_local(async move {
                        barrier.wait().await;
                        let response = server
                            .post(&c.path)
                            .authorization_bearer(&c.token)
                            .json(&c.body)
                            .await;
                        Reply {
                            status: response.status_code().as_u16(),
                            body: response.text(),
                        }
                    })
                })
                .collect();
            let mut replies = Vec::new();
            for handle in handles {
                replies.push(handle.await.expect("request task"));
            }
            replies
        })
        .await
}

fn assert_no_server_errors(replies: &[Reply]) {
    for reply in replies {
        assert!(
            reply.status < 500,
            "5xx under concurrency ({}): {}",
            reply.status,
            reply.body
        );
    }
}

fn count(replies: &[Reply], status: u16, code: &str) -> usize {
    replies
        .iter()
        .filter(|r| r.status == status && (code.is_empty() || r.error_code() == code))
        .count()
}

/// A pending application inserted directly (the API path is covered elsewhere).
async fn pending_application(ctx: &AppContext, user_id: i64) -> speaker_applications::Model {
    speaker_applications::ActiveModel {
        user_id: Set(user_id),
        status: Set("pending".to_string()),
        headline: Set("Concurrent headline".to_string()),
        bio: Set("b".repeat(60)),
        expertise: Set(vec!["Rust".to_string()]),
        links: Set(json!([])),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert application")
}

async fn reload_application(ctx: &AppContext, id: i64) -> speaker_applications::Model {
    speaker_applications::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("application")
}

async fn profile_count(ctx: &AppContext, user_id: i64) -> u64 {
    speaker_profiles::Entity::find()
        .filter(speaker_profiles::Column::UserId.eq(user_id))
        .count(&ctx.db)
        .await
        .unwrap()
}

async fn applications_of(ctx: &AppContext, user_id: i64) -> Vec<speaker_applications::Model> {
    speaker_applications::Entity::find()
        .filter(speaker_applications::Column::UserId.eq(user_id))
        .all(&ctx.db)
        .await
        .unwrap()
}

struct Admins {
    first: String,
    second: String,
}

async fn two_admins(server: &TestServer, ctx: &AppContext) -> Admins {
    create_admin(ctx, "admin-one@example.test").await;
    create_admin(ctx, "admin-two@example.test").await;
    Admins {
        first: login(server, "admin-one@example.test", TEST_PASSWORD).await,
        second: login(server, "admin-two@example.test", TEST_PASSWORD).await,
    }
}

// ---------------------------------------------------------------------------------------------
// TC-SPK-01: one pending application per user
// ---------------------------------------------------------------------------------------------

async fn concurrent_submissions(concurrency: usize) {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let user = create_user(&ctx, "applicant@example.test", TEST_PASSWORD, true).await;
    let token = login(&server, "applicant@example.test", TEST_PASSWORD).await;

    let calls = (0..concurrency)
        .map(|_| call(APPLICATIONS, &token, valid_application()))
        .collect();
    let replies = fire_all(&server, calls).await;

    assert_no_server_errors(&replies);
    let summaries: Vec<_> = replies.iter().map(Reply::summary).collect();
    assert_eq!(
        count(&replies, 201, ""),
        1,
        "exactly one winner: {summaries:?}"
    );
    assert_eq!(
        count(&replies, 409, "application_already_pending"),
        concurrency - 1,
        "{summaries:?}"
    );
    let rows = applications_of(&ctx, user.id).await;
    assert_eq!(rows.len(), 1, "exactly one row");
    assert_eq!(rows[0].status, "pending");
    // The winner's body names the stored application.
    let winner = replies.iter().find(|r| r.status == 201).unwrap();
    assert_eq!(winner.json()["id"], rows[0].pid.to_string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn two_concurrent_submissions_create_one_pending_application() {
    concurrent_submissions(2).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ten_concurrent_submissions_create_one_pending_application() {
    concurrent_submissions(10).await;
}

// ---------------------------------------------------------------------------------------------
// TC-SPK-02: approve vs reject
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn approve_and_reject_race_has_one_winner_per_round() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let admins = two_admins(&server, &ctx).await;

    let (mut approved, mut rejected) = (0, 0);
    for round in 0..20 {
        let applicant = create_user(
            &ctx,
            &format!("round-{round}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let application = pending_application(&ctx, applicant.id).await;
        let base = format!("{ADMIN_APPLICATIONS}/{}", application.pid);

        let replies = fire_all(
            &server,
            vec![
                call(format!("{base}/approve"), &admins.first, json!({})),
                call(
                    format!("{base}/reject"),
                    &admins.second,
                    json!({"note": "Not this time."}),
                ),
            ],
        )
        .await;

        assert_no_server_errors(&replies);
        let summaries: Vec<_> = replies.iter().map(Reply::summary).collect();
        assert_eq!(count(&replies, 200, ""), 1, "round {round}: {summaries:?}");
        assert_eq!(
            count(&replies, 409, "application_not_pending"),
            1,
            "round {round}: {summaries:?}"
        );

        let app = reload_application(&ctx, application.id).await;
        let user = reload(&ctx, applicant.id).await;
        assert!(app.reviewed_by.is_some() && app.reviewed_at.is_some());
        match app.status.as_str() {
            "approved" => {
                approved += 1;
                assert_eq!(replies[0].status, 200, "round {round}: approve won");
                assert_eq!(user.role, "speaker", "round {round}");
                assert_eq!(profile_count(&ctx, applicant.id).await, 1, "round {round}");
                assert_eq!(user.token_version, applicant.token_version);
            }
            "rejected" => {
                rejected += 1;
                assert_eq!(replies[1].status, 200, "round {round}: reject won");
                assert_eq!(user.role, "user", "round {round}");
                assert_eq!(profile_count(&ctx, applicant.id).await, 0, "round {round}");
                assert_eq!(app.review_note.as_deref(), Some("Not this time."));
            }
            other => panic!("round {round}: unexpected status {other}"),
        }
    }
    eprintln!("approve vs reject: {approved} approved, {rejected} rejected");
}

// ---------------------------------------------------------------------------------------------
// approve vs suspend of the applicant
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn approve_and_suspend_applicant_race_ends_in_a_serialisable_state() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let admins = two_admins(&server, &ctx).await;

    let (mut approve_first, mut suspend_first) = (0, 0);
    for round in 0..20 {
        let applicant = create_user(
            &ctx,
            &format!("round-{round}@example.test"),
            TEST_PASSWORD,
            true,
        )
        .await;
        let application = pending_application(&ctx, applicant.id).await;

        let replies = fire_all(
            &server,
            vec![
                call(
                    format!("{ADMIN_APPLICATIONS}/{}/approve", application.pid),
                    &admins.first,
                    json!({}),
                ),
                call(
                    format!("{ADMIN_USERS}/{}/suspend", applicant.pid),
                    &admins.second,
                    json!({"reason": "Racing the approval."}),
                ),
            ],
        )
        .await;

        assert_no_server_errors(&replies);
        let summaries: Vec<_> = replies.iter().map(Reply::summary).collect();
        let (approve, suspend) = (&replies[0], &replies[1]);
        assert_eq!(suspend.status, 200, "round {round}: {summaries:?}");

        let app = reload_application(&ctx, application.id).await;
        let user = reload(&ctx, applicant.id).await;
        assert_eq!(user.status, "suspended", "round {round}");
        assert_eq!(
            user.token_version,
            applicant.token_version + 1,
            "round {round}"
        );
        if approve.status == 200 {
            // Approved first, then suspended: a suspended speaker with a profile.
            approve_first += 1;
            assert_eq!(app.status, "approved", "round {round}");
            assert_eq!(user.role, "speaker", "round {round}");
            assert_eq!(profile_count(&ctx, applicant.id).await, 1, "round {round}");
            // The approval committed before the suspension began: it held the applicant row
            // FOR UPDATE, so the suspension (which also needs that row) came strictly later.
            assert!(
                app.reviewed_at.expect("reviewed_at") < user.status_changed_at.expect("changed_at"),
                "round {round}: approval must precede the suspension"
            );
        } else {
            // Suspended first: the approval is refused and nothing else changed.
            suspend_first += 1;
            assert_eq!(approve.status, 409, "round {round}: {summaries:?}");
            assert_eq!(
                approve.error_code(),
                "applicant_not_active",
                "round {round}"
            );
            assert_eq!(app.status, "pending", "round {round}");
            assert!(app.reviewed_by.is_none(), "round {round}");
            assert_eq!(user.role, "user", "round {round}");
            assert_eq!(profile_count(&ctx, applicant.id).await, 0, "round {round}");
        }
    }
    eprintln!("approve vs suspend: {approve_first} approve-first, {suspend_first} suspend-first");
}

// ---------------------------------------------------------------------------------------------
// TC-SPK-CON-01 (b): revoke waits for a FOR SHARE holder
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn revoke_waits_for_a_for_share_lock_on_the_speaker_then_succeeds() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let admins = two_admins(&server, &ctx).await;
    let speaker = create_speaker(&ctx, "talker@example.test").await;

    // A transaction on its own connection holds the speaker row FOR SHARE, as a concurrent
    // profile update or application submit would.
    let holder = ctx.db.begin().await.unwrap();
    holder
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM users WHERE id = $1 FOR SHARE",
            [speaker.id.into()],
        ))
        .await
        .unwrap();

    let holder_pid: i32 = holder
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT pg_backend_pid() AS pid",
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "pid")
        .unwrap();

    let local = tokio::task::LocalSet::new();
    let (status, body) = local
        .run_until(async {
            let path = format!("{ADMIN_USERS}/{}/revoke-speaker", speaker.pid);
            let (server, token) = (server.clone(), admins.first.clone());
            let mut revoke = tokio::task::spawn_local(async move {
                let response = server
                    .post(&path)
                    .authorization_bearer(&token)
                    .json(&json!({"reason": "Code of conduct."}))
                    .await;
                (response.status_code().as_u16(), response.text())
            });

            // Prove that revoke is blocked on the holder's lock (not just slow): poll
            // pg_stat_activity until a backend waits on the holder's pid.
            let mut blocked = 0_i64;
            for _ in 0..100 {
                blocked = ctx
                    .db
                    .query_one_raw(Statement::from_sql_and_values(
                        DbBackend::Postgres,
                        "SELECT count(*)::bigint AS n FROM pg_stat_activity \
                         WHERE wait_event_type = 'Lock' AND $1 = ANY(pg_blocking_pids(pid))",
                        [holder_pid.into()],
                    ))
                    .await
                    .unwrap()
                    .unwrap()
                    .try_get("", "n")
                    .unwrap();
                if blocked > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(
                blocked > 0,
                "no backend waits on the holder's FOR SHARE lock"
            );

            // Still waiting after 500 ms (well below the 3 s lock_timeout).
            let early = tokio::time::timeout(Duration::from_millis(500), &mut revoke).await;
            assert!(
                early.is_err(),
                "revoke finished while the row was share-locked"
            );
            let during = reload(&ctx, speaker.id).await;
            assert_eq!(during.role, "speaker", "nothing is written while waiting");
            assert_eq!(during.token_version, speaker.token_version);

            holder.commit().await.unwrap();
            revoke.await.expect("revoke task")
        })
        .await;

    assert_eq!(status, 200, "{body}");
    let after = reload(&ctx, speaker.id).await;
    assert_eq!(after.role, "user");
    assert_eq!(after.token_version, speaker.token_version + 1);
    assert_eq!(profile_count(&ctx, speaker.id).await, 1, "profile is kept");
}

// ---------------------------------------------------------------------------------------------
// revoke vs suspend on the same speaker
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn revoke_and_suspend_race_both_succeed_and_bump_the_token_version_twice() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let server = Arc::new(app_server(&boot));
    let admins = two_admins(&server, &ctx).await;

    for round in 0..10 {
        let speaker = create_speaker(&ctx, &format!("talker-{round}@example.test")).await;
        let replies = fire_all(
            &server,
            vec![
                call(
                    format!("{ADMIN_USERS}/{}/revoke-speaker", speaker.pid),
                    &admins.first,
                    json!({"reason": "Revoking."}),
                ),
                call(
                    format!("{ADMIN_USERS}/{}/suspend", speaker.pid),
                    &admins.second,
                    json!({"reason": "Suspending."}),
                ),
            ],
        )
        .await;

        assert_no_server_errors(&replies);
        let summaries: Vec<_> = replies.iter().map(Reply::summary).collect();
        assert!(
            replies.iter().all(|r| r.status == 200),
            "round {round}: both succeed: {summaries:?}"
        );
        let after = reload(&ctx, speaker.id).await;
        assert_eq!(
            after.token_version,
            speaker.token_version + 2,
            "round {round}: one bump each, no lost update"
        );
        assert_eq!(after.role, "user", "round {round}");
        assert_eq!(after.status, "suspended", "round {round}");
        assert_eq!(profile_count(&ctx, speaker.id).await, 1, "round {round}");
    }
}

// ---------------------------------------------------------------------------------------------
// lock_timeout (3 s) -> 503 + Retry-After: 1
// ---------------------------------------------------------------------------------------------

async fn hold_for_update(ctx: &AppContext, table: &str, id: i64) -> sea_orm::DatabaseTransaction {
    let holder = ctx.db.begin().await.unwrap();
    holder
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!("SELECT id FROM {table} WHERE id = $1 FOR UPDATE"),
            [id.into()],
        ))
        .await
        .unwrap();
    holder
}

/// A 503 body is the app's `ErrorDetail` and says nothing about the database.
fn assert_service_unavailable_body(text: &str) {
    let body: Value = serde_json::from_str(text).expect("JSON body");
    assert_eq!(body["error"], "service_unavailable", "{text}");
    assert!(body["description"].is_string(), "{text}");
    for key in body.as_object().expect("object").keys() {
        assert!(
            ["error", "description", "errors"].contains(&key.as_str()),
            "unexpected key {key}: {text}"
        );
    }
    let lower = text.to_lowercase();
    for leak in [
        "55p03",
        "sqlstate",
        "lock_timeout",
        "lock timeout",
        "canceling",
        "postgres",
        "sqlx",
        "select ",
        "speaker_applications",
        "users",
    ] {
        assert!(!lower.contains(leak), "`{leak}` leaked: {text}");
    }
}

#[tokio::test]
#[serial]
async fn approve_on_a_locked_application_is_503_with_retry_after() {
    request::<App, _, _>(|request, ctx| async move {
        create_admin(&ctx, "boss@example.test").await;
        let token = login(&request, "boss@example.test", TEST_PASSWORD).await;
        let applicant = create_user(&ctx, "applicant@example.test", TEST_PASSWORD, true).await;
        let application = pending_application(&ctx, applicant.id).await;
        let path = format!("{ADMIN_APPLICATIONS}/{}/approve", application.pid);

        let holder = hold_for_update(&ctx, "speaker_applications", application.id).await;
        let started = std::time::Instant::now();
        let response = request
            .post(&path)
            .authorization_bearer(&token)
            .json(&json!({}))
            .await;
        let waited = started.elapsed();
        assert_eq!(response.status_code(), 503, "{}", response.text());
        assert_service_unavailable_body(&response.text());
        assert_eq!(
            response
                .maybe_header("retry-after")
                .map(|v| v.to_str().unwrap().to_string()),
            Some("1".to_string())
        );
        assert!(waited >= Duration::from_millis(2500), "waited {waited:?}");

        // Nothing changed, and once the lock is gone the same call succeeds.
        let untouched = reload_application(&ctx, application.id).await;
        assert_eq!(untouched.status, "pending");
        assert!(untouched.reviewed_by.is_none() && untouched.reviewed_at.is_none());
        assert!(untouched.review_note.is_none());
        assert_eq!(profile_count(&ctx, applicant.id).await, 0);
        assert_eq!(reload(&ctx, applicant.id).await.role, "user");
        holder.rollback().await.unwrap();
        let retry = request
            .post(&path)
            .authorization_bearer(&token)
            .json(&json!({}))
            .await;
        assert_eq!(retry.status_code(), 200, "{}", retry.text());
        assert!(retry.maybe_header("retry-after").is_none());
        assert_eq!(reload(&ctx, applicant.id).await.role, "speaker");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn suspend_on_a_locked_user_is_503_with_retry_after() {
    request::<App, _, _>(|request, ctx| async move {
        create_admin(&ctx, "boss@example.test").await;
        let token = login(&request, "boss@example.test", TEST_PASSWORD).await;
        let target = create_user(&ctx, "target@example.test", TEST_PASSWORD, true).await;
        let path = format!("{ADMIN_USERS}/{}/suspend", target.pid);

        let holder = hold_for_update(&ctx, "users", target.id).await;
        let started = std::time::Instant::now();
        let response = request
            .post(&path)
            .authorization_bearer(&token)
            .json(&json!({"reason": "Because."}))
            .await;
        let waited = started.elapsed();
        assert_eq!(response.status_code(), 503, "{}", response.text());
        assert_service_unavailable_body(&response.text());
        assert_eq!(
            response
                .maybe_header("retry-after")
                .map(|v| v.to_str().unwrap().to_string()),
            Some("1".to_string())
        );
        assert!(waited >= Duration::from_millis(2500), "waited {waited:?}");

        holder.rollback().await.unwrap();
        let after = reload(&ctx, target.id).await;
        assert_eq!(after.status, "active", "the timed-out call changed nothing");
        assert_eq!(after.token_version, target.token_version);
        assert_eq!(
            after.password_reset_generation,
            target.password_reset_generation
        );
        assert!(after.status_reason.is_none() && after.status_changed_at.is_none());
        let retry = request
            .post(&path)
            .authorization_bearer(&token)
            .json(&json!({"reason": "Because."}))
            .await;
        assert_eq!(retry.status_code(), 200, "{}", retry.text());
        assert_eq!(reload(&ctx, target.id).await.status, "suspended");
    })
    .await;
}
