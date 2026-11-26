//! Token issuance for `AuthEmailWorker` (design 10.4.6).
//!
//! The job only says "send request `generation` of `kind` to user `user_id`". Everything that
//! decides whether to send is evaluated here under a row lock, so a job that was superseded or
//! revoked (reset done, password changed, account suspended, email verified) ends without
//! issuing a token. The raw token is created in memory, only its SHA-256 is stored, and the lock
//! is released (commit) before the caller talks to SMTP.

use chrono::{Duration, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ActiveValue::Set, ConnectionTrait, EntityTrait, IntoActiveModel};
use uuid::Uuid;

use crate::{
    authz::AccountStatus,
    errors::AppError,
    models::{
        _entities::users,
        users::{Model, VerificationPurpose},
    },
    services::{begin_locking_tx, email_ownership_policies, tokens, tokens::RawToken},
    settings::AppSettings,
    workers::auth_email::{AuthEmailArgs, AuthEmailKind},
};

/// A freshly issued token, ready to be put into a mail. Never log or store this value.
pub struct IssuedAuthEmail {
    pub user_pid: Uuid,
    pub email: String,
    pub name: String,
    pub kind: AuthEmailKind,
    pub generation: i32,
    pub raw_token: Option<RawToken>,
    /// When the user's request was accepted; the base of the queue-wait latency.
    pub requested_at: Option<chrono::DateTime<chrono::FixedOffset>>,
}

// Manual `Debug`: the recipient address stays out of any `{:?}` output (design 11.13).
impl std::fmt::Debug for IssuedAuthEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedAuthEmail")
            .field("user_pid", &self.user_pid)
            .field("kind", &self.kind)
            .field("generation", &self.generation)
            .finish_non_exhaustive()
    }
}

/// Why a job ended without issuing a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleReason {
    UserMissing,
    GenerationMismatch,
    NotActive,
    AlreadyVerified,
    NotVerified,
    OwnershipAlreadyProven,
    OwnershipUnproven,
    NoPasswordConfigured,
    PurposeMismatch,
    NoPendingEmailChange,
    TokenVersionMismatch,
    RequestTooOld,
    EmailSuppressed,
}

impl StaleReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserMissing => "user_missing",
            Self::GenerationMismatch => "generation_mismatch",
            Self::NotActive => "not_active",
            Self::AlreadyVerified => "already_verified",
            Self::NotVerified => "not_verified",
            Self::OwnershipAlreadyProven => "ownership_already_proven",
            Self::OwnershipUnproven => "ownership_unproven",
            Self::NoPasswordConfigured => "no_password_configured",
            Self::PurposeMismatch => "purpose_mismatch",
            Self::NoPendingEmailChange => "no_pending_email_change",
            Self::TokenVersionMismatch => "token_version_mismatch",
            Self::RequestTooOld => "request_too_old",
            Self::EmailSuppressed => "email_suppressed",
        }
    }
}

#[derive(Debug)]
pub enum IssueOutcome {
    Issued(IssuedAuthEmail),
    /// `user_pid` is `None` only when the user row does not exist.
    Stale {
        user_pid: Option<Uuid>,
        reason: StaleReason,
    },
}

async fn evaluate_staleness<C: ConnectionTrait>(
    db: &C,
    settings: &AppSettings,
    args: &AuthEmailArgs,
    user: &Model,
) -> Result<
    (
        Option<chrono::DateTime<chrono::FixedOffset>>,
        Option<StaleReason>,
    ),
    AppError,
> {
    let (current_generation, requested_at) = match args.kind {
        AuthEmailKind::Verification | AuthEmailKind::EmailOwnership => (
            user.email_verification_generation,
            user.email_verification_requested_at,
        ),
        AuthEmailKind::PasswordReset => (user.password_reset_generation, user.reset_requested_at),
        AuthEmailKind::EmailChangeConfirm | AuthEmailKind::EmailChangeNotice => {
            (user.email_change_generation, user.email_change_requested_at)
        }
    };
    let max_age = Duration::minutes(settings.auth.auth_request_max_age_minutes);
    let kind_stale = match args.kind {
        AuthEmailKind::Verification => {
            if user.email_verified_at.is_some() {
                Some(StaleReason::AlreadyVerified)
            } else if user.email_verification_purpose.as_deref()
                != Some(VerificationPurpose::AccountVerification.as_str())
            {
                Some(StaleReason::PurposeMismatch)
            } else {
                None
            }
        }
        AuthEmailKind::PasswordReset => {
            let policy = email_ownership_policies::load_effective_policy(db).await?;
            if user.email_verified_at.is_none() {
                Some(StaleReason::NotVerified)
            } else if user.password.is_none() {
                Some(StaleReason::NoPasswordConfigured)
            } else if policy.require_email_ownership_for_password_reset
                && user.email_ownership_verified_at.is_none()
            {
                Some(StaleReason::OwnershipUnproven)
            } else {
                None
            }
        }
        AuthEmailKind::EmailOwnership => {
            if user.email_verified_at.is_none() {
                Some(StaleReason::NotVerified)
            } else if user.email_ownership_verified_at.is_some() {
                Some(StaleReason::OwnershipAlreadyProven)
            } else if user.email_verification_purpose.as_deref()
                != Some(VerificationPurpose::EmailOwnership.as_str())
            {
                Some(StaleReason::PurposeMismatch)
            } else if user.email_ownership_request_tv != Some(user.token_version) {
                Some(StaleReason::TokenVersionMismatch)
            } else {
                None
            }
        }
        AuthEmailKind::EmailChangeConfirm | AuthEmailKind::EmailChangeNotice => {
            if user.email_verified_at.is_none() {
                Some(StaleReason::NotVerified)
            } else if user.pending_email.is_none() {
                Some(StaleReason::NoPendingEmailChange)
            } else if user.email_change_request_tv != Some(user.token_version) {
                Some(StaleReason::TokenVersionMismatch)
            } else {
                None
            }
        }
    };
    let target_email = match args.kind {
        AuthEmailKind::EmailChangeConfirm => user.pending_email.as_deref().unwrap_or(&user.email),
        _ => &user.email,
    };
    let stale = if args.generation != current_generation {
        Some(StaleReason::GenerationMismatch)
    } else if user.account_status()? != AccountStatus::Active {
        Some(StaleReason::NotActive)
    } else if let Some(reason) = kind_stale {
        Some(reason)
    } else if requested_at.is_none_or(|t| Utc::now().fixed_offset() - t > max_age) {
        Some(StaleReason::RequestTooOld)
    } else if crate::models::email_suppressions::Model::is_suppressed(db, target_email).await? {
        Some(StaleReason::EmailSuppressed)
    } else {
        None
    };
    Ok((requested_at, stale))
}

/// Read-only eligibility pre-check run BEFORE acquiring an SMTP rate-limiter permit so
/// superseded or ineligible jobs consume 0 shared SMTP tokens.
///
/// # Errors
/// Propagates database connectivity or invalid stored role/status errors.
pub async fn check_eligible_readonly(
    ctx: &AppContext,
    args: &AuthEmailArgs,
) -> Result<Option<(Option<Uuid>, StaleReason)>, AppError> {
    let settings = AppSettings::get(ctx)?;
    let Some(user) = users::Entity::find_by_id(args.user_id).one(&ctx.db).await? else {
        return Ok(Some((None, StaleReason::UserMissing)));
    };
    let (_, stale) = evaluate_staleness(&ctx.db, &settings, args, &user).await?;
    Ok(stale.map(|reason| (Some(user.pid), reason)))
}

/// Issue a token when the job is still the current request; otherwise report why not.
///
/// # Errors
/// A database error (including `55P03` when the lock wait times out) or an invalid stored
/// role/status. Callers treat every error as transient.
pub async fn issue_token(ctx: &AppContext, args: &AuthEmailArgs) -> Result<IssueOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;

    let Some(user) = Model::find_by_id_for_update(&tx, args.user_id).await? else {
        tx.commit().await?;
        return Ok(IssueOutcome::Stale {
            user_pid: None,
            reason: StaleReason::UserMissing,
        });
    };

    let (requested_at, stale) = evaluate_staleness(&tx, &settings, args, &user).await?;
    if let Some(reason) = stale {
        tx.commit().await?;
        return Ok(IssueOutcome::Stale {
            user_pid: Some(user.pid),
            reason,
        });
    }

    let sent_at = Utc::now().fixed_offset();
    let (issued, active) = match args.kind {
        AuthEmailKind::Verification | AuthEmailKind::EmailOwnership => {
            let (raw_token, digest) = tokens::generate();
            let issued = IssuedAuthEmail {
                user_pid: user.pid,
                email: user.email.clone(),
                name: user.name.clone(),
                kind: args.kind,
                generation: args.generation,
                raw_token: Some(raw_token),
                requested_at,
            };
            let mut active = user.into_active_model();
            active.email_verification_token = Set(Some(digest));
            active.email_verification_sent_at = Set(Some(sent_at));
            (issued, active)
        }
        AuthEmailKind::PasswordReset => {
            let (raw_token, digest) = tokens::generate();
            let issued = IssuedAuthEmail {
                user_pid: user.pid,
                email: user.email.clone(),
                name: user.name.clone(),
                kind: args.kind,
                generation: args.generation,
                raw_token: Some(raw_token),
                requested_at,
            };
            let mut active = user.into_active_model();
            active.reset_token = Set(Some(digest));
            active.reset_sent_at = Set(Some(sent_at));
            (issued, active)
        }
        AuthEmailKind::EmailChangeConfirm => {
            let target_email = user.pending_email.clone().ok_or_else(|| {
                AppError::Internal("email_change_confirm without pending_email".to_string())
            })?;
            let (raw_token, digest) = tokens::generate();
            let issued = IssuedAuthEmail {
                user_pid: user.pid,
                email: target_email,
                name: user.name.clone(),
                kind: args.kind,
                generation: args.generation,
                raw_token: Some(raw_token),
                requested_at,
            };
            let mut active = user.into_active_model();
            active.email_change_token_hash = Set(Some(digest));
            active.email_change_sent_at = Set(Some(sent_at));
            (issued, active)
        }
        AuthEmailKind::EmailChangeNotice => {
            let issued = IssuedAuthEmail {
                user_pid: user.pid,
                email: user.email.clone(),
                name: user.name.clone(),
                kind: args.kind,
                generation: args.generation,
                raw_token: None,
                requested_at,
            };
            let mut active = user.into_active_model();
            active.email_change_notice_sent_at = Set(Some(sent_at));
            (issued, active)
        }
    };
    sea_orm::ActiveModelTrait::update(active, &tx).await?;
    // The lock is released here, before any SMTP traffic.
    tx.commit().await?;
    Ok(IssueOutcome::Issued(issued))
}

/// A request younger than this is left to its own job: the job may still be queued or running,
/// and a second job would issue a second token and invalidate the first mail's link.
pub const SWEEP_GRACE_SECONDS: i64 = 120;
/// Upper bound of one sweep pass per kind.
pub const SWEEP_BATCH: u64 = 200;

/// Result of one [`sweep_unsent`] pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    pub found: usize,
    pub enqueued: usize,
    pub enqueue_failures: usize,
}

/// Recover requests whose job was lost (enqueue failed after commit, queue row purged, worker was
/// down): a current request that is still inside `auth_request_max_age_minutes`, older than
/// [`SWEEP_GRACE_SECONDS`], and never reached token issuance (`*_sent_at IS NULL`).
/// Re-enqueueing is safe: the unique key collapses it with a job that is still queued, and
/// `issue_token` re-checks generation, status and age under the row lock. Requests that were
/// attempted (`sent_at` set) are not swept, so a permanently failing SMTP is never retried
/// forever; the user's resend is the recovery path for those.
///
/// # Errors
/// A database error while selecting candidates. Enqueue failures are counted, not returned.
pub async fn sweep_unsent(ctx: &AppContext) -> Result<SweepReport, AppError> {
    use crate::{models::_entities::users, workers::auth_email::enqueue_auth_email};
    use sea_orm::{
        sea_query::Expr, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    };

    let settings = AppSettings::get(ctx)?;
    let policy = email_ownership_policies::load_effective_policy(&ctx.db).await?;
    let now = Utc::now();
    let oldest =
        (now - Duration::minutes(settings.auth.auth_request_max_age_minutes)).fixed_offset();
    let newest = (now - Duration::seconds(SWEEP_GRACE_SECONDS)).fixed_offset();

    let not_suppressed_email = Expr::cust(
        "NOT EXISTS (SELECT 1 FROM email_suppressions es WHERE es.email_normalized = lower(btrim(email)) AND es.active = true)",
    );
    let not_suppressed_pending = Expr::cust(
        "NOT EXISTS (SELECT 1 FROM email_suppressions es WHERE es.email_normalized = lower(btrim(pending_email)) AND es.active = true)",
    );

    let verification = users::Entity::find()
        .filter(users::Column::Status.eq("active"))
        .filter(users::Column::EmailVerifiedAt.is_null())
        .filter(users::Column::EmailVerificationSentAt.is_null())
        .filter(
            users::Column::EmailVerificationPurpose
                .eq(VerificationPurpose::AccountVerification.as_str()),
        )
        .filter(not_suppressed_email.clone())
        .filter(users::Column::EmailVerificationRequestedAt.between(oldest, newest))
        .order_by_asc(users::Column::EmailVerificationRequestedAt)
        .limit(SWEEP_BATCH)
        .all(&ctx.db)
        .await?;
    let ownership = users::Entity::find()
        .filter(users::Column::Status.eq("active"))
        .filter(users::Column::EmailVerifiedAt.is_not_null())
        .filter(users::Column::EmailOwnershipVerifiedAt.is_null())
        .filter(users::Column::EmailVerificationSentAt.is_null())
        .filter(
            users::Column::EmailVerificationPurpose
                .eq(VerificationPurpose::EmailOwnership.as_str()),
        )
        .filter(users::Column::EmailOwnershipRequestTv.is_not_null())
        .filter(Expr::cust("email_ownership_request_tv = token_version"))
        .filter(not_suppressed_email.clone())
        .filter(users::Column::EmailVerificationRequestedAt.between(oldest, newest))
        .order_by_asc(users::Column::EmailVerificationRequestedAt)
        .limit(SWEEP_BATCH)
        .all(&ctx.db)
        .await?;
    let mut reset_query = users::Entity::find()
        .filter(users::Column::Status.eq("active"))
        .filter(users::Column::EmailVerifiedAt.is_not_null())
        .filter(users::Column::ResetSentAt.is_null())
        .filter(not_suppressed_email.clone())
        .filter(users::Column::ResetRequestedAt.between(oldest, newest));
    if policy.require_email_ownership_for_password_reset {
        reset_query = reset_query.filter(users::Column::EmailOwnershipVerifiedAt.is_not_null());
    }
    let reset = reset_query
        .order_by_asc(users::Column::ResetRequestedAt)
        .limit(SWEEP_BATCH)
        .all(&ctx.db)
        .await?;
    let email_change_confirm = users::Entity::find()
        .filter(users::Column::Status.eq("active"))
        .filter(users::Column::EmailVerifiedAt.is_not_null())
        .filter(users::Column::PendingEmail.is_not_null())
        .filter(users::Column::EmailChangeSentAt.is_null())
        .filter(users::Column::EmailChangeRequestTv.is_not_null())
        .filter(Expr::cust("email_change_request_tv = token_version"))
        .filter(not_suppressed_pending)
        .filter(users::Column::EmailChangeRequestedAt.between(oldest, newest))
        .order_by_asc(users::Column::EmailChangeRequestedAt)
        .limit(SWEEP_BATCH)
        .all(&ctx.db)
        .await?;
    let email_change_notice = users::Entity::find()
        .filter(users::Column::Status.eq("active"))
        .filter(users::Column::EmailVerifiedAt.is_not_null())
        .filter(users::Column::PendingEmail.is_not_null())
        .filter(users::Column::EmailChangeNoticeSentAt.is_null())
        .filter(users::Column::EmailChangeRequestTv.is_not_null())
        .filter(Expr::cust("email_change_request_tv = token_version"))
        .filter(not_suppressed_email)
        .filter(users::Column::EmailChangeRequestedAt.between(oldest, newest))
        .order_by_asc(users::Column::EmailChangeRequestedAt)
        .limit(SWEEP_BATCH)
        .all(&ctx.db)
        .await?;

    let mut jobs: Vec<AuthEmailArgs> = verification
        .iter()
        .map(|u| AuthEmailArgs {
            user_id: u.id,
            kind: AuthEmailKind::Verification,
            generation: u.email_verification_generation,
        })
        .collect();
    jobs.extend(ownership.iter().map(|u| AuthEmailArgs {
        user_id: u.id,
        kind: AuthEmailKind::EmailOwnership,
        generation: u.email_verification_generation,
    }));
    jobs.extend(reset.iter().map(|u| AuthEmailArgs {
        user_id: u.id,
        kind: AuthEmailKind::PasswordReset,
        generation: u.password_reset_generation,
    }));
    jobs.extend(email_change_confirm.iter().map(|u| AuthEmailArgs {
        user_id: u.id,
        kind: AuthEmailKind::EmailChangeConfirm,
        generation: u.email_change_generation,
    }));
    jobs.extend(email_change_notice.iter().map(|u| AuthEmailArgs {
        user_id: u.id,
        kind: AuthEmailKind::EmailChangeNotice,
        generation: u.email_change_generation,
    }));

    let mut report = SweepReport {
        found: jobs.len(),
        ..SweepReport::default()
    };
    for args in jobs {
        let (user_id, kind, generation) = (args.user_id, args.kind.as_str(), args.generation);
        match enqueue_auth_email(ctx, args).await {
            Ok(()) => report.enqueued += 1,
            Err(err) => {
                report.enqueue_failures += 1;
                tracing::warn!(user_id, kind, generation, error = %err, "auth_email_sweep: enqueue failed");
            }
        }
    }
    tracing::info!(
        found = report.found,
        enqueued = report.enqueued,
        enqueue_failures = report.enqueue_failures,
        "auth_email_sweep finished"
    );
    Ok(report)
}

/// Contract form of [`issue_token`]: `None` means stale or ineligible.
///
/// # Errors
/// See [`issue_token`].
pub async fn issue_token_if_current(
    ctx: &AppContext,
    args: &AuthEmailArgs,
) -> Result<Option<IssuedAuthEmail>, AppError> {
    Ok(match issue_token(ctx, args).await? {
        IssueOutcome::Issued(issued) => Some(issued),
        IssueOutcome::Stale { .. } => None,
    })
}
