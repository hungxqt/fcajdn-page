//! Linked external OAuth 2.0 / OIDC identities (`user_oauth_identities`).
//!
//! Soft-revoked via `revoked_at` (`app_runtime` holds no `DELETE` grant).

use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, ActiveValue::Set, ColumnTrait, ConnectionTrait,
    DatabaseTransaction, DbBackend, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Statement,
};

pub use super::_entities::user_oauth_identities::{self, ActiveModel, Column, Entity, Model};
pub type UserOauthIdentities = Entity;

pub const PROVIDER_GOOGLE: &str = "google";

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Find the active (unrevoked) linked identity for `(provider, issuer, provider_subject)`.
    ///
    /// # Errors
    /// Database errors.
    pub async fn find_active_by_subject<C: ConnectionTrait>(
        db: &C,
        provider: &str,
        issuer: &str,
        subject: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Provider.eq(provider))
            .filter(Column::Issuer.eq(issuer))
            .filter(Column::ProviderSubject.eq(subject))
            .filter(Column::RevokedAt.is_null())
            .one(db)
            .await?)
    }

    /// Find the active (unrevoked) linked identity for `(provider, issuer, provider_subject)` `FOR UPDATE`.
    ///
    /// # Errors
    /// Database errors (including lock timeout).
    pub async fn find_active_by_subject_for_update(
        tx: &DatabaseTransaction,
        provider: &str,
        issuer: &str,
        subject: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Provider.eq(provider))
            .filter(Column::Issuer.eq(issuer))
            .filter(Column::ProviderSubject.eq(subject))
            .filter(Column::RevokedAt.is_null())
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Find the active identity for `(user_id, provider)`.
    ///
    /// # Errors
    /// Database errors.
    pub async fn find_active_for_user_provider<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        provider: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Provider.eq(provider))
            .filter(Column::RevokedAt.is_null())
            .one(db)
            .await?)
    }

    /// Find the active identity for `(user_id, provider)` `FOR UPDATE`.
    ///
    /// # Errors
    /// Database errors.
    pub async fn find_active_for_user_provider_for_update(
        tx: &DatabaseTransaction,
        user_id: i64,
        provider: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Provider.eq(provider))
            .filter(Column::RevokedAt.is_null())
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// List all active linked OAuth identities for a user (ordered newest first).
    ///
    /// # Errors
    /// Database errors.
    pub async fn list_active_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::RevokedAt.is_null())
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .all(db)
            .await?)
    }

    /// Count active linked OAuth identities for `user_id`.
    ///
    /// # Errors
    /// Database errors.
    pub async fn count_active_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<usize> {
        let count = Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::RevokedAt.is_null())
            .count(db)
            .await?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    /// Revoke all active OAuth identities for `user_id` (e.g. account deactivation / reclaim).
    ///
    /// # Errors
    /// Database errors.
    pub async fn revoke_all_for_user_in_tx(
        tx: &DatabaseTransaction,
        user_id: i64,
        revoked_at: DateTimeWithTimeZone,
    ) -> Result<u64, DbErr> {
        let res = tx
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE user_oauth_identities \
                 SET revoked_at = $1, updated_at = $1 \
                 WHERE user_id = $2 AND revoked_at IS NULL",
                [revoked_at.into(), user_id.into()],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Soft-revoke this single OAuth identity inside a transaction.
    ///
    /// # Errors
    /// Database errors.
    pub async fn revoke_in_tx(
        self,
        tx: &DatabaseTransaction,
        revoked_at: DateTimeWithTimeZone,
    ) -> ModelResult<Self> {
        let mut am: ActiveModel = self.into();
        am.revoked_at = Set(Some(revoked_at));
        am.updated_at = Set(revoked_at);
        Ok(am.update(tx).await?)
    }
}
