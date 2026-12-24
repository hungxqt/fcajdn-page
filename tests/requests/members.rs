//! Integration tests for Community Membership Profile (`P4-F01`):
//!
//! 1. Opt-in defaults, owner-only `GET/PATCH /api/v1/me/member-profile`, validation bounds,
//!    strict anti-enumeration (`404` + `no-store` + `Vary: Cookie`) across guests, peers, admins,
//!    suspended accounts, and deactivated accounts (`public_profile_enabled` reset to `false`).
//! 2. Zero-PII privacy assertions (never email, pending_email, facebook_url, school_name, recaps,
//!    notes_to_admin, briefing_note, or second-level check-in timestamps), granular section
//!    toggles returning `null` sections and `null` counters + `404` on `/activity`.
//! 3. Full cross-domain aggregation: completed attendance, primary + accepted co-speaker talks,
//!    verified certificates, badges, completed volunteer assignments, activity pagination,
//!    `/speakers/:id` `public_member_profile_url` link, and GDPR data export `member_profile`.
//! 4. Dedicated IP rate limit (`PublicMemberProfileIp`).

use std::sync::Arc;

use axum::http::header;
use event_platform::{
    app::App,
    models::{_entities::event_participations, events::EventStatus, member_leaderboard_settings},
    services::{
        feature_switches::{FeatureSwitch, FeatureSwitches},
        realtime::{hub::ReplayResult, RealtimeFeatureConfig, RealtimeHub},
    },
    settings::{AppSettings, BucketRule, HttpRateLimitSettings},
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    services::contributions_ranking::{at, award, list},
    support::{
        create_admin, create_user, execute, insert_event, login, reload, row as event_row,
        TestRequestSessionExt, TEST_PASSWORD,
    },
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn overwrite_rate_limits(ctx: &AppContext, mutate: impl FnOnce(&mut HttpRateLimitSettings)) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    mutate(&mut custom.http_rate_limit);
    ctx.shared_store.insert(Arc::new(custom));
}

fn assert_no_store_vary_cookie(res: &axum_test::TestResponse) {
    assert_eq!(
        res.headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store"),
        "expected Cache-Control: no-store"
    );
    let vary = res
        .headers()
        .get(header::VARY)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(
        vary.to_ascii_lowercase().contains("cookie"),
        "expected Vary: Cookie, got `{vary}`"
    );
}

fn assert_no_member_pii(value: &Value, raw_text: &str) {
    for forbidden in [
        "email",
        "pending_email",
        "facebook_url",
        "school_name",
        "api_key",
        "checked_in_at",
        "notes_to_admin",
        "briefing_note",
        "application_note",
    ] {
        assert!(
            !raw_text.contains(forbidden),
            "forbidden field `{forbidden}` leaked in public member payload: {raw_text}"
        );
    }

    fn walk(v: &Value) {
        match v {
            Value::Object(map) => {
                for val in map.values() {
                    walk(val);
                }
            }
            Value::Array(items) => items.iter().for_each(walk),
            Value::String(s) => assert!(!s.contains('@'), "email string leaked in payload: {s}"),
            _ => {}
        }
    }
    walk(value);
}

#[tokio::test]
#[serial]
async fn member_profile_opt_in_privacy_toggles_anti_enumeration_and_deactivation() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "mp-admin@example.test").await;
        let alice = create_user(&ctx, "mp-alice@example.test", TEST_PASSWORD, true).await;
        let bob = create_user(&ctx, "mp-bob@example.test", TEST_PASSWORD, true).await;

        execute(
            &ctx,
            "UPDATE users SET name = 'Alice Cloud', headline = 'Principal Architect', \
             default_speaker_bio = 'Legacy speaker bio.', school_name = 'Secret High', \
             github_url = 'https://github.com/alice-cloud', \
             technical_interests = ARRAY['aws-lambda', 'containers'] \
             WHERE id = $1",
            vec![alice.id.into()],
        )
        .await;
        execute(
            &ctx,
            "INSERT INTO speaker_profiles (user_id, headline, bio, expertise, links) \
             VALUES ($1, 'SP Headline', 'SP Bio', ARRAY['Cloud Security', 'AWS CDK'], '{}'::jsonb)",
            vec![alice.id.into()],
        )
        .await;

        let alice = reload(&ctx, alice.id).await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let alice_tok = login(&request, &alice.email, TEST_PASSWORD).await;
        let bob_tok = login(&request, &bob.email, TEST_PASSWORD).await;

        // 1. Owner settings default to strictly private (`public_profile_enabled = false`) with legacy suggestion.
        let me_settings = request
            .get("/api/v1/me/member-profile")
            .with_session(&alice_tok)
            .await;
        assert_eq!(me_settings.status_code(), 200, "{}", me_settings.text());
        assert_no_store_vary_cookie(&me_settings);
        let settings_json = json_body(&me_settings.text());
        assert_eq!(settings_json["public_profile_enabled"], false);
        assert_eq!(
            settings_json["public_url"],
            format!("/members/{}", alice.pid)
        );
        assert_eq!(
            settings_json["legacy_import_suggestion"]["bio"],
            "Legacy speaker bio."
        );
        assert_eq!(
            settings_json["legacy_import_suggestion"]["expertise"],
            json!(["cloud-security", "aws-cdk"])
        );
        assert_eq!(
            settings_json["legacy_import_suggestion"]["technical_interests"],
            json!(["aws-lambda", "containers"])
        );

        // 2. Anti-enumeration while private: guest, bob, AND admin all receive 404 + no-store + Vary: Cookie.
        let random_id = Uuid::new_v4();
        let fake_avatar = Uuid::new_v4();
        for path in [
            format!("/api/v1/members/{}", alice.pid),
            format!("/api/v1/members/{}/activity?tab=attendance", alice.pid),
            format!("/api/v1/members/{}/avatar/{fake_avatar}", alice.pid),
            format!("/api/v1/members/{random_id}"),
            "/api/v1/members/not-a-uuid".to_string(),
        ] {
            let guest_res = request.get(&path).await;
            assert_eq!(guest_res.status_code(), 404, "guest {path}");
            assert_no_store_vary_cookie(&guest_res);
            assert_eq!(json_body(&guest_res.text())["error"], "not_found");

            let bob_res = request.get(&path).with_session(&bob_tok).await;
            assert_eq!(bob_res.status_code(), 404, "bob {path}");
            assert_no_store_vary_cookie(&bob_res);

            let admin_res = request.get(&path).with_session(&admin_tok).await;
            assert_eq!(admin_res.status_code(), 404, "admin {path}");
            assert_no_store_vary_cookie(&admin_res);
        }

        // 3. Owner preview works even while `public_profile_enabled = false`.
        let owner_preview = request
            .get(&format!("/api/v1/members/{}", alice.pid))
            .with_session(&alice_tok)
            .await;
        assert_eq!(owner_preview.status_code(), 200, "{}", owner_preview.text());
        assert_no_store_vary_cookie(&owner_preview);
        let preview_json = json_body(&owner_preview.text());
        assert_eq!(preview_json["is_owner"], true);
        assert_eq!(preview_json["is_owner_preview"], true);
        assert_eq!(preview_json["public_profile_enabled"], false);

        // 4. Validation bounds & `deny_unknown_fields` on `PATCH /api/v1/me/member-profile`.
        let unknown_res = request
            .patch("/api/v1/me/member-profile")
            .with_session(&alice_tok)
            .json(&json!({ "unexpected": true }))
            .await;
        assert_eq!(unknown_res.status_code(), 400);

        let too_long_bio = request
            .patch("/api/v1/me/member-profile")
            .with_session(&alice_tok)
            .json(&json!({ "member_bio": "b".repeat(1001) }))
            .await;
        assert_eq!(too_long_bio.status_code(), 400);

        let too_many_interests = request
            .patch("/api/v1/me/member-profile")
            .with_session(&alice_tok)
            .json(&json!({
                "interest_tags": ["t1","t2","t3","t4","t5","t6","t7","t8","t9","t10","t11"]
            }))
            .await;
        assert_eq!(too_many_interests.status_code(), 400);

        let too_many_expertise = request
            .patch("/api/v1/me/member-profile")
            .with_session(&alice_tok)
            .json(&json!({
                "expertise_tags": ["e1","e2","e3","e4","e5","e6","e7","e8","e9"]
            }))
            .await;
        assert_eq!(too_many_expertise.status_code(), 400);

        // 5. Publish profile with custom bio, 10 interests, 8 expertise tags, and partial visibility toggles.
        let patch_ok = request
            .patch("/api/v1/me/member-profile")
            .with_session(&alice_tok)
            .json(&json!({
                "public_profile_enabled": true,
                "member_bio": "Building resilient cloud tooling in Da Nang.",
                "interest_tags": ["aws-lambda","containers","rust","iam","serverless","s3","cdk","devops","finops","observability"],
                "expertise_tags": ["rust","aws-cdk","iam","ecs","terraform","security","cicd","postgres"],
                "visibility": {
                    "show_professional_info": false,
                    "show_links": true,
                    "show_attendance_history": false,
                    "show_volunteering": true
                }
            }))
            .await;
        assert_eq!(patch_ok.status_code(), 200, "{}", patch_ok.text());
        assert_no_store_vary_cookie(&patch_ok);

        // 6. Visitor sees public profile with hidden sections/counters cleanly `null` and ZERO PII.
        let public_res = request
            .get(&format!("/api/v1/members/{}", alice.pid))
            .await;
        assert_eq!(public_res.status_code(), 200, "{}", public_res.text());
        assert_no_store_vary_cookie(&public_res);
        let pub_raw = public_res.text();
        let pub_json = json_body(&pub_raw);
        assert_no_member_pii(&pub_json, &pub_raw);
        assert_eq!(pub_json["is_owner"], false);
        assert_eq!(pub_json["is_owner_preview"], false);
        assert_eq!(pub_json["public_profile_enabled"], true);
        assert_eq!(
            pub_json["member_bio"],
            "Building resilient cloud tooling in Da Nang."
        );
        assert_eq!(pub_json["interest_tags"].as_array().unwrap().len(), 10);
        assert_eq!(pub_json["expertise_tags"].as_array().unwrap().len(), 8);
        assert_eq!(pub_json["professional_info"], Value::Null);
        assert_eq!(
            pub_json["links"]["github_url"],
            "https://github.com/alice-cloud"
        );
        assert_eq!(pub_json["summary"]["events_attended_count"], Value::Null);
        assert_eq!(pub_json["sections"]["attendance_history"], Value::Null);
        assert_eq!(pub_json["summary"]["volunteers_completed_count"], 0);

        // Hidden activity section returns 404 + no-store.
        let hidden_tab = request
            .get(&format!("/api/v1/members/{}/activity?tab=attendance", alice.pid))
            .await;
        assert_eq!(hidden_tab.status_code(), 404);
        assert_no_store_vary_cookie(&hidden_tab);

        // 7. Suspending target immediately hides public profile (`404`).
        let susp = request
            .post(&format!("/api/v1/admin/users/{}/suspend", alice.pid))
            .with_session(&admin_tok)
            .json(&json!({ "reason": "Moderation hold." }))
            .await;
        assert_eq!(susp.status_code(), 200, "{}", susp.text());
        let after_susp = request
            .get(&format!("/api/v1/members/{}", alice.pid))
            .await;
        assert_eq!(after_susp.status_code(), 404);
        assert_no_store_vary_cookie(&after_susp);

        // Reactivate -> visible again, then self-deactivate -> resets `public_profile_enabled = false` + 404.
        let reactivate = request
            .post(&format!("/api/v1/admin/users/{}/reactivate", alice.pid))
            .with_session(&admin_tok)
            .json(&json!({}))
            .await;
        assert_eq!(reactivate.status_code(), 200, "{}", reactivate.text());

        let alice_tok2 = login(&request, &alice.email, TEST_PASSWORD).await;
        let deact = request
            .post("/api/v1/me/deactivate")
            .with_session(&alice_tok2)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(deact.status_code(), 200, "{}", deact.text());

        let alice_after = reload(&ctx, alice.id).await;
        assert!(!alice_after.public_profile_enabled);
        let after_deact = request
            .get(&format!("/api/v1/members/{}", alice.pid))
            .await;
        assert_eq!(after_deact.status_code(), 404);
        assert_no_store_vary_cookie(&after_deact);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn member_profile_aggregates_domains_paginates_links_speaker_portfolio_and_exports() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "mp-agg-admin@example.test").await;
        let member = create_user(&ctx, "mp-agg-member@example.test", TEST_PASSWORD, true).await;
        let other_speaker = create_user(&ctx, "mp-agg-spk@example.test", TEST_PASSWORD, true).await;

        execute(
            &ctx,
            "UPDATE users SET name = 'Minh Builder', headline = 'Serverless Lead' WHERE id = $1",
            vec![member.id.into()],
        )
        .await;
        let member = reload(&ctx, member.id).await;

        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;
        let member_tok = login(&request, &member.email, TEST_PASSWORD).await;
        let other_tok = login(&request, &other_speaker.email, TEST_PASSWORD).await;

        // Publish 2 events (`+1 day`) so applications/registrations succeed, then shift to live/completed.
        let ev_comp1 = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'AWS Community Day 1'"),
                ("starts_at", "now() + interval '1 day'"),
                ("ends_at", "now() + interval '1 day 2 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ev_comp2 = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Serverless Deep Dive'"),
                ("starts_at", "now() + interval '1 day'"),
                ("ends_at", "now() + interval '1 day 2 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ev_pub = insert_event(
            &ctx,
            admin.id,
            EventStatus::Published.as_str(),
            &[
                ("title", "'Kubernetes Workshop'"),
                ("starts_at", "now() + interval '3 days'"),
                ("ends_at", "now() + interval '3 days 2 hours'"),
                ("capacity", "50"),
            ],
        )
        .await;
        let ev_draft = insert_event(&ctx, admin.id, EventStatus::Draft.as_str(), &[]).await;

        // 1. Member attends + checks in + completes volunteer shift on `ev_comp1`.
        let reg_res = request
            .post(&format!("/api/v1/events/{ev_comp1}/registrations"))
            .with_session(&member_tok)
            .json(&json!({ "reason": "Attending cloud day." }))
            .await;
        assert_eq!(reg_res.status_code(), 201, "{}", reg_res.text());
        let reg_pid = json_body(&reg_res.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_pid}/approve"))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        let tkt_id = request
            .get(&format!("/api/v1/me/participations/{reg_pid}/ticket"))
            .with_session(&member_tok)
            .await;
        let ticket_code = json_body(&tkt_id.text())["ticket_id"]
            .as_str()
            .unwrap()
            .to_string();

        let role_res = request
            .post(&format!("/api/v1/admin/events/{ev_comp1}/volunteer-roles"))
            .with_session(&admin_tok)
            .json(&json!({
                "title": "Registration Desk",
                "description": "Welcome attendees",
                "capacity": 3,
                "display_order": 1
            }))
            .await;
        assert_eq!(role_res.status_code(), 201, "{}", role_res.text());
        let role_id = json_body(&role_res.text())["id"].as_str().unwrap().to_string();
        let vol_app = request
            .post(&format!("/api/v1/events/{ev_comp1}/volunteer-applications"))
            .with_session(&member_tok)
            .json(&json!({
                "role_id": role_id,
                "motivation": "PRIVATE_MOTIVATION_NOTE"
            }))
            .await;
        assert_eq!(vol_app.status_code(), 201, "{}", vol_app.text());
        let vol_assign_id = json_body(&vol_app.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{ev_comp1}/volunteer-assignments/{vol_assign_id}/review"
                ))
                .with_session(&admin_tok)
                .json(&json!({
                    "decision": "approve",
                    "briefing_note": "PRIVATE_BRIEFING_SECRET"
                }))
                .await
                .status_code(),
            200
        );

        // Shift `ev_comp1` to ongoing so check-in and volunteer completion succeed.
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '30 minutes', ends_at = now() + interval '2 hours' WHERE pid = $1::uuid",
            vec![ev_comp1.clone().into()],
        )
        .await;
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_comp1}/check-ins"))
                .with_session(&admin_tok)
                .json(&json!({ "method": "manual", "ticket_id": ticket_code }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{ev_comp1}/volunteer-assignments/{vol_assign_id}/complete"
                ))
                .with_session(&admin_tok)
                .json(&json!({ "outcome": "completed" }))
                .await
                .status_code(),
            200
        );

        // 2. Member submits & is approved as primary speaker on `ev_comp2`.
        let sub_res = request
            .post(&format!("/api/v1/events/{ev_comp2}/speaker-submissions"))
            .with_session(&member_tok)
            .json(&json!({
                "topic_title": "EventBridge Patterns in Production",
                "notes_to_admin": "PRIVATE_ADMIN_NOTE",
                "tags": ["aws-eventbridge", "serverless"]
            }))
            .await;
        assert_eq!(sub_res.status_code(), 201, "{}", sub_res.text());
        let sub_pid = json_body(&sub_res.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/speaker-submissions/{sub_pid}/approve"))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // 3. Member is accepted co-speaker on `ev_pub` (primary = `other_speaker`).
        let co_sub = request
            .post(&format!("/api/v1/events/{ev_pub}/speaker-submissions"))
            .with_session(&other_tok)
            .json(&json!({
                "topic_title": "Multi-Cluster EKS Federation",
                "tags": ["kubernetes", "eks"]
            }))
            .await;
        assert_eq!(co_sub.status_code(), 201, "{}", co_sub.text());
        let co_sub_pid = json_body(&co_sub.text())["id"].as_str().unwrap().to_string();
        let invite_res = request
            .post(&format!(
                "/api/v1/me/speaker-submissions/{co_sub_pid}/co-speakers"
            ))
            .with_session(&other_tok)
            .json(&json!({ "email": member.email }))
            .await;
        assert_eq!(invite_res.status_code(), 201, "{}", invite_res.text());
        let inv_id = json_body(&invite_res.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/me/co-speaker-invitations/{inv_id}/accept"))
                .with_session(&member_tok)
                .json(&json!({ "speaker_bio": "Co-presenter" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{co_sub_pid}/approve"
                ))
                .with_session(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // Complete `ev_comp1` & `ev_comp2`, keep `ev_draft` draft, and mint certificates.
        for pid in [&ev_comp1, &ev_comp2] {
            execute(
                &ctx,
                "UPDATE events SET status = 'completed', completed_at = now(), \
                 starts_at = now() - interval '4 hours', ends_at = now() - interval '2 hours' \
                 WHERE pid = $1::uuid",
                vec![pid.clone().into()],
            )
            .await;
        }
        assert_eq!(
            request
                .post(&format!("/api/v1/me/participations/{reg_pid}/certificate"))
                .with_session(&member_tok)
                .await
                .status_code(),
            201
        );
        let ev2_row = event_row(&ctx, &ev_comp2).await;
        let spk_part_pid = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(ev2_row.id))
            .filter(event_participations::Column::UserId.eq(member.id))
            .filter(event_participations::Column::ParticipationType.eq("speaker"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .pid;
        assert_eq!(
            request
                .post(&format!("/api/v1/me/participations/{spk_part_pid}/certificate"))
                .with_session(&member_tok)
                .await
                .status_code(),
            201
        );

        // Draft event volunteer role should never appear.
        let draft_role = request
            .post(&format!("/api/v1/admin/events/{ev_draft}/volunteer-roles"))
            .with_session(&admin_tok)
            .json(&json!({
                "title": "Secret Draft Role",
                "description": "Draft only",
                "capacity": 1,
                "display_order": 1
            }))
            .await;
        assert_eq!(draft_role.status_code(), 201);

        // Before opting in: `/speakers/{pid}` returns `public_member_profile_url: null`.
        let spk_before = request
            .get(&format!("/api/v1/speakers/{}", member.pid))
            .await;
        assert_eq!(spk_before.status_code(), 200);
        assert_eq!(
            json_body(&spk_before.text())["public_member_profile_url"],
            Value::Null
        );

        // Opt in!
        assert_eq!(
            request
                .patch("/api/v1/me/member-profile")
                .with_session(&member_tok)
                .json(&json!({
                    "public_profile_enabled": true,
                    "member_bio": "AWS builder and speaker.",
                    "interest_tags": ["serverless"],
                    "expertise_tags": ["aws-lambda"]
                }))
                .await
                .status_code(),
            200
        );

        // Check full aggregated public profile.
        let pub_res = request
            .get(&format!("/api/v1/members/{}", member.pid))
            .await;
        assert_eq!(pub_res.status_code(), 200, "{}", pub_res.text());
        let pub_raw = pub_res.text();
        let pub_json = json_body(&pub_raw);
        assert_no_member_pii(&pub_json, &pub_raw);
        assert!(!pub_raw.contains("PRIVATE_MOTIVATION_NOTE"));
        assert!(!pub_raw.contains("PRIVATE_BRIEFING_SECRET"));
        assert!(!pub_raw.contains("PRIVATE_ADMIN_NOTE"));
        assert!(!pub_raw.contains("Secret Draft Role"));

        assert_eq!(pub_json["summary"]["events_attended_count"], 1);
        assert_eq!(pub_json["summary"]["talks_given_count"], 2);
        assert_eq!(pub_json["summary"]["volunteers_completed_count"], 1);
        assert_eq!(pub_json["summary"]["certificates_count"], 2);
        assert!(pub_json["summary"]["badges_earned_count"].as_u64().unwrap() >= 1);
        assert_eq!(
            pub_json["speaker_portfolio_url"],
            format!("/speakers/{}", member.pid)
        );
        assert_eq!(
            pub_json["sections"]["attendance_history"][0]["checked_in"],
            true
        );

        // Speaker portfolio now links back to `/members/{pid}`.
        let spk_after = request
            .get(&format!("/api/v1/speakers/{}", member.pid))
            .await;
        assert_eq!(spk_after.status_code(), 200);
        assert_eq!(
            json_body(&spk_after.text())["public_member_profile_url"],
            format!("/members/{}", member.pid)
        );

        // Activity pagination (`tab=speaking&page=1&page_size=1` -> `page=2`).
        let page1 = request
            .get(&format!(
                "/api/v1/members/{}/activity?tab=speaking&page=1&page_size=1",
                member.pid
            ))
            .await;
        assert_eq!(page1.status_code(), 200);
        let p1_json = json_body(&page1.text());
        assert_eq!(p1_json["tab"], "speaking");
        assert_eq!(p1_json["speaking"].as_array().unwrap().len(), 1);
        assert_eq!(p1_json["meta"]["total_items"], 2);
        assert_eq!(p1_json["meta"]["total_pages"], 2);

        let page2 = request
            .get(&format!(
                "/api/v1/members/{}/activity?tab=speaking&page=2&page_size=1",
                member.pid
            ))
            .await;
        assert_eq!(page2.status_code(), 200);
        let p2_json = json_body(&page2.text());
        assert_eq!(p2_json["speaking"].as_array().unwrap().len(), 1);
        assert_ne!(
            p1_json["speaking"][0]["submission_id"],
            p2_json["speaking"][0]["submission_id"]
        );

        // Bad `tab` -> 400 on visible member, 404 on unknown member.
        assert_eq!(
            request
                .get(&format!(
                    "/api/v1/members/{}/activity?tab=bogus",
                    member.pid
                ))
                .await
                .status_code(),
            400
        );
        assert_eq!(
            request
                .get(&format!("/api/v1/members/{}/activity?tab=bogus", Uuid::new_v4()))
                .await
                .status_code(),
            404
        );

        // GDPR personal data export includes `member_profile`.
        let export = request
            .post("/api/v1/me/data-export")
            .with_session(&member_tok)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(export.status_code(), 200, "{}", export.text());
        let exp_json = json_body(&export.text());
        assert_eq!(exp_json["member_profile"]["public_profile_enabled"], true);
        assert_eq!(
            exp_json["member_profile"]["member_bio"],
            "AWS builder and speaker."
        );
        assert_eq!(
            exp_json["member_profile"]["interest_tags"],
            json!(["serverless"])
        );
        assert_eq!(
            exp_json["member_profile"]["expertise_tags"],
            json!(["aws-lambda"])
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn member_profile_rate_limit_returns_429_with_retry_after_and_no_store() {
    request::<App, _, _>(|request, ctx| async move {
        overwrite_rate_limits(&ctx, |limits| {
            limits.public_member_profile_ip = BucketRule::new(2, 2);
        });

        let target = Uuid::new_v4();
        for _ in 0..2 {
            let res = request
                .get(&format!("/api/v1/members/{target}"))
                .add_header(
                    axum::http::HeaderName::from_static("x-forwarded-for"),
                    axum::http::HeaderValue::from_static("203.0.113.77"),
                )
                .await;
            assert_eq!(res.status_code(), 404);
        }

        let blocked = request
            .get(&format!("/api/v1/members/{target}"))
            .add_header(
                axum::http::HeaderName::from_static("x-forwarded-for"),
                axum::http::HeaderValue::from_static("203.0.113.77"),
            )
            .await;
        assert_eq!(blocked.status_code(), 429, "{}", blocked.text());
        assert_no_store_vary_cookie(&blocked);
        assert!(blocked.headers().contains_key(header::RETRY_AFTER));
        assert_eq!(json_body(&blocked.text())["error"], "rate_limited");
    })
    .await;
}

// ---------------------------------------------------------------------------------------------
// Community leaderboard opt-in (ADR-057, FEAT-006; design 3.9, 5.2; AC 37 backend, 51 backend)
// and public member avatar caching (AC 47).
// ---------------------------------------------------------------------------------------------

const BOARD: &str = "/api/v1/community/leaderboard";

async fn enable_community_realtime(ctx: &AppContext) {
    execute(
        ctx,
        "INSERT INTO system_feature_flags (key, enabled, description)
         VALUES ('realtime.enabled', TRUE, 'Realtime'), ('realtime.community', TRUE, 'Community')
         ON CONFLICT (key) DO UPDATE SET enabled = TRUE",
        vec![],
    )
    .await;
    ctx.shared_store
        .get::<Arc<RealtimeFeatureConfig>>()
        .expect("RealtimeFeatureConfig")
        .reload_from_db(&ctx.db)
        .await
        .expect("reload realtime config");
}

/// Board notices published since `version`.
fn board_notices_since(ctx: &AppContext, version: u64) -> usize {
    let hub = ctx
        .shared_store
        .get::<Arc<RealtimeHub>>()
        .expect("RealtimeHub");
    match hub.replay_since(version) {
        ReplayResult::Events(ev) => ev
            .iter()
            .filter(|n| n.wire.topic == "community:leaderboard")
            .count(),
        ReplayResult::ResyncRequired { .. } => panic!("replay buffer overflowed"),
    }
}

fn hub_version(ctx: &AppContext) -> u64 {
    let hub = ctx
        .shared_store
        .get::<Arc<RealtimeHub>>()
        .expect("RealtimeHub");
    match hub.replay_since(0) {
        ReplayResult::Events(ev) => ev.last().map_or(0, |n| n.wire.version),
        ReplayResult::ResyncRequired { latest_version } => latest_version,
    }
}

async fn stored_opt_in(ctx: &AppContext, user_id: i64) -> Option<bool> {
    member_leaderboard_settings::Model::find_by_user(&ctx.db, user_id)
        .await
        .unwrap()
        .map(|row| row.opted_in)
}

async fn board_member_ids(request: &TestServer) -> Vec<String> {
    let res = request.get(BOARD).await;
    assert_eq!(res.status_code(), 200, "{}", res.text());
    let body = json_body(&res.text());
    body["podium"]
        .as_array()
        .unwrap()
        .iter()
        .chain(body["items"].as_array().unwrap())
        .map(|e| e["member"]["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
#[serial]
async fn ac37_leaderboard_opt_in_needs_a_public_profile_and_survives_a_private_profile() {
    request::<App, _, _>(|request, ctx| async move {
        enable_community_realtime(&ctx).await;
        let alice = create_user(&ctx, "lb-optin-alice@example.test", TEST_PASSWORD, true).await;
        let session = login(&request, &alice.email, TEST_PASSWORD).await;
        award(&ctx, alice.id, 40, at(2026, 1, 5), None).await;
        let alice_id = alice.pid.to_string();

        let settings = request
            .get("/api/v1/me/member-profile")
            .with_session(&session)
            .await;
        let settings = json_body(&settings.text());
        assert_eq!(settings["leaderboard_opt_in"], false);
        assert_eq!(settings["leaderboard_available"], true);

        // `true` needs a public profile, already on or turned on in the same request.
        let refused = request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "leaderboard_opt_in": true }))
            .await;
        assert_eq!(refused.status_code(), 400, "{}", refused.text());
        let refused = json_body(&refused.text());
        assert_eq!(
            refused["errors"]["leaderboard_opt_in"][0]["code"],
            "public_profile_required"
        );
        assert_eq!(stored_opt_in(&ctx, alice.id).await, None);
        let refused_off = request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "public_profile_enabled": false, "leaderboard_opt_in": true }))
            .await;
        assert_eq!(refused_off.status_code(), 400);

        // Joining: public profile and opt-in in one request. The board notice fires (R3-6).
        let v0 = hub_version(&ctx);
        let joined = request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "public_profile_enabled": true, "leaderboard_opt_in": true }))
            .await;
        assert_eq!(joined.status_code(), 200, "{}", joined.text());
        let joined = json_body(&joined.text());
        assert_eq!(joined["leaderboard_opt_in"], true);
        assert_eq!(joined["public_profile_enabled"], true);
        assert_eq!(stored_opt_in(&ctx, alice.id).await, Some(true));
        assert!(board_notices_since(&ctx, v0) >= 1);
        assert_eq!(board_member_ids(&request).await, vec![alice_id.clone()]);

        // A private profile keeps the stored opt-in and leaves the board at once.
        let private = request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "public_profile_enabled": false }))
            .await;
        assert_eq!(private.status_code(), 200, "{}", private.text());
        assert_eq!(json_body(&private.text())["leaderboard_opt_in"], true);
        assert_eq!(stored_opt_in(&ctx, alice.id).await, Some(true));
        assert!(board_member_ids(&request).await.is_empty());
        let still_refused = request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "leaderboard_opt_in": true }))
            .await;
        assert_eq!(still_refused.status_code(), 400);
        let settings = request
            .get("/api/v1/me/member-profile")
            .with_session(&session)
            .await;
        assert_eq!(json_body(&settings.text())["leaderboard_opt_in"], true);

        // Turning the profile back on lists the member again without a new opt-in.
        let public = request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "public_profile_enabled": true }))
            .await;
        assert_eq!(public.status_code(), 200, "{}", public.text());
        assert_eq!(board_member_ids(&request).await, vec![alice_id.clone()]);

        // `false` is always accepted, also while the profile is private.
        request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "public_profile_enabled": false }))
            .await;
        let opted_out = request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "leaderboard_opt_in": false }))
            .await;
        assert_eq!(opted_out.status_code(), 200, "{}", opted_out.text());
        assert_eq!(json_body(&opted_out.text())["leaderboard_opt_in"], false);
        assert_eq!(stored_opt_in(&ctx, alice.id).await, Some(false));
        request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "public_profile_enabled": true }))
            .await;
        assert!(board_member_ids(&request).await.is_empty());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn ac51_the_opt_in_is_stored_while_the_leaderboard_switch_is_off() {
    request::<App, _, _>(|request, ctx| async move {
        execute(
            &ctx,
            "UPDATE system_feature_flags SET enabled = FALSE WHERE key = 'community_leaderboard_enabled'",
            vec![],
        )
        .await;
        let switches = ctx
            .shared_store
            .get::<Arc<FeatureSwitches>>()
            .expect("FeatureSwitches");
        switches.refresh_now(&ctx.db).await.unwrap();
        assert!(!switches.snapshot().value(FeatureSwitch::CommunityLeaderboard));

        let bob = create_user(&ctx, "lb-optin-off@example.test", TEST_PASSWORD, true).await;
        let session = login(&request, &bob.email, TEST_PASSWORD).await;
        let settings = request
            .get("/api/v1/me/member-profile")
            .with_session(&session)
            .await;
        let settings = json_body(&settings.text());
        assert_eq!(settings["leaderboard_available"], false);
        assert_eq!(settings["leaderboard_opt_in"], false);

        let saved = request
            .patch("/api/v1/me/member-profile")
            .with_session(&session)
            .json(&json!({ "public_profile_enabled": true, "leaderboard_opt_in": true }))
            .await;
        assert_eq!(saved.status_code(), 200, "{}", saved.text());
        let saved = json_body(&saved.text());
        assert_eq!(saved["leaderboard_opt_in"], true);
        assert_eq!(saved["leaderboard_available"], false);
        assert_eq!(stored_opt_in(&ctx, bob.id).await, Some(true));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn suspending_a_listed_member_publishes_the_board_notice() {
    request::<App, _, _>(|request, ctx| async move {
        enable_community_realtime(&ctx).await;
        let admin = create_admin(&ctx, "lb-suspend-admin@example.test").await;
        let admin_session = login(&request, &admin.email, TEST_PASSWORD).await;
        let unlisted = create_user(
            &ctx,
            "lb-suspend-unlisted@example.test",
            TEST_PASSWORD,
            true,
        )
        .await;
        let listed = create_user(&ctx, "lb-suspend-listed@example.test", TEST_PASSWORD, true).await;
        list(&ctx, listed.id).await;

        // Suspending a member who is not publicly visible publishes nothing.
        let v0 = hub_version(&ctx);
        let res = request
            .post(&format!("/api/v1/admin/users/{}/suspend", unlisted.pid))
            .with_session(&admin_session)
            .json(&json!({ "reason": "Moderation hold." }))
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        assert_eq!(board_notices_since(&ctx, v0), 0);

        let res = request
            .post(&format!("/api/v1/admin/users/{}/suspend", listed.pid))
            .with_session(&admin_session)
            .json(&json!({ "reason": "Moderation hold." }))
            .await;
        assert_eq!(res.status_code(), 200, "{}", res.text());
        assert_eq!(board_notices_since(&ctx, v0), 1);
    })
    .await;
}

#[test]
fn ac47_nginx_passes_the_member_avatar_cache_headers_through() {
    let template = std::fs::read_to_string(format!(
        "{}/deploy/nginx/nginx.conf.template",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let start = template
        .find("location ~ ^/api/v1/members/[^/]+/avatar/[^/]+$ {")
        .expect("member avatar location");
    let block = &template[start..start + template[start..].find("\n    }").unwrap()];
    for directive in [
        "limit_req zone=api burst=${PROXY_API_BURST} nodelay;",
        "error_page 429 = @rate_limited;",
        "proxy_pass http://api_upstream;",
    ] {
        assert!(block.contains(directive), "missing {directive}: {block}");
    }
    assert!(!block.contains("api-headers.conf"), "{block}");
    assert!(!block.contains("add_header"), "{block}");
    // Placed next to the speaker-avatar location (design 4.13).
    let speaker = template
        .find("location ~ ^/api/v1/speakers/[^/]+/avatar/[^/]+$ {")
        .expect("speaker avatar location");
    assert!(
        speaker < start,
        "the member location sits next to the speaker one"
    );
}

#[tokio::test]
#[serial]
async fn ac47_member_avatars_answer_public_immutable_or_private_no_store() {
    request::<App, _, _>(|request, ctx| async move {
        let carol = create_user(&ctx, "lb-avatar-carol@example.test", TEST_PASSWORD, true).await;
        execute(
            &ctx,
            "UPDATE users SET public_profile_enabled = TRUE WHERE id = $1",
            vec![carol.id.into()],
        )
        .await;
        let object_key = format!("avatars/test-member-cache/{}.webp", Uuid::new_v4());
        let bytes: &[u8] = b"RIFF\x1a\x00\x00\x00WEBPVP8L\x0d\x00\x00\x00/\x00\x00\x00\x10\x07\x10\x11\x11\x88\x88\xfe\x07\x00";
        ctx.storage
            .upload(
                std::path::Path::new(&object_key),
                &axum::body::Bytes::copy_from_slice(bytes),
            )
            .await
            .expect("upload the avatar object");
        let avatar_pid = Uuid::new_v4();
        execute(
            &ctx,
            "INSERT INTO user_avatars (pid, user_id, attempt_id, object_key, content_type, size_bytes,
                                       width, height, sha256, status, base_version,
                                       upload_expires_at, activated_at)
             VALUES ($1, $2, gen_random_uuid(), $3, 'image/webp', $4, 1, 1, repeat('a', 64),
                     'active', 0, now() + interval '5 minutes', now())",
            vec![
                avatar_pid.into(),
                carol.id.into(),
                object_key.clone().into(),
                i64::try_from(bytes.len()).unwrap().into(),
            ],
        )
        .await;
        let url = format!("/api/v1/members/{}/avatar/{avatar_pid}", carol.pid);

        let public = request.get(&url).await;
        assert_eq!(public.status_code(), 200, "{}", public.text());
        assert_eq!(
            public
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=86400, immutable")
        );

        execute(
            &ctx,
            "UPDATE users SET public_profile_enabled = FALSE WHERE id = $1",
            vec![carol.id.into()],
        )
        .await;
        let session = login(&request, &carol.email, TEST_PASSWORD).await;
        let preview = request.get(&url).with_session(&session).await;
        assert_eq!(preview.status_code(), 200, "{}", preview.text());
        assert_eq!(
            preview
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("private, no-store")
        );
        assert!(preview
            .headers()
            .get(header::VARY)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("cookie")));
        let guest = request.get(&url).await;
        assert_eq!(guest.status_code(), 404);
        assert_no_store_vary_cookie(&guest);

        let _ = ctx.storage.delete(std::path::Path::new(&object_key)).await;
    })
    .await;
}
