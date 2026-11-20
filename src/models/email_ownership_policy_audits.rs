//! Append-only audit log for changes to `email_ownership_policies` (v1.6, design 6.16, 7.15).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, ActiveValue::Set, DatabaseTransaction, QueryOrder, QuerySelect,
};
use uuid::Uuid;

pub use super::_entities::email_ownership_policy_audits::{
    self, ActiveModel, Column, Entity, Model,
};
pub type EmailOwnershipPolicyAudits = Entity;

use crate::{errors::AppError, models::_entities::users};

pub const RECENT_AUDITS_LIMIT: u64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKey {
    RequireEmailOwnershipForPasswordReset,
    RequireEmailOwnershipForEventEmails,
    RequireMfaForAdmins,
}

impl SettingKey {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequireEmailOwnershipForPasswordReset => {
                "require_email_ownership_for_password_reset"
            }
            Self::RequireEmailOwnershipForEventEmails => "require_email_ownership_for_event_emails",
            Self::RequireMfaForAdmins => "require_mfa_for_admins",
        }
    }
}

impl FromStr for SettingKey {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "require_email_ownership_for_password_reset" => {
                Ok(Self::RequireEmailOwnershipForPasswordReset)
            }
            "require_email_ownership_for_event_emails" => {
                Ok(Self::RequireEmailOwnershipForEventEmails)
            }
            "require_mfa_for_admins" => Ok(Self::RequireMfaForAdmins),
            other => Err(AppError::Internal(format!(
                "unknown email ownership policy setting_key: {other}"
            ))),
        }
    }
}

/// An immutable policy audit entry joined with its acting admin's public identity.
#[derive(Debug, Clone)]
pub struct PolicyAuditWithActor {
    pub audit: Model,
    pub actor_pid: Uuid,
    pub actor_name: Option<String>,
    pub actor_email: Option<String>,
}

/// Parameters for appending one policy-change audit record inside an open transaction.
#[derive(Debug, Clone, Copy)]
pub struct NewPolicyAudit {
    pub actor_user_id: i64,
    pub setting_key: SettingKey,
    pub old_value: bool,
    pub new_value: bool,
    pub created_at: DateTimeWithTimeZone,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert {
            return Err(DbErr::Custom(
                "email_ownership_policy_audits is append-only".to_string(),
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
    /// Append one immutable audit record inside an open transaction.
    ///
    /// # Errors
    /// Propagates any database error (including CHECK violations on no-op changes).
    pub async fn record_in_tx(
        tx: &DatabaseTransaction,
        entry: NewPolicyAudit,
    ) -> Result<Self, DbErr> {
        ActiveModel {
            actor_user_id: Set(entry.actor_user_id),
            setting_key: Set(entry.setting_key.as_str().to_string()),
            old_value: Set(entry.old_value),
            new_value: Set(entry.new_value),
            created_at: Set(entry.created_at),
            ..Default::default()
        }
        .insert(tx)
        .await
    }

    /// Fetch the most recent policy audit records paired with each actor's public metadata.
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn find_recent_with_actor<C: ConnectionTrait>(
        db: &C,
        limit: u64,
    ) -> Result<Vec<PolicyAuditWithActor>, DbErr> {
        let rows = Entity::find()
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .limit(limit)
            .all(db)
            .await?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }

        let mut actor_ids: Vec<i64> = rows.iter().map(|r| r.actor_user_id).collect();
        actor_ids.sort_unstable();
        actor_ids.dedup();

        let actors: HashMap<i64, (Uuid, String, String)> = users::Entity::find()
            .filter(users::Column::Id.is_in(actor_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|u| (u.id, (u.pid, u.name, u.email)))
            .collect();

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let (actor_pid, actor_name, actor_email) = actors
                .get(&row.actor_user_id)
                .map(|(pid, name, email)| (*pid, Some(name.clone()), Some(email.clone())))
                .ok_or_else(|| {
                    DbErr::Custom(
                        "email_ownership_policy_audits references missing user".to_string(),
                    )
                })?;
            out.push(PolicyAuditWithActor {
                audit: row,
                actor_pid,
                actor_name,
                actor_email,
            });
        }
        Ok(out)
    }
}
