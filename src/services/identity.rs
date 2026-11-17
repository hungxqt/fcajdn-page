//! Registration, login, email verification, password reset and session revocation
//! (design 7.2 to 7.11).
//!
//! Every use-case that sends an email is split in two: `*_in_tx` runs the database part under a
//! row lock and returns the job to enqueue; the public wrapper enqueues after commit and never
//! fails because of the queue (design 5.6, 7.2 step 4).

use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, OnceLock,
};

use chrono::{Duration, Utc};
use loco_rs::{app::AppContext, hash, model::ModelError};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseTransaction, DbBackend, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
    QuerySelect, Statement, TransactionTrait,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::{db_sqlstate, AppError},
    models::{
        _entities::users,
        account_verification_audits::{
            self, AuditWithActor, EventKind, NewAudit, VerificationMethod, VerificationSource,
            REASON_MAX_LENGTH,
        },
        notification_preferences::{Model as NotificationPreference, NotificationType},
        user_avatars,
        users::{Model, RegisterParams, VerificationPurpose},
    },
    services::{begin_locking_tx, email_ownership_policies, tokens},
    settings::AppSettings,
    workers::auth_email::{enqueue_auth_email, AuthEmailArgs, AuthEmailKind},
};

/// SQLSTATE `unique_violation`.
const UNIQUE_VIOLATION: &str = "23505";

#[derive(Debug)]
pub struct LoginResult {
    pub user: Model,
    pub avatar: Option<user_avatars::Model>,
    pub access_token: String,
    pub expires_in: u64,
}

/// Result of [`verify_account_manual_in_tx`] / [`verify_account_manual`] (API-57).
#[derive(Debug, Clone)]
pub struct ManualVerifyResult {
    pub user: Model,
    pub avatar: Option<user_avatars::Model>,
    pub verification_audit: Option<AuditWithActor>,
    pub changed: bool,
}

fn now() -> chrono::DateTime<chrono::FixedOffset> {
    Utc::now().fixed_offset()
}

async fn db_now(
    tx: &DatabaseTransaction,
) -> Result<chrono::DateTime<chrono::FixedOffset>, AppError> {
    let row = tx
        .query_one_raw(Statement::from_string(DbBackend::Postgres, "SELECT now()"))
        .await?
        .ok_or_else(|| AppError::Internal("SELECT now() returned no row".to_string()))?;
    Ok(row.try_get::<chrono::DateTime<chrono::FixedOffset>>("", "now")?)
}

fn checked_next_i32(value: i32, field: &str) -> Result<i32, AppError> {
    value.checked_add(1).ok_or_else(|| {
        tracing::error!(field, "integer counter overflow reached i32::MAX");
        AppError::ServiceUnavailable("counter capacity reached".to_string())
    })
}

fn normalize_audit_reason(reason: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = reason else {
        return Ok(None);
    };
    if raw.contains('\0') {
        return Err(AppError::validation(
            "reason",
            "invalid_reason",
            "Lý do không được chứa ký tự điều khiển.",
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > REASON_MAX_LENGTH {
        return Err(AppError::validation(
            "reason",
            "reason_too_long",
            "Lý do tối đa 1000 ký tự.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

// ---------------------------------------------------------------------------------------------
// password hashing helpers (Argon2 is CPU-bound: keep it off the async workers)
// ---------------------------------------------------------------------------------------------

/// How long a request waits for an Argon2 slot before it is answered with `503` (SEC-08).
const ARGON2_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Process-wide bound on concurrent Argon2 work: each hash costs about 19 MiB and 50 ms of CPU,
/// so an unbounded burst would exhaust memory. Sized to twice the cores, at least 2.
fn argon2_semaphore() -> &'static Arc<Semaphore> {
    static SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(2, std::num::NonZeroUsize::get);
        Arc::new(Semaphore::new((cores * 2).max(2)))
    })
}

/// Take one permit, or fail with `503` when none frees up within `wait`.
async fn acquire_permit(
    sem: &Arc<Semaphore>,
    wait: std::time::Duration,
) -> Result<OwnedSemaphorePermit, AppError> {
    match tokio::time::timeout(wait, Arc::clone(sem).acquire_owned()).await {
        Ok(Ok(permit)) => Ok(permit),
        Ok(Err(_)) => Err(AppError::Internal("argon2 semaphore closed".to_string())),
        Err(_) => Err(AppError::ServiceUnavailable(
            "argon2 concurrency limit reached".to_string(),
        )),
    }
}

static HASH_CALLS: AtomicUsize = AtomicUsize::new(0);
static VERIFY_CALLS: AtomicUsize = AtomicUsize::new(0);

/// Reset test-inspection counters for Argon2 hash and verify calls.
#[doc(hidden)]
pub fn reset_argon2_call_counts() {
    HASH_CALLS.store(0, Ordering::SeqCst);
    VERIFY_CALLS.store(0, Ordering::SeqCst);
}

/// Read `(hash_calls, verify_calls)` performed since the last reset.
#[doc(hidden)]
#[must_use]
pub fn argon2_call_counts() -> (usize, usize) {
    (
        HASH_CALLS.load(Ordering::SeqCst),
        VERIFY_CALLS.load(Ordering::SeqCst),
    )
}

/// Acquire every currently available Argon2 semaphore permit (restored automatically on drop).
/// Used by integration tests (`TC-AUTH-TIMING-01`) to test `503` saturation and inspect DB
/// connections while Argon2 is gated without altering production configuration.
#[doc(hidden)]
#[must_use]
pub fn drain_argon2_permits() -> Vec<OwnedSemaphorePermit> {
    let sem = argon2_semaphore();
    let mut permits = Vec::new();
    while let Ok(permit) = Arc::clone(sem).try_acquire_owned() {
        permits.push(permit);
    }
    permits
}

async fn hash_blocking(password: String) -> Result<String, AppError> {
    let permit = acquire_permit(argon2_semaphore(), ARGON2_WAIT).await?;
    HASH_CALLS.fetch_add(1, Ordering::SeqCst);
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hash::hash_password(&password)
    })
    .await
    .map_err(|e| AppError::Internal(format!("password hashing task failed: {e}")))?
    .map_err(AppError::from)
}

async fn verify_blocking(password: String, hashed: String) -> Result<bool, AppError> {
    let permit = acquire_permit(argon2_semaphore(), ARGON2_WAIT).await?;
    VERIFY_CALLS.fetch_add(1, Ordering::SeqCst);
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hash::verify_password(&password, &hashed)
    })
    .await
    .map_err(|e| AppError::Internal(format!("password verification task failed: {e}")))
}

/// Process-wide Argon2 hash of a constant string. Verifying against it costs the same as a real
/// verification, so "unknown email" and "locked account" take as long as "wrong password".
fn dummy_hash() -> &'static str {
    static DUMMY: OnceLock<String> = OnceLock::new();
    DUMMY.get_or_init(|| hash::hash_password("dummy-password-for-timing").unwrap_or_default())
}

async fn dummy_verify(password: String) -> Result<(), AppError> {
    verify_blocking(password, dummy_hash().to_string())
        .await
        .map(|_| ())
}

// ---------------------------------------------------------------------------------------------
// enqueue after commit
// ---------------------------------------------------------------------------------------------

/// Enqueue the job for an accepted request. A failure is logged and swallowed: the API response
/// must not depend on the queue (design 7.2 step 4, F22).
async fn enqueue_after_commit(ctx: &AppContext, args: Option<AuthEmailArgs>) {
    let Some(args) = args else { return };
    let user_id = args.user_id;
    if let Err(err) = enqueue_auth_email(ctx, args).await {
        // Log the public id, never the email address (design 11.13).
        let pid = users::Entity::find_by_id(user_id)
            .one(&ctx.db)
            .await
            .ok()
            .flatten()
            .map(|u| u.pid.to_string());
        tracing::warn!(
            user_pid = pid.as_deref().unwrap_or("unknown"),
            error = %err,
            "auth email enqueue failed"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// register
// ---------------------------------------------------------------------------------------------

/// Register a user. Same outcome whether or not the email already exists.
///
/// # Errors
/// Database or hashing failures.
pub async fn register(ctx: &AppContext, p: &RegisterParams) -> Result<(), AppError> {
    let args = register_in_tx(ctx, p).await?;
    enqueue_after_commit(ctx, args).await;
    Ok(())
}

/// Transaction part of [`register`]. Returns the job to enqueue, or `None` when the email was
/// already registered.
///
/// # Errors
/// Database or hashing failures.
pub async fn register_in_tx(
    ctx: &AppContext,
    p: &RegisterParams,
) -> Result<Option<AuthEmailArgs>, AppError> {
    // Hash before looking the email up, so a new and an existing address cost the same time
    // (no enumeration by timing) and no lock is held while Argon2 runs.
    let password_hash = hash_blocking(p.password.clone()).await?;

    let tx = ctx.db.begin().await?;
    match Model::find_by_email(&tx, &p.email).await {
        Ok(_) => return Ok(None),
        Err(ModelError::EntityNotFound) => {}
        Err(e) => return Err(e.into()),
    }

    let insert = users::ActiveModel {
        email: Set(p.email.clone()),
        password: Set(password_hash),
        name: Set(p.name.clone()),
        role: Set("user".to_string()),
        status: Set("active".to_string()),
        email_verification_generation: Set(1),
        email_verification_purpose: Set(Some(
            VerificationPurpose::AccountVerification
                .as_str()
                .to_string(),
        )),
        email_verification_requested_at: Set(Some(now())),
        ..Default::default()
    }
    .insert(&tx)
    .await;

    let user = match insert {
        Ok(user) => user,
        // A concurrent registration of the same email won the race: same answer as "exists".
        Err(err) if db_sqlstate(&err).as_deref() == Some(UNIQUE_VIOLATION) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    // Explicit opt-in (Q27, N9): a row only when the box was ticked, in the same transaction.
    // No row means not opted in; the response is the same either way.
    if p.subscribe_event_announcements {
        NotificationPreference::upsert(&tx, user.id, NotificationType::EventPublished, true)
            .await?;
    }
    tx.commit().await?;

    Ok(Some(AuthEmailArgs {
        user_id: user.id,
        kind: AuthEmailKind::Verification,
        generation: 1,
    }))
}

// ---------------------------------------------------------------------------------------------
// resend verification / forgot password
// ---------------------------------------------------------------------------------------------

fn cooldown_elapsed(
    requested_at: Option<chrono::DateTime<chrono::FixedOffset>>,
    cooldown_seconds: i64,
) -> bool {
    requested_at.is_none_or(|t| t + Duration::seconds(cooldown_seconds) <= now())
}

/// Request a new verification email. Always succeeds from the caller's view.
///
/// # Errors
/// Database failures.
pub async fn request_verification_resend(ctx: &AppContext, email: &str) -> Result<(), AppError> {
    let args = request_verification_resend_in_tx(ctx, email).await?;
    enqueue_after_commit(ctx, args).await;
    Ok(())
}

/// Transaction part of [`request_verification_resend`].
///
/// # Errors
/// Database failures.
pub async fn request_verification_resend_in_tx(
    ctx: &AppContext,
    email: &str,
) -> Result<Option<AuthEmailArgs>, AppError> {
    let settings = AppSettings::get(ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(user) = Model::find_by_email_for_update(&tx, email).await? else {
        return Ok(None);
    };
    if user.email_verified_at.is_some()
        || !cooldown_elapsed(
            user.email_verification_requested_at,
            settings.auth.email_resend_cooldown_seconds,
        )
    {
        return Ok(None);
    }

    let generation = checked_next_i32(
        user.email_verification_generation,
        "email_verification_generation",
    )?;
    let user_id = user.id;
    let mut am = user.into_active_model();
    am.email_verification_generation = Set(generation);
    am.email_verification_token = Set(None);
    am.email_verification_sent_at = Set(None);
    am.email_verification_purpose = Set(Some(
        VerificationPurpose::AccountVerification
            .as_str()
            .to_string(),
    ));
    am.email_ownership_request_tv = Set(None);
    am.email_verification_requested_at = Set(Some(now()));
    am.update(&tx).await?;
    tx.commit().await?;

    Ok(Some(AuthEmailArgs {
        user_id,
        kind: AuthEmailKind::Verification,
        generation,
    }))
}

/// Request a password reset email. Always succeeds from the caller's view.
///
/// # Errors
/// Database failures.
pub async fn request_password_reset(ctx: &AppContext, email: &str) -> Result<(), AppError> {
    let args = request_password_reset_in_tx(ctx, email).await?;
    enqueue_after_commit(ctx, args).await;
    Ok(())
}

/// Transaction part of [`request_password_reset`].
///
/// # Errors
/// Database failures.
pub async fn request_password_reset_in_tx(
    ctx: &AppContext,
    email: &str,
) -> Result<Option<AuthEmailArgs>, AppError> {
    let settings = AppSettings::get(ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let user = Model::find_by_email_for_update(&tx, email).await?;
    let policy = email_ownership_policies::load_effective_policy(&tx).await?;
    let Some(user) = user else {
        return Ok(None);
    };
    // v1.6 (design 7.15): reset emails require an active, account-verified user, and proven mailbox
    // ownership when `require_email_ownership_for_password_reset` is enabled.
    if user.account_status()? != AccountStatus::Active
        || user.email_verified_at.is_none()
        || (policy.require_email_ownership_for_password_reset
            && user.email_ownership_verified_at.is_none())
        || !cooldown_elapsed(
            user.reset_requested_at,
            settings.auth.email_resend_cooldown_seconds,
        )
    {
        return Ok(None);
    }

    let generation = checked_next_i32(user.password_reset_generation, "password_reset_generation")?;
    let user_id = user.id;
    let mut am = user.into_active_model();
    am.password_reset_generation = Set(generation);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    am.reset_requested_at = Set(Some(now()));
    am.update(&tx).await?;
    tx.commit().await?;

    Ok(Some(AuthEmailArgs {
        user_id,
        kind: AuthEmailKind::PasswordReset,
        generation,
    }))
}

// ---------------------------------------------------------------------------------------------
// verify email
// ---------------------------------------------------------------------------------------------

/// Consume an account-verification email token (API-02, design 7.14).
///
/// Rejects `email_ownership` challenge tokens; records both `account_verified` and
/// `ownership_established` audit entries in the same transaction.
///
/// # Errors
/// `InvalidToken` when the token is unknown, expired, replaced, already used, or for another
/// purpose.
pub async fn verify_email(ctx: &AppContext, raw_token: &str) -> Result<(), AppError> {
    let settings = AppSettings::get(ctx)?;
    let token_hash = tokens::hash(raw_token);
    let ttl = Duration::hours(settings.auth.email_verification_ttl_hours);

    let Some(candidate) = Model::find_by_verification_token_hash(&ctx.db, &token_hash).await?
    else {
        return Err(AppError::InvalidToken);
    };

    let tx = begin_locking_tx(&ctx.db).await?;
    // Re-read on the locked row: the token may have been used, cleared by manual verify, or replaced.
    let Some(user) = Model::find_by_id_for_update(&tx, candidate.id).await? else {
        return Err(AppError::InvalidToken);
    };
    let unverified = user.email_verified_at.is_none();
    let purpose_matches = user.email_verification_purpose.as_deref()
        == Some(VerificationPurpose::AccountVerification.as_str());
    let current = user.email_verification_token.as_deref() == Some(token_hash.as_str());
    let fresh = user
        .email_verification_sent_at
        .is_some_and(|sent| sent + ttl >= now());
    if !unverified || !purpose_matches || !current || !fresh {
        return Err(AppError::InvalidToken);
    }

    let verified_at = db_now(&tx).await?;
    let user_id = user.id;
    let mut am = user.into_active_model();
    am.email_verified_at = Set(Some(verified_at));
    am.account_verification_method = Set(Some(VerificationMethod::EmailLink.as_str().to_string()));
    am.email_ownership_verified_at = Set(Some(verified_at));
    am.email_verification_token = Set(None);
    am.email_verification_sent_at = Set(None);
    am.email_verification_purpose = Set(None);
    am.email_ownership_request_tv = Set(None);
    am.update(&tx).await?;

    account_verification_audits::Model::record_in_tx(
        &tx,
        NewAudit {
            target_user_id: user_id,
            event_kind: EventKind::AccountVerified,
            actor_user_id: None,
            method: VerificationMethod::EmailLink,
            source: VerificationSource::VerifyEmail,
            verified_at,
            reason: None,
        },
    )
    .await?;
    account_verification_audits::Model::record_in_tx(
        &tx,
        NewAudit {
            target_user_id: user_id,
            event_kind: EventKind::OwnershipEstablished,
            actor_user_id: None,
            method: VerificationMethod::EmailLink,
            source: VerificationSource::VerifyEmail,
            verified_at,
            reason: None,
        },
    )
    .await?;

    tx.commit().await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// login
// ---------------------------------------------------------------------------------------------

async fn issue_session(ctx: &AppContext, user: Model) -> Result<LoginResult, AppError> {
    let jwt = ctx.config.get_jwt_config()?;
    let access_token = user.generate_jwt(&jwt.secret, jwt.expiration)?;
    let avatar = user_avatars::Model::find_active_for_user(&ctx.db, user.id).await?;
    Ok(LoginResult {
        user,
        avatar,
        access_token,
        expires_in: jwt.expiration,
    })
}

/// One atomic statement: increments the counter and, on reaching the limit, locks the account
/// and resets the counter. Concurrent wrong passwords cannot lose updates.
async fn record_failed_login(
    ctx: &AppContext,
    user_id: i64,
    max_attempts: i32,
    lockout_minutes: i64,
) -> Result<(), AppError> {
    let minutes = i32::try_from(lockout_minutes)
        .map_err(|_| AppError::Internal("login_lockout_minutes out of range".to_string()))?;
    ctx.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE users SET \
               failed_login_attempts = CASE WHEN failed_login_attempts + 1 >= $1 \
                 THEN 0 ELSE failed_login_attempts + 1 END, \
               locked_until = CASE WHEN failed_login_attempts + 1 >= $1 \
                 THEN now() + make_interval(mins => $2) ELSE locked_until END, \
               updated_at = now() \
             WHERE id = $3",
            [max_attempts.into(), minutes.into(), user_id.into()],
        ))
        .await?;
    Ok(())
}

/// Authenticate and issue a JWT (design 7.3).
///
/// # Errors
/// `InvalidCredentials` (unknown email, wrong password, temporarily locked),
/// `EmailNotVerified`, `AccountSuspended`.
pub async fn login(ctx: &AppContext, email: &str, password: &str) -> Result<LoginResult, AppError> {
    let settings = AppSettings::get(ctx)?;

    let user = match Model::find_by_email(&ctx.db, email).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => {
            dummy_verify(password.to_string()).await?;
            return Err(AppError::InvalidCredentials);
        }
        Err(e) => return Err(e.into()),
    };

    if user.locked_until.is_some_and(|until| until > now()) {
        dummy_verify(password.to_string()).await?;
        return Err(AppError::InvalidCredentials);
    }

    if !verify_blocking(password.to_string(), user.password.clone()).await? {
        record_failed_login(
            ctx,
            user.id,
            settings.auth.login_max_failed_attempts,
            settings.auth.login_lockout_minutes,
        )
        .await?;
        return Err(AppError::InvalidCredentials);
    }

    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    if user.account_status()? == AccountStatus::Suspended {
        return Err(AppError::AccountSuspended);
    }

    let mut am = user.into_active_model();
    am.failed_login_attempts = Set(0);
    am.locked_until = Set(None);
    am.last_login_at = Set(Some(now()));
    let user = am.update(&ctx.db).await?;
    issue_session(ctx, user).await
}

// ---------------------------------------------------------------------------------------------
// reset / change password, logout-all
// ---------------------------------------------------------------------------------------------

/// Set a new password with a reset token (API-06, design 7.7.3, 7.14, 7.15).
///
/// Always requires an active, account-verified user, and requires proven
/// `email_ownership_verified_at` when `require_email_ownership_for_password_reset` is enabled.
/// Never sets `email_verified_at`, `email_ownership_verified_at`, `account_verification_method`, or
/// verification audits.
///
/// # Errors
/// `InvalidToken` when the token is unknown, expired, replaced, revoked, or the account is
/// ineligible under the current policy.
pub async fn reset_password(
    ctx: &AppContext,
    raw_token: &str,
    new_password: &str,
) -> Result<(), AppError> {
    let settings = AppSettings::get(ctx)?;
    let token_hash = tokens::hash(raw_token);
    let ttl = Duration::minutes(settings.auth.password_reset_ttl_minutes);

    let policy = email_ownership_policies::load_effective_policy(&ctx.db).await?;
    let Some(candidate) = Model::find_by_reset_token_hash(&ctx.db, &token_hash).await? else {
        return Err(AppError::InvalidToken);
    };
    if candidate.account_status()? != AccountStatus::Active
        || candidate.email_verified_at.is_none()
        || (policy.require_email_ownership_for_password_reset
            && candidate.email_ownership_verified_at.is_none())
        || candidate
            .reset_sent_at
            .is_none_or(|sent| sent + ttl < now())
    {
        return Err(AppError::InvalidToken);
    }

    // Hash outside the transaction: no row lock is held while Argon2 runs.
    let password_hash = hash_blocking(new_password.to_string()).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(user) = Model::find_by_id_for_update(&tx, candidate.id).await? else {
        return Err(AppError::InvalidToken);
    };
    let policy = email_ownership_policies::load_effective_policy(&tx).await?;
    let active = user.account_status()? == AccountStatus::Active;
    let verified = user.email_verified_at.is_some();
    let ownership = !policy.require_email_ownership_for_password_reset
        || user.email_ownership_verified_at.is_some();
    let current = user.reset_token.as_deref() == Some(token_hash.as_str());
    let fresh = user.reset_sent_at.is_some_and(|sent| sent + ttl >= now());
    if !active || !verified || !ownership || !current || !fresh {
        return Err(AppError::InvalidToken);
    }

    let token_version = checked_next_i32(user.token_version, "token_version")?;
    let generation = checked_next_i32(user.password_reset_generation, "password_reset_generation")?;
    let mut am = user.into_active_model();
    am.password = Set(password_hash);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.failed_login_attempts = Set(0);
    am.locked_until = Set(None);
    am.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Change the password of the signed-in user and return a fresh session (design 7.11).
///
/// # Errors
/// `InvalidCredentials` for a wrong current password; a `same_as_current` validation error when
/// the new password equals the current one.
pub async fn change_password(
    ctx: &AppContext,
    actor: &Actor,
    current: &str,
    new: &str,
) -> Result<LoginResult, AppError> {
    let Some(user) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
        return Err(AppError::Unauthorized);
    };

    // A wrong current password counts as a failed login (SEC-02): same atomic counter and lock
    // as `login`, taken outside any row lock. A locked account answers without running Argon2.
    if user.locked_until.is_some_and(|until| until > now()) {
        return Err(AppError::InvalidCredentials);
    }
    if !verify_blocking(current.to_string(), user.password.clone()).await? {
        let settings = AppSettings::get(ctx)?;
        record_failed_login(
            ctx,
            user.id,
            settings.auth.login_max_failed_attempts,
            settings.auth.login_lockout_minutes,
        )
        .await?;
        return Err(AppError::InvalidCredentials);
    }
    if verify_blocking(new.to_string(), user.password.clone()).await? {
        return Err(AppError::validation(
            "new_password",
            "same_as_current",
            "Mật khẩu mới phải khác mật khẩu hiện tại.",
        ));
    }
    let password_hash = hash_blocking(new.to_string()).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked.password != user.password {
        // The password changed while we were hashing: the "current" value we verified is stale.
        return Err(AppError::InvalidCredentials);
    }

    let token_version = checked_next_i32(locked.token_version, "token_version")?;
    let generation = checked_next_i32(
        locked.password_reset_generation,
        "password_reset_generation",
    )?;
    let mut am = locked.into_active_model();
    am.password = Set(password_hash);
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    let updated = am.update(&tx).await?;
    tx.commit().await?;

    issue_session(ctx, updated).await
}

/// Revoke every token of the user (`token_version + 1`).
///
/// # Errors
/// `Unauthorized` when missing; `ServiceUnavailable` on `i32::MAX` overflow; database failures.
pub async fn logout_all(ctx: &AppContext, actor: &Actor) -> Result<(), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(user) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    let next_tv = checked_next_i32(user.token_version, "token_version")?;
    let mut am = user.into_active_model();
    am.token_version = Set(next_tv);
    am.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// profile, admin grant, suspension
// ---------------------------------------------------------------------------------------------

/// Update the display name. `None` leaves the profile unchanged.
///
/// # Errors
/// `Unauthorized` when the user vanished; database failures.
pub async fn update_profile(
    ctx: &AppContext,
    actor: &Actor,
    name: Option<String>,
) -> Result<Model, AppError> {
    let Some(user) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
        return Err(AppError::Unauthorized);
    };
    let Some(name) = name else {
        return Ok(user);
    };
    let mut am = user.into_active_model();
    am.name = Set(name);
    Ok(am.update(&ctx.db).await?)
}

/// Give a user the `admin` role. Used only by the `create_admin` task (design 7.9).
///
/// # Errors
/// `NotFound` when no user has this email.
pub async fn grant_admin(ctx: &AppContext, email: &str) -> Result<Model, AppError> {
    let email = email.trim().to_lowercase();
    let user = Model::find_by_email(&ctx.db, &email).await?;
    let mut am = user.into_active_model();
    am.role = Set("admin".to_string());
    Ok(am.update(&ctx.db).await?)
}

/// Suspend an account inside the caller's transaction. No API uses this in Phase 1 (route #39 is
/// Phase 2). Revokes sessions (`token_version + 1`) and pending reset requests
/// (`password_reset_generation + 1`, reset token cleared).
///
/// # Errors
/// `NotFound` when the target does not exist.
pub async fn suspend_in_tx(
    tx: &DatabaseTransaction,
    target_id: i64,
    changed_by: Option<i64>,
    reason: &str,
) -> Result<Model, AppError> {
    let Some(user) = Model::find_by_id_for_update(tx, target_id).await? else {
        return Err(AppError::NotFound);
    };
    let token_version = checked_next_i32(user.token_version, "token_version")?;
    let generation = checked_next_i32(user.password_reset_generation, "password_reset_generation")?;
    let mut am = user.into_active_model();
    am.status = Set(AccountStatus::Suspended.as_str().to_string());
    am.status_reason = Set(Some(reason.to_string()));
    am.status_changed_at = Set(Some(now()));
    am.status_changed_by = Set(changed_by);
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    Ok(am.update(tx).await?)
}

// ---------------------------------------------------------------------------------------------
// manual account verification (API-57) and email ownership (API-58, API-59)
// ---------------------------------------------------------------------------------------------

/// Manually mark a target user's account as verified (`admin_manual`) inside an open locking
/// transaction (API-57, design 7.14, 8.14).
///
/// Locks `{actor_id, target_pid}` in ascending `id` order `FOR UPDATE`, verifies `actor`'s JWT
/// `token_version`, active status, Admin role, and `policies::can_verify_account` (no self
/// verification), then either no-ops idempotently if already verified or activates the account gate
/// without setting `email_ownership_verified_at`.
///
/// # Errors
/// `ValidationFailed` on malformed `reason`; `Unauthorized` if `actor` is missing or `tv` changed;
/// `AccountSuspended` / `Forbidden` on inactive/non-admin/self; `NotFound` if target does not
/// exist; `ServiceUnavailable` on `i32::MAX` generation overflow.
pub async fn verify_account_manual_in_tx(
    tx: &DatabaseTransaction,
    actor_id: i64,
    actor_tv: i32,
    target_pid: Uuid,
    reason: Option<&str>,
) -> Result<ManualVerifyResult, AppError> {
    let normalized_reason = normalize_audit_reason(reason)?;

    let locked_rows = users::Entity::find()
        .filter(
            Condition::any()
                .add(users::Column::Id.eq(actor_id))
                .add(users::Column::Pid.eq(target_pid)),
        )
        .order_by_asc(users::Column::Id)
        .lock_exclusive()
        .all(tx)
        .await?;

    let actor_row = locked_rows
        .iter()
        .find(|u| u.id == actor_id)
        .ok_or(AppError::Unauthorized)?;
    if actor_row.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    if actor_row.account_status()? == AccountStatus::Suspended {
        return Err(AppError::AccountSuspended);
    }
    let fresh_actor = actor_row.to_actor()?;
    if fresh_actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }
    if actor_row.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    let target = locked_rows
        .iter()
        .find(|u| u.pid == target_pid)
        .cloned()
        .ok_or(AppError::NotFound)?;

    if !policies::can_verify_account(&fresh_actor, target.id) {
        return Err(AppError::Forbidden);
    }

    if target.email_verified_at.is_some() {
        let (verification_audit, _) =
            account_verification_audits::Model::find_with_actor_for_target(tx, target.id).await?;
        let avatar = user_avatars::Model::find_active_for_user(tx, target.id).await?;
        return Ok(ManualVerifyResult {
            user: target,
            avatar,
            verification_audit,
            changed: false,
        });
    }

    let next_ver_gen = checked_next_i32(
        target.email_verification_generation,
        "email_verification_generation",
    )?;
    let next_reset_gen = checked_next_i32(
        target.password_reset_generation,
        "password_reset_generation",
    )?;
    let verified_at = db_now(tx).await?;
    let target_id = target.id;

    let mut am = target.into_active_model();
    am.email_verified_at = Set(Some(verified_at));
    am.account_verification_method =
        Set(Some(VerificationMethod::AdminManual.as_str().to_string()));
    am.email_verification_token = Set(None);
    am.email_verification_sent_at = Set(None);
    am.email_verification_purpose = Set(None);
    am.email_ownership_request_tv = Set(None);
    am.email_verification_generation = Set(next_ver_gen);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    am.password_reset_generation = Set(next_reset_gen);
    let updated = am.update(tx).await?;

    let audit = account_verification_audits::Model::record_in_tx(
        tx,
        NewAudit {
            target_user_id: target_id,
            event_kind: EventKind::AccountVerified,
            actor_user_id: Some(fresh_actor.id),
            method: VerificationMethod::AdminManual,
            source: VerificationSource::AdminManual,
            verified_at,
            reason: normalized_reason.as_deref(),
        },
    )
    .await?;

    let avatar = user_avatars::Model::find_active_for_user(tx, target_id).await?;
    Ok(ManualVerifyResult {
        user: updated,
        avatar,
        verification_audit: Some(AuditWithActor {
            audit,
            actor_pid: Some(fresh_actor.pid),
        }),
        changed: true,
    })
}

/// Manually verify a user account (API-57 wrapper).
///
/// # Errors
/// See [`verify_account_manual_in_tx`], plus `Forbidden` if caller actor is not Admin or
/// `ServiceUnavailable` if `settings.account_verification.manual_enabled` is false.
pub async fn verify_account_manual(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    target_pid: Uuid,
    reason: Option<&str>,
) -> Result<ManualVerifyResult, AppError> {
    if !actor.is_admin() {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    if !settings.account_verification.manual_enabled {
        return Err(AppError::ServiceUnavailable(
            "manual account verification is disabled".to_string(),
        ));
    }
    let tx = begin_locking_tx(&ctx.db).await?;
    let result = verify_account_manual_in_tx(&tx, actor.id, actor_tv, target_pid, reason).await?;
    tx.commit().await?;
    tracing::info!(
        actor_pid = %actor.pid,
        target_pid = %result.user.pid,
        changed = result.changed,
        reason_present = reason.is_some_and(|r| !r.trim().is_empty()),
        "account_verified_manual"
    );
    Ok(result)
}

/// Request an email ownership verification link for an already account-verified caller
/// (API-58, design 7.14, 8.19).
///
/// # Errors
/// `InvalidCredentials` on wrong current password / lockout; `EmailNotVerified` if account gate is
/// NULL; `AccountSuspended` / `Unauthorized`; database errors.
pub async fn request_email_ownership(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    current_password: &str,
) -> Result<(), AppError> {
    let args = request_email_ownership_in_tx(ctx, actor, actor_tv, current_password).await?;
    enqueue_after_commit(ctx, args).await;
    Ok(())
}

/// Transaction part of [`request_email_ownership`].
///
/// # Errors
/// See [`request_email_ownership`].
pub async fn request_email_ownership_in_tx(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    current_password: &str,
) -> Result<Option<AuthEmailArgs>, AppError> {
    let settings = AppSettings::get(ctx)?;
    let Some(user) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
        return Err(AppError::Unauthorized);
    };
    if user.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    if user.account_status()? == AccountStatus::Suspended {
        return Err(AppError::AccountSuspended);
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    if user.locked_until.is_some_and(|until| until > now()) {
        return Err(AppError::InvalidCredentials);
    }
    if !verify_blocking(current_password.to_string(), user.password.clone()).await? {
        record_failed_login(
            ctx,
            user.id,
            settings.auth.login_max_failed_attempts,
            settings.auth.login_lockout_minutes,
        )
        .await?;
        return Err(AppError::InvalidCredentials);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    if locked.account_status()? == AccountStatus::Suspended {
        return Err(AppError::AccountSuspended);
    }
    if locked.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    if locked.locked_until.is_some_and(|until| until > now()) || locked.password != user.password {
        return Err(AppError::InvalidCredentials);
    }
    if locked.email_ownership_verified_at.is_some()
        || !cooldown_elapsed(
            locked.email_verification_requested_at,
            settings.auth.email_resend_cooldown_seconds,
        )
    {
        tx.commit().await?;
        return Ok(None);
    }

    let generation = checked_next_i32(
        locked.email_verification_generation,
        "email_verification_generation",
    )?;
    let user_id = locked.id;
    let mut am = locked.into_active_model();
    am.email_verification_generation = Set(generation);
    am.email_verification_token = Set(None);
    am.email_verification_sent_at = Set(None);
    am.email_verification_purpose = Set(Some(
        VerificationPurpose::EmailOwnership.as_str().to_string(),
    ));
    am.email_ownership_request_tv = Set(Some(actor_tv));
    am.email_verification_requested_at = Set(Some(now()));
    am.update(&tx).await?;
    tx.commit().await?;

    Ok(Some(AuthEmailArgs {
        user_id,
        kind: AuthEmailKind::EmailOwnership,
        generation,
    }))
}

/// Confirm mailbox ownership for the currently authenticated caller (API-59, design 7.14, 8.19).
///
/// Looks up the target strictly from `actor.id` (never by token), checks active + account gate +
/// JWT `tv` + `email_ownership` purpose + bound `request_tv` + token digest + TTL under `FOR UPDATE`,
/// records `email_ownership_verified_at` and an `ownership_established` audit entry, clears the
/// challenge fields, and bumps `email_verification_generation`.
///
/// # Errors
/// `Unauthorized` on missing user or `tv` mismatch; `AccountSuspended` / `EmailNotVerified`;
/// `InvalidToken` if already proven, wrong purpose, stale `tv`, wrong token, or expired;
/// `ServiceUnavailable` on generation overflow.
pub async fn confirm_email_ownership(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    raw_token: &str,
) -> Result<Model, AppError> {
    let settings = AppSettings::get(ctx)?;
    let token_hash = tokens::hash(raw_token);
    let ttl = Duration::hours(settings.auth.email_verification_ttl_hours);

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(user) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if user.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    if user.account_status()? == AccountStatus::Suspended {
        return Err(AppError::AccountSuspended);
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    let ownership_unproven = user.email_ownership_verified_at.is_none();
    let purpose_matches = user.email_verification_purpose.as_deref()
        == Some(VerificationPurpose::EmailOwnership.as_str());
    let tv_bound = user.email_ownership_request_tv == Some(actor_tv);
    let token_matches = user.email_verification_token.as_deref() == Some(token_hash.as_str());
    let fresh = user
        .email_verification_sent_at
        .is_some_and(|sent| sent + ttl >= now());
    if !ownership_unproven || !purpose_matches || !tv_bound || !token_matches || !fresh {
        return Err(AppError::InvalidToken);
    }

    let next_ver_gen = checked_next_i32(
        user.email_verification_generation,
        "email_verification_generation",
    )?;
    let verified_at = db_now(&tx).await?;
    let user_id = user.id;

    let mut am = user.into_active_model();
    am.email_ownership_verified_at = Set(Some(verified_at));
    am.email_verification_token = Set(None);
    am.email_verification_sent_at = Set(None);
    am.email_verification_purpose = Set(None);
    am.email_ownership_request_tv = Set(None);
    am.email_verification_generation = Set(next_ver_gen);
    let updated = am.update(&tx).await?;

    account_verification_audits::Model::record_in_tx(
        &tx,
        NewAudit {
            target_user_id: user_id,
            event_kind: EventKind::OwnershipEstablished,
            actor_user_id: Some(user_id),
            method: VerificationMethod::EmailLink,
            source: VerificationSource::EstablishEmailOwnership,
            verified_at,
            reason: None,
        },
    )
    .await?;

    tx.commit().await?;
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use loco_rs::hash;
    use tokio::sync::Semaphore;

    use super::acquire_permit;
    use crate::errors::AppError;

    #[tokio::test]
    async fn argon2_gate_bounds_concurrency_and_answers_503() {
        let sem = Arc::new(Semaphore::new(2));
        let a = acquire_permit(&sem, Duration::from_millis(50))
            .await
            .unwrap();
        let _b = acquire_permit(&sem, Duration::from_millis(50))
            .await
            .unwrap();
        let third = acquire_permit(&sem, Duration::from_millis(50)).await;
        assert!(matches!(third, Err(AppError::ServiceUnavailable(_))));
        drop(a);
        assert!(acquire_permit(&sem, Duration::from_millis(50))
            .await
            .is_ok());
    }

    /// V11 (design 7.6, 18.3): timing of Loco's Argon2id defaults in a release build.
    /// Prints only the PHC parameter prefix, never a salt or digest.
    #[test]
    #[ignore = "V11 benchmark: run with `cargo test --lib --release argon2id_release_timing -- --ignored --nocapture`"]
    fn argon2id_release_timing() {
        const ITERS: usize = 10;
        const PASSWORD: &str = "CorrectHorseBatteryStaple!9";

        // Warm up once so allocator and page faults do not skew the first sample.
        let warmup = hash::hash_password(PASSWORD).expect("warmup argon2id hash");
        assert!(hash::verify_password(PASSWORD, &warmup));
        let params_prefix = warmup.split('$').take(4).collect::<Vec<_>>().join("$");

        let mut samples_ms: Vec<f64> = (0..ITERS)
            .map(|_| {
                let start = std::time::Instant::now();
                hash::hash_password(PASSWORD).expect("argon2id hash");
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        samples_ms.sort_by(f64::total_cmp);

        let min = samples_ms[0];
        let median = f64::midpoint(samples_ms[ITERS / 2 - 1], samples_ms[ITERS / 2]);
        let max = samples_ms[ITERS - 1];
        #[allow(clippy::cast_precision_loss)]
        let mean = samples_ms.iter().sum::<f64>() / (ITERS as f64);

        println!(
            "V11 Argon2id release timing ({params_prefix}, n={ITERS}): min={min:.2}ms median={median:.2}ms max={max:.2}ms mean={mean:.2}ms"
        );
    }
}
