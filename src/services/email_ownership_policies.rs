//! Global email ownership requirement policy service (v1.6, design 7.15, 8.20).
//!
//! All reads go directly to PostgreSQL (no process-local mutable policy cache). Missing singleton
//! row `id = 1` falls back cleanly to `(true, true)`; any database failure propagates so every
//! caller fails closed.

use loco_rs::app::AppContext;
use sea_orm::{
    prelude::DateTimeWithTimeZone, ActiveModelTrait, ActiveValue::Set, ConnectionTrait,
    DatabaseTransaction, DbBackend, DbErr, EntityTrait, IntoActiveModel, QuerySelect, Statement,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    models::{
        _entities::users,
        admin_audit_logs::{self, AuditPayload, EMAIL_OWNERSHIP_POLICY_TARGET_PID},
        email_ownership_policies::{self, EmailOwnershipPolicy},
        email_ownership_policy_audits::{
            self, NewPolicyAudit, PolicyAuditWithActor, SettingKey, RECENT_AUDITS_LIMIT,
        },
        user_totp_credentials::{self, TotpStatus},
    },
    services::begin_locking_tx,
};

/// Admin snapshot of the global email ownership policy settings and recent change audits.
#[derive(Debug, Clone)]
pub struct AdminPolicySnapshot {
    pub require_email_ownership_for_password_reset: bool,
    pub require_email_ownership_for_event_emails: bool,
    pub require_mfa_for_admins: bool,
    pub updated_at: Option<DateTimeWithTimeZone>,
    pub updated_by_user_id: Option<Uuid>,
    pub recent_audits: Vec<PolicyAuditWithActor>,
}

/// Partial update payload for `PATCH /api/v1/admin/settings/email-ownership` (API-63).
#[derive(Debug, Clone, Copy, Default)]
pub struct PolicyPatch {
    pub require_email_ownership_for_password_reset: Option<bool>,
    pub require_email_ownership_for_event_emails: Option<bool>,
    pub require_mfa_for_admins: Option<bool>,
}

async fn db_now(tx: &DatabaseTransaction) -> Result<DateTimeWithTimeZone, AppError> {
    let row = tx
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT now() AS now",
        ))
        .await?
        .ok_or_else(|| AppError::Internal("SELECT now() returned no row".into()))?;
    row.try_get::<DateTimeWithTimeZone>("", "now")
        .map_err(Into::into)
}

/// Load the effective global email ownership policy from PostgreSQL.
///
/// Missing row `id = 1` resolves to `(true, true)`. Any database failure propagates as `DbErr` so
/// callers fail closed.
///
/// # Errors
/// Propagates any database error.
pub async fn load_effective_policy<C: ConnectionTrait>(
    db: &C,
) -> Result<EmailOwnershipPolicy, DbErr> {
    email_ownership_policies::Model::load_effective(db).await
}

/// Load the effective policy under a `FOR SHARE` row lock inside `tx` (`V52` lock order).
///
/// # Errors
/// Propagates any database error.
pub async fn load_effective_for_share(
    tx: &DatabaseTransaction,
) -> Result<EmailOwnershipPolicy, DbErr> {
    Ok(email_ownership_policies::Entity::find_by_id(1i16)
        .lock_shared()
        .one(tx)
        .await?
        .map_or_else(EmailOwnershipPolicy::default, |row| row.as_policy()))
}

async fn build_admin_snapshot<C: ConnectionTrait>(db: &C) -> Result<AdminPolicySnapshot, AppError> {
    let row = email_ownership_policies::Model::find_singleton(db).await?;
    let recent_audits =
        email_ownership_policy_audits::Model::find_recent_with_actor(db, RECENT_AUDITS_LIMIT)
            .await?;

    let Some(row) = row else {
        return Ok(AdminPolicySnapshot {
            require_email_ownership_for_password_reset: true,
            require_email_ownership_for_event_emails: true,
            require_mfa_for_admins: false,
            updated_at: None,
            updated_by_user_id: None,
            recent_audits,
        });
    };

    let updated_by_user_id = match row.updated_by_user_id {
        Some(uid) => Some(
            users::Entity::find_by_id(uid)
                .one(db)
                .await?
                .ok_or_else(|| {
                    AppError::Internal("email_ownership_policies updated_by_user_id missing".into())
                })?
                .pid,
        ),
        None => None,
    };

    Ok(AdminPolicySnapshot {
        require_email_ownership_for_password_reset: row.require_email_ownership_for_password_reset,
        require_email_ownership_for_event_emails: row.require_email_ownership_for_event_emails,
        require_mfa_for_admins: row.require_mfa_for_admins,
        updated_at: row.updated_at,
        updated_by_user_id,
        recent_audits,
    })
}

fn require_verified_active_admin(
    actor: &Actor,
    actor_email_verified: bool,
) -> Result<(), AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }
    if !actor_email_verified {
        return Err(AppError::EmailNotVerified);
    }
    if !policies::can_manage_email_ownership_policies(actor, actor_email_verified) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

/// Read the admin view of the global email ownership settings (`API-62`).
///
/// # Errors
/// `AccountSuspended`, `Forbidden`, `EmailNotVerified`, or database errors.
pub async fn get_admin_settings(
    ctx: &AppContext,
    actor: &Actor,
    actor_user: &users::Model,
) -> Result<AdminPolicySnapshot, AppError> {
    require_verified_active_admin(actor, actor_user.email_verified_at.is_some())?;
    build_admin_snapshot(&ctx.db).await
}

/// Transactional core of `API-63` (`PATCH /api/v1/admin/settings/email-ownership`).
///
/// Lock order (v1.6):
/// 1. Lock the acting admin row in `users` `FOR UPDATE` and re-check `token_version`, status,
///    Admin role, and `email_verified_at` via `policies::can_manage_email_ownership_policies`.
/// 2. Upsert + lock the singleton row `email_ownership_policies (id = 1)` `FOR UPDATE`.
/// 3. Update and insert audit row(s) into `email_ownership_policy_audits` ONLY for settings whose
///    boolean value actually changed (`old_value != new_value`). No-op saves neither mutate
///    `updated_at` / `updated_by_user_id` nor insert audit rows.
///
/// # Errors
/// `ValidationFailed` when both fields are `None`; `Unauthorized` if actor is missing or JWT
/// `tv` is stale; `AccountSuspended` / `Forbidden` / `EmailNotVerified`; or database errors.
pub async fn update_admin_settings_in_tx(
    tx: &DatabaseTransaction,
    actor_id: i64,
    actor_tv: i32,
    patch: PolicyPatch,
) -> Result<AdminPolicySnapshot, AppError> {
    if patch.require_email_ownership_for_password_reset.is_none()
        && patch.require_email_ownership_for_event_emails.is_none()
        && patch.require_mfa_for_admins.is_none()
    {
        return Err(AppError::validation(
            "body",
            "at_least_one_setting_required",
            "Cần cung cấp ít nhất một thiết lập để cập nhật.",
        ));
    }

    let actor_row = users::Entity::find_by_id(actor_id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if actor_row.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    match actor_row.account_status()? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    let fresh_actor = actor_row.to_actor()?;
    require_verified_active_admin(&fresh_actor, actor_row.email_verified_at.is_some())?;

    if patch.require_mfa_for_admins == Some(true) {
        let cred = user_totp_credentials::Model::find_for_user_for_share(tx, actor_row.id).await?;
        let has_active_mfa = actor_row.mfa_enabled_at.is_some()
            && cred
                .as_ref()
                .and_then(user_totp_credentials::Model::parsed_status)
                == Some(TotpStatus::Active);
        if !has_active_mfa {
            return Err(AppError::CallerMfaRequiredFirst);
        }
    }

    let row = email_ownership_policies::Model::ensure_and_lock_in_tx(tx).await?;
    let old_reset = row.require_email_ownership_for_password_reset;
    let old_event = row.require_email_ownership_for_event_emails;
    let old_mfa = row.require_mfa_for_admins;
    let new_reset = patch
        .require_email_ownership_for_password_reset
        .unwrap_or(old_reset);
    let new_event = patch
        .require_email_ownership_for_event_emails
        .unwrap_or(old_event);
    let new_mfa = patch.require_mfa_for_admins.unwrap_or(old_mfa);

    let reset_changed = old_reset != new_reset;
    let event_changed = old_event != new_event;
    let mfa_changed = old_mfa != new_mfa;

    if reset_changed || event_changed || mfa_changed {
        let changed_at = db_now(tx).await?;
        let mut am = row.into_active_model();
        am.require_email_ownership_for_password_reset = Set(new_reset);
        am.require_email_ownership_for_event_emails = Set(new_event);
        am.require_mfa_for_admins = Set(new_mfa);
        am.updated_by_user_id = Set(Some(fresh_actor.id));
        am.updated_at = Set(Some(changed_at));
        am.update(tx).await?;

        if reset_changed {
            email_ownership_policy_audits::Model::record_in_tx(
                tx,
                NewPolicyAudit {
                    actor_user_id: fresh_actor.id,
                    setting_key: SettingKey::RequireEmailOwnershipForPasswordReset,
                    old_value: old_reset,
                    new_value: new_reset,
                    created_at: changed_at,
                },
            )
            .await?;
        }
        if event_changed {
            email_ownership_policy_audits::Model::record_in_tx(
                tx,
                NewPolicyAudit {
                    actor_user_id: fresh_actor.id,
                    setting_key: SettingKey::RequireEmailOwnershipForEventEmails,
                    old_value: old_event,
                    new_value: new_event,
                    created_at: changed_at,
                },
            )
            .await?;
        }
        if mfa_changed {
            email_ownership_policy_audits::Model::record_in_tx(
                tx,
                NewPolicyAudit {
                    actor_user_id: fresh_actor.id,
                    setting_key: SettingKey::RequireMfaForAdmins,
                    old_value: old_mfa,
                    new_value: new_mfa,
                    created_at: changed_at,
                },
            )
            .await?;
        }
        admin_audit_logs::Model::record_in_tx(
            tx,
            fresh_actor.id,
            EMAIL_OWNERSHIP_POLICY_TARGET_PID,
            AuditPayload::PolicyEmailOwnershipUpdated {
                reset_change: reset_changed.then_some((old_reset, new_reset)),
                event_change: event_changed.then_some((old_event, new_event)),
                mfa_change: mfa_changed.then_some((old_mfa, new_mfa)),
            },
        )
        .await?;
    }

    build_admin_snapshot(tx).await
}

/// Update one or both global email ownership settings (`API-63`).
///
/// # Errors
/// See [`update_admin_settings_in_tx`].
pub async fn update_admin_settings(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    patch: PolicyPatch,
) -> Result<AdminPolicySnapshot, AppError> {
    if patch.require_email_ownership_for_password_reset.is_none()
        && patch.require_email_ownership_for_event_emails.is_none()
        && patch.require_mfa_for_admins.is_none()
    {
        return Err(AppError::validation(
            "body",
            "at_least_one_setting_required",
            "Cần cung cấp ít nhất một thiết lập để cập nhật.",
        ));
    }
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let snapshot = update_admin_settings_in_tx(&tx, actor.id, actor_tv, patch).await?;
    tx.commit().await?;

    tracing::info!(
        actor_pid = %actor.pid,
        require_email_ownership_for_password_reset = snapshot.require_email_ownership_for_password_reset,
        require_email_ownership_for_event_emails = snapshot.require_email_ownership_for_event_emails,
        require_mfa_for_admins = snapshot.require_mfa_for_admins,
        "email_ownership_policies_updated"
    );
    Ok(snapshot)
}
