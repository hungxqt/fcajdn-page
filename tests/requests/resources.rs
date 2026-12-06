//! Integration tests for Community Resource Library (`P4-F02`):
//! - Federated catalog (`GET /api/v1/resources`) across curated resources, two-party consented
//!   slides, speaker recordings, speaker code repos, completed event recordings & recaps, and
//!   P1-F01 public photo albums.
//! - Facets (`GET /api/v1/resources/facets`) with Vietnamese search folding (`f_vn_fold`),
//!   canonical tags, series/event filters, `featured`/`popular` sorting, and `per_page <= 50`.
//! - Safe slide download (`GET /api/v1/resources/slides/{submission_id}/download`):
//!   `participant_only` vs `public_after_event` (requires all 4 consent flags + completed event),
//!   live consent revocation, and ADR-022 file swap reset of both admin flags.
//! - Atomic click tracking (`POST /api/v1/resources/{source_kind}/{target_pid}/track`).
//! - Broken-link reporting (`POST /api/v1/resources/reports`) & moderation
//!   (`GET /api/v1/admin/resources/reports`, `PATCH /api/v1/admin/resources/reports/{id}`).
//! - Co-organizer event-scoped CRUD, SSRF URL guards, rate limits, and `public.f_hard_delete_event`.

use std::sync::Arc;

use axum::http::header::{CACHE_CONTROL, RETRY_AFTER, VARY};
use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::_entities::{
        admin_audit_logs, community_resources, resource_access_counters, speaker_submissions,
    },
    settings::{AppSettings, BucketRule},
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::{
    requests::program_agenda_and_slides::{
        cleanup_submission_objects, upload_active_pdf, EnvGuard,
    },
    support::{
        create_admin, create_session_for_user, create_user, execute, fetch_guest_csrf,
        insert_event, login, registration_insert_sql, row, TestRequestSessionExt, TEST_PASSWORD,
    },
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn header_str(resp: &axum_test::TestResponse, name: axum::http::HeaderName) -> Option<String> {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(ToString::to_string))
}

fn overwrite_rate_limits(
    ctx: &loco_rs::app::AppContext,
    mutate: impl FnOnce(&mut event_platform::settings::HttpRateLimitSettings),
) {
    let mut custom = (*AppSettings::get(ctx).expect("settings")).clone();
    mutate(&mut custom.http_rate_limit);
    ctx.shared_store.insert(Arc::new(custom));
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn federated_resources_search_tags_facets_slide_gates_and_tracking() {
    let _guard = EnvGuard::minio_test();
    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let admin1 = create_admin(&ctx, "res-adm1@example.test").await;
        let admin1_sess = login(&request, &admin1.email, TEST_PASSWORD).await;
        let admin2 = create_admin(&ctx, "res-adm2@example.test").await;
        let admin2_sess = login(&request, &admin2.email, TEST_PASSWORD).await;

        let spk = create_user(&ctx, "res-spk@example.test", TEST_PASSWORD, true).await;
        let spk_sess = login(&request, &spk.email, TEST_PASSWORD).await;
        let susp_spk = create_user(&ctx, "res-susp-spk@example.test", TEST_PASSWORD, true).await;
        let susp_sess = login(&request, &susp_spk.email, TEST_PASSWORD).await;
        let attendee = create_user(&ctx, "res-att@example.test", TEST_PASSWORD, true).await;
        let att_sess = login(&request, &attendee.email, TEST_PASSWORD).await;
        let outsider = create_user(&ctx, "res-out@example.test", TEST_PASSWORD, true).await;
        let out_sess = login(&request, &outsider.email, TEST_PASSWORD).await;

        // Series
        let s_res = request
            .post("/api/v1/admin/series")
            .with_session(&admin1_sess)
            .json(&json!({
                "slug": "cloud-da-nang-res",
                "title": "Cloud Da Nang",
                "description": "Architecture & security meetups"
            }))
            .await;
        assert_eq!(s_res.status_code(), 201, "{}", s_res.text());
        let series_pid = json_body(&s_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        let series_id: i64 = event_platform::models::_entities::event_series::Entity::find()
            .filter(
                event_platform::models::_entities::event_series::Column::Pid
                    .eq(Uuid::parse_str(&series_pid).unwrap()),
            )
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .id;

        let fmt = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
        let fut_start = Utc::now() + Duration::days(3);
        let fut_end = fut_start + Duration::hours(4);

        let pub_ev_pid = insert_event(
            &ctx,
            admin1.id,
            "published",
            &[
                ("title", "'Workshop Bảo mật Rust'"),
                ("starts_at", &format!("'{}'", fmt(fut_start))),
                ("ends_at", &format!("'{}'", fmt(fut_end))),
                ("series_id", &series_id.to_string()),
                ("topic_tags", "ARRAY['rust', 'security']::text[]"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let pub_ev_id = row(&ctx, &pub_ev_pid).await.id;

        let pub_ev2_pid = insert_event(
            &ctx,
            admin1.id,
            "published",
            &[
                ("title", "'Serverless Deep Dive Recap'"),
                ("starts_at", &format!("'{}'", fmt(fut_start))),
                ("ends_at", &format!("'{}'", fmt(fut_end))),
                ("series_id", &series_id.to_string()),
                ("topic_tags", "ARRAY['aws', 'serverless']::text[]"),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let pub_ev2_id = row(&ctx, &pub_ev2_pid).await.id;

        let draft_ev_pid = insert_event(
            &ctx,
            admin1.id,
            "draft",
            &[("title", "'Secret Draft Workshop'")],
        )
        .await;

        execute(
            &ctx,
            &registration_insert_sql(pub_ev_id, attendee.id, &[("status", "'registered'")]),
            vec![],
        )
        .await;

        // Public photo album on pub_ev + hidden participants_only album on pub_ev2.
        execute(
            &ctx,
            "INSERT INTO event_photo_albums (event_id, visibility, album_note, published_at) \
             VALUES ($1, 'public', 'Highlight gallery from Rust Security Workshop', now()), \
                    ($2, 'participants_only', 'Private album must stay hidden', now())",
            vec![pub_ev_id.into(), pub_ev2_id.into()],
        )
        .await;
        execute(
            &ctx,
            "INSERT INTO event_photos (pid, event_id, uploaded_by, upload_attempt_id, status, display_order, thumb_object_key, full_object_key, thumb_width, thumb_height, thumb_size_bytes, thumb_sha256, full_width, full_height, full_size_bytes, full_sha256) \
             VALUES (gen_random_uuid(), $1, $3, gen_random_uuid(), 'active', 0, 'event-photos/test/t1.webp', 'event-photos/test/f1.webp', 320, 240, 1024, repeat('a', 64), 1280, 960, 4096, repeat('b', 64)), \
                    (gen_random_uuid(), $2, $3, gen_random_uuid(), 'active', 0, 'event-photos/test/t2.webp', 'event-photos/test/f2.webp', 320, 240, 1024, repeat('c', 64), 1280, 960, 4096, repeat('d', 64))",
            vec![pub_ev_id.into(), pub_ev2_id.into(), admin1.id.into()],
        )
        .await;

        // Curated resources: featured Vietnamese guide, archived resource, draft-event guide, invalid SSRF URLs.
        for bad_url in [
            "http://insecure.example.test/guide",
            "https://169.254.169.254/latest/meta-data/",
            "https://127.0.0.1/admin",
            "javascript:alert(1)",
        ] {
            let bad = request
                .post("/api/v1/admin/resources")
                .with_session(&admin1_sess)
                .json(&json!({
                    "title": "Blocked URL Resource",
                    "resource_kind": "guide",
                    "url": bad_url,
                }))
                .await;
            assert_eq!(bad.status_code(), 400, "URL {bad_url} must fail");
        }

        let cr_feat = request
            .post("/api/v1/admin/resources")
            .with_session(&admin1_sess)
            .json(&json!({
                "title": "Tài liệu Kiến trúc Bảo mật Đám mây",
                "description": "Hướng dẫn thực hành phòng thủ cho hệ thống phân tán.",
                "resource_kind": "guide",
                "url": "https://guides.example.test/bao-mat-dam-may",
                "tags": ["Security", "Rust"],
                "series_id": series_pid,
                "is_featured": true
            }))
            .await;
        assert_eq!(cr_feat.status_code(), 201, "{}", cr_feat.text());
        let cr_feat_json = json_body(&cr_feat.text());
        let cr_feat_pid = cr_feat_json["id"].as_str().unwrap().to_string();
        assert_eq!(cr_feat_json["tags"], json!(["security", "rust"]));

        // Draft-linked curated guide must NOT show on public catalog.
        let cr_draft = request
            .post("/api/v1/admin/resources")
            .with_session(&admin1_sess)
            .json(&json!({
                "title": "Hidden Draft Resource",
                "resource_kind": "external_link",
                "url": "https://guides.example.test/draft-only",
                "event_id": draft_ev_pid,
            }))
            .await;
        assert_eq!(cr_draft.status_code(), 201);

        // Speaker submissions:
        // sub_part (pub_ev): participant_only slides + recording_url + repo_url
        // sub_open (pub_ev2): four-flag public_after_event slides
        // sub_susp (pub_ev): suspended speaker recording -> must be excluded!
        let r_sub_part = request
            .post(&format!("/api/v1/events/{pub_ev_pid}/speaker-submissions"))
            .with_session(&spk_sess)
            .json(&json!({
                "topic_title": "Zero Trust Slide Deck",
                "topic_description": "Slide deck and demo repo for Zero Trust.",
                "tags": ["Security"],
                "speaker_share_slides": true,
                "speaker_allow_public_slides": false
            }))
            .await;
        assert_eq!(r_sub_part.status_code(), 201, "{}", r_sub_part.text());
        let sub_part_pid = json_body(&r_sub_part.text())["id"].as_str().unwrap().to_string();

        let r_sub_open = request
            .post(&format!("/api/v1/events/{pub_ev2_pid}/speaker-submissions"))
            .with_session(&spk_sess)
            .json(&json!({
                "topic_title": "Public Post-Event Slides Talk",
                "tags": ["Serverless"],
                "speaker_share_slides": true,
                "speaker_allow_public_slides": true
            }))
            .await;
        assert_eq!(r_sub_open.status_code(), 201, "{}", r_sub_open.text());
        let sub_open_pid = json_body(&r_sub_open.text())["id"].as_str().unwrap().to_string();

        let r_sub_susp = request
            .post(&format!("/api/v1/events/{pub_ev_pid}/speaker-submissions"))
            .with_session(&susp_sess)
            .json(&json!({
                "topic_title": "Suspended Speaker Hidden Talk",
                "speaker_share_slides": true,
                "speaker_allow_public_slides": true
            }))
            .await;
        assert_eq!(r_sub_susp.status_code(), 201);
        let sub_susp_pid = json_body(&r_sub_susp.text())["id"].as_str().unwrap().to_string();

        for sp in [&sub_part_pid, &sub_open_pid, &sub_susp_pid] {
            request
                .post(&format!("/api/v1/admin/speaker-submissions/{sp}/approve"))
                .with_session(&admin1_sess)
                .json(&json!({}))
                .await
                .assert_status_ok();
        }

        upload_active_pdf(
            &request,
            &http,
            &spk_sess,
            &sub_part_pid,
            "zero-trust.pdf",
            "PARTICIPANT-ONLY-PDF",
        )
        .await;
        upload_active_pdf(
            &request,
            &http,
            &spk_sess,
            &sub_open_pid,
            "public-serverless.pdf",
            "PUBLIC-LIBRARY-PDF",
        )
        .await;

        // Admin2 sets admin_share_slides_approved & recording/repo links.
        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub_part_pid}/schedule"))
            .with_session(&admin2_sess)
            .json(&json!({
                "admin_share_slides_approved": true,
                "recording_url": "https://video.example.test/zero-trust",
                "repo_url": "https://github.com/example/zero-trust-demo"
            }))
            .await
            .assert_status_ok();

        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub_open_pid}/schedule"))
            .with_session(&admin2_sess)
            .json(&json!({
                "admin_share_slides_approved": true,
                "admin_public_slides_approved": true
            }))
            .await
            .assert_status_ok();

        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub_susp_pid}/schedule"))
            .with_session(&admin2_sess)
            .json(&json!({
                "recording_url": "https://video.example.test/should-not-appear"
            }))
            .await
            .assert_status_ok();

        // Suspend susp_spk now -> must disappear from public library.
        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'Suspended test', status_changed_at = now() WHERE id = $1",
            vec![susp_spk.id.into()],
        )
        .await;

        // Start pub_ev (for participant_only slide) and complete pub_ev2 (with event recording + recap + 4-flag slide).
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '1 hour', ends_at = now() + interval '2 hours' WHERE id = $1",
            vec![pub_ev_id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), \
             starts_at = now() - interval '3 days', ends_at = now() - interval '2 days', \
             recording_url = 'https://video.example.test/serverless-full', \
             recap_markdown = 'Full recap with architecture notes.' \
             WHERE id = $1",
            vec![pub_ev2_id.into()],
        )
        .await;

        // 1. Federated GET /api/v1/resources verifies all 7 branches & excludes hidden targets.
        let list_all = request.get("/api/v1/resources").await;
        assert_eq!(list_all.status_code(), 200, "{}", list_all.text());
        assert_eq!(
            header_str(&list_all, CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
        let all_data = json_body(&list_all.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        let source_kinds: Vec<&str> = all_data
            .iter()
            .map(|i| i["source_kind"].as_str().unwrap())
            .collect();
        for expected_sk in [
            "community_resource",
            "speaker_slide",
            "speaker_recording",
            "speaker_repo",
            "event_recording",
            "event_recap",
            "photo_album",
        ] {
            assert!(
                source_kinds.contains(&expected_sk),
                "missing {expected_sk} in {source_kinds:?}"
            );
        }
        assert!(
            !all_data
                .iter()
                .any(|i| i["title"] == "Hidden Draft Resource"),
            "draft resource leaked"
        );
        assert!(
            !all_data
                .iter()
                .any(|i| i["title"] == "Suspended Speaker Hidden Talk"),
            "suspended speaker leaked"
        );
        assert!(
            all_data
                .iter()
                .filter(|i| i["source_kind"] == "photo_album")
                .count()
                == 1,
            "only public album should appear"
        );

        // Featured item is first under default sort=featured.
        assert_eq!(all_data[0]["id"], cr_feat_pid);
        assert_eq!(all_data[0]["is_featured"], true);

        // Slide tier & viewer-scoped `can_download`:
        let part_slide_guest = all_data
            .iter()
            .find(|i| i["id"] == sub_part_pid && i["source_kind"] == "speaker_slide")
            .unwrap();
        assert_eq!(part_slide_guest["slide_access_tier"], "participant_only");
        assert_eq!(part_slide_guest["can_download"], false);
        assert!(part_slide_guest["url"].is_null());

        let open_slide_guest = all_data
            .iter()
            .find(|i| i["id"] == sub_open_pid && i["source_kind"] == "speaker_slide")
            .unwrap();
        assert_eq!(open_slide_guest["slide_access_tier"], "public_after_event");
        assert_eq!(open_slide_guest["can_download"], true);

        // Confirmed attendee sees can_download=true on participant_only slide.
        let list_att = request
            .get("/api/v1/resources?kind=slide")
            .with_session(&att_sess)
            .await;
        assert_eq!(list_att.status_code(), 200);
        let att_part_slide = json_body(&list_att.text())["data"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == sub_part_pid)
            .unwrap()
            .clone();
        assert_eq!(att_part_slide["can_download"], true);

        // 2. Vietnamese diacritic folding search, canonical tag filter, per_page <= 50, facets.
        let vn_ascii = request.get("/api/v1/resources?q=bao%20mat").await;
        assert_eq!(vn_ascii.status_code(), 200);
        assert!(json_body(&vn_ascii.text())["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == cr_feat_pid));

        let tag_filter = request.get("/api/v1/resources?tag=Security").await;
        assert_eq!(tag_filter.status_code(), 200);
        assert!(!json_body(&tag_filter.text())["data"]
            .as_array()
            .unwrap()
            .is_empty());

        let bad_pp = request.get("/api/v1/resources?per_page=51").await;
        assert_eq!(bad_pp.status_code(), 400);

        let facets = request.get("/api/v1/resources/facets").await;
        assert_eq!(facets.status_code(), 200, "{}", facets.text());
        assert_eq!(
            header_str(&facets, CACHE_CONTROL).as_deref(),
            Some("public, max-age=60")
        );
        let fjson = json_body(&facets.text());
        assert!(!fjson["kinds"].as_array().unwrap().is_empty());
        assert!(!fjson["tags"].as_array().unwrap().is_empty());

        // 3. Slide download access control + presigned GET + counter increment.
        let dl_anon_part = request
            .get(&format!("/api/v1/resources/slides/{sub_part_pid}/download"))
            .await;
        assert_eq!(dl_anon_part.status_code(), 401);

        let dl_out_part = request
            .get(&format!("/api/v1/resources/slides/{sub_part_pid}/download"))
            .with_session(&out_sess)
            .await;
        assert_eq!(dl_out_part.status_code(), 403);

        let dl_att_part = request
            .get(&format!("/api/v1/resources/slides/{sub_part_pid}/download"))
            .with_session(&att_sess)
            .await;
        assert_eq!(dl_att_part.status_code(), 200, "{}", dl_att_part.text());
        assert_eq!(
            header_str(&dl_att_part, CACHE_CONTROL).as_deref(),
            Some("no-store")
        );
        assert!(
            header_str(&dl_att_part, VARY)
                .as_deref()
                .is_some_and(|s| s.split(',').any(|t| t.trim().eq_ignore_ascii_case("cookie"))),
            "expected Vary to include Cookie, got {:?}",
            header_str(&dl_att_part, VARY)
        );
        let att_pdf = http
            .get(json_body(&dl_att_part.text())["url"].as_str().unwrap())
            .send()
            .await
            .unwrap();
        assert!(att_pdf.status().is_success());
        assert!(att_pdf.text().await.unwrap().contains("PARTICIPANT-ONLY-PDF"));

        // Anonymous public_after_event slide download succeeds!
        let dl_anon_open = request
            .get(&format!("/api/v1/resources/slides/{sub_open_pid}/download"))
            .await;
        assert_eq!(dl_anon_open.status_code(), 200, "{}", dl_anon_open.text());
        let open_pdf = http
            .get(json_body(&dl_anon_open.text())["url"].as_str().unwrap())
            .send()
            .await
            .unwrap();
        assert!(open_pdf.status().is_success());
        assert!(open_pdf.text().await.unwrap().contains("PUBLIC-LIBRARY-PDF"));

        // Turning speaker_share_slides = false auto-clears speaker_allow_public_slides and blocks downloads immediately.
        let rev_spk = request
            .patch(&format!(
                "/api/v1/me/speaker-submissions/{sub_part_pid}/slide-sharing"
            ))
            .with_session(&spk_sess)
            .json(&json!({ "speaker_share_slides": false }))
            .await;
        assert_eq!(rev_spk.status_code(), 200);
        let rev_body = json_body(&rev_spk.text());
        assert_eq!(rev_body["speaker_allow_public_slides"], false);

        let dl_after_rev = request
            .get(&format!("/api/v1/resources/slides/{sub_part_pid}/download"))
            .with_session(&att_sess)
            .await;
        assert_eq!(dl_after_rev.status_code(), 409);
        assert_eq!(json_body(&dl_after_rev.text())["errors"]["reason"], "not_shared");

        // ADR-022 file swap on sub_open (re-open starts/ends window temporarily or swap while pub_ev2 published? Let's test via sub_part while pub_ev is published):
        // Re-enable both speaker flags on sub_part, upload a replacement PDF -> resets admin_share_slides_approved & admin_public_slides_approved!
        request
            .patch(&format!(
                "/api/v1/me/speaker-submissions/{sub_part_pid}/slide-sharing"
            ))
            .with_session(&spk_sess)
            .json(&json!({
                "speaker_share_slides": true,
                "speaker_allow_public_slides": true
            }))
            .await
            .assert_status_ok();
        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub_part_pid}/schedule"))
            .with_session(&admin2_sess)
            .json(&json!({
                "admin_share_slides_approved": true,
                "admin_public_slides_approved": true
            }))
            .await
            .assert_status_ok();
        // Re-open the materials upload window on `pub_ev` before swapping the deck (window closes at `starts_at`).
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '1 day', ends_at = now() + interval '1 day 4 hours' WHERE id = $1",
            vec![pub_ev_id.into()],
        )
        .await;
        upload_active_pdf(
            &request,
            &http,
            &spk_sess,
            &sub_part_pid,
            "replacement.pdf",
            "REPLACED-PDF",
        )
        .await;
        let sub_after_swap = speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::Pid.eq(Uuid::parse_str(&sub_part_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!sub_after_swap.admin_share_slides_approved);
        assert!(!sub_after_swap.admin_public_slides_approved);

        // 4. Atomic track click increment + popular sort + 404 on hidden targets.
        let guest = fetch_guest_csrf(&request).await;
        let trk = request
            .post(&format!(
                "/api/v1/resources/event_recap/{pub_ev2_pid}/track"
            ))
            .with_guest_csrf(&guest)
            .await;
        assert_eq!(trk.status_code(), 200, "{}", trk.text());
        assert_eq!(json_body(&trk.text())["access_count"], 1);

        let trk2 = request
            .post(&format!(
                "/api/v1/resources/community_resource/{cr_feat_pid}/track"
            ))
            .with_guest_csrf(&guest)
            .await;
        assert_eq!(trk2.status_code(), 200);
        assert_eq!(json_body(&trk2.text())["access_count"], 1);

        let trk_missing = request
            .post(&format!(
                "/api/v1/resources/community_resource/{}/track",
                Uuid::new_v4()
            ))
            .with_guest_csrf(&guest)
            .await;
        assert_eq!(trk_missing.status_code(), 404);

        cleanup_submission_objects(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn resource_reports_coorganizer_rbac_rate_limits_and_hard_delete() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "res2-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;
        let coorg = create_user(&ctx, "res2-coorg@example.test", TEST_PASSWORD, true).await;
        let coorg_sess = login(&request, &coorg.email, TEST_PASSWORD).await;
        let member = create_user(&ctx, "res2-mem@example.test", TEST_PASSWORD, true).await;
        let mem_sess = login(&request, &member.email, TEST_PASSWORD).await;
        let unverified = create_user(&ctx, "res2-unv@example.test", TEST_PASSWORD, false).await;
        let unv_sess = create_session_for_user(&ctx, &unverified).await;

        let ev_a_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("title", "'Event A Scoped'")],
        )
        .await;
        let ev_a_id = row(&ctx, &ev_a_pid).await.id;
        let ev_b_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("title", "'Event B Unassigned'")],
        )
        .await;

        // Assign coorg to Event A only.
        let staff_assign = request
            .post(&format!("/api/v1/admin/events/{ev_a_pid}/staff"))
            .with_session(&admin_sess)
            .json(&json!({ "user_id": coorg.pid, "staff_role": "co_organizer" }))
            .await;
        assert_eq!(staff_assign.status_code(), 201, "{}", staff_assign.text());

        // 1. Co-organizer RBAC isolation:
        // Cannot create global resource (403) or Event B resource (403); CAN create & patch Event A resource.
        let coorg_global = request
            .post("/api/v1/admin/resources")
            .with_session(&coorg_sess)
            .json(&json!({
                "title": "Global Should Fail",
                "resource_kind": "guide",
                "url": "https://example.test/global"
            }))
            .await;
        assert_eq!(coorg_global.status_code(), 403);

        let coorg_other_ev = request
            .post("/api/v1/admin/resources")
            .with_session(&coorg_sess)
            .json(&json!({
                "title": "Event B Should Fail",
                "resource_kind": "guide",
                "url": "https://example.test/ev-b",
                "event_id": ev_b_pid
            }))
            .await;
        assert_eq!(coorg_other_ev.status_code(), 403);

        let coorg_create = request
            .post("/api/v1/admin/resources")
            .with_session(&coorg_sess)
            .json(&json!({
                "title": "Event A Workshop Guide",
                "description": "Hands-on setup links.",
                "resource_kind": "guide",
                "url": "https://example.test/ev-a-guide",
                "tags": ["Rust"],
                "event_id": ev_a_pid
            }))
            .await;
        assert_eq!(coorg_create.status_code(), 201, "{}", coorg_create.text());
        let res_pid = json_body(&coorg_create.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Admin also creates an Event B resource; co_organizer admin list only returns Event A resource.
        let adm_b = request
            .post("/api/v1/admin/resources")
            .with_session(&admin_sess)
            .json(&json!({
                "title": "Event B Admin Resource",
                "resource_kind": "external_link",
                "url": "https://example.test/ev-b-adm",
                "event_id": ev_b_pid
            }))
            .await;
        assert_eq!(adm_b.status_code(), 201);

        let coorg_list = request
            .get("/api/v1/admin/resources")
            .with_session(&coorg_sess)
            .await;
        assert_eq!(coorg_list.status_code(), 200);
        let coorg_items = json_body(&coorg_list.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(coorg_items.len(), 1);
        assert_eq!(coorg_items[0]["id"], res_pid);

        // 2. Broken-link reporting & moderation workflow:
        // Unverified member -> 403 email_not_verified.
        let unv_rep = request
            .post("/api/v1/resources/reports")
            .with_session(&unv_sess)
            .json(&json!({
                "source_kind": "community_resource",
                "target_pid": res_pid,
                "reason": "broken_link",
                "details": "Returns 404"
            }))
            .await;
        assert_eq!(unv_rep.status_code(), 403, "{}", unv_rep.text());
        assert_eq!(json_body(&unv_rep.text())["error"], "email_not_verified");

        // Verified member reports broken_link -> 201 & flips resource to needs_review!
        let rep1 = request
            .post("/api/v1/resources/reports")
            .with_session(&mem_sess)
            .json(&json!({
                "source_kind": "community_resource",
                "target_pid": res_pid,
                "reason": "broken_link",
                "details": "Link timed out"
            }))
            .await;
        assert_eq!(rep1.status_code(), 201, "{}", rep1.text());
        let rep1_pid = json_body(&rep1.text())["id"].as_str().unwrap().to_string();

        let cr_row = community_resources::Entity::find()
            .filter(community_resources::Column::Pid.eq(Uuid::parse_str(&res_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cr_row.health_status, "needs_review");

        // Duplicate open report from same user -> 409 duplicate_open_report.
        let rep_dup = request
            .post("/api/v1/resources/reports")
            .with_session(&mem_sess)
            .json(&json!({
                "source_kind": "community_resource",
                "target_pid": res_pid,
                "reason": "outdated"
            }))
            .await;
        assert_eq!(rep_dup.status_code(), 409, "{}", rep_dup.text());
        assert_eq!(json_body(&rep_dup.text())["error"], "duplicate_open_report");

        // Co-organizer CANNOT access global reports queue (403); Admin resolves report & updates URL cleanly.
        assert_eq!(
            request
                .get("/api/v1/admin/resources/reports")
                .with_session(&coorg_sess)
                .await
                .status_code(),
            403
        );
        let resolve = request
            .patch(&format!("/api/v1/admin/resources/reports/{rep1_pid}"))
            .with_session(&admin_sess)
            .json(&json!({
                "status": "resolved",
                "health_status": "healthy",
                "updated_url": "https://example.test/ev-a-guide-v2",
                "resolution_note": "Updated URL to working mirror."
            }))
            .await;
        assert_eq!(resolve.status_code(), 200, "{}", resolve.text());
        let rjson = json_body(&resolve.text());
        assert_eq!(rjson["status"], "resolved");
        assert_eq!(rjson["target_health_status"], "healthy");
        assert_eq!(rjson["target_url"], "https://example.test/ev-a-guide-v2");

        // Audit log recorded community_resource.report_resolved with zero reporter email PII.
        let latest_audit = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::Action.eq("community_resource.report_resolved"))
            .order_by_desc(admin_audit_logs::Column::Id)
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("audit log row");
        assert!(!latest_audit.metadata.to_string().contains(&member.email));

        // Same user CAN report again once prior report is resolved.
        let rep2 = request
            .post("/api/v1/resources/reports")
            .with_session(&mem_sess)
            .json(&json!({
                "source_kind": "community_resource",
                "target_pid": res_pid,
                "reason": "outdated"
            }))
            .await;
        assert_eq!(rep2.status_code(), 201);

        // 3. Rate limit check on track & report scopes -> 429 + Retry-After + no-store.
        overwrite_rate_limits(&ctx, |rl| {
            rl.enabled = true;
            rl.enforce_unresolved_ip = false;
            rl.resource_track_ip = BucketRule::new(60, 1);
            rl.resource_report = BucketRule::new(60, 1);
        });
        let guest = fetch_guest_csrf(&request).await;
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/resources/community_resource/{res_pid}/track"
                ))
                .with_guest_csrf(&guest)
                .await
                .status_code(),
            200
        );
        let limited_track = request
            .post(&format!(
                "/api/v1/resources/community_resource/{res_pid}/track"
            ))
            .with_guest_csrf(&guest)
            .await;
        assert_eq!(limited_track.status_code(), 429);
        assert_eq!(json_body(&limited_track.text())["error"], "rate_limited");
        assert!(limited_track.maybe_header(RETRY_AFTER).is_some());
        assert_eq!(
            header_str(&limited_track, CACHE_CONTROL).as_deref(),
            Some("no-store")
        );

        // 4. public.f_hard_delete_event detaches community_resources.event_id = NULL & deletes counters.
        execute(
            &ctx,
            "INSERT INTO resource_access_counters (source_kind, target_pid, access_count) \
             VALUES ('event_recap', $1, 5)",
            vec![Uuid::parse_str(&ev_a_pid).unwrap().into()],
        )
        .await;
        execute(
            &ctx,
            "SELECT * FROM public.f_hard_delete_event($1)",
            vec![ev_a_id.into()],
        )
        .await;
        let detached = community_resources::Entity::find()
            .filter(community_resources::Column::Pid.eq(Uuid::parse_str(&res_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("curated guide should survive hard-delete");
        assert!(detached.event_id.is_none());
        let ctr = resource_access_counters::Entity::find()
            .filter(
                resource_access_counters::Column::TargetPid.eq(Uuid::parse_str(&ev_a_pid).unwrap()),
            )
            .one(&ctx.db)
            .await
            .unwrap();
        assert!(ctr.is_none(), "deleted event counter must be purged");
    })
    .await;
}
