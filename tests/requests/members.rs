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
    models::{_entities::event_participations, events::EventStatus},
    settings::{AppSettings, BucketRule, HttpRateLimitSettings},
};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, reload, row as event_row,
    TestRequestSessionExt, TEST_PASSWORD,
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
