//! Kiosk configuration, session lock/unlock (Argon2id PIN + cooldown), and masked lookup (`P3-F02`).

use chrono::{DateTime, Duration, FixedOffset, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, DbBackend, EntityTrait, FromQueryResult, QueryFilter,
    QuerySelect, Statement,
};
use uuid::Uuid;

use crate::{
    authz::{
        policies::{can_configure_kiosk, can_use_kiosk},
        AccountStatus, Actor, EventStaffRole, Role,
    },
    errors::AppError,
    extractors::listing::{fold_vn_search, parse_vn_search_patterns},
    models::{
        _entities::{event_kiosk_configs, event_staff_assignments, events, user_sessions, users},
        admin_audit_logs::{AuditPayload, Model as AdminAuditLog},
        event_check_ins::format_affiliation,
        event_kiosk_configs::{
            validate_auto_reset_seconds, validate_exit_pin, BadgeLayout,
            AUTO_RESET_DEFAULT_SECONDS, KIOSK_UNLOCK_COOLDOWN_SECONDS,
            KIOSK_UNLOCK_MAX_FAILED_ATTEMPTS,
        },
        event_participations::ParticipationType,
        event_tickets::check_in_pack_window_bounds,
        events::EventStatus,
    },
    services::{account_sessions, begin_locking_tx, email_notifications::mask_email, identity},
};

/// Authenticated actor, staff assignment, and target event resolved for a kiosk operation.
pub(crate) struct AuthorizedKioskCaller {
    pub event: events::Model,
    pub caller_row: users::Model,
    pub actor: Actor,
    pub staff_role: Option<EventStaffRole>,
}

/// Complete non-secret view model for a kiosk configuration + event timing metadata.
#[derive(Clone)]
pub struct KioskConfigSnapshot {
    pub event: events::Model,
    pub has_exit_pin: bool,
    pub pin_set_at: Option<DateTime<FixedOffset>>,
    pub auto_reset_seconds: i16,
    pub allow_manual_lookup: bool,
    pub allow_badge_print: bool,
    pub default_badge_layout: BadgeLayout,
    pub session_locked_to_event: bool,
    pub check_in_opens_at: DateTime<Utc>,
    pub check_in_closes_at: DateTime<Utc>,
    pub sync_closes_at: DateTime<Utc>,
}

/// Validated update payload for `PUT /api/v1/admin/events/{event_id}/kiosk/config`.
///
/// Intentionally omits `Debug` so raw `exit_pin` values never reach logs.
pub struct UpsertKioskConfigInput {
    pub exit_pin: Option<String>,
    pub auto_reset_seconds: i16,
    pub allow_manual_lookup: bool,
    pub allow_badge_print: bool,
    pub default_badge_layout: BadgeLayout,
}

/// Unlock credential submitted to `POST /api/v1/admin/events/{event_id}/kiosk/unlock`.
///
/// Intentionally omits `Debug` so raw PINs and passwords never reach logs.
pub enum KioskUnlockCredential {
    Pin(String),
    Password(String),
}

/// PII-minimized manual lookup row for `GET /api/v1/admin/events/{event_id}/kiosk/lookup`.
#[derive(Clone)]
pub struct KioskLookupEntry {
    pub participation_id: Uuid,
    pub name: String,
    pub masked_email: String,
    pub affiliation: Option<String>,
    pub ticket_last4: String,
    pub participation_type: String,
    pub checked_in_at: Option<DateTime<FixedOffset>>,
}

/// Outcome returned when locking the caller's session to a kiosk event.
#[derive(Debug, Clone)]
pub struct KioskLockOutcome {
    pub locked_event_id: Uuid,
    pub locked_at: DateTime<FixedOffset>,
}

#[derive(FromQueryResult)]
struct RawKioskLookupRow {
    participation_id: Uuid,
    name: String,
    email: String,
    job_title: Option<String>,
    company_name: Option<String>,
    ticket_code: String,
    participation_type: String,
    checked_in_at: Option<DateTime<FixedOffset>>,
}

fn ticket_last4(code: &str) -> String {
    let chars: Vec<char> = code.chars().collect();
    let start = chars.len().saturating_sub(4);
    chars[start..].iter().collect()
}

pub(crate) async fn authorize_kiosk_caller(
    db: &DatabaseConnection,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    require_config_role: bool,
) -> Result<AuthorizedKioskCaller, AppError> {
    match actor.status {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
    }

    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .one(db)
        .await?
        .ok_or(AppError::NotFound)?;

    if actor.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let caller_row = users::Entity::find_by_id(actor.id)
        .one(db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if caller_row.token_version != actor_token_version {
        return Err(AppError::Unauthorized);
    }
    match caller_row.account_status()? {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
    }

    let staff_row = event_staff_assignments::Entity::find()
        .filter(event_staff_assignments::Column::EventId.eq(event.id))
        .filter(event_staff_assignments::Column::UserId.eq(actor.id))
        .filter(event_staff_assignments::Column::Status.eq("active"))
        .filter(event_staff_assignments::Column::RevokedAt.is_null())
        .one(db)
        .await?;
    let staff_role = staff_row.map(|row| row.role_enum()).transpose()?;

    let fresh_actor = Actor {
        id: caller_row.id,
        pid: caller_row.pid,
        role: caller_row.role()?,
        status: caller_row.account_status()?,
    };
    let verified = caller_row.email_verified_at.is_some();
    let allowed = if require_config_role {
        can_configure_kiosk(&fresh_actor, verified, staff_role)
    } else {
        can_use_kiosk(&fresh_actor, verified, staff_role)
    };
    if !allowed {
        return Err(AppError::Forbidden);
    }

    Ok(AuthorizedKioskCaller {
        event,
        caller_row,
        actor: fresh_actor,
        staff_role,
    })
}

fn build_snapshot(
    event: events::Model,
    config: Option<&event_kiosk_configs::Model>,
    session_locked_event_id: Option<i64>,
) -> KioskConfigSnapshot {
    let (check_in_opens_at, check_in_closes_at, sync_closes_at) =
        check_in_pack_window_bounds(&event);
    let session_locked_to_event = session_locked_event_id == Some(event.id);
    match config {
        Some(cfg) => KioskConfigSnapshot {
            event,
            has_exit_pin: true,
            pin_set_at: Some(cfg.pin_set_at),
            auto_reset_seconds: cfg.auto_reset_seconds,
            allow_manual_lookup: cfg.allow_manual_lookup,
            allow_badge_print: cfg.allow_badge_print,
            default_badge_layout: cfg.badge_layout(),
            session_locked_to_event,
            check_in_opens_at,
            check_in_closes_at,
            sync_closes_at,
        },
        None => KioskConfigSnapshot {
            event,
            has_exit_pin: false,
            pin_set_at: None,
            auto_reset_seconds: AUTO_RESET_DEFAULT_SECONDS,
            allow_manual_lookup: true,
            allow_badge_print: true,
            default_badge_layout: BadgeLayout::A48up,
            session_locked_to_event,
            check_in_opens_at,
            check_in_closes_at,
            sync_closes_at,
        },
    }
}

/// Fetch non-secret Kiosk configuration and timing bounds for an event (`P3-F02-T03`).
///
/// # Errors
/// Returns `NotFound`, `Forbidden`, `Unauthorized`, or database errors.
pub async fn get_kiosk_config(
    db: &DatabaseConnection,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    session_locked_event_id: Option<i64>,
) -> Result<KioskConfigSnapshot, AppError> {
    let ctx = authorize_kiosk_caller(db, actor, actor_token_version, event_pid, false).await?;
    let config = event_kiosk_configs::Model::find_by_event_id(db, ctx.event.id).await?;
    Ok(build_snapshot(
        ctx.event,
        config.as_ref(),
        session_locked_event_id,
    ))
}

/// Configure kiosk behavior and hash a 6-8 digit Argon2id exit PIN (`P3-F02-T03`).
///
/// # Errors
/// Returns `Forbidden`, `NotFound`, `ValidationFailed`, or database errors.
pub async fn upsert_kiosk_config(
    db: &DatabaseConnection,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    input: UpsertKioskConfigInput,
    session_locked_event_id: Option<i64>,
) -> Result<KioskConfigSnapshot, AppError> {
    if session_locked_event_id.is_some() {
        return Err(AppError::KioskSessionLocked);
    }

    let ctx = authorize_kiosk_caller(db, actor, actor_token_version, event_pid, true).await?;
    let auto_reset_seconds = validate_auto_reset_seconds(input.auto_reset_seconds)?;
    let validated_pin = input
        .exit_pin
        .as_deref()
        .map(validate_exit_pin)
        .transpose()?;

    let existing_unlocked = event_kiosk_configs::Model::find_by_event_id(db, ctx.event.id).await?;
    if existing_unlocked.is_none() && validated_pin.is_none() {
        return Err(AppError::validation(
            "exit_pin",
            "required",
            "Set a 6 to 8 digit kiosk exit PIN before saving kiosk configuration.",
        ));
    }

    let new_pin_hash = match validated_pin {
        Some(pin) => Some(identity::hash_blocking(pin).await?),
        None => None,
    };
    let pin_updated = new_pin_hash.is_some();

    let tx = begin_locking_tx(db).await?;
    events::Entity::find_by_id(ctx.event.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let existing = event_kiosk_configs::Entity::find()
        .filter(event_kiosk_configs::Column::EventId.eq(ctx.event.id))
        .lock_exclusive()
        .one(&tx)
        .await?;

    let now = Utc::now().fixed_offset();
    let saved = match existing {
        Some(row) => {
            let mut am: event_kiosk_configs::ActiveModel = row.into();
            if let Some(hash) = new_pin_hash {
                am.exit_pin_hash = Set(hash);
                am.pin_set_at = Set(now);
            }
            am.auto_reset_seconds = Set(auto_reset_seconds);
            am.allow_manual_lookup = Set(input.allow_manual_lookup);
            am.allow_badge_print = Set(input.allow_badge_print);
            am.default_badge_layout = Set(input.default_badge_layout.as_str().to_string());
            am.updated_by = Set(ctx.actor.id);
            am.updated_at = Set(now);
            am.update(&tx).await?
        }
        None => {
            let hash = new_pin_hash.ok_or_else(|| {
                AppError::validation(
                    "exit_pin",
                    "required",
                    "Set a 6 to 8 digit kiosk exit PIN before saving kiosk configuration.",
                )
            })?;
            event_kiosk_configs::ActiveModel {
                event_id: Set(ctx.event.id),
                exit_pin_hash: Set(hash),
                pin_set_at: Set(now),
                auto_reset_seconds: Set(auto_reset_seconds),
                allow_manual_lookup: Set(input.allow_manual_lookup),
                allow_badge_print: Set(input.allow_badge_print),
                default_badge_layout: Set(input.default_badge_layout.as_str().to_string()),
                updated_by: Set(ctx.actor.id),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(&tx)
            .await?
        }
    };

    AdminAuditLog::record_in_tx(
        &tx,
        ctx.actor.id,
        ctx.event.pid,
        AuditPayload::KioskConfigUpdated {
            event_pid: ctx.event.pid,
            pin_updated,
            auto_reset_seconds: saved.auto_reset_seconds,
            allow_manual_lookup: saved.allow_manual_lookup,
            allow_badge_print: saved.allow_badge_print,
            default_badge_layout: saved.default_badge_layout.clone(),
        },
    )
    .await?;

    tx.commit().await?;
    Ok(build_snapshot(
        ctx.event,
        Some(&saved),
        session_locked_event_id,
    ))
}

/// Server-lock the caller's session (`user_sessions.kiosk_locked_event_id`) to `event_pid` (`P3-F02-T03`).
///
/// # Errors
/// Returns `EventNotOpenForKiosk` for draft/cancelled events, `ValidationFailed` when no PIN is configured,
/// `KioskSessionLocked` if already locked to a different event, `Forbidden`, or DB errors.
pub async fn lock_kiosk_session(
    db: &DatabaseConnection,
    actor: &Actor,
    actor_token_version: i32,
    session_id: i64,
    event_pid: Uuid,
) -> Result<KioskLockOutcome, AppError> {
    let ctx = authorize_kiosk_caller(db, actor, actor_token_version, event_pid, false).await?;

    if matches!(
        ctx.event.status_enum()?,
        EventStatus::Draft | EventStatus::Cancelled
    ) {
        return Err(AppError::EventNotOpenForKiosk);
    }

    if event_kiosk_configs::Model::find_by_event_id(db, ctx.event.id)
        .await?
        .is_none()
    {
        return Err(AppError::validation(
            "kiosk",
            "kiosk_not_configured",
            "Configure a 6 to 8 digit kiosk exit PIN before locking this device.",
        ));
    }

    let tx = begin_locking_tx(db).await?;
    // INV-8: a kiosk-locked session is never grouped. The session's group and member row are
    // locked before the session (ADR-multi-account 3.8), after the users row the audit row below
    // references.
    account_sessions::lock_referenced_users_in_tx(&tx, &[ctx.actor.id]).await?;
    let was_member = account_sessions::refuse_grouped_kiosk_lock_in_tx(&tx, session_id).await?;
    let session = user_sessions::Entity::find_by_id(session_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !was_member {
        account_sessions::refuse_adopted_kiosk_lock_in_tx(&tx, session_id).await?;
    }

    let now_utc = Utc::now();
    if session.revoked_at.is_some()
        || session.expires_at.to_utc() <= now_utc
        || session.user_id != ctx.actor.id
    {
        return Err(AppError::Unauthorized);
    }

    if let Some(existing_event_id) = session.kiosk_locked_event_id {
        if existing_event_id != ctx.event.id {
            return Err(AppError::KioskSessionLocked);
        }
    }

    let locked_at = session
        .kiosk_locked_at
        .unwrap_or_else(|| now_utc.fixed_offset());
    let session_pid = session.pid;
    let was_locked_same = session.kiosk_locked_event_id == Some(ctx.event.id);

    let mut am: user_sessions::ActiveModel = session.into();
    am.kiosk_locked_event_id = Set(Some(ctx.event.id));
    am.kiosk_locked_at = Set(Some(locked_at));
    am.kiosk_unlock_failed_attempts = Set(0);
    am.kiosk_unlock_locked_until = Set(None);
    am.update(&tx).await?;

    if !was_locked_same {
        AdminAuditLog::record_in_tx(
            &tx,
            ctx.actor.id,
            ctx.event.pid,
            AuditPayload::KioskSessionLocked {
                event_pid: ctx.event.pid,
                session_pid,
            },
        )
        .await?;
    }

    tx.commit().await?;
    Ok(KioskLockOutcome {
        locked_event_id: ctx.event.pid,
        locked_at,
    })
}

fn remaining_cooldown_seconds(
    locked_until: Option<DateTime<FixedOffset>>,
    now: DateTime<Utc>,
) -> Option<u64> {
    let until = locked_until?.to_utc();
    if until > now {
        Some(u64::try_from((until - now).num_seconds().max(1)).unwrap_or(1))
    } else {
        None
    }
}

/// Unlock the caller's kiosk-locked session via exit PIN or fallback account password (`P3-F02-T03`).
///
/// Tracks failed attempts per session (`user_sessions.kiosk_unlock_failed_attempts`) with a
/// 5-minute cooldown (`429 kiosk_unlock_cooldown`) upon 5 failed verifications.
///
/// # Errors
/// Returns `InvalidKioskPin`, `InvalidCredentials`, `PasswordNotSet`, `KioskUnlockCooldown`,
/// `KioskSessionLocked` (wrong event), `Forbidden`, or DB errors.
pub async fn unlock_kiosk_session(
    db: &DatabaseConnection,
    actor: &Actor,
    actor_token_version: i32,
    session_id: i64,
    event_pid: Uuid,
    credential: KioskUnlockCredential,
) -> Result<(), AppError> {
    let ctx = authorize_kiosk_caller(db, actor, actor_token_version, event_pid, false).await?;

    let pre_session = user_sessions::Entity::find_by_id(session_id)
        .one(db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    let now_utc = Utc::now();
    if pre_session.revoked_at.is_some()
        || pre_session.expires_at.to_utc() <= now_utc
        || pre_session.user_id != ctx.actor.id
    {
        return Err(AppError::Unauthorized);
    }

    if let Some(locked_id) = pre_session.kiosk_locked_event_id {
        if locked_id != ctx.event.id {
            return Err(AppError::KioskSessionLocked);
        }
    }

    if let Some(retry_after_seconds) =
        remaining_cooldown_seconds(pre_session.kiosk_unlock_locked_until, now_utc)
    {
        return Err(AppError::KioskUnlockCooldown {
            retry_after_seconds,
        });
    }

    let (unlock_method, verified, failure_err) = match credential {
        KioskUnlockCredential::Pin(raw_pin) => {
            let pin = validate_exit_pin(&raw_pin)?;
            let config = event_kiosk_configs::Model::find_by_event_id(db, ctx.event.id).await?;
            let ok = match config {
                Some(cfg) => identity::verify_blocking(pin, cfg.exit_pin_hash).await?,
                None => false,
            };
            ("pin", ok, AppError::InvalidKioskPin)
        }
        KioskUnlockCredential::Password(password) => {
            if password.is_empty() || password.len() > 128 {
                return Err(AppError::validation(
                    "password",
                    "length",
                    "Password must be between 1 and 128 characters.",
                ));
            }
            let Some(ref pw_hash) = ctx.caller_row.password else {
                return Err(AppError::PasswordNotSet);
            };
            let ok = identity::verify_blocking(password, pw_hash.clone()).await?;
            ("password", ok, AppError::InvalidCredentials)
        }
    };

    let tx = begin_locking_tx(db).await?;
    let session = user_sessions::Entity::find_by_id(session_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;

    let tx_now = Utc::now();
    if session.revoked_at.is_some()
        || session.expires_at.to_utc() <= tx_now
        || session.user_id != ctx.actor.id
    {
        return Err(AppError::Unauthorized);
    }
    if let Some(locked_id) = session.kiosk_locked_event_id {
        if locked_id != ctx.event.id {
            return Err(AppError::KioskSessionLocked);
        }
    }
    if let Some(retry_after_seconds) =
        remaining_cooldown_seconds(session.kiosk_unlock_locked_until, tx_now)
    {
        return Err(AppError::KioskUnlockCooldown {
            retry_after_seconds,
        });
    }

    let session_pid = session.pid;
    let was_locked = session.kiosk_locked_event_id.is_some();

    if verified {
        let mut am: user_sessions::ActiveModel = session.into();
        am.kiosk_locked_event_id = Set(None);
        am.kiosk_locked_at = Set(None);
        am.kiosk_unlock_failed_attempts = Set(0);
        am.kiosk_unlock_locked_until = Set(None);
        am.update(&tx).await?;

        if was_locked {
            AdminAuditLog::record_in_tx(
                &tx,
                ctx.actor.id,
                ctx.event.pid,
                AuditPayload::KioskSessionUnlocked {
                    event_pid: ctx.event.pid,
                    session_pid,
                    unlock_method,
                },
            )
            .await?;
        }
        tx.commit().await?;
        Ok(())
    } else {
        // Clear any expired cooldown counter cleanly before counting the new failure.
        let prior_attempts = if session
            .kiosk_unlock_locked_until
            .is_some_and(|until| until.to_utc() <= tx_now)
        {
            0
        } else {
            session.kiosk_unlock_failed_attempts
        };
        let next_attempts = prior_attempts.saturating_add(1);
        let hit_cooldown = next_attempts >= KIOSK_UNLOCK_MAX_FAILED_ATTEMPTS;

        let mut am: user_sessions::ActiveModel = session.into();
        if hit_cooldown {
            am.kiosk_unlock_failed_attempts = Set(0);
            am.kiosk_unlock_locked_until = Set(Some(
                (tx_now + Duration::seconds(KIOSK_UNLOCK_COOLDOWN_SECONDS)).fixed_offset(),
            ));
        } else {
            am.kiosk_unlock_failed_attempts = Set(next_attempts);
            am.kiosk_unlock_locked_until = Set(None);
        }
        am.update(&tx).await?;
        tx.commit().await?;

        if hit_cooldown {
            Err(AppError::KioskUnlockCooldown {
                retry_after_seconds: u64::try_from(KIOSK_UNLOCK_COOLDOWN_SECONDS).unwrap_or(300),
            })
        } else {
            Err(failure_err)
        }
    }
}

/// PII-minimized manual lookup for kiosk mode (`P3-F02-T03`).
///
/// Requires `>= 3` characters after Unicode folding, respects `allow_manual_lookup`, limits
/// results to 5 eligible rows, masks emails via `mask_email`, and never searches emails by `LIKE`.
///
/// # Errors
/// Returns `KioskManualLookupDisabled`, `ValidationFailed`, `Forbidden`, `NotFound`, or DB errors.
pub async fn kiosk_masked_lookup(
    db: &DatabaseConnection,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    raw_q: &str,
) -> Result<Vec<KioskLookupEntry>, AppError> {
    let ctx = authorize_kiosk_caller(db, actor, actor_token_version, event_pid, false).await?;

    if let Some(cfg) = event_kiosk_configs::Model::find_by_event_id(db, ctx.event.id).await? {
        if !cfg.allow_manual_lookup {
            return Err(AppError::KioskManualLookupDisabled);
        }
    }

    let trimmed = raw_q.trim();
    if fold_vn_search(trimmed).trim().chars().count() < 3 {
        return Err(AppError::validation(
            "q",
            "min_length",
            "Enter at least 3 characters to look up a guest.",
        ));
    }
    let (folded_pattern, _) = parse_vn_search_patterns(trimmed)?;

    let rows = RawKioskLookupRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r"SELECT ep.pid AS participation_id,
                 u.name,
                 u.email,
                 u.job_title,
                 u.company_name,
                 t.ticket_code,
                 ep.participation_type,
                 c.checked_in_at
            FROM event_participations ep
            JOIN users u ON u.id = ep.user_id
            JOIN event_tickets t ON t.participation_id = ep.id
            LEFT JOIN event_check_ins c
                   ON c.event_id = ep.event_id AND c.user_id = ep.user_id
           WHERE ep.event_id = $1
             AND u.status = 'active'
             AND t.status = 'active'
             AND t.invalidated_at IS NULL
             AND (
               (ep.participation_type = 'attendee' AND ep.status = 'registered')
               OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
             )
             AND (
               public.f_vn_fold(u.name) LIKE $2 ESCAPE chr(92)
               OR lower(u.email) = lower($3)
             )
           ORDER BY u.name ASC, ep.id DESC
           LIMIT 5",
        [ctx.event.id.into(), folded_pattern.into(), trimmed.into()],
    ))
    .all(db)
    .await?;

    rows.into_iter()
        .map(|row| {
            let role: ParticipationType = row.participation_type.parse()?;
            Ok(KioskLookupEntry {
                participation_id: row.participation_id,
                name: row.name,
                masked_email: mask_email(&row.email),
                affiliation: format_affiliation(
                    row.job_title.as_deref(),
                    row.company_name.as_deref(),
                ),
                ticket_last4: ticket_last4(&row.ticket_code),
                participation_type: role.as_str().to_string(),
                checked_in_at: row.checked_in_at,
            })
        })
        .collect()
}

/// Optional helper to compute clean masked fallback email display cleanly without leaking raw domain internals.
#[allow(dead_code)]
pub(crate) fn safe_check_in_staff_check(staff_role: Option<EventStaffRole>, role: Role) -> bool {
    role == Role::Admin || staff_role.is_some()
}
