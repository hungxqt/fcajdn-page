//! ChatOps endpoint configuration domain model (`chatops_endpoints`, `P3-F03`).

use std::{collections::BTreeSet, str::FromStr};

use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, DbErr, EntityTrait, PaginatorTrait, QueryFilter,
    Statement,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub use super::_entities::chatops_endpoints::{self, ActiveModel, Column, Entity, Model};
use crate::{errors::AppError, services::egress_guard::EgressProvider};

pub type ChatopsEndpoints = Entity;

impl sea_orm::ActiveModelBehavior for ActiveModel {}

pub const MAX_TRIGGER_COUNT: usize = 7;

/// Supported ChatOps notification providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ChatopsProvider {
    Discord,
    Slack,
    Telegram,
}

impl ChatopsProvider {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discord => "discord",
            Self::Slack => "slack",
            Self::Telegram => "telegram",
        }
    }

    #[must_use]
    pub const fn into_egress_provider(self) -> EgressProvider {
        match self {
            Self::Discord => EgressProvider::Discord,
            Self::Slack => EgressProvider::Slack,
            Self::Telegram => EgressProvider::Telegram,
        }
    }
}

impl FromStr for ChatopsProvider {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "discord" => Ok(Self::Discord),
            "slack" => Ok(Self::Slack),
            "telegram" => Ok(Self::Telegram),
            _ => Err("unknown chatops provider"),
        }
    }
}

/// Canonical trigger types stored in `chatops_endpoints.enabled_triggers` and `chatops_deliveries.trigger_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ChatopsTriggerType {
    SpeakerSubmissionReceived,
    PendingRegistrationsThreshold,
    PendingCfpThreshold,
    StalledApplications,
    EventCapacityThreshold,
    EmailDeliverySpike,
    HighVolumeSeatRelease,
    ChatopsTest,
}

impl ChatopsTriggerType {
    pub const CONFIGURABLE_ALL: [Self; 7] = [
        Self::SpeakerSubmissionReceived,
        Self::PendingRegistrationsThreshold,
        Self::PendingCfpThreshold,
        Self::StalledApplications,
        Self::EventCapacityThreshold,
        Self::EmailDeliverySpike,
        Self::HighVolumeSeatRelease,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SpeakerSubmissionReceived => "speaker_submission_received",
            Self::PendingRegistrationsThreshold => "pending_registrations_threshold",
            Self::PendingCfpThreshold => "pending_cfp_threshold",
            Self::StalledApplications => "stalled_applications",
            Self::EventCapacityThreshold => "event_capacity_threshold",
            Self::EmailDeliverySpike => "email_delivery_spike",
            Self::HighVolumeSeatRelease => "high_volume_seat_release",
            Self::ChatopsTest => "chatops_test",
        }
    }

    #[must_use]
    pub const fn is_configurable(self) -> bool {
        !matches!(self, Self::ChatopsTest)
    }

    #[must_use]
    pub const fn is_community_only(self) -> bool {
        matches!(self, Self::EmailDeliverySpike)
    }
}

impl FromStr for ChatopsTriggerType {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "speaker_submission_received" => Ok(Self::SpeakerSubmissionReceived),
            "pending_registrations_threshold" => Ok(Self::PendingRegistrationsThreshold),
            "pending_cfp_threshold" => Ok(Self::PendingCfpThreshold),
            "stalled_applications" => Ok(Self::StalledApplications),
            "event_capacity_threshold" => Ok(Self::EventCapacityThreshold),
            "email_delivery_spike" => Ok(Self::EmailDeliverySpike),
            "high_volume_seat_release" => Ok(Self::HighVolumeSeatRelease),
            "chatops_test" => Ok(Self::ChatopsTest),
            _ => Err("unknown chatops trigger type"),
        }
    }
}

/// Optional per-endpoint threshold overrides stored in `chatops_endpoints.threshold_config`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
pub struct ChatopsThresholdConfig {
    #[ts(optional, type = "number | null")]
    pub pending_reg: Option<i32>,
    #[ts(optional, type = "number | null")]
    pub pending_cfp: Option<i32>,
    #[ts(optional, type = "number | null")]
    pub stale_hours: Option<i32>,
    #[ts(optional, type = "Array<number> | null")]
    pub capacity_pcts: Option<Vec<i32>>,
    #[ts(optional, type = "number | null")]
    pub email_failed_1h: Option<i32>,
    #[ts(optional, type = "number | null")]
    pub seat_release_1h: Option<i32>,
}

impl ChatopsThresholdConfig {
    pub const DEFAULT_PENDING_REG: i32 = 10;
    pub const DEFAULT_PENDING_CFP: i32 = 5;
    pub const DEFAULT_EMAIL_FAILED_1H: i32 = 5;
    pub const DEFAULT_SEAT_RELEASE_1H: i32 = 5;
    pub const DEFAULT_CAPACITY_PCTS: [i32; 3] = [75, 90, 100];

    /// Validate optional threshold ranges and normalize `capacity_pcts` order.
    ///
    /// # Errors
    /// Returns `AppError::ValidationFailed` if any threshold is out of range or duplicated.
    pub fn normalize_and_validate(&mut self) -> Result<(), AppError> {
        if let Some(v) = self.pending_reg {
            if !(1..=10_000).contains(&v) {
                return Err(AppError::validation(
                    "threshold_config.pending_reg",
                    "out_of_range",
                    "Pending registration threshold must be between 1 and 10000.",
                ));
            }
        }
        if let Some(v) = self.pending_cfp {
            if !(1..=1_000).contains(&v) {
                return Err(AppError::validation(
                    "threshold_config.pending_cfp",
                    "out_of_range",
                    "Pending CFP threshold must be between 1 and 1000.",
                ));
            }
        }
        if let Some(v) = self.stale_hours {
            if !(1..=720).contains(&v) {
                return Err(AppError::validation(
                    "threshold_config.stale_hours",
                    "out_of_range",
                    "Stalled application threshold hours must be between 1 and 720.",
                ));
            }
        }
        if let Some(ref mut pcts) = self.capacity_pcts {
            if pcts.is_empty() || pcts.len() > 5 {
                return Err(AppError::validation(
                    "threshold_config.capacity_pcts",
                    "invalid_length",
                    "Capacity milestones must include 1 to 5 percentages.",
                ));
            }
            let mut seen = BTreeSet::new();
            for &pct in pcts.iter() {
                if !(10..=100).contains(&pct) {
                    return Err(AppError::validation(
                        "threshold_config.capacity_pcts",
                        "out_of_range",
                        "Each capacity milestone percentage must be between 10 and 100.",
                    ));
                }
                if !seen.insert(pct) {
                    return Err(AppError::validation(
                        "threshold_config.capacity_pcts",
                        "duplicate",
                        "Capacity milestone percentages must be distinct.",
                    ));
                }
            }
            *pcts = seen.into_iter().collect();
        }
        if let Some(v) = self.email_failed_1h {
            if !(1..=10_000).contains(&v) {
                return Err(AppError::validation(
                    "threshold_config.email_failed_1h",
                    "out_of_range",
                    "Email delivery failure threshold must be between 1 and 10000.",
                ));
            }
        }
        if let Some(v) = self.seat_release_1h {
            if !(1..=1_000).contains(&v) {
                return Err(AppError::validation(
                    "threshold_config.seat_release_1h",
                    "out_of_range",
                    "High-volume seat release threshold must be between 1 and 1000.",
                ));
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn effective_pending_reg(&self) -> i32 {
        self.pending_reg.unwrap_or(Self::DEFAULT_PENDING_REG)
    }

    #[must_use]
    pub fn effective_pending_cfp(&self) -> i32 {
        self.pending_cfp.unwrap_or(Self::DEFAULT_PENDING_CFP)
    }

    #[must_use]
    pub fn effective_stale_hours(&self, fallback_hours: i32) -> i32 {
        self.stale_hours.unwrap_or(fallback_hours.max(1))
    }

    #[must_use]
    pub fn effective_capacity_pcts(&self) -> Vec<i32> {
        self.capacity_pcts
            .clone()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| Self::DEFAULT_CAPACITY_PCTS.to_vec())
    }

    #[must_use]
    pub fn effective_email_failed_1h(&self) -> i32 {
        self.email_failed_1h
            .unwrap_or(Self::DEFAULT_EMAIL_FAILED_1H)
    }

    #[must_use]
    pub fn effective_seat_release_1h(&self) -> i32 {
        self.seat_release_1h
            .unwrap_or(Self::DEFAULT_SEAT_RELEASE_1H)
    }
}

/// Validate configured trigger selection against scope (`event_id IS NOT NULL` forbids `email_delivery_spike`).
///
/// # Errors
/// Returns `AppError::ValidationFailed` on invalid/duplicate triggers or scope mismatch.
pub fn validate_enabled_triggers(
    triggers: &[ChatopsTriggerType],
    is_event_scoped: bool,
) -> Result<Vec<String>, AppError> {
    if triggers.is_empty() {
        return Err(AppError::validation(
            "enabled_triggers",
            "required",
            "Select at least one ChatOps alert trigger.",
        ));
    }
    let mut out = Vec::with_capacity(triggers.len());
    let mut seen = BTreeSet::new();
    for trigger in triggers {
        if !trigger.is_configurable() {
            return Err(AppError::validation(
                "enabled_triggers",
                "invalid_trigger",
                "Synthetic chatops_test is not a configurable subscription trigger.",
            ));
        }
        if is_event_scoped && trigger.is_community_only() {
            return Err(AppError::validation(
                "enabled_triggers",
                "community_only_trigger",
                "email_delivery_spike is only supported on community-level endpoints.",
            ));
        }
        let s = trigger.as_str();
        if seen.insert(s) {
            out.push(s.to_string());
        }
    }
    Ok(out)
}

impl Model {
    #[must_use]
    pub fn parsed_provider(&self) -> Option<ChatopsProvider> {
        ChatopsProvider::from_str(&self.provider).ok()
    }

    #[must_use]
    pub fn parsed_threshold_config(&self) -> ChatopsThresholdConfig {
        let mut cfg: ChatopsThresholdConfig =
            serde_json::from_value(self.threshold_config.clone()).unwrap_or_default();
        let _ = cfg.normalize_and_validate();
        cfg
    }

    #[must_use]
    pub fn parsed_enabled_triggers(&self) -> Vec<ChatopsTriggerType> {
        self.enabled_triggers
            .iter()
            .filter_map(|raw| ChatopsTriggerType::from_str(raw).ok())
            .collect()
    }
}

/// Count all configured endpoints across community and event scopes.
///
/// # Errors
/// Returns `DbErr` on query failure.
pub async fn count_all<C: ConnectionTrait>(db: &C) -> Result<u64, DbErr> {
    Entity::find().count(db).await
}

/// Find an endpoint by public UUID.
///
/// # Errors
/// Returns `DbErr` on query failure.
pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> Result<Option<Model>, DbErr> {
    Entity::find().filter(Column::Pid.eq(pid)).one(db).await
}

/// Find an endpoint by surrogate primary key.
///
/// # Errors
/// Returns `DbErr` on query failure.
pub async fn find_by_id<C: ConnectionTrait>(db: &C, id: i64) -> Result<Option<Model>, DbErr> {
    Entity::find_by_id(id).one(db).await
}

/// Find active endpoints subscribed to `trigger` matching either `event_id` (if `Some`) or
/// community scope (`event_id IS NULL`). Community-only triggers match only `event_id IS NULL`.
///
/// # Errors
/// Returns `DbErr` on query failure.
pub async fn find_active_matching_trigger<C: ConnectionTrait>(
    db: &C,
    trigger: ChatopsTriggerType,
    event_id: Option<i64>,
) -> Result<Vec<Model>, DbErr> {
    let sql = if event_id.is_some() && !trigger.is_community_only() {
        r"SELECT id, pid, name, provider, event_id, secret_ciphertext, secret_nonce, secret_hint,
                 telegram_chat_id, telegram_thread_id, enabled_triggers, threshold_config,
                 is_enabled, consecutive_failures, auto_disabled_reason, last_delivery_at,
                 created_by, updated_by, created_at, updated_at
            FROM chatops_endpoints
           WHERE is_enabled = true
             AND $1::text = ANY(enabled_triggers)
             AND (event_id IS NULL OR event_id = $2::bigint)
           ORDER BY id ASC"
    } else {
        r"SELECT id, pid, name, provider, event_id, secret_ciphertext, secret_nonce, secret_hint,
                 telegram_chat_id, telegram_thread_id, enabled_triggers, threshold_config,
                 is_enabled, consecutive_failures, auto_disabled_reason, last_delivery_at,
                 created_by, updated_by, created_at, updated_at
            FROM chatops_endpoints
           WHERE is_enabled = true
             AND $1::text = ANY(enabled_triggers)
             AND event_id IS NULL
           ORDER BY id ASC"
    };
    let values = if event_id.is_some() && !trigger.is_community_only() {
        vec![trigger.as_str().into(), event_id.unwrap_or_default().into()]
    } else {
        vec![trigger.as_str().into()]
    };
    Entity::find()
        .from_raw_sql(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            values,
        ))
        .all(db)
        .await
}

/// Automatically disable all event-scoped endpoints when an event is completed or cancelled.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn deactivate_for_event<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    reason: &str,
) -> Result<u64, DbErr> {
    let res = db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"UPDATE chatops_endpoints
                 SET is_enabled = false,
                     auto_disabled_reason = COALESCE(auto_disabled_reason, $1::varchar),
                     updated_at = now()
               WHERE event_id = $2::bigint
                 AND is_enabled = true",
            vec![reason.into(), event_id.into()],
        ))
        .await?;
    Ok(res.rows_affected())
}

/// Acquire per-endpoint pacing slot (`min_interval_ms`) before sending.
/// Returns `Ok(Some(true))` when acquired, `Ok(Some(false))` when rate-paced (still enabled),
/// or `Ok(None)` when the endpoint does not exist or is disabled.
///
/// # Errors
/// Returns `DbErr` on query failure.
pub async fn try_acquire_pacing_slot<C: ConnectionTrait>(
    db: &C,
    endpoint_id: i64,
    min_interval_ms: i64,
) -> Result<Option<bool>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"WITH target AS (
                  SELECT id, is_enabled, last_delivery_at
                    FROM chatops_endpoints
                   WHERE id = $1::bigint
                   FOR UPDATE
              ),
              acquired AS (
                  UPDATE chatops_endpoints ce
                     SET last_delivery_at = now(),
                         updated_at = now()
                    FROM target t
                   WHERE ce.id = t.id
                     AND t.is_enabled = true
                     AND (
                       t.last_delivery_at IS NULL
                       OR t.last_delivery_at <= now() - ($2::bigint * interval '1 millisecond')
                     )
                  RETURNING ce.id
              )
              SELECT t.is_enabled,
                     EXISTS(SELECT 1 FROM acquired) AS granted
                FROM target t",
            vec![endpoint_id.into(), min_interval_ms.max(0).into()],
        ))
        .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let is_enabled: bool = r.try_get("", "is_enabled")?;
    if !is_enabled {
        return Ok(None);
    }
    let granted: bool = r.try_get("", "granted")?;
    Ok(Some(granted))
}

/// Reset consecutive permanent failure counter after any HTTP 2xx response.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn record_delivery_success<C: ConnectionTrait>(
    db: &C,
    endpoint_id: i64,
) -> Result<(), DbErr> {
    db.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r"UPDATE chatops_endpoints
             SET consecutive_failures = 0,
                 auto_disabled_reason = NULL,
                 last_delivery_at = COALESCE(last_delivery_at, now()),
                 updated_at = now()
           WHERE id = $1::bigint",
        vec![endpoint_id.into()],
    ))
    .await?;
    Ok(())
}

/// Increment `consecutive_failures` after a permanent failure (`4xx` / `egress_blocked`),
/// auto-pausing the endpoint once `consecutive_failures >= max_consecutive_permanent_failures`.
/// Returns `true` if this failure triggered the circuit breaker.
///
/// # Errors
/// Returns `DbErr` on update failure.
pub async fn record_permanent_failure<C: ConnectionTrait>(
    db: &C,
    endpoint_id: i64,
    max_consecutive_permanent_failures: i16,
) -> Result<bool, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"UPDATE chatops_endpoints
                 SET consecutive_failures = LEAST(consecutive_failures + 1, 32767)::smallint,
                     is_enabled = CASE
                       WHEN consecutive_failures + 1 >= $2::smallint THEN false
                       ELSE is_enabled
                     END,
                     auto_disabled_reason = CASE
                       WHEN consecutive_failures + 1 >= $2::smallint THEN 'consecutive_permanent_failures'
                       ELSE auto_disabled_reason
                     END,
                     updated_at = now()
               WHERE id = $1::bigint
             RETURNING (NOT is_enabled AND auto_disabled_reason = 'consecutive_permanent_failures') AS tripped",
            vec![endpoint_id.into(), max_consecutive_permanent_failures.into()],
        ))
        .await?;
    Ok(row
        .and_then(|r| r.try_get::<bool>("", "tripped").ok())
        .unwrap_or(false))
}
