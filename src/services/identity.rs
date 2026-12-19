//! Registration, login, email verification, password reset and session revocation
//! (design 7.2 to 7.11).
//!
//! Every use-case that sends an email is split in two: `*_in_tx` runs the database part under a
//! row lock and returns the job to enqueue; the public wrapper enqueues after commit and never
//! fails because of the queue (design 5.6, 7.2 step 4).

use std::sync::{
    atomic::{AtomicU64, AtomicUsize, Ordering},
    Arc, OnceLock,
};

use chrono::{Duration, Utc};
use loco_rs::{app::AppContext, hash, model::ModelError};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseTransaction, DbBackend, EntityTrait, ExprTrait, IntoActiveModel, QueryFilter,
    QueryOrder, QuerySelect, Statement,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::{db_sqlstate, AppError},
    mailers::auth::SecurityAlertKind,
    models::{
        _entities::{
            event_participations, events, user_avatars as user_avatars_entity, user_step_up_proofs,
            users,
        },
        account_session_groups::DeletedGroup,
        account_verification_audits::{
            self, AuditWithActor, EventKind, NewAudit, VerificationMethod, VerificationSource,
            REASON_MAX_LENGTH,
        },
        admin_audit_logs::{AuditPayload, Model as AdminAuditLogModel},
        event_participations::ACTIVE_STATUSES,
        events::EventStatus,
        notification_preferences::{Model as NotificationPreference, NotificationType},
        user_avatars::{self, AvatarRetiredReason, AvatarStatus},
        user_oauth_identities, user_passkeys, user_recovery_codes, user_sessions,
        user_totp_credentials::{self, TotpStatus},
        users::{
            profile_violations_error, Model, ProfilePatch, RegisterParams, VerificationPurpose,
        },
    },
    services::{
        account_sessions::{self, AuditContext, AuthStrength, GroupCookieChange, SessionPlacement},
        begin_locking_tx, csrf, email_ownership_policies, participation,
        realtime::{self, ControlSignal, EventAudience, RealtimeModule},
        step_up::{self, StepUpAction},
        tokens,
    },
    settings::AppSettings,
    workers::{
        auth_email::{enqueue_auth_email, AuthEmailArgs, AuthEmailKind},
        security_alert,
    },
};

/// SQLSTATE `unique_violation`.
const UNIQUE_VIOLATION: &str = "23505";

pub struct LoginResult {
    pub user: Model,
    pub avatar: Option<user_avatars::Model>,
    pub raw_session_token: tokens::RawToken,
    pub csrf_token: String,
    pub expires_in: u64,
    /// `user_sessions.id` of the new session (repoints a browser group member, PLAN D1).
    pub session_id: i64,
    /// Group cookie change the response applies (`cookies::session_json_response`).
    pub group_cookie: GroupCookieChange,
}

#[derive(Debug)]
pub enum LoginOutcome {
    Authenticated(Box<LoginResult>),
    MfaRequired {
        mfa_challenge_token: String,
        expires_in: u64,
    },
}

impl std::fmt::Debug for LoginResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginResult")
            .field("user_id", &self.user.id)
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

/// Result of [`verify_account_manual_in_tx`] / [`verify_account_manual`] (API-57).
#[derive(Debug, Clone)]
pub struct ManualVerifyResult {
    pub user: Model,
    pub avatar: Option<user_avatars::Model>,
    pub verification_audit: Option<AuditWithActor>,
    pub changed: bool,
}

pub(crate) fn now() -> chrono::DateTime<chrono::FixedOffset> {
    Utc::now().fixed_offset()
}

pub(crate) async fn db_now<C: ConnectionTrait>(
    conn: &C,
) -> Result<chrono::DateTime<chrono::FixedOffset>, AppError> {
    let row = conn
        .query_one_raw(Statement::from_string(DbBackend::Postgres, "SELECT now()"))
        .await?
        .ok_or_else(|| AppError::Internal("SELECT now() returned no row".to_string()))?;
    Ok(row.try_get::<chrono::DateTime<chrono::FixedOffset>>("", "now")?)
}

pub(crate) fn checked_next_i32(value: i32, field: &str) -> Result<i32, AppError> {
    value.checked_add(1).ok_or_else(|| {
        tracing::error!(field, "integer counter overflow reached i32::MAX");
        AppError::ServiceUnavailable("counter capacity reached".to_string())
    })
}

pub(crate) fn ensure_active_status(status: AccountStatus) -> Result<(), AppError> {
    match status {
        AccountStatus::Active => Ok(()),
        AccountStatus::Suspended => Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => Err(AppError::AccountDeactivated),
    }
}

fn normalize_audit_reason(reason: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(raw) = reason else {
        return Ok(None);
    };
    if raw.contains('\0') {
        return Err(AppError::validation(
            "reason",
            "invalid_reason",
            "The reason must not contain control characters.",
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
            "The reason must not exceed 1,000 characters.",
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

static ARGON2_SATURATED_TOTAL: AtomicU64 = AtomicU64::new(0);

/// Take one permit, or fail with `503` when none frees up within `wait`.
async fn acquire_permit(
    sem: &Arc<Semaphore>,
    wait: std::time::Duration,
) -> Result<OwnedSemaphorePermit, AppError> {
    match tokio::time::timeout(wait, Arc::clone(sem).acquire_owned()).await {
        Ok(Ok(permit)) => Ok(permit),
        Ok(Err(_)) => Err(AppError::Internal("argon2 semaphore closed".to_string())),
        Err(_) => {
            ARGON2_SATURATED_TOTAL.fetch_add(1, Ordering::Relaxed);
            Err(AppError::ServiceUnavailable(
                "argon2 concurrency limit reached".to_string(),
            ))
        }
    }
}

static HASH_CALLS: AtomicUsize = AtomicUsize::new(0);
static VERIFY_CALLS: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2MetricsSnapshot {
    pub capacity: usize,
    pub available_permits: usize,
    pub in_flight: usize,
    pub hash_total: usize,
    pub verify_total: usize,
    pub saturated_total: u64,
}

/// Non-blocking snapshot of Argon2 concurrency permits and cumulative calls/saturations (`/_metrics`).
#[must_use]
pub fn argon2_metrics_snapshot() -> Argon2MetricsSnapshot {
    let sem = argon2_semaphore();
    let cores = std::thread::available_parallelism().map_or(2, std::num::NonZeroUsize::get);
    let capacity = (cores * 2).max(2);
    let available = sem.available_permits().min(capacity);
    Argon2MetricsSnapshot {
        capacity,
        available_permits: available,
        in_flight: capacity.saturating_sub(available),
        hash_total: HASH_CALLS.load(Ordering::Relaxed),
        verify_total: VERIFY_CALLS.load(Ordering::Relaxed),
        saturated_total: ARGON2_SATURATED_TOTAL.load(Ordering::Relaxed),
    }
}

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

pub(crate) async fn hash_blocking(password: String) -> Result<String, AppError> {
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

pub(crate) async fn verify_blocking(password: String, hashed: String) -> Result<bool, AppError> {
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

/// Verify an already-authenticated user's local password outside any transaction (`SEC-02`),
/// short-circuiting on `locked_until > now()` and returning `PasswordNotSet` on passwordless accounts.
pub(crate) async fn verify_unlocked_actor_password(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    current_password: &str,
) -> Result<Model, AppError> {
    let settings = AppSettings::get(ctx)?;
    let Some(user) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
        return Err(AppError::Unauthorized);
    };
    if user.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(user.account_status()?)?;
    if user.locked_until.is_some_and(|until| until > now()) {
        return Err(AppError::InvalidCredentials);
    }
    let Some(ref pw_hash) = user.password else {
        return Err(AppError::PasswordNotSet);
    };
    if !verify_blocking(current_password.to_string(), pw_hash.clone()).await? {
        record_failed_login(
            ctx,
            user.id,
            settings.auth.login_max_failed_attempts,
            settings.auth.login_lockout_minutes,
        )
        .await?;
        return Err(AppError::InvalidCredentials);
    }
    Ok(user)
}

/// Verify an optional `current_password` outside any DB transaction before entering a
/// step-up-protected transaction.
///
/// # Errors
/// `Unauthorized`, `AccountSuspended`/`AccountDeactivated`, `PasswordNotSet`, `InvalidCredentials`.
pub async fn preverify_password_for_step_up(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    current_password: Option<&str>,
) -> Result<Option<Model>, AppError> {
    let Some(pw) = current_password.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    verify_unlocked_actor_password(ctx, actor, actor_tv, pw)
        .await
        .map(Some)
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
    let settings = AppSettings::get(ctx)?;
    let password_hash = hash_blocking(p.password.clone()).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = db_now(&tx).await?;
    if let Some(existing) = Model::find_by_email_for_update(&tx, &p.email).await? {
        // SEC-18: Reclaim stale unverified active account after the unclaimed verification TTL
        // elapses so an email squatter cannot permanently DoS the real address holder.
        let stale_after = Duration::minutes(settings.auth.unverified_reclaim_after_minutes);
        let ref_ts = existing
            .email_verification_requested_at
            .unwrap_or(existing.created_at);
        let can_reclaim = existing.email_verified_at.is_none()
            && existing.account_status()? == AccountStatus::Active
            && existing.locked_until.is_none()
            && ref_ts + stale_after <= tx_now;
        if !can_reclaim {
            return Ok(None);
        }

        let next_tv = checked_next_i32(existing.token_version, "token_version")?;
        let next_gen = checked_next_i32(
            existing.email_verification_generation,
            "email_verification_generation",
        )?;
        let user_id = existing.id;
        let mut am = existing.into_active_model();
        am.pid = Set(Uuid::new_v4());
        am.password = Set(Some(password_hash));
        am.name = Set(p.name.clone());
        am.token_version = Set(next_tv);
        am.email_verification_token = Set(None);
        am.email_verification_sent_at = Set(None);
        am.email_verification_generation = Set(next_gen);
        am.email_verification_purpose = Set(Some(
            VerificationPurpose::AccountVerification
                .as_str()
                .to_string(),
        ));
        am.email_verification_requested_at = Set(Some(tx_now));
        am.updated_at = Set(tx_now);
        am.update(&tx).await?;

        NotificationPreference::upsert(
            &tx,
            user_id,
            NotificationType::EventPublished,
            p.subscribe_event_announcements,
        )
        .await?;
        tx.commit().await?;

        return Ok(Some(AuthEmailArgs {
            user_id,
            kind: AuthEmailKind::Verification,
            generation: next_gen,
        }));
    }

    let insert = users::ActiveModel {
        email: Set(p.email.clone()),
        password: Set(Some(password_hash)),
        name: Set(p.name.clone()),
        role: Set("user".to_string()),
        status: Set("active".to_string()),
        email_verification_generation: Set(1),
        email_verification_purpose: Set(Some(
            VerificationPurpose::AccountVerification
                .as_str()
                .to_string(),
        )),
        email_verification_requested_at: Set(Some(tx_now)),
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
    if user.account_status()? != AccountStatus::Active
        || user.email_verified_at.is_some()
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
    // v1.6 (design 7.15): reset emails require an active, account-verified user with a local password,
    // and proven mailbox ownership when `require_email_ownership_for_password_reset` is enabled.
    if user.account_status()? != AccountStatus::Active
        || user.email_verified_at.is_none()
        || user.password.is_none()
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
    let active = user.account_status()? == AccountStatus::Active;
    let unverified = user.email_verified_at.is_none();
    let purpose_matches = user.email_verification_purpose.as_deref()
        == Some(VerificationPurpose::AccountVerification.as_str());
    let current = user.email_verification_token.as_deref() == Some(token_hash.as_str());
    let fresh = user
        .email_verification_sent_at
        .is_some_and(|sent| sent + ttl >= now());
    if !active || !unverified || !purpose_matches || !current || !fresh {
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

pub struct RenewSessionResult {
    pub user: Model,
    pub avatar: Option<user_avatars::Model>,
    pub csrf_token: String,
    pub expires_in: u64,
    pub expires_at: chrono::DateTime<chrono::FixedOffset>,
    pub max_expires_at: chrono::DateTime<chrono::FixedOffset>,
    pub can_renew: bool,
}

/// Derive a concise, safe device label from the request `User-Agent` header.
#[must_use]
pub fn parse_device_label(user_agent: Option<&str>) -> Option<String> {
    let raw = user_agent?.trim();
    if raw.is_empty() {
        return None;
    }
    let ua = raw.to_ascii_lowercase();
    let browser = if ua.contains("edg/") {
        "Edge"
    } else if ua.contains("firefox/") {
        "Firefox"
    } else if ua.contains("chrome/") || ua.contains("crios/") {
        "Chrome"
    } else if ua.contains("safari/") {
        "Safari"
    } else if ua.contains("curl/") {
        "curl"
    } else {
        "Browser"
    };
    let os = if ua.contains("windows") {
        "Windows"
    } else if ua.contains("iphone") || ua.contains("ipad") || ua.contains("ios") {
        "iOS"
    } else if ua.contains("android") {
        "Android"
    } else if ua.contains("mac os") || ua.contains("macintosh") {
        "macOS"
    } else if ua.contains("linux") {
        "Linux"
    } else {
        "Web"
    };
    Some(format!("{browser} on {os}"))
}

pub(crate) async fn issue_session_in_conn<C: ConnectionTrait>(
    conn: &C,
    ctx: &AppContext,
    user: Model,
) -> Result<LoginResult, AppError> {
    issue_session_in_conn_with_meta(conn, ctx, user, user_sessions::AUTH_METHOD_PASSWORD, None)
        .await
}

/// Build a hydrated [`crate::views::users::UserView`] for an authenticated account (shared by
/// `GET /api/v1/me` and `GET /api/v1/auth/bootstrap`).
///
/// # Errors
/// Propagates database read errors without masking them as unauthenticated.
pub async fn build_authenticated_user_view<C: ConnectionTrait>(
    db: &C,
    user: &Model,
    email_verification_ttl_hours: i64,
) -> Result<crate::views::users::UserView, AppError> {
    let avatar = user_avatars::Model::find_active_for_user(db, user.id).await?;
    let mut view = crate::views::users::UserView::with_avatar_and_ttl(
        user,
        avatar.as_ref(),
        email_verification_ttl_hours,
    );
    if user.mfa_enabled_at.is_some() {
        let remaining = user_recovery_codes::Model::count_available_for_user(db, user.id).await?;
        view = view.with_mfa_recovery_codes_remaining(remaining);
    }
    Ok(view)
}

pub(crate) async fn issue_session_in_conn_with_meta<C: ConnectionTrait>(
    conn: &C,
    ctx: &AppContext,
    user: Model,
    auth_method: &str,
    device_label: Option<&str>,
) -> Result<LoginResult, AppError> {
    issue_session_in_conn_with_meta_and_attempt(conn, ctx, user, auth_method, device_label, None)
        .await
}

pub(crate) async fn issue_session_in_conn_with_meta_and_attempt<C: ConnectionTrait>(
    conn: &C,
    ctx: &AppContext,
    user: Model,
    auth_method: &str,
    device_label: Option<&str>,
    login_attempt_hash: Option<&str>,
) -> Result<LoginResult, AppError> {
    issue_session_with_pid_in_conn(
        conn,
        ctx,
        user,
        auth_method,
        device_label,
        login_attempt_hash,
    )
    .await
    .map(|(result, _)| result)
}

/// [`issue_session_in_conn_with_meta_and_attempt`] that also returns the new session's pid (for
/// the account audit row).
pub(crate) async fn issue_session_with_pid_in_conn<C: ConnectionTrait>(
    conn: &C,
    ctx: &AppContext,
    user: Model,
    auth_method: &str,
    device_label: Option<&str>,
    login_attempt_hash: Option<&str>,
) -> Result<(LoginResult, Uuid), AppError> {
    let settings = AppSettings::get(ctx)?;
    let ttl = settings.auth_session.ttl_seconds;
    let max_lifetime = settings.auth_session.max_lifetime_seconds;
    let created = user_sessions::create_with_meta_and_attempt(
        conn,
        user.id,
        ttl,
        max_lifetime,
        auth_method,
        device_label,
        login_attempt_hash,
    )
    .await?;
    let csrf_token = csrf::issue_session_token(
        settings.auth_session.csrf_secret.expose(),
        created.session.pid,
    );
    let avatar = user_avatars::Model::find_active_for_user(conn, user.id).await?;
    Ok((
        LoginResult {
            user,
            avatar,
            raw_session_token: created.raw_token,
            csrf_token,
            expires_in: ttl,
            session_id: created.session.id,
            group_cookie: GroupCookieChange::None,
        },
        created.session.pid,
    ))
}

/// Sliding-extend the current active session up to `max_expires_at` (`Finding 35`).
///
/// # Errors
/// `Unauthorized`, `AccountSuspended`/`AccountDeactivated`, or `SessionCannotRenew`.
pub async fn renew_current_session(
    ctx: &AppContext,
    session_id: i64,
    user_id: i64,
) -> Result<RenewSessionResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    let (session, expires_in) =
        user_sessions::renew_session(&ctx.db, session_id, settings.auth_session.ttl_seconds)
            .await?;
    let user = users::Entity::find_by_id(user_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    ensure_active_status(user.account_status()?)?;
    let avatar = user_avatars::Model::find_active_for_user(&ctx.db, user.id).await?;
    let csrf_token =
        csrf::issue_session_token(settings.auth_session.csrf_secret.expose(), session.pid);
    let can_renew = session.expires_at < session.max_expires_at;
    Ok(RenewSessionResult {
        user,
        avatar,
        csrf_token,
        expires_in,
        expires_at: session.expires_at,
        max_expires_at: session.max_expires_at,
        can_renew,
    })
}

/// One atomic statement: increments the counter and, on reaching the limit, locks the account
/// and resets the counter. Concurrent wrong passwords cannot lose updates.
pub(crate) async fn record_failed_login(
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

/// Authenticate and create a backend-managed HttpOnly session, rotating out `replaced_session_hash`
/// if one was supplied on the request to prevent session fixation.
///
/// # Errors
/// `InvalidCredentials` (unknown email, wrong password, temporarily locked),
/// `EmailNotVerified`, `AccountSuspended`, `AccountDeactivated`.
pub async fn login(
    ctx: &AppContext,
    email: &str,
    password: &str,
    replaced_session_hash: Option<&str>,
) -> Result<LoginOutcome, AppError> {
    login_with_device(ctx, email, password, replaced_session_hash, None).await
}

/// Authenticate and create a backend-managed HttpOnly session recording `device_label` and
/// rotating out `replaced_session_hash`.
///
/// # Errors
/// `InvalidCredentials`, `EmailNotVerified`, `AccountSuspended`, `AccountDeactivated`.
pub async fn login_with_device(
    ctx: &AppContext,
    email: &str,
    password: &str,
    replaced_session_hash: Option<&str>,
    device_label: Option<&str>,
) -> Result<LoginOutcome, AppError> {
    login_with_device_and_attempt(
        ctx,
        email,
        password,
        &SessionPlacement::legacy(replaced_session_hash),
        device_label,
        None,
    )
    .await
}

/// Password sign-in placed by `placement` (ADR-multi-account 3.5.1): the session joins, adopts
/// or replaces according to the browser's group, or replaces the presented session as today.
/// In add mode with a valid context, credential failures write `account_add_denied` on the same
/// code path after the real or dummy Argon2 verification, so the work stays constant.
///
/// # Errors
/// `InvalidCredentials`, `EmailNotVerified`, `AccountSuspended`, `AccountDeactivated`, and the
/// placement errors of `account_sessions::place_new_session_in_tx`.
pub async fn login_with_device_and_attempt(
    ctx: &AppContext,
    email: &str,
    password: &str,
    placement: &SessionPlacement,
    device_label: Option<&str>,
    login_attempt_hash: Option<&str>,
) -> Result<LoginOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;

    let user = match Model::find_by_email(&ctx.db, email).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => {
            dummy_verify(password.to_string()).await?;
            account_sessions::deny_placement(ctx, placement, "invalid_credentials", None).await;
            return Err(AppError::InvalidCredentials);
        }
        Err(e) => return Err(e.into()),
    };

    if user.locked_until.is_some_and(|until| until > now()) {
        dummy_verify(password.to_string()).await?;
        account_sessions::deny_placement(ctx, placement, "invalid_credentials", None).await;
        return Err(AppError::InvalidCredentials);
    }

    let Some(ref pw_hash) = user.password else {
        dummy_verify(password.to_string()).await?;
        account_sessions::deny_placement(ctx, placement, "invalid_credentials", None).await;
        return Err(AppError::InvalidCredentials);
    };

    if !verify_blocking(password.to_string(), pw_hash.clone()).await? {
        record_failed_login(
            ctx,
            user.id,
            settings.auth.login_max_failed_attempts,
            settings.auth.login_lockout_minutes,
        )
        .await?;
        account_sessions::deny_placement(ctx, placement, "invalid_credentials", None).await;
        return Err(AppError::InvalidCredentials);
    }

    if user.email_verified_at.is_none() {
        account_sessions::deny_placement(ctx, placement, "email_not_verified", Some(user.id)).await;
        return Err(AppError::EmailNotVerified);
    }
    ensure_active_status(user.account_status()?)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = Model::find_by_id_for_update(&tx, user.id).await? else {
        return Err(AppError::InvalidCredentials);
    };
    let tx_now = db_now(&tx).await?;
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        drop(tx);
        account_sessions::deny_placement(ctx, placement, "invalid_credentials", None).await;
        return Err(AppError::InvalidCredentials);
    }
    if locked.email_verified_at.is_none() {
        drop(tx);
        account_sessions::deny_placement(ctx, placement, "email_not_verified", Some(user.id)).await;
        return Err(AppError::EmailNotVerified);
    }
    ensure_active_status(locked.account_status()?)?;

    let cred = user_totp_credentials::Model::find_for_user_for_share(&tx, locked.id).await?;
    let mfa_active = locked.mfa_enabled_at.is_some()
        && cred
            .as_ref()
            .and_then(user_totp_credentials::Model::parsed_status)
            == Some(TotpStatus::Active);

    if mfa_active {
        let (raw, hash) = tokens::generate();
        let ttl_seconds = settings.auth.mfa_challenge_ttl_seconds;
        let mut am = locked.into_active_model();
        am.mfa_challenge_token_hash = Set(Some(hash));
        am.mfa_challenge_expires_at = Set(Some(tx_now + Duration::seconds(ttl_seconds)));
        am.updated_at = Set(tx_now);
        am.update(&tx).await?;
        tx.commit().await?;
        return Ok(LoginOutcome::MfaRequired {
            mfa_challenge_token: raw.expose().to_string(),
            expires_in: u64::try_from(ttl_seconds).unwrap_or(300),
        });
    }

    let mut am = locked.into_active_model();
    am.failed_login_attempts = Set(0);
    am.locked_until = Set(None);
    am.last_login_at = Set(Some(tx_now));
    Model::clear_mfa_challenge(&mut am);
    let user = am.update(&tx).await?;
    let user_id = user.id;
    let placed = match account_sessions::place_new_session_in_tx(
        &tx,
        ctx,
        placement,
        user,
        user_sessions::AUTH_METHOD_PASSWORD,
        AuthStrength::Password,
        device_label,
        login_attempt_hash,
    )
    .await
    {
        Ok(placed) => placed,
        Err(err) => {
            drop(tx);
            account_sessions::record_placement_failure(ctx, placement, &err, user_id).await;
            return Err(err);
        }
    };
    tx.commit().await?;
    Ok(LoginOutcome::Authenticated(Box::new(placed.finish(ctx))))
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
        || candidate.password.is_none()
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
    let has_password = user.password.is_some();
    let ownership = !policy.require_email_ownership_for_password_reset
        || user.email_ownership_verified_at.is_some();
    let current = user.reset_token.as_deref() == Some(token_hash.as_str());
    let fresh = user.reset_sent_at.is_some_and(|sent| sent + ttl >= now());
    if !active || !verified || !has_password || !ownership || !current || !fresh {
        return Err(AppError::InvalidToken);
    }

    let user_id = user.id;
    let token_version = checked_next_i32(user.token_version, "token_version")?;
    let generation = checked_next_i32(user.password_reset_generation, "password_reset_generation")?;
    let email_change_generation =
        checked_next_i32(user.email_change_generation, "email_change_generation")?;
    let mut am = user.into_active_model();
    am.password = Set(Some(password_hash));
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.failed_login_attempts = Set(0);
    am.locked_until = Set(None);
    Model::clear_email_change_challenge(&mut am, email_change_generation);
    Model::clear_mfa_challenge(&mut am);
    am.update(&tx).await?;
    user_sessions::revoke_all_for_user(&tx, user_id, user_sessions::REASON_PASSWORD_RESET).await?;
    tx.commit().await?;
    realtime::publish_control(ctx, ControlSignal::InvalidateUser(user_id));
    Ok(())
}

/// Change the password of the signed-in user and return a fresh session (design 7.11).
/// `session_id` is the calling session: it is locked with its browser group membership before any
/// session of the user is revoked, and its member row moves to the fresh session (INV-14).
///
/// # Errors
/// `InvalidCredentials` for a wrong current password; a `same_as_current` validation error when
/// the new password equals the current one; `Unauthorized` when the calling session ended.
pub async fn change_password(
    ctx: &AppContext,
    actor: &Actor,
    session_id: i64,
    current: &str,
    new: &str,
) -> Result<LoginResult, AppError> {
    let Some(user) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
        return Err(AppError::Unauthorized);
    };
    ensure_active_status(user.account_status()?)?;

    // A wrong current password counts as a failed login (SEC-02): same atomic counter and lock
    // as `login`, taken outside any row lock. A locked account answers without running Argon2.
    if user.locked_until.is_some_and(|until| until > now()) {
        return Err(AppError::InvalidCredentials);
    }
    let Some(ref current_hash) = user.password else {
        return Err(AppError::PasswordNotSet);
    };
    if !verify_blocking(current.to_string(), current_hash.clone()).await? {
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
    if verify_blocking(new.to_string(), current_hash.clone()).await? {
        return Err(AppError::validation(
            "new_password",
            "same_as_current",
            "The new password must differ from the current password.",
        ));
    }
    let password_hash = hash_blocking(new.to_string()).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    let calling = account_sessions::lock_calling_session_in_tx(&tx, session_id).await?;
    if locked.password != user.password {
        // The password changed while we were hashing: the "current" value we verified is stale.
        return Err(AppError::InvalidCredentials);
    }

    let token_version = checked_next_i32(locked.token_version, "token_version")?;
    let generation = checked_next_i32(
        locked.password_reset_generation,
        "password_reset_generation",
    )?;
    let email_change_generation =
        checked_next_i32(locked.email_change_generation, "email_change_generation")?;
    let mut am = locked.into_active_model();
    am.password = Set(Some(password_hash));
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    Model::clear_email_change_challenge(&mut am, email_change_generation);
    Model::clear_mfa_challenge(&mut am);
    let updated = am.update(&tx).await?;
    user_sessions::revoke_all_for_user(&tx, updated.id, user_sessions::REASON_PASSWORD_CHANGED)
        .await?;
    let result = issue_session_in_conn(&tx, ctx, updated).await?;
    account_sessions::repoint_member_in_tx(&tx, &calling, result.session_id).await?;
    tx.commit().await?;

    Ok(result)
}

/// Set an initial local password for a passwordless user (`POST /api/v1/me/password/set`),
/// authorized by unified step-up (`Passkey` or fresh `GoogleOauth`).
///
/// # Errors
/// `Unauthorized`, `AccountSuspended`/`AccountDeactivated`, `PasswordAlreadySet`,
/// `StepUpRequired`/`StepUpInvalid`, or DB/hashing failures.
#[allow(clippy::too_many_arguments)]
pub async fn set_initial_password(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    current_session_auth_method: &str,
    device_label: Option<&str>,
    new_password: &str,
    step_up_token: Option<&str>,
) -> Result<LoginResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    let Some(preflight) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
        return Err(AppError::Unauthorized);
    };
    if preflight.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(preflight.account_status()?)?;
    if preflight.locked_until.is_some_and(|until| until > now()) {
        return Err(AppError::InvalidCredentials);
    }
    if preflight.password.is_some() {
        return Err(AppError::PasswordAlreadySet);
    }

    // Hash outside the locking transaction.
    let password_hash = hash_blocking(new_password.to_string()).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    let calling = account_sessions::lock_calling_session_in_tx(&tx, session_id).await?;
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    let tx_now = db_now(&tx).await?;
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }
    if locked.password.is_some() {
        return Err(AppError::PasswordAlreadySet);
    }

    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        StepUpAction::PasswordSet,
        Some("password"),
        step_up_token,
        None,
    )
    .await?;

    let token_version = checked_next_i32(locked.token_version, "token_version")?;
    let generation = checked_next_i32(
        locked.password_reset_generation,
        "password_reset_generation",
    )?;
    let email_change_generation =
        checked_next_i32(locked.email_change_generation, "email_change_generation")?;
    let mut am = locked.into_active_model();
    am.password = Set(Some(password_hash));
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    am.updated_at = Set(tx_now);
    Model::clear_email_change_challenge(&mut am, email_change_generation);
    Model::clear_mfa_challenge(&mut am);
    let updated = am.update(&tx).await?;
    user_sessions::revoke_all_for_user(&tx, updated.id, user_sessions::REASON_PASSWORD_SET).await?;
    let preserved_method = match current_session_auth_method {
        user_sessions::AUTH_METHOD_GOOGLE_OAUTH
        | user_sessions::AUTH_METHOD_GOOGLE_OAUTH_MFA
        | user_sessions::AUTH_METHOD_PASSKEY
        | user_sessions::AUTH_METHOD_PASSWORD
        | user_sessions::AUTH_METHOD_PASSWORD_MFA => current_session_auth_method,
        _ => user_sessions::AUTH_METHOD_PASSWORD,
    };
    let result =
        issue_session_in_conn_with_meta(&tx, ctx, updated, preserved_method, device_label).await?;
    account_sessions::repoint_member_in_tx(&tx, &calling, result.session_id).await?;
    tx.commit().await?;

    let _ =
        security_alert::enqueue_security_alert(ctx, actor.id, SecurityAlertKind::PasswordSet).await;

    Ok(result)
}

/// Remove the local password (`DELETE /api/v1/me/password`), atomically preserving at least
/// one other usable sign-in method (active passkey or active linked Google account).
///
/// # Errors
/// `Unauthorized`, `AccountSuspended`/`AccountDeactivated`, `PasswordNotSet`,
/// `LastCredentialProtected`, `StepUpRequired`/`StepUpInvalid`, or DB errors.
pub async fn remove_local_password(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    current_session_auth_method: &str,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
) -> Result<LoginResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    let calling = account_sessions::lock_calling_session_in_tx(&tx, session_id).await?;
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    let tx_now = db_now(&tx).await?;
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }
    if locked.password.is_none() {
        return Err(AppError::PasswordNotSet);
    }

    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        StepUpAction::PasswordRemove,
        Some("password"),
        step_up_token,
        preverified.as_ref(),
    )
    .await?;

    let active_passkeys = user_passkeys::Model::count_active_for_user(&tx, locked.id).await?;
    let has_active_google = user_oauth_identities::Model::find_active_for_user_provider(
        &tx,
        locked.id,
        user_oauth_identities::PROVIDER_GOOGLE,
    )
    .await?
    .is_some();
    if active_passkeys == 0 && !has_active_google {
        return Err(AppError::LastCredentialProtected);
    }

    let replacement_auth_method = if current_session_auth_method
        == user_sessions::AUTH_METHOD_GOOGLE_OAUTH
        || current_session_auth_method == user_sessions::AUTH_METHOD_GOOGLE_OAUTH_MFA
        || current_session_auth_method == user_sessions::AUTH_METHOD_PASSKEY
    {
        current_session_auth_method
    } else if active_passkeys > 0 {
        user_sessions::AUTH_METHOD_PASSKEY
    } else {
        user_sessions::AUTH_METHOD_GOOGLE_OAUTH
    };

    let token_version = checked_next_i32(locked.token_version, "token_version")?;
    let generation = checked_next_i32(
        locked.password_reset_generation,
        "password_reset_generation",
    )?;
    let email_change_generation =
        checked_next_i32(locked.email_change_generation, "email_change_generation")?;
    let mut am = locked.into_active_model();
    am.password = Set(None);
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    am.reset_requested_at = Set(None);
    am.updated_at = Set(tx_now);
    Model::clear_email_change_challenge(&mut am, email_change_generation);
    Model::clear_mfa_challenge(&mut am);
    let updated = am.update(&tx).await?;
    user_sessions::revoke_all_for_user(&tx, updated.id, user_sessions::REASON_PASSWORD_REMOVED)
        .await?;
    let result =
        issue_session_in_conn_with_meta(&tx, ctx, updated, replacement_auth_method, None).await?;
    account_sessions::repoint_member_in_tx(&tx, &calling, result.session_id).await?;
    tx.commit().await?;

    let _ =
        security_alert::enqueue_security_alert(ctx, actor.id, SecurityAlertKind::PasswordRemoved)
            .await;

    Ok(result)
}

/// Revoke every session and token of the user (`token_version + 1` and `user_sessions`) and
/// clear any pending email-change challenge. `session_id` is the calling session (A9): it is
/// locked with its browser group membership first (INV-14), and that member row is deleted.
///
/// # Errors
/// `Unauthorized` when missing or when the calling session is no longer valid;
/// `ServiceUnavailable` on `i32::MAX` overflow; database failures.
pub async fn logout_all(ctx: &AppContext, actor: &Actor, session_id: i64) -> Result<(), AppError> {
    logout_all_in_browser(ctx, actor, session_id, None, &AuditContext::default())
        .await
        .map(|_| ())
}

/// [`logout_all`] for a request: the calling session's member row is deleted, and its group too
/// when that was the last member; the group is a verified deletion (cookie cleared) only when
/// `presented_group_hash` matches it.
pub(crate) async fn logout_all_in_browser(
    ctx: &AppContext,
    actor: &Actor,
    session_id: i64,
    presented_group_hash: Option<&str>,
    audit: &AuditContext,
) -> Result<Option<DeletedGroup>, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(user) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    let locked = account_sessions::lock_calling_session_in_tx(&tx, session_id).await?;
    if locked.session.user_id != actor.id {
        return Err(AppError::Unauthorized);
    }
    let next_tv = checked_next_i32(user.token_version, "token_version")?;
    let next_ec_gen = checked_next_i32(user.email_change_generation, "email_change_generation")?;
    let mut am = user.into_active_model();
    am.token_version = Set(next_tv);
    Model::clear_email_change_challenge(&mut am, next_ec_gen);
    Model::clear_mfa_challenge(&mut am);
    am.update(&tx).await?;
    let revoked =
        user_sessions::revoke_all_for_user(&tx, actor.id, user_sessions::REASON_LOGOUT_ALL).await?;
    let deleted =
        account_sessions::delete_locked_member_in_tx(&tx, &locked, presented_group_hash).await?;
    account_sessions::audit_logout_all_devices_in_tx(&tx, audit, &locked, revoked).await?;
    tx.commit().await?;
    realtime::publish_control(ctx, ControlSignal::InvalidateUser(actor.id));
    account_sessions::note_logout_all_devices(
        locked.membership.as_ref().map(|(group, _)| group.pid),
        actor.pid,
    );
    Ok(deleted)
}

// ---------------------------------------------------------------------------------------------
// profile, admin grant, suspension
// ---------------------------------------------------------------------------------------------

/// Update the display name. `None` leaves the profile unchanged.
///
/// # Errors
/// `Unauthorized` when the user vanished; database failures.
/// Patchable speaker profile fields on `PATCH /api/v1/me` (`API-09`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SpeakerProfilePatch {
    pub headline: Option<Option<String>>,
    pub default_speaker_bio: Option<Option<String>>,
    pub github_url: Option<Option<String>>,
    pub website_url: Option<Option<String>>,
}

impl SpeakerProfilePatch {
    #[must_use]
    pub const fn is_noop(&self) -> bool {
        self.headline.is_none()
            && self.default_speaker_bio.is_none()
            && self.github_url.is_none()
            && self.website_url.is_none()
    }
}

fn canonicalize_optional_https_url(url: Option<String>) -> Option<String> {
    url.map(|raw| {
        if raw.len() >= 8 && raw[..8].eq_ignore_ascii_case("https://") {
            format!("https://{}", &raw[8..])
        } else {
            raw
        }
    })
}

pub async fn update_profile(
    ctx: &AppContext,
    actor: &Actor,
    name: Option<String>,
    profile: &ProfilePatch,
    speaker: &SpeakerProfilePatch,
    technical_interests: Option<Vec<String>>,
    personalization_enabled: Option<bool>,
) -> Result<Model, AppError> {
    let normalized_interests = technical_interests
        .map(|tags| {
            crate::models::tags::normalize_tag_list_for_field(
                tags,
                crate::models::tags::MAX_PROFILE_TECHNICAL_INTERESTS,
                "technical_interests",
            )
        })
        .transpose()?;

    if name.is_none()
        && profile.is_empty()
        && speaker.is_noop()
        && normalized_interests.is_none()
        && personalization_enabled.is_none()
    {
        let Some(user) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
            return Err(AppError::Unauthorized);
        };
        ensure_active_status(user.account_status()?)?;
        return Ok(user);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(user) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    ensure_active_status(user.account_status()?)?;

    let violations = profile.violations(&user);
    if !violations.is_empty() {
        return Err(profile_violations_error(&violations));
    }

    let mut am = user.into_active_model();
    if let Some(name) = name {
        am.name = Set(name);
    }
    profile.apply(&mut am)?;
    if let Some(headline) = speaker.headline.clone() {
        am.headline = Set(headline);
    }
    if let Some(default_speaker_bio) = speaker.default_speaker_bio.clone() {
        am.default_speaker_bio = Set(default_speaker_bio);
    }
    if let Some(github_url) = speaker.github_url.clone() {
        am.github_url = Set(canonicalize_optional_https_url(github_url));
    }
    if let Some(website_url) = speaker.website_url.clone() {
        am.website_url = Set(canonicalize_optional_https_url(website_url));
    }
    if let Some(tags) = normalized_interests {
        am.technical_interests = Set(tags);
    }
    if let Some(enabled) = personalization_enabled {
        am.personalization_enabled = Set(enabled);
    }

    let updated = am.update(&tx).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "me:profile",
        EventAudience::User(updated.id),
    );
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        format!("member:{}", updated.pid),
        EventAudience::Public,
    );
    Ok(updated)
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
    let email_change_generation =
        checked_next_i32(user.email_change_generation, "email_change_generation")?;
    let mut am = user.into_active_model();
    am.status = Set(AccountStatus::Suspended.as_str().to_string());
    am.status_reason = Set(Some(reason.to_string()));
    am.status_changed_at = Set(Some(now()));
    am.status_changed_by = Set(changed_by);
    am.token_version = Set(token_version);
    am.password_reset_generation = Set(generation);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    Model::clear_email_change_challenge(&mut am, email_change_generation);
    Model::clear_mfa_challenge(&mut am);
    let updated = am.update(tx).await?;
    user_sessions::revoke_all_for_user(tx, updated.id, user_sessions::REASON_ACCOUNT_SUSPENDED)
        .await?;
    Ok(updated)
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
    ensure_active_status(actor_row.account_status()?)?;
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
    if target.account_status()? == AccountStatus::Deactivated {
        return Err(AppError::InvalidStateTransition {
            from: AccountStatus::Deactivated.as_str().to_string(),
            to: "verified".to_string(),
        });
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

    AdminAuditLogModel::record_in_tx(
        tx,
        fresh_actor.id,
        target_pid,
        AuditPayload::UserVerifiedByAdmin {
            verification_audit_id: audit.pid,
            reason: normalized_reason,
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
    session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
) -> Result<(), AppError> {
    let args = request_email_ownership_in_tx(
        ctx,
        actor,
        actor_tv,
        session_id,
        current_password,
        step_up_token,
    )
    .await?;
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
    session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
) -> Result<Option<AuthEmailArgs>, AppError> {
    let settings = AppSettings::get(ctx)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    if locked.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    let tx_now = db_now(&tx).await?;
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }
    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        StepUpAction::EmailOwnershipRequest,
        None,
        step_up_token,
        preverified.as_ref(),
    )
    .await?;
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
    ensure_active_status(user.account_status()?)?;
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

// ---------------------------------------------------------------------------------------------
// verified email change (API-92..94) and self-service account deactivation (API-95)
// ---------------------------------------------------------------------------------------------

pub async fn request_email_change(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
    new_email: &str,
) -> Result<(Model, Option<user_avatars::Model>), AppError> {
    let settings = AppSettings::get(ctx)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = db_now(&tx).await?;
    let Some(locked) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    if locked.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }
    if new_email == locked.email {
        return Err(AppError::validation(
            "new_email",
            "same_as_current",
            "The new email address must differ from your current email address.",
        ));
    }

    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        StepUpAction::EmailChangeRequest,
        Some(new_email),
        step_up_token,
        preverified.as_ref(),
    )
    .await?;

    if let Some(requested_at) = locked.email_change_requested_at {
        let cooldown_until =
            requested_at.to_utc() + Duration::seconds(settings.auth.email_resend_cooldown_seconds);
        let remaining = (cooldown_until - tx_now.to_utc()).num_seconds();
        if remaining > 0 {
            tx.commit().await?;
            return Err(AppError::RateLimited {
                retry_after_seconds: std::cmp::Ord::max(u64::try_from(remaining).unwrap_or(1), 1),
            });
        }
    }

    match Model::find_by_email(&tx, new_email).await {
        Ok(_) => return Err(AppError::EmailAlreadyExists),
        Err(ModelError::EntityNotFound) => {}
        Err(e) => return Err(e.into()),
    }

    let next_gen = checked_next_i32(locked.email_change_generation, "email_change_generation")?;
    let user_id = locked.id;
    let mut am = locked.into_active_model();
    am.pending_email = Set(Some(new_email.to_string()));
    am.email_change_token_hash = Set(None);
    am.email_change_requested_at = Set(Some(tx_now));
    am.email_change_sent_at = Set(None);
    am.email_change_notice_sent_at = Set(None);
    am.email_change_request_tv = Set(Some(actor_tv));
    am.email_change_generation = Set(next_gen);
    let updated = am.update(&tx).await?;
    let avatar = user_avatars::Model::find_active_for_user(&tx, user_id).await?;
    tx.commit().await?;

    enqueue_after_commit(
        ctx,
        Some(AuthEmailArgs {
            user_id,
            kind: AuthEmailKind::EmailChangeConfirm,
            generation: next_gen,
        }),
    )
    .await;
    enqueue_after_commit(
        ctx,
        Some(AuthEmailArgs {
            user_id,
            kind: AuthEmailKind::EmailChangeNotice,
            generation: next_gen,
        }),
    )
    .await;

    Ok((updated, avatar))
}

/// Confirm the authenticated user's pending email change (`POST /api/v1/me/email-change/confirm`, API-93).
///
/// Binds email ownership (`VerificationSource::EmailChange`), rotates `token_version + 1`, clears
/// pending challenge/reset tokens, and issues a fresh JWT session for the confirming client. The
/// calling session's browser group member row moves to the fresh session (INV-14).
pub async fn confirm_email_change(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    raw_token: &str,
) -> Result<LoginResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    let token_hash = tokens::hash(raw_token);
    let ttl = Duration::hours(settings.auth.email_verification_ttl_hours);

    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = db_now(&tx).await?;
    let Some(user) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    let calling = account_sessions::lock_calling_session_in_tx(&tx, session_id).await?;
    if user.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(user.account_status()?)?;
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    let Some(pending_email) = user.pending_email.clone() else {
        return Err(AppError::InvalidToken);
    };
    let tv_bound = user.email_change_request_tv == Some(actor_tv);
    let token_matches = user.email_change_token_hash.as_deref() == Some(token_hash.as_str());
    let fresh = user
        .email_change_sent_at
        .is_some_and(|sent| sent + ttl >= tx_now);
    if !tv_bound || !token_matches || !fresh || pending_email == user.email {
        return Err(AppError::InvalidToken);
    }

    let next_tv = checked_next_i32(user.token_version, "token_version")?;
    let next_ec_gen = checked_next_i32(user.email_change_generation, "email_change_generation")?;
    let next_ver_gen = checked_next_i32(
        user.email_verification_generation,
        "email_verification_generation",
    )?;
    let next_reset_gen =
        checked_next_i32(user.password_reset_generation, "password_reset_generation")?;
    let user_id = user.id;

    let mut am = user.into_active_model();
    am.email = Set(pending_email);
    am.email_verified_at = Set(Some(tx_now));
    am.email_ownership_verified_at = Set(Some(tx_now));
    am.account_verification_method = Set(Some(VerificationMethod::EmailLink.as_str().to_string()));
    am.token_version = Set(next_tv);
    am.email_verification_token = Set(None);
    am.email_verification_sent_at = Set(None);
    am.email_verification_purpose = Set(None);
    am.email_ownership_request_tv = Set(None);
    am.email_verification_generation = Set(next_ver_gen);
    am.reset_token = Set(None);
    am.reset_sent_at = Set(None);
    am.password_reset_generation = Set(next_reset_gen);
    Model::clear_email_change_challenge(&mut am, next_ec_gen);
    Model::clear_mfa_challenge(&mut am);
    let updated = am.update(&tx).await?;

    account_verification_audits::Model::record_in_tx(
        &tx,
        NewAudit {
            target_user_id: user_id,
            event_kind: EventKind::OwnershipEstablished,
            actor_user_id: Some(user_id),
            method: VerificationMethod::EmailLink,
            source: VerificationSource::EmailChange,
            verified_at: tx_now,
            reason: None,
        },
    )
    .await?;

    user_sessions::revoke_all_for_user(&tx, user_id, user_sessions::REASON_EMAIL_CHANGED).await?;
    let result = issue_session_in_conn(&tx, ctx, updated).await?;
    account_sessions::repoint_member_in_tx(&tx, &calling, result.session_id).await?;
    tx.commit().await?;
    Ok(result)
}

/// Cancel any pending email-change request on the caller's account (`DELETE /api/v1/me/email-change`, API-94).
pub async fn cancel_email_change(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
) -> Result<(Model, Option<user_avatars::Model>), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(user) = Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if user.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(user.account_status()?)?;

    let updated = if user.pending_email.is_some()
        || user.email_change_token_hash.is_some()
        || user.email_change_requested_at.is_some()
    {
        let next_ec_gen =
            checked_next_i32(user.email_change_generation, "email_change_generation")?;
        let mut am = user.into_active_model();
        Model::clear_email_change_challenge(&mut am, next_ec_gen);
        am.update(&tx).await?
    } else {
        user
    };

    let avatar = user_avatars::Model::find_active_for_user(&tx, updated.id).await?;
    tx.commit().await?;
    Ok((updated, avatar))
}

async fn withdraw_speaker_participation_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
    part: event_participations::Model,
    tx_now: chrono::DateTime<chrono::FixedOffset>,
) -> Result<(), AppError> {
    let is_approved = part.status == "approved";
    if is_approved {
        let res = events::Entity::update_many()
            .col_expr(
                events::Column::ApprovedSpeakerCount,
                Expr::col(events::Column::ApprovedSpeakerCount).sub(1),
            )
            .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
            .filter(events::Column::Id.eq(event.id))
            .filter(events::Column::ApprovedSpeakerCount.gt(0))
            .exec(tx)
            .await?;
        if res.rows_affected == 0 {
            return Err(AppError::Internal(format!(
                "approved_speaker_count underflow when deactivating speaker on event id {}",
                event.id
            )));
        }
        event.approved_speaker_count -= 1;
    }

    let mut part_am = part.into_active_model();
    part_am.status = Set("withdrawn".to_string());
    part_am.cancelled_at = Set(Some(tx_now));
    part_am.updated_at = Set(tx_now);
    part_am.update(tx).await?;

    Ok(())
}

/// Permanently close the signed-in user's account (`POST /api/v1/me/deactivate`, API-95).
///
/// Strictly follows global lock order: `events FOR UPDATE (id ASC)` -> `event_participations`
/// -> child tables -> leaf `outbox_events` -> `users FOR UPDATE (id ASC)` (`V52`) ->
/// `user_avatars FOR UPDATE (id ASC)` -> `notification_preferences`.
pub async fn deactivate_account(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
    reason: Option<&str>,
) -> Result<(), AppError> {
    let settings = AppSettings::get(ctx)?;
    let normalized_reason = normalize_audit_reason(reason)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let mut candidate_event_ids: Vec<i64> = event_participations::Entity::find()
        .filter(event_participations::Column::UserId.eq(actor.id))
        .filter(event_participations::Column::Status.is_in(ACTIVE_STATUSES.iter().copied()))
        .order_by_asc(event_participations::Column::EventId)
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|p| p.event_id)
        .collect();
    candidate_event_ids.sort_unstable();
    candidate_event_ids.dedup();

    for attempt in 0..2 {
        let tx = begin_locking_tx(&ctx.db).await?;
        let tx_now = db_now(&tx).await?;
        let tx_now_utc = tx_now.to_utc();

        // Step A: Lock candidate events FOR UPDATE in ascending `id` order.
        let locked_events = if candidate_event_ids.is_empty() {
            Vec::new()
        } else {
            events::Entity::find()
                .filter(events::Column::Id.is_in(candidate_event_ids.clone()))
                .order_by_asc(events::Column::Id)
                .lock_exclusive()
                .all(&tx)
                .await?
        };

        // Step B: Cancel/withdraw active participations on upcoming published events (`starts_at > tx_now`).
        for mut ev in locked_events {
            if ev.status != EventStatus::Published.as_str() || ev.starts_at <= tx_now_utc {
                continue;
            }
            let active_parts = event_participations::Entity::find()
                .filter(event_participations::Column::EventId.eq(ev.id))
                .filter(event_participations::Column::UserId.eq(actor.id))
                .filter(event_participations::Column::Status.is_in(ACTIVE_STATUSES.iter().copied()))
                .order_by_asc(event_participations::Column::Id)
                .lock_exclusive()
                .all(&tx)
                .await?;
            for part in active_parts {
                match part.participation_type.as_str() {
                    "attendee" => {
                        participation::deactivate_attendee_participation_in_tx(
                            &tx, &mut ev, part, tx_now_utc,
                        )
                        .await?;
                    }
                    "speaker" => {
                        withdraw_speaker_participation_in_tx(&tx, &mut ev, part, tx_now).await?;
                    }
                    _ => {}
                }
            }
        }

        // Step C: Serialize active Admins + actor in ascending `users.id` order (`V52`).
        let locked_users = Model::lock_active_admins_and_self_for_update(&tx, actor.id).await?;
        let Some(locked_self) = locked_users.iter().find(|u| u.id == actor.id).cloned() else {
            return Err(AppError::Unauthorized);
        };
        if locked_self.token_version != actor_tv {
            return Err(AppError::Unauthorized);
        }
        ensure_active_status(locked_self.account_status()?)?;
        if locked_self.locked_until.is_some_and(|until| until > tx_now) {
            return Err(AppError::InvalidCredentials);
        }
        step_up::authorize_in_tx(
            &tx,
            &settings,
            &locked_self,
            session_id,
            StepUpAction::AccountDeactivate,
            Some("account"),
            step_up_token,
            preverified.as_ref(),
        )
        .await?;

        // Self-race guard: retry once if the user concurrently joined another upcoming event in a
        // separate request before `users` was locked.
        let uncaptured_event_ids: Vec<i64> = event_participations::Entity::find()
            .filter(event_participations::Column::UserId.eq(actor.id))
            .filter(event_participations::Column::Status.is_in(ACTIVE_STATUSES.iter().copied()))
            .all(&tx)
            .await?
            .into_iter()
            .map(|p| p.event_id)
            .filter(|eid| !candidate_event_ids.contains(eid))
            .collect();
        if !uncaptured_event_ids.is_empty() {
            let uncaptured_upcoming = events::Entity::find()
                .filter(events::Column::Id.is_in(uncaptured_event_ids.clone()))
                .filter(events::Column::Status.eq(EventStatus::Published.as_str()))
                .filter(events::Column::StartsAt.gt(tx_now))
                .all(&tx)
                .await?;
            if !uncaptured_upcoming.is_empty() {
                tx.rollback().await?;
                if attempt == 0 {
                    candidate_event_ids.extend(uncaptured_upcoming.into_iter().map(|e| e.id));
                    candidate_event_ids.sort_unstable();
                    candidate_event_ids.dedup();
                    continue;
                }
                return Err(AppError::ServiceUnavailable(
                    "concurrent participation modification during account closure".to_string(),
                ));
            }
        }

        let active_admin_count = locked_users
            .iter()
            .filter(|u| {
                u.role == Role::Admin.as_str() && u.status == AccountStatus::Active.as_str()
            })
            .count();
        if !policies::can_deactivate_self(
            locked_self.role()?,
            locked_self.account_status()?,
            active_admin_count,
        ) {
            return Err(AppError::CannotDeactivateLastAdmin);
        }

        // Step D: Retire avatars (`ORDER BY id ASC FOR UPDATE`), disable opt-ins, close user row.
        let open_avatars = user_avatars_entity::Entity::find()
            .filter(user_avatars_entity::Column::UserId.eq(actor.id))
            .filter(user_avatars_entity::Column::Status.is_in([
                AvatarStatus::Pending.as_str(),
                AvatarStatus::Active.as_str(),
            ]))
            .order_by_asc(user_avatars_entity::Column::Id)
            .lock_exclusive()
            .all(&tx)
            .await?;
        let purge_grace = i64::try_from(settings.avatars.purge_grace_seconds).unwrap_or(3600);
        let purge_after = tx_now + Duration::seconds(purge_grace);
        let mut retired_active_avatar = false;
        for av in open_avatars {
            let reason_enum = if av.status == AvatarStatus::Active.as_str() {
                retired_active_avatar = true;
                AvatarRetiredReason::Removed
            } else {
                AvatarRetiredReason::Expired
            };
            let mut av_am = av.into_active_model();
            av_am.status = Set(AvatarStatus::Retired.as_str().to_string());
            av_am.retired_reason = Set(Some(reason_enum.as_str().to_string()));
            av_am.retired_at = Set(Some(tx_now));
            av_am.purge_after = Set(Some(purge_after));
            av_am.updated_at = Set(tx_now);
            av_am.update(&tx).await?;
        }

        NotificationPreference::disable_all_for_user(&tx, actor.id).await?;
        if let Some(cred) =
            user_totp_credentials::Model::find_for_user_for_update(&tx, actor.id).await?
        {
            if cred.parsed_status() != Some(TotpStatus::Disabled) {
                cred.disable_in_tx(&tx, tx_now.with_timezone(&Utc)).await?;
            }
        }
        user_recovery_codes::Model::revoke_unused_in_tx(&tx, actor.id, tx_now.with_timezone(&Utc))
            .await?;

        let next_tv = checked_next_i32(locked_self.token_version, "token_version")?;
        let next_ver_gen = checked_next_i32(
            locked_self.email_verification_generation,
            "email_verification_generation",
        )?;
        let next_reset_gen = checked_next_i32(
            locked_self.password_reset_generation,
            "password_reset_generation",
        )?;
        let next_ec_gen = checked_next_i32(
            locked_self.email_change_generation,
            "email_change_generation",
        )?;
        let next_avatar_ver = if retired_active_avatar {
            locked_self.avatar_version.checked_add(1).ok_or_else(|| {
                AppError::ServiceUnavailable("avatar_version overflow".to_string())
            })?
        } else {
            locked_self.avatar_version
        };

        let mut am = locked_self.into_active_model();
        am.status = Set(AccountStatus::Deactivated.as_str().to_string());
        am.deactivated_at = Set(Some(tx_now));
        am.status_changed_at = Set(Some(tx_now));
        am.status_changed_by = Set(Some(actor.id));
        am.status_reason = Set(normalized_reason);
        am.token_version = Set(next_tv);
        am.avatar_version = Set(next_avatar_ver);
        am.failed_login_attempts = Set(0);
        am.locked_until = Set(None);
        am.email_verification_token = Set(None);
        am.email_verification_sent_at = Set(None);
        am.email_verification_requested_at = Set(None);
        am.email_verification_purpose = Set(None);
        am.email_ownership_request_tv = Set(None);
        am.email_verification_generation = Set(next_ver_gen);
        am.reset_token = Set(None);
        am.reset_sent_at = Set(None);
        am.reset_requested_at = Set(None);
        am.password_reset_generation = Set(next_reset_gen);
        am.mfa_enabled_at = Set(None);
        am.public_profile_enabled = Set(false);
        Model::clear_email_change_challenge(&mut am, next_ec_gen);
        Model::clear_mfa_challenge(&mut am);
        am.update(&tx).await?;
        user_sessions::revoke_all_for_user(
            &tx,
            actor.id,
            user_sessions::REASON_ACCOUNT_DEACTIVATED,
        )
        .await?;
        crate::models::user_passkeys::Model::revoke_all_for_user(&tx, actor.id).await?;
        user_oauth_identities::Model::revoke_all_for_user_in_tx(&tx, actor.id, tx_now).await?;
        user_step_up_proofs::Entity::delete_many()
            .filter(user_step_up_proofs::Column::UserId.eq(actor.id))
            .exec(&tx)
            .await?;
        crate::models::user_calendar_feeds::Model::delete_for_user(&tx, actor.id).await?;

        tx.commit().await?;
        realtime::publish_control(ctx, ControlSignal::InvalidateUser(actor.id));
        return Ok(());
    }

    Err(AppError::ServiceUnavailable(
        "could not finalize account closure".to_string(),
    ))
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
    /// Prints only the PHC parameter prefix and timing statistics, never a salt or digest.
    #[test]
    #[ignore = "V11 benchmark: run with `cargo test --lib --release argon2id_release_timing -- --ignored --nocapture`"]
    fn argon2id_release_timing() {
        const ITERS: usize = 40;
        const PASSWORD: &str = "CorrectHorseBatteryStaple!9";

        fn summarize_ms(samples: &[f64]) -> (f64, f64, f64, f64, f64) {
            let mut sorted = samples.to_vec();
            sorted.sort_by(f64::total_cmp);
            let n = sorted.len();
            let min = sorted[0];
            let p50 = f64::midpoint(sorted[n / 2 - 1], sorted[n / 2]);
            let p95 = sorted[(n * 95).div_ceil(100) - 1];
            let max = sorted[n - 1];
            #[allow(clippy::cast_precision_loss)]
            let mean = sorted.iter().sum::<f64>() / (n as f64);
            (min, p50, p95, max, mean)
        }

        // Warm up once so allocator and page faults do not skew the first sample.
        let warmup = hash::hash_password(PASSWORD).expect("warmup argon2id hash");
        assert!(hash::verify_password(PASSWORD, &warmup));
        let params_prefix = warmup.split('$').take(4).collect::<Vec<_>>().join("$");

        let hash_samples_ms: Vec<f64> = (0..ITERS)
            .map(|_| {
                let start = std::time::Instant::now();
                let digest = hash::hash_password(PASSWORD).expect("argon2id hash");
                std::hint::black_box(digest);
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();

        let verify_samples_ms: Vec<f64> = (0..ITERS)
            .map(|_| {
                let start = std::time::Instant::now();
                assert!(hash::verify_password(PASSWORD, &warmup));
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();

        let (h_min, h_p50, h_p95, h_max, h_mean) = summarize_ms(&hash_samples_ms);
        let (v_min, v_p50, v_p95, v_max, v_mean) = summarize_ms(&verify_samples_ms);
        let cores = std::thread::available_parallelism()
            .map(std::num::NonZeroUsize::get)
            .unwrap_or(1);
        let permits = (cores * 2).max(2);
        let peak_ram_mib = permits * 19;

        println!(
            "V11 Argon2id release timing ({params_prefix}, n={ITERS}, available_parallelism={cores}, argon2_semaphore_permits={permits}, peak_argon2_ram_mib={peak_ram_mib}):"
        );
        println!(
            "  hash_password:   min={h_min:.2}ms p50={h_p50:.2}ms p95={h_p95:.2}ms max={h_max:.2}ms mean={h_mean:.2}ms"
        );
        println!(
            "  verify_password: min={v_min:.2}ms p50={v_p50:.2}ms p95={v_p95:.2}ms max={v_max:.2}ms mean={v_mean:.2}ms"
        );
    }
}
