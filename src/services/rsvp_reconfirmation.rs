//! Core RSVP reconfirmation workflow (`P1-F04`):
//! - Scanner-safe read-only token inspection (zero DB mutation, zero PII).
//! - Explicit confirm & release actions via signed HMAC token or authenticated session (`BL-06`).
//! - Strict global lock order (`events FOR UPDATE` -> `event_participations FOR UPDATE` ->
//!   `attendee_applications FOR UPDATE` -> `users FOR SHARE`), check-in protection, durable
//!   `event_tickets` invalidation, and atomic `events.registered_count` decrement.
//! - Opt-in deadline auto-release sweep (`release_expired_batch`) gated strictly on
//!   `rsvp_reconfirmation_auto_release_enabled = TRUE`.

use std::{collections::HashSet, str::FromStr, sync::Arc};

use chrono::{DateTime, Duration, Utc};
use loco_rs::{app::AppContext, bgworker::BackgroundWorker};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseBackend, DatabaseTransaction, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, Statement,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    models::{
        _entities::{event_participations, events, users},
        admin_audit_logs::{self, AuditPayload},
        attendee_applications::Model as AttendeeAppModel,
        email_notifications::{
            self, rsvp_reconfirmation_auto_released_recipient_dedupe_key,
            TYPE_RSVP_RECONFIRMATION_AUTO_RELEASED,
        },
        event_check_ins,
        event_participations::{
            CancelledBy, Model as ParticipationModel, ParticipationType, ReconfirmationStatus,
            RegistrationStatus,
        },
        event_tickets,
        events::{EventStatus, LocationType, Model as EventModel},
        outbox_events,
    },
    services::{
        analytics::CommunityImpactCache, begin_locking_tx, realtime, rsvp_reconfirmation_tokens,
    },
    settings::AppSettings,
    workers::send_email_notification::{SendEmailArgs, SendEmailNotificationWorker},
};

pub const MIN_LEAD_HOURS: i32 = 12;
pub const MAX_LEAD_HOURS: i32 = 168;
pub const DEFAULT_LEAD_HOURS: i32 = 48;
pub const MIN_DEADLINE_HOURS: i32 = 2;
pub const MAX_DEADLINE_HOURS: i32 = 48;
pub const MIN_RESPONSE_WINDOW_HOURS: i32 = 12;

pub const RELEASE_REASON_SELF: &str = "Released via RSVP reconfirmation";
pub const RELEASE_REASON_AUTO: &str = "Auto-released after RSVP reconfirmation deadline";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ReconfirmationAction {
    Confirm,
    Release,
}

impl ReconfirmationAction {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::Release => "release",
        }
    }
}

impl FromStr for ReconfirmationAction {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "confirm" => Ok(Self::Confirm),
            "release" => Ok(Self::Release),
            _ => Err(AppError::validation(
                "action",
                "invalid_reconfirmation_action",
                "Action must be 'confirm' or 'release'.",
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct InspectOutcome {
    pub event_id: Uuid,
    pub event_title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub timezone: String,
    pub location_type: LocationType,
    pub venue_name: Option<String>,
    pub reconfirmation_status: ReconfirmationStatus,
    pub participation_status: String,
    pub can_confirm: bool,
    pub can_release: bool,
    pub auto_release_enabled: bool,
    pub auto_release_deadline_at: Option<DateTime<Utc>>,
    pub has_checked_in: bool,
}

#[derive(Debug, Clone)]
pub struct ActionOutcome {
    pub reconfirmation_status: ReconfirmationStatus,
    pub participation_status: String,
    pub ticket_invalidated: bool,
    pub event_id: Uuid,
    pub event_title: String,
    pub already_applied: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReleaseExpiredSummary {
    pub events_processed: u64,
    pub released_count: u64,
    pub skipped_checked_in_count: u64,
}

/// UTC instant when RSVP reconfirmation prompts open for `event`.
#[must_use]
pub fn reconfirmation_open_at_utc(event: &EventModel) -> DateTime<Utc> {
    event.starts_at.to_utc() - Duration::hours(i64::from(event.rsvp_reconfirmation_lead_hours))
}

/// UTC deadline after which non-responders become eligible for opt-in auto-release, if enabled.
#[must_use]
pub fn auto_release_deadline_at_utc(event: &EventModel) -> Option<DateTime<Utc>> {
    if !event.rsvp_reconfirmation_auto_release_enabled {
        return None;
    }
    event
        .rsvp_reconfirmation_deadline_hours
        .map(|h| event.starts_at.to_utc() - Duration::hours(i64::from(h)))
}

/// Whether `event` is currently published, pre-start, and inside its reconfirmation lead window.
#[must_use]
pub fn is_reconfirmation_window_open_at(event: &EventModel, now: DateTime<Utc>) -> bool {
    event.rsvp_reconfirmation_enabled
        && event.status == EventStatus::Published.as_str()
        && now >= reconfirmation_open_at_utc(event)
        && now < event.starts_at.to_utc()
}

/// Validate event RSVP reconfirmation configuration fields against DB constraints and business rules.
///
/// # Errors
/// Returns `AppError::ValidationFailed` if lead/deadline bounds or auto-release pairing are invalid.
pub fn validate_reconfirmation_policy(
    lead_hours: i32,
    auto_release_enabled: bool,
    deadline_hours: Option<i32>,
) -> Result<(), AppError> {
    if !(MIN_LEAD_HOURS..=MAX_LEAD_HOURS).contains(&lead_hours) {
        return Err(AppError::validation_with_params(
            "rsvp_reconfirmation_lead_hours",
            "range",
            &format!(
                "Reconfirmation lead hours must be between {MIN_LEAD_HOURS} and {MAX_LEAD_HOURS}."
            ),
            serde_json::json!({ "min": MIN_LEAD_HOURS, "max": MAX_LEAD_HOURS }),
        ));
    }
    if auto_release_enabled && deadline_hours.is_none() {
        return Err(AppError::validation(
            "rsvp_reconfirmation_deadline_hours",
            "required",
            "A release deadline cutoff is required when auto-release is enabled.",
        ));
    }
    if let Some(deadline) = deadline_hours {
        if !(MIN_DEADLINE_HOURS..=MAX_DEADLINE_HOURS).contains(&deadline) {
            return Err(AppError::validation_with_params(
                "rsvp_reconfirmation_deadline_hours",
                "range",
                &format!(
                    "Auto-release deadline must be between {MIN_DEADLINE_HOURS} and {MAX_DEADLINE_HOURS} hours before event start."
                ),
                serde_json::json!({ "min": MIN_DEADLINE_HOURS, "max": MAX_DEADLINE_HOURS }),
            ));
        }
        if deadline > lead_hours - MIN_RESPONSE_WINDOW_HOURS {
            return Err(AppError::validation_with_params(
                "rsvp_reconfirmation_deadline_hours",
                "deadline_too_close",
                &format!(
                    "Auto-release deadline must leave at least {MIN_RESPONSE_WINDOW_HOURS} hours between reconfirmation dispatch and cutoff."
                ),
                serde_json::json!({
                    "min_response_window_hours": MIN_RESPONSE_WINDOW_HOURS,
                    "max_deadline_hours": (lead_hours - MIN_RESPONSE_WINDOW_HOURS).max(0),
                }),
            ));
        }
    }
    Ok(())
}

/// Verify whether policy tightening (`auto_release_enabled` newly enabled or deadline moved earlier)
/// must be rejected because reconfirmation prompts were already dispatched for this schedule revision.
pub async fn ensure_policy_change_unlocked<C: ConnectionTrait>(
    db: &C,
    old_event: &EventModel,
    new_auto_release_enabled: bool,
    new_deadline_hours: Option<i32>,
    schedule_revision_reset: bool,
) -> Result<(), AppError> {
    if schedule_revision_reset {
        return Ok(());
    }
    let tightening = new_auto_release_enabled
        && (!old_event.rsvp_reconfirmation_auto_release_enabled
            || new_deadline_hours > old_event.rsvp_reconfirmation_deadline_hours);
    if !tightening {
        return Ok(());
    }
    let already_dispatched = outbox_events::find_rsvp_reconfirmation_sent_at(
        db,
        old_event.id,
        old_event.schedule_revision,
    )
    .await?
    .is_some();
    if already_dispatched {
        return Err(AppError::ReconfirmationPolicyLocked);
    }
    Ok(())
}

/// Reset active attendee reconfirmation states on material schedule change so attendees can
/// reconfirm against the rescheduled date/location under the new `schedule_revision`.
pub async fn reset_active_reconfirmations_on_schedule_change<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<(), AppError> {
    db.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"UPDATE event_participations
             SET reconfirmation_status = 'not_requested',
                 reconfirmation_requested_at = NULL,
                 reconfirmation_responded_at = NULL,
                 updated_at = now()
           WHERE event_id = $1::bigint
             AND participation_type = 'attendee'
             AND status = 'registered'
             AND reconfirmation_status IN ('pending', 'confirmed')",
        vec![event_id.into()],
    ))
    .await?;
    Ok(())
}

/// Inspect a signed RSVP reconfirmation token without mutating any state or exposing PII.
///
/// # Errors
/// Returns uniform [`AppError::InvalidToken`] on invalid/expired/mismatched tokens.
pub async fn inspect_token(ctx: &AppContext, raw_token: &str) -> Result<InspectOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let secret = settings.notifications.unsubscribe_token_secret.expose();
    let now = Utc::now();
    let claims = rsvp_reconfirmation_tokens::verify(secret, raw_token, now.timestamp())?;

    let event = EventModel::find_by_pid(&ctx.db, claims.event_pid)
        .await?
        .ok_or(AppError::InvalidToken)?;
    if event.schedule_revision != claims.schedule_revision {
        return Err(AppError::InvalidToken);
    }

    let part = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(claims.participation_pid))
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .one(&ctx.db)
        .await?
        .ok_or(AppError::InvalidToken)?;

    let has_checked_in =
        event_check_ins::Model::exists_for_event_user(&ctx.db, event.id, part.user_id).await?;
    let event_status = event.status_enum()?;
    let reg_status = part.registration_status_enum()?;
    let reconf_status = part.reconfirmation_status_enum()?;
    let window_open = event_status == EventStatus::Published && now < event.starts_at.to_utc();
    let is_registered = reg_status == RegistrationStatus::Registered;

    let can_confirm =
        window_open && is_registered && reconf_status != ReconfirmationStatus::Confirmed;
    let can_release = window_open && is_registered && !has_checked_in;

    let location_type = event.location_type_enum()?;
    let venue_name = if matches!(location_type, LocationType::InPerson | LocationType::Hybrid) {
        event.venue_name.clone()
    } else {
        None
    };

    Ok(InspectOutcome {
        event_id: event.pid,
        event_title: event.title.clone(),
        starts_at: event.starts_at.to_utc(),
        ends_at: event.ends_at.to_utc(),
        timezone: event.timezone.clone(),
        location_type,
        venue_name,
        reconfirmation_status: reconf_status,
        participation_status: part.status,
        can_confirm,
        can_release,
        auto_release_enabled: event.rsvp_reconfirmation_auto_release_enabled,
        auto_release_deadline_at: auto_release_deadline_at_utc(&event),
        has_checked_in,
    })
}

/// Apply an explicit `confirm` or `release` action via signed email HMAC token.
pub async fn respond_with_token(
    ctx: &AppContext,
    raw_token: &str,
    action: ReconfirmationAction,
) -> Result<ActionOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let secret = settings.notifications.unsubscribe_token_secret.expose();
    let now_utc = Utc::now();
    let claims = rsvp_reconfirmation_tokens::verify(secret, raw_token, now_utc.timestamp())?;

    let unlocked_event = EventModel::find_by_pid(&ctx.db, claims.event_pid)
        .await?
        .ok_or(AppError::InvalidToken)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    // Global lock order: events FOR UPDATE -> event_participations FOR UPDATE ->
    // attendee_applications FOR UPDATE -> users FOR SHARE.
    let mut event = events::Entity::find_by_id(unlocked_event.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::InvalidToken)?;
    if event.schedule_revision != claims.schedule_revision {
        return Err(AppError::InvalidToken);
    }

    let part = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(claims.participation_pid))
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::InvalidToken)?;

    let _app = AttendeeAppModel::find_by_participation_id_for_update(&tx, part.id).await?;
    let _user = users::Model::find_by_id_for_share(&tx, part.user_id).await?;

    let part_user_id = part.user_id;
    let event_pid = event.pid;
    let outcome =
        apply_reconfirmation_action_in_tx(&tx, &mut event, part, action, false, now_utc).await?;
    tx.commit().await?;
    if !outcome.already_applied {
        let released = action == ReconfirmationAction::Release;
        if released {
            if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
                cache.invalidate().await;
            }
        }
        realtime::notify_registration_changed(ctx, event_pid, &[part_user_id], released, released);
    }
    if action == ReconfirmationAction::Release && !outcome.already_applied {
        if let Err(err) =
            crate::services::chatops::triggers::on_seat_released(ctx, unlocked_event.id).await
        {
            tracing::warn!(
                event_id = unlocked_event.id,
                error = %err,
                "failed to evaluate ChatOps seat release trigger"
            );
        }
    }
    Ok(outcome)
}

/// Apply an explicit `confirm` or `release` action for the authenticated participation owner (`BL-06`).
pub async fn respond_as_owner(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
    action: ReconfirmationAction,
) -> Result<ActionOutcome, AppError> {
    let reg_pid = Uuid::parse_str(registration_pid).map_err(|_| AppError::NotFound)?;
    let owned = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(reg_pid))
        .one(&ctx.db)
        .await?
        .filter(|p| {
            policies::can_cancel_own_participation(actor.id, p.user_id)
                && p.participation_type == ParticipationType::Attendee.as_str()
        })
        .ok_or(AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    // Global lock order: events FOR UPDATE -> event_participations FOR UPDATE ->
    // attendee_applications FOR UPDATE -> users FOR SHARE.
    let mut event = events::Entity::find_by_id(owned.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;

    let part = ParticipationModel::find_by_id_for_update(&tx, owned.id)
        .await?
        .filter(|p| {
            policies::can_cancel_own_participation(actor.id, p.user_id)
                && p.participation_type == ParticipationType::Attendee.as_str()
        })
        .ok_or(AppError::NotFound)?;

    let _app = AttendeeAppModel::find_by_participation_id_for_update(&tx, part.id).await?;
    let _user = users::Model::find_by_id_for_share(&tx, part.user_id).await?;

    let part_user_id = part.user_id;
    let event_pid = event.pid;
    let now_utc = Utc::now();
    let outcome =
        apply_reconfirmation_action_in_tx(&tx, &mut event, part, action, true, now_utc).await?;
    tx.commit().await?;
    if !outcome.already_applied {
        let released = action == ReconfirmationAction::Release;
        if released {
            if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
                cache.invalidate().await;
            }
        }
        realtime::notify_registration_changed(ctx, event_pid, &[part_user_id], released, released);
    }
    if action == ReconfirmationAction::Release && !outcome.already_applied {
        if let Err(err) =
            crate::services::chatops::triggers::on_seat_released(ctx, owned.event_id).await
        {
            tracing::warn!(
                event_id = owned.event_id,
                error = %err,
                "failed to evaluate ChatOps seat release trigger"
            );
        }
    }
    Ok(outcome)
}

async fn apply_reconfirmation_action_in_tx(
    tx: &DatabaseTransaction,
    event: &mut EventModel,
    part: ParticipationModel,
    action: ReconfirmationAction,
    require_open_window: bool,
    now_utc: DateTime<Utc>,
) -> Result<ActionOutcome, AppError> {
    let event_status = event.status_enum()?;
    let reg_status = part.registration_status_enum()?;
    let reconf_status = part.reconfirmation_status_enum()?;

    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    if event_status != EventStatus::Published || now_utc >= event.starts_at.to_utc() {
        return Err(AppError::ReconfirmationWindowClosed);
    }

    match reg_status {
        RegistrationStatus::Cancelled => {
            return match action {
                ReconfirmationAction::Confirm => Err(AppError::SeatAlreadyReleased),
                ReconfirmationAction::Release => {
                    let ticket_invalidated =
                        event_tickets::Model::find_by_participation_id(tx, part.id)
                            .await?
                            .is_some_and(|t| !t.is_active());
                    Ok(ActionOutcome {
                        reconfirmation_status: if matches!(
                            reconf_status,
                            ReconfirmationStatus::Released | ReconfirmationStatus::AutoReleased
                        ) {
                            reconf_status
                        } else {
                            ReconfirmationStatus::Released
                        },
                        participation_status: part.status,
                        ticket_invalidated,
                        event_id: event.pid,
                        event_title: event.title.clone(),
                        already_applied: true,
                    })
                }
            };
        }
        RegistrationStatus::Pending
        | RegistrationStatus::Rejected
        | RegistrationStatus::Revoked => {
            return Err(AppError::RegistrationNotActive {
                status: Some(part.status),
            });
        }
        RegistrationStatus::Registered => {}
    }

    if require_open_window
        && reconf_status == ReconfirmationStatus::NotRequested
        && !is_reconfirmation_window_open_at(event, now_utc)
    {
        return Err(AppError::ReconfirmationNotOpen);
    }

    let now_fixed = now_utc.fixed_offset();
    match action {
        ReconfirmationAction::Confirm => {
            if reconf_status == ReconfirmationStatus::Confirmed {
                return Ok(ActionOutcome {
                    reconfirmation_status: ReconfirmationStatus::Confirmed,
                    participation_status: part.status,
                    ticket_invalidated: false,
                    event_id: event.pid,
                    event_title: event.title.clone(),
                    already_applied: true,
                });
            }
            let updated =
                ParticipationModel::guarded_confirm_reconfirmation(tx, part.id, now_fixed).await?;
            Ok(ActionOutcome {
                reconfirmation_status: updated.reconfirmation_status_enum()?,
                participation_status: updated.status,
                ticket_invalidated: false,
                event_id: event.pid,
                event_title: event.title.clone(),
                already_applied: false,
            })
        }
        ReconfirmationAction::Release => {
            if event_check_ins::Model::exists_for_event_user(tx, event.id, part.user_id).await? {
                return Err(AppError::AttendeeAlreadyCheckedIn);
            }
            let updated = ParticipationModel::guarded_release_attendee(
                tx,
                part.id,
                ReconfirmationStatus::Released,
                CancelledBy::User,
                RELEASE_REASON_SELF,
                now_utc,
            )
            .await?;
            let invalidated_rows = event_tickets::Model::invalidate_for_participations_in_tx(
                tx,
                &[part.id],
                Some(part.user_id),
                Some("rsvp_reconfirmation_released"),
                now_fixed,
            )
            .await?;
            let ticket_invalidated = if invalidated_rows > 0 {
                true
            } else {
                event_tickets::Model::find_by_participation_id(tx, part.id)
                    .await?
                    .is_some_and(|t| !t.is_active())
            };
            EventModel::drop_registered_count(tx, event.id).await?;
            event.registered_count -= 1;

            Ok(ActionOutcome {
                reconfirmation_status: updated.reconfirmation_status_enum()?,
                participation_status: updated.status,
                ticket_invalidated,
                event_id: event.pid,
                event_title: event.title.clone(),
                already_applied: false,
            })
        }
    }
}

/// Sweep opt-in events (`rsvp_reconfirmation_auto_release_enabled = TRUE`) whose cutoff has passed
/// and atomically auto-release non-responders who are not checked in.
pub async fn release_expired_batch(ctx: &AppContext) -> Result<ReleaseExpiredSummary, AppError> {
    let candidate_ids: Vec<i64> = ctx
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"SELECT id
  FROM events
 WHERE status = 'published'
   AND rsvp_reconfirmation_enabled = TRUE
   AND rsvp_reconfirmation_auto_release_enabled = TRUE
   AND rsvp_reconfirmation_deadline_hours IS NOT NULL
   AND starts_at > now()
   AND now() >= starts_at - make_interval(hours => rsvp_reconfirmation_deadline_hours)
 ORDER BY starts_at ASC, id ASC
 LIMIT 100",
            vec![],
        ))
        .await?
        .into_iter()
        .map(|row| row.try_get::<i64>("", "id"))
        .collect::<Result<Vec<_>, _>>()?;

    let mut summary = ReleaseExpiredSummary::default();
    for event_id in candidate_ids {
        let (event_released, event_skipped, email_ids, event_pid, mut released_user_ids) =
            release_expired_for_event(&ctx.db, event_id).await?;
        if event_released > 0 || event_skipped > 0 {
            summary.events_processed += 1;
            summary.released_count += event_released;
            summary.skipped_checked_in_count += event_skipped;
        }
        for email_id in email_ids {
            if let Err(err) = SendEmailNotificationWorker::perform_later(
                ctx,
                SendEmailArgs {
                    email_notification_id: email_id,
                },
            )
            .await
            {
                tracing::warn!(
                    email_notification_id = email_id,
                    error = %err,
                    "failed to enqueue auto-release email worker job; sweep will recover"
                );
            }
        }
        if event_released > 0 {
            released_user_ids.sort_unstable();
            released_user_ids.dedup();
            if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
                cache.invalidate().await;
            }
            realtime::notify_registration_changed(ctx, event_pid, &released_user_ids, true, true);
            realtime::notify_user_notifications_created(ctx, &released_user_ids);
            realtime::notify_audit_logged(ctx);
            if let Err(err) =
                crate::services::chatops::triggers::on_seat_released(ctx, event_id).await
            {
                tracing::warn!(
                    event_id,
                    error = %err,
                    "failed to evaluate ChatOps seat release trigger on auto-release"
                );
            }
        }
    }
    Ok(summary)
}

async fn release_expired_for_event(
    db: &sea_orm::DatabaseConnection,
    event_id: i64,
) -> Result<(u64, u64, Vec<i64>, Uuid, Vec<i64>), AppError> {
    let tx = begin_locking_tx(db).await?;
    let Some(mut event) = events::Entity::find_by_id(event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        tx.rollback().await?;
        return Ok((0, 0, Vec::new(), Uuid::nil(), Vec::new()));
    };

    let now_utc = Utc::now();
    let Some(deadline_at) = auto_release_deadline_at_utc(&event) else {
        tx.rollback().await?;
        return Ok((0, 0, Vec::new(), Uuid::nil(), Vec::new()));
    };
    let deadline_hours = event.rsvp_reconfirmation_deadline_hours.unwrap_or(0);
    if event.status != EventStatus::Published.as_str()
        || !event.rsvp_reconfirmation_enabled
        || !event.rsvp_reconfirmation_auto_release_enabled
        || event.starts_at.to_utc() <= now_utc
        || now_utc < deadline_at
    {
        tx.rollback().await?;
        return Ok((0, 0, Vec::new(), Uuid::nil(), Vec::new()));
    }

    // Lock candidate attendee participations in ascending id order.
    let pending_parts = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Registered.as_str()))
        .filter(
            event_participations::Column::ReconfirmationStatus
                .eq(ReconfirmationStatus::Pending.as_str()),
        )
        .filter(event_participations::Column::ReconfirmationRequestedAt.is_not_null())
        .order_by_asc(event_participations::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    if pending_parts.is_empty() {
        tx.rollback().await?;
        return Ok((0, 0, Vec::new(), Uuid::nil(), Vec::new()));
    }

    let part_ids: Vec<i64> = pending_parts.iter().map(|p| p.id).collect();
    let _apps = AttendeeAppModel::find_map_by_participation_ids_for_update(&tx, &part_ids).await?;

    let mut user_ids: Vec<i64> = pending_parts.iter().map(|p| p.user_id).collect();
    user_ids.sort_unstable();
    user_ids.dedup();
    let users_by_id: std::collections::HashMap<i64, crate::models::users::Model> =
        crate::models::users::Model::find_by_ids_for_share(&tx, &user_ids)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect();

    let checked_in_part_ids: HashSet<i64> =
        event_check_ins::Model::checked_in_participation_ids(&tx, &part_ids).await?;

    let now_fixed = now_utc.fixed_offset();
    let mut released_count = 0_u64;
    let mut skipped_checked_in = 0_u64;
    let mut email_ids = Vec::new();
    let mut released_user_ids = Vec::new();
    let safe_title: String = event
        .title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect();
    let in_app_title = "Your event seat was released";
    let in_app_body = if safe_title.is_empty() {
        "Your RSVP was not confirmed before the cutoff deadline, so your seat was released."
            .to_string()
    } else {
        format!(
            "Your RSVP for {safe_title} was not confirmed before the cutoff deadline, so your seat was released."
        )
    };
    let in_app_target = format!("/events/{}", event.pid);

    for part in pending_parts {
        if checked_in_part_ids.contains(&part.id)
            || event_check_ins::Model::exists_for_event_user(&tx, event.id, part.user_id).await?
        {
            skipped_checked_in += 1;
            continue;
        }
        let Some(user) = users_by_id.get(&part.user_id) else {
            continue;
        };

        ParticipationModel::guarded_release_attendee(
            &tx,
            part.id,
            ReconfirmationStatus::AutoReleased,
            CancelledBy::System,
            RELEASE_REASON_AUTO,
            now_utc,
        )
        .await?;

        let invalidated_rows = event_tickets::Model::invalidate_for_participations_in_tx(
            &tx,
            &[part.id],
            Some(event.created_by),
            Some("rsvp_reconfirmation_released"),
            now_fixed,
        )
        .await?;
        let ticket_invalidated = if invalidated_rows > 0 {
            true
        } else {
            event_tickets::Model::find_by_participation_id(&tx, part.id)
                .await?
                .is_some_and(|t| !t.is_active())
        };

        EventModel::drop_registered_count(&tx, event.id).await?;
        event.registered_count -= 1;
        released_count += 1;
        released_user_ids.push(user.id);

        admin_audit_logs::Model::record_in_tx(
            &tx,
            event.created_by,
            part.pid,
            AuditPayload::AttendeeRsvpAutoReleased {
                event_pid: event.pid,
                registration_id: part.pid,
                applicant_user_id: user.pid,
                ticket_invalidated,
                deadline_hours,
            },
        )
        .await?;

        let user_notif_dedupe = rsvp_reconfirmation_auto_released_recipient_dedupe_key(
            event.id,
            event.schedule_revision,
            user.id,
        );
        tx.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"INSERT INTO user_notifications
       (pid, user_id, event_id, outbox_event_id, notification_type, dedupe_key, title, body, target_path)
VALUES (gen_random_uuid(), $1::bigint, $2::bigint, NULL, $3::text, $4::text, $5::text, $6::text, $7::text)
ON CONFLICT (dedupe_key) DO NOTHING",
            vec![
                user.id.into(),
                event.id.into(),
                TYPE_RSVP_RECONFIRMATION_AUTO_RELEASED.into(),
                user_notif_dedupe.clone().into(),
                in_app_title.into(),
                in_app_body.clone().into(),
                in_app_target.clone().into(),
            ],
        ))
        .await?;

        if let Some(inserted_email_id) =
            insert_auto_released_email_if_deliverable(&tx, &event, user, &user_notif_dedupe).await?
        {
            email_ids.push(inserted_email_id);
        }
    }

    tx.commit().await?;
    Ok((
        released_count,
        skipped_checked_in,
        email_ids,
        event.pid,
        released_user_ids,
    ))
}

async fn insert_auto_released_email_if_deliverable(
    tx: &DatabaseTransaction,
    event: &EventModel,
    user: &users::Model,
    dedupe_key: &str,
) -> Result<Option<i64>, AppError> {
    if user.status != "active" || user.email_verified_at.is_none() {
        return Ok(None);
    }
    let policy = crate::services::email_ownership_policies::load_effective_policy(tx).await?;
    if policy.require_email_ownership_for_event_emails && user.email_ownership_verified_at.is_none()
    {
        return Ok(None);
    }
    if crate::models::email_suppressions::Model::is_suppressed(tx, &user.email).await? {
        return Ok(None);
    }

    let email_id = tx
        .query_one_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"INSERT INTO email_notifications
       (pid, notification_type, user_id, event_id, outbox_event_id, recipient_email, dedupe_key, status, available_at, queued_at)
VALUES (gen_random_uuid(), $1::text, $2::bigint, $3::bigint, NULL, $4::text, $5::text, 'pending', now(), now())
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id",
            vec![
                email_notifications::TYPE_RSVP_RECONFIRMATION_AUTO_RELEASED.into(),
                user.id.into(),
                event.id.into(),
                user.email.clone().into(),
                dedupe_key.into(),
            ],
        ))
        .await?
        .map(|row| row.try_get::<i64>("", "id"))
        .transpose()?;
    Ok(email_id)
}
