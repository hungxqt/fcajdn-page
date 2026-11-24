//! Global email ownership requirement policy singleton (v1.6, design 6.16, 7.15).
//!
//! Only row `id = 1` can exist (`CHECK (id = 1)`). When absent, the effective policy falls back
//! cleanly to `(true, true)`. Any database failure propagates rather than degrading open.

use sea_orm::{entity::prelude::*, DatabaseTransaction, DbBackend, QuerySelect, Statement};
use serde::{Deserialize, Serialize};

pub use super::_entities::email_ownership_policies::{self, ActiveModel, Column, Entity, Model};
pub type EmailOwnershipPolicies = Entity;

pub const SINGLETON_ID: i16 = 1;

/// Effective global email ownership policy across all API instances and workers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailOwnershipPolicy {
    pub require_email_ownership_for_password_reset: bool,
    pub require_email_ownership_for_event_emails: bool,
    pub require_mfa_for_admins: bool,
}

impl Default for EmailOwnershipPolicy {
    fn default() -> Self {
        Self {
            require_email_ownership_for_password_reset: true,
            require_email_ownership_for_event_emails: true,
            require_mfa_for_admins: false,
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, _insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        Ok(self)
    }
}

impl Model {
    /// Convert this stored singleton row into the effective boolean pair.
    #[must_use]
    pub const fn as_policy(&self) -> EmailOwnershipPolicy {
        EmailOwnershipPolicy {
            require_email_ownership_for_password_reset: self
                .require_email_ownership_for_password_reset,
            require_email_ownership_for_event_emails: self.require_email_ownership_for_event_emails,
            require_mfa_for_admins: self.require_mfa_for_admins,
        }
    }

    /// Fetch the stored singleton row (`id = 1`), if one has been created yet.
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn find_singleton<C: ConnectionTrait>(db: &C) -> Result<Option<Self>, DbErr> {
        Entity::find_by_id(SINGLETON_ID).one(db).await
    }

    /// Load the effective global policy, falling back to `(true, true)` ONLY when row `id = 1`
    /// is absent. Database errors propagate so enforcement fails closed.
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn load_effective<C: ConnectionTrait>(db: &C) -> Result<EmailOwnershipPolicy, DbErr> {
        Ok(Self::find_singleton(db)
            .await?
            .map_or_else(EmailOwnershipPolicy::default, |row| row.as_policy()))
    }

    /// Ensure singleton row `id = 1` exists (defaulting to `(true, true)` with `NULL`
    /// `updated_at`/`updated_by_user_id`) and lock it `FOR UPDATE` inside an open transaction.
    ///
    /// Must only be called AFTER locking the acting admin row in `users` (v1.6 lock order).
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn ensure_and_lock_in_tx(tx: &DatabaseTransaction) -> Result<Self, DbErr> {
        tx.execute_raw(Statement::from_string(
            DbBackend::Postgres,
            "INSERT INTO email_ownership_policies \
             (id, require_email_ownership_for_password_reset, require_email_ownership_for_event_emails, require_mfa_for_admins) \
             VALUES (1, true, true, false) ON CONFLICT (id) DO NOTHING",
        ))
        .await?;

        Entity::find_by_id(SINGLETON_ID)
            .lock_exclusive()
            .one(tx)
            .await?
            .ok_or_else(|| {
                DbErr::Custom("email_ownership_policies singleton missing after upsert".to_string())
            })
    }
}
