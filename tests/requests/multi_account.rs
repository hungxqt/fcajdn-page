//! Browser account groups with password sign-in (Multi-account Switch level B,
//! ADR-multi-account 3.5): placement, switch, remove, the logouts, regroup, list, bootstrap and
//! the flag. Every test is named after the THREAT-MODEL cases it proves (location "R", D10).

use std::sync::Arc;

use event_platform::{
    app::App,
    errors::AppError,
    models::{
        _entities::{
            account_session_audit_logs, account_session_group_members, account_session_groups,
            user_sessions, users,
        },
        account_session_group_members as members_model, account_session_groups as groups_model,
        user_sessions as sessions_model,
    },
    services::{
        auth_metrics::{self, AccountOpMetric, AccountOpOutcomeMetric, AccountOpReasonMetric},
        csrf, identity,
        step_up::{self, StepUpAction, StepUpMethod},
        tokens,
        totp_mfa::{self, totp_code_for_step},
    },
    settings::{AppSettings, BucketRule},
    tasks::session_cleanup::SessionCleanup,
};
use loco_rs::{
    app::AppContext,
    task::{Task, Vars},
    testing::prelude::*,
    TestServer,
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    Statement, TransactionTrait,
};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    requests::totp_mfa::{db_unix_step, decode_base32_20},
    support::{
        all_set_cookies, create_admin, create_user, execute, insert_event, plant_reset_token,
        reload, TEST_ORIGIN, TEST_PASSWORD,
    },
};

pub(crate) const SESSION: &str = "eh_session";
pub(crate) const GROUP: &str = "eh_session_group";
pub(crate) const PRE: &str = "eh_csrf_pre";
const NEW_PASSWORD: &str = "a brand new passphrase 2026";

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn header(resp: &axum_test::TestResponse, name: &str) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

fn error_code(resp: &axum_test::TestResponse) -> String {
    json_body(&resp.text())["error"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

pub(crate) fn assert_error(resp: &axum_test::TestResponse, status: u16, code: &str) {
    assert_eq!(resp.status_code(), status, "{}", resp.text());
    assert_eq!(error_code(resp), code, "{}", resp.text());
}

pub(crate) fn assert_ok(resp: &axum_test::TestResponse) {
    assert_eq!(resp.status_code(), 200, "{}", resp.text());
}

/// Set-Cookie headers of `name`.
pub(crate) fn set_cookies_named(resp: &axum_test::TestResponse, name: &str) -> Vec<String> {
    let prefix = format!("{name}=");
    all_set_cookies(resp)
        .into_iter()
        .filter(|c| c.starts_with(&prefix))
        .collect()
}

pub(crate) fn clears(resp: &axum_test::TestResponse, name: &str) -> bool {
    set_cookies_named(resp, name)
        .iter()
        .any(|c| c.contains("Max-Age=0"))
}

pub(crate) fn sets(resp: &axum_test::TestResponse, name: &str) -> bool {
    set_cookies_named(resp, name)
        .iter()
        .any(|c| !c.contains("Max-Age=0"))
}

pub(crate) async fn enable_multi_account(ctx: &AppContext) {
    execute(
        ctx,
        "INSERT INTO system_feature_flags (key, enabled, description) \
         VALUES ('multi_account_enabled', TRUE, 'test') \
         ON CONFLICT (key) DO UPDATE SET enabled = TRUE",
        vec![],
    )
    .await;
}

pub(crate) async fn disable_multi_account(ctx: &AppContext) {
    execute(
        ctx,
        "INSERT INTO system_feature_flags (key, enabled, description) \
         VALUES ('multi_account_enabled', FALSE, 'test') \
         ON CONFLICT (key) DO UPDATE SET enabled = FALSE",
        vec![],
    )
    .await;
}

pub(crate) async fn make_users(ctx: &AppContext, prefix: &str, n: usize) -> Vec<users::Model> {
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(
            create_user(
                ctx,
                &format!("{prefix}-{i}@example.test"),
                TEST_PASSWORD,
                true,
            )
            .await,
        );
    }
    out
}

pub(crate) async fn session_of(ctx: &AppContext, raw: &str) -> user_sessions::Model {
    user_sessions::Entity::find()
        .filter(user_sessions::Column::TokenHash.eq(tokens::hash(raw)))
        .one(&ctx.db)
        .await
        .expect("query session")
        .expect("session row")
}

pub(crate) async fn session_by_id(ctx: &AppContext, id: i64) -> user_sessions::Model {
    user_sessions::Entity::find_by_id(id)
        .one(&ctx.db)
        .await
        .expect("query session")
        .expect("session row")
}

pub(crate) async fn member_rows(ctx: &AppContext) -> Vec<account_session_group_members::Model> {
    account_session_group_members::Entity::find()
        .order_by_asc(account_session_group_members::Column::Id)
        .all(&ctx.db)
        .await
        .expect("members")
}

pub(crate) async fn member_of_user(
    ctx: &AppContext,
    user: &users::Model,
) -> Option<account_session_group_members::Model> {
    account_session_group_members::Entity::find()
        .filter(account_session_group_members::Column::UserId.eq(user.id))
        .one(&ctx.db)
        .await
        .expect("member")
}

pub(crate) async fn group_count(ctx: &AppContext) -> u64 {
    account_session_groups::Entity::find()
        .count(&ctx.db)
        .await
        .expect("groups")
}

pub(crate) async fn audits(
    ctx: &AppContext,
    event: &str,
) -> Vec<account_session_audit_logs::Model> {
    account_session_audit_logs::Entity::find()
        .filter(account_session_audit_logs::Column::EventType.eq(event))
        .order_by_asc(account_session_audit_logs::Column::Id)
        .all(&ctx.db)
        .await
        .expect("audit rows")
}

pub(crate) async fn audit_count(ctx: &AppContext) -> u64 {
    account_session_audit_logs::Entity::find()
        .count(&ctx.db)
        .await
        .expect("audit rows")
}

pub(crate) async fn me_status(server: &TestServer, raw_session: &str) -> u16 {
    server
        .get("/api/v1/me")
        .add_header("cookie", format!("{SESSION}={raw_session}"))
        .await
        .status_code()
        .as_u16()
}

pub(crate) fn csrf_for(ctx: &AppContext, session: &user_sessions::Model) -> String {
    let settings = AppSettings::get(ctx).expect("settings");
    csrf::issue_session_token(settings.auth_session.csrf_secret.expose(), session.pid)
}

fn account_metric(op: AccountOpMetric, reason: AccountOpReasonMetric) -> u64 {
    auth_metrics::snapshot().account_ops[auth_metrics::account_op_index(
        op as usize,
        AccountOpOutcomeMetric::Denied as usize,
        reason as usize,
    )]
}

/// One simulated browser profile with its own cookie jar.
#[derive(Debug, Clone, Default)]
pub(crate) struct Browser {
    pub(crate) session: Option<String>,
    pub(crate) group: Option<String>,
    pub(crate) pre: Option<String>,
    pub(crate) csrf: Option<String>,
    /// Extra raw cookie pairs (duplicates, step-up cookie).
    pub(crate) extra: Option<String>,
    /// `X-Forwarded-For` (resolved client IP).
    pub(crate) ip: Option<String>,
    pub(crate) user_agent: Option<String>,
}

impl Browser {
    pub(crate) fn with(session: Option<&str>, group: Option<&str>) -> Self {
        Self {
            session: session.map(ToString::to_string),
            group: group.map(ToString::to_string),
            ..Default::default()
        }
    }

    pub(crate) fn cookie_header(&self) -> String {
        let mut parts = Vec::new();
        if let Some(s) = &self.session {
            parts.push(format!("{SESSION}={s}"));
        }
        if let Some(g) = &self.group {
            parts.push(format!("{GROUP}={g}"));
        }
        if let Some(p) = &self.pre {
            parts.push(format!("{PRE}={p}"));
        }
        if let Some(extra) = &self.extra {
            parts.push(extra.clone());
        }
        parts.join("; ")
    }

    pub(crate) fn absorb(&mut self, resp: &axum_test::TestResponse) {
        for raw in all_set_cookies(resp) {
            let pair = raw.split(';').next().unwrap_or_default();
            let Some((name, value)) = pair.split_once('=') else {
                continue;
            };
            let slot = match name {
                SESSION => &mut self.session,
                GROUP => &mut self.group,
                PRE => &mut self.pre,
                _ => continue,
            };
            *slot = if raw.contains("Max-Age=0") {
                None
            } else {
                Some(value.to_string())
            };
        }
        if let Ok(body) = serde_json::from_str::<Value>(&resp.text()) {
            if let Some(token) = body.get("csrf_token").and_then(Value::as_str) {
                self.csrf = Some(token.to_string());
            }
        }
    }

    pub(crate) fn req(&self, r: axum_test::TestRequest) -> axum_test::TestRequest {
        let mut r = r.add_header("origin", TEST_ORIGIN);
        let cookie = self.cookie_header();
        if !cookie.is_empty() {
            r = r.add_header("cookie", cookie);
        }
        if let Some(ip) = &self.ip {
            r = r.add_header("x-forwarded-for", ip.clone());
        }
        if let Some(ua) = &self.user_agent {
            r = r.add_header("user-agent", ua.clone());
        }
        r
    }

    pub(crate) async fn refresh_csrf(&mut self, server: &TestServer) {
        let resp = self.req(server.get("/api/v1/auth/csrf")).await;
        assert_eq!(resp.status_code(), 200, "{}", resp.text());
        self.absorb(&resp);
    }

    pub(crate) async fn post(
        &mut self,
        server: &TestServer,
        path: &str,
        body: Value,
    ) -> axum_test::TestResponse {
        self.refresh_csrf(server).await;
        let resp = self
            .req(server.post(path))
            .add_header("x-csrf-token", self.csrf.clone().unwrap_or_default())
            .json(&body)
            .await;
        self.absorb(&resp);
        resp
    }

    pub(crate) async fn post_empty(
        &mut self,
        server: &TestServer,
        path: &str,
    ) -> axum_test::TestResponse {
        self.refresh_csrf(server).await;
        let resp = self
            .req(server.post(path))
            .add_header("x-csrf-token", self.csrf.clone().unwrap_or_default())
            .await;
        self.absorb(&resp);
        resp
    }

    pub(crate) async fn delete(
        &mut self,
        server: &TestServer,
        path: &str,
        body: Value,
    ) -> axum_test::TestResponse {
        self.refresh_csrf(server).await;
        let resp = self
            .req(server.delete(path))
            .add_header("x-csrf-token", self.csrf.clone().unwrap_or_default())
            .json(&body)
            .await;
        self.absorb(&resp);
        resp
    }

    pub(crate) async fn get(&mut self, server: &TestServer, path: &str) -> axum_test::TestResponse {
        let resp = self.req(server.get(path)).await;
        self.absorb(&resp);
        resp
    }

    pub(crate) async fn login(
        &mut self,
        server: &TestServer,
        email: &str,
        intent: Option<&str>,
        reauth: Option<Uuid>,
    ) -> axum_test::TestResponse {
        self.login_with(server, email, TEST_PASSWORD, intent, reauth)
            .await
    }

    pub(crate) async fn login_with(
        &mut self,
        server: &TestServer,
        email: &str,
        password: &str,
        intent: Option<&str>,
        reauth: Option<Uuid>,
    ) -> axum_test::TestResponse {
        let mut body = json!({ "email": email, "password": password });
        if let Some(intent) = intent {
            body["intent"] = json!(intent);
        }
        if let Some(reauth) = reauth {
            body["reauth_account_id"] = json!(reauth);
        }
        self.post(server, "/api/v1/auth/login", body).await
    }

    pub(crate) async fn add_account(
        &mut self,
        server: &TestServer,
        email: &str,
    ) -> axum_test::TestResponse {
        self.login(server, email, Some("add_account"), None).await
    }

    pub(crate) async fn switch_to(
        &mut self,
        server: &TestServer,
        account_id: Uuid,
    ) -> axum_test::TestResponse {
        self.post(
            server,
            "/api/v1/auth/accounts/switch",
            json!({ "account_id": account_id }),
        )
        .await
    }

    pub(crate) async fn remove(
        &mut self,
        server: &TestServer,
        account_id: Uuid,
    ) -> axum_test::TestResponse {
        self.post(
            server,
            "/api/v1/auth/accounts/remove",
            json!({ "account_id": account_id }),
        )
        .await
    }

    pub(crate) async fn logout_all_accounts(
        &mut self,
        server: &TestServer,
    ) -> axum_test::TestResponse {
        self.post(server, "/api/v1/auth/accounts/logout-all", json!({}))
            .await
    }

    pub(crate) async fn regroup(&mut self, server: &TestServer) -> axum_test::TestResponse {
        self.post(server, "/api/v1/auth/accounts/regroup", json!({}))
            .await
    }

    pub(crate) async fn logout(&mut self, server: &TestServer) -> axum_test::TestResponse {
        self.post_empty(server, "/api/v1/auth/logout").await
    }

    pub(crate) async fn list(&mut self, server: &TestServer) -> (u16, Value) {
        let resp = self.get(server, "/api/v1/auth/accounts").await;
        let status = resp.status_code().as_u16();
        (
            status,
            serde_json::from_str(&resp.text()).unwrap_or(Value::Null),
        )
    }

    pub(crate) async fn bootstrap(&mut self, server: &TestServer) -> Value {
        let resp = self.get(server, "/api/v1/auth/bootstrap").await;
        assert_eq!(resp.status_code(), 200, "{}", resp.text());
        json_body(&resp.text())
    }
}

pub(crate) fn entry<'a>(list: &'a Value, user: &users::Model) -> &'a Value {
    list["accounts"]
        .as_array()
        .expect("accounts")
        .iter()
        .find(|e| e["user"]["id"] == user.pid.to_string())
        .unwrap_or_else(|| panic!("{} not listed: {list}", user.email))
}

pub(crate) fn account_id(list: &Value, user: &users::Model) -> Uuid {
    Uuid::parse_str(entry(list, user)["id"].as_str().expect("member id")).expect("uuid")
}

pub(crate) fn listed(list: &Value, user: &users::Model) -> usize {
    list["accounts"].as_array().map_or(0, |a| {
        a.iter()
            .filter(|e| e["user"]["id"] == user.pid.to_string())
            .count()
    })
}

pub(crate) struct SeededMember {
    pub(crate) token: String,
    pub(crate) session: user_sessions::Model,
    pub(crate) member: account_session_group_members::Model,
}

pub(crate) struct Seeded {
    pub(crate) group_id: i64,
    pub(crate) group_token: String,
    pub(crate) members: Vec<SeededMember>,
}

impl Seeded {
    /// A browser of this group whose active account is member `active`.
    pub(crate) fn browser(&self, active: usize) -> Browser {
        Browser::with(Some(&self.members[active].token), Some(&self.group_token))
    }
}

/// A group with one fresh session per user, inserted through the models (no Argon2).
pub(crate) async fn seed_group(ctx: &AppContext, members: &[&users::Model]) -> Seeded {
    let tx = ctx.db.begin().await.expect("begin");
    let (group, token) = groups_model::create_in_tx(&tx, 604_800)
        .await
        .expect("group");
    let mut out = Vec::with_capacity(members.len());
    for (i, user) in members.iter().enumerate() {
        let created = sessions_model::create(&tx, user.id, 86_400)
            .await
            .expect("session");
        let slot = i16::try_from(i + 1).expect("slot");
        let member = members_model::insert_in_tx(&tx, group.id, user.id, created.session.id, slot)
            .await
            .expect("member");
        out.push(SeededMember {
            token: created.raw_token.expose().to_string(),
            session: created.session,
            member,
        });
    }
    tx.commit().await.expect("commit");
    Seeded {
        group_id: group.id,
        group_token: token.expose().to_string(),
        members: out,
    }
}

pub(crate) async fn expire_group(ctx: &AppContext, group_id: i64, days_ago: i64) {
    execute(
        ctx,
        "UPDATE account_session_groups \
         SET token_rotated_at = now() - make_interval(days => $2::integer) - interval '1 hour', \
             expires_at = now() - make_interval(days => $2::integer) \
         WHERE id = $1",
        vec![group_id.into(), i32::try_from(days_ago).unwrap().into()],
    )
    .await;
}

pub(crate) async fn ungrouped_session(
    ctx: &AppContext,
    user: &users::Model,
) -> (String, user_sessions::Model) {
    let created = sessions_model::create(&ctx.db, user.id, 86_400)
        .await
        .expect("session");
    (created.raw_token.expose().to_string(), created.session)
}

pub(crate) async fn grant_staff(
    ctx: &AppContext,
    admin: &users::Model,
    user: &users::Model,
    role: &str,
) {
    let event_pid = insert_event(ctx, admin.id, "published", &[]).await;
    execute(
        ctx,
        "INSERT INTO event_staff_assignments \
           (pid, event_id, event_pid, user_id, staff_role, status, granted_by) \
         SELECT gen_random_uuid(), id, pid, $2, $3, 'active', $4 FROM events WHERE pid = $1",
        vec![
            Uuid::parse_str(&event_pid).unwrap().into(),
            user.id.into(),
            role.into(),
            admin.id.into(),
        ],
    )
    .await;
}

pub(crate) fn overwrite_rate_limits(
    ctx: &AppContext,
    mutate: impl FnOnce(&mut event_platform::settings::HttpRateLimitSettings),
) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    mutate(&mut custom.http_rate_limit);
    ctx.shared_store.insert(Arc::new(custom));
}

// ---------------------------------------------------------------------------------------------
// T1 Session fixation and hijacking
// ---------------------------------------------------------------------------------------------

/// MA-T1-01: a group token planted in the victim's browser is rotated by the victim's join; the
/// attacker's copy answers 401 without a session and 409 with the attacker's own member session.
#[tokio::test]
#[serial]
async fn ma_t1_01_planted_group_token_never_reaches_the_victim() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-01", 3).await;
        let mut attacker = Browser::default();
        assert_ok(&attacker.login(&server, &u[0].email, None, None).await);
        let x_token = attacker.session.clone().unwrap();
        assert_ok(&attacker.add_account(&server, &u[1].email).await);
        let planted = attacker.group.clone().unwrap();

        let mut victim = Browser::with(None, Some(&planted));
        let joined = victim.login(&server, &u[2].email, None, None).await;
        assert_ok(&joined);
        let fresh = victim.group.clone().expect("join sets a new group token");
        assert_ne!(fresh, planted);
        let (status, list) = victim.list(&server).await;
        assert_eq!(status, 200, "{list}");
        let v_id = account_id(&list, &u[2]);

        let mut copy = Browser::with(None, Some(&planted));
        assert_error(
            &copy.switch_to(&server, v_id).await,
            401,
            "account_group_invalid",
        );
        let (status, _) = copy.list(&server).await;
        assert_eq!(status, 401);

        let mut own = Browser::with(Some(&x_token), Some(&planted));
        let resp = own.switch_to(&server, v_id).await;
        assert_error(&resp, 409, "account_group_changed");
        assert!(!resp.text().contains(&u[2].email));
        let resp = own.get(&server, "/api/v1/auth/accounts").await;
        assert_error(&resp, 409, "account_group_changed");
        assert!(!resp.text().contains(&u[2].email));
    })
    .await;
}

/// MA-T1-02, MA-T6-07: after an addition rotated the token, the old token answers 401 on list,
/// switch and remove without a session and 409 with a member session; the new token works.
#[tokio::test]
#[serial]
async fn ma_t1_02_ma_t6_07_old_group_token_dies_at_rotation() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-02", 3).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        assert_ok(&browser.add_account(&server, &u[2].email).await);
        let c_token = browser.session.clone().unwrap();
        let (_, list) = browser.list(&server).await;
        assert_ok(&browser.switch_to(&server, account_id(&list, &u[0])).await);
        let old = browser.group.clone().unwrap();
        assert_ok(&browser.add_account(&server, &u[1].email).await);
        let new = browser.group.clone().unwrap();
        assert_ne!(old, new);
        let (_, list) = browser.list(&server).await;
        let b_id = account_id(&list, &u[1]);
        let c_id = account_id(&list, &u[2]);

        let mut stolen = Browser::with(None, Some(&old));
        let (status, _) = stolen.list(&server).await;
        assert_eq!(status, 401);
        assert_error(
            &stolen.switch_to(&server, b_id).await,
            401,
            "account_group_invalid",
        );
        assert_error(
            &stolen.remove(&server, c_id).await,
            401,
            "account_group_invalid",
        );

        let mut stale = Browser::with(Some(&c_token), Some(&old));
        assert_error(
            &stale.get(&server, "/api/v1/auth/accounts").await,
            409,
            "account_group_changed",
        );

        let (status, list) = browser.list(&server).await;
        assert_eq!(status, 200);
        assert_eq!(list["accounts"].as_array().unwrap().len(), 3);
    })
    .await;
}

/// MA-T1-03, MA-T1-10 (duplicate): two group cookies are an invalid token. A member session gets
/// 409 everywhere; a non-member session gets 401, the active account only on list, and a new
/// group on add. No response clears the group cookie.
#[tokio::test]
#[serial]
async fn ma_t1_03_duplicate_group_cookies_are_an_invalid_token() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-03", 4).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut member = seeded.browser(0);
        member.extra = Some(format!("{GROUP}={}", seeded.group_token));
        let b_id = seeded.members[1].member.pid;

        let responses = vec![
            member.switch_to(&server, b_id).await,
            member.remove(&server, b_id).await,
            member.get(&server, "/api/v1/auth/accounts").await,
            member
                .login(&server, &u[2].email, Some("add_account"), None)
                .await,
        ];
        for resp in &responses {
            assert_error(resp, 409, "account_group_changed");
            assert!(
                set_cookies_named(resp, GROUP).is_empty(),
                "{:?}",
                all_set_cookies(resp)
            );
        }
        assert_eq!(member_rows(&ctx).await.len(), 2);

        let (n_token, _) = ungrouped_session(&ctx, &u[3]).await;
        let mut outsider = Browser::with(Some(&n_token), Some(&seeded.group_token));
        outsider.extra = Some(format!("{GROUP}={}", seeded.group_token));
        let resp = outsider.switch_to(&server, b_id).await;
        assert_error(&resp, 401, "account_group_invalid");
        assert!(set_cookies_named(&resp, GROUP).is_empty());
        let resp = outsider.remove(&server, b_id).await;
        assert_error(&resp, 401, "account_group_invalid");
        let (status, list) = outsider.list(&server).await;
        assert_eq!(status, 200, "{list}");
        let accounts = list["accounts"].as_array().unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0]["id"], Value::Null);
        assert_eq!(accounts[0]["user"]["id"], u[3].pid.to_string());

        let added = outsider.add_account(&server, &u[2].email).await;
        assert_ok(&added);
        assert!(
            sets(&added, GROUP),
            "a new group: {:?}",
            all_set_cookies(&added)
        );
        assert!(!clears(&added, GROUP));
        assert_eq!(group_count(&ctx).await, 2);
    })
    .await;
}

/// MA-T1-04: a switch with two session cookies answers 401 from the CSRF layer, clears the
/// session cookie and sets no session value.
#[tokio::test]
#[serial]
async fn ma_t1_04_duplicate_session_cookies_on_switch_are_401() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-04", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let resp = server
            .post("/api/v1/auth/accounts/switch")
            .add_header("origin", TEST_ORIGIN)
            .add_header(
                "cookie",
                format!(
                    "{SESSION}={}; {SESSION}={}; {GROUP}={}",
                    seeded.members[0].token, seeded.members[1].token, seeded.group_token
                ),
            )
            .add_header("x-csrf-token", csrf_for(&ctx, &seeded.members[0].session))
            .json(&json!({ "account_id": seeded.members[1].member.pid }))
            .await;
        assert_eq!(resp.status_code(), 401, "{}", resp.text());
        assert!(clears(&resp, SESSION), "{:?}", all_set_cookies(&resp));
        assert!(!sets(&resp, SESSION));
    })
    .await;
}

/// MA-T1-06 (password): Add Account and re-authentication issue a session token that differs
/// from every presented value, with a new session pid.
#[tokio::test]
#[serial]
async fn ma_t1_06_add_and_reauth_issue_fresh_sessions() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-06", 2).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        let a0 = browser.session.clone().unwrap();
        let a0_pid = session_of(&ctx, &a0).await.pid;

        assert_ok(&browser.add_account(&server, &u[1].email).await);
        let b0 = browser.session.clone().unwrap();
        assert_ne!(b0, a0);
        assert_ne!(session_of(&ctx, &b0).await.pid, a0_pid);
        let g1 = browser.group.clone().expect("group cookie after add");

        let (_, list) = browser.list(&server).await;
        let a_id = account_id(&list, &u[0]);
        let reauth = browser
            .login(&server, &u[0].email, Some("add_account"), Some(a_id))
            .await;
        assert_ok(&reauth);
        let a1 = browser.session.clone().unwrap();
        assert!(a1 != a0 && a1 != b0);
        let a1_session = session_of(&ctx, &a1).await;
        assert_ne!(a1_session.pid, a0_pid);
        assert_ne!(
            browser.group.clone().unwrap(),
            g1,
            "re-auth rotates the group token"
        );
        let member = member_of_user(&ctx, &u[0]).await.unwrap();
        assert_eq!(member.pid, a_id, "same member, same slot");
        assert_eq!(member.session_id, Some(a1_session.id));
        let old = session_of(&ctx, &a0).await;
        assert_eq!(old.revoked_reason.as_deref(), Some("login_replaced"));
        assert_eq!(audits(&ctx, "account_reauthenticated").await.len(), 1);
    })
    .await;
}

/// MA-T1-07: switching into a member rotates its token, so an earlier copy answers 401.
#[tokio::test]
#[serial]
async fn ma_t1_07_switch_rotates_the_target_token() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-07", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut browser = seeded.browser(0);
        let a_id = seeded.members[0].member.pid;
        let b_id = seeded.members[1].member.pid;
        assert_ok(&browser.switch_to(&server, b_id).await);
        let t1 = browser.session.clone().unwrap();
        assert_ok(&browser.switch_to(&server, a_id).await);
        assert_ok(&browser.switch_to(&server, b_id).await);
        let t2 = browser.session.clone().unwrap();
        assert_ne!(t1, t2);
        assert_eq!(me_status(&server, &t1).await, 401);
        assert_eq!(me_status(&server, &t2).await, 200);
    })
    .await;
}

/// MA-T1-08 (response part): in a secure configuration the add response sets
/// `__Host-eh_session_group` with HttpOnly, Secure, SameSite=Lax, Path=/ and no Domain.
#[tokio::test]
#[serial]
async fn ma_t1_08_add_response_sets_a_host_prefixed_group_cookie() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let mut custom = (*AppSettings::get(&ctx).expect("settings")).clone();
        custom.auth_session.cookie_secure = true;
        ctx.shared_store.insert(Arc::new(custom));
        let u = make_users(&ctx, "ma-t1-08", 2).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        let added = browser.add_account(&server, &u[1].email).await;
        assert_ok(&added);
        let group = set_cookies_named(&added, "__Host-eh_session_group");
        assert_eq!(group.len(), 1, "{:?}", all_set_cookies(&added));
        let c = &group[0];
        assert!(c.contains("HttpOnly"), "{c}");
        assert!(c.contains("; Secure"), "{c}");
        assert!(c.contains("SameSite=Lax"), "{c}");
        assert!(c.contains("Path=/"), "{c}");
        assert!(!c.contains("Domain="), "{c}");
    })
    .await;
}

/// MA-T1-09, MA-T4-01: `account_id` resolves only inside the presented group: the list of G1
/// shows only G1, and G2 ids answer 404 without any Set-Cookie.
#[tokio::test]
#[serial]
async fn ma_t1_09_ma_t4_01_account_ids_resolve_only_in_the_presented_group() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-09", 4).await;
        let g1 = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let g2 = seed_group(&ctx, &[&u[2], &u[3]]).await;
        let mut browser = g1.browser(0);
        let (status, list) = browser.list(&server).await;
        assert_eq!(status, 200);
        assert_eq!(list["accounts"].as_array().unwrap().len(), 2);
        assert_eq!(listed(&list, &u[2]) + listed(&list, &u[3]), 0);

        let switched = browser.switch_to(&server, g2.members[0].member.pid).await;
        assert_error(&switched, 404, "account_not_found");
        assert!(all_set_cookies(&switched).is_empty());
        let removed = browser.remove(&server, g2.members[1].member.pid).await;
        assert_error(&removed, 404, "account_not_found");
        assert!(all_set_cookies(&removed).is_empty());
        assert_eq!(member_rows(&ctx).await.len(), 4);
    })
    .await;
}

#[derive(Clone, Copy, Debug)]
enum TokenVariant {
    Missing,
    Unknown,
    Expired,
    Duplicate,
}

async fn variant_browser(
    ctx: &AppContext,
    users: &[&users::Model],
    v: TokenVariant,
) -> (Seeded, Browser) {
    let seeded = seed_group(ctx, users).await;
    let mut browser = seeded.browser(0);
    match v {
        TokenVariant::Missing => browser.group = None,
        TokenVariant::Unknown => {
            let (raw, _) = tokens::generate();
            browser.group = Some(raw.expose().to_string());
        }
        TokenVariant::Expired => expire_group(ctx, seeded.group_id, 1).await,
        TokenVariant::Duplicate => {
            browser.extra = Some(format!("{GROUP}={}", seeded.group_token));
        }
    }
    (seeded, browser)
}

/// MA-T1-10: every endpoint that reads the group cookie, called with a missing, unknown, expired
/// or duplicate token, never clears the group cookie.
#[tokio::test]
#[serial]
async fn ma_t1_10_unverified_group_tokens_are_never_cleared() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-10", 3).await;
        for variant in [
            TokenVariant::Missing,
            TokenVariant::Unknown,
            TokenVariant::Expired,
            TokenVariant::Duplicate,
        ] {
            let (seeded, mut browser) = variant_browser(&ctx, &[&u[0], &u[1]], variant).await;
            let b_id = seeded.members[1].member.pid;
            let mut responses = vec![
                browser.get(&server, "/api/v1/auth/bootstrap").await,
                browser.get(&server, "/api/v1/auth/accounts").await,
                browser.switch_to(&server, b_id).await,
                browser.remove(&server, b_id).await,
                browser.login(&server, &u[0].email, None, None).await,
            ];
            // The plain sign-in above replaced the session in some variants; start over.
            let (_, mut browser) = variant_browser(&ctx, &[&u[0], &u[1]], variant).await;
            responses.push(browser.add_account(&server, &u[2].email).await);
            let (_, mut browser) = variant_browser(&ctx, &[&u[0], &u[1]], variant).await;
            responses.push(browser.regroup(&server).await);
            let (_, mut browser) = variant_browser(&ctx, &[&u[0], &u[1]], variant).await;
            responses.push(browser.logout_all_accounts(&server).await);
            let (_, mut browser) = variant_browser(&ctx, &[&u[0], &u[1]], variant).await;
            responses.push(browser.logout(&server).await);
            let (_, mut browser) = variant_browser(&ctx, &[&u[0], &u[1]], variant).await;
            responses.push(browser.post_empty(&server, "/api/v1/auth/logout-all").await);
            for resp in &responses {
                assert!(
                    !clears(resp, GROUP),
                    "{variant:?}: {} cleared the group cookie: {:?}",
                    resp.text(),
                    all_set_cookies(resp)
                );
            }
        }
    })
    .await;
}

/// MA-T1-10 (positive part): Logout All Accounts with a valid token, Remove and Logout Current of
/// the last member, and Logout All Devices removing the last member clear the group cookie.
#[tokio::test]
#[serial]
async fn ma_t1_10_verified_deletions_clear_the_group_cookie() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t1-10b", 1).await;

        let mut browser = seed_group(&ctx, &[&u[0]]).await.browser(0);
        let resp = browser.logout_all_accounts(&server).await;
        assert_ok(&resp);
        assert!(clears(&resp, GROUP));

        let seeded = seed_group(&ctx, &[&u[0]]).await;
        let mut browser = seeded.browser(0);
        let resp = browser.remove(&server, seeded.members[0].member.pid).await;
        assert_ok(&resp);
        assert_eq!(
            json_body(&resp.text()),
            json!({ "signed_out": true, "remaining": 0 })
        );
        assert!(clears(&resp, GROUP) && clears(&resp, SESSION));

        let mut browser = seed_group(&ctx, &[&u[0]]).await.browser(0);
        let resp = browser.logout(&server).await;
        assert_eq!(resp.status_code(), 204);
        assert!(clears(&resp, GROUP));

        let mut browser = seed_group(&ctx, &[&u[0]]).await.browser(0);
        let resp = browser.post_empty(&server, "/api/v1/auth/logout-all").await;
        assert_eq!(resp.status_code(), 204, "{}", resp.text());
        assert!(clears(&resp, GROUP));
        assert_eq!(group_count(&ctx).await, 0);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T2 CSRF and login CSRF
// ---------------------------------------------------------------------------------------------

const GROUP_POSTS: [&str; 4] = [
    "/api/v1/auth/accounts/switch",
    "/api/v1/auth/accounts/remove",
    "/api/v1/auth/accounts/logout-all",
    "/api/v1/auth/accounts/regroup",
];

/// MA-T2-01, MA-T2-02: group mutations without `X-CSRF-Token` answer 403 `csrf_invalid`, with an
/// untrusted Origin 403 `csrf_origin_rejected`, and change nothing.
#[tokio::test]
#[serial]
async fn ma_t2_01_ma_t2_02_group_mutations_need_csrf_and_a_trusted_origin() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t2-01", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut browser = seeded.browser(0);
        browser.refresh_csrf(&server).await;
        let body = json!({ "account_id": seeded.members[1].member.pid });
        for path in GROUP_POSTS {
            let missing = browser.req(server.post(path)).json(&body).await;
            assert_error(&missing, 403, "csrf_invalid");
            let evil = server
                .post(path)
                .add_header("origin", "https://evil.example")
                .add_header("cookie", browser.cookie_header())
                .add_header("x-csrf-token", browser.csrf.clone().unwrap())
                .json(&body)
                .await;
            assert_error(&evil, 403, "csrf_origin_rejected");
        }
        assert_eq!(member_rows(&ctx).await.len(), 2);
        assert_eq!(me_status(&server, &seeded.members[0].token).await, 200);
        assert_eq!(me_status(&server, &seeded.members[1].token).await, 200);
    })
    .await;
}

/// MA-T2-03, MA-T2-04, MA-T2-09: CSRF tokens stay bound: a `p.*` token of another pre-auth
/// cookie, an `a.*` token of another session, and a `p.*` token on Regroup answer 403.
#[tokio::test]
#[serial]
async fn ma_t2_03_ma_t2_04_ma_t2_09_csrf_tokens_are_bound() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t2-03", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let body = json!({ "account_id": seeded.members[0].member.pid });

        let mut chooser = Browser::with(None, Some(&seeded.group_token));
        chooser.refresh_csrf(&server).await;
        let mut other = Browser::default();
        other.refresh_csrf(&server).await;
        let resp = chooser
            .req(server.post("/api/v1/auth/accounts/switch"))
            .add_header("x-csrf-token", other.csrf.clone().unwrap())
            .json(&body)
            .await;
        assert_error(&resp, 403, "csrf_invalid");

        let active = seeded.browser(0);
        let resp = active
            .req(server.post("/api/v1/auth/accounts/switch"))
            .add_header("x-csrf-token", csrf_for(&ctx, &seeded.members[1].session))
            .json(&json!({ "account_id": seeded.members[1].member.pid }))
            .await;
        assert_error(&resp, 403, "csrf_invalid");

        let mut regroup = seeded.browser(0);
        regroup.pre = other.pre.clone();
        let resp = regroup
            .req(server.post("/api/v1/auth/accounts/regroup"))
            .add_header("x-csrf-token", other.csrf.clone().unwrap())
            .json(&json!({}))
            .await;
        assert_error(&resp, 403, "csrf_invalid");
        assert_eq!(member_rows(&ctx).await.len(), 2);
    })
    .await;
}

/// MA-T2-05: `GET /auth/accounts/switch` is 405 and changes nothing.
#[tokio::test]
#[serial]
async fn ma_t2_05_get_on_switch_is_405() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t2-05", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let browser = seeded.browser(0);
        let resp = browser
            .req(server.get("/api/v1/auth/accounts/switch"))
            .await;
        assert_eq!(resp.status_code(), 405, "{}", resp.text());
        assert!(all_set_cookies(&resp).is_empty());
    })
    .await;
}

/// MA-T2-08: a stale guest tab (`anonymous` context, `p.*` token) cannot sign in with
/// `add_account` over the browser's session: 409 before credentials are checked.
#[tokio::test]
#[serial]
async fn ma_t2_08_stale_guest_tab_cannot_add_over_a_signed_in_session() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t2-08", 2).await;
        let (b_token, _) = ungrouped_session(&ctx, &u[0]).await;
        let mut guest = Browser::default();
        guest.refresh_csrf(&server).await;
        let tab = Browser {
            session: Some(b_token.clone()),
            pre: guest.pre.clone(),
            ..Default::default()
        };
        let resp = tab
            .req(server.post("/api/v1/auth/login"))
            .add_header("x-csrf-token", guest.csrf.clone().unwrap())
            .add_header("x-account-context", "anonymous")
            .json(&json!({
                "email": u[1].email,
                "password": "wrong password entirely",
                "intent": "add_account"
            }))
            .await;
        assert_error(&resp, 409, "account_context_mismatch");
        assert_eq!(json_body(&resp.text())["errors"]["reason"], "signed_in");
        assert!(!sets(&resp, SESSION));
        assert_eq!(reload(&ctx, u[1].id).await.failed_login_attempts, 0);
        assert_eq!(me_status(&server, &b_token).await, 200);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T3 Account confusion
// ---------------------------------------------------------------------------------------------

/// MA-T3-12 (password): re-authenticating member B with C's credentials answers 409
/// `reauth_account_mismatch`; no session, B unchanged, C not added.
#[tokio::test]
#[serial]
async fn ma_t3_12_reauth_with_another_accounts_password_is_409() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t3-12", 3).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        assert_ok(&browser.add_account(&server, &u[1].email).await);
        let (_, list) = browser.list(&server).await;
        let b_id = account_id(&list, &u[1]);
        let b_before = member_of_user(&ctx, &u[1]).await.unwrap();
        let active_before = browser.session.clone();

        let resp = browser
            .login(&server, &u[2].email, Some("add_account"), Some(b_id))
            .await;
        assert_error(&resp, 409, "reauth_account_mismatch");
        assert!(!sets(&resp, SESSION));
        assert_eq!(browser.session, active_before);
        assert_eq!(member_of_user(&ctx, &u[1]).await.unwrap(), b_before);
        assert!(member_of_user(&ctx, &u[2]).await.is_none());
        let c_sessions = user_sessions::Entity::find()
            .filter(user_sessions::Column::UserId.eq(u[2].id))
            .count(&ctx.db)
            .await
            .unwrap();
        assert_eq!(c_sessions, 0, "the login transaction rolled back");
        let denied = audits(&ctx, "account_add_denied").await;
        assert_eq!(denied.len(), 1);
        assert_eq!(denied[0].reason.as_deref(), Some("reauth_account_mismatch"));
        assert_eq!(denied[0].target_user_id, Some(u[1].id));
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T4 Cross-account data leakage
// ---------------------------------------------------------------------------------------------

fn assert_not_cacheable(resp: &axum_test::TestResponse) {
    assert_eq!(
        header(resp, "cache-control").as_deref(),
        Some("no-store"),
        "{}",
        resp.text()
    );
    let vary = header(resp, "vary").unwrap_or_default();
    assert!(
        vary.split(',')
            .any(|t| t.trim().eq_ignore_ascii_case("cookie")),
        "Vary: {vary}"
    );
}

/// MA-T4-02, MA-T11-04: list, bootstrap, switch, remove, logout-all and regroup answer
/// `Cache-Control: no-store` and `Vary: Cookie`.
#[tokio::test]
#[serial]
async fn ma_t4_02_ma_t11_04_account_responses_are_not_cacheable() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t4-02", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;
        let mut browser = seeded.browser(0);
        let list = browser.get(&server, "/api/v1/auth/accounts").await;
        assert_ok(&list);
        assert_not_cacheable(&list);
        let boot = browser.get(&server, "/api/v1/auth/bootstrap").await;
        assert_not_cacheable(&boot);
        let switched = browser
            .switch_to(&server, seeded.members[1].member.pid)
            .await;
        assert_ok(&switched);
        assert_not_cacheable(&switched);
        let removed = browser.remove(&server, seeded.members[2].member.pid).await;
        assert_ok(&removed);
        assert_not_cacheable(&removed);
        let out = browser.logout_all_accounts(&server).await;
        assert_ok(&out);
        assert_not_cacheable(&out);

        let stale = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut browser = Browser::with(Some(&stale.members[0].token), None);
        let regrouped = browser.regroup(&server).await;
        assert_ok(&regrouped);
        assert_not_cacheable(&regrouped);
    })
    .await;
}

/// MA-T4-03: the list carries only the member view fields: no session pid, token, IP or device.
#[tokio::test]
#[serial]
async fn ma_t4_03_list_exposes_only_the_member_view() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t4-03", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut browser = seeded.browser(0);
        let resp = browser.get(&server, "/api/v1/auth/accounts").await;
        assert_ok(&resp);
        let text = resp.text();
        let list = json_body(&text);
        assert_eq!(list["enabled"], true);
        assert_eq!(list["limit"], 5);
        for e in list["accounts"].as_array().unwrap() {
            let mut keys: Vec<&str> = e.as_object().unwrap().keys().map(String::as_str).collect();
            keys.sort_unstable();
            assert_eq!(
                keys,
                [
                    "active",
                    "added_at",
                    "id",
                    "last_active_at",
                    "privileged",
                    "reason",
                    "state",
                    "user"
                ]
            );
            let mut user_keys: Vec<&str> = e["user"]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            user_keys.sort_unstable();
            assert_eq!(user_keys, ["email", "id", "name", "role"]);
        }
        for m in &seeded.members {
            assert!(!text.contains(&m.session.pid.to_string()));
            assert!(!text.contains(&m.token));
        }
        assert!(!text.contains(&seeded.group_token));
        assert_eq!(list["accounts"][0]["active"], true);
        assert_eq!(list["accounts"][0]["state"], "active");
        assert_eq!(list["accounts"][1]["state"], "ready");
    })
    .await;
}

/// MA-T4-09, MA-T6-03, MA-T8-04: Logout Current revokes only the active account; the chooser
/// lists the others; the old token answers 401 and a switch from the chooser works.
#[tokio::test]
#[serial]
async fn ma_t4_09_ma_t6_03_ma_t8_04_logout_current_signs_out_only_the_active_account() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t4-09", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;
        let mut browser = seeded.browser(0);
        let resp = browser.logout(&server).await;
        assert_eq!(resp.status_code(), 204, "{}", resp.text());
        assert!(clears(&resp, SESSION));
        assert!(!clears(&resp, GROUP));
        assert_eq!(
            session_by_id(&ctx, seeded.members[0].session.id)
                .await
                .revoked_reason
                .as_deref(),
            Some("logout")
        );
        assert_eq!(me_status(&server, &seeded.members[0].token).await, 401);
        assert_eq!(me_status(&server, &seeded.members[1].token).await, 200);
        assert_eq!(me_status(&server, &seeded.members[2].token).await, 200);
        assert!(member_of_user(&ctx, &u[0]).await.is_none());

        let (status, list) = browser.list(&server).await;
        assert_eq!(status, 200, "{list}");
        assert_eq!(listed(&list, &u[0]), 0);
        let accounts = list["accounts"].as_array().unwrap();
        assert_eq!(accounts.len(), 2);
        assert!(accounts.iter().all(|a| a["active"] == false));

        assert_ok(
            &browser
                .switch_to(&server, seeded.members[1].member.pid)
                .await,
        );
        assert_eq!(audits(&ctx, "logout_current").await.len(), 1);
    })
    .await;
}

/// MA-T4-10, MA-T6-02, MA-T8-05: Logout All Accounts with a valid token revokes every member,
/// deletes the group and clears both cookies; afterwards the old group token is useless.
#[tokio::test]
#[serial]
async fn ma_t4_10_ma_t6_02_ma_t8_05_logout_all_accounts_signs_the_browser_out() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t4-10", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;
        let mut browser = seeded.browser(0);
        let resp = browser.logout_all_accounts(&server).await;
        assert_ok(&resp);
        assert_eq!(
            json_body(&resp.text()),
            json!({ "signed_out": true, "remaining": 0 })
        );
        assert!(clears(&resp, SESSION) && clears(&resp, GROUP));
        for m in &seeded.members {
            assert_eq!(me_status(&server, &m.token).await, 401);
            assert_eq!(
                session_by_id(&ctx, m.session.id)
                    .await
                    .revoked_reason
                    .as_deref(),
                Some("logout_all_accounts")
            );
        }
        assert_eq!(group_count(&ctx).await, 0);
        assert!(member_rows(&ctx).await.is_empty());

        let mut old = Browser::with(None, Some(&seeded.group_token));
        let (status, _) = old.list(&server).await;
        assert_eq!(status, 401);
        assert_error(
            &old.switch_to(&server, seeded.members[1].member.pid).await,
            401,
            "account_group_invalid",
        );
        let boot = old.bootstrap(&server).await;
        assert_eq!(boot["multi_account"], json!({ "enabled": true }));
        let rows = audits(&ctx, "logout_all_accounts").await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].affected_count, Some(3));
        assert_eq!(rows[0].reason, None);
    })
    .await;
}

/// MA-T4-12: a full group plus an active session outside it (rollback): the list shows the
/// active account with `"id": null` and five members; switching answers 409
/// `account_limit_reached`.
#[tokio::test]
#[serial]
async fn ma_t4_12_full_group_with_an_ungrouped_active_session() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t4-12", 6).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2], &u[3], &u[4]]).await;
        let (n_token, _) = ungrouped_session(&ctx, &u[5]).await;
        let mut browser = Browser::with(Some(&n_token), Some(&seeded.group_token));
        let (status, list) = browser.list(&server).await;
        assert_eq!(status, 200, "{list}");
        let accounts = list["accounts"].as_array().unwrap();
        assert_eq!(accounts.len(), 6);
        assert_eq!(accounts[0]["id"], Value::Null);
        assert_eq!(accounts[0]["active"], true);
        assert_eq!(accounts[0]["user"]["id"], u[5].pid.to_string());

        let resp = browser
            .switch_to(&server, seeded.members[0].member.pid)
            .await;
        assert_error(&resp, 409, "account_limit_reached");
        assert_eq!(json_body(&resp.text())["errors"], json!({ "limit": 5 }));
        assert_eq!(browser.session.as_deref(), Some(n_token.as_str()));
        let denied = audits(&ctx, "account_switch_denied").await;
        assert_eq!(denied.len(), 1);
        assert_eq!(denied[0].reason.as_deref(), Some("account_limit_reached"));
    })
    .await;
}

/// MA-T4-13: after a rollback, member user U signed in again (S2, ungrouped). The list shows U
/// once as its member; a switch readopts S2 into that member (old session revoked
/// `login_replaced`, token rotated, `account_added` with `reason = readopted`); Add still works.
#[tokio::test]
#[serial]
async fn ma_t4_13_readopts_a_member_session_created_after_a_rollback() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t4-13", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let m = &seeded.members[0];
        let (s2, s2_row) = ungrouped_session(&ctx, &u[0]).await;
        let mut browser = Browser::with(Some(&s2), Some(&seeded.group_token));

        let (status, list) = browser.list(&server).await;
        assert_eq!(status, 200, "{list}");
        assert_eq!(listed(&list, &u[0]), 1);
        assert_eq!(entry(&list, &u[0])["id"], m.member.pid.to_string());
        assert_eq!(entry(&list, &u[0])["active"], true);

        let switched = browser
            .switch_to(&server, seeded.members[1].member.pid)
            .await;
        assert_ok(&switched);
        assert!(sets(&switched, GROUP), "adoption rotates the group token");
        assert_ne!(browser.group.as_deref(), Some(seeded.group_token.as_str()));
        let readopted = member_of_user(&ctx, &u[0]).await.unwrap();
        assert_eq!(readopted.pid, m.member.pid);
        assert_eq!(readopted.slot, m.member.slot);
        assert_eq!(readopted.session_id, Some(s2_row.id));
        assert_eq!(
            session_by_id(&ctx, m.session.id)
                .await
                .revoked_reason
                .as_deref(),
            Some("login_replaced")
        );
        let added = audits(&ctx, "account_added").await;
        assert_eq!(added.len(), 1);
        assert_eq!(added[0].reason.as_deref(), Some("readopted"));

        assert_ok(&browser.add_account(&server, &u[2].email).await);
        let (_, list) = browser.list(&server).await;
        assert_eq!(listed(&list, &u[0]), 1);
        assert_eq!(list["accounts"].as_array().unwrap().len(), 3);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T5 Privilege escalation
// ---------------------------------------------------------------------------------------------

/// MA-T5-01: switching into an admin member answers 403 `account_reauth_required {privileged}`,
/// sets no session cookie and writes `account_switch_denied`.
#[tokio::test]
#[serial]
async fn ma_t5_01_switch_into_an_admin_member_is_403() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t5-01", 1).await;
        let admin = create_admin(&ctx, "ma-t5-01-admin@example.test").await;
        let seeded = seed_group(&ctx, &[&u[0], &admin]).await;
        let mut browser = seeded.browser(0);
        let resp = browser
            .switch_to(&server, seeded.members[1].member.pid)
            .await;
        assert_error(&resp, 403, "account_reauth_required");
        let errors = &json_body(&resp.text())["errors"];
        assert_eq!(errors["reason"], "privileged");
        assert_eq!(
            errors["account_id"],
            seeded.members[1].member.pid.to_string()
        );
        assert!(errors["allowed_methods"]
            .as_array()
            .unwrap()
            .contains(&json!("password")));
        assert!(!sets(&resp, SESSION));
        assert_eq!(
            browser.session.as_deref(),
            Some(seeded.members[0].token.as_str())
        );
        let denied = audits(&ctx, "account_switch_denied").await;
        assert_eq!(denied.len(), 1);
        assert_eq!(denied[0].reason.as_deref(), Some("privileged"));
        assert_eq!(denied[0].target_user_id, Some(admin.id));
        assert_eq!(denied[0].actor_user_id, Some(u[0].id));
    })
    .await;
}

/// MA-T5-02, MA-T5-03, MA-T5-04: active `co_organizer` and `check_in_staff` assignments make a
/// member privileged (also when granted after it was added); a revoked assignment does not.
#[tokio::test]
#[serial]
async fn ma_t5_02_ma_t5_03_ma_t5_04_staff_privilege_is_evaluated_fresh() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t5-02", 3).await;
        let admin = create_admin(&ctx, "ma-t5-02-admin@example.test").await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;
        grant_staff(&ctx, &admin, &u[1], "co_organizer").await;
        grant_staff(&ctx, &admin, &u[2], "check_in_staff").await;
        let mut browser = seeded.browser(0);
        for idx in [1, 2] {
            let resp = browser
                .switch_to(&server, seeded.members[idx].member.pid)
                .await;
            assert_error(&resp, 403, "account_reauth_required");
            assert_eq!(json_body(&resp.text())["errors"]["reason"], "privileged");
        }
        let (_, list) = browser.list(&server).await;
        assert_eq!(entry(&list, &u[1])["privileged"], true);
        assert_eq!(entry(&list, &u[1])["reason"], "privileged");

        execute(
            &ctx,
            "UPDATE event_staff_assignments SET status = 'revoked', revoked_at = now(), \
             revoked_by = $2 WHERE user_id = $1",
            vec![u[1].id.into(), admin.id.into()],
        )
        .await;
        assert_ok(
            &browser
                .switch_to(&server, seeded.members[1].member.pid)
                .await,
        );
    })
    .await;
}

/// MA-T5-05: a member promoted to admin (sessions revoked `role_changed`) answers 403
/// `{session_ended}`.
#[tokio::test]
#[serial]
async fn ma_t5_05_promoted_member_must_sign_in_again() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t5-05", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        execute(
            &ctx,
            "UPDATE users SET role = 'admin' WHERE id = $1",
            vec![u[1].id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE user_sessions SET revoked_at = now(), revoked_reason = 'role_changed' \
             WHERE user_id = $1",
            vec![u[1].id.into()],
        )
        .await;
        let mut browser = seeded.browser(0);
        let resp = browser
            .switch_to(&server, seeded.members[1].member.pid)
            .await;
        assert_error(&resp, 403, "account_reauth_required");
        assert_eq!(json_body(&resp.text())["errors"]["reason"], "session_ended");
    })
    .await;
}

/// MA-T5-06, MA-T5-07: the active session alone decides access: admin endpoints answer 403 for
/// the ordinary active member, and the group cookie alone authenticates nothing.
#[tokio::test]
#[serial]
async fn ma_t5_06_ma_t5_07_identity_comes_from_the_session_cookie_only() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t5-06", 1).await;
        let admin = create_admin(&ctx, "ma-t5-06-admin@example.test").await;
        let seeded = seed_group(&ctx, &[&admin, &u[0]]).await;
        let mut ordinary = seeded.browser(1);
        let resp = ordinary
            .get(&server, "/api/v1/admin/settings/realtime")
            .await;
        assert_eq!(resp.status_code(), 403, "{}", resp.text());

        let mut group_only = Browser::with(None, Some(&seeded.group_token));
        assert_eq!(
            group_only.get(&server, "/api/v1/me").await.status_code(),
            401
        );
        assert_eq!(
            group_only
                .get(&server, "/api/v1/admin/settings/realtime")
                .await
                .status_code(),
            401
        );
    })
    .await;
}

/// MA-T5-08, MA-T10-03: the switch body accepts only `account_id`; claims, proofs and
/// passwords are unknown fields (400 `invalid_request`).
#[tokio::test]
#[serial]
async fn ma_t5_08_ma_t10_03_switch_body_accepts_only_account_id() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t5-08", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut browser = seeded.browser(0);
        for field in ["user_id", "role", "step_up_token", "current_password"] {
            let mut body = json!({ "account_id": seeded.members[1].member.pid });
            body[field] = json!("x");
            let resp = browser
                .post(&server, "/api/v1/auth/accounts/switch", body)
                .await;
            assert_error(&resp, 400, "invalid_request");
            assert!(!sets(&resp, SESSION));
        }
        assert_eq!(
            browser.session.as_deref(),
            Some(seeded.members[0].token.as_str())
        );
    })
    .await;
}

/// MA-T5-10: switching away from a privileged active account revokes its session
/// (`privileged_switched_away`); its member needs re-authentication and its cookie is dead.
#[tokio::test]
#[serial]
async fn ma_t5_10_switching_away_from_a_privileged_account_revokes_it() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t5-10", 1).await;
        let admin = create_admin(&ctx, "ma-t5-10-admin@example.test").await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        assert_ok(&browser.add_account(&server, &admin.email).await);
        let admin_token = browser.session.clone().unwrap();
        let (_, list) = browser.list(&server).await;
        assert_ok(&browser.switch_to(&server, account_id(&list, &u[0])).await);

        let admin_session = session_of(&ctx, &admin_token).await;
        assert_eq!(
            admin_session.revoked_reason.as_deref(),
            Some("privileged_switched_away")
        );
        assert_eq!(me_status(&server, &admin_token).await, 401);
        let (_, list) = browser.list(&server).await;
        assert_eq!(entry(&list, &admin)["state"], "reauth_required");
        assert_eq!(entry(&list, &admin)["privileged"], true);
        let switched = audits(&ctx, "account_switched").await;
        assert_eq!(switched.len(), 1);
        assert_eq!(
            switched[0].reason.as_deref(),
            Some("privileged_switched_away")
        );
    })
    .await;
}

/// MA-T5-13: a password Add Account into an existing admin member is accepted (password is at
/// step-up strength, A4): the member points at the new session in its slot.
#[tokio::test]
#[serial]
async fn ma_t5_13_password_add_into_an_existing_admin_member_is_accepted() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t5-13", 1).await;
        let admin = create_admin(&ctx, "ma-t5-13-admin@example.test").await;
        let seeded = seed_group(&ctx, &[&u[0], &admin]).await;
        let mut browser = seeded.browser(0);
        let resp = browser.add_account(&server, &admin.email).await;
        assert_ok(&resp);
        let new_session = session_of(&ctx, browser.session.as_deref().unwrap()).await;
        assert_eq!(new_session.user_id, admin.id);
        let member = member_of_user(&ctx, &admin).await.unwrap();
        assert_eq!(member.pid, seeded.members[1].member.pid);
        assert_eq!(member.slot, seeded.members[1].member.slot);
        assert_eq!(member.session_id, Some(new_session.id));
        assert_eq!(
            session_by_id(&ctx, seeded.members[1].session.id)
                .await
                .revoked_reason
                .as_deref(),
            Some("login_replaced")
        );
        assert_eq!(
            me_status(&server, &seeded.members[0].token).await,
            200,
            "A is kept"
        );
        assert_eq!(audits(&ctx, "account_reauthenticated").await.len(), 1);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T6 Session replay
// ---------------------------------------------------------------------------------------------

/// MA-T6-01, MA-T8-06: Remove revokes the member's session (`account_removed`); its last token
/// answers 401; the others stay intact.
#[tokio::test]
#[serial]
async fn ma_t6_01_ma_t8_06_removed_member_token_is_dead() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t6-01", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;
        let mut browser = seeded.browser(0);
        let resp = browser.remove(&server, seeded.members[2].member.pid).await;
        assert_ok(&resp);
        assert_eq!(
            json_body(&resp.text()),
            json!({ "signed_out": false, "remaining": 2 })
        );
        assert!(!clears(&resp, SESSION) && !clears(&resp, GROUP));
        assert_eq!(me_status(&server, &seeded.members[2].token).await, 401);
        assert_eq!(
            session_by_id(&ctx, seeded.members[2].session.id)
                .await
                .revoked_reason
                .as_deref(),
            Some("account_removed")
        );
        assert_eq!(me_status(&server, &seeded.members[0].token).await, 200);
        assert_eq!(me_status(&server, &seeded.members[1].token).await, 200);
        assert_eq!(member_rows(&ctx).await.len(), 2);
        let removed = audits(&ctx, "account_removed").await;
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].reason, None);
        assert_eq!(removed[0].target_user_id, Some(u[2].id));
    })
    .await;
}

/// MA-T6-04: switching to the member that is already active answers 200 twice without rotating
/// the token and without an audit row.
#[tokio::test]
#[serial]
async fn ma_t6_04_switching_to_the_active_member_is_idempotent() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t6-04", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut browser = seeded.browser(0);
        for _ in 0..2 {
            let resp = browser
                .switch_to(&server, seeded.members[0].member.pid)
                .await;
            assert_ok(&resp);
            assert!(set_cookies_named(&resp, SESSION).is_empty());
            assert_eq!(json_body(&resp.text())["account"]["active"], true);
        }
        assert_eq!(
            browser.session.as_deref(),
            Some(seeded.members[0].token.as_str())
        );
        assert_eq!(me_status(&server, &seeded.members[0].token).await, 200);
        assert!(audits(&ctx, "account_switched").await.is_empty());
    })
    .await;
}

/// MA-T6-06, MA-T10-04: a switch clears the step-up cookie, and A's proof is refused for B
/// (`step_up_invalid`).
#[tokio::test]
#[serial]
async fn ma_t6_06_ma_t10_04_step_up_proofs_stay_with_their_session() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t6-06", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut browser = seeded.browser(0);
        let proof = browser
            .post(
                &server,
                "/api/v1/me/step-up/verify",
                json!({ "action": "totp_setup", "current_password": TEST_PASSWORD }),
            )
            .await;
        assert_ok(&proof);
        let step_up = set_cookies_named(&proof, "eh_step_up")
            .first()
            .and_then(|c| c.split(';').next())
            .and_then(|p| p.split_once('='))
            .map(|(_, v)| v.to_string())
            .expect("step-up cookie");
        browser.extra = Some(format!("eh_step_up={step_up}"));

        let switched = browser
            .switch_to(&server, seeded.members[1].member.pid)
            .await;
        assert_ok(&switched);
        assert!(
            clears(&switched, "eh_step_up"),
            "{:?}",
            all_set_cookies(&switched)
        );

        let reused = browser
            .post(&server, "/api/v1/me/mfa/totp/setup", json!({}))
            .await;
        assert_error(&reused, 401, "step_up_invalid");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T7 Races (request parts)
// ---------------------------------------------------------------------------------------------

/// MA-T7-10 (request part): a list and a bootstrap carrying the pre-rotation token answer 409
/// and `out_of_sync`, without a group Set-Cookie; the jar's new token works.
#[tokio::test]
#[serial]
async fn ma_t7_10_reads_with_the_pre_rotation_token_never_touch_the_cookie() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t7-10", 3).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        assert_ok(&browser.add_account(&server, &u[1].email).await);
        let in_flight = browser.clone();
        assert_ok(&browser.add_account(&server, &u[2].email).await);

        let mut old = in_flight.clone();
        let list = old.get(&server, "/api/v1/auth/accounts").await;
        assert_error(&list, 409, "account_group_changed");
        assert!(set_cookies_named(&list, GROUP).is_empty());
        let mut old = in_flight.clone();
        let boot = old.get(&server, "/api/v1/auth/bootstrap").await;
        assert_ok(&boot);
        assert!(set_cookies_named(&boot, GROUP).is_empty());
        let body = json_body(&boot.text());
        assert_eq!(
            body["multi_account"],
            json!({ "enabled": true, "out_of_sync": true })
        );

        let (status, list) = browser.list(&server).await;
        assert_eq!(status, 200);
        assert_eq!(list["accounts"].as_array().unwrap().len(), 3);
        let body = browser.bootstrap(&server).await;
        assert_eq!(
            body["multi_account"],
            json!({ "enabled": true, "account_count": 3 })
        );
        assert!(body["session_expires_in"].as_u64().unwrap() > 0);
    })
    .await;
}

/// MA-T7-11 (request part), MA-T6-08: the addition's response was lost; group requests answer 409
/// twice; Regroup revokes the unreachable members (`account_group_abandoned`), keeps the session
/// ungrouped and writes `group_dissolved {regroup}`; with a valid token Regroup is 409.
#[tokio::test]
#[serial]
async fn ma_t7_11_ma_t6_08_lost_add_response_then_regroup() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t7-11", 5).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        let a_token = browser.session.clone().unwrap();
        assert_ok(&browser.add_account(&server, &u[1].email).await);
        let lost = browser.clone();
        assert_ok(&browser.add_account(&server, &u[2].email).await);
        let c_token = browser.session.clone().unwrap();
        let (_, list) = browser.list(&server).await;
        let a_id = account_id(&list, &u[0]);

        let mut jar = lost;
        let b_token = jar.session.clone().unwrap();
        assert_error(
            &jar.get(&server, "/api/v1/auth/accounts").await,
            409,
            "account_group_changed",
        );
        assert_error(
            &jar.switch_to(&server, a_id).await,
            409,
            "account_group_changed",
        );

        let regrouped = jar.regroup(&server).await;
        assert_ok(&regrouped);
        assert_eq!(json_body(&regrouped.text()), json!({ "regrouped": true }));
        assert!(all_set_cookies(&regrouped)
            .iter()
            .all(|c| !c.starts_with(GROUP)));
        assert_eq!(
            me_status(&server, &b_token).await,
            200,
            "the session stays valid"
        );
        for token in [&a_token, &c_token] {
            assert_eq!(me_status(&server, token).await, 401);
            assert_eq!(
                session_of(&ctx, token).await.revoked_reason.as_deref(),
                Some("account_group_abandoned")
            );
        }
        assert_eq!(group_count(&ctx).await, 0);
        let dissolved = audits(&ctx, "group_dissolved").await;
        assert_eq!(dissolved.len(), 1);
        assert_eq!(dissolved[0].reason.as_deref(), Some("regroup"));
        assert_eq!(dissolved[0].affected_count, Some(2));
        let again = jar.regroup(&server).await;
        assert_ok(&again);
        assert_eq!(json_body(&again.text()), json!({ "regrouped": false }));

        let synced = seed_group(&ctx, &[&u[3], &u[4]]).await;
        let mut valid = synced.browser(0);
        assert_error(&valid.regroup(&server).await, 409, "account_group_in_sync");
        assert_eq!(member_rows(&ctx).await.len(), 2);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T8 Inconsistent session revocation
// ---------------------------------------------------------------------------------------------

/// MA-T8-01, MA-T8-02: a password change on another device and a password reset end the member
/// session: the list shows `reauth_required {session_ended}` and switch answers 403.
#[tokio::test]
#[serial]
async fn ma_t8_01_ma_t8_02_password_change_and_reset_end_the_member_session() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-01", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;

        let mut device = Browser::default();
        assert_ok(&device.login(&server, &u[1].email, None, None).await);
        assert_ok(
            &device
                .post(
                    &server,
                    "/api/v1/me/password",
                    json!({ "current_password": TEST_PASSWORD, "new_password": NEW_PASSWORD }),
                )
                .await,
        );
        let raw = plant_reset_token(&ctx, &u[2], 0).await;
        let mut guest = Browser::default();
        assert_ok(
            &guest
                .post(
                    &server,
                    "/api/v1/auth/reset-password",
                    json!({ "token": raw, "password": NEW_PASSWORD }),
                )
                .await,
        );

        let mut browser = seeded.browser(0);
        let (_, list) = browser.list(&server).await;
        for user in [&u[1], &u[2]] {
            assert_eq!(entry(&list, user)["state"], "reauth_required", "{list}");
            assert_eq!(entry(&list, user)["reason"], "session_ended");
        }
        for idx in [1, 2] {
            let resp = browser
                .switch_to(&server, seeded.members[idx].member.pid)
                .await;
            assert_error(&resp, 403, "account_reauth_required");
            assert_eq!(json_body(&resp.text())["errors"]["reason"], "session_ended");
        }
    })
    .await;
}

/// MA-T8-03: suspended and deactivated members are `unavailable`; switch answers 403
/// `account_unavailable`.
#[tokio::test]
#[serial]
async fn ma_t8_03_suspended_and_deactivated_members_are_unavailable() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-03", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'test' WHERE id = $1",
            vec![u[1].id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE users SET status = 'deactivated', deactivated_at = now() WHERE id = $1",
            vec![u[2].id.into()],
        )
        .await;
        let mut browser = seeded.browser(0);
        let (_, list) = browser.list(&server).await;
        assert_eq!(entry(&list, &u[1])["state"], "unavailable");
        assert_eq!(entry(&list, &u[1])["reason"], "suspended");
        assert_eq!(entry(&list, &u[2])["reason"], "deactivated");
        for (idx, reason) in [(1, "suspended"), (2, "deactivated")] {
            let resp = browser
                .switch_to(&server, seeded.members[idx].member.pid)
                .await;
            assert_error(&resp, 403, "account_unavailable");
            assert_eq!(json_body(&resp.text())["errors"]["reason"], reason);
        }
    })
    .await;
}

/// MA-T8-07: Logout All Devices by A revokes every session of A and deletes only A's member row.
#[tokio::test]
#[serial]
async fn ma_t8_07_logout_all_devices_removes_only_that_member() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-07", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let (elsewhere, _) = ungrouped_session(&ctx, &u[0]).await;
        let mut browser = seeded.browser(0);
        let resp = browser.post_empty(&server, "/api/v1/auth/logout-all").await;
        assert_eq!(resp.status_code(), 204, "{}", resp.text());
        assert!(clears(&resp, SESSION));
        assert!(!clears(&resp, GROUP), "the group keeps B");
        assert_eq!(me_status(&server, &seeded.members[0].token).await, 401);
        assert_eq!(me_status(&server, &elsewhere).await, 401);
        assert!(member_of_user(&ctx, &u[0]).await.is_none());
        assert_eq!(me_status(&server, &seeded.members[1].token).await, 200);
        assert!(member_of_user(&ctx, &u[1]).await.is_some());
        let rows = audits(&ctx, "logout_all_devices").await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].actor_user_id, Some(u[0].id));
    })
    .await;
}

/// Every `user_sessions` row of a user, ended or not.
pub(crate) async fn count_user_sessions(ctx: &AppContext, user_id: i64) -> u64 {
    user_sessions::Entity::find()
        .filter(user_sessions::Column::UserId.eq(user_id))
        .count(&ctx.db)
        .await
        .expect("sessions")
}

/// A passkey row for `user`: another sign-in method, never used to sign in.
async fn insert_placeholder_passkey(ctx: &AppContext, user: &users::Model) {
    execute(
        ctx,
        "INSERT INTO user_passkeys \
           (pid, user_id, credential_id, credential_id_b64url, public_key_cose, nickname) \
         VALUES (gen_random_uuid(), $1, convert_to($2, 'UTF8'), $2, decode('00', 'hex'), 'Key')",
        vec![user.id.into(), format!("placeholder-{}", user.id).into()],
    )
    .await;
}

/// After a self-rotating flow (MA-T8-08): the member row points at the session the response set,
/// the account is the active one, and switching away and back reaches that session again.
async fn assert_member_follows(
    server: &TestServer,
    ctx: &AppContext,
    browser: &mut Browser,
    user: &users::Model,
    other: Uuid,
    flow: &str,
) {
    let raw = browser
        .session
        .clone()
        .unwrap_or_else(|| panic!("{flow}: no session cookie"));
    let session = session_of(ctx, &raw).await;
    assert_eq!(session.user_id, user.id, "{flow}");
    let member = member_of_user(ctx, user)
        .await
        .unwrap_or_else(|| panic!("{flow}: the member row is gone"));
    assert_eq!(member.session_id, Some(session.id), "{flow}: member row");
    let (status, list) = browser.list(server).await;
    assert_eq!(status, 200, "{flow}: {list}");
    assert_eq!(entry(&list, user)["active"], true, "{flow}: {list}");
    assert_ok(&browser.switch_to(server, other).await);
    assert_ok(&browser.switch_to(server, member.pid).await);
    let back = session_of(ctx, browser.session.as_deref().expect("session")).await;
    assert_eq!(back.id, session.id, "{flow}: switching back");
}

/// MA-T8-08: the active member runs every self-rotating flow (change password, TOTP enable, TOTP
/// disable, Google unlink, remove password, set password, confirm email change). After each one
/// the member row points at the replacement session, the account stays active, and switching
/// away and back works.
#[tokio::test]
#[serial]
async fn ma_t8_08_self_rotating_flows_keep_the_member_on_the_new_session() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-08", 2).await;
        insert_placeholder_passkey(&ctx, &u[0]).await;
        execute(
            &ctx,
            "INSERT INTO user_oauth_identities \
               (user_id, provider, issuer, provider_subject, provider_email, \
                provider_email_verified) \
             VALUES ($1, 'google', 'https://accounts.google.com', 'sub-ma-t8-08', $2, TRUE)",
            vec![u[0].id.into(), u[0].email.clone().into()],
        )
        .await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let other = seeded.members[1].member.pid;
        let mut browser = seeded.browser(0);

        let resp = browser
            .post(
                &server,
                "/api/v1/me/password",
                json!({ "current_password": TEST_PASSWORD, "new_password": NEW_PASSWORD }),
            )
            .await;
        assert_ok(&resp);
        assert_member_follows(&server, &ctx, &mut browser, &u[0], other, "change password").await;

        let setup = browser
            .post(
                &server,
                "/api/v1/me/mfa/totp/setup",
                json!({ "current_password": NEW_PASSWORD }),
            )
            .await;
        assert_ok(&setup);
        let secret = decode_base32_20(
            json_body(&setup.text())["secret_base32"]
                .as_str()
                .expect("secret"),
        );
        let step = db_unix_step(&ctx).await - 1;
        let code = totp_code_for_step(&secret, step).expect("code");
        let resp = browser
            .post(
                &server,
                "/api/v1/me/mfa/totp/enable",
                json!({ "code": code }),
            )
            .await;
        assert_ok(&resp);
        assert_member_follows(&server, &ctx, &mut browser, &u[0], other, "TOTP enable").await;

        let code = totp_code_for_step(&secret, step + 1).expect("code");
        let resp = browser
            .post(
                &server,
                "/api/v1/me/mfa/totp/disable",
                json!({ "current_password": NEW_PASSWORD, "code": code }),
            )
            .await;
        assert_ok(&resp);
        assert_member_follows(&server, &ctx, &mut browser, &u[0], other, "TOTP disable").await;

        let resp = browser
            .delete(
                &server,
                "/api/v1/me/oauth/google",
                json!({ "current_password": NEW_PASSWORD }),
            )
            .await;
        assert_ok(&resp);
        assert_member_follows(&server, &ctx, &mut browser, &u[0], other, "Google unlink").await;

        let resp = browser
            .delete(
                &server,
                "/api/v1/me/password",
                json!({ "current_password": NEW_PASSWORD }),
            )
            .await;
        assert_ok(&resp);
        assert_member_follows(&server, &ctx, &mut browser, &u[0], other, "remove password").await;

        // A passkey step-up proof for the current session authorizes the initial password.
        let settings = AppSettings::get(&ctx).expect("settings");
        let current = session_of(&ctx, browser.session.as_deref().expect("session")).await;
        let fresh = reload(&ctx, u[0].id).await;
        let (_, proof, _) = step_up::issue_proof_in_conn(
            &ctx.db,
            &settings,
            fresh.id,
            current.id,
            fresh.token_version,
            StepUpMethod::Passkey,
            StepUpAction::PasswordSet,
            step_up::hash_resource_scope(Some("password")),
        )
        .await
        .expect("step-up proof");
        let resp = browser
            .post(
                &server,
                "/api/v1/me/password/set",
                json!({ "new_password": TEST_PASSWORD, "step_up_token": proof.expose() }),
            )
            .await;
        assert_ok(&resp);
        assert_member_follows(&server, &ctx, &mut browser, &u[0], other, "set password").await;

        let (raw, digest) = tokens::generate();
        execute(
            &ctx,
            "UPDATE users SET pending_email = $1, email_change_token_hash = $2, \
               email_change_requested_at = now(), email_change_sent_at = now(), \
               email_change_request_tv = token_version \
             WHERE id = $3",
            vec![
                "ma-t8-08-new@example.test".into(),
                digest.into(),
                u[0].id.into(),
            ],
        )
        .await;
        let resp = browser
            .post(
                &server,
                "/api/v1/me/email-change/confirm",
                json!({ "token": raw.expose() }),
            )
            .await;
        assert_ok(&resp);
        assert_member_follows(&server, &ctx, &mut browser, &u[0], other, "email change").await;
        assert_eq!(
            reload(&ctx, u[0].id).await.email,
            "ma-t8-08-new@example.test"
        );
    })
    .await;
}

/// INV-14: a self-rotating flow whose calling session was revoked after the request was
/// authenticated (the race of MA-T7-12) answers 401, issues no replacement session, changes
/// nothing and leaves the member row alone.
#[tokio::test]
#[serial]
async fn inv_14_revoked_calling_session_gets_no_replacement() {
    request::<App, _, _>(|_server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "inv-14", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let calling = seeded.members[0].session.clone();
        execute(
            &ctx,
            "UPDATE user_sessions SET revoked_at = now(), revoked_reason = 'revoked_by_user' \
             WHERE id = $1",
            vec![calling.id.into()],
        )
        .await;
        let sessions_before = count_user_sessions(&ctx, u[0].id).await;
        let actor = u[0].to_actor().expect("actor");
        let tv = u[0].token_version;

        let err = identity::change_password(&ctx, &actor, calling.id, TEST_PASSWORD, NEW_PASSWORD)
            .await
            .expect_err("revoked calling session");
        assert!(matches!(err, AppError::Unauthorized), "{err:?}");
        assert_eq!(err.status().as_u16(), 401);
        let err = totp_mfa::enable_totp(&ctx, &actor, tv, calling.id, "123456")
            .await
            .expect_err("revoked calling session");
        assert!(matches!(err, AppError::Unauthorized), "{err:?}");
        let err = identity::confirm_email_change(&ctx, &actor, tv, calling.id, "not-a-token")
            .await
            .expect_err("revoked calling session");
        assert!(matches!(err, AppError::Unauthorized), "{err:?}");

        assert_eq!(
            count_user_sessions(&ctx, u[0].id).await,
            sessions_before,
            "no replacement session"
        );
        let after = reload(&ctx, u[0].id).await;
        assert_eq!(after.password, u[0].password, "password unchanged");
        assert_eq!(after.token_version, tv);
        let member = member_of_user(&ctx, &u[0]).await.expect("member");
        assert_eq!(member.session_id, Some(calling.id));
    })
    .await;
}

/// MA-T8-09: flag off, Logout Current with a valid token dissolves the group: all sessions
/// revoked (`multi_account_disabled` for the others), group deleted, both cookies cleared.
#[tokio::test]
#[serial]
async fn ma_t8_09_flag_off_logout_current_dissolves_the_group() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-09", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;
        disable_multi_account(&ctx).await;
        let mut browser = seeded.browser(0);
        let resp = browser.logout(&server).await;
        assert_eq!(resp.status_code(), 204, "{}", resp.text());
        assert!(clears(&resp, SESSION) && clears(&resp, GROUP));
        assert_eq!(
            session_by_id(&ctx, seeded.members[0].session.id)
                .await
                .revoked_reason
                .as_deref(),
            Some("logout")
        );
        for m in &seeded.members[1..] {
            assert_eq!(
                session_by_id(&ctx, m.session.id)
                    .await
                    .revoked_reason
                    .as_deref(),
                Some("multi_account_disabled")
            );
        }
        assert_eq!(group_count(&ctx).await, 0);
        let dissolved = audits(&ctx, "group_dissolved").await;
        assert_eq!(dissolved.len(), 1);
        assert_eq!(
            dissolved[0].reason.as_deref(),
            Some("multi_account_disabled")
        );
    })
    .await;
}

/// MA-T8-10: flag off, a plain sign-in with a valid token dissolves the group and clears the
/// cookie; with a stale token only the old session's member row is deleted.
#[tokio::test]
#[serial]
async fn ma_t8_10_flag_off_plain_login_dissolves_only_a_verified_group() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-10", 6).await;
        let valid = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let stale = seed_group(&ctx, &[&u[3], &u[4]]).await;
        disable_multi_account(&ctx).await;

        let mut browser = valid.browser(0);
        let resp = browser.login(&server, &u[2].email, None, None).await;
        assert_ok(&resp);
        assert!(clears(&resp, GROUP));
        assert_eq!(
            session_of(&ctx, browser.session.as_deref().unwrap())
                .await
                .user_id,
            u[2].id
        );
        assert_eq!(
            session_by_id(&ctx, valid.members[0].session.id)
                .await
                .revoked_reason
                .as_deref(),
            Some("login_replaced")
        );
        assert_eq!(
            session_by_id(&ctx, valid.members[1].session.id)
                .await
                .revoked_reason
                .as_deref(),
            Some("multi_account_disabled")
        );
        assert!(account_session_groups::Entity::find_by_id(valid.group_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .is_none());

        let (unknown, _) = tokens::generate();
        let mut browser = Browser::with(Some(&stale.members[0].token), Some(unknown.expose()));
        let resp = browser.login(&server, &u[5].email, None, None).await;
        assert_ok(&resp);
        assert!(set_cookies_named(&resp, GROUP).is_empty());
        assert_eq!(
            session_by_id(&ctx, stale.members[0].session.id)
                .await
                .revoked_reason
                .as_deref(),
            Some("login_replaced")
        );
        assert!(member_of_user(&ctx, &u[3]).await.is_none());
        assert!(member_of_user(&ctx, &u[4]).await.is_some());
        assert_eq!(me_status(&server, &stale.members[1].token).await, 200);
    })
    .await;
}

/// MA-T8-11: `session_cleanup` purges a member's long-expired session (the member keeps its row
/// with `session_id = NULL`, state `session_ended`) and groups expired beyond retention.
#[tokio::test]
#[serial]
async fn ma_t8_11_cleanup_purges_ended_sessions_and_expired_groups() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-11", 3).await;
        let live = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let expired = seed_group(&ctx, &[&u[2]]).await;
        execute(
            &ctx,
            "UPDATE user_sessions SET created_at = now() - interval '20 days', \
             last_seen_at = now() - interval '20 days', expires_at = now() - interval '10 days', \
             max_expires_at = now() - interval '10 days' WHERE id = $1",
            vec![live.members[1].session.id.into()],
        )
        .await;
        expire_group(&ctx, expired.group_id, 10).await;

        SessionCleanup.run(&ctx, &Vars::default()).await.unwrap();

        let b = member_of_user(&ctx, &u[1]).await.expect("member row kept");
        assert_eq!(b.session_id, None);
        assert!(account_session_groups::Entity::find_by_id(expired.group_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .is_none());
        assert!(member_of_user(&ctx, &u[2]).await.is_none());
        let mut browser = live.browser(0);
        let (_, list) = browser.list(&server).await;
        assert_eq!(entry(&list, &u[1])["state"], "reauth_required");
        assert_eq!(entry(&list, &u[1])["reason"], "session_ended");
    })
    .await;
}

/// MA-T8-12: a member at `max_expires_at` answers 403 `{session_ended}`, and a rotation never
/// extends a session past `max_expires_at`.
#[tokio::test]
#[serial]
async fn ma_t8_12_switch_never_extends_past_max_expires_at() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-12", 3).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2]]).await;
        execute(
            &ctx,
            "UPDATE user_sessions SET expires_at = now() + interval '30 seconds', \
             max_expires_at = now() + interval '60 seconds' WHERE id = $1",
            vec![seeded.members[1].session.id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE user_sessions SET created_at = now() - interval '1 hour', \
             expires_at = now() - interval '1 second', \
             max_expires_at = now() - interval '1 second' WHERE id = $1",
            vec![seeded.members[2].session.id.into()],
        )
        .await;
        let mut browser = seeded.browser(0);
        let resp = browser
            .switch_to(&server, seeded.members[2].member.pid)
            .await;
        assert_error(&resp, 403, "account_reauth_required");
        assert_eq!(json_body(&resp.text())["errors"]["reason"], "session_ended");

        let resp = browser
            .switch_to(&server, seeded.members[1].member.pid)
            .await;
        assert_ok(&resp);
        let rotated = session_by_id(&ctx, seeded.members[1].session.id).await;
        assert!(rotated.expires_at <= rotated.max_expires_at);
        assert!(json_body(&resp.text())["expires_in"].as_u64().unwrap() <= 60);
    })
    .await;
}

/// MA-T8-13: Logout All Accounts with a stale token revokes only the request's session and
/// answers `remaining: null`; bootstrap with the jar's token still reports accounts; the repeated
/// call signs everyone out.
#[tokio::test]
#[serial]
async fn ma_t8_13_logout_all_with_a_stale_token_then_repeat() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t8-13", 3).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        assert_ok(&browser.add_account(&server, &u[1].email).await);
        let mut in_flight = browser.clone();
        let b_token = in_flight.session.clone().unwrap();
        assert_ok(&browser.add_account(&server, &u[2].email).await);

        let first = in_flight.logout_all_accounts(&server).await;
        assert_ok(&first);
        assert_eq!(
            json_body(&first.text()),
            json!({ "signed_out": true, "remaining": null })
        );
        assert!(!clears(&first, GROUP));
        assert_eq!(me_status(&server, &b_token).await, 401);
        assert!(member_of_user(&ctx, &u[1]).await.is_none());
        let unverified = audits(&ctx, "logout_all_accounts").await;
        assert_eq!(unverified[0].reason.as_deref(), Some("group_unverified"));

        let boot = browser.bootstrap(&server).await;
        assert_eq!(boot["multi_account"]["account_count"], 2);
        let second = browser.logout_all_accounts(&server).await;
        assert_ok(&second);
        assert_eq!(json_body(&second.text())["remaining"], 0);
        assert!(clears(&second, GROUP));
        assert_eq!(group_count(&ctx).await, 0);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T10 MFA and step-up bypass, T15 abuse (lockout)
// ---------------------------------------------------------------------------------------------

/// MA-T10-05 (password part), MA-T15-06 (password part): a locked-out member answers 403
/// `{locked}`; password re-authentication answers 401 while locked and works after the lockout.
#[tokio::test]
#[serial]
async fn ma_t10_05_ma_t15_06_locked_member_needs_a_new_sign_in() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t10-05", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut attacker = Browser::default();
        let max = AppSettings::get(&ctx)
            .unwrap()
            .auth
            .login_max_failed_attempts;
        for _ in 0..max {
            let resp = attacker
                .login_with(
                    &server,
                    &u[1].email,
                    "definitely wrong password",
                    None,
                    None,
                )
                .await;
            assert_eq!(resp.status_code(), 401, "{}", resp.text());
        }
        assert!(reload(&ctx, u[1].id).await.locked_until.is_some());

        let mut browser = seeded.browser(0);
        let v_id = seeded.members[1].member.pid;
        let resp = browser.switch_to(&server, v_id).await;
        assert_error(&resp, 403, "account_reauth_required");
        assert_eq!(json_body(&resp.text())["errors"]["reason"], "locked");
        let reauth = browser
            .login(&server, &u[1].email, Some("add_account"), Some(v_id))
            .await;
        assert_error(&reauth, 401, "invalid_credentials");

        execute(
            &ctx,
            "UPDATE users SET locked_until = NULL WHERE id = $1",
            vec![u[1].id.into()],
        )
        .await;
        let reauth = browser
            .login(&server, &u[1].email, Some("add_account"), Some(v_id))
            .await;
        assert_ok(&reauth);
        assert_eq!(
            session_of(&ctx, browser.session.as_deref().unwrap())
                .await
                .user_id,
            u[1].id
        );
    })
    .await;
}

/// MA-T10-06: with `require_mfa_for_admins` on, an admin without MFA who joins the group by Add
/// Account, and again by re-authentication after a switch away, gets a session as any sign-in
/// does, but `RequireAdmin` still answers 403 `admin_mfa_enrollment_required` on the admin
/// endpoints; the group changes nothing about the policy, and enrolling lifts the block.
#[tokio::test]
#[serial]
async fn ma_t10_06_admin_without_mfa_stays_blocked_after_add_and_reauth() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        execute(
            &ctx,
            "INSERT INTO email_ownership_policies \
             (id, require_email_ownership_for_password_reset, \
              require_email_ownership_for_event_emails, require_mfa_for_admins) \
             VALUES (1, true, true, true) \
             ON CONFLICT (id) DO UPDATE SET require_mfa_for_admins = true",
            vec![],
        )
        .await;
        let u = make_users(&ctx, "ma-t10-06", 1).await;
        let admin = create_admin(&ctx, "ma-t10-06-admin@example.test").await;
        assert!(admin.mfa_enabled_at.is_none());
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        assert_ok(&browser.add_account(&server, &admin.email).await);
        for path in ["/api/v1/admin/users", "/api/v1/admin/events"] {
            assert_error(
                &browser.get(&server, path).await,
                403,
                "admin_mfa_enrollment_required",
            );
        }
        assert_eq!(
            me_status(&server, browser.session.as_deref().unwrap()).await,
            200
        );

        let (_, list) = browser.list(&server).await;
        let admin_id = account_id(&list, &admin);
        assert_ok(&browser.switch_to(&server, account_id(&list, &u[0])).await);
        assert_error(
            &browser.switch_to(&server, admin_id).await,
            403,
            "account_reauth_required",
        );
        assert_ok(
            &browser
                .login(&server, &admin.email, Some("add_account"), Some(admin_id))
                .await,
        );
        let reauthenticated = session_of(&ctx, browser.session.as_deref().unwrap()).await;
        assert_eq!(reauthenticated.user_id, admin.id);
        assert_error(
            &browser.get(&server, "/api/v1/admin/users").await,
            403,
            "admin_mfa_enrollment_required",
        );

        execute(
            &ctx,
            "UPDATE users SET mfa_enabled_at = now() WHERE id = $1",
            vec![admin.id.into()],
        )
        .await;
        let resp = browser.get(&server, "/api/v1/admin/users").await;
        assert_eq!(resp.status_code(), 200, "{}", resp.text());
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T11 Leakage through logs, caches or storage
// ---------------------------------------------------------------------------------------------

/// MA-T11-06: audit rows have no token column; `ip_hash` is 32 lowercase hex characters, not the
/// address and not a rate-limit key; the device label is the sanitized label.
#[tokio::test]
#[serial]
async fn ma_t11_06_audit_rows_hold_no_secrets() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t11-06", 2).await;
        let mut browser = Browser {
            ip: Some("203.0.113.9".to_string()),
            user_agent: Some(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/120.0 Safari/537.36".to_string(),
            ),
            ..Default::default()
        };
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        assert_ok(&browser.add_account(&server, &u[1].email).await);
        let (_, list) = browser.list(&server).await;
        assert_ok(&browser.switch_to(&server, account_id(&list, &u[0])).await);

        let columns = ctx
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT column_name FROM information_schema.columns \
                 WHERE table_name = 'account_session_audit_logs'",
            ))
            .await
            .unwrap();
        for c in columns {
            let name: String = c.try_get("", "column_name").unwrap();
            assert!(!name.contains("token"), "{name}");
        }
        let keys: Vec<String> = ctx
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT bucket_key FROM http_rate_limits",
            ))
            .await
            .unwrap()
            .into_iter()
            .map(|r| r.try_get::<String>("", "bucket_key").unwrap())
            .collect();
        let rows = account_session_audit_logs::Entity::find()
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(rows.len() >= 3, "login, account_added, account_switched");
        for row in rows {
            let hash = row.ip_hash.expect("ip hash");
            assert_eq!(hash.len(), 32);
            assert!(hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
            assert!(!hash.contains("203"));
            assert!(
                keys.iter().all(|k| !k.contains(&hash)),
                "{hash} reused in {keys:?}"
            );
            assert_eq!(row.device_label.as_deref(), Some("Chrome on Windows"));
        }
    })
    .await;
}

/// MA-T11-09 (password): add mode with a valid context audits wrong passwords and unknown emails
/// as `account_add_denied {invalid_credentials}`; plain sign-in failures write no row.
#[tokio::test]
#[serial]
async fn ma_t11_09_add_mode_credential_failures_are_audited() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t11-09", 2).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        let wrong = browser
            .login_with(
                &server,
                &u[1].email,
                "wrong password here",
                Some("add_account"),
                None,
            )
            .await;
        assert_error(&wrong, 401, "invalid_credentials");
        let unknown = browser
            .login_with(
                &server,
                "nobody-ma-t11-09@example.test",
                TEST_PASSWORD,
                Some("add_account"),
                None,
            )
            .await;
        assert_error(&unknown, 401, "invalid_credentials");
        let denied = audits(&ctx, "account_add_denied").await;
        assert_eq!(denied.len(), 2);
        for row in &denied {
            assert_eq!(row.reason.as_deref(), Some("invalid_credentials"));
            assert_eq!(row.actor_user_id, Some(u[0].id));
            assert_eq!(row.target_user_id, None);
        }

        let mut plain = Browser::default();
        let _ = plain
            .login_with(&server, &u[1].email, "wrong password here", None, None)
            .await;
        let _ = browser
            .login_with(&server, &u[1].email, "wrong password here", None, None)
            .await;
        assert_eq!(audits(&ctx, "account_add_denied").await.len(), 2);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T14 Feature-flag bypass
// ---------------------------------------------------------------------------------------------

/// MA-T14-01 (password), MA-T14-03: with the flag off, `add_account` answers 403
/// `multi_account_disabled` before credentials are checked; bootstrap reports
/// `{ enabled: false }` only.
#[tokio::test]
#[serial]
async fn ma_t14_01_ma_t14_03_flag_off_refuses_add_before_credentials() {
    request::<App, _, _>(|server, ctx| async move {
        let u = make_users(&ctx, "ma-t14-01", 2).await;
        let mut browser = Browser::default();
        assert_ok(&browser.login(&server, &u[0].email, None, None).await);
        let resp = browser
            .login_with(
                &server,
                &u[1].email,
                "wrong password here",
                Some("add_account"),
                None,
            )
            .await;
        assert_error(&resp, 403, "multi_account_disabled");
        assert_eq!(reload(&ctx, u[1].id).await.failed_login_attempts, 0);
        assert!(!sets(&resp, SESSION));
        let denied = audits(&ctx, "account_add_denied").await;
        assert_eq!(denied.len(), 1);
        assert_eq!(denied[0].reason.as_deref(), Some("multi_account_disabled"));

        let boot = browser.bootstrap(&server).await;
        assert_eq!(boot["multi_account"], json!({ "enabled": false }));
    })
    .await;
}

/// MA-T14-02, MA-T14-07: with the flag off, list, switch, remove and regroup answer 403; switch
/// and remove write denial rows, list and regroup only count the denial.
#[tokio::test]
#[serial]
async fn ma_t14_02_ma_t14_07_flag_off_refuses_group_operations() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t14-02", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        disable_multi_account(&ctx).await;
        let list_before = account_metric(
            AccountOpMetric::List,
            AccountOpReasonMetric::MultiAccountDisabled,
        );
        let regroup_before = account_metric(
            AccountOpMetric::Regroup,
            AccountOpReasonMetric::MultiAccountDisabled,
        );
        let mut browser = seeded.browser(0);
        let b_id = seeded.members[1].member.pid;
        assert_error(
            &browser.get(&server, "/api/v1/auth/accounts").await,
            403,
            "multi_account_disabled",
        );
        assert_error(
            &browser.switch_to(&server, b_id).await,
            403,
            "multi_account_disabled",
        );
        assert_error(
            &browser.remove(&server, b_id).await,
            403,
            "multi_account_disabled",
        );
        assert_error(
            &browser.regroup(&server).await,
            403,
            "multi_account_disabled",
        );

        assert_eq!(audits(&ctx, "account_switch_denied").await.len(), 1);
        assert_eq!(audits(&ctx, "account_remove_denied").await.len(), 1);
        assert_eq!(
            audit_count(&ctx).await,
            2,
            "no rows for list and regroup (A8)"
        );
        assert!(
            account_metric(
                AccountOpMetric::List,
                AccountOpReasonMetric::MultiAccountDisabled
            ) > list_before
        );
        assert!(
            account_metric(
                AccountOpMetric::Regroup,
                AccountOpReasonMetric::MultiAccountDisabled
            ) > regroup_before
        );
        assert_eq!(member_rows(&ctx).await.len(), 2);
    })
    .await;
}

/// MA-T14-05: a missing flag row reads as off.
#[tokio::test]
#[serial]
async fn ma_t14_05_missing_flag_row_reads_as_off() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t14-05", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        execute(
            &ctx,
            "DELETE FROM system_feature_flags WHERE key = 'multi_account_enabled'",
            vec![],
        )
        .await;
        let mut browser = seeded.browser(0);
        assert_error(
            &browser.get(&server, "/api/v1/auth/accounts").await,
            403,
            "multi_account_disabled",
        );
        assert_error(
            &browser
                .switch_to(&server, seeded.members[1].member.pid)
                .await,
            403,
            "multi_account_disabled",
        );
        assert_eq!(
            browser.bootstrap(&server).await["multi_account"],
            json!({ "enabled": false })
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// T15 Abuse and denial of service
// ---------------------------------------------------------------------------------------------

/// MA-T15-02, MA-T15-03: switch above `account_switch`, and remove, logout-all and regroup above
/// `account_group_mutation` (both keyed by the group) answer 429 with `Retry-After`.
#[tokio::test]
#[serial]
async fn ma_t15_02_ma_t15_03_group_scoped_rate_limits() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.account_switch = BucketRule::new(1, 2);
            rl.account_group_mutation = BucketRule::new(1, 1);
        });
        let u = make_users(&ctx, "ma-t15-02", 4).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2], &u[3]]).await;
        let mut browser = seeded.browser(0);
        assert_ok(
            &browser
                .switch_to(&server, seeded.members[1].member.pid)
                .await,
        );
        assert_ok(
            &browser
                .switch_to(&server, seeded.members[0].member.pid)
                .await,
        );
        let limited = browser
            .switch_to(&server, seeded.members[1].member.pid)
            .await;
        assert_eq!(limited.status_code(), 429, "{}", limited.text());
        assert!(header(&limited, "retry-after").is_some());

        assert_ok(&browser.remove(&server, seeded.members[3].member.pid).await);
        for resp in [
            browser.logout_all_accounts(&server).await,
            browser.regroup(&server).await,
            browser.remove(&server, seeded.members[2].member.pid).await,
        ] {
            assert_eq!(resp.status_code(), 429, "{}", resp.text());
            assert!(header(&resp, "retry-after").is_some());
        }
        assert_eq!(member_rows(&ctx).await.len(), 3);
    })
    .await;
}

/// MA-T15-04: switch calls with random group cookies and no session answer 401 (or 429) and
/// write no audit row.
#[tokio::test]
#[serial]
async fn ma_t15_04_random_group_cookies_without_a_session() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let mut guest = Browser::default();
        guest.refresh_csrf(&server).await;
        for _ in 0..200 {
            let (raw, _) = tokens::generate();
            let mut probe = guest.clone();
            probe.group = Some(raw.expose().to_string());
            let resp = probe
                .req(server.post("/api/v1/auth/accounts/switch"))
                .add_header("x-csrf-token", guest.csrf.clone().unwrap())
                .json(&json!({ "account_id": Uuid::new_v4() }))
                .await;
            let status = resp.status_code().as_u16();
            assert!(status == 401 || status == 429, "{status}: {}", resp.text());
            if status == 401 {
                assert_eq!(error_code(&resp), "account_group_invalid");
            }
        }
        assert_eq!(audit_count(&ctx).await, 0);
    })
    .await;
}

/// MA-T15-05 (password parts): a non-UUID `account_id` is 400 `invalid_request`; an unknown
/// `intent` and `reauth_account_id` without `add_account` are 400 `validation_failed` with field
/// code `invalid_auth_intent` (A14).
#[tokio::test]
#[serial]
async fn ma_t15_05_malformed_inputs_are_400() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t15-05", 2).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1]]).await;
        let mut browser = seeded.browser(0);
        let resp = browser
            .post(
                &server,
                "/api/v1/auth/accounts/switch",
                json!({ "account_id": "nope" }),
            )
            .await;
        assert_error(&resp, 400, "invalid_request");

        let mut guest = Browser::default();
        let resp = guest
            .post(
                &server,
                "/api/v1/auth/login",
                json!({ "email": u[1].email, "password": TEST_PASSWORD, "intent": "switch" }),
            )
            .await;
        assert_error(&resp, 400, "validation_failed");
        assert_eq!(
            json_body(&resp.text())["errors"]["intent"][0]["code"],
            "invalid_auth_intent"
        );

        let resp = guest
            .post(
                &server,
                "/api/v1/auth/login",
                json!({
                    "email": u[1].email,
                    "password": TEST_PASSWORD,
                    "reauth_account_id": seeded.members[1].member.pid
                }),
            )
            .await;
        assert_error(&resp, 400, "validation_failed");
        assert_eq!(
            json_body(&resp.text())["errors"]["reauth_account_id"][0]["code"],
            "invalid_auth_intent"
        );
        let resp = guest
            .post(
                &server,
                "/api/v1/auth/login",
                json!({
                    "email": u[1].email,
                    "password": TEST_PASSWORD,
                    "intent": "add_account",
                    "reauth_account_id": "not-a-uuid"
                }),
            )
            .await;
        assert_error(&resp, 400, "invalid_request");
        assert_eq!(reload(&ctx, u[1].id).await.failed_login_attempts, 0);
    })
    .await;
}

/// MA-T15-07: in a full group, a plain sign-in as an existing member and an add-mode
/// re-authentication succeed (members repointed); adding a sixth account answers 409
/// `account_limit_reached {limit: 5}`.
#[tokio::test]
#[serial]
async fn ma_t15_07_full_group_limits_only_new_accounts() {
    request::<App, _, _>(|server, ctx| async move {
        enable_multi_account(&ctx).await;
        let u = make_users(&ctx, "ma-t15-07", 6).await;
        let seeded = seed_group(&ctx, &[&u[0], &u[1], &u[2], &u[3], &u[4]]).await;

        let mut chooser = Browser::with(None, Some(&seeded.group_token));
        assert_ok(&chooser.login(&server, &u[2].email, None, None).await);
        let m2 = member_of_user(&ctx, &u[2]).await.unwrap();
        assert_eq!(m2.pid, seeded.members[2].member.pid);
        assert_ne!(m2.session_id, Some(seeded.members[2].session.id));

        let reauth = chooser
            .login(
                &server,
                &u[1].email,
                Some("add_account"),
                Some(seeded.members[1].member.pid),
            )
            .await;
        assert_ok(&reauth);
        assert_eq!(member_rows(&ctx).await.len(), 5);

        let sixth = chooser.add_account(&server, &u[5].email).await;
        assert_error(&sixth, 409, "account_limit_reached");
        assert_eq!(json_body(&sixth.text())["errors"], json!({ "limit": 5 }));
        assert!(member_of_user(&ctx, &u[5]).await.is_none());
        assert_eq!(member_rows(&ctx).await.len(), 5);
    })
    .await;
}
