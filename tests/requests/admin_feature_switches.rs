//! Runtime feature switches (ADR-056, FEAT-003, Addendum 2026-12-20 (1); design 2.4 AC 39-44,
//! 48; plan R3-8): `GET` and `PATCH /api/v1/admin/settings/feature-switches`, the snapshot, the
//! rollout guard and the boot behaviour.

use std::{sync::Arc, time::Duration};

use axum::Router;
use event_platform::{
    app::App,
    services::feature_switches::{FeatureSwitch, FeatureSwitches, REFRESH_AFTER},
    settings::AppSettings,
};
use loco_rs::{
    app::{AppContext, Hooks},
    boot::create_context,
    environment::Environment,
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use tokio::sync::Barrier;

use crate::{
    requests::admin_contributions::{admin_with, json_body, proof},
    services::contributions_reconcile::scalar_i64,
    support::{
        create_admin, create_user, execute, log_capture, login, TestRequestSessionExt, TestSession,
        TEST_PASSWORD,
    },
};

const URL: &str = "/api/v1/admin/settings/feature-switches";
const LEADERBOARD: &str = "community_leaderboard_enabled";
const INK: &str = "ink_theme_enabled";

async fn patch(
    server: &TestServer,
    session: &TestSession,
    body: &Value,
    token: Option<&str>,
) -> axum_test::TestResponse {
    let mut req = server.patch(URL).with_session(session);
    if let Some(token) = token {
        req = req.add_header("x-step-up-token", token.to_string());
    }
    req.json(body).await
}

async fn show(server: &TestServer, session: &TestSession) -> Value {
    let response = server.get(URL).with_session(session).await;
    assert_eq!(response.status_code(), 200, "{}", response.text());
    assert_eq!(
        response
            .maybe_header("cache-control")
            .and_then(|v| v.to_str().ok().map(str::to_owned))
            .as_deref(),
        Some("no-store")
    );
    json_body(&response.text())
}

fn switch<'a>(view: &'a Value, key: &str) -> &'a Value {
    view["switches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == key)
        .unwrap_or_else(|| panic!("no switch {key} in {view}"))
}

async fn flag(ctx: &AppContext, key: &str) -> Option<bool> {
    ctx.db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT enabled FROM system_feature_flags WHERE key = $1",
            [key.into()],
        ))
        .await
        .unwrap()
        .map(|r| r.try_get("", "enabled").unwrap())
}

async fn audit_count(ctx: &AppContext) -> i64 {
    scalar_i64(
        ctx,
        "SELECT COUNT(*)::bigint FROM admin_audit_logs WHERE action = 'policy.feature_switch_updated'",
        Vec::new(),
    )
    .await
}

fn switches(ctx: &AppContext) -> Arc<FeatureSwitches> {
    ctx.shared_store
        .get::<Arc<FeatureSwitches>>()
        .expect("FeatureSwitches in the shared store")
}

async fn insert_run(ctx: &AppContext, mode: &str, scope: &str, stats: &Value, offset: &str) {
    execute(
        ctx,
        &format!(
            "INSERT INTO contribution_backfill_runs
                 (mode, scope, status, triggered_by, stats, started_at, heartbeat_at, finished_at)
             VALUES ($1, $2, 'completed', 'cli', $3::jsonb,
                     now() + interval '{offset}', now(), now() + interval '{offset}' + interval '1 second')"
        ),
        vec![mode.into(), scope.into(), stats.to_string().into()],
    )
    .await;
}

fn clean_drift() -> Value {
    json!({ "drift": {
        "queue_backlog": 0, "missing_award": 0, "stale_award": 0,
        "orphaned_award": 0, "points_mismatch": 0, "invariant_violations": 0 } })
}

// ---------------------------------------------------------------------------------------------
// AC 41: who may read and flip.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac41_access_matrix_and_the_view_shape() {
    request::<App, _, _>(|request, ctx| async move {
        assert_eq!(request.get(URL).await.status_code(), 401);
        create_user(&ctx, "lb-fs-user@example.test", TEST_PASSWORD, true).await;
        let user = login(&request, "lb-fs-user@example.test", TEST_PASSWORD).await;
        assert_eq!(
            request.get(URL).with_session(&user).await.status_code(),
            403
        );
        assert_eq!(
            patch(
                &request,
                &user,
                &json!({ "switch": INK, "enabled": false }),
                None
            )
            .await
            .status_code(),
            403
        );

        // An admin without the capability sees both switches, can flip Ink, and sees the
        // leaderboard switch read-only without a rollout block.
        let (_plain, plain) = admin_with(&request, &ctx, "lb-fs-plain@example.test", &[]).await;
        let view = show(&request, &plain).await;
        let leaderboard = switch(&view, LEADERBOARD);
        assert_eq!(leaderboard["label"], "Community leaderboard");
        assert_eq!(leaderboard["enabled"], true);
        assert_eq!(leaderboard["can_edit"], false);
        assert_eq!(leaderboard["requires_step_up"], true);
        assert_eq!(leaderboard["rollout"], Value::Null);
        assert_eq!(leaderboard["updated_at"], Value::Null);
        let ink = switch(&view, INK);
        assert_eq!(ink["enabled"], true);
        assert_eq!(ink["can_edit"], true);
        assert_eq!(ink["requires_step_up"], false);
        assert_eq!(ink["rollout"], Value::Null);
        assert_eq!(view["recent_audits"], json!([]));

        let response = patch(
            &request,
            &plain,
            &json!({ "switch": INK, "enabled": false }),
            None,
        )
        .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let view = json_body(&response.text());
        assert_eq!(switch(&view, INK)["enabled"], false);
        assert_eq!(switch(&view, INK)["updated_by"]["name"], "Test User");
        assert_eq!(view["recent_audits"][0]["switch"], INK);
        assert_eq!(view["recent_audits"][0]["old_value"], true);
        assert_eq!(view["recent_audits"][0]["new_value"], false);
        assert_eq!(flag(&ctx, INK).await, Some(false));

        let response = patch(
            &request,
            &plain,
            &json!({ "switch": LEADERBOARD, "enabled": false }),
            None,
        )
        .await;
        assert_eq!(response.status_code(), 403);
        assert_eq!(
            json_body(&response.text())["error"],
            "contribution_capability_required"
        );
        assert_eq!(flag(&ctx, LEADERBOARD).await, Some(true));

        // A holder of `contributions.configure` gets the rollout block.
        let (_holder, holder) = admin_with(
            &request,
            &ctx,
            "lb-fs-holder@example.test",
            &["contributions.configure"],
        )
        .await;
        let view = show(&request, &holder).await;
        let leaderboard = switch(&view, LEADERBOARD);
        assert_eq!(leaderboard["can_edit"], true);
        assert_eq!(
            leaderboard["rollout"],
            json!({ "ready": false, "missing": ["backfill_apply", "consistency_report"] })
        );

        // Body validation.
        for body in [
            json!({ "switch": "multi_account_enabled", "enabled": true }),
            json!({ "switch": INK }),
            json!({ "enabled": true }),
            json!({ "switch": INK, "enabled": true, "extra": 1 }),
        ] {
            let response = patch(&request, &holder, &body, None).await;
            assert_eq!(response.status_code(), 400, "{body}: {}", response.text());
        }
        let response = patch(
            &request,
            &holder,
            &json!({ "switch": "nope", "enabled": true }),
            None,
        )
        .await;
        assert_eq!(
            json_body(&response.text())["errors"]["switch"][0]["code"],
            "unknown_feature_switch"
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 40: the leaderboard switch, step-up and the rollout guard.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac40_the_leaderboard_switch_needs_step_up_and_a_clean_rollout() {
    request::<App, _, _>(|request, ctx| async move {
        let (_holder, session) = admin_with(
            &request,
            &ctx,
            "lb-fs-b@example.test",
            &["contributions.configure"],
        )
        .await;
        let off = json!({ "switch": LEADERBOARD, "enabled": false });
        let on = json!({ "switch": LEADERBOARD, "enabled": true });

        // Turning it off needs the capability and step-up, never the rollout check.
        let response = patch(&request, &session, &off, None).await;
        assert_eq!(response.status_code(), 403);
        assert_eq!(json_body(&response.text())["error"], "step_up_required");
        assert_eq!(flag(&ctx, LEADERBOARD).await, Some(true));
        let token = proof(&request, &session).await;
        let response = patch(&request, &session, &off, Some(&token)).await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(
            switch(&json_body(&response.text()), LEADERBOARD)["enabled"],
            false
        );
        assert_eq!(flag(&ctx, LEADERBOARD).await, Some(false));
        assert_eq!(audit_count(&ctx).await, 1);
        // The proof was consumed.
        let response = patch(&request, &session, &on, Some(&token)).await;
        assert_eq!(response.status_code(), 401, "{}", response.text());
        assert_eq!(json_body(&response.text())["error"], "step_up_invalid");

        // On, step 1: no step-up proof.
        let response = patch(&request, &session, &on, None).await;
        assert_eq!(response.status_code(), 403);
        assert_eq!(json_body(&response.text())["error"], "step_up_required");

        // On, step 2: no apply run, no report. A refused flip rolls back, so the proof is
        // not consumed and serves every attempt below.
        let token = proof(&request, &session).await;
        let response = patch(&request, &session, &on, Some(&token)).await;
        assert_eq!(response.status_code(), 409, "{}", response.text());
        let body = json_body(&response.text());
        assert_eq!(body["error"], "leaderboard_rollout_incomplete");
        assert_eq!(
            body["errors"]["missing"],
            json!(["backfill_apply", "consistency_report"])
        );

        // An apply run, but no report after it.
        insert_run(&ctx, "apply", "all", &json!({}), "-10 minutes").await;
        let response = patch(&request, &session, &on, Some(&token)).await;
        assert_eq!(response.status_code(), 409);
        assert_eq!(
            json_body(&response.text())["errors"]["missing"],
            json!(["consistency_report"])
        );

        // A report that predates the apply run does not count; a recent-scope report neither.
        insert_run(&ctx, "report", "all", &clean_drift(), "-20 minutes").await;
        insert_run(&ctx, "report", "recent", &clean_drift(), "-1 minutes").await;
        let response = patch(&request, &session, &on, Some(&token)).await;
        assert_eq!(
            json_body(&response.text())["errors"]["missing"],
            json!(["consistency_report"])
        );

        // A full report after the apply run, with drift.
        insert_run(
            &ctx,
            "report",
            "all",
            &json!({ "drift": {
                "queue_backlog": 0, "missing_award": 3, "stale_award": 0,
                "orphaned_award": 0, "points_mismatch": 0, "invariant_violations": 0 } }),
            "-5 minutes",
        )
        .await;
        let response = patch(&request, &session, &on, Some(&token)).await;
        assert_eq!(response.status_code(), 409);
        let body = json_body(&response.text());
        assert_eq!(
            body["errors"]["missing"],
            json!(["clean_consistency_report"])
        );
        assert_eq!(body["errors"]["drift"]["missing_award"], 3);
        let view = show(&request, &session).await;
        assert_eq!(
            switch(&view, LEADERBOARD)["rollout"],
            json!({ "ready": false, "missing": ["clean_consistency_report"] })
        );

        // The next full report is clean: the switch turns on, and the proof is consumed.
        insert_run(&ctx, "report", "all", &clean_drift(), "-1 minutes").await;
        let response = patch(&request, &session, &on, Some(&token)).await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let view = json_body(&response.text());
        assert_eq!(switch(&view, LEADERBOARD)["enabled"], true);
        assert_eq!(
            switch(&view, LEADERBOARD)["rollout"],
            json!({ "ready": true, "missing": [] })
        );
        assert_eq!(flag(&ctx, LEADERBOARD).await, Some(true));
        assert_eq!(audit_count(&ctx).await, 2);
        assert!(switches(&ctx).snapshot().community_leaderboard);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 42: one audit row per effective flip; a no-op writes nothing and keeps the proof.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac42_each_flip_writes_one_audit_row_and_a_no_op_writes_none() {
    request::<App, _, _>(|request, ctx| async move {
        let (admin, session) = admin_with(
            &request,
            &ctx,
            "lb-fs-c@example.test",
            &["contributions.configure"],
        )
        .await;
        let token = proof(&request, &session).await;

        // The value is already on: nothing is written and the proof is not consumed.
        let response = patch(
            &request,
            &session,
            &json!({ "switch": LEADERBOARD, "enabled": true }),
            Some(&token),
        )
        .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        assert_eq!(audit_count(&ctx).await, 0);
        let response = patch(&request, &session, &json!({ "switch": INK, "enabled": true }), None).await;
        assert_eq!(response.status_code(), 200);
        assert_eq!(audit_count(&ctx).await, 0);

        let response = patch(
            &request,
            &session,
            &json!({ "switch": LEADERBOARD, "enabled": false }),
            Some(&token),
        )
        .await;
        assert_eq!(response.status_code(), 200, "the proof of the no-op still works");
        assert_eq!(audit_count(&ctx).await, 1);

        let response = patch(&request, &session, &json!({ "switch": INK, "enabled": false }), None).await;
        assert_eq!(response.status_code(), 200);
        assert_eq!(audit_count(&ctx).await, 2);

        let rows = ctx
            .db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT actor_user_id, target_type, target_pid::text AS target, metadata
                   FROM admin_audit_logs WHERE action = 'policy.feature_switch_updated' ORDER BY id",
            ))
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        for (row, (switch, old, new)) in rows.iter().zip([(LEADERBOARD, true, false), (INK, true, false)]) {
            assert_eq!(row.try_get::<i64>("", "actor_user_id").unwrap(), admin.id);
            assert_eq!(row.try_get::<String>("", "target_type").unwrap(), "policy");
            assert_eq!(
                row.try_get::<String>("", "target").unwrap(),
                "00000000-0000-0000-0000-000000000004"
            );
            let metadata: Value = row.try_get("", "metadata").unwrap();
            assert_eq!(
                metadata,
                json!({ "switch": switch, "old_value": old, "new_value": new })
            );
        }
        let view = show(&request, &session).await;
        assert_eq!(view["recent_audits"].as_array().unwrap().len(), 2);
        assert_eq!(view["recent_audits"][0]["switch"], INK);
        assert_eq!(view["recent_audits"][0]["actor"]["name"], "Test User");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 48: missing rows and concurrent flips of different switches.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac48_missing_rows_read_as_initial_values_and_the_patch_reinserts_them() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let settings = AppSettings::get(&ctx).unwrap();
    assert!(settings.contributions.leaderboard_public_enabled && settings.theme.ink_theme_enabled);

    <App as Hooks>::truncate(&ctx).await.unwrap();
    assert_eq!(flag(&ctx, LEADERBOARD).await, None);
    assert_eq!(flag(&ctx, INK).await, None);

    // The refresh reads a truncated table as the initial values, never as off.
    let reader = FeatureSwitches::load(&ctx.db, &settings, Duration::from_millis(50))
        .await
        .unwrap();
    <App as Hooks>::truncate(&ctx).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        reader
            .is_enabled_in(&ctx.db, FeatureSwitch::CommunityLeaderboard)
            .await
    );
    assert!(reader.is_enabled_in(&ctx.db, FeatureSwitch::InkTheme).await);

    // The PATCH inserts the missing row and flips it.
    let server = event_platform_server(&boot);
    let (_admin, session) = admin_with(&server, &ctx, "lb-fs-d@example.test", &[]).await;
    let view = show(&server, &session).await;
    assert_eq!(switch(&view, INK)["enabled"], true);
    assert_eq!(switch(&view, LEADERBOARD)["enabled"], true);
    let response = patch(
        &server,
        &session,
        &json!({ "switch": INK, "enabled": false }),
        None,
    )
    .await;
    assert_eq!(response.status_code(), 200, "{}", response.text());
    assert_eq!(flag(&ctx, INK).await, Some(false));
    assert_eq!(audit_count(&ctx).await, 1);
}

fn event_platform_server(boot: &loco_rs::boot::BootResult) -> TestServer {
    crate::support::app_server(boot)
}

#[tokio::test]
#[serial]
async fn ac48_concurrent_flips_of_different_switches_leave_the_snapshot_equal_to_the_rows() {
    request::<App, _, _>(|request, ctx| async move {
        let (_holder, session) = admin_with(
            &request,
            &ctx,
            "lb-fs-e@example.test",
            &["contributions.configure"],
        )
        .await;
        let live = switches(&ctx);
        for round in 0..12 {
            execute(
                &ctx,
                "UPDATE system_feature_flags SET enabled = TRUE WHERE key = ANY($1)",
                vec![vec![LEADERBOARD.to_string(), INK.to_string()].into()],
            )
            .await;
            live.refresh_now(&ctx.db).await.unwrap();
            let token = proof(&request, &session).await;
            let barrier = Arc::new(Barrier::new(2));
            let (first, second) = (Arc::clone(&barrier), Arc::clone(&barrier));
            let (a, b) = tokio::join!(
                async {
                    first.wait().await;
                    patch(
                        &request,
                        &session,
                        &json!({ "switch": LEADERBOARD, "enabled": false }),
                        Some(&token),
                    )
                    .await
                },
                async {
                    second.wait().await;
                    patch(
                        &request,
                        &session,
                        &json!({ "switch": INK, "enabled": false }),
                        None,
                    )
                    .await
                }
            );
            assert_eq!(a.status_code(), 200, "round {round}: {}", a.text());
            assert_eq!(b.status_code(), 200, "round {round}: {}", b.text());
            let snapshot = live.snapshot();
            assert_eq!(
                (snapshot.community_leaderboard, snapshot.ink_theme),
                (false, false),
                "round {round}"
            );
            assert_eq!(flag(&ctx, LEADERBOARD).await, Some(false));
            assert_eq!(flag(&ctx, INK).await, Some(false));
        }
        assert_eq!(audit_count(&ctx).await, 24);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// R3-8: a failed post-commit read keeps the values, marks the snapshot stale and answers from
// the committed values.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn r3_8_a_failed_post_commit_read_answers_from_the_committed_values() {
    request::<App, _, _>(|request, ctx| async move {
        let (_admin, session) = admin_with(&request, &ctx, "lb-fs-f@example.test", &[]).await;
        let live = switches(&ctx);
        assert!(live.snapshot().ink_theme);

        live.inject_post_commit_read_failure();
        let response = patch(
            &request,
            &session,
            &json!({ "switch": INK, "enabled": false }),
            None,
        )
        .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let view = json_body(&response.text());
        assert_eq!(
            switch(&view, INK)["enabled"],
            false,
            "built from the committed values"
        );
        assert_eq!(switch(&view, INK)["updated_by"]["name"], "Test User");
        assert_eq!(flag(&ctx, INK).await, Some(false));
        assert_eq!(audit_count(&ctx).await, 1);

        // The snapshot kept its values and is stale, so the next read refreshes it.
        let snapshot = live.snapshot();
        assert!(snapshot.ink_theme, "the values are not replaced");
        assert!(snapshot.loaded_at.elapsed() > REFRESH_AFTER);
        let script = request.get("/theme-init.js").await;
        assert!(script.text().contains("var inkTheme = 'disabled';"));
        assert!(!live.snapshot().ink_theme);
        assert!(live.snapshot().loaded_at.elapsed() < REFRESH_AFTER);
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 44: a second instance applies a flip once its snapshot is older than `refresh_after`.
// ---------------------------------------------------------------------------------------------

#[tokio::test]
#[serial]
async fn ac44_a_second_instance_sees_a_flip_after_its_refresh_interval() {
    request::<App, _, _>(|request, ctx| async move {
        let settings = AppSettings::get(&ctx).unwrap();
        let (_admin, session) = admin_with(&request, &ctx, "lb-fs-g@example.test", &[]).await;
        let quick = FeatureSwitches::load(&ctx.db, &settings, Duration::from_millis(50))
            .await
            .unwrap();
        let slow = FeatureSwitches::load(&ctx.db, &settings, Duration::from_secs(3600))
            .await
            .unwrap();
        assert!(quick.is_enabled_in(&ctx.db, FeatureSwitch::InkTheme).await);

        let response = patch(
            &request,
            &session,
            &json!({ "switch": INK, "enabled": false }),
            None,
        )
        .await;
        assert_eq!(response.status_code(), 200);
        tokio::time::sleep(Duration::from_millis(100)).await;

        assert!(!quick.is_enabled_in(&ctx.db, FeatureSwitch::InkTheme).await);
        assert!(
            slow.is_enabled_in(&ctx.db, FeatureSwitch::InkTheme).await,
            "an instance within its interval keeps its snapshot"
        );
        assert!(
            !switches(&ctx).snapshot().ink_theme,
            "the committing process applied it at once"
        );
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// AC 43: boot.
// ---------------------------------------------------------------------------------------------

fn mismatch_lines(logs: &str) -> Vec<&str> {
    logs.lines()
        .filter(|l| l.contains("feature switch env value ignored"))
        .collect()
}

#[tokio::test]
#[serial]
async fn ac43_boot_inserts_missing_rows_from_the_config_values() {
    std::env::set_var("INK_THEME_ENABLED", "false");
    std::env::set_var("COMMUNITY_LEADERBOARD_ENABLED", "false");
    let boot = boot_test::<App>().await;
    std::env::remove_var("INK_THEME_ENABLED");
    std::env::remove_var("COMMUNITY_LEADERBOARD_ENABLED");
    let ctx = boot.unwrap().app_context;

    assert_eq!(flag(&ctx, INK).await, Some(false));
    assert_eq!(flag(&ctx, LEADERBOARD).await, Some(false));
    let snapshot = switches(&ctx).snapshot();
    assert!(!snapshot.ink_theme && !snapshot.community_leaderboard);

    // With the rows present, a differing config value changes nothing.
    let mut settings = (*AppSettings::get(&ctx).unwrap()).clone();
    settings.theme.ink_theme_enabled = true;
    settings.contributions.leaderboard_public_enabled = true;
    let reloaded = FeatureSwitches::load_at_boot(&ctx.db, &settings)
        .await
        .unwrap();
    assert!(!reloaded.snapshot().ink_theme && !reloaded.snapshot().community_leaderboard);
    assert_eq!(flag(&ctx, INK).await, Some(false));
}

#[tokio::test]
#[serial]
async fn ac43_the_env_mismatch_warning_comes_from_the_server_start_only() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();

    // Stored: ink on, leaderboard on. The env says ink off and leaderboard on.
    std::env::set_var("INK_THEME_ENABLED", "false");
    std::env::set_var("COMMUNITY_LEADERBOARD_ENABLED", "true");

    // The task path builds a context without routes: no warning.
    log_capture::start();
    let config = App::load_config(&Environment::Test).await.unwrap();
    let task_ctx = create_context::<App>(&Environment::Test, config).await;
    let task_logs = log_capture::stop();
    assert!(task_ctx.is_ok());
    assert!(mismatch_lines(&task_logs).is_empty(), "{task_logs}");

    // The server start (`after_routes`) logs exactly one line, for the differing switch.
    log_capture::start();
    let router = App::after_routes(Router::new(), &ctx).await;
    let server_logs = log_capture::stop();
    assert!(router.is_ok());
    let lines = mismatch_lines(&server_logs);
    assert_eq!(lines.len(), 1, "{server_logs}");
    assert!(
        lines[0].contains(INK) && lines[0].contains("INK_THEME_ENABLED"),
        "{}",
        lines[0]
    );

    // No variable set: nothing to compare.
    std::env::remove_var("INK_THEME_ENABLED");
    std::env::remove_var("COMMUNITY_LEADERBOARD_ENABLED");
    log_capture::start();
    let router = App::after_routes(Router::new(), &ctx).await;
    let quiet = log_capture::stop();
    assert!(router.is_ok());
    assert!(mismatch_lines(&quiet).is_empty(), "{quiet}");
}

#[tokio::test]
#[serial]
async fn ac43_two_concurrent_boots_insert_each_row_once() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let settings = AppSettings::get(&ctx).unwrap();
    execute(
        &ctx,
        "DELETE FROM system_feature_flags WHERE key = ANY($1)",
        vec![vec![LEADERBOARD.to_string(), INK.to_string()].into()],
    )
    .await;

    let (a, b) = tokio::join!(
        FeatureSwitches::load_at_boot(&ctx.db, &settings),
        FeatureSwitches::load_at_boot(&ctx.db, &settings)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(
        scalar_i64(
            &ctx,
            "SELECT COUNT(*)::bigint FROM system_feature_flags WHERE key = ANY($1)",
            vec![vec![LEADERBOARD.to_string(), INK.to_string()].into()]
        )
        .await,
        2
    );
    assert!(a.snapshot().ink_theme && b.snapshot().community_leaderboard);
    // The admin account in the boot context is untouched by the switch rows.
    let _ = create_admin(&ctx, "lb-fs-h@example.test").await;
}
