//! Zero-PII domain trigger hooks & periodic threshold evaluator (`P3-F03`).

use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, EntityTrait, Statement};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        chatops_deliveries,
        chatops_endpoints::{self, ChatopsTriggerType, Model as EndpointModel},
        events, speaker_submissions,
    },
    services::{
        chatops::formatters::{
            sanitize_alert_text, ChatopsAlertPayload, ChatopsFact, ChatopsSeverity,
        },
        ops,
    },
    settings::AppSettings,
    workers::chatops_dispatch::{ChatOpsDispatchArgs, ChatOpsDispatchWorker},
};

/// Outcome counters returned by [`evaluate_threshold_sweeps`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThresholdSweepReport {
    pub queued: usize,
    pub deduplicated: usize,
}

fn stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

async fn db_now<C: ConnectionTrait>(db: &C) -> Result<DateTime<Utc>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT now() AS now_ts",
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("SELECT now() returned no row".to_string()))?;
    let dt: chrono::DateTime<chrono::FixedOffset> = row.try_get("", "now_ts")?;
    Ok(dt.with_timezone(&Utc))
}

/// Persist a deduplicated `chatops_deliveries` row and enqueue [`ChatOpsDispatchWorker`].
/// Returns `Ok(true)` if a new row was created, `Ok(false)` if deduplicated or disabled.
///
/// # Errors
/// Returns [`AppError`] on database or serialization error.
pub async fn enqueue_delivery(
    ctx: &AppContext,
    endpoint: &EndpointModel,
    event_id: Option<i64>,
    trigger_type: ChatopsTriggerType,
    dedupe_key: &str,
    alert: &ChatopsAlertPayload,
    max_attempts: i16,
) -> Result<bool, AppError> {
    let payload_json = serde_json::to_value(alert)
        .map_err(|e| AppError::Internal(format!("chatops payload encode failed: {e}")))?;
    let inserted = chatops_deliveries::enqueue_deduped(
        &ctx.db,
        endpoint.id,
        event_id,
        trigger_type.as_str(),
        dedupe_key,
        payload_json,
        max_attempts,
    )
    .await?;

    let Some((delivery_id, _pid)) = inserted else {
        return Ok(false);
    };

    let args = ChatOpsDispatchArgs { delivery_id };
    let key = args.unique_key();
    match ChatOpsDispatchWorker::perform_later_unique(ctx, args, key).await {
        Ok(_) => {
            if let Err(err) = chatops_deliveries::mark_enqueued(&ctx.db, delivery_id).await {
                tracing::warn!(
                    delivery_id,
                    error = %err,
                    "failed to stamp last_enqueued_at on chatops_deliveries"
                );
            }
        }
        Err(err) => {
            tracing::warn!(
                delivery_id,
                endpoint_pid = %endpoint.pid,
                trigger_type = trigger_type.as_str(),
                error = %err,
                "failed to enqueue ChatOpsDispatchWorker; chatops_sweep will recover"
            );
        }
    }
    Ok(true)
}

/// Real-time hook when a new speaker CFP proposal is submitted (`speaker_submission_received`).
/// Strictly emits zero attendee/speaker PII.
///
/// # Errors
/// Returns [`AppError`] on database error.
pub async fn on_speaker_submission_received(
    ctx: &AppContext,
    submission: &speaker_submissions::Model,
    event: &events::Model,
) -> Result<usize, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.chatops.enabled {
        return Ok(0);
    }
    let endpoints = chatops_endpoints::find_active_matching_trigger(
        &ctx.db,
        ChatopsTriggerType::SpeakerSubmissionReceived,
        Some(event.id),
    )
    .await?;
    if endpoints.is_empty() {
        return Ok(0);
    }

    let safe_topic = sanitize_alert_text(&submission.topic_title, 120);
    let mut facts = Vec::with_capacity(2);
    if !submission.tags.is_empty() {
        facts.push(ChatopsFact {
            label: "Tags".to_string(),
            value: sanitize_alert_text(&submission.tags.join(", "), 120),
        });
    }
    if let Some(mins) = submission.estimated_duration_minutes {
        facts.push(ChatopsFact {
            label: "Duration".to_string(),
            value: format!("{mins} min"),
        });
    }
    let alert = ChatopsAlertPayload {
        trigger_type: ChatopsTriggerType::SpeakerSubmissionReceived,
        severity: ChatopsSeverity::Info,
        title: "New speaker proposal submitted".to_string(),
        summary: format!("Proposal \"{safe_topic}\" is awaiting CFP review."),
        event_pid: Some(event.pid),
        event_title: Some(sanitize_alert_text(&event.title, 140)),
        deep_link_path: format!("/admin/submissions/{}", submission.pid),
        facts,
        occurred_at: Utc::now().to_rfc3339(),
    };

    let mut created = 0usize;
    for endpoint in &endpoints {
        let dedupe_key = format!("speaker_sub:{}:{}", endpoint.id, submission.id);
        if enqueue_delivery(
            ctx,
            endpoint,
            Some(event.id),
            ChatopsTriggerType::SpeakerSubmissionReceived,
            &dedupe_key,
            &alert,
            settings.chatops.max_attempts,
        )
        .await?
        {
            created += 1;
        }
    }
    Ok(created)
}

/// Real-time hook invoked when confirmed registrations increase on an event (`event_capacity_threshold`).
/// Deduplicates per `(endpoint, event, capacity, milestone_pct)` so each milestone fires once per capacity target.
///
/// # Errors
/// Returns [`AppError`] on database error.
pub async fn on_capacity_updated(
    ctx: &AppContext,
    event: &events::Model,
) -> Result<usize, AppError> {
    if event.capacity <= 0 || event.registered_count <= 0 {
        return Ok(0);
    }
    let settings = AppSettings::get(ctx)?;
    if !settings.chatops.enabled {
        return Ok(0);
    }

    let endpoints = chatops_endpoints::find_active_matching_trigger(
        &ctx.db,
        ChatopsTriggerType::EventCapacityThreshold,
        Some(event.id),
    )
    .await?;
    if endpoints.is_empty() {
        return Ok(0);
    }

    let pct = (i64::from(event.registered_count) * 100) / i64::from(event.capacity);
    let now_rfc3339 = Utc::now().to_rfc3339();
    let mut created = 0usize;

    for endpoint in &endpoints {
        let milestones = endpoint.parsed_threshold_config().effective_capacity_pcts();
        for milestone in milestones {
            if pct < i64::from(milestone) {
                continue;
            }
            let severity = if milestone >= 100 {
                ChatopsSeverity::Warning
            } else {
                ChatopsSeverity::Info
            };
            let alert = ChatopsAlertPayload {
                trigger_type: ChatopsTriggerType::EventCapacityThreshold,
                severity,
                title: format!("Event reached {milestone}% registration capacity"),
                summary: format!(
                    "{} of {} confirmed seats filled ({pct}%).",
                    event.registered_count, event.capacity
                ),
                event_pid: Some(event.pid),
                event_title: Some(sanitize_alert_text(&event.title, 140)),
                deep_link_path: format!("/admin/events/{}", event.pid),
                facts: vec![
                    ChatopsFact {
                        label: "Milestone".to_string(),
                        value: format!("{milestone}%"),
                    },
                    ChatopsFact {
                        label: "Confirmed / Capacity".to_string(),
                        value: format!("{} / {}", event.registered_count, event.capacity),
                    },
                ],
                occurred_at: now_rfc3339.clone(),
            };
            let dedupe_key = format!(
                "cap:{}:{}:{}:{}",
                endpoint.id, event.id, event.capacity, milestone
            );
            if enqueue_delivery(
                ctx,
                endpoint,
                Some(event.id),
                ChatopsTriggerType::EventCapacityThreshold,
                &dedupe_key,
                &alert,
                settings.chatops.max_attempts,
            )
            .await?
            {
                created += 1;
            }
        }
    }
    Ok(created)
}

/// Optional soft hook (`high_volume_seat_release`) invoked when an attendee releases or cancels a confirmed seat.
/// Checks rolling 60-minute release volume against each subscribed endpoint's threshold (`2h` dedupe bucket).
///
/// # Errors
/// Returns [`AppError`] on database error.
pub async fn on_seat_released(ctx: &AppContext, event_id: i64) -> Result<usize, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.chatops.enabled {
        return Ok(0);
    }

    let endpoints = chatops_endpoints::find_active_matching_trigger(
        &ctx.db,
        ChatopsTriggerType::HighVolumeSeatRelease,
        Some(event_id),
    )
    .await?;
    if endpoints.is_empty() {
        return Ok(0);
    }

    let Some(event) = events::Entity::find_by_id(event_id).one(&ctx.db).await? else {
        return Ok(0);
    };
    let row = ctx
        .db
        .query_one_raw(stmt(
            r"SELECT COUNT(*)::bigint AS released_1h
                FROM event_participations
               WHERE event_id = $1::bigint
                 AND participation_type = 'attendee'
                 AND (
                   (reconfirmation_status IN ('released', 'auto_released')
                    AND reconfirmation_responded_at >= now() - interval '60 minutes')
                   OR (status = 'cancelled'
                       AND cancelled_at >= now() - interval '60 minutes')
                 )",
            vec![event_id.into()],
        ))
        .await?;
    let released_1h = row
        .and_then(|r| r.try_get::<i64>("", "released_1h").ok())
        .unwrap_or(0);
    if released_1h <= 0 {
        return Ok(0);
    }

    let now_utc = db_now(&ctx.db).await?;
    let bucket_2h = now_utc.timestamp().div_euclid(2 * 3600);
    let now_rfc3339 = now_utc.to_rfc3339();
    let mut created = 0usize;

    for endpoint in &endpoints {
        let threshold = endpoint
            .parsed_threshold_config()
            .effective_seat_release_1h();
        if released_1h < i64::from(threshold) {
            continue;
        }
        let alert = ChatopsAlertPayload {
            trigger_type: ChatopsTriggerType::HighVolumeSeatRelease,
            severity: ChatopsSeverity::Warning,
            title: "High-volume seat release spike".to_string(),
            summary: format!(
                "{released_1h} confirmed seats were released or cancelled in the last 60 minutes (threshold {threshold})."
            ),
            event_pid: Some(event.pid),
            event_title: Some(sanitize_alert_text(&event.title, 140)),
            deep_link_path: format!("/admin/events/{}?tab=registrations", event.pid),
            facts: vec![
                ChatopsFact {
                    label: "Released (60m)".to_string(),
                    value: released_1h.to_string(),
                },
                ChatopsFact {
                    label: "Threshold".to_string(),
                    value: threshold.to_string(),
                },
            ],
            occurred_at: now_rfc3339.clone(),
        };
        let dedupe_key = format!("seat_release:{}:{}:{bucket_2h}", endpoint.id, event.id);
        if enqueue_delivery(
            ctx,
            endpoint,
            Some(event.id),
            ChatopsTriggerType::HighVolumeSeatRelease,
            &dedupe_key,
            &alert,
            settings.chatops.max_attempts,
        )
        .await?
        {
            created += 1;
        }
    }

    Ok(created)
}

#[derive(Debug, Clone)]
struct EventQueueStat {
    event_id: i64,
    event_pid: Uuid,
    event_title: String,
    count: i64,
    oldest_hours: Option<i64>,
}

async fn query_published_pending_attendees(
    db: &impl ConnectionTrait,
) -> Result<Vec<EventQueueStat>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            r"SELECT e.id AS event_id,
                     e.pid AS event_pid,
                     e.title AS event_title,
                     COUNT(ep.id)::bigint AS cnt
                FROM events e
                JOIN event_participations ep ON ep.event_id = e.id
               WHERE e.status = 'published'
                 AND ep.participation_type = 'attendee'
                 AND ep.status = 'pending'
               GROUP BY e.id, e.pid, e.title
               ORDER BY e.id ASC",
        ))
        .await?;
    rows.into_iter()
        .map(|r| {
            Ok(EventQueueStat {
                event_id: r.try_get("", "event_id")?,
                event_pid: r.try_get("", "event_pid")?,
                event_title: r.try_get("", "event_title")?,
                count: r.try_get("", "cnt")?,
                oldest_hours: None,
            })
        })
        .collect()
}

async fn query_published_pending_cfp(
    db: &impl ConnectionTrait,
) -> Result<Vec<EventQueueStat>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            r"SELECT e.id AS event_id,
                     e.pid AS event_pid,
                     e.title AS event_title,
                     COUNT(ep.id)::bigint AS cnt
                FROM events e
                JOIN event_participations ep ON ep.event_id = e.id
               WHERE e.status = 'published'
                 AND ep.participation_type = 'speaker'
                 AND ep.status = 'pending'
               GROUP BY e.id, e.pid, e.title
               ORDER BY e.id ASC",
        ))
        .await?;
    rows.into_iter()
        .map(|r| {
            Ok(EventQueueStat {
                event_id: r.try_get("", "event_id")?,
                event_pid: r.try_get("", "event_pid")?,
                event_title: r.try_get("", "event_title")?,
                count: r.try_get("", "cnt")?,
                oldest_hours: None,
            })
        })
        .collect()
}

async fn query_stalled_applications_for_hours(
    db: &impl ConnectionTrait,
    stale_hours: i32,
) -> Result<Vec<EventQueueStat>, DbErr> {
    let rows = db
        .query_all_raw(stmt(
            r"SELECT e.id AS event_id,
                     e.pid AS event_pid,
                     e.title AS event_title,
                     COUNT(ep.id)::bigint AS cnt,
                     FLOOR(EXTRACT(EPOCH FROM (now() - MIN(COALESCE(aa.submitted_at, ss.submitted_at, ep.created_at)))) / 3600.0)::bigint AS oldest_hours
                FROM events e
                JOIN event_participations ep ON ep.event_id = e.id
                LEFT JOIN attendee_applications aa ON aa.participation_id = ep.id
                LEFT JOIN speaker_submissions ss ON ss.participation_id = ep.id
               WHERE e.status = 'published'
                 AND ep.status = 'pending'
                 AND COALESCE(aa.submitted_at, ss.submitted_at, ep.created_at)
                     <= now() - make_interval(hours => $1::integer)
               GROUP BY e.id, e.pid, e.title
               ORDER BY e.id ASC",
            vec![stale_hours.into()],
        ))
        .await?;
    rows.into_iter()
        .map(|r| {
            Ok(EventQueueStat {
                event_id: r.try_get("", "event_id")?,
                event_pid: r.try_get("", "event_pid")?,
                event_title: r.try_get("", "event_title")?,
                count: r.try_get("", "cnt")?,
                oldest_hours: r.try_get("", "oldest_hours")?,
            })
        })
        .collect()
}

/// Evaluate queue thresholds (`pending_registrations_threshold`, `pending_cfp_threshold`,
/// `stalled_applications`) and `ops.rs` `email_delivery_spike` metrics, enqueueing bucketed
/// zero-PII alerts. Idempotent across consecutive runs in the same time bucket.
///
/// # Errors
/// Returns [`AppError`] on database or `ops::collect_snapshot` error.
pub async fn evaluate_threshold_sweeps(ctx: &AppContext) -> Result<ThresholdSweepReport, AppError> {
    let settings = AppSettings::get(ctx)?;
    if !settings.chatops.enabled {
        return Ok(ThresholdSweepReport::default());
    }

    let now_utc = db_now(&ctx.db).await?;
    let now_ts = now_utc.timestamp();
    let now_rfc3339 = now_utc.to_rfc3339();
    let bucket_6h = now_ts.div_euclid(6 * 3600);
    let bucket_12h = now_ts.div_euclid(12 * 3600);
    let bucket_24h = now_ts.div_euclid(24 * 3600);
    let bucket_1h = now_ts.div_euclid(3600);

    let mut report = ThresholdSweepReport::default();

    // 1. Pending registrations threshold (6h dedupe bucket)
    let all_reg_endpoints = query_all_enabled_endpoints_for_trigger(
        &ctx.db,
        ChatopsTriggerType::PendingRegistrationsThreshold,
    )
    .await?;
    if !all_reg_endpoints.is_empty() {
        let stats = query_published_pending_attendees(&ctx.db).await?;
        for ep in &all_reg_endpoints {
            let threshold = ep.parsed_threshold_config().effective_pending_reg();
            for stat in &stats {
                if ep.event_id.is_some() && ep.event_id != Some(stat.event_id) {
                    continue;
                }
                if stat.count < i64::from(threshold) {
                    continue;
                }
                let alert = ChatopsAlertPayload {
                    trigger_type: ChatopsTriggerType::PendingRegistrationsThreshold,
                    severity: ChatopsSeverity::Warning,
                    title: "Pending attendee review queue threshold reached".to_string(),
                    summary: format!(
                        "{} pending attendee applications are awaiting review (threshold {threshold}).",
                        stat.count
                    ),
                    event_pid: Some(stat.event_pid),
                    event_title: Some(sanitize_alert_text(&stat.event_title, 140)),
                    deep_link_path: format!("/admin/events/{}?tab=registrations", stat.event_pid),
                    facts: vec![
                        ChatopsFact {
                            label: "Pending Applications".to_string(),
                            value: stat.count.to_string(),
                        },
                        ChatopsFact {
                            label: "Threshold".to_string(),
                            value: threshold.to_string(),
                        },
                    ],
                    occurred_at: now_rfc3339.clone(),
                };
                let dedupe_key = format!("pending_reg:{}:{}:{bucket_6h}", ep.id, stat.event_id);
                if enqueue_delivery(
                    ctx,
                    ep,
                    Some(stat.event_id),
                    ChatopsTriggerType::PendingRegistrationsThreshold,
                    &dedupe_key,
                    &alert,
                    settings.chatops.max_attempts,
                )
                .await?
                {
                    report.queued += 1;
                } else {
                    report.deduplicated += 1;
                }
            }
        }
    }

    // 2. Pending CFP proposals threshold (12h dedupe bucket)
    let cfp_endpoints =
        query_all_enabled_endpoints_for_trigger(&ctx.db, ChatopsTriggerType::PendingCfpThreshold)
            .await?;
    if !cfp_endpoints.is_empty() {
        let stats = query_published_pending_cfp(&ctx.db).await?;
        for ep in &cfp_endpoints {
            let threshold = ep.parsed_threshold_config().effective_pending_cfp();
            for stat in &stats {
                if ep.event_id.is_some() && ep.event_id != Some(stat.event_id) {
                    continue;
                }
                if stat.count < i64::from(threshold) {
                    continue;
                }
                let alert = ChatopsAlertPayload {
                    trigger_type: ChatopsTriggerType::PendingCfpThreshold,
                    severity: ChatopsSeverity::Warning,
                    title: "Pending speaker CFP queue threshold reached".to_string(),
                    summary: format!(
                        "{} speaker proposals are pending review (threshold {threshold}).",
                        stat.count
                    ),
                    event_pid: Some(stat.event_pid),
                    event_title: Some(sanitize_alert_text(&stat.event_title, 140)),
                    deep_link_path: format!("/admin/events/{}?tab=speakers", stat.event_pid),
                    facts: vec![
                        ChatopsFact {
                            label: "Pending Proposals".to_string(),
                            value: stat.count.to_string(),
                        },
                        ChatopsFact {
                            label: "Threshold".to_string(),
                            value: threshold.to_string(),
                        },
                    ],
                    occurred_at: now_rfc3339.clone(),
                };
                let dedupe_key = format!("pending_cfp:{}:{}:{bucket_12h}", ep.id, stat.event_id);
                if enqueue_delivery(
                    ctx,
                    ep,
                    Some(stat.event_id),
                    ChatopsTriggerType::PendingCfpThreshold,
                    &dedupe_key,
                    &alert,
                    settings.chatops.max_attempts,
                )
                .await?
                {
                    report.queued += 1;
                } else {
                    report.deduplicated += 1;
                }
            }
        }
    }

    // 3. Stalled pending attendee/speaker applications (24h dedupe bucket)
    let stalled_endpoints =
        query_all_enabled_endpoints_for_trigger(&ctx.db, ChatopsTriggerType::StalledApplications)
            .await?;
    if !stalled_endpoints.is_empty() {
        let default_stale_hours =
            i32::try_from(settings.registration.default_stale_pending_hours).unwrap_or(48);
        for ep in &stalled_endpoints {
            let stale_hours = ep
                .parsed_threshold_config()
                .effective_stale_hours(default_stale_hours);
            let stats = query_stalled_applications_for_hours(&ctx.db, stale_hours).await?;
            for stat in &stats {
                if ep.event_id.is_some() && ep.event_id != Some(stat.event_id) {
                    continue;
                }
                if stat.count <= 0 {
                    continue;
                }
                let oldest_h = stat.oldest_hours.unwrap_or(i64::from(stale_hours));
                let alert = ChatopsAlertPayload {
                    trigger_type: ChatopsTriggerType::StalledApplications,
                    severity: ChatopsSeverity::Warning,
                    title: "Stalled applications exceeding SLA".to_string(),
                    summary: format!(
                        "{} pending applications have waited over {stale_hours}h (oldest {oldest_h}h).",
                        stat.count
                    ),
                    event_pid: Some(stat.event_pid),
                    event_title: Some(sanitize_alert_text(&stat.event_title, 140)),
                    deep_link_path: format!("/admin/events/{}?tab=registrations", stat.event_pid),
                    facts: vec![
                        ChatopsFact {
                            label: "Stalled Count".to_string(),
                            value: stat.count.to_string(),
                        },
                        ChatopsFact {
                            label: "Oldest Age".to_string(),
                            value: format!("{oldest_h}h (SLA {stale_hours}h)"),
                        },
                    ],
                    occurred_at: now_rfc3339.clone(),
                };
                let dedupe_key = format!("stalled:{}:{}:{bucket_24h}", ep.id, stat.event_id);
                if enqueue_delivery(
                    ctx,
                    ep,
                    Some(stat.event_id),
                    ChatopsTriggerType::StalledApplications,
                    &dedupe_key,
                    &alert,
                    settings.chatops.max_attempts,
                )
                .await?
                {
                    report.queued += 1;
                } else {
                    report.deduplicated += 1;
                }
            }
        }
    }

    // 4. Community-only email delivery spikes via ops::collect_snapshot (1h bucket per metric kind)
    let email_endpoints = chatops_endpoints::find_active_matching_trigger(
        &ctx.db,
        ChatopsTriggerType::EmailDeliverySpike,
        None,
    )
    .await?;
    if !email_endpoints.is_empty() {
        let snap = ops::collect_snapshot(ctx)
            .await
            .map_err(|e| AppError::Internal(format!("ops snapshot failed: {e}")))?;

        for ep in &email_endpoints {
            let failed_threshold =
                i64::from(ep.parsed_threshold_config().effective_email_failed_1h());
            let mut spikes: Vec<(&'static str, String, String, Vec<ChatopsFact>)> = Vec::new();
            if snap.email_failed_1h >= failed_threshold {
                spikes.push((
                    "email_failed_1h",
                    "Email delivery failure spike detected".to_string(),
                    format!(
                        "{} email deliveries failed in the last hour (threshold {failed_threshold}).",
                        snap.email_failed_1h
                    ),
                    vec![
                        ChatopsFact {
                            label: "Failed (1h)".to_string(),
                            value: snap.email_failed_1h.to_string(),
                        },
                        ChatopsFact {
                            label: "Threshold".to_string(),
                            value: failed_threshold.to_string(),
                        },
                    ],
                ));
            }
            if snap.email_bounces_24h > ops::EMAIL_BOUNCES_24H_THRESHOLD {
                spikes.push((
                    "email_bounces_24h",
                    "Elevated 24h email bounce volume".to_string(),
                    format!(
                        "{} email bounces recorded in the last 24 hours (threshold {}).",
                        snap.email_bounces_24h,
                        ops::EMAIL_BOUNCES_24H_THRESHOLD
                    ),
                    vec![ChatopsFact {
                        label: "Bounces (24h)".to_string(),
                        value: snap.email_bounces_24h.to_string(),
                    }],
                ));
            }
            if snap.email_complaints_24h > ops::EMAIL_COMPLAINTS_24H_THRESHOLD {
                spikes.push((
                    "email_complaints_24h",
                    "Email spam complaint threshold breached".to_string(),
                    format!(
                        "{} email spam complaints recorded in the last 24 hours.",
                        snap.email_complaints_24h
                    ),
                    vec![ChatopsFact {
                        label: "Complaints (24h)".to_string(),
                        value: snap.email_complaints_24h.to_string(),
                    }],
                ));
            }

            for (metric_kind, title, summary, facts) in spikes {
                let alert = ChatopsAlertPayload {
                    trigger_type: ChatopsTriggerType::EmailDeliverySpike,
                    severity: ChatopsSeverity::Critical,
                    title,
                    summary,
                    event_pid: None,
                    event_title: None,
                    deep_link_path: "/admin/health".to_string(),
                    facts,
                    occurred_at: now_rfc3339.clone(),
                };
                let dedupe_key = format!("email_spike:{}:{metric_kind}:{bucket_1h}", ep.id);
                if enqueue_delivery(
                    ctx,
                    ep,
                    None,
                    ChatopsTriggerType::EmailDeliverySpike,
                    &dedupe_key,
                    &alert,
                    settings.chatops.max_attempts,
                )
                .await?
                {
                    report.queued += 1;
                } else {
                    report.deduplicated += 1;
                }
            }
        }
    }

    Ok(report)
}

async fn query_all_enabled_endpoints_for_trigger(
    db: &impl ConnectionTrait,
    trigger: ChatopsTriggerType,
) -> Result<Vec<EndpointModel>, DbErr> {
    chatops_endpoints::Entity::find()
        .from_raw_sql(stmt(
            r"SELECT id, pid, name, provider, event_id, secret_ciphertext, secret_nonce, secret_hint,
                     telegram_chat_id, telegram_thread_id, enabled_triggers, threshold_config,
                     is_enabled, consecutive_failures, auto_disabled_reason, last_delivery_at,
                     created_by, updated_by, created_at, updated_at
                FROM chatops_endpoints
               WHERE is_enabled = true
                 AND $1::text = ANY(enabled_triggers)
               ORDER BY id ASC",
            vec![trigger.as_str().into()],
        ))
        .all(db)
        .await
}
