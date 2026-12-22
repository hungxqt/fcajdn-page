//! Server-side opaque login sessions (`user_sessions`).

use chrono::{Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseConnection,
    DatabaseTransaction, DbBackend, DbErr, EntityTrait, QueryFilter, QuerySelect, Statement,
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
pub const REASON_OAUTH_UNLINKED: &str = "oauth_unlinked";
pub const REASON_PASSWORD_REMOVED: &str = "password_removed";
pub const REASON_PASSWORD_SET: &str = "password_set";
pub const REASON_REVOKED_BY_USER: &str = "revoked_by_user";
pub const REASON_ACCOUNT_REMOVED: &str = "account_removed";
pub const REASON_LOGOUT_ALL_ACCOUNTS: &str = "logout_all_accounts";
pub const REASON_MULTI_ACCOUNT_DISABLED: &str = "multi_account_disabled";
pub const REASON_ACCOUNT_GROUP_ABANDONED: &str = "account_group_abandoned";
pub const REASON_PRIVILEGED_SWITCHED_AWAY: &str = "privileged_switched_away";

pub const AUTH_METHOD_PASSWORD: &str = "password";
pub const AUTH_METHOD_PASSWORD_MFA: &str = "password_mfa";
pub const AUTH_METHOD_PASSKEY: &str = "passkey";
pub const AUTH_METHOD_GOOGLE_OAUTH: &str = "google_oauth";
pub const AUTH_METHOD_GOOGLE_OAUTH_MFA: &str = "google_oauth_mfa";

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

#[async_trait::async_trait]
impl sea_orm::ActiveModelBehavior for user_sessions::ActiveModel {}

fn sanitize_device_label(raw: Option<&str>) -> Option<String> {
    let cleaned: String = raw?
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(160)
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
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
    let max_lifetime = ttl_seconds.max(7 * 86_400);
    create_with_meta(
        db,
        user_id,
        ttl_seconds,
        max_lifetime,
        AUTH_METHOD_PASSWORD,
        None,
    )
    .await
}

/// Persist a new session recording explicit authentication method, device label, and absolute max lifetime.
///
/// # Errors
/// `AppError::Internal` if lifetime bounds overflow, or database errors.
pub async fn create_with_meta<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    ttl_seconds: u64,
    max_lifetime_seconds: u64,
    auth_method: &str,
    device_label: Option<&str>,
) -> Result<CreatedSession, AppError> {
    create_with_meta_and_attempt(
        db,
        user_id,
        ttl_seconds,
        max_lifetime_seconds,
        auth_method,
        device_label,
        None,
    )
    .await
}

/// Create a new persisted login session with explicit metadata and optional login-attempt
/// correlation hash (used by `GET /api/v1/auth/bootstrap` safe recovery).
///
/// # Errors
/// Propagates database insert errors or invalid duration bounds.
pub async fn create_with_meta_and_attempt<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    ttl_seconds: u64,
    max_lifetime_seconds: u64,
    auth_method: &str,
    device_label: Option<&str>,
    login_attempt_hash: Option<&str>,
) -> Result<CreatedSession, AppError> {
    let ttl_i64 = i64::try_from(ttl_seconds)
        .map_err(|_| AppError::Internal("session ttl_seconds out of range".to_string()))?;
    let max_i64 = i64::try_from(max_lifetime_seconds.max(ttl_seconds))
        .map_err(|_| AppError::Internal("session max_lifetime_seconds out of range".to_string()))?;
    let now = Utc::now().fixed_offset();
    let expires_at = now + Duration::seconds(ttl_i64);
    let max_expires_at = now + Duration::seconds(max_i64);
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
        auth_method: Set(auth_method.to_string()),
        device_label: Set(sanitize_device_label(device_label)),
        max_expires_at: Set(max_expires_at),
        login_attempt_hash: Set(login_attempt_hash.map(ToString::to_string)),
        ..Default::default()
    }
    .insert(db)
    .await?;

    Ok(CreatedSession { session, raw_token })
}

/// List all active (non-revoked, non-expired) sessions for `user_id`, ordered by most recently seen.
///
/// # Errors
/// Propagates database errors.
pub async fn list_active_for_user<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
) -> Result<Vec<user_sessions::Model>, AppError> {
    use sea_orm::QueryOrder;
    let now = Utc::now().fixed_offset();
    Ok(user_sessions::Entity::find()
        .filter(user_sessions::Column::UserId.eq(user_id))
        .filter(user_sessions::Column::RevokedAt.is_null())
        .filter(user_sessions::Column::ExpiresAt.gt(now))
        .order_by_desc(user_sessions::Column::LastSeenAt)
        .order_by_desc(user_sessions::Column::Id)
        .all(db)
        .await?)
}

/// Revoke one non-current session owned by `user_id` identified by `target_pid`,
/// returning `Some(session_id)` if an active session was revoked.
///
/// # Errors
/// `SessionNotFound`, `CannotRevokeCurrentSession`, or database errors.
pub async fn revoke_by_pid_for_user_returning_id<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    target_pid: Uuid,
    current_session_id: i64,
) -> Result<Option<i64>, AppError> {
    let Some(target) = user_sessions::Entity::find()
        .filter(user_sessions::Column::UserId.eq(user_id))
        .filter(user_sessions::Column::Pid.eq(target_pid))
        .one(db)
        .await?
    else {
        return Err(AppError::SessionNotFound);
    };
    if target.id == current_session_id {
        return Err(AppError::CannotRevokeCurrentSession);
    }
    if target.revoked_at.is_some() {
        return Ok(None);
    }
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_sessions \
             SET revoked_at = now(), revoked_reason = $1 \
             WHERE id = $2 AND user_id = $3 AND revoked_at IS NULL \
             RETURNING id",
            [
                REASON_REVOKED_BY_USER.into(),
                target.id.into(),
                user_id.into(),
            ],
        ))
        .await?;
    Ok(row.and_then(|r| r.try_get::<i64>("", "id").ok()))
}

/// Revoke one non-current session owned by `user_id` identified by `target_pid`.
///
/// # Errors
/// `SessionNotFound`, `CannotRevokeCurrentSession`, or database errors.
pub async fn revoke_by_pid_for_user<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    target_pid: Uuid,
    current_session_id: i64,
) -> Result<(), AppError> {
    let _ =
        revoke_by_pid_for_user_returning_id(db, user_id, target_pid, current_session_id).await?;
    Ok(())
}

/// Extend an active session's `expires_at` up to `min(now + ttl_seconds, max_expires_at)`.
///
/// # Errors
/// `SessionCannotRenew` when already at `max_expires_at`, or database errors.
pub async fn renew_session<C: ConnectionTrait>(
    db: &C,
    session_id: i64,
    ttl_seconds: u64,
) -> Result<(user_sessions::Model, u64), AppError> {
    let ttl_i64 = i64::try_from(ttl_seconds)
        .map_err(|_| AppError::Internal("session ttl_seconds out of range".to_string()))?;
    let Some(existing) = user_sessions::Entity::find_by_id(session_id)
        .one(db)
        .await?
    else {
        return Err(AppError::Unauthorized);
    };
    let now = Utc::now().fixed_offset();
    if existing.revoked_at.is_some() || existing.expires_at <= now {
        return Err(AppError::Unauthorized);
    }
    if existing.max_expires_at <= now || existing.expires_at >= existing.max_expires_at {
        return Err(AppError::SessionCannotRenew);
    }
    let next_expires = (now + Duration::seconds(ttl_i64)).min(existing.max_expires_at);
    let remaining_secs = u64::try_from((next_expires - now).num_seconds().max(1)).unwrap_or(1);

    let updated = user_sessions::Entity::find()
        .filter(user_sessions::Column::Id.eq(session_id))
        .filter(user_sessions::Column::RevokedAt.is_null())
        .one(db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    let mut am: user_sessions::ActiveModel = updated.into();
    am.expires_at = Set(next_expires);
    am.last_seen_at = Set(now);
    let saved = am.update(db).await?;
    Ok((saved, remaining_secs))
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

/// Revoke one session by `token_hash` idempotently, returning its session ID if revoked.
///
/// # Errors
/// Database errors.
pub async fn revoke_by_token_hash_returning_id<C: ConnectionTrait>(
    db: &C,
    token_hash: &str,
    reason: &str,
) -> Result<Option<i64>, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_sessions \
             SET revoked_at = now(), revoked_reason = $1 \
             WHERE token_hash = $2 AND revoked_at IS NULL \
             RETURNING id",
            [reason.into(), token_hash.into()],
        ))
        .await?;
    Ok(row.and_then(|r| r.try_get::<i64>("", "id").ok()))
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

/// Switch rotation (ADR-multi-account 3.5.2 step 10): give a member session a new token and
/// slide its expiry, atomically re-checking that it is still valid, below `max_expires_at`,
/// owned by `user_id` and not kiosk-locked (INV-9). `None` when the predicate no longer holds.
///
/// # Errors
/// `AppError::Internal` when `ttl_seconds` is out of range, or database errors.
pub async fn rotate_token_for_switch_in_tx<C: ConnectionTrait>(
    tx: &C,
    session_id: i64,
    user_id: i64,
    ttl_seconds: u64,
) -> Result<Option<CreatedSession>, AppError> {
    let ttl_i64 = i64::try_from(ttl_seconds)
        .map_err(|_| AppError::Internal("session ttl_seconds out of range".to_string()))?;
    let (raw_token, token_hash) = tokens::generate();
    let session = user_sessions::Entity::find()
        .from_raw_sql(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_sessions \
             SET token_hash = $1, \
                 expires_at = LEAST(now() + $2::bigint * interval '1 second', max_expires_at), \
                 last_seen_at = now() \
             WHERE id = $3 AND user_id = $4 \
               AND revoked_at IS NULL AND expires_at > now() AND max_expires_at > now() \
               AND kiosk_locked_event_id IS NULL \
             RETURNING *",
            [
                token_hash.into(),
                ttl_i64.into(),
                session_id.into(),
                user_id.into(),
            ],
        ))
        .one(tx)
        .await?;
    Ok(session.map(|session| CreatedSession { session, raw_token }))
}

/// Revoke one session only while it is still valid (`revoked_at IS NULL AND expires_at >
/// now()`, INV-13). Returns whether a row changed.
///
/// # Errors
/// Database errors.
pub async fn revoke_if_valid_in_tx<C: ConnectionTrait>(
    conn: &C,
    session_id: i64,
    reason: &str,
) -> Result<bool, AppError> {
    let res = conn
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE user_sessions \
             SET revoked_at = now(), revoked_reason = $1 \
             WHERE id = $2 AND revoked_at IS NULL AND expires_at > now()",
            [reason.into(), session_id.into()],
        ))
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Lock one session row `FOR UPDATE`, whatever its state.
///
/// # Errors
/// Database errors.
pub async fn find_by_id_for_update_in_tx(
    tx: &DatabaseTransaction,
    session_id: i64,
) -> Result<Option<user_sessions::Model>, AppError> {
    Ok(user_sessions::Entity::find_by_id(session_id)
        .lock_exclusive()
        .one(tx)
        .await?)
}

/// Lock one session row `FOR SHARE`, whatever its state.
///
/// # Errors
/// Database errors.
pub async fn find_by_id_for_share_in_tx(
    tx: &DatabaseTransaction,
    session_id: i64,
) -> Result<Option<user_sessions::Model>, AppError> {
    Ok(user_sessions::Entity::find_by_id(session_id)
        .lock_shared()
        .one(tx)
        .await?)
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
