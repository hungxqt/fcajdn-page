//! Browser account groups (`account_session_groups`), ADR-multi-account 3.1-3.3.
//!
//! A group is the set of accounts signed in on one browser profile. The browser knows it only
//! through the group token: the raw value exists in `Set-Cookie` only, the row stores its
//! SHA-256 hex (INV-5). Every membership addition rotates the token (INV-6).

use aws_lc_rs::constant_time;
use chrono::{Duration, Utc};
use sea_orm::{
    entity::prelude::*, ActiveValue::Set, DatabaseTransaction, DbBackend, QuerySelect, Statement,
};

pub use super::_entities::account_session_groups::{self, ActiveModel, Column, Entity, Model};
use crate::{
    errors::AppError,
    services::tokens::{self, RawToken},
};

pub type AccountSessionGroups = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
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

/// The raw group token. It has no `Display`/`Serialize` and a masked `Debug`; the only way to
/// read it is [`GroupToken::expose`], used by the cookie helper that builds `Set-Cookie`.
pub struct GroupToken(RawToken);

impl GroupToken {
    /// The raw token text, for `Set-Cookie` only.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.expose()
    }
}

impl std::fmt::Debug for GroupToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GroupToken(***)")
    }
}

/// Proof that this request verified the presented group token under `FOR UPDATE` and deleted
/// that group (INV-12, PLAN D2). Its only constructor is [`Model::delete_verified_in_tx`], and
/// `cookies::attach_group_clear` requires one, so no other path can clear the group cookie.
#[derive(Debug)]
pub struct DeletedGroup {
    pid: Uuid,
}

impl DeletedGroup {
    /// Public id of the deleted group (audit, logs).
    #[must_use]
    pub const fn pid(&self) -> Uuid {
        self.pid
    }
}

fn lifetime(max_lifetime_seconds: u64) -> Result<Duration, AppError> {
    i64::try_from(max_lifetime_seconds)
        .ok()
        .and_then(Duration::try_seconds)
        .filter(|d| *d > Duration::zero())
        .ok_or_else(|| AppError::Internal("group max_lifetime_seconds out of range".to_string()))
}

/// Find a live group (`expires_at > now()`) by the SHA-256 hex of the presented token.
///
/// # Errors
/// Database errors.
pub async fn find_live_by_token_hash<C: ConnectionTrait>(
    db: &C,
    token_hash: &str,
) -> Result<Option<Model>, AppError> {
    Ok(Entity::find()
        .filter(Column::TokenHash.eq(token_hash))
        .filter(Column::ExpiresAt.gt(Utc::now().fixed_offset()))
        .one(db)
        .await?)
}

/// Lock a group row by id (`FOR UPDATE`), whether live or not.
///
/// # Errors
/// Database errors.
pub async fn find_by_id_for_update_in_tx(
    tx: &DatabaseTransaction,
    id: i64,
) -> Result<Option<Model>, AppError> {
    Ok(Entity::find_by_id(id).lock_exclusive().one(tx).await?)
}

/// Create a group with a fresh token that expires `max_lifetime_seconds` from now.
///
/// # Errors
/// `AppError::Internal` when the lifetime is out of range, or database errors.
pub async fn create_in_tx(
    tx: &DatabaseTransaction,
    max_lifetime_seconds: u64,
) -> Result<(Model, GroupToken), AppError> {
    let ttl = lifetime(max_lifetime_seconds)?;
    let now = Utc::now().fixed_offset();
    let (raw, token_hash) = tokens::generate();
    let group = ActiveModel {
        pid: Set(Uuid::new_v4()),
        token_hash: Set(token_hash),
        created_at: Set(now),
        updated_at: Set(now),
        token_rotated_at: Set(now),
        expires_at: Set(now + ttl),
        ..Default::default()
    }
    .insert(tx)
    .await?;
    Ok((group, GroupToken(raw)))
}

impl Model {
    /// Constant-time comparison of the stored hash with the hash of the presented token.
    #[must_use]
    pub fn token_matches(&self, presented_hash: &str) -> bool {
        constant_time::verify_slices_are_equal(
            self.token_hash.as_bytes(),
            presented_hash.as_bytes(),
        )
        .is_ok()
    }

    /// Replace the token (INV-6): new hash, `token_rotated_at = now`,
    /// `expires_at = now + max_lifetime_seconds`. The caller holds the row lock.
    ///
    /// # Errors
    /// `AppError::Internal` when the lifetime is out of range, or database errors.
    pub async fn rotate_token_in_tx(
        self,
        tx: &DatabaseTransaction,
        max_lifetime_seconds: u64,
    ) -> Result<(Self, GroupToken), AppError> {
        let ttl = lifetime(max_lifetime_seconds)?;
        let now = Utc::now().fixed_offset();
        let (raw, token_hash) = tokens::generate();
        let mut am: ActiveModel = self.into();
        am.token_hash = Set(token_hash);
        am.token_rotated_at = Set(now);
        am.expires_at = Set(now + ttl);
        am.updated_at = Set(now);
        let group = am.update(tx).await?;
        Ok((group, GroupToken(raw)))
    }

    /// Delete a group whose presented token the caller verified under `FOR UPDATE`. Members
    /// cascade. The returned [`DeletedGroup`] is what allows clearing the group cookie.
    ///
    /// # Errors
    /// `AccountGroupChanged` when the row or its token changed since it was read, or database
    /// errors.
    pub async fn delete_verified_in_tx(
        self,
        tx: &DatabaseTransaction,
    ) -> Result<DeletedGroup, AppError> {
        let res = tx
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM account_session_groups WHERE id = $1 AND token_hash = $2",
                [self.id.into(), self.token_hash.clone().into()],
            ))
            .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::AccountGroupChanged);
        }
        Ok(DeletedGroup { pid: self.pid })
    }

    /// Delete a group without a verified token (flows authorized by the request's own session,
    /// such as Regroup or the last member leaving through Logout All Devices). The response
    /// must not clear the group cookie.
    ///
    /// # Errors
    /// Database errors.
    pub async fn delete_unverified_in_tx(self, tx: &DatabaseTransaction) -> Result<(), AppError> {
        Entity::delete_by_id(self.id).exec(tx).await?;
        Ok(())
    }
}

/// Batch-delete groups that expired more than `retention_days` ago (members cascade).
///
/// # Errors
/// Database errors.
pub async fn purge_expired_batches<C: ConnectionTrait>(
    db: &C,
    retention_days: i64,
    batch_size: i64,
) -> Result<u64, DbErr> {
    let days = i32::try_from(retention_days)
        .map_err(|_| DbErr::Custom("group retention_days out of range".to_string()))?;
    let mut total = 0;
    loop {
        let deleted = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM account_session_groups \
                 WHERE id IN ( \
                   SELECT id FROM account_session_groups \
                   WHERE expires_at < now() - make_interval(days => $1::integer) \
                   ORDER BY id LIMIT $2::bigint FOR UPDATE SKIP LOCKED \
                 )",
                [days.into(), batch_size.into()],
            ))
            .await?
            .rows_affected();
        total += deleted;
        if deleted == 0 || i64::try_from(deleted).unwrap_or(i64::MAX) < batch_size {
            return Ok(total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MA-T11-02: the group token's `Debug` never prints the value.
    #[test]
    fn ma_t11_02_group_token_debug_is_masked() {
        let (raw, _) = tokens::generate();
        let token = GroupToken(raw);
        let shown = format!("{token:?}");
        assert_eq!(shown, "GroupToken(***)");
        assert!(!shown.contains(token.expose()));
    }

    /// MA-T11-02: `DeletedGroup` carries no token.
    #[test]
    fn ma_t11_02_deleted_group_debug_shows_only_the_pid() {
        let pid = Uuid::new_v4();
        let deleted = DeletedGroup { pid };
        assert_eq!(
            format!("{deleted:?}"),
            format!("DeletedGroup {{ pid: {pid} }}")
        );
        assert_eq!(deleted.pid(), pid);
    }

    #[test]
    fn lifetime_rejects_zero_and_overflow() {
        assert!(lifetime(0).is_err());
        assert!(lifetime(u64::MAX).is_err());
        assert_eq!(lifetime(604_800).unwrap(), Duration::seconds(604_800));
    }
}
