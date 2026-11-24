//! Server-side opaque login sessions (`user_sessions`).

use chrono::{Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseConnection,
    DbBackend, DbErr, EntityTrait, QueryFilter, Statement,
};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::_entities::{user_sessions, users},
    services::tokens::{self, RawToken},
};

pub const REASON_LOGOUT: &str = "logout";
pub const REASON_LOGOUT_ALL: &str = "logout_all";
pub const REASON_LOGIN_REPLACED: &str = "login_replaced";
pub const REASON_PASSWORD_CHANGED: &str = "password_changed";
pub const REASON_PASSWORD_RESET: &str = "password_reset";
pub const REASON_EMAIL_CHANGED: &str = "email_changed";
pub const REASON_ACCOUNT_DEACTIVATED: &str = "account_deactivated";
pub const REASON_ACCOUNT_SUSPENDED: &str = "account_suspended";
pub const REASON_ROLE_CHANGED: &str = "role_changed";
pub const REASON_MFA_ENABLED: &str = "mfa_enabled";
pub const REASON_MFA_DISABLED: &str = "mfa_disabled";

pub const CLEANUP_BATCH_SIZE: i64 = 500;

/// Newly created session row alongside the one-time raw session secret (set only in `Set-Cookie`).
pub struct CreatedSession {
    pub session: user_sessions::Model,
    pub raw_token: RawToken,
}

impl std::fmt::Debug for CreatedSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CreatedSession")
            .field("pid", &self.session.pid)
            .field("user_id", &self.session.user_id)
            .field("expires_at", &self.session.expires_at)
            .finish()
    }
}

/// Persist a new session with 256-bit CSPRNG secret (`RawToken`) and SHA-256 digest at rest.
///
/// # Errors
/// `AppError::Internal` if `ttl_seconds` overflows duration range, or database errors.
pub async fn create<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    ttl_seconds: u64,
) -> Result<CreatedSession, AppError> {
    let ttl_i64 = i64::try_from(ttl_seconds)
        .map_err(|_| AppError::Internal("session ttl_seconds out of range".to_string()))?;
    let now = Utc::now().fixed_offset();
    let expires_at = now + Duration::seconds(ttl_i64);
    let (raw_token, token_hash) = tokens::generate();
    let pid = Uuid::new_v4();

    let session = user_sessions::ActiveModel {
        pid: Set(pid),
        user_id: Set(user_id),
        token_hash: Set(token_hash),
        created_at: Set(now),
        expires_at: Set(expires_at),
        last_seen_at: Set(now),
        revoked_at: Set(None),
        revoked_reason: Set(None),
        ..Default::default()
    }
    .insert(db)
    .await?;

    Ok(CreatedSession { session, raw_token })
}

/// Find any session row by `token_hash`, even if expired or revoked (for logout/rotation).
///
/// # Errors
/// Database errors.
pub async fn find_by_token_hash<C: ConnectionTrait>(
    db: &C,
    token_hash: &str,
) -> Result<Option<user_sessions::Model>, AppError> {
    Ok(user_sessions::Entity::find()
        .filter(user_sessions::Column::TokenHash.eq(token_hash))
        .one(db)
        .await?)
}

/// Look up an active, non-expired, non-revoked session joined with its `users` row.
///
/// # Errors
/// Database errors.
pub async fn find_active_with_user_by_token_hash<C: ConnectionTrait>(
    db: &C,
    token_hash: &str,
) -> Result<Option<(user_sessions::Model, users::Model)>, AppError> {
    let Some((session, Some(user))) = user_sessions::Entity::find()
        .filter(user_sessions::Column::TokenHash.eq(token_hash))
        .find_also_related(users::Entity)
        .one(db)
        .await?
    else {
        return Ok(None);
    };

    let now = Utc::now().fixed_offset();
    if session.revoked_at.is_some() || session.expires_at <= now || session.user_id != user.id {
        return Ok(None);
    }

    Ok(Some((session, user)))
}

/// Revoke one session by `token_hash` idempotently.
///
/// # Errors
/// Database errors.
pub async fn revoke_by_token_hash<C: ConnectionTrait>(
    db: &C,
    token_hash: &str,
    reason: &str,
) -> Result<u64, AppError> {
    let res = db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_sessions \
             SET revoked_at = now(), revoked_reason = $1 \
             WHERE token_hash = $2 AND revoked_at IS NULL",
            [reason.into(), token_hash.into()],
        ))
        .await?;
    Ok(res.rows_affected())
}

/// Revoke all active sessions owned by `user_id`.
///
/// # Errors
/// Database errors.
pub async fn revoke_all_for_user<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    reason: &str,
) -> Result<u64, AppError> {
    let res = db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_sessions \
             SET revoked_at = now(), revoked_reason = $1 \
             WHERE user_id = $2 AND revoked_at IS NULL",
            [reason.into(), user_id.into()],
        ))
        .await?;
    Ok(res.rows_affected())
}

/// Throttled update of `last_seen_at` (at most once per 5 minutes per session) to avoid
/// write amplification on read endpoints.
pub async fn touch_last_seen_if_stale(db: &DatabaseConnection, session_id: i64) {
    let res = db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_sessions \
             SET last_seen_at = now() \
             WHERE id = $1 \
               AND revoked_at IS NULL \
               AND expires_at > now() \
               AND last_seen_at < now() - interval '5 minutes'",
            [session_id.into()],
        ))
        .await;
    if let Err(err) = res {
        tracing::warn!(session_id, error = %err, "failed to update user_sessions.last_seen_at");
    }
}

/// Batch-delete expired or long-revoked sessions past `retention_days`.
///
/// # Errors
/// Database errors.
pub async fn purge_expired_and_revoked_batches<C: ConnectionTrait>(
    db: &C,
    retention_days: i64,
    batch_size: i64,
) -> Result<u64, DbErr> {
    let days = i32::try_from(retention_days)
        .map_err(|_| DbErr::Custom("cleanup_retention_days out of range".to_string()))?;
    let mut total = 0;
    loop {
        let deleted = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM user_sessions \
                 WHERE id IN ( \
                   SELECT id FROM user_sessions \
                   WHERE expires_at < now() - make_interval(days => $1::integer) \
                      OR (revoked_at IS NOT NULL AND revoked_at < now() - make_interval(days => $1::integer)) \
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
