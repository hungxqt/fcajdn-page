//! D04 comparisons use the same tracked registrations as Attendance history.
use event_platform::{app::App, models::event_check_ins::CheckInMethod};
use loco_rs::{testing::prelude::*, TestServer};
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use super::admin_user_attendance::seed_tracked_participation;
use crate::support::{
    create_admin, create_session_for_user, create_user, execute, insert_event,
    registration_insert_sql, row, TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const PATH: &str = "/api/v1/admin/attendee-overlap";

async fn get(server: &TestServer, session: &TestSession, params: &str, status: u16) -> Value {
    let resp = server
        .get(&format!("{PATH}?{params}"))
        .with_session(session)
        .await;
    assert_eq!(resp.status_code(), status, "{params}: {}", resp.text());
    assert_eq!(resp.header("cache-control"), "no-store");
    resp.json()
}

#[tokio::test]
#[serial]
async fn only_global_admin_can_compare_two_distinct_eligible_events() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "overlap-admin@example.test").await;
        let session = create_session_for_user(&ctx, &admin).await;
        let a = insert_event(&ctx, admin.id, "published", &[]).await;
        let b = insert_event(&ctx, admin.id, "published", &[]).await;
        let pair = format!("event_a={a}&event_b={b}");

        let anon = request.get(&format!("{PATH}?{pair}")).await;
        assert_eq!(anon.status_code(), 401);
        assert_eq!(anon.header("cache-control"), "no-store");
        let user = create_user(&ctx, "overlap-staff@example.test", TEST_PASSWORD, true).await;
        let scoped = create_session_for_user(&ctx, &user).await;
        get(&request, &scoped, &pair, 403).await;
        for event in [&a, &b] {
            let assign = request.post(&format!("/api/v1/admin/events/{event}/staff"))
                .with_session(&session)
                .json(&json!({"user_id":user.pid, "staff_role":"co_organizer"}))
                .await;
            assert_eq!(assign.status_code(), 201, "{}", assign.text());
            get(&request, &scoped, &pair, 403).await;
        }

        for params in [
            format!("event_a={a}"),
            format!("event_a={a}&event_b=oops"),
            format!("event_a={a}&event_b={a}"),
            format!("{pair}&basis=rsvp"),
            format!("{pair}&segment=all"),
            format!("{pair}&page=0"),
            format!("{pair}&page=1000001"),
            format!("{pair}&page_size=0"),
            format!("{pair}&page_size=101"),
            format!("{pair}&page=1&page=2"),
            format!("{pair}&event_c={b}"),
        ] {
            get(&request, &session, &params, 400).await;
        }
        for invalid in [
            Uuid::new_v4().to_string(),
            insert_event(&ctx, admin.id, "draft", &[]).await,
            insert_event(&ctx, admin.id, "cancelled", &[]).await,
        ] {
            get(&request, &session, &format!("event_a={invalid}&event_b={b}"), 404).await;
        }
        let empty = get(&request, &session, &pair, 200).await;
        assert_eq!(empty["data"], json!([]));
        assert_eq!(empty["meta"], json!({"page":1,"page_size":20,"total_pages":0,"total_items":0}));
        assert_eq!(empty["summary"], json!({"a_total":0,"b_total":0,"both":0,"a_only":0,"b_only":0}));
        assert_eq!(empty["events"]["a"]["has_check_ins"], false);

        execute(&ctx, "INSERT INTO email_ownership_policies
            (id, require_email_ownership_for_password_reset, require_email_ownership_for_event_emails, require_mfa_for_admins)
            VALUES (1, true, true, true) ON CONFLICT (id) DO UPDATE SET require_mfa_for_admins = true", vec![]).await;
        let blocked = get(&request, &session, &pair, 403).await;
        assert_eq!(blocked["error"], "admin_mfa_enrollment_required");
    }).await;
}

#[tokio::test]
#[serial]
async fn compares_attendees_by_person_across_live_and_completed_events() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "overlap-admin@example.test").await;
        let session = create_session_for_user(&ctx, &admin).await;
        let a = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() - interval '1 hour'"),
                ("ends_at", "now() + interval '1 hour'"),
            ],
        )
        .await;
        let b = insert_event(&ctx, admin.id, "completed", &[]).await;
        let aid = row(&ctx, &a).await.id;
        let bid = row(&ctx, &b).await.id;
        let pair = format!("event_a={a}&event_b={b}");
        let both = create_user(&ctx, "both-unique@example.test", TEST_PASSWORD, true).await;
        let left = create_user(&ctx, "left-unique@example.test", TEST_PASSWORD, true).await;
        let right = create_user(&ctx, "right-unique@example.test", TEST_PASSWORD, true).await;
        let excluded = create_user(&ctx, "excluded@example.test", TEST_PASSWORD, true).await;

        // Prior attempts, a speaker-only check-in, and an inactive registration never qualify.
        for (user_id, overrides) in [
            (
                both.id,
                vec![("status", "'cancelled'"), ("cancelled_at", "now()")],
            ),
            (
                excluded.id,
                vec![
                    ("status", "'revoked'"),
                    ("cancelled_at", "now()"),
                    ("cancelled_by", "'admin'"),
                    ("cancelled_from_status", "'registered'"),
                    ("cancel_reason", "'private'"),
                ],
            ),
            (excluded.id, vec![("status", "'rejected'")]),
            (excluded.id, vec![("status", "'pending'")]),
        ] {
            execute(
                &ctx,
                &registration_insert_sql(aid, user_id, &overrides),
                vec![],
            )
            .await;
        }
        let live = Some((admin.id, CheckInMethod::Manual, -10));
        let past = Some((admin.id, CheckInMethod::Qr, -4300));
        seed_tracked_participation(&ctx, bid, excluded.id, "speaker", past).await;
        seed_tracked_participation(&ctx, aid, both.id, "attendee", live).await;
        seed_tracked_participation(&ctx, aid, left.id, "attendee", live).await;
        seed_tracked_participation(&ctx, bid, left.id, "attendee", None).await;
        execute(
            &ctx,
            "UPDATE event_participations SET reconfirmation_status='confirmed'
            WHERE event_id=$1 AND user_id=$2",
            vec![bid.into(), left.id.into()],
        )
        .await;
        let registered = format!("{pair}&basis=registered");
        let before = get(&request, &session, &registered, 200).await;
        assert_eq!(before["events"]["b"]["has_check_ins"], false);
        assert_eq!(before["summary"]["b_total"], 1);

        seed_tracked_participation(&ctx, bid, both.id, "attendee", past).await;
        seed_tracked_participation(&ctx, bid, right.id, "attendee", past).await;
        let default_result = get(&request, &session, &pair, 200).await;
        let registered_result = get(&request, &session, &registered, 200).await;
        assert_eq!(default_result, registered_result);
        assert_eq!(
            default_result["summary"],
            json!({"a_total":2,"b_total":3,"both":2,"a_only":0,"b_only":1})
        );

        let checked_in = format!("{pair}&basis=checked_in");
        let result = get(&request, &session, &checked_in, 200).await;
        assert_eq!(result["events"]["a"]["id"], a);
        assert_eq!(result["events"]["a"]["status"], "published");
        assert_eq!(result["events"]["b"]["status"], "completed");
        assert_eq!(result["events"]["b"]["has_check_ins"], true);
        assert_eq!(
            result["summary"],
            json!({"a_total":2,"b_total":2,"both":1,"a_only":1,"b_only":1})
        );
        assert_eq!(
            result["data"],
            json!([{"id": both.pid,"name":both.name,"masked_email":"b***@example.test"}])
        );
        assert!(!result.to_string().contains(&both.email));

        for (params, pid) in [
            (format!("{checked_in}&segment=a_only"), left.pid),
            (format!("{checked_in}&segment=b_only"), right.pid),
            (
                format!("event_a={b}&event_b={a}&segment=a_only&basis=checked_in"),
                right.pid,
            ),
        ] {
            let segment = get(&request, &session, &params, 200).await;
            assert_eq!(segment["data"][0]["id"], pid.to_string());
            assert_eq!(segment["meta"]["total_items"], 1);
        }

        // All fixtures share a display name. The public UUID breaks pagination ties.
        let mut ids = [both.pid, left.pid];
        ids.sort();
        for (page, id) in [(1, Some(ids[0])), (2, Some(ids[1])), (3, None)] {
            let params = format!("{registered}&segment=both&page={page}&page_size=1");
            let response = get(&request, &session, &params, 200).await;
            assert_eq!(
                response["summary"],
                json!({"a_total":2,"b_total":3,"both":2,"a_only":0,"b_only":1})
            );
            assert_eq!(
                response["meta"],
                json!({"page":page,"page_size":1,"total_pages":2,"total_items":2})
            );
            if let Some(pid) = id {
                assert_eq!(response["data"][0]["id"], pid.to_string());
                assert_eq!(response["data"].as_array().unwrap().len(), 1);
            } else {
                assert_eq!(response["data"], json!([]));
            }
        }
    })
    .await;
}
