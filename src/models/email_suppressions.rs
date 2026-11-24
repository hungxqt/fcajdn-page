//! Email suppression list model (Wave 4 Finding 24).
//!
//! Tracks bounced or complained recipient addresses keyed by `email_normalized` (`lower(btrim(email))`)
//! rather than `user_id`, so pre-verification bounces are blocked and verified email changes (`API-88`)
//! restore delivery immediately to a working address.
//!
//! Under `deploy/postgres/harden.sql`, `app_runtime` holds `SELECT, INSERT, UPDATE` only (`REVOKE DELETE`);
//! admins lift suppressions in place (`active = false`, `lifted_at`, `lifted_by`, `lift_reason`).

use std::str::FromStr;

use chrono::Utc;
use sea_orm::{
    prelude::*, ActiveValue::Set, Condition, ConnectionTrait, DatabaseBackend, DatabaseTransaction,
    DbErr, IntoActiveModel, PaginatorTrait, QueryOrder, QuerySelect, Statement, Value,
};
use uuid::Uuid;

use crate::{errors::AppError, extractors::listing::PageParams, services::fetch_page};

pub use super::_entities::email_suppressions::{ActiveModel, Column, Entity, Model};
pub type EmailSuppressions = Entity;

pub const LIFT_REASON_MIN: usize = 3;
pub const LIFT_REASON_MAX: usize = 500;
pub const SEARCH_QUERY_MAX: usize = 120;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = Set(Utc::now().into());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuppressionReason {
    HardBounce,
    Complaint,
    ManualAdmin,
}

impl SuppressionReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HardBounce => "hard_bounce",
            Self::Complaint => "complaint",
            Self::ManualAdmin => "manual_admin",
        }
    }
}

impl FromStr for SuppressionReason {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "hard_bounce" => Ok(Self::HardBounce),
            "complaint" => Ok(Self::Complaint),
            "manual_admin" => Ok(Self::ManualAdmin),
            _ => Err(AppError::validation(
                "reason",
                "invalid_reason",
                "Invalid suppression reason (expected hard_bounce, complaint, or manual_admin).",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuppressionSource {
    Smtp5xx,
    Webhook,
    Admin,
}

impl SuppressionSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Smtp5xx => "smtp_5xx",
            Self::Webhook => "webhook",
            Self::Admin => "admin",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuppressionStatusFilter {
    All,
    Active,
    Lifted,
}

impl FromStr for SuppressionStatusFilter {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "" | "all" => Ok(Self::All),
            "active" => Ok(Self::Active),
            "lifted" => Ok(Self::Lifted),
            _ => Err(AppError::validation(
                "status",
                "invalid_status",
                "Invalid suppression status filter (expected all, active, or lifted).",
            )),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SuppressionFilter {
    pub status: Option<SuppressionStatusFilter>,
    pub reason: Option<SuppressionReason>,
    pub q: Option<String>,
}

/// Normalize an email address for suppression lookup/storage (`trim` + ASCII/Unicode lowercase).
#[must_use]
pub fn normalize_email(raw: &str) -> String {
    raw.trim().to_lowercase()
}

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DatabaseBackend::Postgres, sql, values)
}

impl Model {
    /// Returns `true` when `email` currently has an active row in `email_suppressions`.
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn is_suppressed<C: ConnectionTrait>(db: &C, email: &str) -> Result<bool, DbErr> {
        let normalized = normalize_email(email);
        if normalized.is_empty() || !normalized.contains('@') {
            return Ok(false);
        }
        let row = db
            .query_one_raw(stmt(
                r"SELECT 1
  FROM email_suppressions
 WHERE email_normalized = $1::varchar
   AND active = true
 LIMIT 1",
                vec![normalized.into()],
            ))
            .await?;
        Ok(row.is_some())
    }

    /// Fetch by public UUID under an exclusive row lock (`FOR UPDATE`).
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn find_by_pid_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await
    }

    /// Upsert an active suppression row inside an existing locking transaction.
    /// Re-activates previously lifted addresses (`lifted_at`, `lifted_by`, `lift_reason` cleared)
    /// while preserving `pid` on conflict.
    ///
    /// # Errors
    /// Propagates any database error or invalid email input.
    pub async fn upsert_active_in_tx(
        tx: &DatabaseTransaction,
        email: &str,
        reason: SuppressionReason,
        source: SuppressionSource,
        diagnostic_code: Option<&str>,
    ) -> Result<Self, AppError> {
        let normalized = normalize_email(email);
        if normalized.len() < 3 || normalized.len() > 320 || !normalized.contains('@') {
            return Err(AppError::InvalidRequest(
                "invalid email for suppression".to_string(),
            ));
        }
        let pid = Uuid::new_v4();
        let row = Entity::find()
            .from_raw_sql(stmt(
                r"INSERT INTO email_suppressions
       (pid, email_normalized, reason, source, diagnostic_code, active, suppressed_at, created_at, updated_at)
VALUES ($1::uuid, $2::varchar, $3::varchar, $4::varchar, $5::varchar, true, now(), now(), now())
ON CONFLICT (email_normalized) DO UPDATE
   SET reason          = EXCLUDED.reason,
       source          = EXCLUDED.source,
       diagnostic_code = COALESCE(EXCLUDED.diagnostic_code, email_suppressions.diagnostic_code),
       active          = true,
       suppressed_at   = CASE WHEN email_suppressions.active THEN email_suppressions.suppressed_at ELSE now() END,
       lifted_at       = NULL,
       lifted_by       = NULL,
       lift_reason     = NULL,
       updated_at      = now()
RETURNING *",
                vec![
                    pid.into(),
                    normalized.into(),
                    reason.as_str().into(),
                    source.as_str().into(),
                    diagnostic_code.map(str::to_string).into(),
                ],
            ))
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("email_suppressions upsert returned no row".into()))?;
        Ok(row)
    }

    /// Lift an active suppression in place (`active = false`).
    ///
    /// # Errors
    /// Returns [`AppError::SuppressionAlreadyLifted`] if already inactive, or database errors.
    pub async fn lift_in_tx(
        tx: &DatabaseTransaction,
        row: Self,
        admin_user_id: i64,
        lift_reason: &str,
    ) -> Result<Self, AppError> {
        if !row.active {
            return Err(AppError::SuppressionAlreadyLifted);
        }
        let mut active = row.into_active_model();
        active.active = Set(false);
        active.lifted_at = Set(Some(Utc::now().into()));
        active.lifted_by = Set(Some(admin_user_id));
        active.lift_reason = Set(Some(lift_reason.to_string()));
        active.updated_at = Set(Utc::now().into());
        let updated = active.update(tx).await?;
        Ok(updated)
    }

    /// List suppressions for Admins (`API-123`) ordered newest-suppressed first (`suppressed_at DESC, id DESC`).
    ///
    /// # Errors
    /// Propagates database query or validation errors.
    pub async fn list_filtered<C: ConnectionTrait>(
        db: &C,
        filter: &SuppressionFilter,
        page: PageParams,
    ) -> Result<
        (
            Vec<Self>,
            loco_rs::controller::views::pagination::PagerMeta,
            u64,
        ),
        AppError,
    > {
        let mut select = Entity::find();
        match filter.status {
            Some(SuppressionStatusFilter::Active) => {
                select = select.filter(Column::Active.eq(true));
            }
            Some(SuppressionStatusFilter::Lifted) => {
                select = select.filter(Column::Active.eq(false));
            }
            Some(SuppressionStatusFilter::All) | None => {}
        }
        if let Some(reason) = filter.reason {
            select = select.filter(Column::Reason.eq(reason.as_str()));
        }
        if let Some(ref q) = filter.q {
            let trimmed = normalize_email(q);
            if !trimmed.is_empty() {
                let escaped = trimmed
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                select = select.filter(Condition::all().add(
                    sea_orm::sea_query::Expr::cust_with_values(
                        "email_normalized ILIKE $1 ESCAPE '\\'",
                        [sea_orm::Value::from(format!("%{escaped}%"))],
                    ),
                ));
            }
        }
        let ordered = select
            .order_by_desc(Column::SuppressedAt)
            .order_by_desc(Column::Id);
        let fetched = fetch_page(db, ordered, &page).await?;
        let active_count = Entity::find()
            .filter(Column::Active.eq(true))
            .count(db)
            .await?;
        Ok((fetched.page, fetched.meta, active_count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_email_trims_and_lowercases() {
        assert_eq!(
            normalize_email("  Alice.Nguyen@Example.ORG "),
            "alice.nguyen@example.org"
        );
    }

    #[test]
    fn reason_and_status_parse_validation() {
        assert_eq!(
            "hard_bounce".parse::<SuppressionReason>().unwrap(),
            SuppressionReason::HardBounce
        );
        assert_eq!(
            "complaint".parse::<SuppressionReason>().unwrap(),
            SuppressionReason::Complaint
        );
        assert!("soft_bounce".parse::<SuppressionReason>().is_err());
        assert_eq!(
            "active".parse::<SuppressionStatusFilter>().unwrap(),
            SuppressionStatusFilter::Active
        );
        assert!("deleted".parse::<SuppressionStatusFilter>().is_err());
    }
}
