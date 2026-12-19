//! Account groups under concurrency (Multi-account Switch level B, ADR-multi-account 3.8,
//! THREAT-MODEL T7, location "C"). Requests of one or more simulated browsers, each with its own
//! cookie jar, are released together by a `Barrier` against the real HTTP router. No flow may
//! answer 500, a 503 must carry `Retry-After`, no transaction may deadlock (the database's
//! `deadlocks` counter stays put), and the ADR 3.4 invariants hold afterwards.

use std::{sync::Arc, time::Duration};

use event_platform::{app::App, models::_entities::users};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, Statement, TransactionTrait};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;
use uuid::Uuid;

use crate::{
    requests::multi_account::{
        audits, csrf_for, enable_multi_account, make_users, me_status, member_of_user, member_rows,
        seed_group, session_by_id, session_of, ungrouped_session, Browser, GROUP, SESSION,
    },
    support::{
        all_set_cookies, app_server, create_admin, create_session_for_user, insert_event, reload,
        TestRequestSessionExt, TEST_PASSWORD,
    },
};

const SWITCH: &str = "/api/v1/auth/accounts/switch";
const REMOVE: &str = "/api/v1/auth/accounts/remove";
const REGROUP: &str = "/api/v1/auth/accounts/regroup";
const LOGIN: &str = "/api/v1/auth/login";
const PASSWORD: &str = "/api/v1/me/password";
const LOGOUT_ALL_DEVICES: &str = "/api/v1/auth/logout-all";
const FLAG: &str = "/api/v1/admin/settings/multi-account";
const NEW_PASSWORD: &str = "a brand new passphrase 2026";

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Method {
    Post,
    Patch,
}

/// One request of a simulated browser, prepared before the barrier.
#[derive(Clone)]
struct Call {
    jar: Browser,
    method: Method,
    path: String,
    body: Option<Value>,
    context: Option<Uuid>,
    delay: Duration,
}

impl Call {
    fn post(jar: &Browser, path: &str, body: Value) -> Self {
        Self {
            jar: jar.clone(),
            method: Method::Post,
            path: path.to_string(),
            body: Some(body),
            context: None,
            delay: Duration::ZERO,
        }
    }

    fn post_empty(jar: &Browser, path: &str) -> Self {
        Self {
            body: None,
            ..Self::post(jar, path, Value::Null)
        }
    }

    fn patch(jar: &Browser, path: &str, body: Value) -> Self {
        Self {
            method: Method::Patch,
            ..Self::post(jar, path, body)
        }
    }

    /// Declare the tab's account in `X-Account-Context`.
    fn with_account_context(mut self, pid: Uuid) -> Self {
        self.context = Some(pid);
        self
    }

    /// Send this long after the barrier, to spread the interleavings over rounds.
    fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

struct Reply {
    status: u16,
    body: String,
    retry_after: bool,
    set_cookies: Vec<String>,
    /// The browser's jar after this response was applied.
    jar: Browser,
}

impl Reply {
    fn code(&self) -> String {
        serde_json::from_str::<Value>(&self.body)
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or_default()
    }

    /// The value of a `Set-Cookie` for `name` that does not clear it.
    fn cookie(&self, name: &str) -> Option<String> {
        let prefix = format!("{name}=");
        self.set_cookies
            .iter()
            .filter(|c| c.starts_with(&prefix) && !c.contains("Max-Age=0"))
            .find_map(|c| {
                c.split(';')
                    .next()
                    .and_then(|pair| pair.split_once('='))
                    .map(|(_, v)| v.to_string())
            })
    }

    fn clears(&self, name: &str) -> bool {
        let prefix = format!("{name}=");
        self.set_cookies
            .iter()
            .any(|c| c.starts_with(&prefix) && c.contains("Max-Age=0"))
    }
}

async fn send(server: &TestServer, call: Call) -> Reply {
    let Call {
        mut jar,
        method,
        path,
        body,
        context,
        delay,
    } = call;
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    let builder = match method {
        Method::Post => server.post(&path),
        Method::Patch => server.patch(&path),
    };
    let mut request = jar
        .req(builder)
        .add_header("x-csrf-token", jar.csrf.clone().unwrap_or_default());
    if let Some(pid) = context {
        request = request.add_header("x-account-context", pid.to_string());
    }
    if let Some(body) = &body {
        request = request.json(body);
    }
    let response = request.await;
    jar.absorb(&response);
    Reply {
        status: response.status_code().as_u16(),
        body: response.text(),
        retry_after: response.maybe_header("retry-after").is_some(),
        set_cookies: all_set_cookies(&response),
        jar,
    }
}

/// Fetch every call's CSRF token, as a tab holds it before the user clicks.
async fn prepare(server: &TestServer, calls: Vec<Call>) -> Vec<Call> {
    let mut ready = Vec::with_capacity(calls.len());
    for mut call in calls {
        call.jar.refresh_csrf(server).await;
        ready.push(call);
    }
    ready
}

/// Send the calls at the same moment. `TestServer` futures are not `Send`, so the clients run as
/// local tasks of one thread; the server handles the requests concurrently on the runtime, each
/// on its own database connection.
async fn fire(server: &Arc<TestServer>, calls: Vec<Call>) -> Vec<Reply> {
    let calls = prepare(server, calls).await;
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async move {
            let barrier = Arc::new(Barrier::new(calls.len()));
            let handles: Vec<_> = calls
                .into_iter()
                .map(|call| {
                    let (server, barrier) = (server.clone(), barrier.clone());
                    tokio::task::spawn_local(async move {
                        barrier.wait().await;
                        send(&server, call).await
                    })
                })
                .collect();
            let mut replies = Vec::with_capacity(handles.len());
            for handle in handles {
                replies.push(handle.await.expect("request task"));
            }
            replies
        })
        .await
}

/// Send the calls while `holder` keeps a row lock they all need; release it once every call
/// waits on a lock, so they contend for it at the same moment.
async fn fire_holding(
    server: &Arc<TestServer>,
    ctx: &AppContext,
    calls: Vec<Call>,
    holder: DatabaseTransaction,
) -> Vec<Reply> {
    let calls = prepare(server, calls).await;
    let waiters = i64::try_from(calls.len()).unwrap();
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async move {
            let handles: Vec<_> = calls
                .into_iter()
                .map(|call| {
                    let server = server.clone();
                    tokio::task::spawn_local(async move { send(&server, call).await })
                })
                .collect();
            wait_for_lock_waiters(ctx, waiters).await;
            holder.commit().await.expect("release the held lock");
            let mut replies = Vec::with_capacity(handles.len());
            for handle in handles {
                replies.push(handle.await.expect("request task"));
            }
            replies
        })
        .await
}

async fn count(ctx: &AppContext, sql: &str, values: Vec<sea_orm::Value>) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            values,
        ))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
        .expect("one row")
        .try_get("", "n")
        .expect("n")
}

async fn wait_for_lock_waiters(ctx: &AppContext, n: i64) {
    for _ in 0..500 {
        let waiting = count(
            ctx,
            "SELECT count(*)::bigint AS n FROM pg_stat_activity \
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
            vec![],
        )
        .await;
        if waiting >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{n} requests never waited on the held lock");
}

/// A transaction holding `sql` (a `SELECT ... FOR UPDATE`).
async fn hold(ctx: &AppContext, sql: &str, values: Vec<sea_orm::Value>) -> DatabaseTransaction {
    let holder = ctx.db.begin().await.expect("begin");
    holder
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            values,
        ))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
    holder
}

async fn deadlocks(ctx: &AppContext) -> i64 {
    count(
        ctx,
        "SELECT deadlocks AS n FROM pg_stat_database WHERE datname = current_database()",
        vec![],
    )
    .await
}

/// Backends flush their statistics at most once a second while idle, so wait before comparing.
async fn assert_no_new_deadlocks(ctx: &AppContext, before: i64) {
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(deadlocks(ctx).await, before, "a flow deadlocked (40P01)");
}

/// No 5xx at all: these flows take a handful of short locks and never wait long.
fn assert_no_server_error(replies: &[Reply]) {
    for reply in replies {
        assert!(
            reply.status < 500,
            "{} under concurrency: {}",
            reply.status,
            reply.body
        );
    }
}

/// No 500; a 503 (a lock timeout, or the A2 re-read) must carry `Retry-After`.
fn assert_no_500_and_retryable_503(replies: &[Reply]) {
    for reply in replies {
        assert_ne!(reply.status, 500, "500 under concurrency: {}", reply.body);
        if reply.status == 503 {
            assert!(reply.retry_after, "503 without Retry-After: {}", reply.body);
        } else {
            assert!(reply.status < 500, "{}: {}", reply.status, reply.body);
        }
    }
}

/// ADR 3.4: at most 5 members per group (INV-4), a session in at most one group, a user at most
/// once per group, and every member session either NULL or belonging to the member's user.
async fn assert_group_invariants(ctx: &AppContext) {
    for (broken, sql) in [
        (
            "a group with more than 5 members",
            "SELECT count(*)::bigint AS n FROM (SELECT group_id FROM account_session_group_members \
             GROUP BY group_id HAVING count(*) > 5) g",
        ),
        (
            "a session in two groups",
            "SELECT count(*)::bigint AS n FROM (SELECT session_id \
             FROM account_session_group_members WHERE session_id IS NOT NULL \
             GROUP BY session_id HAVING count(*) > 1) s",
        ),
        (
            "a user twice in one group",
            "SELECT count(*)::bigint AS n FROM (SELECT group_id, user_id \
             FROM account_session_group_members GROUP BY group_id, user_id \
             HAVING count(*) > 1) u",
        ),
        (
            "a member pointing at another user's session",
            "SELECT count(*)::bigint AS n FROM account_session_group_members m \
             JOIN user_sessions s ON s.id = m.session_id WHERE s.user_id <> m.user_id",
        ),
    ] {
        assert_eq!(count(ctx, sql, vec![]).await, 0, "{broken}");
    }
}

async fn valid_sessions(ctx: &AppContext, user_id: i64) -> i64 {
    count(
        ctx,
        "SELECT count(*)::bigint AS n FROM user_sessions \
         WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now()",
        vec![user_id.into()],
    )
    .await
}

async fn members_of_group(ctx: &AppContext, group_id: i64) -> i64 {
    count(
        ctx,
        "SELECT count(*)::bigint AS n FROM account_session_group_members WHERE group_id = $1",
        vec![group_id.into()],
    )
    .await
}

/// The member row of `user` points at a session that is still valid.
async fn assert_member_session_valid(ctx: &AppContext, user: &users::Model) {
    let member = member_of_user(ctx, user).await.expect("still a member");
    let session = session_by_id(ctx, member.session_id.expect("member session")).await;
    assert!(
        session.revoked_at.is_none() && session.expires_at > chrono::Utc::now(),
        "{} must keep a valid member session",
        user.email
    );
}

fn add_body(email: &str) -> Value {
    json!({ "email": email, "password": TEST_PASSWORD, "intent": "add_account" })
}

fn account(id: Uuid) -> Value {
    json!({ "account_id": id })
}

fn password_change() -> Value {
    json!({ "current_password": TEST_PASSWORD, "new_password": NEW_PASSWORD })
}

/// MA-T7-02 expectations for two additions that raced: exactly one 200, the other 409
/// `account_group_changed` (or `account_limit_reached`), no 500 from the unique violation, no
/// response clears the group cookie, and the loser's user got no valid session.
async fn assert_one_add_won(ctx: &AppContext, replies: &[Reply], added: [&users::Model; 2]) {
    assert_no_server_error(replies);
    for reply in replies {
        assert!(!reply.clears(GROUP), "no response clears the group cookie");
    }
    let winners: Vec<usize> = (0..2).filter(|i| replies[*i].status == 200).collect();
    assert_eq!(
        winners.len(),
        1,
        "exactly one addition wins: {}",
        replies[0].body
    );
    let loser = 1 - winners[0];
    assert_eq!(replies[loser].status, 409, "{}", replies[loser].body);
    assert!(
        matches!(
            replies[loser].code().as_str(),
            "account_group_changed" | "account_limit_reached"
        ),
        "{}",
        replies[loser].body
    );
    assert!(
        replies[winners[0]].cookie(GROUP).is_some(),
        "the join rotates the token"
    );
    assert_eq!(
        valid_sessions(ctx, added[loser].id).await,
        0,
        "the loser's user has no new session"
    );
    assert!(member_of_user(ctx, added[loser]).await.is_none());
    assert!(member_of_user(ctx, added[winners[0]]).await.is_some());
}

async fn boot() -> (loco_rs::boot::BootResult, Arc<TestServer>) {
    let boot = boot_test::<App>().await.expect("boot_test");
    let server = Arc::new(app_server(&boot));
    enable_multi_account(&boot.app_context).await;
    (boot, server)
}

// ---------------------------------------------------------------------------------------------
// MA-T7-01, MA-T7-01b: parallel switches
// ---------------------------------------------------------------------------------------------

/// MA-T7-01: two parallel switches (to B and to C) with the same cookies. No 5xx; B and C keep
/// valid member sessions; each response's cookie authenticates as its target, so whichever the
/// client applies last works; the ordinary departing session stays valid.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_01_parallel_switches_to_two_members() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    for round in 0..5 {
        let u = make_users(ctx, &format!("ma-t7-01-{round}"), 3).await;
        let seeded = seed_group(ctx, &[&u[0], &u[1], &u[2]]).await;
        let jar = seeded.browser(0);
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, SWITCH, account(seeded.members[1].member.pid)),
                Call::post(&jar, SWITCH, account(seeded.members[2].member.pid)),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        for (reply, target) in replies.iter().zip([&u[1], &u[2]]) {
            assert_eq!(reply.status, 200, "{}", reply.body);
            assert!(!reply.clears(GROUP));
            let cookie = reply.cookie(SESSION).expect("target cookie");
            assert_eq!(me_status(&server, &cookie).await, 200);
            assert_eq!(session_of(ctx, &cookie).await.user_id, target.id);
        }
        assert_member_session_valid(ctx, &u[1]).await;
        assert_member_session_valid(ctx, &u[2]).await;
        assert_eq!(me_status(&server, &seeded.members[0].token).await, 200);
    }
    assert_no_new_deadlocks(ctx, before).await;
}

/// MA-T7-01b: two parallel switches to the same member B. No 5xx; B stays a member with a valid
/// session; exactly one of the two cookies is valid (the later rotation). Applied in either
/// order, the jar ends with a valid B cookie or in chooser state, from which one more switch
/// succeeds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_01b_parallel_switches_to_one_member() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    for round in 0..5 {
        let u = make_users(ctx, &format!("ma-t7-01b-{round}"), 2).await;
        let seeded = seed_group(ctx, &[&u[0], &u[1]]).await;
        let jar = seeded.browser(0);
        let b_id = seeded.members[1].member.pid;
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, SWITCH, account(b_id)),
                Call::post(&jar, SWITCH, account(b_id)),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        let mut valid = 0;
        for reply in &replies {
            assert_eq!(reply.status, 200, "{}", reply.body);
            let cookie = reply.cookie(SESSION).expect("target cookie");
            if me_status(&server, &cookie).await == 200 {
                valid += 1;
            }
        }
        assert_eq!(valid, 1, "only the later rotation's cookie is valid");
        assert_member_session_valid(ctx, &u[1]).await;

        for last in [0, 1] {
            let mut client = replies[last].jar.clone();
            let cookie = client.session.clone().expect("session cookie");
            if me_status(&server, &cookie).await == 200 {
                assert_eq!(session_of(ctx, &cookie).await.user_id, u[1].id);
                continue;
            }
            let again = client.switch_to(&server, b_id).await;
            assert_eq!(again.status_code(), 200, "{}", again.text());
            let cookie = client.session.clone().expect("session cookie");
            assert_eq!(me_status(&server, &cookie).await, 200);
        }
    }
    assert_no_new_deadlocks(ctx, before).await;
}

// ---------------------------------------------------------------------------------------------
// MA-T7-02: parallel additions
// ---------------------------------------------------------------------------------------------

/// MA-T7-02 (group lock): four members; two Add Account requests with the same group token both
/// wait on the group row lock, then contend. The second fails the token re-check under the lock.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_02_two_adds_with_one_token_wait_on_the_group_lock() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    let u = make_users(ctx, "ma-t7-02-lock", 6).await;
    let seeded = seed_group(ctx, &[&u[0], &u[1], &u[2], &u[3]]).await;
    let jar = seeded.browser(0);
    let holder = hold(
        ctx,
        "SELECT id FROM account_session_groups WHERE id = $1 FOR UPDATE",
        vec![seeded.group_id.into()],
    )
    .await;
    let replies = fire_holding(
        &server,
        ctx,
        vec![
            Call::post(&jar, LOGIN, add_body(&u[4].email)),
            Call::post(&jar, LOGIN, add_body(&u[5].email)),
        ],
        holder,
    )
    .await;
    assert_one_add_won(ctx, &replies, [&u[4], &u[5]]).await;
    assert_eq!(members_of_group(ctx, seeded.group_id).await, 5);
    assert_no_new_deadlocks(ctx, before).await;
}

/// MA-T7-02 (after commit): the second addition resolves the group only after the first one
/// committed and rotated the token; its old token is stale, so it answers 409 without touching
/// the cookie.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_02_add_after_a_committed_add_sees_a_stale_token() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let u = make_users(ctx, "ma-t7-02-seq", 6).await;
    let seeded = seed_group(ctx, &[&u[0], &u[1], &u[2], &u[3]]).await;
    let jar = seeded.browser(0);
    let calls = prepare(
        &server,
        vec![
            Call::post(&jar, LOGIN, add_body(&u[4].email)),
            Call::post(&jar, LOGIN, add_body(&u[5].email)),
        ],
    )
    .await;
    let mut replies = Vec::new();
    for call in calls {
        replies.push(send(&server, call).await);
    }
    assert_eq!(replies[0].status, 200, "{}", replies[0].body);
    assert_eq!(
        replies[1].code(),
        "account_group_changed",
        "{}",
        replies[1].body
    );
    assert_one_add_won(ctx, &replies, [&u[4], &u[5]]).await;
    assert_eq!(members_of_group(ctx, seeded.group_id).await, 5);
}

/// MA-T7-02 (no group yet): two first Add Account requests from one single-account browser. While
/// both wait on the flag row they are released together: both try to adopt the same session and
/// `uq_account_session_group_members_session` refuses the second (409, no 500). Sequentially, the
/// second sees its session already grouped (status `stale`, 409). Either way one group of two.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_02_two_first_adds_from_one_ungrouped_browser() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;

    let u = make_users(ctx, "ma-t7-02-first", 3).await;
    let (raw, _) = ungrouped_session(ctx, &u[0]).await;
    let jar = Browser::with(Some(&raw), None);
    let holder = hold(
        ctx,
        "SELECT key FROM system_feature_flags WHERE key = 'multi_account_enabled' FOR UPDATE",
        vec![],
    )
    .await;
    let replies = fire_holding(
        &server,
        ctx,
        vec![
            Call::post(&jar, LOGIN, add_body(&u[1].email)),
            Call::post(&jar, LOGIN, add_body(&u[2].email)),
        ],
        holder,
    )
    .await;
    assert_one_add_won(ctx, &replies, [&u[1], &u[2]]).await;
    let a_member = member_of_user(ctx, &u[0]).await.expect("A adopted");
    assert_eq!(members_of_group(ctx, a_member.group_id).await, 2);
    assert_eq!(member_rows(ctx).await.len(), 2, "one group of two");

    let v = make_users(ctx, "ma-t7-02-first-seq", 3).await;
    let (raw, _) = ungrouped_session(ctx, &v[0]).await;
    let jar = Browser::with(Some(&raw), None);
    let calls = prepare(
        &server,
        vec![
            Call::post(&jar, LOGIN, add_body(&v[1].email)),
            Call::post(&jar, LOGIN, add_body(&v[2].email)),
        ],
    )
    .await;
    let mut replies = Vec::new();
    for call in calls {
        replies.push(send(&server, call).await);
    }
    assert_eq!(replies[0].status, 200, "{}", replies[0].body);
    assert_eq!(
        replies[1].code(),
        "account_group_changed",
        "{}",
        replies[1].body
    );
    assert_one_add_won(ctx, &replies, [&v[1], &v[2]]).await;
    let v_member = member_of_user(ctx, &v[0]).await.expect("adopted");
    assert_eq!(members_of_group(ctx, v_member.group_id).await, 2);
    assert_no_new_deadlocks(ctx, before).await;
}

// ---------------------------------------------------------------------------------------------
// MA-T7-03, MA-T7-04: switch against remove and against a password change
// ---------------------------------------------------------------------------------------------

/// MA-T7-03: a switch to B in parallel with the removal of B. The removal always succeeds; the
/// switch either answered 200 first (its cookie then answers 401) or 409/404; no cookie ever
/// names a session that a member row still lists after the removal.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_03_switch_races_the_removal_of_its_target() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    for round in 0..5 {
        let u = make_users(ctx, &format!("ma-t7-03-{round}"), 3).await;
        let seeded = seed_group(ctx, &[&u[0], &u[1], &u[2]]).await;
        let jar = seeded.browser(0);
        let b_id = seeded.members[1].member.pid;
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, SWITCH, account(b_id)),
                Call::post(&jar, REMOVE, account(b_id)),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        let (switch, remove) = (&replies[0], &replies[1]);
        assert_eq!(remove.status, 200, "{}", remove.body);
        match switch.status {
            200 => {
                let cookie = switch.cookie(SESSION).expect("target cookie");
                assert_eq!(
                    me_status(&server, &cookie).await,
                    401,
                    "removed after the switch"
                );
            }
            404 | 409 => assert!(
                matches!(
                    switch.code().as_str(),
                    "account_not_found" | "account_group_changed"
                ),
                "{}",
                switch.body
            ),
            other => panic!("switch answered {other}: {}", switch.body),
        }
        assert!(member_of_user(ctx, &u[1]).await.is_none());
        assert_member_session_valid(ctx, &u[2]).await;
    }
    assert_no_new_deadlocks(ctx, before).await;
}

/// MA-T7-04: a switch to B in parallel with B's password change on another device. Both lock B's
/// user row, so they serialize: either the switch answered 200 first and its cookie answers 401
/// once the password change committed, or the switch was refused (403 `session_ended`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_04_switch_races_the_targets_password_change() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    for round in 0..4 {
        let u = make_users(ctx, &format!("ma-t7-04-{round}"), 2).await;
        let seeded = seed_group(ctx, &[&u[0], &u[1]]).await;
        let jar = seeded.browser(0);
        let (device_raw, _) = ungrouped_session(ctx, &u[1]).await;
        let device = Browser::with(Some(&device_raw), None);
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, SWITCH, account(seeded.members[1].member.pid)),
                Call::post(&device, PASSWORD, password_change()),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        let (switch, change) = (&replies[0], &replies[1]);
        assert_eq!(change.status, 200, "{}", change.body);
        match switch.status {
            200 => {
                let cookie = switch.cookie(SESSION).expect("target cookie");
                assert_eq!(me_status(&server, &cookie).await, 401);
            }
            403 => assert_eq!(switch.code(), "account_reauth_required", "{}", switch.body),
            other => panic!("switch answered {other}: {}", switch.body),
        }
        let fresh = change.cookie(SESSION).expect("replacement session");
        assert_eq!(me_status(&server, &fresh).await, 200);
    }
    assert_no_new_deadlocks(ctx, before).await;
}

// ---------------------------------------------------------------------------------------------
// MA-T7-05 (= MA-T12-04): kiosk lock against an addition
// ---------------------------------------------------------------------------------------------

/// MA-T7-05, MA-T12-04: a kiosk lock of A's session in parallel with Add Account B in A's
/// browser. Exactly one wins (lock 200 and add 403 `kiosk_session_locked`, or add 200 and lock
/// 409 `kiosk_requires_single_account`), and no locked session ever sits in a group with two or
/// more members (INV-8).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_05_ma_t12_04_kiosk_lock_races_an_addition() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    let admin = create_admin(ctx, "ma-t7-05-admin@example.test").await;
    let ev_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[
            ("starts_at", "now() + interval '30 minutes'"),
            ("ends_at", "now() + interval '3 hours'"),
        ],
    )
    .await;
    let config_session = create_session_for_user(ctx, &admin).await;
    let put = server
        .put(&format!("/api/v1/admin/events/{ev_pid}/kiosk/config"))
        .with_session(&config_session)
        .json(&json!({
            "exit_pin": "654321",
            "auto_reset_seconds": 4,
            "allow_manual_lookup": true,
            "allow_badge_print": true,
            "default_badge_layout": "a4_8up"
        }))
        .await;
    assert_eq!(put.status_code(), 200, "{}", put.text());
    let lock_path = format!("/api/v1/admin/events/{ev_pid}/kiosk/lock");

    for round in 0..6 {
        let added = make_users(ctx, &format!("ma-t7-05-{round}"), 1).await;
        let (raw, session) = ungrouped_session(ctx, &admin).await;
        let jar = Browser::with(Some(&raw), None);
        let replies = fire(
            &server,
            vec![
                Call::post_empty(&jar, &lock_path),
                Call::post(&jar, LOGIN, add_body(&added[0].email)),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        let (lock, add) = (&replies[0], &replies[1]);
        match (lock.status, add.status) {
            (200, 403) => {
                assert_eq!(add.code(), "kiosk_session_locked", "{}", add.body);
                assert!(member_of_user(ctx, &added[0]).await.is_none());
            }
            (409, 200) => {
                assert_eq!(
                    lock.code(),
                    "kiosk_requires_single_account",
                    "{}",
                    lock.body
                );
                assert!(session_by_id(ctx, session.id)
                    .await
                    .kiosk_locked_event_id
                    .is_none());
            }
            other => panic!(
                "lock and add answered {other:?}: {} / {}",
                lock.body, add.body
            ),
        }
        assert_eq!(
            count(
                ctx,
                "SELECT count(*)::bigint AS n FROM user_sessions s \
                 JOIN account_session_group_members m ON m.session_id = s.id \
                 WHERE s.kiosk_locked_event_id IS NOT NULL \
                   AND (SELECT count(*) FROM account_session_group_members o \
                        WHERE o.group_id = m.group_id) >= 2",
                vec![],
            )
            .await,
            0,
            "a kiosk-locked session in a group with other members"
        );
    }
    assert_no_new_deadlocks(ctx, before).await;
}

// ---------------------------------------------------------------------------------------------
// MA-T7-06: mixed rounds
// ---------------------------------------------------------------------------------------------

/// MA-T7-06: 50 rounds, each releasing together an addition, a switch, a removal, a Regroup
/// (with a lost token on even rounds, with the valid token on odd ones) and a password change
/// (of another member on even rounds, of the active member itself on odd ones), all in one
/// browser group of four. No 500, 503 only with `Retry-After`, no deadlock, and after every
/// round: at most 5 members per group, a session in at most one group, a user at most once per
/// group, every member session NULL or the member's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_06_mixed_rounds_keep_the_group_invariants() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    let mut statuses = std::collections::BTreeMap::<(usize, u16), usize>::new();
    for round in 0..50 {
        let u = make_users(ctx, &format!("ma-t7-06-{round}"), 5).await;
        let seeded = seed_group(ctx, &[&u[0], &u[1], &u[2], &u[3]]).await;
        let jar = seeded.browser(0);
        let (regroup_jar, change_jar) = if round % 2 == 0 {
            (
                Browser::with(Some(&seeded.members[0].token), None),
                seeded.browser(3),
            )
        } else {
            (jar.clone(), jar.clone())
        };
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, LOGIN, add_body(&u[4].email)),
                Call::post(&jar, SWITCH, account(seeded.members[1].member.pid)),
                Call::post(&jar, REMOVE, account(seeded.members[2].member.pid)),
                Call::post(&regroup_jar, REGROUP, json!({})),
                Call::post(&change_jar, PASSWORD, password_change()),
            ],
        )
        .await;
        assert_no_500_and_retryable_503(&replies);
        for (op, reply) in replies.iter().enumerate() {
            *statuses.entry((op, reply.status)).or_default() += 1;
        }
        assert_group_invariants(ctx).await;
    }
    assert_no_new_deadlocks(ctx, before).await;
    println!("MA-T7-06 (operation index, status) counts: {statuses:?}");
}

// ---------------------------------------------------------------------------------------------
// MA-T7-07, MA-T7-08: in-flight requests and the flag toggle
// ---------------------------------------------------------------------------------------------

/// MA-T7-07: ordinary A sends a mutation with A's cookie and header A; while it waits for A's
/// user row, a switch to B commits; then the mutation proceeds and is attributed to A, not B.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_07_in_flight_mutation_completes_as_its_sender() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let u = make_users(ctx, "ma-t7-07", 2).await;
    let seeded = seed_group(ctx, &[&u[0], &u[1]]).await;
    let jar = seeded.browser(0);
    let calls = prepare(
        &server,
        vec![
            Call::patch(&jar, "/api/v1/me", json!({ "name": "Renamed in flight" }))
                .with_account_context(u[0].pid),
            Call::post(&jar, SWITCH, account(seeded.members[1].member.pid)),
        ],
    )
    .await;
    let mut calls = calls.into_iter();
    let (mutation, switch) = (calls.next().unwrap(), calls.next().unwrap());
    // `FOR NO KEY UPDATE` blocks the profile update's `FOR UPDATE` on A, but not the foreign key
    // checks of the switch's audit row.
    let holder = hold(
        ctx,
        "SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE",
        vec![u[0].id.into()],
    )
    .await;
    let local = tokio::task::LocalSet::new();
    let (mutated, switched) = local
        .run_until(async {
            let server2 = server.clone();
            let in_flight = tokio::task::spawn_local(async move { send(&server2, mutation).await });
            wait_for_lock_waiters(ctx, 1).await;
            let switched = send(&server, switch).await;
            holder.commit().await.expect("release A's row");
            (in_flight.await.expect("mutation task"), switched)
        })
        .await;
    assert_eq!(switched.status, 200, "{}", switched.body);
    assert_eq!(mutated.status, 200, "{}", mutated.body);
    assert_eq!(reload(ctx, u[0].id).await.name, "Renamed in flight");
    assert_eq!(reload(ctx, u[1].id).await.name, u[1].name, "B is untouched");
}

/// MA-T7-08: the flag turned off in parallel with a switch. The switch either answered 200 before
/// the toggle (target rotated, `account_switched` row) or 403 `multi_account_disabled` with
/// nothing applied (target token unchanged, no row, departing session valid).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_08_flag_toggle_races_a_switch() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    let admin = create_admin(ctx, "ma-t7-08-admin@example.test").await;
    let admin_session = create_session_for_user(ctx, &admin).await;
    let admin_jar = Browser::with(Some(&admin_session.secret), None);
    for round in 0..6 {
        enable_multi_account(ctx).await;
        let u = make_users(ctx, &format!("ma-t7-08-{round}"), 2).await;
        let seeded = seed_group(ctx, &[&u[0], &u[1]]).await;
        let jar = seeded.browser(0);
        let target_hash = seeded.members[1].session.token_hash.clone();
        let switched_before = audits(ctx, "account_switched").await.len();
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, SWITCH, account(seeded.members[1].member.pid)),
                Call::patch(&admin_jar, FLAG, json!({ "enabled": false })),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        let (switch, toggle) = (&replies[0], &replies[1]);
        assert_eq!(toggle.status, 200, "{}", toggle.body);
        let target = session_by_id(ctx, seeded.members[1].session.id).await;
        let switched_after = audits(ctx, "account_switched").await.len();
        match switch.status {
            200 => {
                let cookie = switch.cookie(SESSION).expect("target cookie");
                assert_eq!(me_status(&server, &cookie).await, 200);
                assert_ne!(target.token_hash, target_hash);
                assert_eq!(switched_after, switched_before + 1);
            }
            403 => {
                assert_eq!(switch.code(), "multi_account_disabled", "{}", switch.body);
                assert_eq!(target.token_hash, target_hash, "never partially applied");
                assert_eq!(switched_after, switched_before);
                assert_eq!(me_status(&server, &seeded.members[0].token).await, 200);
            }
            other => panic!("switch answered {other}: {}", switch.body),
        }
    }
    assert_no_new_deadlocks(ctx, before).await;
}

// ---------------------------------------------------------------------------------------------
// MA-T7-12, MA-T7-13, MA-T7-14: revocations against group operations
// ---------------------------------------------------------------------------------------------

/// MA-T7-12 (password change): over 50 rounds, active member B changes its password while the
/// same browser removes B. No deadlock and no 5xx. When Remove wins, the password change answers
/// 401 and issues no replacement session (INV-14); when the flow wins, Remove deletes the
/// repointed member (or, sent after the old session ended, is refused and the member keeps the
/// replacement session).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_12_password_change_races_the_removal_of_that_member() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    for round in 0..50u64 {
        let u = make_users(ctx, &format!("ma-t7-12-pw-{round}"), 2).await;
        let seeded = seed_group(ctx, &[&u[0], &u[1]]).await;
        let jar = seeded.browser(1);
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, PASSWORD, password_change()),
                Call::post(&jar, REMOVE, account(seeded.members[1].member.pid))
                    .after(Duration::from_millis((round % 10) * 15)),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        let (change, remove) = (&replies[0], &replies[1]);
        match (change.status, remove.status) {
            (401, 200) => {
                assert_eq!(
                    valid_sessions(ctx, u[1].id).await,
                    0,
                    "no replacement (INV-14)"
                );
                assert!(member_of_user(ctx, &u[1]).await.is_none());
            }
            (200, 200) => {
                assert!(member_of_user(ctx, &u[1]).await.is_none());
                let fresh = change.cookie(SESSION).expect("replacement");
                let fresh = session_of(ctx, &fresh).await;
                assert_eq!(fresh.revoked_reason.as_deref(), Some("account_removed"));
            }
            (200, 403 | 404 | 409) => {
                let fresh = change.cookie(SESSION).expect("replacement");
                let member = member_of_user(ctx, &u[1]).await.expect("still a member");
                assert_eq!(member.session_id, Some(session_of(ctx, &fresh).await.id));
                assert_eq!(me_status(&server, &fresh).await, 200);
            }
            other => panic!(
                "password change and remove answered {other:?}: {} / {}",
                change.body, remove.body
            ),
        }
        assert_member_session_valid(ctx, &u[0]).await;
    }
    assert_no_new_deadlocks(ctx, before).await;
}

/// MA-T7-12 (Logout All Devices): over 50 rounds, A signs out of all devices while the same
/// browser removes A. No deadlock and no 5xx; either order leaves A without a valid session and
/// without a member row, and B intact.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_12_logout_all_devices_races_the_removal_of_that_member() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    for round in 0..50u64 {
        let u = make_users(ctx, &format!("ma-t7-12-lad-{round}"), 2).await;
        let seeded = seed_group(ctx, &[&u[0], &u[1]]).await;
        let jar = seeded.browser(0);
        let replies = fire(
            &server,
            vec![
                Call::post_empty(&jar, LOGOUT_ALL_DEVICES),
                Call::post(&jar, REMOVE, account(seeded.members[0].member.pid))
                    .after(Duration::from_millis((round % 10) * 5)),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        let (everywhere, remove) = (&replies[0], &replies[1]);
        match (everywhere.status, remove.status) {
            (401, 200) | (204, 403 | 404 | 409) => {}
            other => panic!(
                "logout-all and remove answered {other:?}: {} / {}",
                everywhere.body, remove.body
            ),
        }
        assert_eq!(valid_sessions(ctx, u[0].id).await, 0);
        assert!(member_of_user(ctx, &u[0]).await.is_none());
        assert_member_session_valid(ctx, &u[1]).await;
    }
    assert_no_new_deadlocks(ctx, before).await;
}

/// MA-T7-13: privileged A (an admin). A request sent with A's cookie and header A that reaches
/// the server after the switch to B committed answers 401 and runs neither as A nor as B. Sent
/// in parallel with the switch, such a request either completes as A (it was ahead of the
/// switch) or answers 401; never as B, never 5xx.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_13_privileged_requests_after_the_switch_are_401() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "ma-t7-13-admin@example.test").await;
    let others = make_users(ctx, "ma-t7-13", 1).await;
    let seeded = seed_group(ctx, &[&admin, &others[0]]).await;
    let mut jar = seeded.browser(0);
    let a_tab = {
        let mut tab = seeded.browser(0);
        tab.csrf = Some(csrf_for(ctx, &seeded.members[0].session));
        tab
    };
    assert_eq!(
        jar.switch_to(&server, seeded.members[1].member.pid)
            .await
            .status_code(),
        200
    );
    assert_eq!(
        session_of(ctx, &seeded.members[0].token)
            .await
            .revoked_reason
            .as_deref(),
        Some("privileged_switched_away")
    );
    let late = send(
        &server,
        Call::patch(&a_tab, "/api/v1/me", json!({ "name": "Sent as A" }))
            .with_account_context(admin.pid),
    )
    .await;
    assert_eq!(late.status, 401, "{}", late.body);
    assert_eq!(me_status(&server, &seeded.members[0].token).await, 401);
    assert_eq!(reload(ctx, admin.id).await.name, admin.name);
    assert_eq!(reload(ctx, others[0].id).await.name, others[0].name);

    for round in 0..5 {
        let admin = create_admin(ctx, &format!("ma-t7-13-admin-{round}@example.test")).await;
        let others = make_users(ctx, &format!("ma-t7-13-{round}"), 1).await;
        let seeded = seed_group(ctx, &[&admin, &others[0]]).await;
        let jar = seeded.browser(0);
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, SWITCH, account(seeded.members[1].member.pid)),
                Call::patch(&jar, "/api/v1/me", json!({ "name": "Raced as A" }))
                    .with_account_context(admin.pid),
            ],
        )
        .await;
        assert_no_server_error(&replies);
        assert_eq!(replies[0].status, 200, "{}", replies[0].body);
        match replies[1].status {
            200 => assert_eq!(reload(ctx, admin.id).await.name, "Raced as A"),
            401 => assert_eq!(reload(ctx, admin.id).await.name, admin.name),
            other => panic!("in-flight request answered {other}: {}", replies[1].body),
        }
        assert_eq!(
            reload(ctx, others[0].id).await.name,
            others[0].name,
            "never as B"
        );
    }
}

/// MA-T7-14 (A2): the first Add Account from an ungrouped session S races a password change on
/// S. Either order commits without 500; a password change that found S adopted after its first
/// read answers 503 with `Retry-After`, and its retry succeeds. No member row points at a revoked
/// session or at S after S was replaced.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn ma_t7_14_first_add_races_a_password_change_on_the_same_session() {
    let (boot, server) = boot().await;
    let ctx = &boot.app_context;
    let before = deadlocks(ctx).await;
    let mut outcomes = std::collections::BTreeMap::<(u16, u16), usize>::new();
    for round in 0..20u64 {
        let u = make_users(ctx, &format!("ma-t7-14-{round}"), 2).await;
        let (raw, session) = ungrouped_session(ctx, &u[0]).await;
        let jar = Browser::with(Some(&raw), None);
        let replies = fire(
            &server,
            vec![
                Call::post(&jar, LOGIN, add_body(&u[1].email)),
                Call::post(&jar, PASSWORD, password_change())
                    .after(Duration::from_millis((round % 5) * 20)),
            ],
        )
        .await;
        assert_no_500_and_retryable_503(&replies);
        let (add, change) = (&replies[0], &replies[1]);
        *outcomes.entry((add.status, change.status)).or_default() += 1;
        if change.status == 503 {
            // A's tab retries with its own cookie and the group cookie the add set.
            let mut tab = Browser::with(Some(&raw), add.cookie(GROUP).as_deref());
            let retry = tab.post(&server, PASSWORD, password_change()).await;
            assert_eq!(retry.status_code(), 200, "{}", retry.text());
        }
        let s = session_by_id(ctx, session.id).await;
        if s.revoked_at.is_some() {
            assert!(
                member_rows(ctx)
                    .await
                    .iter()
                    .all(|m| m.session_id != Some(session.id)),
                "a member row still points at the replaced session"
            );
        }
        assert_eq!(
            count(
                ctx,
                "SELECT count(*)::bigint AS n FROM account_session_group_members m \
                 JOIN user_sessions s ON s.id = m.session_id WHERE s.revoked_at IS NOT NULL",
                vec![],
            )
            .await,
            0,
            "a member row points at a revoked session"
        );
        assert_group_invariants(ctx).await;
    }
    assert_no_new_deadlocks(ctx, before).await;
    println!("MA-T7-14 (add, password change) outcomes: {outcomes:?}");
}
