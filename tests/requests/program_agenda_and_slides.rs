//! Feature 2 HTTP request integration tests:
//! - `API-73` (`PATCH /api/v1/admin/speaker-submissions/{id}/schedule`)
//! - `API-74` (`PATCH /api/v1/me/speaker-submissions/{id}/slide-sharing`) + `API-21` / `API-24`
//! - `API-32` (`PATCH /api/v1/events/{id}` out-of-bounds approved session guard)
//! - `ADR-022` bait-and-switch defense (`API-27` complete_upload & `API-28` delete_file reset `admin_share_slides_approved = false`)
//! - `API-16` (`GET /api/v1/events/{event_id}/program` agenda sort order, `OptionalUser` `can_download`, cache headers)
//! - `API-75` (`GET /api/v1/events/{event_id}/program/{submission_id}/slides/download-url` confirmed-participant presign)

use std::{env, path::Path};

use axum::http::header::{CACHE_CONTROL, VARY};
use chrono::{Duration, SecondsFormat, Utc};
use event_platform::{
    app::App,
    models::_entities::speaker_submission_files::{
        Column as SubmissionFileColumn, Entity as SubmissionFileEntity,
    },
};
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, registration_insert_sql, row,
    TEST_PASSWORD,
};

const MINIO_ENDPOINT: &str = "http://127.0.0.1:9000";
const MINIO_BUCKET: &str = "event-platform-test";
const MINIO_REGION: &str = "us-east-1";
const MINIO_KEY: &str = "minioadmin";
const PDF_CONTENT_TYPE: &str = "application/pdf";

pub(crate) struct EnvGuard(Vec<(&'static str, Option<String>)>);

impl EnvGuard {
    pub(crate) fn minio_test() -> Self {
        let pairs = [
            ("STORAGE_ENDPOINT", Some(MINIO_ENDPOINT)),
            ("STORAGE_BUCKET", Some(MINIO_BUCKET)),
            ("STORAGE_REGION", Some(MINIO_REGION)),
            ("STORAGE_ACCESS_KEY_ID", Some(MINIO_KEY)),
            ("STORAGE_SECRET_ACCESS_KEY", Some(MINIO_KEY)),
        ];
        let mut saved = Vec::with_capacity(pairs.len());
        for (key, val) in pairs {
            saved.push((key, env::var(key).ok()));
            match val {
                Some(v) => env::set_var(key, v),
                None => env::remove_var(key),
            }
        }
        Self(saved)
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, prev) in self.0.drain(..).rev() {
            match prev {
                Some(v) => env::set_var(key, v),
                None => env::remove_var(key),
            }
        }
    }
}

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn valid_pdf_bytes(marker: &str) -> Vec<u8> {
    format!("%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Note ({marker}) >>\nendobj\n%%EOF\n")
        .into_bytes()
}

pub(crate) async fn upload_active_pdf(
    server: &TestServer,
    http: &reqwest::Client,
    speaker_token: &str,
    submission_pid: &str,
    filename: &str,
    marker: &str,
) -> String {
    let bytes = valid_pdf_bytes(marker);
    let init = server
        .post(&format!(
            "/api/v1/me/speaker-submissions/{submission_pid}/files"
        ))
        .authorization_bearer(speaker_token)
        .json(&json!({
            "filename": filename,
            "content_type": PDF_CONTENT_TYPE,
            "size_bytes": bytes.len(),
        }))
        .await;
    assert_eq!(init.status_code(), 201, "init upload: {}", init.text());
    let init_body = json_body(&init.text());
    let file_pid = init_body["file"]["id"].as_str().unwrap().to_string();
    let upload = &init_body["upload"];

    let mut put = http.put(upload["url"].as_str().unwrap());
    for (k, v) in upload["headers"].as_object().unwrap() {
        put = put.header(k.as_str(), v.as_str().unwrap());
    }
    let put_res = put.body(bytes).send().await.expect("HTTP PUT to MinIO");
    assert!(put_res.status().is_success(), "MinIO PUT failed");

    let complete = server
        .post(&format!(
            "/api/v1/me/speaker-submissions/{submission_pid}/files/{file_pid}/complete"
        ))
        .authorization_bearer(speaker_token)
        .await;
    assert_eq!(
        complete.status_code(),
        200,
        "complete upload: {}",
        complete.text()
    );
    file_pid
}

pub(crate) async fn cleanup_submission_objects(ctx: &AppContext) {
    let files = SubmissionFileEntity::find().all(&ctx.db).await.unwrap();
    for f in files {
        let _ = ctx.storage.delete(Path::new(&f.object_key)).await;
    }
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn api73_api74_api32_and_adr022_file_swap_reset_contract() {
    let _guard = EnvGuard::minio_test();
    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let admin1 = create_admin(&ctx, "f2-adm1@example.test").await;
        let admin1_token = login(&request, &admin1.email, TEST_PASSWORD).await;
        let admin2 = create_admin(&ctx, "f2-adm2@example.test").await;
        let admin2_token = login(&request, &admin2.email, TEST_PASSWORD).await;
        let speaker = create_user(&ctx, "f2-spk@example.test", TEST_PASSWORD, true).await;
        let speaker_token = login(&request, &speaker.email, TEST_PASSWORD).await;
        let other_user = create_user(&ctx, "f2-other@example.test", TEST_PASSWORD, true).await;
        let other_token = login(&request, &other_user.email, TEST_PASSWORD).await;

        let base_start = Utc::now() + Duration::days(5);
        let base_end = base_start + Duration::hours(4);
        let ev_pid = insert_event(
            &ctx,
            admin1.id,
            "published",
            &[
                (
                    "starts_at",
                    &format!(
                        "'{}'",
                        base_start.to_rfc3339_opts(SecondsFormat::Secs, true)
                    ),
                ),
                (
                    "ends_at",
                    &format!("'{}'", base_end.to_rfc3339_opts(SecondsFormat::Secs, true)),
                ),
                ("max_speakers", "5"),
            ],
        )
        .await;

        // 1. API-21 accepts `speaker_share_slides: true`, API-24 toggles it, and API-74 is owner-only (`BL-06` 404 for Admin/other).
        let r_create = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .authorization_bearer(&speaker_token)
            .json(&json!({
                "topic_title": "Agenda & Slide Sharing Deep Dive",
                "speaker_share_slides": true
            }))
            .await;
        assert_eq!(r_create.status_code(), 201, "{}", r_create.text());
        let create_body = json_body(&r_create.text());
        let sub_pid = create_body["id"].as_str().unwrap().to_string();
        assert_eq!(create_body["speaker_share_slides"], true);
        assert_eq!(create_body["admin_share_slides_approved"], false);
        assert_eq!(create_body["slides_shared_publicly"], false);
        assert!(create_body["participation_id"].is_string());

        // BL-06: non-owners (including Admin!) get 404 on API-74 `/me/speaker-submissions/{id}/slide-sharing`.
        for tok in [&other_token, &admin1_token] {
            let r = request
                .patch(&format!(
                    "/api/v1/me/speaker-submissions/{sub_pid}/slide-sharing"
                ))
                .authorization_bearer(tok)
                .json(&json!({ "speaker_share_slides": false }))
                .await;
            assert_eq!(r.status_code(), 404, "{}", r.text());
        }

        // Owner toggles false via API-24, then back to true via API-74.
        let r_u24 = request
            .patch(&format!("/api/v1/me/speaker-submissions/{sub_pid}"))
            .authorization_bearer(&speaker_token)
            .json(&json!({ "speaker_share_slides": false }))
            .await;
        assert_eq!(r_u24.status_code(), 200);
        assert_eq!(json_body(&r_u24.text())["speaker_share_slides"], false);

        let r_u74 = request
            .patch(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/slide-sharing"
            ))
            .authorization_bearer(&speaker_token)
            .json(&json!({ "speaker_share_slides": true }))
            .await;
        assert_eq!(r_u74.status_code(), 200);
        assert_eq!(json_body(&r_u74.text())["speaker_share_slides"], true);

        // 2. API-73 rejects unapproved (`pending`) submission with `409 submission_not_approved`.
        let r_unapp = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({ "display_order": 1 }))
            .await;
        assert_eq!(r_unapp.status_code(), 409, "{}", r_unapp.text());
        assert_eq!(
            json_body(&r_unapp.text())["error"],
            "submission_not_approved"
        );

        // Approve speaker's submission (`API-40`).
        let r_app = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/approve"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({}))
            .await;
        assert_eq!(r_app.status_code(), 200);

        // 3. API-73 validation: empty body, half-set bounds, reversed bounds, outside event window, and missing file.
        let r_empty = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({}))
            .await;
        assert_eq!(r_empty.status_code(), 400);
        assert_eq!(
            json_body(&r_empty.text())["errors"]["body"][0]["code"],
            "at_least_one_field_required"
        );

        let slot_start = base_start + Duration::hours(1);
        let slot_end = base_start + Duration::hours(2);
        let fmt = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);

        // Half-set -> 400
        let r_half = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({ "session_starts_at": fmt(slot_start) }))
            .await;
        assert_eq!(r_half.status_code(), 400);

        // Reversed -> 400
        let r_rev = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({
                "session_starts_at": fmt(slot_end),
                "session_ends_at": fmt(slot_start)
            }))
            .await;
        assert_eq!(r_rev.status_code(), 400);

        // Outside event window -> 400 `outside_event_window`
        let r_oob = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({
                "session_starts_at": fmt(base_start - Duration::minutes(15)),
                "session_ends_at": fmt(slot_end)
            }))
            .await;
        assert_eq!(r_oob.status_code(), 400);
        assert_eq!(
            json_body(&r_oob.text())["errors"]["session_starts_at"][0]["code"],
            "outside_event_window"
        );

        // `admin_share_slides_approved: true` without active file -> `409 slide_file_required`
        let r_nofile = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({ "admin_share_slides_approved": true }))
            .await;
        assert_eq!(r_nofile.status_code(), 409, "{}", r_nofile.text());
        assert_eq!(json_body(&r_nofile.text())["error"], "slide_file_required");

        // 4. Self-approval prevention (`admin1` submits own talk, `admin2` approves talk, `admin1` tries to self-approve slide sharing -> `403 forbidden`).
        let r_adm_sub = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .authorization_bearer(&admin1_token)
            .json(&json!({
                "topic_title": "Admin1 Own Talk",
                "speaker_share_slides": true
            }))
            .await;
        assert_eq!(r_adm_sub.status_code(), 201);
        let adm_sub_pid = json_body(&r_adm_sub.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        let _ = upload_active_pdf(
            &request,
            &http,
            &admin1_token,
            &adm_sub_pid,
            "admin-deck.pdf",
            "v1",
        )
        .await;
        let r_adm2_app = request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{adm_sub_pid}/approve"
            ))
            .authorization_bearer(&admin2_token)
            .json(&json!({}))
            .await;
        assert_eq!(r_adm2_app.status_code(), 200);

        let r_self_share = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{adm_sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({ "admin_share_slides_approved": true }))
            .await;
        assert_eq!(r_self_share.status_code(), 403, "self-approval must be 403");
        assert_eq!(json_body(&r_self_share.text())["error"], "forbidden");

        // `admin2` CAN approve `admin1`'s slide sharing!
        let r_peer_share = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{adm_sub_pid}/schedule"
            ))
            .authorization_bearer(&admin2_token)
            .json(&json!({ "admin_share_slides_approved": true }))
            .await;
        assert_eq!(r_peer_share.status_code(), 200);
        assert_eq!(
            json_body(&r_peer_share.text())["slides_shared_publicly"],
            true
        );

        // 5. Set valid schedule on `sub_pid` and test API-32 `409 session_schedule_out_of_bounds`.
        let _first_file = upload_active_pdf(
            &request,
            &http,
            &speaker_token,
            &sub_pid,
            "talk-v1.pdf",
            "deck-v1",
        )
        .await;
        let r_sched = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({
                "session_starts_at": fmt(slot_start),
                "session_ends_at": fmt(slot_end),
                "session_room": "  Auditorium A  ",
                "display_order": 5,
                "admin_share_slides_approved": true
            }))
            .await;
        assert_eq!(r_sched.status_code(), 200, "{}", r_sched.text());
        let sched_body = json_body(&r_sched.text());
        assert_eq!(sched_body["session_room"], "Auditorium A");
        assert_eq!(sched_body["display_order"], 5);
        assert_eq!(sched_body["admin_share_slides_approved"], true);
        assert_eq!(sched_body["slides_shared_publicly"], true);

        // API-32 narrowing `starts_at` past `slot_start` -> `409 session_schedule_out_of_bounds` (`out_of_bounds_count: 1`).
        let r_ev_narrow = request
            .patch(&format!("/api/v1/admin/events/{ev_pid}"))
            .authorization_bearer(&admin1_token)
            .json(&json!({
                "starts_at": fmt(slot_start + Duration::minutes(30)),
                "ends_at": fmt(base_end)
            }))
            .await;
        assert_eq!(r_ev_narrow.status_code(), 409, "{}", r_ev_narrow.text());
        let narrow_err = json_body(&r_ev_narrow.text());
        assert_eq!(narrow_err["error"], "session_schedule_out_of_bounds");
        assert_eq!(narrow_err["errors"]["out_of_bounds_count"], 1);

        // 6. ADR-022 bait-and-switch defense:
        // Replacing the slide file via API-26 + API-27 atomically resets `admin_share_slides_approved = false`!
        let second_file_pid = upload_active_pdf(
            &request,
            &http,
            &speaker_token,
            &sub_pid,
            "talk-v2.pdf",
            "deck-v2-swapped",
        )
        .await;
        let owner_after_swap = request
            .get(&format!("/api/v1/me/speaker-submissions/{sub_pid}"))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(owner_after_swap.status_code(), 200);
        let swap_body = json_body(&owner_after_swap.text());
        assert_eq!(swap_body["speaker_share_slides"], true);
        assert_eq!(
            swap_body["admin_share_slides_approved"], false,
            "replacement upload MUST reset admin_share_slides_approved to false"
        );
        assert_eq!(swap_body["slides_shared_publicly"], false);

        // Admin re-approves v2, then speaker deletes file via API-28 -> ALSO resets `admin_share_slides_approved = false`!
        let r_reapp = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({ "admin_share_slides_approved": true }))
            .await;
        assert_eq!(r_reapp.status_code(), 200);
        assert_eq!(json_body(&r_reapp.text())["slides_shared_publicly"], true);

        let r_del = request
            .delete(&format!(
                "/api/v1/me/speaker-submissions/{sub_pid}/files/{second_file_pid}"
            ))
            .authorization_bearer(&speaker_token)
            .await;
        assert_eq!(r_del.status_code(), 204);

        let owner_after_del = request
            .get(&format!("/api/v1/me/speaker-submissions/{sub_pid}"))
            .authorization_bearer(&speaker_token)
            .await;
        let del_body = json_body(&owner_after_del.text());
        assert_eq!(del_body["admin_share_slides_approved"], false);
        assert_eq!(del_body["slides_shared_publicly"], false);

        // Clearing schedule (`null`) works cleanly.
        let r_clear = request
            .patch(&format!(
                "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
            ))
            .authorization_bearer(&admin1_token)
            .json(&json!({
                "session_starts_at": null,
                "session_ends_at": null,
                "session_room": null
            }))
            .await;
        assert_eq!(r_clear.status_code(), 200);
        let clear_body = json_body(&r_clear.text());
        assert!(clear_body["session_starts_at"].is_null());
        assert!(clear_body["session_ends_at"].is_null());
        assert!(clear_body["session_room"].is_null());

        cleanup_submission_objects(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn api16_agenda_ordering_and_api75_confirmed_participant_slide_download_matrix() {
    let _guard = EnvGuard::minio_test();
    request::<App, _, _>(|request, ctx| async move {
        let http = reqwest::Client::new();
        let admin = create_admin(&ctx, "f2-prog-adm@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        let spk1 = create_user(&ctx, "f2-p-spk1@example.test", TEST_PASSWORD, true).await;
        let spk1_token = login(&request, &spk1.email, TEST_PASSWORD).await;
        let spk2 = create_user(&ctx, "f2-p-spk2@example.test", TEST_PASSWORD, true).await;
        let spk2_token = login(&request, &spk2.email, TEST_PASSWORD).await;
        let spk3 = create_user(&ctx, "f2-p-spk3@example.test", TEST_PASSWORD, true).await;
        let spk3_token = login(&request, &spk3.email, TEST_PASSWORD).await;

        let u_reg = create_user(&ctx, "f2-p-reg@example.test", TEST_PASSWORD, true).await;
        let reg_token = login(&request, &u_reg.email, TEST_PASSWORD).await;
        let u_pend = create_user(&ctx, "f2-p-pend@example.test", TEST_PASSWORD, true).await;
        let pend_token = login(&request, &u_pend.email, TEST_PASSWORD).await;
        let u_rej = create_user(&ctx, "f2-p-rej@example.test", TEST_PASSWORD, true).await;
        let rej_token = login(&request, &u_rej.email, TEST_PASSWORD).await;

        let ev_start = Utc::now() + Duration::hours(2);
        let ev_end = ev_start + Duration::hours(5);
        let fmt = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", &format!("'{}'", fmt(ev_start))),
                ("ends_at", &format!("'{}'", fmt(ev_end))),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let ev_id = row(&ctx, &ev_pid).await.id;

        for (uid, st) in [
            (u_reg.id, "'registered'"),
            (u_pend.id, "'pending'"),
            (u_rej.id, "'rejected'"),
        ] {
            execute(
                &ctx,
                &registration_insert_sql(ev_id, uid, &[("status", st)]),
                vec![],
            )
            .await;
        }

        // Submit & approve 3 talks:
        // - Talk 1 (`spk1`): unscheduled (`display_order = 2`), shared + approved + active PDF
        // - Talk 2 (`spk2`): scheduled at `ev_start + 2h` (`display_order = 10`)
        // - Talk 3 (`spk3`): scheduled at `ev_start + 1h` (`display_order = 1`)
        let mut sub_pids = Vec::new();
        for (tok, title, share) in [
            (&spk1_token, "Unscheduled Closing Q&A", true),
            (&spk2_token, "Afternoon Deep Dive", false),
            (&spk3_token, "Morning Keynote", false),
        ] {
            let r = request
                .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
                .authorization_bearer(tok)
                .json(&json!({
                    "topic_title": title,
                    "speaker_share_slides": share
                }))
                .await;
            assert_eq!(r.status_code(), 201);
            let pid = json_body(&r.text())["id"].as_str().unwrap().to_string();
            let app = request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{pid}/approve"
                ))
                .authorization_bearer(&admin_token)
                .json(&json!({}))
                .await;
            assert_eq!(app.status_code(), 200);
            sub_pids.push(pid);
        }
        let sub1 = &sub_pids[0];
        let sub2 = &sub_pids[1];
        let sub3 = &sub_pids[2];

        let file1_pid = upload_active_pdf(
            &request,
            &http,
            &spk1_token,
            sub1,
            "keynote-slides.pdf",
            "SHARED-PDF-CONTENT",
        )
        .await;
        let file1_row = SubmissionFileEntity::find()
            .filter(SubmissionFileColumn::Pid.eq(Uuid::parse_str(&file1_pid).unwrap()))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();

        // Schedule Talk 1 (unscheduled, display_order=2, admin_share_slides_approved=true), Talk 2 (+2h), Talk 3 (+1h).
        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub1}/schedule"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "display_order": 2,
                "admin_share_slides_approved": true
            }))
            .await
            .assert_status_ok();
        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub2}/schedule"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "session_starts_at": fmt(ev_start + Duration::hours(2)),
                "session_ends_at": fmt(ev_start + Duration::hours(3)),
                "session_room": "Room 202",
                "display_order": 10
            }))
            .await
            .assert_status_ok();
        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub3}/schedule"))
            .authorization_bearer(&admin_token)
            .json(&json!({
                "session_starts_at": fmt(ev_start + Duration::hours(1)),
                "session_ends_at": fmt(ev_start + Duration::hours(2)),
                "session_room": "Main Hall",
                "display_order": 1
            }))
            .await
            .assert_status_ok();

        // 1. BEFORE `event.starts_at`:
        // - Agenda order is Talk 3 (+1h), Talk 2 (+2h), Talk 1 (NULL starts_at LAST).
        // - `shared_slide` is `null` on API-16, and API-75 returns `409 slides_not_available` (`event_not_started`).
        let prog_before = request
            .get(&format!("/api/v1/events/{ev_pid}/program"))
            .authorization_bearer(&reg_token)
            .await;
        assert_eq!(prog_before.status_code(), 200);
        let items_before = json_body(&prog_before.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        let ordered_ids: Vec<&str> = items_before
            .iter()
            .map(|i| i["submission_id"].as_str().unwrap())
            .collect();
        assert_eq!(ordered_ids, vec![sub3.as_str(), sub2.as_str(), sub1.as_str()]);
        assert!(items_before[2]["shared_slide"].is_null());

        let dl_before = request
            .get(&format!(
                "/api/v1/events/{ev_pid}/program/{sub1}/slides/download-url"
            ))
            .authorization_bearer(&reg_token)
            .await;
        assert_eq!(dl_before.status_code(), 409, "{}", dl_before.text());
        let dl_before_body = json_body(&dl_before.text());
        assert_eq!(dl_before_body["error"], "slides_not_available");
        assert_eq!(dl_before_body["errors"]["reason"], "event_not_started");

        // 2. AT / AFTER `event.starts_at`: move `starts_at` into the past (`now() - 30m`).
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '30 minutes' WHERE id = $1",
            vec![ev_id.into()],
        )
        .await;

        // Guest on API-16: `shared_slide.can_download == false`, `Vary: Authorization`, zero `object_key` leak; API-75 -> 401.
        let prog_guest = request
            .get(&format!("/api/v1/events/{ev_pid}/program"))
            .await;
        assert_eq!(prog_guest.status_code(), 200);
        assert_eq!(
            prog_guest
                .maybe_header(VARY)
                .and_then(|v| v.to_str().ok().map(ToString::to_string))
                .as_deref(),
            Some("Authorization")
        );
        let guest_txt = prog_guest.text();
        assert!(!guest_txt.contains(&file1_row.object_key));
        let guest_slide = &json_body(&guest_txt)["data"][2]["shared_slide"];
        assert_eq!(guest_slide["original_filename"], "keynote-slides.pdf");
        assert_eq!(guest_slide["can_download"], false);

        let dl_guest = request
            .get(&format!(
                "/api/v1/events/{ev_pid}/program/{sub1}/slides/download-url"
            ))
            .await;
        assert_eq!(dl_guest.status_code(), 401);

        // Unconfirmed (`pending` & `rejected`) on API-16: `can_download == false` + `Cache-Control: private, no-store`; API-75 -> 403.
        for tok in [&pend_token, &rej_token] {
            let p = request
                .get(&format!("/api/v1/events/{ev_pid}/program"))
                .authorization_bearer(tok)
                .await;
            assert_eq!(p.status_code(), 200);
            assert_eq!(
                p.maybe_header(CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok().map(ToString::to_string))
                    .as_deref(),
                Some("private, no-store")
            );
            assert_eq!(
                json_body(&p.text())["data"][2]["shared_slide"]["can_download"],
                false
            );

            let dl = request
                .get(&format!(
                    "/api/v1/events/{ev_pid}/program/{sub1}/slides/download-url"
                ))
                .authorization_bearer(tok)
                .await;
            assert_eq!(dl.status_code(), 403);
        }

        // Confirmed (`attendee/registered`, `speaker/approved` peer `spk2`, and active `Admin`):
        // `can_download == true` on API-16 and `200 OK` (`Cache-Control: no-store`) with live MinIO presigned GET on API-75!
        for tok in [&reg_token, &spk2_token, &admin_token] {
            let p = request
                .get(&format!("/api/v1/events/{ev_pid}/program"))
                .authorization_bearer(tok)
                .await;
            assert_eq!(p.status_code(), 200);
            assert_eq!(
                p.maybe_header(CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok().map(ToString::to_string))
                    .as_deref(),
                Some("private, no-store")
            );
            assert_eq!(
                json_body(&p.text())["data"][2]["shared_slide"]["can_download"],
                true
            );

            let dl = request
                .get(&format!(
                    "/api/v1/events/{ev_pid}/program/{sub1}/slides/download-url"
                ))
                .authorization_bearer(tok)
                .await;
            assert_eq!(dl.status_code(), 200, "{}", dl.text());
            assert_eq!(
                dl.maybe_header(CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok().map(ToString::to_string))
                    .as_deref(),
                Some("no-store")
            );
            let dl_body = json_body(&dl.text());
            let presigned_url = dl_body["url"].as_str().unwrap();
            let fetched = http
                .get(presigned_url)
                .send()
                .await
                .expect("GET presigned URL");
            assert!(fetched.status().is_success());
            let pdf_text = fetched.text().await.unwrap();
            assert!(pdf_text.contains("SHARED-PDF-CONTENT"));
        }

        // Unshared talk (`sub2`) returns `409 slides_not_available` (`reason: "not_shared"`).
        let dl_unshared = request
            .get(&format!(
                "/api/v1/events/{ev_pid}/program/{sub2}/slides/download-url"
            ))
            .authorization_bearer(&reg_token)
            .await;
        assert_eq!(dl_unshared.status_code(), 409);
        assert_eq!(
            json_body(&dl_unshared.text())["errors"]["reason"],
            "not_shared"
        );

        // 3. `completed` event STILL allows confirmed participants to download shared slides!
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now(), ends_at = now() - interval '5 minutes' WHERE id = $1",
            vec![ev_id.into()],
        )
        .await;
        let dl_completed = request
            .get(&format!(
                "/api/v1/events/{ev_pid}/program/{sub1}/slides/download-url"
            ))
            .authorization_bearer(&reg_token)
            .await;
        assert_eq!(dl_completed.status_code(), 200);

        // 4. `cancelled` event hides `shared_slide` (`null`) on API-16 and returns `409` (`event_cancelled`) on API-75.
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', completed_at = NULL, cancelled_at = now(), cancellation_reason = 'storm' WHERE id = $1",
            vec![ev_id.into()],
        )
        .await;
        let prog_cancelled = request
            .get(&format!("/api/v1/events/{ev_pid}/program"))
            .authorization_bearer(&reg_token)
            .await;
        assert_eq!(prog_cancelled.status_code(), 200);
        assert!(json_body(&prog_cancelled.text())["data"][2]["shared_slide"].is_null());

        let dl_cancelled = request
            .get(&format!(
                "/api/v1/events/{ev_pid}/program/{sub1}/slides/download-url"
            ))
            .authorization_bearer(&reg_token)
            .await;
        assert_eq!(dl_cancelled.status_code(), 409);
        assert_eq!(
            json_body(&dl_cancelled.text())["errors"]["reason"],
            "event_cancelled"
        );

        cleanup_submission_objects(&ctx).await;
    })
    .await;
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn q45b_and_q61_program_filters_suspended_speakers_batches_avatars_and_protects_api75() {
    let _guard = EnvGuard::minio_test();
    request::<App, _, _>(|request, ctx| async move {
        use axum::http::{header, HeaderName, HeaderValue};
        use event_platform::models::_entities::user_avatars;
        use image::{codecs::png::PngEncoder, ColorType, ImageEncoder};
        use std::path::Path;

        let http = reqwest::Client::new();
        let admin = create_admin(&ctx, "f18-q45-adm@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;

        let s1 = create_user(&ctx, "f18-q45-s1@example.test", TEST_PASSWORD, true).await;
        let s1_token = login(&request, &s1.email, TEST_PASSWORD).await;
        let s2 = create_user(&ctx, "f18-q45-s2@example.test", TEST_PASSWORD, true).await;
        let s2_token = login(&request, &s2.email, TEST_PASSWORD).await;
        let s3 = create_user(&ctx, "f18-q45-s3@example.test", TEST_PASSWORD, true).await;
        let s3_token = login(&request, &s3.email, TEST_PASSWORD).await;
        let att = create_user(&ctx, "f18-q45-att@example.test", TEST_PASSWORD, true).await;
        let att_token = login(&request, &att.email, TEST_PASSWORD).await;

        // Upload avatar + profile defaults for s1.
        let mut rgb = vec![120u8; 64 * 64 * 3];
        rgb[0] = 240;
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&rgb, 64, 64, ColorType::Rgb8.into())
            .unwrap();
        let boundary = "----Q61AvatarBoundary";
        let mut mp = Vec::new();
        mp.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\nContent-Type: image/png\r\n\r\n"
            )
            .as_bytes(),
        );
        mp.extend_from_slice(&png);
        mp.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let av_resp = request
            .put("/api/v1/me/avatar")
            .add_header(
                header::AUTHORIZATION,
                HeaderValue::from_str(&format!("Bearer {s1_token}")).unwrap(),
            )
            .add_header(header::IF_MATCH, HeaderValue::from_static("\"avatar-0\""))
            .add_header(
                HeaderName::from_static("upload-attempt-id"),
                HeaderValue::from_str(&Uuid::new_v4().to_string()).unwrap(),
            )
            .content_type(&format!("multipart/form-data; boundary={boundary}"))
            .bytes(axum::body::Bytes::from(mp))
            .await;
        assert_eq!(av_resp.status_code(), 200, "{}", av_resp.text());
        let av_pid = json_body(&av_resp.text())["avatar"]["id"]
            .as_str()
            .unwrap()
            .to_string();

        request
            .patch("/api/v1/me")
            .authorization_bearer(&s1_token)
            .json(&json!({
                "headline": "Staff Engineer",
                "default_speaker_bio": "Fallback user default bio",
                "github_url": "https://github.com/staff-eng",
                "linkedin_url": "https://linkedin.com/in/staff-eng",
                "website_url": "https://staff.dev"
            }))
            .await
            .assert_status_ok();

        let fmt = |t: chrono::DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Secs, true);
        let now = Utc::now();
        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(3)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(4)))),
                ("max_speakers", "10"),
            ],
        )
        .await;
        let ev_row = row(&ctx, &ev_pid).await;

        // Second published event so s1 has another approved public talk even if `ev_pid` is cancelled.
        let ev_other = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", &format!("'{}'", fmt(now + Duration::days(9)))),
                ("ends_at", &format!("'{}'", fmt(now + Duration::days(10)))),
                ("max_speakers", "5"),
            ],
        )
        .await;
        let s1_other_sub = request
            .post(&format!("/api/v1/events/{ev_other}/speaker-submissions"))
            .authorization_bearer(&s1_token)
            .json(&json!({ "topic_title": "Other Conf Talk" }))
            .await
            .json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        request
            .post(&format!(
                "/api/v1/admin/speaker-submissions/{s1_other_sub}/approve"
            ))
            .authorization_bearer(&admin_token)
            .json(&json!({}))
            .await
            .assert_status_ok();

        execute(
            &ctx,
            &registration_insert_sql(ev_row.id, att.id, &[("status", "'registered'")]),
            vec![],
        )
        .await;

        // Submit s1 (no session bio -> falls back to user default bio), s3 (suspended later, display_order=2), s2 (display_order=3).
        let sub1 = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .authorization_bearer(&s1_token)
            .json(&json!({ "topic_title": "Talk 1" }))
            .await
            .json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let sub3 = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .authorization_bearer(&s3_token)
            .json(&json!({ "topic_title": "Talk 3 (Suspended)", "speaker_share_slides": true }))
            .await
            .json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();
        let sub2 = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .authorization_bearer(&s2_token)
            .json(&json!({ "topic_title": "Talk 2", "speaker_bio": "Session-specific bio" }))
            .await
            .json::<Value>()["id"]
            .as_str()
            .unwrap()
            .to_string();

        for (i, sub_pid) in [(&sub1, 1), (&sub3, 2), (&sub2, 3)].into_iter().map(|(s, o)| (o, s)) {
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_pid}/approve"
                ))
                .authorization_bearer(&admin_token)
                .json(&json!({}))
                .await
                .assert_status_ok();
            request
                .patch(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_pid}/schedule"
                ))
                .authorization_bearer(&admin_token)
                .json(&json!({
                    "display_order": i,
                    "admin_share_slides_approved": false
                }))
                .await
                .assert_status_ok();
        }
        let _f3 = upload_active_pdf(&request, &http, &s3_token, &sub3, "s3.pdf", "S3-PDF").await;
        request
            .patch(&format!("/api/v1/admin/speaker-submissions/{sub3}/schedule"))
            .authorization_bearer(&admin_token)
            .json(&json!({ "display_order": 2, "admin_share_slides_approved": true }))
            .await
            .assert_status_ok();

        // Start event and suspend s3.
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '1 hour', ends_at = now() + interval '5 hours' WHERE id = $1",
            vec![ev_row.id.into()],
        )
        .await;
        request
            .post(&format!("/api/v1/admin/users/{}/suspend", s3.pid))
            .authorization_bearer(&admin_token)
            .json(&json!({ "reason": "suspend in program" }))
            .await
            .assert_status_ok();

        // approved_speaker_count on events remains 3!
        assert_eq!(row(&ctx, &ev_pid).await.approved_speaker_count, 3);

        // Q45(b): SQL-level filtering before `fetch_page` -> page=1&page_size=2 returns BOTH active talks (s1, s2), total_items=2.
        let prog = request
            .get(&format!("/api/v1/events/{ev_pid}/program?page=1&page_size=2"))
            .await;
        assert_eq!(prog.status_code(), 200, "{}", prog.text());
        let prog_body = json_body(&prog.text());
        assert_eq!(prog_body["meta"]["total_items"], 2);
        let items = prog_body["data"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["submission_id"], sub1);
        assert_eq!(items[0]["speaker"]["headline"], "Staff Engineer");
        assert_eq!(items[0]["speaker"]["bio"], "Fallback user default bio");
        assert_eq!(
            items[0]["speaker"]["avatar_url"],
            format!("/api/v1/speakers/{}/avatar/{}", s1.pid, av_pid)
        );
        assert_eq!(items[0]["speaker"]["github_url"], "https://github.com/staff-eng");
        assert_eq!(items[0]["speaker"]["has_portfolio"], true);

        assert_eq!(items[1]["submission_id"], sub2);
        assert_eq!(items[1]["speaker"]["bio"], "Session-specific bio");
        assert!(items[1]["speaker"]["avatar_url"].is_null());
        assert_eq!(items[1]["speaker"]["has_portfolio"], true);

        // API-75 fails with 404 when the speaker (`s3`) is suspended!
        for tok in [&att_token, &admin_token] {
            let dl_susp = request
                .get(&format!(
                    "/api/v1/events/{ev_pid}/program/{sub3}/slides/download-url"
                ))
                .authorization_bearer(tok)
                .await;
            assert_eq!(dl_susp.status_code(), 404, "{}", dl_susp.text());
        }

        // On Cancelled event, `has_portfolio` is true only for s1 (has talk on `ev_other`), false for s2.
        execute(
            &ctx,
            "UPDATE events SET status = 'cancelled', cancelled_at = now(), cancellation_reason = 'Cancelled for program test' WHERE id = $1",
            vec![ev_row.id.into()],
        )
        .await;
        let prog_canc = json_body(
            &request
                .get(&format!("/api/v1/events/{ev_pid}/program"))
                .await
                .text(),
        );
        assert_eq!(prog_canc["data"][0]["speaker"]["has_portfolio"], true);
        assert_eq!(prog_canc["data"][1]["speaker"]["has_portfolio"], false);

        for r in user_avatars::Entity::find()
            .filter(user_avatars::Column::UserId.eq(s1.id))
            .all(&ctx.db)
            .await
            .unwrap_or_default()
        {
            if let Some(key) = r.object_key {
                let _ = ctx.storage.delete(Path::new(&key)).await;
            }
        }
        cleanup_submission_objects(&ctx).await;
    })
    .await;
}
