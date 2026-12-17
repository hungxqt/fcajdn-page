//! Per-event feature switches after publish and the live interaction window.
//!
//! Regression suite for the feature-flag audit:
//! - `false` survives create and publish, and a PATCH that names one switch leaves the others alone;
//! - switches stay editable on a published event (no unpublish) and the endpoints enforce them;
//! - turning a switch off keeps existing data; turning it back on reuses that data;
//! - Q&A, reactions, presence and poll votes accept input only from check-in opening (2 hours
//!   before the start) until the event ends, whatever the switches say;
//! - completed and cancelled events refuse setting changes, and only admins may change them.

use event_platform::app::App;
use loco_rs::{testing::prelude::*, TestServer};
use serde_json::{json, Map, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, row, valid_event_body,
    TestRequestSessionExt, TestSession, TEST_PASSWORD,
};

const ADMIN_EVENTS: &str = "/api/v1/admin/events";

fn json_body(text: &str) -> Value {
    if text.is_empty() {
        return Value::Null;
    }
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn post_json(
    request: &TestServer,
    session: &TestSession,
    path: &str,
    body: &Value,
) -> (u16, Value) {
    let response = request.post(path).with_session(session).json(body).await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn post_empty(request: &TestServer, session: &TestSession, path: &str) -> (u16, Value) {
    let response = request.post(path).with_session(session).await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn patch_event(
    request: &TestServer,
    session: &TestSession,
    id: &str,
    body: &Value,
) -> (u16, Value) {
    let response = request
        .patch(&format!("{ADMIN_EVENTS}/{id}"))
        .with_session(session)
        .json(body)
        .await;
    (response.status_code().as_u16(), json_body(&response.text()))
}

async fn get_json(request: &TestServer, session: Option<&TestSession>, path: &str) -> Value {
    let builder = request.get(path);
    let response = match session {
        Some(session) => builder.with_session(session).await,
        None => builder.await,
    };
    assert_eq!(response.status_code(), 200, "{path}: {}", response.text());
    json_body(&response.text())
}

/// The event switches as one object, from an `EventView` or `AdminEventView` body.
fn flag_state(view: &Value) -> Value {
    json!({
        "qa_enabled": view["qa_enabled"],
        "qa_require_check_in": view["qa_require_check_in"],
        "live_engagement_enabled": view["live_engagement_enabled"],
        "networking_directory_enabled": view["networking_directory_enabled"],
        "speaker_applications_enabled": view["speaker_application_window"]["enabled"],
    })
}

fn single_field(field: &str, value: bool) -> Value {
    let mut body = Map::new();
    body.insert(field.to_string(), Value::Bool(value));
    Value::Object(body)
}

fn error_code(body: &Value) -> &str {
    body["error"].as_str().unwrap_or_default()
}

fn error_reason(body: &Value) -> &str {
    body["errors"]["reason"].as_str().unwrap_or_default()
}

async fn ask(request: &TestServer, session: &TestSession, event: &str, text: &str) -> (u16, Value) {
    post_json(
        request,
        session,
        &format!("/api/v1/events/{event}/questions"),
        &json!({ "body": text, "is_anonymous": false }),
    )
    .await
}

async fn react(request: &TestServer, session: &TestSession, event: &str) -> (u16, Value) {
    post_json(
        request,
        session,
        &format!("/api/v1/events/{event}/reactions"),
        &json!({ "reaction_kind": "applause" }),
    )
    .await
}

async fn heartbeat(request: &TestServer, session: &TestSession, event: &str) -> (u16, Value) {
    post_json(
        request,
        session,
        &format!("/api/v1/events/{event}/presence"),
        &json!({ "surface": "qa", "is_typing": false }),
    )
    .await
}

#[tokio::test]
#[serial]
async fn switches_survive_publish_and_single_field_patches_after_publish() {
    request::<App, _, _>(|request, ctx| async move {
        let _admin = create_admin(&ctx, "flags-admin@example.test").await;
        let admin = login(&request, "flags-admin@example.test", TEST_PASSWORD).await;

        // Create with every switch off and the check-in rule on.
        let mut body = valid_event_body();
        body["qa_enabled"] = json!(false);
        body["qa_require_check_in"] = json!(true);
        body["live_engagement_enabled"] = json!(false);
        body["networking_directory_enabled"] = json!(false);
        body["speaker_applications_enabled"] = json!(false);
        let (status, created) = post_json(&request, &admin, ADMIN_EVENTS, &body).await;
        assert_eq!(status, 201, "{created}");
        let id = created["id"].as_str().unwrap().to_string();
        let mut expected = json!({
            "qa_enabled": false,
            "qa_require_check_in": true,
            "live_engagement_enabled": false,
            "networking_directory_enabled": false,
            "speaker_applications_enabled": false,
        });
        assert_eq!(flag_state(&created), expected);

        // Publishing changes the status, not the switches.
        let (status, published) =
            post_empty(&request, &admin, &format!("{ADMIN_EVENTS}/{id}/publish")).await;
        assert_eq!(status, 200, "{published}");
        assert_eq!(published["status"], "published");
        assert_eq!(flag_state(&published), expected);
        let public = get_json(&request, None, &format!("/api/v1/events/{id}")).await;
        assert_eq!(flag_state(&public), expected);

        // One switch per PATCH on the published event; the others keep their values.
        for (field, value) in [
            ("qa_enabled", true),
            ("live_engagement_enabled", true),
            ("networking_directory_enabled", true),
            ("speaker_applications_enabled", true),
            ("qa_require_check_in", false),
        ] {
            let (status, resp) =
                patch_event(&request, &admin, &id, &single_field(field, value)).await;
            assert_eq!(status, 200, "{field}: {resp}");
            expected[field] = json!(value);
            assert_eq!(resp["status"], "published", "{field} must not unpublish");
            assert_eq!(flag_state(&resp), expected, "PATCH response after {field}");
            let public = get_json(&request, None, &format!("/api/v1/events/{id}")).await;
            assert_eq!(flag_state(&public), expected, "public view after {field}");
        }
        let stored = row(&ctx, &id).await;
        assert!(stored.qa_enabled);
        assert!(!stored.qa_require_check_in);
        assert!(stored.live_engagement_enabled);
        assert!(stored.networking_directory_enabled);
        assert!(stored.speaker_applications_enabled);
        assert_eq!(stored.status, "published");

        // Two switches in one PATCH, then an unrelated edit: both keep the result.
        let (status, resp) = patch_event(
            &request,
            &admin,
            &id,
            &json!({ "qa_enabled": false, "live_engagement_enabled": false }),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        expected["qa_enabled"] = json!(false);
        expected["live_engagement_enabled"] = json!(false);
        assert_eq!(flag_state(&resp), expected);

        let (status, resp) = patch_event(
            &request,
            &admin,
            &id,
            &json!({ "title": "Renamed after publish" }),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["title"], "Renamed after publish");
        assert_eq!(flag_state(&resp), expected);
        let public = get_json(&request, None, &format!("/api/v1/events/{id}")).await;
        assert_eq!(flag_state(&public), expected);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn turning_a_switch_off_blocks_the_endpoints_and_keeps_existing_data() {
    request::<App, _, _>(|request, ctx| async move {
        let admin_row = create_admin(&ctx, "flags-off-admin@example.test").await;
        let admin = login(&request, "flags-off-admin@example.test", TEST_PASSWORD).await;
        let _asker = create_user(&ctx, "flags-off-asker@example.test", TEST_PASSWORD, true).await;
        let asker = login(&request, "flags-off-asker@example.test", TEST_PASSWORD).await;
        let _voter = create_user(&ctx, "flags-off-voter@example.test", TEST_PASSWORD, true).await;
        let voter = login(&request, "flags-off-voter@example.test", TEST_PASSWORD).await;

        // Inside the live window (starts in 30 minutes), every switch on, no check-in rule.
        let id = insert_event(
            &ctx,
            admin_row.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '3 hours'"),
                ("qa_enabled", "true"),
                ("qa_require_check_in", "false"),
                ("live_engagement_enabled", "true"),
            ],
        )
        .await;
        let questions_path = format!("/api/v1/events/{id}/questions");

        let (status, question) = ask(
            &request,
            &asker,
            &id,
            "Will the slides be shared afterwards?",
        )
        .await;
        assert_eq!(status, 201, "{question}");
        let question_id = question["id"].as_str().unwrap().to_string();
        let upvote_path = format!("{questions_path}/{question_id}/upvote");
        let (status, upvoted) = post_empty(&request, &voter, &upvote_path).await;
        assert_eq!(status, 200, "{upvoted}");
        assert_eq!(upvoted["upvote_count"], 1);
        let (status, reacted) = react(&request, &asker, &id).await;
        assert_eq!(status, 200, "{reacted}");
        assert_eq!(reacted["total_count"], 1);
        let (status, present) = heartbeat(&request, &asker, &id).await;
        assert_eq!(status, 200, "{present}");

        // Q&A off: new questions and upvotes are refused; the question and its vote stay.
        let (status, resp) =
            patch_event(&request, &admin, &id, &json!({ "qa_enabled": false })).await;
        assert_eq!(status, 200, "{resp}");
        let (status, refused) = ask(&request, &asker, &id, "Is this still open?").await;
        assert_eq!(
            (status, error_code(&refused)),
            (403, "qa_disabled"),
            "{refused}"
        );
        let (status, refused) = post_empty(&request, &voter, &upvote_path).await;
        assert_eq!(
            (status, error_code(&refused)),
            (403, "qa_disabled"),
            "{refused}"
        );
        let listed = get_json(&request, Some(&voter), &questions_path).await;
        assert_eq!(listed["qa_enabled"], false);
        let items = listed["data"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{listed}");
        assert_eq!(items[0]["id"], question_id.as_str());
        assert_eq!(items[0]["upvote_count"], 1);
        assert_eq!(items[0]["viewer_has_upvoted"], true);

        // Live engagement off: reactions and presence are refused; past reactions stay.
        let (status, resp) = patch_event(
            &request,
            &admin,
            &id,
            &json!({ "live_engagement_enabled": false }),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["qa_enabled"], false, "the Q&A switch must stay off");
        let (status, refused) = react(&request, &asker, &id).await;
        assert_eq!(
            (status, error_code(&refused)),
            (403, "live_engagement_disabled"),
            "{refused}"
        );
        let (status, refused) = heartbeat(&request, &asker, &id).await;
        assert_eq!(
            (status, error_code(&refused)),
            (403, "live_engagement_disabled"),
            "{refused}"
        );
        let reactions = get_json(&request, None, &format!("/api/v1/events/{id}/reactions")).await;
        assert_eq!(reactions["total_count"], 1);
        let stored = row(&ctx, &id).await;
        assert_eq!(stored.status, "published");

        // Both back on without unpublishing: the old rows are reused, nothing is duplicated.
        let (status, resp) = patch_event(
            &request,
            &admin,
            &id,
            &json!({ "qa_enabled": true, "live_engagement_enabled": true }),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        let listed = get_json(&request, Some(&voter), &questions_path).await;
        assert_eq!(listed["qa_enabled"], true);
        let items = listed["data"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{listed}");
        assert_eq!(items[0]["id"], question_id.as_str());
        assert_eq!(items[0]["upvote_count"], 1);

        let (status, second) = ask(&request, &asker, &id, "Where can I find the recording?").await;
        assert_eq!(status, 201, "{second}");
        let listed = get_json(&request, Some(&voter), &questions_path).await;
        assert_eq!(listed["data"].as_array().unwrap().len(), 2, "{listed}");
        let (status, reacted) = react(&request, &asker, &id).await;
        assert_eq!(status, 200, "{reacted}");
        assert_eq!(reacted["total_count"], 2);
        let (status, present) = heartbeat(&request, &asker, &id).await;
        assert_eq!(status, 200, "{present}");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn speaker_proposal_switch_blocks_new_proposals_and_keeps_approved_speakers() {
    request::<App, _, _>(|request, ctx| async move {
        let admin_row = create_admin(&ctx, "flags-cfp-admin@example.test").await;
        let admin = login(&request, "flags-cfp-admin@example.test", TEST_PASSWORD).await;
        let _first = create_user(&ctx, "flags-cfp-first@example.test", TEST_PASSWORD, true).await;
        let first = login(&request, "flags-cfp-first@example.test", TEST_PASSWORD).await;
        let _second = create_user(&ctx, "flags-cfp-second@example.test", TEST_PASSWORD, true).await;
        let second = login(&request, "flags-cfp-second@example.test", TEST_PASSWORD).await;

        let id = insert_event(
            &ctx,
            admin_row.id,
            "published",
            &[("speaker_applications_enabled", "true")],
        )
        .await;
        let submissions_path = format!("/api/v1/events/{id}/speaker-submissions");

        let (status, submission) = post_json(
            &request,
            &first,
            &submissions_path,
            &json!({ "topic_title": "Running Postgres on Kubernetes" }),
        )
        .await;
        assert_eq!(status, 201, "{submission}");
        let submission_id = submission["id"].as_str().unwrap().to_string();
        let (status, approved) = post_empty(
            &request,
            &admin,
            &format!("/api/v1/admin/speaker-submissions/{submission_id}/approve"),
        )
        .await;
        assert_eq!(status, 200, "{approved}");

        // Off after publish: new proposals are refused; the approved speaker keeps the slot.
        let (status, resp) = patch_event(
            &request,
            &admin,
            &id,
            &json!({ "speaker_applications_enabled": false }),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["speaker_application_window"]["enabled"], false);
        assert_eq!(resp["speaker_application_window"]["is_open"], false);
        assert_eq!(resp["approved_speaker_count"], 1);
        let (status, refused) = post_json(
            &request,
            &second,
            &submissions_path,
            &json!({ "topic_title": "Observability for Rust services" }),
        )
        .await;
        assert_eq!(
            (status, error_code(&refused), error_reason(&refused)),
            (409, "event_not_open_for_speaker_applications", "disabled"),
            "{refused}"
        );
        let stored = row(&ctx, &id).await;
        assert_eq!(stored.approved_speaker_count, 1);

        // Back on: proposals open again for new speakers, and the earlier approval is untouched.
        let (status, resp) = patch_event(
            &request,
            &admin,
            &id,
            &json!({ "speaker_applications_enabled": true }),
        )
        .await;
        assert_eq!(status, 200, "{resp}");
        assert_eq!(resp["speaker_application_window"]["is_open"], true);
        assert_eq!(resp["approved_speaker_count"], 1);
        let (status, accepted) = post_json(
            &request,
            &second,
            &submissions_path,
            &json!({ "topic_title": "Observability for Rust services" }),
        )
        .await;
        assert_eq!(status, 201, "{accepted}");
        assert_eq!(row(&ctx, &id).await.approved_speaker_count, 1);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn live_interaction_is_refused_before_check_in_opens_and_after_the_event_ends() {
    request::<App, _, _>(|request, ctx| async move {
        let admin_row = create_admin(&ctx, "flags-window-admin@example.test").await;
        let admin = login(&request, "flags-window-admin@example.test", TEST_PASSWORD).await;
        let _early =
            create_user(&ctx, "flags-window-early@example.test", TEST_PASSWORD, true).await;
        let early = login(&request, "flags-window-early@example.test", TEST_PASSWORD).await;
        let _late = create_user(&ctx, "flags-window-late@example.test", TEST_PASSWORD, true).await;
        let late = login(&request, "flags-window-late@example.test", TEST_PASSWORD).await;

        // Published, every switch on, starts tomorrow: check-in (and live interaction) is closed.
        let id = insert_event(
            &ctx,
            admin_row.id,
            "published",
            &[
                ("qa_enabled", "true"),
                ("qa_require_check_in", "false"),
                ("live_engagement_enabled", "true"),
            ],
        )
        .await;

        let (status, poll) = post_json(
            &request,
            &admin,
            &format!("{ADMIN_EVENTS}/{id}/polls"),
            &json!({
                "question": "Which track are you joining?",
                "poll_kind": "single_choice",
                "eligibility_mode": "authenticated",
                "options": [
                    { "label": "Data", "is_correct": false },
                    { "label": "Platform", "is_correct": false }
                ]
            }),
        )
        .await;
        assert_eq!(status, 201, "{poll}");
        let poll_id = poll["id"].as_str().unwrap().to_string();
        let option_id = poll["options"][0]["id"].as_str().unwrap().to_string();
        let (status, opened) = post_json(
            &request,
            &admin,
            &format!("{ADMIN_EVENTS}/{id}/polls/{poll_id}/open"),
            &json!({}),
        )
        .await;
        assert_eq!(
            status, 200,
            "Organizers may open a poll ahead of time: {opened}"
        );
        let vote_path = format!("/api/v1/events/{id}/polls/{poll_id}/vote");
        let vote = json!({ "option_ids": [option_id] });

        let expect_closed = |status: u16, body: &Value, reason: &str, what: &str| {
            assert_eq!(
                (status, error_code(body), error_reason(body)),
                (409, "live_interaction_closed", reason),
                "{what}: {body}"
            );
        };

        let (status, body) = ask(&request, &early, &id, "Is there parking at the venue?").await;
        expect_closed(status, &body, "not_started", "question before check-in");
        let (status, body) = react(&request, &early, &id).await;
        expect_closed(status, &body, "not_started", "reaction before check-in");
        let (status, body) = heartbeat(&request, &early, &id).await;
        expect_closed(status, &body, "not_started", "presence before check-in");
        let (status, body) = post_json(&request, &early, &vote_path, &vote).await;
        expect_closed(status, &body, "not_started", "vote before check-in");
        let polls = get_json(
            &request,
            Some(&early),
            &format!("/api/v1/events/{id}/polls"),
        )
        .await;
        assert_eq!(polls["polls"][0]["viewer_can_vote"], false, "{polls}");
        assert_eq!(polls["polls"][0]["viewer_ineligible_reason"], "poll_closed");

        // Check-in opens 2 hours before the start: the same requests now go through.
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() + interval '90 minutes', \
             ends_at = now() + interval '4 hours' WHERE pid = $1::uuid",
            vec![id.clone().into()],
        )
        .await;
        let (status, body) = ask(&request, &early, &id, "Is there parking at the venue?").await;
        assert_eq!(status, 201, "{body}");
        let (status, body) = react(&request, &early, &id).await;
        assert_eq!(status, 200, "{body}");
        let (status, body) = heartbeat(&request, &early, &id).await;
        assert_eq!(status, 200, "{body}");
        let polls = get_json(
            &request,
            Some(&early),
            &format!("/api/v1/events/{id}/polls"),
        )
        .await;
        assert_eq!(polls["polls"][0]["viewer_can_vote"], true, "{polls}");
        let (status, body) = post_json(&request, &early, &vote_path, &vote).await;
        assert_eq!(status, 201, "{body}");

        // After the end, still published (not yet completed): input is refused, reads still work.
        execute(
            &ctx,
            "UPDATE events SET starts_at = now() - interval '3 hours', \
             ends_at = now() - interval '1 minute' WHERE pid = $1::uuid",
            vec![id.clone().into()],
        )
        .await;
        let (status, body) = ask(&request, &late, &id, "Will there be a follow-up session?").await;
        expect_closed(status, &body, "ended", "question after the end");
        let (status, body) = react(&request, &late, &id).await;
        expect_closed(status, &body, "ended", "reaction after the end");
        let (status, body) = heartbeat(&request, &late, &id).await;
        expect_closed(status, &body, "ended", "presence after the end");
        let (status, body) = post_json(&request, &late, &vote_path, &vote).await;
        expect_closed(status, &body, "ended", "vote after the end");
        let listed = get_json(&request, None, &format!("/api/v1/events/{id}/questions")).await;
        assert_eq!(listed["data"].as_array().unwrap().len(), 1, "{listed}");
        let reactions = get_json(&request, None, &format!("/api/v1/events/{id}/reactions")).await;
        assert_eq!(reactions["total_count"], 1);

        // Completed events used to accept reactions; they are closed for good now.
        execute(
            &ctx,
            "UPDATE events SET status = 'completed', completed_at = now() WHERE pid = $1::uuid",
            vec![id.clone().into()],
        )
        .await;
        let (status, body) = react(&request, &late, &id).await;
        expect_closed(status, &body, "ended", "reaction on a completed event");
        let (status, body) = heartbeat(&request, &late, &id).await;
        expect_closed(status, &body, "ended", "presence on a completed event");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn settings_lock_after_the_event_closes_and_only_admins_may_change_them() {
    request::<App, _, _>(|request, ctx| async move {
        let admin_row = create_admin(&ctx, "flags-lock-admin@example.test").await;
        let admin = login(&request, "flags-lock-admin@example.test", TEST_PASSWORD).await;
        let _member =
            create_user(&ctx, "flags-lock-member@example.test", TEST_PASSWORD, true).await;
        let member = login(&request, "flags-lock-member@example.test", TEST_PASSWORD).await;

        for status_name in ["completed", "cancelled"] {
            let id = insert_event(&ctx, admin_row.id, status_name, &[]).await;
            let (status, resp) =
                patch_event(&request, &admin, &id, &json!({ "qa_enabled": false })).await;
            assert_eq!(
                (status, error_code(&resp)),
                (409, "invalid_state_transition"),
                "{status_name}: {resp}"
            );
            assert!(
                row(&ctx, &id).await.qa_enabled,
                "{status_name} row must not change"
            );
        }

        let id = insert_event(&ctx, admin_row.id, "published", &[]).await;
        let (status, resp) = patch_event(
            &request,
            &member,
            &id,
            &json!({ "live_engagement_enabled": false }),
        )
        .await;
        assert_eq!(status, 403, "{resp}");
        let guest = request
            .patch(&format!("{ADMIN_EVENTS}/{id}"))
            .json(&json!({ "live_engagement_enabled": false }))
            .await;
        assert!(
            matches!(guest.status_code().as_u16(), 401 | 403),
            "guest PATCH: {}",
            guest.text()
        );
        assert!(row(&ctx, &id).await.live_engagement_enabled);
    })
    .await;
}
