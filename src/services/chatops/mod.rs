//! Organizer ChatOps outbound webhooks (`P3-F03`): encryption, formatting, triggers, and Admin CRUD.

pub mod crypto;
pub mod formatters;
pub mod triggers;

use std::str::FromStr;

use chrono::Utc;
use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DbBackend, EntityTrait,
    QueryFilter, QuerySelect, Statement, Value,
};
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    extractors::valid_json::clean_single_line,
    models::{
        admin_audit_logs::{AuditPayload, Model as AuditModel},
        chatops_deliveries::{self, ChatopsDeliveryStatus},
        chatops_endpoints::{
            self, validate_enabled_triggers, ChatopsProvider, ChatopsThresholdConfig,
            ChatopsTriggerType,
        },
        events,
    },
    services::{
        begin_locking_tx,
        chatops::{
            crypto::{build_secret_hint, seal_secret, ChatopsEncryptionKey, ChatopsSecret},
            formatters::{sanitize_alert_text, ChatopsAlertPayload, ChatopsFact, ChatopsSeverity},
        },
        egress_guard::{
            build_telegram_send_url, validate_provider_url, validate_telegram_bot_token,
        },
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
    views::{
        chatops::{
            ChatopsDeliveryListResponse, ChatopsDeliveryView, ChatopsEndpointListResponse,
            ChatopsEndpointView, ChatopsTestPingResponse, CreateChatopsEndpointRequest,
            UpdateChatopsEndpointRequest,
        },
        common::{rfc3339, PageMeta},
    },
    workers::chatops_dispatch::{ChatOpsDispatchArgs, ChatOpsDispatchWorker},
};

const CREATE_ADVISORY_LOCK_KEY: i64 = 0x0063_6861_746f_7073;

#[derive(Debug, Default)]
pub struct EndpointListFilter {
    pub event_id: Option<Uuid>,
    pub provider: Option<ChatopsProvider>,
}

#[derive(Debug)]
pub struct DeliveryListFilter {
    pub endpoint_id: Option<Uuid>,
    pub event_id: Option<Uuid>,
    pub status: Option<ChatopsDeliveryStatus>,
    pub trigger_type: Option<ChatopsTriggerType>,
    pub page: u64,
    pub page_size: u64,
}

impl Default for DeliveryListFilter {
    fn default() -> Self {
        Self {
            endpoint_id: None,
            event_id: None,
            status: None,
            trigger_type: None,
            page: 1,
            page_size: 20,
        }
    }
}

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

fn validate_endpoint_name(raw: &str) -> Result<String, AppError> {
    let clean = clean_single_line(raw).map_err(|_| {
        AppError::validation(
            "name",
            "invalid_characters",
            "Endpoint name must be a single line without control characters.",
        )
    })?;
    let trimmed = clean.trim();
    let len = trimmed.chars().count();
    if !(1..=100).contains(&len) {
        return Err(AppError::validation(
            "name",
            "invalid_length",
            "Endpoint name must be between 1 and 100 characters.",
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_provider_credential(
    provider: ChatopsProvider,
    webhook_url: Option<&str>,
    telegram_bot_token: Option<&str>,
    telegram_chat_id_present: bool,
    telegram_thread_id: Option<i32>,
) -> Result<ChatopsSecret, AppError> {
    if let Some(tid) = telegram_thread_id {
        if tid <= 0 {
            return Err(AppError::validation(
                "telegram_thread_id",
                "out_of_range",
                "Telegram thread ID must be a positive integer.",
            ));
        }
    }

    match provider {
        ChatopsProvider::Discord | ChatopsProvider::Slack => {
            if telegram_bot_token.is_some()
                || telegram_chat_id_present
                || telegram_thread_id.is_some()
            {
                return Err(AppError::validation(
                    "provider",
                    "unexpected_telegram_fields",
                    "Telegram credentials cannot be supplied for Discord or Slack endpoints.",
                ));
            }
            let raw_url = webhook_url
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppError::validation(
                        "webhook_url",
                        "required",
                        "A valid HTTPS webhook URL is required.",
                    )
                })?;
            let normalized = validate_provider_url(provider.into_egress_provider(), raw_url)
                .map_err(|e| AppError::ChatopsEgressBlocked(e.message))?;
            Ok(ChatopsSecret::new(normalized.to_string()))
        }
        ChatopsProvider::Telegram => {
            if webhook_url.is_some() {
                return Err(AppError::validation(
                    "webhook_url",
                    "unexpected_webhook_url",
                    "Telegram endpoints must supply telegram_bot_token and telegram_chat_id, not webhook_url.",
                ));
            }
            let raw_token = telegram_bot_token
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    AppError::validation(
                        "telegram_bot_token",
                        "required",
                        "A valid Telegram bot token is required.",
                    )
                })?;
            let token = validate_telegram_bot_token(raw_token)
                .map_err(|e| AppError::ChatopsEgressBlocked(e.message))?;
            let _ = build_telegram_send_url(&token)
                .map_err(|e| AppError::ChatopsEgressBlocked(e.message))?;
            Ok(ChatopsSecret::new(token))
        }
    }
}

fn endpoint_model_to_view(
    model: &chatops_endpoints::Model,
    event_brief: Option<(Uuid, String)>,
) -> Result<ChatopsEndpointView, AppError> {
    let provider = ChatopsProvider::from_str(&model.provider)
        .map_err(|e| AppError::Internal(format!("invalid chatops provider in DB: {e}")))?;
    let enabled_triggers = model
        .enabled_triggers
        .iter()
        .map(|s| ChatopsTriggerType::from_str(s))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| AppError::Internal(format!("invalid chatops trigger in DB: {e}")))?;
    Ok(ChatopsEndpointView {
        id: model.pid,
        name: model.name.clone(),
        provider,
        event_id: event_brief.as_ref().map(|(pid, _)| *pid),
        event_title: event_brief.map(|(_, title)| title),
        secret_hint: model.secret_hint.clone(),
        telegram_chat_id: model.telegram_chat_id,
        telegram_thread_id: model.telegram_thread_id,
        enabled_triggers,
        threshold_config: model.parsed_threshold_config(),
        is_enabled: model.is_enabled,
        consecutive_failures: model.consecutive_failures,
        auto_disabled_reason: model.auto_disabled_reason.clone(),
        last_delivery_at: model.last_delivery_at.map(rfc3339),
        created_at: rfc3339(model.created_at),
        updated_at: rfc3339(model.updated_at),
    })
}

async fn load_event_brief<C: ConnectionTrait>(
    db: &C,
    event_id: Option<i64>,
) -> Result<Option<(Uuid, String)>, AppError> {
    let Some(eid) = event_id else {
        return Ok(None);
    };
    let ev = events::Entity::find_by_id(eid)
        .one(db)
        .await?
        .ok_or_else(|| AppError::Internal("chatops endpoint references missing event".into()))?;
    Ok(Some((ev.pid, ev.title)))
}

fn delivery_row_to_view(row: &sea_orm::QueryResult) -> Result<ChatopsDeliveryView, AppError> {
    let provider_str: String = row.try_get("", "provider")?;
    let trigger_str: String = row.try_get("", "trigger_type")?;
    let status_str: String = row.try_get("", "status")?;
    let provider = ChatopsProvider::from_str(&provider_str)
        .map_err(|e| AppError::Internal(format!("invalid provider in delivery row: {e}")))?;
    let trigger_type = ChatopsTriggerType::from_str(&trigger_str)
        .map_err(|e| AppError::Internal(format!("invalid trigger_type in delivery row: {e}")))?;
    let status = ChatopsDeliveryStatus::from_str(&status_str)
        .map_err(|e| AppError::Internal(format!("invalid status in delivery row: {e}")))?;
    let next_attempt_at: chrono::DateTime<chrono::FixedOffset> =
        row.try_get("", "next_attempt_at")?;
    let sent_at: Option<chrono::DateTime<chrono::FixedOffset>> = row.try_get("", "sent_at")?;
    let created_at: chrono::DateTime<chrono::FixedOffset> = row.try_get("", "created_at")?;

    Ok(ChatopsDeliveryView {
        id: row.try_get("", "pid")?,
        endpoint_id: row.try_get("", "endpoint_pid")?,
        endpoint_name: row.try_get("", "endpoint_name")?,
        provider,
        event_id: row.try_get("", "event_pid")?,
        event_title: row.try_get("", "event_title")?,
        trigger_type,
        status,
        attempt_count: row.try_get("", "attempt_count")?,
        max_attempts: row.try_get("", "max_attempts")?,
        http_status: row.try_get("", "http_status")?,
        error_code: row.try_get("", "error_code")?,
        error_summary: row.try_get("", "error_summary")?,
        next_attempt_at: rfc3339(next_attempt_at),
        sent_at: sent_at.map(rfc3339),
        created_at: rfc3339(created_at),
    })
}

async fn load_delivery_view_by_id<C: ConnectionTrait>(
    db: &C,
    delivery_id: i64,
) -> Result<ChatopsDeliveryView, AppError> {
    let row = db
        .query_one_raw(stmt(
            r"SELECT cd.pid,
                     ce.pid AS endpoint_pid,
                     ce.name AS endpoint_name,
                     ce.provider AS provider,
                     e.pid AS event_pid,
                     e.title AS event_title,
                     cd.trigger_type,
                     cd.status,
                     cd.attempt_count,
                     cd.max_attempts,
                     cd.http_status,
                     cd.error_code,
                     cd.error_summary,
                     cd.next_attempt_at,
                     cd.sent_at,
                     cd.created_at
                FROM chatops_deliveries cd
                JOIN chatops_endpoints ce ON ce.id = cd.endpoint_id
                LEFT JOIN events e ON e.id = cd.event_id
               WHERE cd.id = $1::bigint",
            vec![delivery_id.into()],
        ))
        .await?
        .ok_or_else(|| AppError::Internal("created chatops delivery row disappeared".into()))?;
    delivery_row_to_view(&row)
}

/// List configured ChatOps endpoints (never returning encrypted or plaintext secrets).
///
/// # Errors
/// Returns [`AppError`] on query error.
pub async fn list_endpoints(
    ctx: &AppContext,
    filter: EndpointListFilter,
) -> Result<ChatopsEndpointListResponse, AppError> {
    let settings = AppSettings::get(ctx)?;
    let mut values: Vec<Value> = Vec::new();
    let mut clauses: Vec<String> = Vec::new();

    if let Some(ev_pid) = filter.event_id {
        let idx = values.len() + 1;
        values.push(ev_pid.into());
        clauses.push(format!("e.pid = ${idx}::uuid"));
    }
    if let Some(provider) = filter.provider {
        let idx = values.len() + 1;
        values.push(provider.as_str().into());
        clauses.push(format!("ce.provider = ${idx}::varchar"));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };

    let sql = format!(
        r"SELECT ce.pid,
                 ce.name,
                 ce.provider,
                 e.pid AS event_pid,
                 e.title AS event_title,
                 ce.secret_hint,
                 ce.telegram_chat_id,
                 ce.telegram_thread_id,
                 ce.enabled_triggers,
                 ce.threshold_config,
                 ce.is_enabled,
                 ce.consecutive_failures,
                 ce.auto_disabled_reason,
                 ce.last_delivery_at,
                 ce.created_at,
                 ce.updated_at
            FROM chatops_endpoints ce
            LEFT JOIN events e ON e.id = ce.event_id
           {where_sql}
           ORDER BY ce.created_at DESC, ce.id DESC"
    );
    let rows = ctx.db.query_all_raw(stmt(&sql, values)).await?;
    let mut endpoints = Vec::with_capacity(rows.len());
    for row in rows {
        let provider_str: String = row.try_get("", "provider")?;
        let provider = ChatopsProvider::from_str(&provider_str)
            .map_err(|e| AppError::Internal(format!("invalid chatops provider in DB: {e}")))?;
        let raw_triggers: Vec<String> = row.try_get("", "enabled_triggers")?;
        let enabled_triggers = raw_triggers
            .iter()
            .map(|s| ChatopsTriggerType::from_str(s))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| AppError::Internal(format!("invalid chatops trigger in DB: {e}")))?;
        let raw_cfg: serde_json::Value = row.try_get("", "threshold_config")?;
        let mut threshold_config: ChatopsThresholdConfig =
            serde_json::from_value(raw_cfg).unwrap_or_default();
        let _ = threshold_config.normalize_and_validate();
        let last_delivery_at: Option<chrono::DateTime<chrono::FixedOffset>> =
            row.try_get("", "last_delivery_at")?;
        let created_at: chrono::DateTime<chrono::FixedOffset> = row.try_get("", "created_at")?;
        let updated_at: chrono::DateTime<chrono::FixedOffset> = row.try_get("", "updated_at")?;

        endpoints.push(ChatopsEndpointView {
            id: row.try_get("", "pid")?,
            name: row.try_get("", "name")?,
            provider,
            event_id: row.try_get("", "event_pid")?,
            event_title: row.try_get("", "event_title")?,
            secret_hint: row.try_get("", "secret_hint")?,
            telegram_chat_id: row.try_get("", "telegram_chat_id")?,
            telegram_thread_id: row.try_get("", "telegram_thread_id")?,
            enabled_triggers,
            threshold_config,
            is_enabled: row.try_get("", "is_enabled")?,
            consecutive_failures: row.try_get("", "consecutive_failures")?,
            auto_disabled_reason: row.try_get("", "auto_disabled_reason")?,
            last_delivery_at: last_delivery_at.map(rfc3339),
            created_at: rfc3339(created_at),
            updated_at: rfc3339(updated_at),
        });
    }

    Ok(ChatopsEndpointListResponse {
        endpoints,
        max_endpoints: settings.chatops.max_endpoints,
        chatops_enabled: settings.chatops.enabled,
    })
}

/// Get single endpoint detail by public `endpoint_pid` (never reveals plaintext secret).
///
/// # Errors
/// Returns [`AppError::ChatopsEndpointNotFound`] if missing.
pub async fn get_endpoint(
    ctx: &AppContext,
    endpoint_pid: Uuid,
) -> Result<ChatopsEndpointView, AppError> {
    let model = chatops_endpoints::find_by_pid(&ctx.db, endpoint_pid)
        .await?
        .ok_or(AppError::ChatopsEndpointNotFound)?;
    let event_brief = load_event_brief(&ctx.db, model.event_id).await?;
    endpoint_model_to_view(&model, event_brief)
}

/// Create a new ChatOps endpoint after strict SSRF allowlist validation and AES-256-GCM sealing.
///
/// # Errors
/// Returns `400 chatops_egress_blocked`, `400 validation_failed`, `404 not_found` (missing event),
/// `409 chatops_endpoint_limit_reached`, or `503 chatops_encryption_not_configured`.
pub async fn create_endpoint(
    ctx: &AppContext,
    actor: &Actor,
    req: CreateChatopsEndpointRequest,
) -> Result<ChatopsEndpointView, AppError> {
    let settings = AppSettings::get(ctx)?;
    let enc_key = ChatopsEncryptionKey::from_settings(&settings.chatops)?;

    let name = validate_endpoint_name(&req.name)?;
    let trigger_strings = validate_enabled_triggers(&req.enabled_triggers, req.event_id.is_some())?;
    let mut threshold_config = req.threshold_config.unwrap_or_default();
    threshold_config.normalize_and_validate()?;
    let threshold_json = serde_json::to_value(&threshold_config)
        .map_err(|e| AppError::Internal(format!("serialize threshold_config: {e}")))?;

    if req.provider == ChatopsProvider::Telegram && req.telegram_chat_id.is_none() {
        return Err(AppError::validation(
            "telegram_chat_id",
            "required",
            "A numeric Telegram chat_id is required.",
        ));
    }

    let secret = validate_provider_credential(
        req.provider,
        req.webhook_url.as_deref(),
        req.telegram_bot_token.as_deref(),
        req.telegram_chat_id.is_some(),
        req.telegram_thread_id,
    )?;

    let endpoint_pid = Uuid::new_v4();
    let (secret_ciphertext, secret_nonce) = seal_secret(&enc_key, endpoint_pid, &secret)?;
    let secret_hint = build_secret_hint(req.provider.into_egress_provider(), &secret);
    drop(secret);

    let tx = begin_locking_tx(&ctx.db).await?;
    let _ = tx
        .query_one_raw(stmt(
            "SELECT pg_advisory_xact_lock($1::bigint)",
            vec![CREATE_ADVISORY_LOCK_KEY.into()],
        ))
        .await?;

    let count = chatops_endpoints::count_all(&tx).await?;
    if count >= u64::try_from(settings.chatops.max_endpoints).unwrap_or(20) {
        return Err(AppError::ChatopsEndpointLimitReached {
            limit: settings.chatops.max_endpoints,
        });
    }

    let (resolved_event_id, event_brief) = if let Some(ev_pid) = req.event_id {
        let ev = events::Model::find_by_pid(&tx, ev_pid)
            .await?
            .ok_or(AppError::NotFound)?;
        if !matches!(ev.status.as_str(), "draft" | "published") {
            return Err(AppError::validation(
                "event_id",
                "event_not_active",
                "Event-scoped ChatOps webhooks can only be linked to draft or published events.",
            ));
        }
        (Some(ev.id), Some((ev.pid, ev.title)))
    } else {
        (None, None)
    };

    let now = Utc::now().fixed_offset();
    let is_enabled = req.is_enabled.unwrap_or(true);
    let inserted = chatops_endpoints::ActiveModel {
        pid: Set(endpoint_pid),
        name: Set(name),
        provider: Set(req.provider.as_str().to_string()),
        event_id: Set(resolved_event_id),
        secret_ciphertext: Set(secret_ciphertext),
        secret_nonce: Set(secret_nonce),
        secret_hint: Set(secret_hint),
        telegram_chat_id: Set(if req.provider == ChatopsProvider::Telegram {
            req.telegram_chat_id
        } else {
            None
        }),
        telegram_thread_id: Set(if req.provider == ChatopsProvider::Telegram {
            req.telegram_thread_id
        } else {
            None
        }),
        enabled_triggers: Set(trigger_strings.clone()),
        threshold_config: Set(threshold_json),
        is_enabled: Set(is_enabled),
        consecutive_failures: Set(0),
        auto_disabled_reason: Set(None),
        last_delivery_at: Set(None),
        created_by: Set(actor.id),
        updated_by: Set(Some(actor.id)),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        inserted.pid,
        AuditPayload::ChatopsEndpointCreated {
            endpoint_pid: inserted.pid,
            provider: inserted.provider.clone(),
            event_id: event_brief.as_ref().map(|(pid, _)| *pid),
            is_enabled: inserted.is_enabled,
            trigger_count: trigger_strings.len(),
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:chatops",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);

    tracing::info!(
        actor_pid = %actor.pid,
        endpoint_pid = %inserted.pid,
        provider = %inserted.provider,
        event_scoped = resolved_event_id.is_some(),
        "created chatops endpoint"
    );

    endpoint_model_to_view(&inserted, event_brief)
}

/// Update an existing ChatOps endpoint (`name`, triggers, thresholds, enable state, or rotate secret).
///
/// # Errors
/// Returns `400`, `404`, or `503` without revealing secrets.
pub async fn update_endpoint(
    ctx: &AppContext,
    actor: &Actor,
    endpoint_pid: Uuid,
    req: UpdateChatopsEndpointRequest,
) -> Result<ChatopsEndpointView, AppError> {
    let settings = AppSettings::get(ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;

    let existing = chatops_endpoints::Entity::find()
        .filter(chatops_endpoints::Column::Pid.eq(endpoint_pid))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::ChatopsEndpointNotFound)?;

    let provider = ChatopsProvider::from_str(&existing.provider)
        .map_err(|e| AppError::Internal(format!("invalid chatops provider in DB: {e}")))?;
    let event_brief = load_event_brief(&tx, existing.event_id).await?;
    let is_event_scoped = existing.event_id.is_some();

    let mut active: chatops_endpoints::ActiveModel = existing.clone().into();
    let mut trigger_count = existing.enabled_triggers.len();

    if let Some(raw_name) = req.name {
        active.name = Set(validate_endpoint_name(&raw_name)?);
    }

    if let Some(triggers) = req.enabled_triggers {
        let validated = validate_enabled_triggers(&triggers, is_event_scoped)?;
        trigger_count = validated.len();
        active.enabled_triggers = Set(validated);
    }

    if let Some(mut cfg) = req.threshold_config {
        cfg.normalize_and_validate()?;
        let val = serde_json::to_value(&cfg)
            .map_err(|e| AppError::Internal(format!("serialize threshold_config: {e}")))?;
        active.threshold_config = Set(val);
    }

    match provider {
        ChatopsProvider::Discord | ChatopsProvider::Slack => {
            if req.telegram_bot_token.is_some()
                || req.telegram_chat_id.is_some()
                || req.telegram_thread_id.is_some()
            {
                return Err(AppError::validation(
                    "provider",
                    "unexpected_telegram_fields",
                    "Telegram fields cannot be modified on Discord or Slack endpoints.",
                ));
            }
        }
        ChatopsProvider::Telegram => {
            if req.webhook_url.is_some() {
                return Err(AppError::validation(
                    "webhook_url",
                    "unexpected_webhook_url",
                    "webhook_url cannot be set on Telegram endpoints.",
                ));
            }
            if let Some(chat_id) = req.telegram_chat_id {
                active.telegram_chat_id = Set(Some(chat_id));
            }
            if let Some(thread_opt) = req.telegram_thread_id {
                if let Some(tid) = thread_opt {
                    if tid <= 0 {
                        return Err(AppError::validation(
                            "telegram_thread_id",
                            "out_of_range",
                            "Telegram thread ID must be a positive integer.",
                        ));
                    }
                }
                active.telegram_thread_id = Set(thread_opt);
            }
        }
    }

    let mut secret_rotated = false;
    let rotating_secret = req.webhook_url.is_some() || req.telegram_bot_token.is_some();
    if rotating_secret {
        let enc_key = ChatopsEncryptionKey::from_settings(&settings.chatops)?;
        let secret = validate_provider_credential(
            provider,
            req.webhook_url.as_deref(),
            req.telegram_bot_token.as_deref(),
            existing.telegram_chat_id.is_some() || req.telegram_chat_id.is_some(),
            None,
        )?;
        let (ct, nonce) = seal_secret(&enc_key, existing.pid, &secret)?;
        let hint = build_secret_hint(provider.into_egress_provider(), &secret);
        drop(secret);
        active.secret_ciphertext = Set(ct);
        active.secret_nonce = Set(nonce);
        active.secret_hint = Set(hint);
        secret_rotated = true;
    }

    let final_is_enabled = req.is_enabled.unwrap_or(existing.is_enabled);
    if let Some(enable) = req.is_enabled {
        active.is_enabled = Set(enable);
        if enable {
            active.consecutive_failures = Set(0);
            active.auto_disabled_reason = Set(None);
        }
    }

    active.updated_by = Set(Some(actor.id));
    active.updated_at = Set(Utc::now().fixed_offset());

    let updated = active.update(&tx).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::ChatopsEndpointUpdated {
            endpoint_pid: updated.pid,
            provider: updated.provider.clone(),
            event_id: event_brief.as_ref().map(|(pid, _)| *pid),
            is_enabled: final_is_enabled,
            trigger_count,
            secret_rotated,
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:chatops",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);

    tracing::info!(
        actor_pid = %actor.pid,
        endpoint_pid = %updated.pid,
        provider = %updated.provider,
        secret_rotated,
        is_enabled = updated.is_enabled,
        "updated chatops endpoint"
    );

    endpoint_model_to_view(&updated, event_brief)
}

/// Permanently delete a ChatOps endpoint, cascading its deliveries and purging its encrypted secret.
///
/// # Errors
/// Returns [`AppError::ChatopsEndpointNotFound`] if missing.
pub async fn delete_endpoint(
    ctx: &AppContext,
    actor: &Actor,
    endpoint_pid: Uuid,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let existing = chatops_endpoints::Entity::find()
        .filter(chatops_endpoints::Column::Pid.eq(endpoint_pid))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::ChatopsEndpointNotFound)?;
    let event_brief = load_event_brief(&tx, existing.event_id).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        existing.pid,
        AuditPayload::ChatopsEndpointDeleted {
            endpoint_pid: existing.pid,
            provider: existing.provider.clone(),
            event_id: event_brief.map(|(pid, _)| pid),
        },
    )
    .await?;

    chatops_endpoints::Entity::delete_by_id(existing.id)
        .exec(&tx)
        .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:chatops",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);

    tracing::info!(
        actor_pid = %actor.pid,
        endpoint_pid = %existing.pid,
        provider = %existing.provider,
        "deleted chatops endpoint"
    );
    Ok(())
}

/// Enqueue a synthetic zero-PII `chatops_test` delivery and return its latest delivery state.
///
/// # Errors
/// Returns `404 chatops_endpoint_not_found`, `409 chatops_endpoint_disabled`, or `503`.
pub async fn send_test_ping(
    ctx: &AppContext,
    actor: &Actor,
    endpoint_pid: Uuid,
) -> Result<ChatopsTestPingResponse, AppError> {
    let settings = AppSettings::get(ctx)?;
    let _enc_key = ChatopsEncryptionKey::from_settings(&settings.chatops)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let endpoint = chatops_endpoints::Entity::find()
        .filter(chatops_endpoints::Column::Pid.eq(endpoint_pid))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::ChatopsEndpointNotFound)?;

    if !endpoint.is_enabled {
        return Err(AppError::ChatopsEndpointDisabled);
    }

    let event_brief = load_event_brief(&tx, endpoint.event_id).await?;
    let provider_label = endpoint.provider.clone();
    let scope_label = match &event_brief {
        Some((_, title)) => format!("Event: {}", sanitize_alert_text(title, 100)),
        None => "Community-wide".to_string(),
    };

    let delivery_pid = Uuid::new_v4();
    let alert = ChatopsAlertPayload {
        trigger_type: ChatopsTriggerType::ChatopsTest,
        severity: ChatopsSeverity::Info,
        title: "EventHub ChatOps test alert".to_string(),
        summary: format!(
            "Connectivity test ping for \"{}\".",
            sanitize_alert_text(&endpoint.name, 80)
        ),
        event_pid: event_brief.as_ref().map(|(pid, _)| *pid),
        event_title: event_brief
            .as_ref()
            .map(|(_, title)| sanitize_alert_text(title, 120)),
        deep_link_path: "/admin/chatops".to_string(),
        facts: vec![
            ChatopsFact {
                label: "Provider".to_string(),
                value: provider_label.clone(),
            },
            ChatopsFact {
                label: "Scope".to_string(),
                value: scope_label,
            },
        ],
        occurred_at: Utc::now().to_rfc3339(),
    };
    let payload_json = serde_json::to_value(&alert)
        .map_err(|e| AppError::Internal(format!("chatops test payload encode failed: {e}")))?;
    let dedupe_key = format!("test:{}:{delivery_pid}", endpoint.id);

    let (delivery_id, inserted_pid) = chatops_deliveries::enqueue_deduped(
        &tx,
        endpoint.id,
        endpoint.event_id,
        ChatopsTriggerType::ChatopsTest.as_str(),
        &dedupe_key,
        payload_json,
        1,
    )
    .await?
    .ok_or_else(|| AppError::Internal("synthetic test ping collided on dedupe_key".into()))?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        endpoint.pid,
        AuditPayload::ChatopsTestSent {
            endpoint_pid: endpoint.pid,
            provider: provider_label,
            delivery_pid: inserted_pid,
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:chatops",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);

    let args = ChatOpsDispatchArgs { delivery_id };
    let key = args.unique_key();
    if let Err(err) = ChatOpsDispatchWorker::perform_later_unique(ctx, args, key).await {
        tracing::warn!(
            delivery_id,
            endpoint_pid = %endpoint.pid,
            error = %err,
            "failed to enqueue ChatOps test ping; chatops_sweep will pick up"
        );
    } else if let Err(err) = chatops_deliveries::mark_enqueued(&ctx.db, delivery_id).await {
        tracing::warn!(delivery_id, error = %err, "failed to stamp last_enqueued_at on test ping");
    }

    let delivery = load_delivery_view_by_id(&ctx.db, delivery_id).await?;
    Ok(ChatopsTestPingResponse { delivery })
}

/// Paginated query over `chatops_deliveries` for Admin inspection & failure triage.
///
/// # Errors
/// Returns [`AppError`] on query error.
pub async fn list_deliveries(
    ctx: &AppContext,
    filter: DeliveryListFilter,
) -> Result<ChatopsDeliveryListResponse, AppError> {
    let page = filter.page.max(1);
    let page_size = filter.page_size.clamp(1, 100);
    let offset = page.saturating_sub(1).saturating_mul(page_size);

    let mut values: Vec<Value> = Vec::new();
    let mut clauses: Vec<String> = Vec::new();

    if let Some(ep_pid) = filter.endpoint_id {
        let idx = values.len() + 1;
        values.push(ep_pid.into());
        clauses.push(format!("ce.pid = ${idx}::uuid"));
    }
    if let Some(ev_pid) = filter.event_id {
        let idx = values.len() + 1;
        values.push(ev_pid.into());
        clauses.push(format!("e.pid = ${idx}::uuid"));
    }
    if let Some(status) = filter.status {
        let idx = values.len() + 1;
        values.push(status.as_str().into());
        clauses.push(format!("cd.status = ${idx}::varchar"));
    }
    if let Some(trigger) = filter.trigger_type {
        let idx = values.len() + 1;
        values.push(trigger.as_str().into());
        clauses.push(format!("cd.trigger_type = ${idx}::varchar"));
    }

    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };

    let count_sql = format!(
        r"SELECT COUNT(*)::bigint AS total_items
            FROM chatops_deliveries cd
            JOIN chatops_endpoints ce ON ce.id = cd.endpoint_id
            LEFT JOIN events e ON e.id = cd.event_id
           {where_sql}"
    );
    let total_row = ctx
        .db
        .query_one_raw(stmt(&count_sql, values.clone()))
        .await?
        .ok_or_else(|| AppError::Internal("count query returned no row".into()))?;
    let total_items_i64: i64 = total_row.try_get("", "total_items")?;
    let total_items = u64::try_from(total_items_i64.max(0)).unwrap_or(0);
    let total_pages = if total_items == 0 {
        1
    } else {
        total_items.div_ceil(page_size)
    };

    let limit_idx = values.len() + 1;
    let offset_idx = values.len() + 2;
    values.push(i64::try_from(page_size).unwrap_or(20).into());
    values.push(i64::try_from(offset).unwrap_or(0).into());

    let list_sql = format!(
        r"SELECT cd.pid,
                 ce.pid AS endpoint_pid,
                 ce.name AS endpoint_name,
                 ce.provider AS provider,
                 e.pid AS event_pid,
                 e.title AS event_title,
                 cd.trigger_type,
                 cd.status,
                 cd.attempt_count,
                 cd.max_attempts,
                 cd.http_status,
                 cd.error_code,
                 cd.error_summary,
                 cd.next_attempt_at,
                 cd.sent_at,
                 cd.created_at
            FROM chatops_deliveries cd
            JOIN chatops_endpoints ce ON ce.id = cd.endpoint_id
            LEFT JOIN events e ON e.id = cd.event_id
           {where_sql}
           ORDER BY cd.created_at DESC, cd.id DESC
           LIMIT ${limit_idx}::bigint
           OFFSET ${offset_idx}::bigint"
    );
    let rows = ctx.db.query_all_raw(stmt(&list_sql, values)).await?;
    let mut data = Vec::with_capacity(rows.len());
    for row in rows {
        data.push(delivery_row_to_view(&row)?);
    }

    Ok(ChatopsDeliveryListResponse {
        data,
        meta: PageMeta {
            page,
            page_size,
            total_pages,
            total_items,
        },
    })
}
