//! Per-admin contribution capabilities (design 3.5, 4.8).
//!
//! A capability works only while its holder is an active global admin with a verified e-mail
//! (and MFA when the policy requires it, enforced by `RequireAdmin`). It is checked on every
//! request inside the transaction and never cached. Only the operator CLI grants and revokes;
//! a demotion to `user` revokes every grant in the role-change transaction.

use std::fmt;

use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, Statement, Value};
use serde::Serialize;
use uuid::Uuid;

use crate::errors::AppError;

/// The three capabilities of `admin_capability_grants.capability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Capability {
    /// Read every member's full ledger, operations, runs, the queue, rules and holders.
    View,
    /// `view` plus manual contributions, adjustments, reversals, replacements, credit source,
    /// bulk awards and evidence upload.
    Manage,
    /// `view` plus rule versions and history re-score.
    Configure,
}

impl Capability {
    pub const ALL: [Self; 3] = [Self::View, Self::Manage, Self::Configure];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::View => "contributions.view",
            Self::Manage => "contributions.manage",
            Self::Configure => "contributions.configure",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == raw)
    }

    /// Whether holding `held` satisfies a requirement of `self`: `manage` and `configure` each
    /// include `view`, but not each other.
    #[must_use]
    pub fn satisfied_by(self, held: Self) -> bool {
        self == held || self == Self::View
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The capabilities a set of grant rows holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HeldCapabilities(Vec<Capability>);

impl HeldCapabilities {
    #[must_use]
    pub fn from_raw<'a>(raw: impl IntoIterator<Item = &'a str>) -> Self {
        let mut caps: Vec<Capability> = raw.into_iter().filter_map(Capability::parse).collect();
        caps.sort_unstable();
        caps.dedup();
        Self(caps)
    }

    #[must_use]
    pub fn allows(&self, required: Capability) -> bool {
        self.0.iter().any(|held| required.satisfied_by(*held))
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn as_slice(&self) -> &[Capability] {
        &self.0
    }
}

async fn active_grants<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    for_share: bool,
) -> Result<HeldCapabilities, DbErr> {
    let sql = if for_share {
        "SELECT capability FROM admin_capability_grants
          WHERE user_id = $1 AND revoked_at IS NULL
          ORDER BY id FOR SHARE"
    } else {
        "SELECT capability FROM admin_capability_grants
          WHERE user_id = $1 AND revoked_at IS NULL
          ORDER BY id"
    };
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [user_id.into()],
        ))
        .await?;
    let raw: Vec<String> = rows
        .iter()
        .map(|r| r.try_get::<String>("", "capability"))
        .collect::<Result<_, _>>()?;
    Ok(HeldCapabilities::from_raw(raw.iter().map(String::as_str)))
}

fn require(held: &HeldCapabilities, required: Capability, user_id: i64) -> Result<(), AppError> {
    if held.allows(required) {
        Ok(())
    } else {
        tracing::warn!(
            user_id,
            capability = required.as_str(),
            "contribution capability required"
        );
        Err(AppError::ContributionCapabilityRequired {
            capability: required.as_str(),
        })
    }
}

/// Lock the actor's active grants `FOR SHARE` and require `required` (admin writes, design 4.7
/// step 2). A concurrent revocation waits for this transaction, and the next request sees it.
///
/// # Errors
/// `403 contribution_capability_required`; a database error.
pub async fn require_capability_in_tx(
    tx: &DatabaseTransaction,
    user_id: i64,
    required: Capability,
) -> Result<HeldCapabilities, AppError> {
    let held = active_grants(tx, user_id, true).await?;
    require(&held, required, user_id)?;
    Ok(held)
}

/// Require `required` with a plain read (read endpoints, which run in read-only transactions
/// where row locks are not allowed).
///
/// # Errors
/// `403 contribution_capability_required`; a database error.
pub async fn require_capability<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    required: Capability,
) -> Result<HeldCapabilities, AppError> {
    let held = active_grants(db, user_id, false).await?;
    require(&held, required, user_id)?;
    Ok(held)
}

/// The actor's active capabilities, read without a lock (`GET /access`, the audit-log gate).
///
/// # Errors
/// A database error.
pub async fn held<C: ConnectionTrait>(db: &C, user_id: i64) -> Result<HeldCapabilities, DbErr> {
    active_grants(db, user_id, false).await
}

/// Whether the user holds any active `contributions.*` grant (R3-3 audit-log gate).
///
/// # Errors
/// A database error.
pub async fn holds_any_in_tx<C: ConnectionTrait>(db: &C, user_id: i64) -> Result<bool, DbErr> {
    Ok(!held(db, user_id).await?.is_empty())
}

/// Revoke every active grant of `user_id` (a demotion to `user`, design 3.5). Returns the number
/// of grants revoked.
///
/// # Errors
/// A database error.
pub async fn revoke_all_in_tx(
    tx: &DatabaseTransaction,
    user_id: i64,
    reason: &str,
) -> Result<u64, DbErr> {
    let result = tx
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE admin_capability_grants
                SET revoked_at = now(), revoked_via = 'role_changed', revoke_reason = $2
              WHERE user_id = $1 AND revoked_at IS NULL",
            [user_id.into(), reason.into()],
        ))
        .await?;
    if result.rows_affected() > 0 {
        tracing::info!(
            task = "contribution_access",
            action = "revoke_all",
            user_id,
            revoked = result.rows_affected(),
            reason,
            "contribution capabilities revoked"
        );
    }
    Ok(result.rows_affected())
}

/// What a CLI grant or revoke did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantOutcome {
    Granted,
    AlreadyGranted,
    Revoked,
    NotGranted,
}

/// One active grant, for `action:list` and `GET /holders`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GrantRow {
    pub grant_pid: Uuid,
    pub user_pid: Uuid,
    pub user_name: String,
    pub user_email: String,
    pub capability: String,
    pub grant_reason: String,
    pub granted_at: chrono::DateTime<chrono::FixedOffset>,
}

/// CLI errors (design 4.8): the task prints the message and exits non-zero.
#[derive(Debug)]
pub enum AccessCliError {
    UnknownUser,
    NotAnActiveAdmin,
    EmailNotVerified,
    InvalidReason,
    Db(DbErr),
}

impl fmt::Display for AccessCliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownUser => f.write_str("no user has this e-mail"),
            Self::NotAnActiveAdmin => f.write_str("the user is not an active admin"),
            Self::EmailNotVerified => f.write_str("the admin's e-mail is not verified"),
            Self::InvalidReason => f.write_str("reason must be 5 to 1000 characters"),
            Self::Db(err) => write!(f, "database error: {err}"),
        }
    }
}

impl std::error::Error for AccessCliError {}

impl From<DbErr> for AccessCliError {
    fn from(err: DbErr) -> Self {
        Self::Db(err)
    }
}

struct LockedUser {
    id: i64,
    pid: Uuid,
    role: String,
    status: String,
    verified: bool,
}

async fn lock_user_by_email(
    tx: &DatabaseTransaction,
    email: &str,
) -> Result<LockedUser, AccessCliError> {
    let row = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id, pid, role, status, email_verified_at IS NOT NULL AS verified
               FROM users WHERE lower(email) = lower($1) FOR SHARE",
            [email.trim().into()],
        ))
        .await?
        .ok_or(AccessCliError::UnknownUser)?;
    Ok(LockedUser {
        id: row.try_get("", "id")?,
        pid: row.try_get("", "pid")?,
        role: row.try_get("", "role")?,
        status: row.try_get("", "status")?,
        verified: row.try_get("", "verified")?,
    })
}

fn check_reason(reason: &str) -> Result<String, AccessCliError> {
    let trimmed = reason.trim();
    let len = trimmed.chars().count();
    if (5..=1000).contains(&len) {
        Ok(trimmed.to_string())
    } else {
        Err(AccessCliError::InvalidReason)
    }
}

/// Grant `capability` to the active, verified admin with `email`. Idempotent: an existing active
/// grant is reported, not duplicated.
///
/// # Errors
/// [`AccessCliError`].
pub async fn grant(
    tx: &DatabaseTransaction,
    email: &str,
    capability: Capability,
    reason: &str,
) -> Result<(GrantOutcome, Uuid), AccessCliError> {
    let reason = check_reason(reason)?;
    let user = lock_user_by_email(tx, email).await?;
    if user.role != "admin" || user.status != "active" {
        return Err(AccessCliError::NotAnActiveAdmin);
    }
    if !user.verified {
        return Err(AccessCliError::EmailNotVerified);
    }
    let inserted = tx
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO admin_capability_grants (user_id, capability, granted_via, grant_reason)
             VALUES ($1, $2, 'cli', $3)
             ON CONFLICT (user_id, capability) WHERE revoked_at IS NULL DO NOTHING",
            [
                user.id.into(),
                capability.as_str().into(),
                Value::from(reason),
            ],
        ))
        .await?;
    let outcome = if inserted.rows_affected() > 0 {
        tracing::info!(
            task = "contribution_access",
            action = "grant",
            capability = capability.as_str(),
            user_pid = %user.pid,
            "contribution capability granted"
        );
        GrantOutcome::Granted
    } else {
        GrantOutcome::AlreadyGranted
    };
    Ok((outcome, user.pid))
}

/// Revoke the active `capability` grant of the user with `email`. A user without that grant is
/// reported as such. Revoking needs no admin role, so a demoted or suspended holder can always
/// be cleaned up.
///
/// # Errors
/// [`AccessCliError`].
pub async fn revoke(
    tx: &DatabaseTransaction,
    email: &str,
    capability: Capability,
    reason: &str,
) -> Result<(GrantOutcome, Uuid), AccessCliError> {
    let reason = check_reason(reason)?;
    let user = lock_user_by_email(tx, email).await?;
    let updated = tx
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE admin_capability_grants
                SET revoked_at = now(), revoked_via = 'cli', revoke_reason = $3
              WHERE user_id = $1 AND capability = $2 AND revoked_at IS NULL",
            [
                user.id.into(),
                capability.as_str().into(),
                Value::from(reason),
            ],
        ))
        .await?;
    let outcome = if updated.rows_affected() > 0 {
        tracing::info!(
            task = "contribution_access",
            action = "revoke",
            capability = capability.as_str(),
            user_pid = %user.pid,
            "contribution capability revoked"
        );
        GrantOutcome::Revoked
    } else {
        GrantOutcome::NotGranted
    };
    Ok((outcome, user.pid))
}

/// Every active grant, ordered by user name, user id and capability.
///
/// # Errors
/// A database error.
pub async fn list<C: ConnectionTrait>(db: &C) -> Result<Vec<GrantRow>, DbErr> {
    let rows = db
        .query_all_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT g.pid AS grant_pid, u.pid AS user_pid, u.name, u.email, g.capability,
                    g.grant_reason, g.granted_at
               FROM admin_capability_grants g
               JOIN users u ON u.id = g.user_id
              WHERE g.revoked_at IS NULL
              ORDER BY u.name, u.id, g.capability",
        ))
        .await?;
    rows.into_iter()
        .map(|r| {
            Ok(GrantRow {
                grant_pid: r.try_get("", "grant_pid")?,
                user_pid: r.try_get("", "user_pid")?,
                user_name: r.try_get("", "name")?,
                user_email: r.try_get("", "email")?,
                capability: r.try_get("", "capability")?,
                grant_reason: r.try_get("", "grant_reason")?,
                granted_at: r.try_get("", "granted_at")?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manage_and_configure_include_view_but_not_each_other() {
        let manage = HeldCapabilities::from_raw(["contributions.manage"]);
        assert!(manage.allows(Capability::View));
        assert!(manage.allows(Capability::Manage));
        assert!(!manage.allows(Capability::Configure));
        let configure = HeldCapabilities::from_raw(["contributions.configure", "bogus"]);
        assert!(configure.allows(Capability::View));
        assert!(!configure.allows(Capability::Manage));
        assert!(HeldCapabilities::default().is_empty());
        assert!(!HeldCapabilities::default().allows(Capability::View));
        for cap in Capability::ALL {
            assert_eq!(Capability::parse(cap.as_str()), Some(cap));
        }
    }
}
