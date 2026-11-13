//! Endpoints #21 to #23 (design 8.5.2).

use event_platform::{app::App, models::_entities::speaker_profiles};
use loco_rs::{app::AppContext, testing::prelude::*};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_speaker, create_user, execute, insert_event, login, reload, TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

async fn profile_of(ctx: &AppContext, user_id: i64) -> speaker_profiles::Model {
    speaker_profiles::Entity::find()
        .filter(speaker_profiles::Column::UserId.eq(user_id))
        .one(&ctx.db)
        .await
        .unwrap()
        .expect("profile")
}

#[tokio::test]
#[serial]
async fn own_profile_is_for_speakers_only() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        let token = login(&request, "plain@example.com", TEST_PASSWORD).await;
        let response = request
            .get("/api/v1/me/speaker-profile")
            .authorization_bearer(&token)
            .await;
        assert_eq!(response.status_code(), 403);
        assert_eq!(json_body(&response.text())["error"], "forbidden");
        let response = request
            .patch("/api/v1/me/speaker-profile")
            .authorization_bearer(&token)
            .json(&json!({"headline": "Valid headline"}))
            .await;
        assert_eq!(response.status_code(), 403);

        // No token.
        assert_eq!(
            request
                .get("/api/v1/me/speaker-profile")
                .await
                .status_code(),
            401
        );
        assert_eq!(
            request
                .patch("/api/v1/me/speaker-profile")
                .json(&json!({}))
                .await
                .status_code(),
            401
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn speaker_reads_and_patches_the_own_profile() {
    request::<App, _, _>(|request, ctx| async move {
        let speaker = create_speaker(&ctx, "voice@example.com").await;
        let token = login(&request, "voice@example.com", TEST_PASSWORD).await;
        let before = profile_of(&ctx, speaker.id).await;

        let response = request
            .get("/api/v1/me/speaker-profile")
            .authorization_bearer(&token)
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let body = json_body(&response.text());
        assert_eq!(body["headline"], "Seeded speaker");
        assert_eq!(body["expertise"], json!(["Rust"]));
        assert_eq!(body["links"], json!([]));
        assert!(body["created_at"].as_str().unwrap().ends_with('Z'));
        assert!(body["updated_at"].as_str().unwrap().ends_with('Z'));
        for hidden in ["user_id", "id", "source_application_id"] {
            assert!(body.get(hidden).is_none(), "{hidden} leaked");
        }

        // Partial patch; mass-assignment attempts are ignored.
        let response = request
            .patch("/api/v1/me/speaker-profile")
            .authorization_bearer(&token)
            .json(&json!({
                "headline": "  A better headline  ",
                "expertise": [" Go ", "Rust"],
                "links": [{"label": "Site", "url": "https://x.dev"}],
                "user_id": 999,
                "source_application_id": 999,
                "id": 999
            }))
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let body = json_body(&response.text());
        assert_eq!(body["headline"], "A better headline");
        assert_eq!(body["expertise"], json!(["Go", "Rust"]));
        let after = profile_of(&ctx, speaker.id).await;
        assert_eq!(after.id, before.id);
        assert_eq!(after.user_id, speaker.id);
        assert_eq!(after.source_application_id, before.source_application_id);
        assert_eq!(after.headline, "A better headline");
        assert_eq!(after.bio, before.bio);
        assert_eq!(
            after.links,
            json!([{"label": "Site", "url": "https://x.dev"}])
        );
        assert!(after.updated_at > before.updated_at);

        // Empty body: 200, nothing changes.
        let response = request
            .patch("/api/v1/me/speaker-profile")
            .authorization_bearer(&token)
            .json(&json!({}))
            .await;
        assert_eq!(response.status_code(), 200);
        assert_eq!(profile_of(&ctx, speaker.id).await, after);

        // Same rules as an application.
        for (body, error, field) in [
            (json!({"headline": "abcd"}), "validation_failed", "headline"),
            (json!({"bio": "short"}), "validation_failed", "bio"),
            (json!({"expertise": []}), "validation_failed", "expertise"),
            (
                json!({"expertise": ["x"]}),
                "validation_failed",
                "expertise",
            ),
            (
                json!({"links": [{"label": "l", "url": "http://x.dev"}]}),
                "validation_failed",
                "links",
            ),
            (
                json!({"links": [{"label": "", "url": "https://x.dev"}]}),
                "validation_failed",
                "links",
            ),
            (json!({"bio": 5}), "invalid_request", ""),
        ] {
            let response = request
                .patch("/api/v1/me/speaker-profile")
                .authorization_bearer(&token)
                .json(&body)
                .await;
            assert_eq!(response.status_code(), 400, "{body}: {}", response.text());
            let out = json_body(&response.text());
            assert_eq!(out["error"], error, "{body}: {out}");
            if !field.is_empty() {
                assert!(out["errors"][field].is_array(), "{body}: {out}");
            }
        }
        assert_eq!(profile_of(&ctx, speaker.id).await, after);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn public_profile_is_visible_for_current_speakers_only() {
    request::<App, _, _>(|request, ctx| async move {
        let speaker = create_speaker(&ctx, "stage@example.com").await;
        let plain = create_user(&ctx, "audience@example.com", TEST_PASSWORD, true).await;

        // No token needed.
        let response = request
            .get(&format!("/api/v1/speakers/{}", speaker.pid))
            .await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let body = json_body(&response.text());
        assert_eq!(body["id"], speaker.pid.to_string());
        assert_eq!(body["name"], "Test User");
        assert_eq!(body["headline"], "Seeded speaker");
        assert_eq!(body["expertise"], json!(["Rust"]));
        assert_eq!(body["links"], json!([]));
        assert_eq!(body["is_active_speaker"], true);
        let text = response.text();
        assert!(!text.contains("stage@example.com"), "email leaked");
        let keys: Vec<&String> = body.as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), 7, "unexpected fields: {keys:?}");

        // A user without a profile.
        let response = request
            .get(&format!("/api/v1/speakers/{}", plain.pid))
            .await;
        assert_eq!(response.status_code(), 404);
        assert_eq!(json_body(&response.text())["error"], "not_found");

        // Revoked (role back to user by SQL), no events: profile kept, but not public (E12).
        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![speaker.id.into()],
        )
        .await;
        assert_eq!(reload(&ctx, speaker.id).await.role, "user");
        let response = request
            .get(&format!("/api/v1/speakers/{}", speaker.pid))
            .await;
        assert_eq!(response.status_code(), 404);

        // Unknown and malformed ids.
        for id in ["00000000-0000-0000-0000-000000000000", "nope", "1"] {
            let response = request.get(&format!("/api/v1/speakers/{id}")).await;
            assert_eq!(response.status_code(), 404, "{id}");
            assert_eq!(json_body(&response.text())["error"], "not_found");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn a_speaker_without_a_profile_row_gets_404() {
    request::<App, _, _>(|request, ctx| async move {
        // Role set by SQL, no `speaker_profiles` row (the 19.3 invariant is broken on purpose).
        crate::support::create_with_role(&ctx, "ghost@example.com", "speaker").await;
        let token = login(&request, "ghost@example.com", TEST_PASSWORD).await;
        let response = request
            .get("/api/v1/me/speaker-profile")
            .authorization_bearer(&token)
            .await;
        assert_eq!(response.status_code(), 404);
        assert_eq!(json_body(&response.text())["error"], "not_found");
        let response = request
            .patch("/api/v1/me/speaker-profile")
            .authorization_bearer(&token)
            .json(&json!({"headline": "Valid headline"}))
            .await;
        assert_eq!(response.status_code(), 404);
        assert_eq!(json_body(&response.text())["error"], "not_found");
    })
    .await;
}

/// E12 / FR-SPK-08: a revoked speaker stays public while they are the speaker of an event that is
/// not a draft; `is_active_speaker` follows the current role.
#[tokio::test]
#[serial]
async fn public_profile_of_a_revoked_speaker_follows_their_events() {
    request::<App, _, _>(|request, ctx| async move {
        let ex = create_speaker(&ctx, "ex@example.com").await;
        let path = format!("/api/v1/speakers/{}", ex.pid);
        let get = || async {
            let response = request.get(&path).await;
            (response.status_code().as_u16(), json_body(&response.text()))
        };

        // An active speaker without any event is public.
        let (status, body) = get().await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["is_active_speaker"], true);

        execute(
            &ctx,
            "UPDATE users SET role = 'user' WHERE id = $1",
            vec![ex.id.into()],
        )
        .await;
        // Revoked, no events: hidden.
        assert_eq!(get().await.0, 404);

        // Revoked, only a draft: hidden.
        insert_event(&ctx, ex.id, Some(ex.id), "draft", &[]).await;
        let (status, body) = get().await;
        assert_eq!(status, 404, "{body}");
        assert_eq!(body["error"], "not_found");

        // Revoked with a published event: public, no longer active.
        insert_event(&ctx, ex.id, Some(ex.id), "published", &[]).await;
        let (status, body) = get().await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["is_active_speaker"], false);
        assert_eq!(body["headline"], "Seeded speaker");
        assert!(!body.to_string().contains("ex@example.com"));

        // Any non-draft status counts.
        for status_name in ["cancelled", "completed"] {
            execute(&ctx, "DELETE FROM events", vec![]).await;
            assert_eq!(get().await.0, 404, "after deleting events");
            insert_event(&ctx, ex.id, Some(ex.id), status_name, &[]).await;
            let (status, body) = get().await;
            assert_eq!(status, 200, "{status_name}: {body}");
            assert_eq!(body["is_active_speaker"], false);
        }

        // Created by them but assigned to someone else: does not count.
        execute(&ctx, "DELETE FROM events", vec![]).await;
        let other = create_speaker(&ctx, "other@example.com").await;
        insert_event(&ctx, ex.id, Some(other.id), "published", &[]).await;
        assert_eq!(get().await.0, 404);

        // A user without a profile stays hidden whatever their events.
        let plain_user = create_user(&ctx, "plain@example.com", TEST_PASSWORD, true).await;
        insert_event(&ctx, plain_user.id, Some(plain_user.id), "published", &[]).await;
        let response = request
            .get(&format!("/api/v1/speakers/{}", plain_user.pid))
            .await;
        assert_eq!(response.status_code(), 404);
    })
    .await;
}

/// A suspended speaker keeps a public profile, but `is_active_speaker` is false (role speaker and
/// status active).
#[tokio::test]
#[serial]
async fn public_profile_of_a_suspended_speaker_is_shown_as_not_active() {
    request::<App, _, _>(|request, ctx| async move {
        let speaker = create_speaker(&ctx, "suspended@example.com").await;
        let path = format!("/api/v1/speakers/{}", speaker.pid);
        let response = request.get(&path).await;
        assert_eq!(response.status_code(), 200);
        assert_eq!(json_body(&response.text())["is_active_speaker"], true);

        execute(
            &ctx,
            "UPDATE users SET status = 'suspended', status_reason = 'r' WHERE id = $1",
            vec![speaker.id.into()],
        )
        .await;
        let response = request.get(&path).await;
        assert_eq!(response.status_code(), 200, "{}", response.text());
        let body = json_body(&response.text());
        assert_eq!(body["is_active_speaker"], false);
        assert_eq!(body["headline"], "Seeded speaker");
    })
    .await;
}
