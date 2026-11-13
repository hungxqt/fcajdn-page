//! Token issuance for `AuthEmailWorker` (design 10.4.6).
//!
//! The job only says "send request `generation` of `kind` to user `user_id`". Everything that
//! decides whether to send is evaluated here under a row lock, so a job that was superseded or
//! revoked (reset done, password changed, account suspended, email verified) ends without
//! issuing a token. The raw token is created in memory, only its SHA-256 is stored, and the lock
//! is released (commit) before the caller talks to SMTP.

use chrono::{Duration, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ActiveValue::Set, IntoActiveModel};
use uuid::Uuid;

use crate::{
    authz::AccountStatus,
    errors::AppError,
    models::users::Model,
    services::{begin_locking_tx, tokens, tokens::RawToken},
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
    pub raw_token: RawToken,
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
    RequestTooOld,
}

impl StaleReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserMissing => "user_missing",
            Self::GenerationMismatch => "generation_mismatch",
            Self::NotActive => "not_active",
            Self::AlreadyVerified => "already_verified",
            Self::RequestTooOld => "request_too_old",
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

    let (current_generation, requested_at) = match args.kind {
        AuthEmailKind::Verification => (
            user.email_verification_generation,
            user.email_verification_requested_at,
        ),
        AuthEmailKind::PasswordReset => (user.password_reset_generation, user.reset_requested_at),
    };
    let max_age = Duration::minutes(settings.auth.auth_request_max_age_minutes);
    let stale = if args.generation != current_generation {
        Some(StaleReason::GenerationMismatch)
    } else if user.account_status()? != AccountStatus::Active {
        Some(StaleReason::NotActive)
    } else if args.kind == AuthEmailKind::Verification && user.email_verified_at.is_some() {
        Some(StaleReason::AlreadyVerified)
    } else if requested_at.is_none_or(|t| Utc::now().fixed_offset() - t > max_age) {
        Some(StaleReason::RequestTooOld)
    } else {
        None
    };
    if let Some(reason) = stale {
        tx.commit().await?;
        return Ok(IssueOutcome::Stale {
            user_pid: Some(user.pid),
            reason,
        });
    }

    let (raw_token, digest) = tokens::generate();
    let issued = IssuedAuthEmail {
        user_pid: user.pid,
        email: user.email.clone(),
        name: user.name.clone(),
        kind: args.kind,
        generation: args.generation,
        raw_token,
    };
    let sent_at = Utc::now().fixed_offset();
    let mut active = user.into_active_model();
    match args.kind {
        AuthEmailKind::Verification => {
            active.email_verification_token = Set(Some(digest));
            active.email_verification_sent_at = Set(Some(sent_at));
        }
        AuthEmailKind::PasswordReset => {
            active.reset_token = Set(Some(digest));
            active.reset_sent_at = Set(Some(sent_at));
        }
    }
    sea_orm::ActiveModelTrait::update(active, &tx).await?;
    // The lock is released here, before any SMTP traffic.
    tx.commit().await?;
    Ok(IssueOutcome::Issued(issued))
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
