//! Encrypted TOTP credential state per user (`user_totp_credentials`).
//!
//! One row per user (`UNIQUE (user_id)`), updated in place across
//! `pending -> active -> disabled -> pending` without `DELETE` (`deploy/postgres/harden.sql`).

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ConnectionTrait, DatabaseTransaction, IntoActiveModel, QueryOrder,
    QuerySelect,
};

pub use super::_entities::user_totp_credentials::{ActiveModel, Column, Entity, Model};

pub type UserTotpCredentials = Entity;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotpStatus {
    Pending,
    Active,
    Disabled,
}

impl TotpStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    #[must_use]
    pub fn from_db_str(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(Self::Pending),
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = sea_orm::ActiveValue::Set(chrono::Utc::now().into());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

impl Model {
    /// Parse the credential lifecycle status column.
    #[must_use]
    pub fn parsed_status(&self) -> Option<TotpStatus> {
        TotpStatus::from_db_str(&self.status)
    }

    /// Fetch the TOTP credential row for `user_id` (if any).
    ///
    /// # Errors
    /// Returns a database error if the query fails.
    pub async fn find_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    /// Lock the TOTP credential row for `user_id` `FOR UPDATE`.
    ///
    /// # Errors
    /// Returns a database error if the query fails.
    pub async fn find_for_user_for_update(
        tx: &DatabaseTransaction,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Lock the TOTP credential row for `user_id` `FOR SHARE`.
    ///
    /// # Errors
    /// Returns a database error if the query fails.
    pub async fn find_for_user_for_share(
        tx: &DatabaseTransaction,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .lock_shared()
            .one(tx)
            .await?)
    }

    /// Lock `user_totp_credentials` rows for `user_ids` in deterministic `id ASC` order `FOR SHARE`
    /// and return the subset whose status is `'active'` (used by `V52` last-MFA-admin guards).
    ///
    /// # Errors
    /// Returns a database error if the query fails.
    pub async fn find_active_user_ids_for_share(
        tx: &DatabaseTransaction,
        user_ids: &[i64],
    ) -> ModelResult<HashSet<i64>> {
        if user_ids.is_empty() {
            return Ok(HashSet::new());
        }
        let rows = Entity::find()
            .filter(Column::UserId.is_in(user_ids.iter().copied()))
            .filter(Column::Status.eq(TotpStatus::Active.as_str()))
            .order_by_asc(Column::Id)
            .lock_shared()
            .all(tx)
            .await?;
        Ok(rows.into_iter().map(|r| r.user_id).collect())
    }

    /// Insert or overwrite in place the user's `pending` TOTP credential (`updated_at = now`).
    ///
    /// Callers must hold `users(user_id) FOR UPDATE` and verify no `'active'` row exists.
    ///
    /// # Errors
    /// Returns a database error if the insert/update fails.
    pub async fn upsert_pending_in_tx(
        tx: &DatabaseTransaction,
        user_id: i64,
        existing: Option<Self>,
        secret_ciphertext: Vec<u8>,
        nonce: Vec<u8>,
        now: DateTime<Utc>,
    ) -> ModelResult<Self> {
        let now_offset = now.fixed_offset();
        match existing {
            Some(row) => {
                let mut am = row.into_active_model();
                am.secret_ciphertext = Set(Some(secret_ciphertext));
                am.nonce = Set(Some(nonce));
                am.status = Set(TotpStatus::Pending.as_str().to_string());
                am.last_used_step = Set(None);
                am.verified_at = Set(None);
                am.disabled_at = Set(None);
                am.updated_at = Set(now_offset);
                Ok(am.update(tx).await?)
            }
            None => {
                let am = ActiveModel {
                    user_id: Set(user_id),
                    secret_ciphertext: Set(Some(secret_ciphertext)),
                    nonce: Set(Some(nonce)),
                    status: Set(TotpStatus::Pending.as_str().to_string()),
                    last_used_step: Set(None),
                    verified_at: Set(None),
                    disabled_at: Set(None),
                    created_at: Set(now_offset),
                    updated_at: Set(now_offset),
                    ..Default::default()
                };
                Ok(am.insert(tx).await?)
            }
        }
    }

    /// Transition a `pending` credential to `active` and record its initial `last_used_step`.
    ///
    /// # Errors
    /// Returns a database error or model validation error if invariants fail.
    pub async fn activate_in_tx(
        self,
        tx: &DatabaseTransaction,
        matched_step: i64,
        now: DateTime<Utc>,
    ) -> ModelResult<Self> {
        if self.parsed_status() != Some(TotpStatus::Pending) {
            return Err(ModelError::Message(
                "cannot activate non-pending TOTP credential".to_string(),
            ));
        }
        if matched_step < 0 {
            return Err(ModelError::Message(
                "matched TOTP step must be non-negative".to_string(),
            ));
        }
        let now_offset = now.fixed_offset();
        let mut am = self.into_active_model();
        am.status = Set(TotpStatus::Active.as_str().to_string());
        am.last_used_step = Set(Some(matched_step));
        am.verified_at = Set(Some(now_offset));
        am.disabled_at = Set(None);
        am.updated_at = Set(now_offset);
        Ok(am.update(tx).await?)
    }

    /// Advance `last_used_step` monotonically after a successful TOTP verification.
    ///
    /// # Errors
    /// Returns a database error or model validation error if the step is not strictly increasing.
    pub async fn advance_last_used_step_in_tx(
        self,
        tx: &DatabaseTransaction,
        matched_step: i64,
        now: DateTime<Utc>,
    ) -> ModelResult<Self> {
        if self.parsed_status() != Some(TotpStatus::Active) {
            return Err(ModelError::Message(
                "cannot advance TOTP step on inactive credential".to_string(),
            ));
        }
        let floor = self.last_used_step.unwrap_or(-1);
        if matched_step <= floor {
            return Err(ModelError::Message(
                "TOTP step replay rejected at model boundary".to_string(),
            ));
        }
        let now_offset = now.fixed_offset();
        let mut am = self.into_active_model();
        am.last_used_step = Set(Some(matched_step));
        am.updated_at = Set(now_offset);
        Ok(am.update(tx).await?)
    }

    /// Wipe ciphertext, nonce, step, and verification timestamp and transition to `disabled`.
    ///
    /// # Errors
    /// Returns a database error if the update fails.
    pub async fn disable_in_tx(
        self,
        tx: &DatabaseTransaction,
        now: DateTime<Utc>,
    ) -> ModelResult<Self> {
        let now_offset = now.fixed_offset();
        let mut am = self.into_active_model();
        am.secret_ciphertext = Set(None);
        am.nonce = Set(None);
        am.status = Set(TotpStatus::Disabled.as_str().to_string());
        am.last_used_step = Set(None);
        am.verified_at = Set(None);
        am.disabled_at = Set(Some(now_offset));
        am.updated_at = Set(now_offset);
        Ok(am.update(tx).await?)
    }
}
