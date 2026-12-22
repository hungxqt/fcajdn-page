//! Database-persisted system feature flags (`system_feature_flags`).

use sea_orm::{
    entity::prelude::*, ActiveValue::Set, DatabaseTransaction, DbBackend, QueryOrder, QuerySelect,
    Statement,
};

pub use super::_entities::system_feature_flags::{self, ActiveModel, Column, Entity, Model};
pub type SystemFeatureFlags = Entity;

/// Key of the Multi-account Switch flag, seeded `false` by its migration.
pub const MULTI_ACCOUNT_FLAG_KEY: &str = "multi_account_enabled";

/// Whether the flag `key` is enabled, without a lock. A missing row reads as off.
///
/// # Errors
/// Propagates database errors.
pub async fn is_enabled<C: ConnectionTrait>(db: &C, key: &str) -> Result<bool, DbErr> {
    Ok(Entity::find()
        .filter(Column::Key.eq(key))
        .one(db)
        .await?
        .is_some_and(|flag| flag.enabled))
}

/// Whether the flag `key` is enabled, reading its row `FOR SHARE` so an admin toggle (which
/// takes `FOR UPDATE`) serializes with the caller's transaction (INV-11). A missing row reads
/// as off.
///
/// # Errors
/// Propagates database errors.
pub async fn is_enabled_for_share_in_tx<C: ConnectionTrait>(
    conn: &C,
    key: &str,
) -> Result<bool, DbErr> {
    Ok(Entity::find()
        .filter(Column::Key.eq(key))
        .lock_shared()
        .one(conn)
        .await?
        .is_some_and(|flag| flag.enabled))
}

/// Lock the flag row `key` `FOR UPDATE`.
///
/// # Errors
/// Propagates database errors.
pub async fn find_by_key_for_update_in_tx(
    tx: &DatabaseTransaction,
    key: &str,
) -> Result<Option<Model>, DbErr> {
    Entity::find()
        .filter(Column::Key.eq(key))
        .lock_exclusive()
        .one(tx)
        .await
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

/// Default feature flag seed entry.
#[derive(Debug, Clone, Copy)]
pub struct DefaultFlagSeed {
    pub key: &'static str,
    pub enabled: bool,
    pub description: &'static str,
}

impl Model {
    /// List all persisted feature flags ordered by `id ASC`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn find_all_ordered<C: ConnectionTrait>(db: &C) -> Result<Vec<Self>, DbErr> {
        Entity::find().order_by_asc(Column::Id).all(db).await
    }

    /// Ensure all canonical flag keys exist inside an open transaction and lock them `FOR UPDATE`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn ensure_and_lock_all_in_tx(
        tx: &DatabaseTransaction,
        seeds: &[DefaultFlagSeed],
    ) -> Result<Vec<Self>, DbErr> {
        for seed in seeds {
            tx.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO system_feature_flags (key, enabled, description) \
                 VALUES ($1, $2, $3) ON CONFLICT (key) DO NOTHING",
                [
                    seed.key.into(),
                    seed.enabled.into(),
                    seed.description.into(),
                ],
            ))
            .await?;
        }

        Entity::find()
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await
    }

    /// Update a flag's enabled state, timestamp, and actor inside `tx`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn set_enabled_in_tx(
        self,
        tx: &DatabaseTransaction,
        enabled: bool,
        updated_by: i64,
        updated_at: DateTimeWithTimeZone,
    ) -> Result<Self, DbErr> {
        let mut am: ActiveModel = self.into();
        am.enabled = Set(enabled);
        am.updated_by = Set(Some(updated_by));
        am.updated_at = Set(updated_at);
        am.update(tx).await
    }
}
