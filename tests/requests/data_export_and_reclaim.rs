//! Integration tests for Finding 38: password-gated personal data export and
//! `SEC-18` stale-unverified account reclaim without disturbing immediate-duplicate behavior.

use event_platform::{app::App, models::_entities::users};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{create_user, guest_post, login, TestRequestSessionExt, TEST_PASSWORD};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

#[tokio::test]
#[serial]
async fn data_export_requires_valid_password_and_excludes_secrets() {
    request::<App, _, _>(|request, ctx| async move {
        create_user(&ctx, "export@example.com", TEST_PASSWORD, true).await;
        let session = login(&request, "export@example.com", TEST_PASSWORD).await;

        let bad = request
            .post("/api/v1/me/data-export")
            .with_session(&session)
            .json(&json!({ "current_password": "wrong password 1234" }))
            .await;
        assert_eq!(bad.status_code(), 401);

        let ok = request
            .post("/api/v1/me/data-export")
            .with_session(&session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(ok.status_code(), 200);
        let disp = ok
            .headers()
            .get("content-disposition")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(disp.contains("fcaj-personal-data-export.json"));

        let body = json_body(&ok.text());
        assert_eq!(body["schema_version"], "wave5.v1");
        assert_eq!(body["profile"]["email"], "export@example.com");
        assert_eq!(body["active_sessions"].as_array().unwrap().len(), 1);
        let raw_text = ok.text();
        assert!(!raw_text.contains("token_hash"));
        assert!(!raw_text.contains("$argon2"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn data_export_lists_own_contribution_rows_without_internal_fields() {
    request::<App, _, _>(|request, ctx| async move {
        let member = create_user(&ctx, "export-lb@example.com", TEST_PASSWORD, true).await;
        let other = create_user(&ctx, "export-lb-other@example.com", TEST_PASSWORD, true).await;
        let session = login(&request, "export-lb@example.com", TEST_PASSWORD).await;

        let empty = request
            .post("/api/v1/me/data-export")
            .with_session(&session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(empty.status_code(), 200, "{}", empty.text());
        let body = json_body(&empty.text());
        assert_eq!(
            body["community_contributions"],
            json!({ "leaderboard_opt_in": false, "leaderboard_opted_in_at": null, "entries": [] })
        );

        let exec = |sql: &'static str, values: Vec<sea_orm::Value>| {
            let db = ctx.db.clone();
            async move {
                db.execute_raw(sea_orm::Statement::from_sql_and_values(
                    sea_orm::DbBackend::Postgres,
                    sql,
                    values,
                ))
                .await
                .unwrap_or_else(|e| panic!("{e}: {sql}"));
            }
        };
        exec(
            "INSERT INTO member_leaderboard_settings (user_id, opted_in, opted_in_at) VALUES ($1, TRUE, now())",
            vec![member.id.into()],
        )
        .await;
        // An adjustment with an internal reason, a system award that was later reversed, and
        // another member's row.
        exec(
            "WITH s AS (UPDATE contribution_ledger_state SET revision = revision + 1 WHERE id = 1 RETURNING revision)
             INSERT INTO contribution_entries
               (member_user_id, entry_type, kind, points, contributed_at, public_description,
                internal_reason, origin, revision)
             SELECT $1, 'adjustment', 'adjustment', 7, now() - interval '2 days', 'Correction',
                    'SECRET-INTERNAL-REASON', 'system', s.revision FROM s",
            vec![member.id.into()],
        )
        .await;
        exec(
            "WITH s AS (UPDATE contribution_ledger_state SET revision = revision + 1 WHERE id = 1 RETURNING revision)
             INSERT INTO contribution_entries
               (member_user_id, entry_type, kind, points, event_title_snapshot, contributed_at,
                system_reason, origin, revision)
             SELECT $1, 'award', 'special_contribution', 10, 'Cloud Day', now() - interval '3 days',
                    'backfill', 'system', s.revision FROM s",
            vec![member.id.into()],
        )
        .await;
        exec(
            "WITH s AS (UPDATE contribution_ledger_state SET revision = revision + 1 WHERE id = 1 RETURNING revision)
             INSERT INTO contribution_entries
               (member_user_id, entry_type, kind, points, event_title_snapshot, contributed_at,
                system_reason, origin, reverses_entry_id, revision)
             SELECT e.member_user_id, 'reversal', e.kind, -e.points, e.event_title_snapshot,
                    e.contributed_at, 'source_invalidated', 'system', e.id, s.revision
               FROM contribution_entries e, s
              WHERE e.member_user_id = $1 AND e.entry_type = 'award'",
            vec![member.id.into()],
        )
        .await;
        exec(
            "WITH s AS (UPDATE contribution_ledger_state SET revision = revision + 1 WHERE id = 1 RETURNING revision)
             INSERT INTO contribution_entries
               (member_user_id, entry_type, kind, points, contributed_at, origin, revision)
             SELECT $1, 'award', 'special_contribution', 99, now(), 'system', s.revision FROM s",
            vec![other.id.into()],
        )
        .await;

        let ok = request
            .post("/api/v1/me/data-export")
            .with_session(&session)
            .json(&json!({ "current_password": TEST_PASSWORD }))
            .await;
        assert_eq!(ok.status_code(), 200, "{}", ok.text());
        let raw = ok.text();
        let body = json_body(&raw);
        let section = &body["community_contributions"];
        assert_eq!(section["leaderboard_opt_in"], true);
        assert!(section["leaderboard_opted_in_at"].is_string());
        let entries = section["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 3, "{entries:?}");
        let by_type = |entry_type: &str| {
            entries
                .iter()
                .find(|e| e["entry_type"] == entry_type)
                .unwrap_or_else(|| panic!("no {entry_type} row: {entries:?}"))
        };
        let adjustment = by_type("adjustment");
        assert_eq!(adjustment["points"], 7);
        assert_eq!(adjustment["public_description"], "Correction");
        assert_eq!(adjustment["status"], "counted");
        let award = by_type("award");
        assert_eq!(award["event_title"], "Cloud Day");
        assert_eq!(award["status"], "reversed");
        assert_eq!(by_type("reversal")["points"], -10);
        for entry in entries {
            let keys: Vec<&str> = entry.as_object().unwrap().keys().map(String::as_str).collect();
            for key in [
                "id",
                "kind",
                "entry_type",
                "points",
                "contributed_at",
                "recorded_at",
                "public_description",
                "event_title",
                "topic_title",
                "status",
            ] {
                assert!(keys.contains(&key), "missing {key}: {entry}");
            }
            assert_eq!(keys.len(), 10, "unexpected fields: {entry}");
        }
        assert!(!raw.contains("SECRET-INTERNAL-REASON"), "the internal reason leaked");
        let section_raw = section.to_string();
        for forbidden in ["internal_reason", "system_reason", "created_by", "operation", "evidence", "origin"] {
            assert!(
                !section_raw.contains(forbidden),
                "`{forbidden}` leaked into the contribution export: {section_raw}"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn sec18_reclaims_stale_unverified_account_after_ttl() {
    request::<App, _, _>(|request, ctx| async move {
        // Squatter registers email and abandons verification
        let r1 = guest_post(
            &request,
            "/api/v1/auth/register",
            &json!({
                "email": "reclaim@example.com",
                "password": TEST_PASSWORD,
                "name": "Squatter"
            }),
        )
        .await;
        assert_eq!(r1.status_code(), 202);

        let initial = users::Entity::find()
            .filter(users::Column::Email.eq("reclaim@example.com"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(initial.email_verification_generation, 1);
        let initial_pid = initial.pid;

        // Age the unverified account past the 1440-minute TTL
        ctx.db
            .execute_unprepared(&format!(
                "UPDATE users SET email_verification_requested_at = now() - interval '25 hours', created_at = now() - interval '25 hours' WHERE id = {}",
                initial.id
            ))
            .await
            .unwrap();

        // Legitimate owner registers the same address with a new name and password
        let new_pw = "brand new legitimate passphrase";
        let r2 = guest_post(
            &request,
            "/api/v1/auth/register",
            &json!({
                "email": "reclaim@example.com",
                "password": new_pw,
                "name": "Rightful Owner"
            }),
        )
        .await;
        assert_eq!(r2.status_code(), 202);

        let reclaimed = users::Entity::find()
            .filter(users::Column::Email.eq("reclaim@example.com"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(reclaimed.pid, initial_pid);
        assert_eq!(reclaimed.name, "Rightful Owner");
        assert_eq!(reclaimed.email_verification_generation, 2);
        assert!(loco_rs::hash::verify_password(
            new_pw,
            reclaimed.password.as_deref().expect("reclaimed password"),
        ));
    })
    .await;
}
