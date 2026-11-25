//! Mailpit integration: the verification mail really reaches Mailpit over SMTP (localhost:1025)
//! and is read back through Mailpit's HTTP API. Fails, does not skip, when Mailpit is down.

use std::time::Duration;

use event_platform::{
    app::App,
    services::tokens,
    workers::auth_email::{AuthEmailKind, AuthEmailWorker},
};
use loco_rs::{bgworker::BackgroundWorker, testing::prelude::*};
use regex::Regex;
use serde_json::{json, Value};
use serial_test::serial;
use uuid::Uuid;

use super::auth_email::{args, open_request, with_smtp};
use crate::support::{create_user, reload, TEST_PASSWORD};

fn api_url() -> String {
    std::env::var("MAILPIT_API_URL")
        .unwrap_or_else(|_| "http://localhost:8025".to_string())
        .trim_end_matches('/')
        .to_string()
}

/// Poll Mailpit until a message addressed to `recipient` shows up (10 s).
async fn wait_for_message(client: &reqwest::Client, recipient: &str) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let found: Value = client
            .get(format!("{}/api/v1/search", api_url()))
            .query(&[("query", format!("to:{recipient}"))])
            .send()
            .await
            .expect("Mailpit API is not reachable (is `docker compose up` running?)")
            .json()
            .await
            .expect("search JSON");
        if let Some(id) = found["messages"][0]["ID"].as_str() {
            return client
                .get(format!("{}/api/v1/message/{id}", api_url()))
                .send()
                .await
                .expect("message request")
                .json()
                .await
                .expect("message JSON");
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "no mail for {recipient} in Mailpit after 10 s"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test]
#[serial]
async fn verification_mail_lands_in_mailpit_and_its_token_matches_the_stored_hash() {
    let boot = boot_test::<App>().await.unwrap();
    let recipient = format!("mailpit-{}@example.test", Uuid::new_v4().simple());
    let user = create_user(&boot.app_context, &recipient, TEST_PASSWORD, false).await;
    open_request(&boot.app_context, &user, AuthEmailKind::Verification, 1, 0).await;
    let ctx = with_smtp(&boot.app_context, "localhost", 1025);

    AuthEmailWorker::build(&ctx)
        .perform(args(&user, AuthEmailKind::Verification, 1))
        .await
        .expect("perform");

    let client = reqwest::Client::new();
    let message = wait_for_message(&client, &recipient).await;

    assert_eq!(message["To"][0]["Address"], recipient.as_str());
    assert!(message["Subject"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(message["From"]["Address"]
        .as_str()
        .is_some_and(|a| a.contains('@')));
    let text = message["Text"].as_str().expect("text part");
    let html = message["HTML"].as_str().expect("html part");
    let re = Regex::new(r"http://localhost:3000/verify-email\?token=([A-Za-z0-9_-]{43})").unwrap();
    let from_text = re.captures(text).expect("link in text part")[1].to_string();
    let from_html = re.captures(html).expect("link in html part")[1].to_string();
    assert_eq!(from_text, from_html);

    let stored = reload(&ctx, user.id).await.email_verification_token;
    assert_eq!(stored.as_deref(), Some(tokens::hash(&from_text).as_str()));

    // Clean up only this test's message.
    let id = message["ID"].as_str().expect("id");
    let deleted = client
        .delete(format!("{}/api/v1/messages", api_url()))
        .json(&json!({ "IDs": [id] }))
        .send()
        .await
        .expect("delete request");
    assert!(deleted.status().is_success(), "{}", deleted.status());
}

#[tokio::test]
#[serial]
async fn approval_qr_email_lands_in_mailpit_with_scannable_inline_cid_png() {
    use event_platform::{
        authz::Role,
        models::event_tickets::{format_qr_payload, parse_ticket_qr, Model as TicketModel},
        services::participation,
        workers::send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
    };
    use sea_orm::{ConnectionTrait, DbBackend, Statement};

    let boot = boot_test::<App>().await.unwrap();
    let ctx = with_smtp(&boot.app_context, "localhost", 1025);

    let admin_user = crate::support::create_admin(
        &ctx,
        &format!("mp-qr-adm-{}@example.test", Uuid::new_v4().simple()),
    )
    .await;
    let admin = crate::support::actor_from(&admin_user, Role::Admin);
    let attendee_email = format!("mp-qr-att-{}@example.test", Uuid::new_v4().simple());
    let attendee_user = create_user(&ctx, &attendee_email, TEST_PASSWORD, true).await;
    let attendee = crate::support::actor_from(&attendee_user, Role::User);

    let event_pid = crate::support::insert_event(
        &ctx,
        admin_user.id,
        "published",
        &[
            ("title", "'Mailpit Inline QR Summit'"),
            ("starts_at", "now() + interval '2 days'"),
            ("ends_at", "now() + interval '2 days 4 hours'"),
        ],
    )
    .await;

    let (part, app_row, _) = participation::apply(&ctx, &attendee, &event_pid, "Mailpit QR test")
        .await
        .expect("apply");
    let out = participation::approve(&ctx, &admin, &part.pid.to_string(), None)
        .await
        .expect("approve");
    assert!(out.transitioned);

    let ticket = TicketModel::find_by_participation_id(&ctx.db, part.id)
        .await
        .unwrap()
        .expect("ticket issued on approval");

    let notif_row = ctx
        .db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM email_notifications WHERE dedupe_key = $1",
            vec![format!("attendee_application_reviewed:{}:approved", app_row.id).into()],
        ))
        .await
        .unwrap()
        .expect("approval email_notifications row");
    let notif_id: i64 = notif_row.try_get("", "id").unwrap();

    SendEmailNotificationWorker::build(&ctx)
        .perform(SendEmailArgs {
            email_notification_id: notif_id,
        })
        .await
        .expect("worker sends approval QR mail via Mailpit");

    let client = reqwest::Client::new();
    let message = wait_for_message(&client, &attendee_email).await;
    let id = message["ID"].as_str().expect("message ID");

    // Fetch raw RFC 5322 email payload from Mailpit to inspect exact multipart/related inline CID PNG.
    let raw_bytes = client
        .get(format!("{}/api/v1/message/{id}/raw", api_url()))
        .send()
        .await
        .expect("raw EML request")
        .bytes()
        .await
        .expect("raw EML bytes");
    let extracted = crate::support::extract_inline_qr_mime(&raw_bytes);
    assert_eq!(extracted.qr_payload, format_qr_payload(&ticket.ticket_code));
    assert_eq!(
        parse_ticket_qr(&extracted.qr_payload).unwrap(),
        ticket.ticket_code
    );

    let deleted = client
        .delete(format!("{}/api/v1/messages", api_url()))
        .json(&json!({ "IDs": [id] }))
        .send()
        .await
        .expect("delete request");
    assert!(deleted.status().is_success(), "{}", deleted.status());
}
