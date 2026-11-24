//! Admin-entered event agenda:
//! - `GET`/`PUT /api/v1/admin/events/{event_id}/agenda` (admin only, whole-list replace)
//! - `GET /api/v1/events/{event_id}/agenda` (public, drafts are `404`)

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use event_platform::app::App;
use loco_rs::{testing::prelude::*, TestServer};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, TestRequestSessionExt, TestSession,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

fn fmt(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

async fn put_agenda(
    request: &TestServer,
    token: &TestSession,
    pid: &str,
    body: &Value,
) -> (u16, Value) {
    let res = request
        .put(&format!("/api/v1/admin/events/{pid}/agenda"))
        .with_session(token)
        .json(body)
        .await;
    (res.status_code().as_u16(), json_body(&res.text()))
}

async fn get_json(request: &TestServer, path: &str, token: Option<&TestSession>) -> (u16, Value) {
    let mut builder = request.get(path);
    if let Some(token) = token {
        builder = builder.with_session(token);
    }
    let res = builder.await;
    (res.status_code().as_u16(), json_body(&res.text()))
}

#[tokio::test]
#[serial]
#[allow(clippy::too_many_lines)]
async fn admin_replaces_agenda_and_public_reads_it_in_time_order() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "agenda-admin@example.test").await;
        let admin_token = login(&request, &admin.email, TEST_PASSWORD).await;
        let user = create_user(&ctx, "agenda-user@example.test", TEST_PASSWORD, true).await;
        let user_token = login(&request, &user.email, TEST_PASSWORD).await;

        let start = Utc::now() + Duration::days(3);
        let end = start + Duration::hours(4);
        let start_sql = format!("'{}'", fmt(start));
        let end_sql = format!("'{}'", fmt(end));
        let pid = insert_event(
            &ctx,
            admin.id,
            "draft",
            &[("starts_at", &start_sql), ("ends_at", &end_sql)],
        )
        .await;

        let body = json!({ "items": [
            {
                "starts_at": fmt(start + Duration::minutes(30)),
                "ends_at": fmt(start + Duration::minutes(45)),
                "title": "  Opening  ",
                "speaker_name": "FCAJ Team",
                "room": "",
            },
            {
                "starts_at": fmt(start),
                "ends_at": fmt(start + Duration::minutes(30)),
                "title": "Check-in",
                "description": "Pick up your badge.",
            },
        ]});

        // Only admins write or read the admin agenda.
        let (status, _) = put_agenda(&request, &user_token, &pid, &body).await;
        assert_eq!(status, 403);
        let (status, _) = get_json(
            &request,
            &format!("/api/v1/admin/events/{pid}/agenda"),
            Some(&user_token),
        )
        .await;
        assert_eq!(status, 403);

        let (status, saved) = put_agenda(&request, &admin_token, &pid, &body).await;
        assert_eq!(status, 200, "{saved}");
        let items = saved["data"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["title"], "Check-in");
        assert_eq!(items[0]["description"], "Pick up your badge.");
        assert_eq!(items[1]["title"], "Opening");
        assert_eq!(items[1]["speaker_name"], "FCAJ Team");
        assert_eq!(items[1]["room"], Value::Null);

        // A draft has no public agenda.
        let (status, _) = get_json(&request, &format!("/api/v1/events/{pid}/agenda"), None).await;
        assert_eq!(status, 404);

        execute(
            &ctx,
            &format!(
                "UPDATE events SET status = 'published', published_at = now() WHERE pid = '{pid}'"
            ),
            vec![],
        )
        .await;
        let (status, public) =
            get_json(&request, &format!("/api/v1/events/{pid}/agenda"), None).await;
        assert_eq!(status, 200, "{public}");
        assert_eq!(public["data"], saved["data"]);

        // Saving again replaces the list; an empty list clears it.
        let (status, cleared) =
            put_agenda(&request, &admin_token, &pid, &json!({ "items": [] })).await;
        assert_eq!(status, 200, "{cleared}");
        assert_eq!(cleared["data"], json!([]));
        let (_, admin_view) = get_json(
            &request,
            &format!("/api/v1/admin/events/{pid}/agenda"),
            Some(&admin_token),
        )
        .await;
        assert_eq!(admin_view["data"], json!([]));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn agenda_validation_and_state_rules() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "agenda-admin2@example.test").await;
        let token = login(&request, &admin.email, TEST_PASSWORD).await;

        let start = Utc::now() + Duration::days(3);
        let end = start + Duration::hours(2);
        let start_sql = format!("'{}'", fmt(start));
        let end_sql = format!("'{}'", fmt(end));
        let pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("starts_at", &start_sql), ("ends_at", &end_sql)],
        )
        .await;

        let (status, body) = put_agenda(
            &request,
            &token,
            &pid,
            &json!({ "items": [
                { "starts_at": fmt(start), "ends_at": fmt(start + Duration::minutes(10)), "title": "Ok" },
                { "starts_at": fmt(start + Duration::minutes(20)), "ends_at": fmt(start + Duration::minutes(10)), "title": "" },
                { "starts_at": fmt(start - Duration::hours(1)), "ends_at": fmt(start), "title": "Too early" },
            ]}),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        let errors = &body["errors"];
        assert!(errors.get("items.1.title").is_some(), "{body}");
        assert!(errors.get("items.1.ends_at").is_some(), "{body}");
        assert!(errors.get("items.2.starts_at").is_some(), "{body}");

        // A rejected save writes nothing.
        let (_, current) = get_json(
            &request,
            &format!("/api/v1/admin/events/{pid}/agenda"),
            Some(&token),
        )
        .await;
        assert_eq!(current["data"], json!([]));

        let cancelled = insert_event(&ctx, admin.id, "cancelled", &[]).await;
        let (status, body) = put_agenda(&request, &token, &cancelled, &json!({ "items": [] })).await;
        assert_eq!(status, 409, "{body}");

        let (status, _) = put_agenda(
            &request,
            &token,
            "00000000-0000-0000-0000-000000000000",
            &json!({ "items": [] }),
        )
        .await;
        assert_eq!(status, 404);
    })
    .await;
}
