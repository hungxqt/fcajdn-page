//! Integration tests for Finding 6:
//! Vietnamese NFC / NFD / unaccented search (`f_vn_fold` + `parse_vn_search_patterns`) and
//! cross-program discovery across public events, admin events, admin users, waitlist,
//! event attendees, and admin registrations.

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{create_admin, create_user, insert_event, login, TEST_PASSWORD};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn pct_encode(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[tokio::test]
#[serial]
async fn f6_vietnamese_search_nfc_nfd_unaccented_and_speaker_discovery_across_surfaces() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "vn-admin@example.test").await;
        let admin_tok = login(&request, &admin.email, TEST_PASSWORD).await;

        let spk_approved = create_user(&ctx, "hung.vn@example.test", TEST_PASSWORD, true).await;
        let spk_approved_tok = login(&request, &spk_approved.email, TEST_PASSWORD).await;
        let _ = request
            .patch("/api/v1/me")
            .authorization_bearer(&spk_approved_tok)
            .json(&json!({ "name": "Nguyễn Văn Hùng" }))
            .await;

        let spk_pending = create_user(&ctx, "pending.vn@example.test", TEST_PASSWORD, true).await;
        let spk_pending_tok = login(&request, &spk_pending.email, TEST_PASSWORD).await;

        let attendee_confirmed =
            create_user(&ctx, "mai.vn@example.test", TEST_PASSWORD, true).await;
        let attendee_confirmed_tok =
            login(&request, &attendee_confirmed.email, TEST_PASSWORD).await;
        let _ = request
            .patch("/api/v1/me")
            .authorization_bearer(&attendee_confirmed_tok)
            .json(&json!({ "name": "Trần Thị Mai" }))
            .await;

        let attendee_pending = create_user(&ctx, "bao.vn@example.test", TEST_PASSWORD, true).await;
        let attendee_pending_tok = login(&request, &attendee_pending.email, TEST_PASSWORD).await;
        let _ = request
            .patch("/api/v1/me")
            .authorization_bearer(&attendee_pending_tok)
            .json(&json!({ "name": "Lê Quốc Bảo" }))
            .await;

        // Hybrid published event with capacity 1, speaker apps enabled, secret online_url.
        let ev_a_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Hội thảo Rust Việt Nam'"),
                ("location_type", "'hybrid'"),
                ("venue_name", "'Nhà hát Lớn Hà Nội'"),
                ("venue_address", "'1 Tràng Tiền'"),
                ("online_url", "'https://secret-meet.example.test/vn'"),
                ("capacity", "1"),
                ("max_speakers", "5"),
                ("starts_at", "now() + interval '10 days'"),
                ("ends_at", "now() + interval '10 days 3 hours'"),
            ],
        )
        .await;

        // Unrelated published event in district Ba Dinh (`Đ` folding check).
        let ev_b_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Gặp mặt Cuối Năm'"),
                ("location_type", "'in_person'"),
                ("venue_name", "'Quận Ba Đình'"),
                ("venue_address", "'2 Hùng Vương'"),
                ("capacity", "20"),
                ("starts_at", "now() + interval '12 days'"),
                ("ends_at", "now() + interval '12 days 2 hours'"),
            ],
        )
        .await;

        // Draft event only visible in admin listing.
        let ev_draft_pid =
            insert_event(&ctx, admin.id, "draft", &[("title", "'Sự kiện Đang Soạn'")]).await;

        // Submit & approve speaker on Event A; keep second submission pending.
        let sub_ok = request
            .post(&format!("/api/v1/events/{ev_a_pid}/speaker-submissions"))
            .authorization_bearer(&spk_approved_tok)
            .json(&json!({
                "topic_title": "Lập trình bất đồng bộ với Tokio",
                "tags": ["Hiệu năng", "Mạng lưới"]
            }))
            .await;
        assert_eq!(sub_ok.status_code(), 201, "{}", sub_ok.text());
        let sub_ok_pid = json_body(&sub_ok.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/speaker-submissions/{sub_ok_pid}/approve"
                ))
                .authorization_bearer(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        let sub_pend = request
            .post(&format!("/api/v1/events/{ev_a_pid}/speaker-submissions"))
            .authorization_bearer(&spk_pending_tok)
            .json(&json!({
                "topic_title": "Chủ đề chưa duyệt"
            }))
            .await;
        assert_eq!(sub_pend.status_code(), 201, "{}", sub_pend.text());

        // Seat Mai as approved attendee (fills capacity=1), put Bao as pending application, Hung waitlisted.
        let reg_mai = request
            .post(&format!("/api/v1/events/{ev_a_pid}/registrations"))
            .authorization_bearer(&attendee_confirmed_tok)
            .json(&json!({ "reason": "Attending Rust session" }))
            .await;
        assert_eq!(reg_mai.status_code(), 201, "{}", reg_mai.text());
        let reg_mai_id = json_body(&reg_mai.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let reg_bao = request
            .post(&format!("/api/v1/events/{ev_a_pid}/registrations"))
            .authorization_bearer(&attendee_pending_tok)
            .json(&json!({ "reason": "Pending attendee request" }))
            .await;
        assert_eq!(reg_bao.status_code(), 201, "{}", reg_bao.text());

        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{reg_mai_id}/approve"))
                .authorization_bearer(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );

        // 1. Validation: < 2 base chars (including NFD "a\u{0301}") rejected with 400 validation_failed.
        for bad_q in ["a", "a\u{0301}"] {
            let r = request
                .get(&format!("/api/v1/events?q={}", pct_encode(bad_q)))
                .await;
            assert_eq!(r.status_code(), 400, "bad_q={bad_q:?}: {}", r.text());
            assert_eq!(json_body(&r.text())["error"], "validation_failed");
        }

        // Wildcard characters are literalized (never act as match-all LIKE).
        let wildcard_res = request
            .get(&format!("/api/v1/events?q={}", pct_encode("%%__")))
            .await;
        assert_eq!(wildcard_res.status_code(), 200);
        assert_eq!(json_body(&wildcard_res.text())["data"], json!([]));

        // 2. Public events search across title (unaccented/NFC/NFD), venue, approved topic/tag/speaker name.
        let nfd_title = "Ho\u{0323}\u{0302}i tha\u{0309}o";
        for query in [
            "hoi thao",
            "HỘI THẢO",
            nfd_title,
            "nha hat lon",
            "bat dong bo",
            "hieu nang",
            "van hung",
        ] {
            let r = request
                .get(&format!("/api/v1/events?q={}", pct_encode(query)))
                .await;
            assert_eq!(r.status_code(), 200, "query={query}: {}", r.text());
            let data = json_body(&r.text())["data"].as_array().unwrap().clone();
            assert_eq!(data.len(), 1, "query={query}: {data:?}");
            assert_eq!(data[0]["id"], ev_a_pid);
            // Guest must never receive secret hybrid online_url via discovery.
            assert!(data[0]["location"]["online_url"].is_null());
        }

        // Đ -> d check matches Event B only.
        let ev_b_res = request
            .get(&format!("/api/v1/events?q={}", pct_encode("ba dinh")))
            .await;
        assert_eq!(ev_b_res.status_code(), 200);
        let ev_b_data = json_body(&ev_b_res.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(ev_b_data.len(), 1);
        assert_eq!(ev_b_data[0]["id"], ev_b_pid);

        // Unapproved pending speaker submission MUST NOT leak into public search.
        let leak_check = request
            .get(&format!("/api/v1/events?q={}", pct_encode("chua duyet")))
            .await;
        assert_eq!(leak_check.status_code(), 200);
        assert_eq!(json_body(&leak_check.text())["data"], json!([]));

        // 3. Admin events search sees draft events and approved speaker matches.
        let adm_draft = request
            .get(&format!(
                "/api/v1/admin/events?q={}",
                pct_encode("dang soan")
            ))
            .authorization_bearer(&admin_tok)
            .await;
        assert_eq!(adm_draft.status_code(), 200);
        let adm_draft_data = json_body(&adm_draft.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(adm_draft_data.len(), 1);
        assert_eq!(adm_draft_data[0]["id"], ev_draft_pid);

        let adm_spk = request
            .get(&format!(
                "/api/v1/admin/events?q={}",
                pct_encode("mang luoi")
            ))
            .authorization_bearer(&admin_tok)
            .await;
        assert_eq!(adm_spk.status_code(), 200);
        assert_eq!(json_body(&adm_spk.text())["data"][0]["id"], ev_a_pid);

        // 4. Admin users search matches folded Vietnamese name & raw email.
        for uq in ["van hung", "hung.vn@"] {
            let ur = request
                .get(&format!("/api/v1/admin/users?q={}", pct_encode(uq)))
                .authorization_bearer(&admin_tok)
                .await;
            assert_eq!(ur.status_code(), 200);
            let udata = json_body(&ur.text())["data"].as_array().unwrap().clone();
            assert_eq!(udata.len(), 1, "uq={uq}: {udata:?}");
            assert_eq!(udata[0]["id"], spk_approved.pid.to_string());
        }

        // 5. Admin waitlist search matches applicant name & event title.
        //    Seed on a separate full event after public event discovery checks above so `spk_approved`
        //    does not conflict with their approved speaker participation on `ev_a_pid`.
        let wait_filler = create_user(&ctx, "filler.vn@example.test", TEST_PASSWORD, true).await;
        let wait_filler_tok = login(&request, &wait_filler.email, TEST_PASSWORD).await;
        let ev_wait_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Hội thảo WebAssembly'"),
                ("location_type", "'in_person'"),
                ("venue_name", "'Hà Nội'"),
                ("venue_address", "'3 Lê Duẩn'"),
                ("capacity", "1"),
                ("starts_at", "now() + interval '15 days'"),
                ("ends_at", "now() + interval '15 days 2 hours'"),
            ],
        )
        .await;
        let fill_res = request
            .post(&format!("/api/v1/events/{ev_wait_pid}/registrations"))
            .authorization_bearer(&wait_filler_tok)
            .json(&json!({ "reason": "Filling waitlist test event" }))
            .await;
        assert_eq!(fill_res.status_code(), 201, "{}", fill_res.text());
        let fill_id = json_body(&fill_res.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{fill_id}/approve"))
                .authorization_bearer(&admin_tok)
                .json(&json!({}))
                .await
                .status_code(),
            200
        );
        let wait_hung = request
            .post(&format!("/api/v1/events/{ev_wait_pid}/waitlist"))
            .authorization_bearer(&spk_approved_tok)
            .json(&json!({ "reason": "Also joining waitlist" }))
            .await;
        assert_eq!(wait_hung.status_code(), 201, "{}", wait_hung.text());

        for wq in ["van hung", "hoi thao"] {
            let wr = request
                .get(&format!("/api/v1/admin/waitlist?q={}", pct_encode(wq)))
                .authorization_bearer(&admin_tok)
                .await;
            assert_eq!(wr.status_code(), 200);
            let wdata = json_body(&wr.text())["data"].as_array().unwrap().clone();
            assert_eq!(wdata.len(), 1, "wq={wq}: {wdata:?}");
        }

        // 6. Event attendees search filters data by `q` while preserving unfiltered `summary`.
        let att_reg_res = request
            .get(&format!(
                "/api/v1/admin/events/{ev_a_pid}/registrations?q={}",
                pct_encode("thi mai")
            ))
            .authorization_bearer(&admin_tok)
            .await;
        assert_eq!(att_reg_res.status_code(), 200, "{}", att_reg_res.text());
        let att_reg_json = json_body(&att_reg_res.text());
        assert_eq!(
            att_reg_json["data"].as_array().unwrap().len(),
            1,
            "{att_reg_json}"
        );
        assert_eq!(
            att_reg_json["data"][0]["attendee"]["id"],
            attendee_confirmed.pid.to_string()
        );

        let att_res = request
            .get(&format!(
                "/api/v1/admin/events/{ev_a_pid}/registrations?status=pending&q={}",
                pct_encode("quoc bao")
            ))
            .authorization_bearer(&admin_tok)
            .await;
        assert_eq!(att_res.status_code(), 200, "{}", att_res.text());
        let att_json = json_body(&att_res.text());
        let att_data = att_json["data"].as_array().unwrap();
        assert_eq!(att_data.len(), 1, "{att_json}");
        assert_eq!(
            att_data[0]["attendee"]["id"],
            attendee_pending.pid.to_string()
        );
        assert_eq!(att_json["summary"]["registered"], 1);
        assert_eq!(att_json["summary"]["pending"], 1);

        // 7. Admin registrations global search matches folded attendee name & event title.
        let reg_q = request
            .get(&format!(
                "/api/v1/admin/registrations?q={}",
                pct_encode("quoc bao")
            ))
            .authorization_bearer(&admin_tok)
            .await;
        assert_eq!(reg_q.status_code(), 200, "{}", reg_q.text());
        let reg_data = json_body(&reg_q.text())["data"].as_array().unwrap().clone();
        assert_eq!(reg_data.len(), 1, "{reg_data:?}");
        assert_eq!(
            reg_data[0]["applicant"]["id"],
            attendee_pending.pid.to_string()
        );

        // 8. Admin speaker submissions queue search matches topic_title, tags, speaker name & event title across NFC/NFD/unaccented.
        for sq in ["lap trinh bat dong bo", "hieu nang", "van hung", "hoi thao"] {
            let sr = request
                .get(&format!(
                    "/api/v1/admin/speaker-submissions?q={}",
                    pct_encode(sq)
                ))
                .authorization_bearer(&admin_tok)
                .await;
            assert_eq!(sr.status_code(), 200, "sq={sq}: {}", sr.text());
            let sdata = json_body(&sr.text())["data"].as_array().unwrap().clone();
            assert!(
                sdata.iter().any(|item| item["id"] == sub_ok_pid),
                "sq={sq} did not return approved submission: {sdata:?}"
            );
        }
        let sp_pend_q = request
            .get(&format!(
                "/api/v1/admin/speaker-submissions?q={}",
                pct_encode("chua duyet")
            ))
            .authorization_bearer(&admin_tok)
            .await;
        assert_eq!(sp_pend_q.status_code(), 200);
        let sp_pend_data = json_body(&sp_pend_q.text())["data"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(sp_pend_data.len(), 1);
        assert_eq!(sp_pend_data[0]["topic_title"], "Chủ đề chưa duyệt");
    })
    .await;
}
