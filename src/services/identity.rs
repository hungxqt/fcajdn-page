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
    ActiveModelTrait, ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend,
    EntityTrait, IntoActiveModel, Statement, TransactionTrait,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::{
    authz::{AccountStatus, Actor},
    errors::{db_sqlstate, AppError},
    models::{
        _entities::users,
        notification_preferences::{Model as NotificationPreference, NotificationType},
        users::{Model, RegisterParams},
    },
    services::{begin_locking_tx, tokens},
    settings::AppSettings,
    workers::auth_email::{enqueue_auth_email, AuthEmailArgs, AuthEmailKind},
};

/// SQLSTATE `unique_violation`.
const UNIQUE_VIOLATION: &str = "23505";

#[derive(Debug)]
pub struct LoginResult {
    pub user: Model,
    pub access_token: String,
    pub expires_in: u64,
}

fn now() -> chrono::DateTime<chrono::FixedOffset> {
    Utc::now().fixed_offset()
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

    let generation = user.email_verification_generation + 1;
    let user_id = user.id;
    let mut am = user.into_active_model();
    am.email_verification_generation = Set(generation);
    am.email_verification_token = Set(None);
    am.email_verification_sent_at = Set(None);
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
    let Some(user) = Model::find_by_email_for_update(&tx, email).await? else {
        return Ok(None);
    };
    if user.account_status()? != AccountStatus::Active
        || !cooldown_elapsed(
            user.reset_requested_at,
            settings.auth.email_resend_cooldown_seconds,
        )
    {
        return Ok(None);
    }

    let generation = user.password_reset_generation + 1;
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

/// Consume an email verification token.
///
/// # Errors
/// `InvalidToken` when the token is unknown, expired, replaced or already used.
pub async fn verify_email(ctx: &AppContext, raw_token: &str) -> Result<(), AppError> {
    let settings = AppSettings::get(ctx)?;
    let token_hash = tokens::hash(raw_token);
    let ttl = Duration::hours(settings.auth.email_verification_ttl_hours);

    let Some(candidate) = Model::find_by_verification_token_hash(&ctx.db, &token_hash).await?
    else {
        return Err(AppError::InvalidToken);
    };

    let tx = begin_locking_tx(&ctx.db).await?;
    // Re-read on the locked row: the token may have been used or replaced meanwhile.
    let Some(user) = Model::find_by_id_for_update(&tx, candidate.id).await? else {
        return Err(AppError::InvalidToken);
    };
    let current = user.email_verification_token.as_deref() == Some(token_hash.as_str());
    let fresh = user
        .email_verification_sent_at
        .is_some_and(|sent| sent + ttl >= now());
    if !current || !fresh {
        return Err(AppError::InvalidToken);
    }

    let verified_at = user.email_verified_at.unwrap_or_else(now);
    let mut am = user.into_active_model();
    am.email_verified_at = Set(Some(verified_at));
    am.email_verification_token = Set(None);
    am.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// login
// ---------------------------------------------------------------------------------------------

fn issue_session(ctx: &AppContext, user: Model) -> Result<LoginResult, AppError> {
    let jwt = ctx.config.get_jwt_config()?;
    let access_token = user.generate_jwt(&jwt.secret, jwt.expiration)?;
    Ok(LoginResult {
        user,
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
    issue_session(ctx, user)
}

// ---------------------------------------------------------------------------------------------
// reset / change password, logout-all
// ---------------------------------------------------------------------------------------------

/// Set a new password with a reset token (design 7.7.3).
///
/// # Errors
/// `InvalidToken` when the token is unknown, expired, replaced or revoked.
pub async fn reset_password(
    ctx: &AppContext,
    raw_token: &str,
    new_password: &str,
) -> Result<(), AppError> {
    let settings = AppSettings::get(ctx)?;
    let token_hash = tokens::hash(raw_token);
    let ttl = Duration::minutes(settings.auth.password_reset_ttl_minutes);

    let Some(candidate) = Model::find_by_reset_token_hash(&ctx.db, &token_hash).await? else {
        return Err(AppError::InvalidToken);
    };
    if candidate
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
    let current = user.reset_token.as_deref() == Some(token_hash.as_str());
    let fresh = user.reset_sent_at.is_some_and(|sent| sent + ttl >= now());
    if !current || !fresh {
        return Err(AppError::InvalidToken);
    }

    let token_version = user.token_version + 1;
    let generation = user.password_reset_generation + 1;
    let verified_at = user.email_verified_at.unwrap_or_else(now);
    let mut am = user.into_active_model();
    am.password = Set(password_hash);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.failed_login_attempts = Set(0);
    am.locked_until = Set(None);
    am.email_verified_at = Set(Some(verified_at));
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

    let token_version = locked.token_version + 1;
    let generation = locked.password_reset_generation + 1;
    let mut am = locked.into_active_model();
    am.password = Set(password_hash);
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    let updated = am.update(&tx).await?;
    tx.commit().await?;

    issue_session(ctx, updated)
}

/// Revoke every token of the user (`token_version + 1`).
///
/// # Errors
/// Database failures.
pub async fn logout_all(ctx: &AppContext, actor: &Actor) -> Result<(), AppError> {
    ctx.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE users SET token_version = token_version + 1, updated_at = now() WHERE id = $1",
            [actor.id.into()],
        ))
        .await?;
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
    let token_version = user.token_version + 1;
    let generation = user.password_reset_generation + 1;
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
