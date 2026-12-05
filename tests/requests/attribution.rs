//! Integration, precedence, deduplication, OAuth round-trip, analytics, CSV formula safety,
//! authorization, data-export, and hard-delete tests for Discovery / Referral Attribution (`P2-F05`).

use event_platform::{
    app::App,
    models::_entities::{
        admin_audit_logs, event_attributions, event_participations, event_tickets, referral_codes,
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::mock_oidc::{MockIdTokenClaimsSpec, MockOidcServer};
use crate::support::{
    all_set_cookies, create_admin, create_user, event_insert_sql, execute, extract_cookie_value,
    guest_post, insert_event, login, reload, row, TestRequestSessionExt, TestSession, TEST_ORIGIN,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn cache_control(resp: &axum_test::TestResponse) -> Option<String> {
    resp.maybe_header("cache-control")
        .and_then(|v| v.to_str().ok().map(str::to_owned))
}

async fn assign_event_staff(
    request: &axum_test::TestServer,
    admin_session: &TestSession,
    event_pid: &str,
    user_pid: Uuid,
    staff_role: &str,
) {
    let res = request
        .post(&format!("/api/v1/admin/events/{event_pid}/staff"))
        .with_session(admin_session)
        .json(&json!({ "user_id": user_pid, "staff_role": staff_role }))
        .await;
    assert!(
        matches!(res.status_code().as_u16(), 200 | 201),
        "assign staff {staff_role} failed: {} {}",
        res.status_code(),
        res.text()
    );
}

#[allow(clippy::too_many_arguments)]
async fn approve_and_optionally_check_in(
    request: &axum_test::TestServer,
    ctx: &loco_rs::app::AppContext,
    admin_session: &TestSession,
    user_id: i64,
    event_id: i64,
    event_pid: &str,
    reg_pid: &str,
    check_in: bool,
) {
    let approve = request
        .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
        .with_session(admin_session)
        .json(&json!({}))
        .await;
    assert_eq!(approve.status_code(), 200, "{}", approve.text());

    if check_in {
        let part = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event_id))
            .filter(event_participations::Column::UserId.eq(user_id))
            .filter(event_participations::Column::ParticipationType.eq("attendee"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let ticket = event_tickets::Entity::find()
            .filter(event_tickets::Column::ParticipationId.eq(part.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("issued ticket");
        let ci = request
            .post(&format!("/api/v1/admin/events/{event_pid}/check-ins"))
            .with_session(admin_session)
            .json(&json!({ "method": "manual", "ticket_id": ticket.ticket_code }))
            .await;
        assert_eq!(ci.status_code(), 201, "{}", ci.text());
    }
}

#[tokio::test]
#[serial]
async fn attribution_precedence_dedup_scope_funnel_and_csv_formula_safety() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "attr-admin@example.test").await;
        let admin_sess = login(&request, "attr-admin@example.test", TEST_PASSWORD).await;

        let series_resp = request
            .post("/api/v1/admin/series")
            .with_session(&admin_sess)
            .json(&json!({
                "slug": "cloud-architects-dn",
                "title": "Cloud Architects Da Nang",
                "description": "Quarterly architecture deep dives"
            }))
            .await;
        assert_eq!(series_resp.status_code(), 201, "{}", series_resp.text());
        let series_pid = json_body(&series_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        let series_id: i64 = ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM event_series WHERE pid = $1::uuid",
                [series_pid.clone().into()],
            ))
            .await
            .unwrap()
            .unwrap()
            .try_get("", "id")
            .unwrap();

        let ev_row = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!(
                    "{} RETURNING id, pid::text AS pid",
                    event_insert_sql(
                        admin.id,
                        &[
                            ("status", "'published'"),
                            ("published_at", "now()"),
                            ("series_id", &series_id.to_string()),
                            ("starts_at", "now() + interval '15 minutes'"),
                            ("ends_at", "now() + interval '3 hours'"),
                            ("capacity", "50"),
                        ],
                    )
                ),
            ))
            .await
            .unwrap()
            .unwrap();
        let ev_id: i64 = ev_row.try_get("", "id").unwrap();
        let ev_pid: String = ev_row.try_get("", "pid").unwrap();

        // Global code + inactive event code + event-scoped override matching global slug `aws-dn`.
        let create_global = request
            .post("/api/v1/admin/referral-codes")
            .with_session(&admin_sess)
            .json(&json!({
                "code": "aws-dn",
                "label": "Global AWS Da Nang",
                "partner_category": "community_partner"
            }))
            .await;
        assert_eq!(create_global.status_code(), 201, "{}", create_global.text());
        assert_eq!(cache_control(&create_global).as_deref(), Some("no-store"));

        let create_event_override = request
            .post("/api/v1/admin/referral-codes")
            .with_session(&admin_sess)
            .json(&json!({
                "code": "aws-dn",
                "label": "Meetup DUT Override",
                "partner_category": "university",
                "event_id": ev_pid
            }))
            .await;
        assert_eq!(
            create_event_override.status_code(),
            201,
            "{}",
            create_event_override.text()
        );
        let override_id_str = json_body(&create_event_override.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let create_club = request
            .post("/api/v1/admin/referral-codes")
            .with_session(&admin_sess)
            .json(&json!({
                "code": "dut-aws-club",
                "label": "DUT AWS Cloud Club",
                "partner_category": "ambassador",
                "event_id": ev_pid
            }))
            .await;
        assert_eq!(create_club.status_code(), 201, "{}", create_club.text());

        let create_inactive = request
            .post("/api/v1/admin/referral-codes")
            .with_session(&admin_sess)
            .json(&json!({
                "code": "paused-code",
                "label": "Paused Partner",
                "partner_category": "sponsor",
                "event_id": ev_pid,
                "is_active": false
            }))
            .await;
        assert_eq!(
            create_inactive.status_code(),
            201,
            "{}",
            create_inactive.text()
        );

        // Duplicate code conflict returns 409 referral_code_already_exists.
        let dup = request
            .post("/api/v1/admin/referral-codes")
            .with_session(&admin_sess)
            .json(&json!({
                "code": "dut-aws-club",
                "label": "Dup",
                "event_id": ev_pid
            }))
            .await;
        assert_eq!(dup.status_code(), 409, "{}", dup.text());
        assert_eq!(
            json_body(&dup.text())["error"],
            "referral_code_already_exists"
        );

        // Create 6 users to exercise all precedence tiers + dedup + 4/3/2 funnel math.
        let mut users_and_sessions = Vec::new();
        for idx in 1..=7 {
            let email = format!("attr-u{idx}@example.test");
            let u = create_user(&ctx, &email, TEST_PASSWORD, true).await;
            let s = login(&request, &email, TEST_PASSWORD).await;
            users_and_sessions.push((u, s));
        }

        // Users 1..=4 all use `dut-aws-club` (`u1` has UTM + self_reported + messy ref casing; `u4` cancels & re-applies with UTM).
        let r1 = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&users_and_sessions[0].1)
            .json(&json!({
                "reason": "Excited to learn architecture best practices.",
                "attribution": {
                    "ref_code": "  DUT-AWS-Club! ",
                    "utm_source": "Facebook",
                    "utm_medium": "Social",
                    "utm_campaign": "=CMD|' /C calc'!A0",
                    "utm_content": "hero",
                    "self_reported_source": "university_club"
                }
            }))
            .await;
        assert_eq!(r1.status_code(), 201, "{}", r1.text());
        let reg1_pid = json_body(&r1.text())["id"].as_str().unwrap().to_string();

        // Users 2, 3, 4 apply via `dut-aws-club` (yielding 4 applied -> 3 approved -> 2 checked in = 75.0% / 66.7%).
        let mut club_regs = vec![(users_and_sessions[0].0.id, reg1_pid)];
        for (u, s) in &users_and_sessions[1..4] {
            let resp = request
                .post(&format!("/api/v1/events/{ev_pid}/registrations"))
                .with_session(s)
                .json(&json!({
                    "reason": "Want to join hands-on demos.",
                    "attribution": { "ref_code": "dut-aws-club" }
                }))
                .await;
            assert_eq!(resp.status_code(), 201, "{}", resp.text());
            club_regs.push((
                u.id,
                json_body(&resp.text())["id"].as_str().unwrap().to_string(),
            ));
        }

        // User 4 cancels and re-applies with `utm_source=linkedin` -> original `dut-aws-club` attribution MUST stay intact!
        let cancel_u4 = request
            .post(&format!(
                "/api/v1/me/registrations/{}/cancel",
                club_regs[3].1
            ))
            .with_session(&users_and_sessions[3].1)
            .json(&json!({ "reason": "Schedule shift" }))
            .await;
        assert_eq!(cancel_u4.status_code(), 200, "{}", cancel_u4.text());

        let reapply_u4 = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&users_and_sessions[3].1)
            .json(&json!({
                "reason": "Back on schedule, joining!",
                "attribution": {
                    "utm_source": "linkedin",
                    "utm_campaign": "override_attempt",
                    "self_reported_source": "linkedin"
                }
            }))
            .await;
        assert_eq!(reapply_u4.status_code(), 201, "{}", reapply_u4.text());

        // Approve users 1, 2, 3 (leaving user 4 pending); check in users 1, 2.
        approve_and_optionally_check_in(
            &request,
            &ctx,
            &admin_sess,
            club_regs[0].0,
            ev_id,
            &ev_pid,
            &club_regs[0].1,
            true,
        )
        .await;
        approve_and_optionally_check_in(
            &request,
            &ctx,
            &admin_sess,
            club_regs[1].0,
            ev_id,
            &ev_pid,
            &club_regs[1].1,
            true,
        )
        .await;
        approve_and_optionally_check_in(
            &request,
            &ctx,
            &admin_sess,
            club_regs[2].0,
            ev_id,
            &ev_pid,
            &club_regs[2].1,
            false,
        )
        .await;

        // User 5 uses inactive ref code `paused-code` + valid UTM `=LinkedIn` -> falls through to `utm` sanitized cleanly.
        let r5 = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&users_and_sessions[4].1)
            .json(&json!({
                "reason": "Joining via LinkedIn campaign.",
                "attribution": {
                    "ref_code": "paused-code",
                    "utm_source": "linkedin",
                    "utm_campaign": "=SUM(1,2)",
                    "self_reported_source": "linkedin"
                }
            }))
            .await;
        assert_eq!(r5.status_code(), 201, "{}", r5.text());

        // User 6 submits only `self_reported_source = "friend_colleague"`.
        let r6 = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&users_and_sessions[5].1)
            .json(&json!({
                "reason": "Friend invited me along.",
                "attribution": {
                    "self_reported_source": "friend_colleague"
                }
            }))
            .await;
        assert_eq!(r6.status_code(), 201, "{}", r6.text());

        // User 7 submits `aws-dn` (tests event-scoped override over global) — wait let's also add user 8 for no-attribution legacy compat!
        let r7 = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&users_and_sessions[6].1)
            .json(&json!({
                "reason": "Found aws-dn referral link.",
                "attribution": { "ref_code": "aws-dn" }
            }))
            .await;
        assert_eq!(r7.status_code(), 201, "{}", r7.text());

        let u8 = create_user(&ctx, "attr-u8@example.test", TEST_PASSWORD, true).await;
        let s8 = login(&request, "attr-u8@example.test", TEST_PASSWORD).await;
        let r8 = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&s8)
            .json(&json!({ "reason": "Direct registration without attribution payload." }))
            .await;
        assert_eq!(r8.status_code(), 201, "{}", r8.text());

        // Verify stored event_attributions rows directly.
        let attr_u1 = event_attributions::Entity::find()
            .filter(event_attributions::Column::EventId.eq(ev_id))
            .filter(event_attributions::Column::UserId.eq(users_and_sessions[0].0.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("u1 attribution");
        assert_eq!(attr_u1.source_channel, "referral_code");
        assert_eq!(attr_u1.source_key, "dut-aws-club");
        assert_eq!(attr_u1.utm_source.as_deref(), Some("facebook"));
        assert_eq!(attr_u1.utm_campaign.as_deref(), Some("cmdccalca0"));
        assert_eq!(
            attr_u1.self_reported_source.as_deref(),
            Some("university_club")
        );

        let attr_u4 = event_attributions::Entity::find()
            .filter(event_attributions::Column::EventId.eq(ev_id))
            .filter(event_attributions::Column::UserId.eq(users_and_sessions[3].0.id))
            .all(&ctx.db)
            .await
            .unwrap();
        assert_eq!(
            attr_u4.len(),
            1,
            "single-touch dedup must prevent duplicates"
        );
        assert_eq!(attr_u4[0].source_channel, "referral_code");
        assert_eq!(attr_u4[0].source_key, "dut-aws-club");

        let attr_u5 = event_attributions::Entity::find()
            .filter(event_attributions::Column::EventId.eq(ev_id))
            .filter(event_attributions::Column::UserId.eq(users_and_sessions[4].0.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(attr_u5.source_channel, "utm");
        assert_eq!(attr_u5.source_key, "linkedin");
        assert_eq!(attr_u5.referral_code_id, None);
        assert_eq!(attr_u5.utm_campaign.as_deref(), Some("sum12"));

        let attr_u6 = event_attributions::Entity::find()
            .filter(event_attributions::Column::EventId.eq(ev_id))
            .filter(event_attributions::Column::UserId.eq(users_and_sessions[5].0.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(attr_u6.source_channel, "self_reported");
        assert_eq!(attr_u6.source_key, "friend_colleague");

        let override_row = referral_codes::Entity::find()
            .filter(referral_codes::Column::Pid.eq(Uuid::parse_str(&override_id_str).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let attr_u7 = event_attributions::Entity::find()
            .filter(event_attributions::Column::EventId.eq(ev_id))
            .filter(event_attributions::Column::UserId.eq(users_and_sessions[6].0.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(attr_u7.referral_code_id, Some(override_row.id));

        let attr_u8 = event_attributions::Entity::find()
            .filter(event_attributions::Column::EventId.eq(ev_id))
            .filter(event_attributions::Column::UserId.eq(u8.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(attr_u8.source_channel, "direct_organic");
        assert_eq!(attr_u8.source_key, "direct");

        // Verify event-level attribution endpoint + funnel math (`4 -> 3 -> 2`, 75.0%, 66.7%).
        let ev_attr_res = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/attribution"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(ev_attr_res.status_code(), 200, "{}", ev_attr_res.text());
        let ev_attr = json_body(&ev_attr_res.text());
        assert_eq!(ev_attr["total_attributed_applicants"], 8);
        let club_source = ev_attr["top_sources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["source_key"] == "dut-aws-club")
            .expect("dut-aws-club source row");
        assert_eq!(club_source["applied_count"], 4);
        assert_eq!(club_source["confirmed_count"], 3);
        assert_eq!(club_source["checked_in_count"], 2);
        assert_eq!(club_source["confirm_rate_pct"], 75.0);
        assert_eq!(club_source["show_up_rate_pct"], 66.7);

        // Verify community analytics overview + CSV formula safety.
        let overview_res = request
            .get(&format!(
                "/api/v1/admin/analytics/overview?months=12&series_id={series_pid}"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(overview_res.status_code(), 200, "{}", overview_res.text());
        let overview = json_body(&overview_res.text());
        assert_eq!(
            overview["attribution_summary"]["total_attributed_applicants"],
            8
        );

        let csv_res = request
            .get(&format!(
                "/api/v1/admin/analytics/overview.csv?months=12&series_id={series_pid}"
            ))
            .with_session(&admin_sess)
            .await;
        assert_eq!(csv_res.status_code(), 200);
        let csv_text = csv_res.text();
        assert!(csv_text.contains("attribution_channel,referral_code,5,"));
        assert!(csv_text.contains("attribution_source,dut-aws-club,4,3,2,referral_code"));
        assert!(csv_text.contains("attribution_campaign,facebook:cmdccalca0,1,1,1,"));
        assert!(!csv_text.contains("=CMD"));
        assert!(!csv_text.contains("=SUM"));

        // Verify personal data export contains only caller's own attribution rows.
        let export_res = request
            .post("/api/v1/me/data-export")
            .with_session(&users_and_sessions[0].1)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export_res.status_code(), 200, "{}", export_res.text());
        let export = json_body(&export_res.text());
        let own_attrs = export["attributions"].as_array().unwrap();
        assert_eq!(own_attrs.len(), 1);
        assert_eq!(own_attrs[0]["source_channel"], "referral_code");
        assert_eq!(own_attrs[0]["source_key"], "dut-aws-club");

        // Verify f_hard_delete_event cleans up event_attributions and event-scoped referral_codes while preserving global codes.
        ctx.db
            .execute_unprepared(&format!(
                "SELECT * FROM public.f_hard_delete_event({ev_id})"
            ))
            .await
            .expect("hard delete event");
        assert_eq!(
            event_attributions::Entity::find()
                .filter(event_attributions::Column::EventId.eq(ev_id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            referral_codes::Entity::find()
                .filter(referral_codes::Column::EventId.eq(ev_id))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            referral_codes::Entity::find()
                .filter(referral_codes::Column::EventId.is_null())
                .filter(referral_codes::Column::Code.eq("aws-dn"))
                .all(&ctx.db)
                .await
                .unwrap()
                .len(),
            1
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn attribution_rbac_audit_and_oauth_redirect_roundtrip() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "attr-rbac-admin@example.test").await;
        let admin_sess = login(&request, "attr-rbac-admin@example.test", TEST_PASSWORD).await;

        let co_org = create_user(&ctx, "attr-coorg@example.test", TEST_PASSWORD, true).await;
        let co_org_sess = login(&request, "attr-coorg@example.test", TEST_PASSWORD).await;
        let scanner = create_user(&ctx, "attr-scanner@example.test", TEST_PASSWORD, true).await;
        let scanner_sess = login(&request, "attr-scanner@example.test", TEST_PASSWORD).await;
        let member = create_user(&ctx, "attr-member@example.test", TEST_PASSWORD, true).await;
        let member_sess = login(&request, "attr-member@example.test", TEST_PASSWORD).await;
        let _ = member;

        let ev1_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev1 = row(&ctx, &ev1_pid).await;
        let ev2_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let ev2 = row(&ctx, &ev2_pid).await;
        assign_event_staff(&request, &admin_sess, &ev1.pid.to_string(), co_org.pid, "co_organizer").await;
        assign_event_staff(&request, &admin_sess, &ev1.pid.to_string(), scanner.pid, "check_in_staff").await;

        let global_res = request
            .post("/api/v1/admin/referral-codes")
            .with_session(&admin_sess)
            .json(&json!({ "code": "global-meetup", "label": "Global Partner" }))
            .await;
        assert_eq!(global_res.status_code(), 201);
        let global_pid = json_body(&global_res.text())["id"].as_str().unwrap().to_string();

        // Co-organizer denied creating global code or accessing unassigned event or omitting event_id on list.
        assert_eq!(
            request
                .post("/api/v1/admin/referral-codes")
                .with_session(&co_org_sess)
                .json(&json!({ "code": "coorg-global", "label": "No Global" }))
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get("/api/v1/admin/referral-codes")
                .with_session(&co_org_sess)
                .await
                .status_code(),
            400
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/referral-codes?event_id={}", ev2.pid))
                .with_session(&co_org_sess)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .patch(&format!("/api/v1/admin/referral-codes/{global_pid}"))
                .with_session(&co_org_sess)
                .json(&json!({ "is_active": false }))
                .await
                .status_code(),
            403
        );

        // Co-organizer creates & deactivates event-scoped code for assigned ev1.
        let ev1_code = request
            .post("/api/v1/admin/referral-codes")
            .with_session(&co_org_sess)
            .json(&json!({
                "code": "ev1-uni",
                "label": "EV1 University Club",
                "partner_category": "university",
                "event_id": ev1.pid
            }))
            .await;
        assert_eq!(ev1_code.status_code(), 201, "{}", ev1_code.text());
        let ev1_code_pid = json_body(&ev1_code.text())["id"].as_str().unwrap().to_string();

        let listed = request
            .get(&format!("/api/v1/admin/referral-codes?event_id={}", ev1.pid))
            .with_session(&co_org_sess)
            .await;
        assert_eq!(listed.status_code(), 200, "{}", listed.text());
        let listed_codes = json_body(&listed.text())["codes"].as_array().unwrap().clone();
        assert!(listed_codes.iter().any(|c| c["code"] == "ev1-uni"));
        assert!(listed_codes.iter().any(|c| c["code"] == "global-meetup"));

        let deactivated = request
            .patch(&format!("/api/v1/admin/referral-codes/{ev1_code_pid}"))
            .with_session(&co_org_sess)
            .json(&json!({ "is_active": false }))
            .await;
        assert_eq!(deactivated.status_code(), 200, "{}", deactivated.text());
        assert_eq!(json_body(&deactivated.text())["is_active"], false);

        // Audit logs captured both creation and deactivation.
        let audits = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::TargetType.eq("referral_code"))
            .filter(admin_audit_logs::Column::TargetPid.eq(Uuid::parse_str(&ev1_code_pid).unwrap()))
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(audits.iter().any(|a| a.action == "referral_code.created"));
        assert!(audits.iter().any(|a| a.action == "referral_code.deactivated"));

        // check_in_staff and member denied across attribution admin surface; unknown code PATCH returns 404.
        for s in [&scanner_sess, &member_sess] {
            assert_eq!(
                request
                    .get(&format!("/api/v1/admin/events/{}/attribution", ev1.pid))
                    .with_session(s)
                    .await
                    .status_code(),
                403
            );
            assert_eq!(
                request
                    .get(&format!("/api/v1/admin/referral-codes?event_id={}", ev1.pid))
                    .with_session(s)
                    .await
                    .status_code(),
                403
            );
        }
        let missing_patch = request
            .patch(&format!("/api/v1/admin/referral-codes/{}", Uuid::new_v4()))
            .with_session(&admin_sess)
            .json(&json!({ "is_active": false }))
            .await;
        assert_eq!(missing_patch.status_code(), 404);
        assert_eq!(json_body(&missing_patch.text())["error"], "referral_code_not_found");

        // Google OAuth redirect_after preserves ?ref & ?utm_source across full OIDC callback.
        let oidc = MockOidcServer::start("attr-oidc-client", "attr-oidc-secret").await;
        let mut custom = (*event_platform::settings::AppSettings::get(&ctx).unwrap()).clone();
        custom.google_oauth.enabled = true;
        custom.google_oauth.allow_insecure_http_endpoints = true;
        custom.google_oauth.client_id = event_platform::settings::Secret::new("attr-oidc-client");
        custom.google_oauth.client_secret = event_platform::settings::Secret::new("attr-oidc-secret");
        custom.google_oauth.redirect_uri = format!("{TEST_ORIGIN}/api/v1/auth/oauth/google/callback");
        custom.google_oauth.issuer_url = oidc.issuer().to_string();
        custom.google_oauth.discovery_url = oidc.discovery_url();
        ctx.shared_store.insert(std::sync::Arc::new(custom));

        let redirect_target = format!("/events/{}?ref=global-meetup&utm_source=google_ads", ev1.pid);
        let start = guest_post(
            &request,
            "/api/v1/auth/oauth/google/start",
            &json!({ "intent": "register", "redirect_after": redirect_target }),
        )
        .await;
        assert_eq!(start.status_code(), 200, "{}", start.text());
        let bind_cookie = extract_cookie_value(&all_set_cookies(&start), "eh_oauth_bind").unwrap();
        let auth_url = reqwest::Url::parse(json_body(&start.text())["authorize_url"].as_str().unwrap()).unwrap();
        let state = auth_url.query_pairs().find(|(k, _)| k == "state").unwrap().1.into_owned();
        let nonce = auth_url.query_pairs().find(|(k, _)| k == "nonce").unwrap().1.into_owned();
        let challenge = auth_url.query_pairs().find(|(k, _)| k == "code_challenge").unwrap().1.into_owned();
        let redirect_uri = auth_url.query_pairs().find(|(k, _)| k == "redirect_uri").unwrap().1.into_owned();

        let code = oidc.issue_code(
            Some(&challenge),
            Some(&redirect_uri),
            MockIdTokenClaimsSpec {
                sub: "sub-attr-oauth".to_string(),
                email: Some("attr-oauth@gmail.com".to_string()),
                name: Some("OAuth User".to_string()),
                nonce: Some(nonce),
                ..Default::default()
            },
        );
        let cb = request
            .get("/api/v1/auth/oauth/google/callback")
            .add_query_param("code", code)
            .add_query_param("state", state)
            .add_header("cookie", format!("eh_oauth_bind={bind_cookie}"))
            .await;
        assert_eq!(cb.status_code(), 303);
        let loc = cb.maybe_header("location").unwrap().to_str().unwrap().to_string();
        assert!(loc.ends_with(&redirect_target), "OIDC redirect lost attribution query: {loc}");

        // Complete profile for new Google user and submit registration carrying the preserved referral attribution.
        let oauth_user = crate::support::by_email(&ctx, "attr-oauth@gmail.com").await;
        execute(
            &ctx,
            "UPDATE users SET occupation_status = 'working', cloud_experience_band = '1_3', job_title = 'Cloud Engineer', linkedin_url = 'https://www.linkedin.com/in/attr-oauth', facebook_url = 'https://www.facebook.com/attr.oauth' WHERE id = $1",
            vec![oauth_user.id.into()],
        )
        .await;
        let oauth_sess = crate::support::create_session_for_user(&ctx, &reload(&ctx, oauth_user.id).await).await;
        let reg = request
            .post(&format!("/api/v1/events/{}/registrations", ev1.pid))
            .with_session(&oauth_sess)
            .json(&json!({
                "reason": "Registered after Google sign-in.",
                "attribution": {
                    "ref_code": "global-meetup",
                    "utm_source": "google_ads"
                }
            }))
            .await;
        assert_eq!(reg.status_code(), 201, "{}", reg.text());
        let saved = event_attributions::Entity::find()
            .filter(event_attributions::Column::EventId.eq(ev1.id))
            .filter(event_attributions::Column::UserId.eq(oauth_user.id))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.source_channel, "referral_code");
        assert_eq!(saved.source_key, "global-meetup");
    })
    .await;
}
