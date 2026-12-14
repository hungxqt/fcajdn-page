//! Worker retry/backoff, `429 Retry-After`, permanent 4xx + circuit-breaker auto-disable,
//! lease expiry reclaim (`chatops_sweep`), per-endpoint pacing, threshold sweeps (`6h`/`12h`/`24h`/`1h`
//! dedupe buckets), capacity crossing, seat release spike, and `purge_history` retention tests (`P3-F03`).

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use chrono::{Duration as ChronoDuration, Utc};
use event_platform::{
    app::App,
    models::{
        _entities::{chatops_deliveries, chatops_endpoints},
        chatops_endpoints::ChatopsTriggerType,
    },
    services::{
        chatops::{
            crypto::{build_secret_hint, seal_secret, ChatopsEncryptionKey, ChatopsSecret},
            formatters::{ChatopsAlertPayload, ChatopsFact, ChatopsSeverity},
            triggers::{evaluate_threshold_sweeps, on_capacity_updated, on_seat_released},
        },
        egress_guard::{ChatopsTestEndpointOverride, EgressProvider},
        ops,
    },
    settings::AppSettings,
    tasks::{chatops_sweep, purge_history},
    workers::chatops_dispatch::dispatch_delivery_once,
};
use loco_rs::testing::prelude::*;
use reqwest::Url;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, EntityTrait};
use serde_json::json;
use serial_test::serial;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
};
use uuid::Uuid;

use crate::support::{
    create_admin, create_user, execute, insert_event, preference_insert_sql,
    registration_insert_sql, row, TEST_PASSWORD,
};

const VALID_DISCORD: &str =
    "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD";

struct SequenceHttpServer {
    base_url: Url,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for SequenceHttpServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

async fn start_sequence_server(responses: Vec<&'static str>) -> SequenceHttpServer {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind sequence mock listener");
    let addr = listener.local_addr().unwrap();
    let base_url = Url::parse(&format!("http://{addr}")).unwrap();
    let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
    let (tx, mut rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => {
                    let Ok((mut sock, _)) = accepted else { break };
                    let q = Arc::clone(&queue);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 8192];
                        let _ = sock.read(&mut buf).await;
                        let reply = q
                            .lock()
                            .unwrap()
                            .pop_front()
                            .unwrap_or("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
                        let _ = sock.write_all(reply.as_bytes()).await;
                        let _ = sock.shutdown().await;
                    });
                }
            }
        }
    });

    SequenceHttpServer {
        base_url,
        shutdown: Some(tx),
    }
}

async fn seed_discord_endpoint(
    ctx: &loco_rs::app::AppContext,
    admin_id: i64,
    event_id: Option<i64>,
    triggers: Vec<String>,
    threshold_config: serde_json::Value,
) -> chatops_endpoints::Model {
    let settings = AppSettings::get(ctx).unwrap();
    let key = ChatopsEncryptionKey::from_settings(&settings.chatops).unwrap();
    let pid = Uuid::new_v4();
    let secret = ChatopsSecret::new(VALID_DISCORD);
    let (ct, nonce) = seal_secret(&key, pid, &secret).unwrap();
    let hint = build_secret_hint(EgressProvider::Discord, &secret);
    let now = Utc::now().fixed_offset();
    chatops_endpoints::ActiveModel {
        pid: Set(pid),
        name: Set("Worker Test Discord".to_string()),
        provider: Set("discord".to_string()),
        event_id: Set(event_id),
        secret_ciphertext: Set(ct),
        secret_nonce: Set(nonce),
        secret_hint: Set(hint),
        telegram_chat_id: Set(None),
        telegram_thread_id: Set(None),
        enabled_triggers: Set(triggers),
        threshold_config: Set(threshold_config),
        is_enabled: Set(true),
        consecutive_failures: Set(0),
        auto_disabled_reason: Set(None),
        last_delivery_at: Set(None),
        created_by: Set(admin_id),
        updated_by: Set(Some(admin_id)),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .expect("insert test discord endpoint")
}

fn sample_alert(trigger: ChatopsTriggerType) -> ChatopsAlertPayload {
    ChatopsAlertPayload {
        trigger_type: trigger,
        severity: ChatopsSeverity::Info,
        title: "Test".to_string(),
        summary: "Summary".to_string(),
        event_pid: None,
        event_title: None,
        deep_link_path: "/admin/chatops".to_string(),
        facts: vec![ChatopsFact {
            label: "Key".to_string(),
            value: "Value".to_string(),
        }],
        occurred_at: Utc::now().to_rfc3339(),
    }
}

#[tokio::test]
#[serial]
async fn worker_retries_429_500_exhaustion_and_trips_circuit_breaker_on_404() {
    request::<App, _, _>(|_request, ctx| async move {
        let admin = create_admin(&ctx, "chatops-wrk-admin@example.test").await;
        let ep = seed_discord_endpoint(
            &ctx,
            admin.id,
            None,
            vec!["speaker_submission_received".to_string()],
            json!({}),
        )
        .await;

        // 1. 429 Retry-After: 30 schedules pending retry >= 25s in the future and recovers on 200.
        let mock = start_sequence_server(vec![
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 30\r\nContent-Length: 4\r\nConnection: close\r\n\r\nslow",
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
        ])
        .await;
        ctx.shared_store.insert(Arc::new(ChatopsTestEndpointOverride {
            base_url: mock.base_url.clone(),
        }));

        let payload_val =
            serde_json::to_value(sample_alert(ChatopsTriggerType::SpeakerSubmissionReceived))
                .unwrap();
        let (d1_id, _) = event_platform::models::chatops_deliveries::enqueue_deduped(
            &ctx.db,
            ep.id,
            None,
            "speaker_submission_received",
            "wrk-429-1",
            payload_val.clone(),
            3,
        )
        .await
        .unwrap()
        .unwrap();

        let out1 = dispatch_delivery_once(&ctx, d1_id).await.unwrap();
        assert_eq!(out1, "retry");
        let row1 = chatops_deliveries::Entity::find_by_id(d1_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row1.status, "pending");
        assert_eq!(row1.attempt_count, 1);
        assert_eq!(row1.http_status, Some(429));
        assert_eq!(row1.error_code.as_deref(), Some("http_429"));
        assert!(row1.next_attempt_at.to_utc() > Utc::now() + ChronoDuration::seconds(20));

        // Reset pacing & time so attempt 2 runs immediately.
        execute(
            &ctx,
            "UPDATE chatops_deliveries SET next_attempt_at = now() WHERE id = $1::bigint",
            vec![d1_id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE chatops_endpoints SET last_delivery_at = now() - interval '5 seconds' WHERE id = $1::bigint",
            vec![ep.id.into()],
        )
        .await;
        assert_eq!(dispatch_delivery_once(&ctx, d1_id).await.unwrap(), "sent");

        // 2. Per-endpoint pacing defers without consuming an attempt.
        let (d_pace_id, _) = event_platform::models::chatops_deliveries::enqueue_deduped(
            &ctx.db,
            ep.id,
            None,
            "speaker_submission_received",
            "wrk-pace-1",
            payload_val.clone(),
            3,
        )
        .await
        .unwrap()
        .unwrap();
        let paced = dispatch_delivery_once(&ctx, d_pace_id).await.unwrap();
        assert_eq!(paced, "deferred_pacing");
        let paced_row = chatops_deliveries::Entity::find_by_id(d_pace_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(paced_row.status, "pending");
        assert_eq!(paced_row.attempt_count, 0);

        // 3. 500 Internal Server Error retries up to max_attempts (2) and then marks failed.
        let mock_500 = start_sequence_server(vec![
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 3\r\nConnection: close\r\n\r\nerr",
            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 3\r\nConnection: close\r\n\r\nerr",
        ])
        .await;
        ctx.shared_store.insert(Arc::new(ChatopsTestEndpointOverride {
            base_url: mock_500.base_url.clone(),
        }));
        execute(
            &ctx,
            "UPDATE chatops_endpoints SET last_delivery_at = now() - interval '10 seconds' WHERE id = $1::bigint",
            vec![ep.id.into()],
        )
        .await;
        let (d_500_id, _) = event_platform::models::chatops_deliveries::enqueue_deduped(
            &ctx.db,
            ep.id,
            None,
            "speaker_submission_received",
            "wrk-500-exhaust",
            payload_val.clone(),
            2,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(dispatch_delivery_once(&ctx, d_500_id).await.unwrap(), "retry");
        execute(
            &ctx,
            "UPDATE chatops_deliveries SET next_attempt_at = now() WHERE id = $1::bigint",
            vec![d_500_id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE chatops_endpoints SET last_delivery_at = now() - interval '10 seconds' WHERE id = $1::bigint",
            vec![ep.id.into()],
        )
        .await;
        assert_eq!(
            dispatch_delivery_once(&ctx, d_500_id).await.unwrap(),
            "failed_exhausted"
        );
        let row_500 = chatops_deliveries::Entity::find_by_id(d_500_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row_500.status, "failed");
        assert_eq!(row_500.attempt_count, 2);

        // 4. Permanent 404 immediately fails without retry, and 10 consecutive permanent failures auto-disable endpoint!
        let mock_404 = start_sequence_server(vec![
            "HTTP/1.1 404 Not Found\r\nContent-Length: 7\r\nConnection: close\r\n\r\nmissing";
            12
        ])
        .await;
        ctx.shared_store.insert(Arc::new(ChatopsTestEndpointOverride {
            base_url: mock_404.base_url.clone(),
        }));
        for i in 1..=10 {
            execute(
                &ctx,
                "UPDATE chatops_endpoints SET last_delivery_at = now() - interval '10 seconds' WHERE id = $1::bigint",
                vec![ep.id.into()],
            )
            .await;
            let (d_404_id, _) = event_platform::models::chatops_deliveries::enqueue_deduped(
                &ctx.db,
                ep.id,
                None,
                "speaker_submission_received",
                &format!("wrk-404-{i}"),
                payload_val.clone(),
                5,
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                dispatch_delivery_once(&ctx, d_404_id).await.unwrap(),
                "failed_permanent"
            );
            let r = chatops_deliveries::Entity::find_by_id(d_404_id)
                .one(&ctx.db)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(r.status, "failed");
            assert_eq!(r.attempt_count, 1);
            assert_eq!(r.http_status, Some(404));
        }

        let ep_disabled = chatops_endpoints::Entity::find_by_id(ep.id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert!(!ep_disabled.is_enabled);
        assert_eq!(ep_disabled.consecutive_failures, 10);
        assert_eq!(
            ep_disabled.auto_disabled_reason.as_deref(),
            Some("consecutive_permanent_failures")
        );

        let snap = ops::collect_snapshot(&ctx).await.unwrap();
        assert_eq!(snap.chatops_auto_disabled_endpoints, 1);
        assert!(snap
            .breaches()
            .contains(&"chatops_auto_disabled_endpoints_gt_0"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn expired_lease_sweep_reclaim_threshold_sweeps_capacity_seat_release_and_purge() {
    request::<App, _, _>(|_request, ctx| async move {
        let admin = create_admin(&ctx, "chatops-sweep-admin@example.test").await;
        let event_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("capacity", "4")],
        )
        .await;
        let ev = row(&ctx, &event_pid).await;

        let mock_ok = start_sequence_server(vec![
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            30
        ])
        .await;
        ctx.shared_store.insert(Arc::new(ChatopsTestEndpointOverride {
            base_url: mock_ok.base_url.clone(),
        }));

        // Disable min_endpoint_interval delay to avoid pacing friction in sweep assertions.
        let mut custom = (*AppSettings::get(&ctx).unwrap()).clone();
        custom.chatops.min_endpoint_interval_ms = 100;
        ctx.shared_store.insert(Arc::new(custom));

        let ep = seed_discord_endpoint(
            &ctx,
            admin.id,
            None,
            vec![
                "pending_registrations_threshold".to_string(),
                "pending_cfp_threshold".to_string(),
                "stalled_applications".to_string(),
                "event_capacity_threshold".to_string(),
                "email_delivery_spike".to_string(),
                "high_volume_seat_release".to_string(),
            ],
            json!({
                "pending_reg": 10,
                "pending_cfp": 5,
                "stale_hours": 48,
                "capacity_pcts": [75, 100],
                "email_failed_1h": 5,
                "seat_release_1h": 5
            }),
        )
        .await;

        // 1. Seed 15 pending attendee applications (one stalled 72h ago) + 5 pending CFP proposals + 5 failed emails.
        for i in 0..15 {
            let u = create_user(
                &ctx,
                &format!("pending-reg-{i}@example.test"),
                TEST_PASSWORD,
                true,
            )
            .await;
            execute(
                &ctx,
                &registration_insert_sql(
                    ev.id,
                    u.id,
                    &[("participation_type", "'attendee'"), ("status", "'pending'")],
                ),
                vec![],
            )
            .await;
            let app_ts = if i == 0 {
                "now() - interval '72 hours'"
            } else {
                "now() - interval '1 hour'"
            };
            execute(
                &ctx,
                &format!(
                    "INSERT INTO attendee_applications (pid, participation_id, participation_type, reason, submitted_at)
                     SELECT gen_random_uuid(), id, 'attendee', 'Want to learn cloud architecture cleanly', {app_ts}
                       FROM event_participations WHERE event_id = $1::bigint AND user_id = $2::bigint AND participation_type = 'attendee'"
                ),
                vec![ev.id.into(), u.id.into()],
            )
            .await;
        }

        for i in 0..5 {
            let sp = create_user(
                &ctx,
                &format!("pending-cfp-{i}@example.test"),
                TEST_PASSWORD,
                true,
            )
            .await;
            execute(
                &ctx,
                &registration_insert_sql(
                    ev.id,
                    sp.id,
                    &[("participation_type", "'speaker'"), ("status", "'pending'")],
                ),
                vec![],
            )
            .await;
            execute(
                &ctx,
                "INSERT INTO speaker_submissions (pid, participation_id, participation_type, topic_title, submitted_at)
                 SELECT gen_random_uuid(), id, 'speaker', $3::varchar, now() - interval '2 hours'
                   FROM event_participations WHERE event_id = $1::bigint AND user_id = $2::bigint AND participation_type = 'speaker'",
                vec![ev.id.into(), sp.id.into(), format!("CFP Talk {i}").into()],
            )
            .await;
        }

        let target_u = create_user(&ctx, "failed-mail@example.test", TEST_PASSWORD, true).await;
        execute(&ctx, &preference_insert_sql(target_u.id, &[]), vec![]).await;
        for i in 0..5 {
            execute(
                &ctx,
                "INSERT INTO email_notifications (pid, event_id, user_id, recipient_email, notification_type, status, failed_at, dedupe_key)
                 VALUES (gen_random_uuid(), $1::bigint, $2::bigint, $3::varchar, 'event_reminder_24h', 'failed', now() - interval '10 minutes', $4::varchar)",
                vec![
                    ev.id.into(),
                    target_u.id.into(),
                    target_u.email.clone().into(),
                    format!("fail-mail-{i}").into(),
                ],
            )
            .await;
        }

        // Run threshold sweep twice consecutively -> 1st creates 4 alerts, 2nd deduplicates all 4!
        let run1 = evaluate_threshold_sweeps(&ctx).await.unwrap();
        assert_eq!(run1.queued, 4, "{run1:?}");
        let run2 = evaluate_threshold_sweeps(&ctx).await.unwrap();
        assert_eq!(run2.queued, 0, "{run2:?}");
        assert_eq!(run2.deduplicated, 4, "{run2:?}");

        // 2. Capacity milestone hook fires once per crossed milestone.
        let mut ev_cap = ev.clone();
        ev_cap.registered_count = 3; // 3 / 4 = 75%
        assert_eq!(on_capacity_updated(&ctx, &ev_cap).await.unwrap(), 1);
        assert_eq!(on_capacity_updated(&ctx, &ev_cap).await.unwrap(), 0);
        ev_cap.registered_count = 4; // 4 / 4 = 100%
        assert_eq!(on_capacity_updated(&ctx, &ev_cap).await.unwrap(), 1);

        // 3. High-volume seat release hook (>= 5 within 60m) fires once per 2h bucket.
        for i in 0..5 {
            let rel_u = create_user(
                &ctx,
                &format!("rel-seat-{i}@example.test"),
                TEST_PASSWORD,
                true,
            )
            .await;
            execute(
                &ctx,
                &registration_insert_sql(
                    ev.id,
                    rel_u.id,
                    &[
                        ("participation_type", "'attendee'"),
                        ("status", "'cancelled'"),
                        ("cancelled_at", "now() - interval '5 minutes'"),
                    ],
                ),
                vec![],
            )
            .await;
        }
        assert_eq!(on_seat_released(&ctx, ev.id).await.unwrap(), 1);
        assert_eq!(on_seat_released(&ctx, ev.id).await.unwrap(), 0);

        // 4. Lease expiry reclaim via chatops_sweep recovers a crashed 'delivering' row without duplicate delivery.
        let payload_val =
            serde_json::to_value(sample_alert(ChatopsTriggerType::ChatopsTest)).unwrap();
        let (crashed_id, _) = event_platform::models::chatops_deliveries::enqueue_deduped(
            &ctx.db,
            ep.id,
            Some(ev.id),
            "chatops_test",
            "wrk-crashed-lease",
            payload_val.clone(),
            5,
        )
        .await
        .unwrap()
        .unwrap();
        execute(
            &ctx,
            "UPDATE chatops_deliveries
                SET status = 'delivering',
                    lease_token = gen_random_uuid(),
                    lease_expires_at = now() - interval '10 minutes',
                    attempt_count = 1
              WHERE id = $1::bigint",
            vec![crashed_id.into()],
        )
        .await;
        execute(
            &ctx,
            "UPDATE chatops_endpoints SET last_delivery_at = now() - interval '10 seconds' WHERE id = $1::bigint",
            vec![ep.id.into()],
        )
        .await;

        let sweep = chatops_sweep::run_sweep(&ctx).await.unwrap();
        assert!(sweep.reclaimed_leases >= 1, "{sweep:?}");
        let recovered = chatops_deliveries::Entity::find_by_id(crashed_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recovered.status, "sent");

        // 5. purge_history deletes old sent/failed rows while keeping fresh sent and all pending rows.
        let (old_id, _) = event_platform::models::chatops_deliveries::enqueue_deduped(
            &ctx.db,
            ep.id,
            Some(ev.id),
            "chatops_test",
            "wrk-old-sent",
            payload_val.clone(),
            1,
        )
        .await
        .unwrap()
        .unwrap();
        execute(
            &ctx,
            "UPDATE chatops_deliveries SET status = 'sent', sent_at = now() - interval '90 days', created_at = now() - interval '90 days' WHERE id = $1::bigint",
            vec![old_id.into()],
        )
        .await;
        let (old_pending_id, _) = event_platform::models::chatops_deliveries::enqueue_deduped(
            &ctx.db,
            ep.id,
            Some(ev.id),
            "chatops_test",
            "wrk-old-pending",
            payload_val,
            1,
        )
        .await
        .unwrap()
        .unwrap();
        execute(
            &ctx,
            "UPDATE chatops_deliveries SET created_at = now() - interval '90 days' WHERE id = $1::bigint",
            vec![old_pending_id.into()],
        )
        .await;

        let purged = purge_history::purge_chatops_deliveries(&ctx.db, 60, 100)
            .await
            .unwrap();
        assert_eq!(purged, 1);
        assert!(chatops_deliveries::Entity::find_by_id(old_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .is_none());
        assert!(chatops_deliveries::Entity::find_by_id(old_pending_id)
            .one(&ctx.db)
            .await
            .unwrap()
            .is_some());
    })
    .await;
}
