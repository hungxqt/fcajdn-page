//! Append-only account verification and email ownership audit trail
//! (design 6.15, 7.14, 8.14, 11.19).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{prelude::DateTimeWithTimeZone, ActiveValue::Set, DatabaseTransaction, QueryOrder};
use uuid::Uuid;

pub use super::_entities::account_verification_audits::{self, ActiveModel, Column, Entity, Model};
use crate::{errors::AppError, models::_entities::users};

pub const REASON_MAX_LENGTH: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    AccountVerified,
    OwnershipEstablished,
}

impl EventKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AccountVerified => "account_verified",
            Self::OwnershipEstablished => "ownership_established",
        }
    }
}

impl FromStr for EventKind {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "account_verified" => Ok(Self::AccountVerified),
            "ownership_established" => Ok(Self::OwnershipEstablished),
            other => Err(AppError::Internal(format!(
                "unknown account verification audit event_kind: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationMethod {
    EmailLink,
    AdminManual,
    GoogleOauth,
}

impl VerificationMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmailLink => "email_link",
            Self::AdminManual => "admin_manual",
            Self::GoogleOauth => "google_oauth",
        }
    }
}

impl FromStr for VerificationMethod {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "email_link" => Ok(Self::EmailLink),
            "admin_manual" => Ok(Self::AdminManual),
            "google_oauth" => Ok(Self::GoogleOauth),
            other => Err(AppError::Internal(format!(
                "unknown account verification method: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationSource {
    VerifyEmail,
    EstablishEmailOwnership,
    EmailChange,
    AdminManual,
    GoogleOauth,
}

impl VerificationSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VerifyEmail => "verify_email",
            Self::EstablishEmailOwnership => "establish_email_ownership",
            Self::EmailChange => "email_change",
            Self::AdminManual => "admin_manual",
            Self::GoogleOauth => "google_oauth",
        }
    }
}

impl FromStr for VerificationSource {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "verify_email" => Ok(Self::VerifyEmail),
            "establish_email_ownership" => Ok(Self::EstablishEmailOwnership),
            "email_change" => Ok(Self::EmailChange),
            "admin_manual" => Ok(Self::AdminManual),
            "google_oauth" => Ok(Self::GoogleOauth),
            other => Err(AppError::Internal(format!(
                "unknown account verification source: {other}"
            ))),
        }
    }
}

/// An audit row paired with the actor's public UUID (if `actor_user_id` is set).
#[derive(Debug, Clone)]
pub struct AuditWithActor {
    pub audit: Model,
    pub actor_pid: Option<Uuid>,
}

/// Parameters to append one immutable audit record inside an open transaction.
#[derive(Debug, Clone)]
pub struct NewAudit<'a> {
    pub target_user_id: i64,
    pub event_kind: EventKind,
    pub actor_user_id: Option<i64>,
    pub method: VerificationMethod,
    pub source: VerificationSource,
    pub verified_at: DateTimeWithTimeZone,
    pub reason: Option<&'a str>,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert {
            return Err(DbErr::Custom(
                "account_verification_audits is append-only".to_string(),
            ));
        }
        let mut this = self;
        if !this.pid.is_set() {
            this.pid = Set(Uuid::new_v4());
        }
        Ok(this)
    }
}

impl Model {
    /// Insert an immutable verification audit row inside an open transaction.
    ///
    /// # Errors
    /// A database error (including constraint violations).
    pub async fn record_in_tx(tx: &DatabaseTransaction, entry: NewAudit<'_>) -> ModelResult<Self> {
        Ok(ActiveModel {
            target_user_id: Set(entry.target_user_id),
            event_kind: Set(entry.event_kind.as_str().to_string()),
            actor_user_id: Set(entry.actor_user_id),
            method: Set(entry.method.as_str().to_string()),
            source: Set(entry.source.as_str().to_string()),
            verified_at: Set(entry.verified_at),
            reason: Set(entry.reason.map(str::to_string)),
            ..Default::default()
        }
        .insert(tx)
        .await?)
    }

    /// Find the latest audit record by `(target_user_id, event_kind)`.
    pub async fn find_by_target_and_kind<C: ConnectionTrait>(
        db: &C,
        target_user_id: i64,
        kind: EventKind,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::TargetUserId.eq(target_user_id))
            .filter(Column::EventKind.eq(kind.as_str()))
            .order_by_desc(Column::VerifiedAt)
            .order_by_desc(Column::Id)
            .one(db)
            .await?)
    }

    /// Fetch all audit rows for a target user ordered chronologically (`account_verified` plus
    /// append-only `ownership_established` entries including email changes).
    pub async fn find_all_for_target<C: ConnectionTrait>(
        db: &C,
        target_user_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::TargetUserId.eq(target_user_id))
            .order_by_asc(Column::VerifiedAt)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// Fetch `(account_verified, ownership_established)` audits for a target user, resolving any
    /// `actor_user_id` to its public `pid` in a single batch query (design 8.14, 6.15).
    pub async fn find_with_actor_for_target<C: ConnectionTrait>(
        db: &C,
        target_user_id: i64,
    ) -> ModelResult<(Option<AuditWithActor>, Option<AuditWithActor>)> {
        let rows = Self::find_all_for_target(db, target_user_id).await?;
        if rows.is_empty() {
            return Ok((None, None));
        }

        let mut actor_ids: Vec<i64> = rows.iter().filter_map(|r| r.actor_user_id).collect();
        actor_ids.sort_unstable();
        actor_ids.dedup();

        let actor_pids: HashMap<i64, Uuid> = if actor_ids.is_empty() {
            HashMap::new()
        } else {
            users::Entity::find()
                .filter(users::Column::Id.is_in(actor_ids))
                .all(db)
                .await?
                .into_iter()
                .map(|u| (u.id, u.pid))
                .collect()
        };

        let mut verification_audit = None;
        let mut ownership_audit = None;
        for row in rows {
            let actor_pid = row
                .actor_user_id
                .and_then(|aid| actor_pids.get(&aid).copied());
            let kind = row.event_kind.as_str();
            if kind == EventKind::AccountVerified.as_str() {
                verification_audit = Some(AuditWithActor {
                    audit: row,
                    actor_pid,
                });
            } else if kind == EventKind::OwnershipEstablished.as_str() {
                ownership_audit = Some(AuditWithActor {
                    audit: row,
                    actor_pid,
                });
            }
        }
        Ok((verification_audit, ownership_audit))
    }
}
