//! Attendee application submission (`API-17`) and per-event conflict detection.

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter};

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        _entities::{speaker_submissions, users},
        attendee_applications::{Model as AttendeeAppModel, NewAttendeeApplicationRow},
        event_participations::{self, ParticipationType, RegistrationStatus},
        events::{self, EventStatus},
    },
    services::{begin_locking_tx, outbox, realtime},
    settings::{AppSettings, RegistrationSettings},
};

use super::validation::{normalize_reason, not_open_reason, parse_pid};

/// Per-user conflict checks of API-17 over all locked `(event, user)` rows (plan 2.3).
///
/// - an `approved` speaker row refuses the application (`INV-04`, `participation_conflict`);
/// - a `registered` attendee row answers `already_registered`, a `pending` one `already_applied`;
/// - a `rejected` row, masked or not, answers `already_applied`: a rejected person cannot apply
///   again (`BR-06`) and must not learn about the rejection before the finalize e-mail;
/// - once the person withdrew `max_applications_per_event` times the cap answers
///   `application_limit_reached`.
///
/// A `pending` speaker row never blocks the attendee application (the two roles are independent).
pub(crate) async fn check_curated_attendee_conflicts(
    tx: &DatabaseTransaction,
    event_id: i64,
    user_id: i64,
    participations: &[event_participations::Model],
    max_applications: u64,
) -> Result<(), AppError> {
    for p in participations {
        if p.participation_type == ParticipationType::Speaker.as_str() && p.status == "approved" {
            let sub = speaker_submissions::Entity::find()
                .filter(speaker_submissions::Column::ParticipationId.eq(p.id))
                .one(tx)
                .await?;
            return Err(AppError::ParticipationConflict {
                participation_type: Some("speaker"),
                registration_id: None,
                submission_id: sub.map(|s| s.pid),
            });
        }
    }
    let attendee_rows = || {
        participations
            .iter()
            .filter(|p| p.participation_type == ParticipationType::Attendee.as_str())
    };
    if let Some(p) = attendee_rows().find(|p| p.status == RegistrationStatus::Registered.as_str()) {
        return Err(AppError::AlreadyRegistered {
            registration_id: Some(p.pid),
        });
    }
    crate::services::moderation::ensure_no_active_restriction_for_self_service(
        tx, event_id, user_id,
    )
    .await?;
    if let Some(p) = attendee_rows().find(|p| p.status == RegistrationStatus::Pending.as_str()) {
        return Err(AppError::AlreadyApplied {
            registration_id: Some(p.pid),
        });
    }
    let prior_attempts = attendee_rows()
        .filter(|p| {
            p.status == RegistrationStatus::Cancelled.as_str()
                || p.status == RegistrationStatus::Rejected.as_str()
        })
        .count() as u64;
    if prior_attempts >= max_applications {
        return Err(AppError::ApplicationLimitReached {
            limit: max_applications,
        });
    }
    Ok(())
}

/// Submit a new attendee registration application inside an existing transaction (design 6.11.8, T1).
///
/// Lock order: `events FOR UPDATE` -> `event_participations FOR UPDATE` -> outbox insert (leaf).
/// Does NOT modify `events` or hold a seat (`registered_count` is untouched); capacity is
/// advisory, so there is no capacity check.
pub async fn apply_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    settings: &RegistrationSettings,
    event_pid: &str,
    reason: &str,
) -> Result<(event_participations::Model, AttendeeAppModel, events::Model), AppError> {
    apply_in_tx_with_outbox(tx, actor, settings, event_pid, reason)
        .await
        .map(|(participation, application, event, _)| (participation, application, event))
}

/// [`apply_in_tx`] plus the id of the `attendee_application.received` outbox row it inserted.
pub async fn apply_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    actor: &Actor,
    settings: &RegistrationSettings,
    event_pid: &str,
    reason: &str,
) -> Result<
    (
        event_participations::Model,
        AttendeeAppModel,
        events::Model,
        Option<i64>,
    ),
    AppError,
> {
    apply_with_answers_in_tx_with_outbox(tx, actor, settings, event_pid, reason, &[]).await
}

/// [`apply_in_tx_with_outbox`] with structured per-event intake question answers (`Finding 29`).
pub async fn apply_with_answers_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    actor: &Actor,
    settings: &RegistrationSettings,
    event_pid: &str,
    reason: &str,
    intake_answers: &[crate::models::attendee_application_answers::IntakeAnswerInput],
) -> Result<
    (
        event_participations::Model,
        AttendeeAppModel,
        events::Model,
        Option<i64>,
    ),
    AppError,
> {
    apply_with_answers_and_attribution_in_tx_with_outbox(
        tx,
        actor,
        settings,
        event_pid,
        reason,
        intake_answers,
        None,
    )
    .await
}

/// [`apply_with_answers_in_tx_with_outbox`] with optional first-party discovery/referral attribution (`P2-F05`).
pub async fn apply_with_answers_and_attribution_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    actor: &Actor,
    settings: &RegistrationSettings,
    event_pid: &str,
    reason: &str,
    intake_answers: &[crate::models::attendee_application_answers::IntakeAnswerInput],
    attribution: Option<&crate::views::attribution::RegistrationAttributionInput>,
) -> Result<
    (
        event_participations::Model,
        AttendeeAppModel,
        events::Model,
        Option<i64>,
    ),
    AppError,
> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        status if !policies::can_register_as_attendee(status) => {
            return Err(AppError::AccountSuspended)
        }
        _ => {}
    }
    let cleaned_reason = normalize_reason(reason, settings)?;
    let pid = parse_pid(event_pid)?;

    // 1. Lock event FOR UPDATE
    let event = events::Model::find_by_pid_for_update(tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;

    match event_status {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: not_open_reason(event_status),
            });
        }
        EventStatus::Published => {}
    }
    if event.finalized_at.is_some() {
        return Err(AppError::EventNotOpenForRegistration {
            reason: "registration_closed",
        });
    }

    // Registration window: `registration_opens_at <= now < registration_closes_at`.
    let now_utc = Utc::now();
    if event
        .registration_opens_at
        .is_some_and(|opens_at| now_utc < opens_at)
    {
        return Err(AppError::EventNotOpenForRegistration {
            reason: "not_yet_open",
        });
    }
    let closes_at = event.registration_closes_at.unwrap_or(event.starts_at);
    if now_utc >= closes_at {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(event_status),
        });
    }

    // 1b. Profile gate (plan 2.3): a complete applicant profile is required before any row exists.
    let applicant = users::Entity::find_by_id(actor.id)
        .one(tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    applicant.ensure_profile_complete()?;

    // 1c. Validate custom intake questions under the event lock so stale forms return
    // 422 `invalid_intake_questions` and missing prerequisites return 400.
    let active_questions =
        crate::models::event_intake_questions::Model::find_active_for_event(tx, event.id).await?;
    let validated_answers =
        crate::models::event_intake_questions::Model::validate_submission_answers(
            &active_questions,
            intake_answers,
            "answers.",
        )?;

    // 2. Lock all (event_id, user_id) rows across history & types in ascending id order
    let participations =
        event_participations::Model::find_all_for_update(tx, event.id, actor.id).await?;

    // 3. Exclusivity (approved speaker), duplicate, rejection and withdrawal-cap checks
    check_curated_attendee_conflicts(
        tx,
        event.id,
        actor.id,
        &participations,
        settings.max_applications_per_event,
    )
    .await?;

    // 4. Insert NEW pending participation and 1:1 attendee_application (never reactivate)
    let now = now_utc.fixed_offset();
    let participation = event_participations::Model::insert_attendee(
        tx,
        event.id,
        actor.id,
        RegistrationStatus::Pending,
        now,
    )
    .await?;

    let application = AttendeeAppModel::insert_application(
        tx,
        NewAttendeeApplicationRow {
            participation_id: participation.id,
            reason: cleaned_reason,
            submitted_at: now,
        },
    )
    .await?;

    crate::models::attendee_application_answers::Model::insert_batch_in_tx(
        tx,
        application.id,
        &validated_answers,
    )
    .await?;

    crate::services::attribution::record_registration_attribution_in_tx(
        tx,
        event.id,
        actor.id,
        participation.id,
        attribution,
        now,
    )
    .await?;

    let outbox_id = outbox::insert_attendee_application_received(tx, application.id).await?;

    Ok((participation, application, event, outbox_id))
}

/// Submit a new attendee registration application (`POST /api/v1/events/{event_id}/registrations`, API-17).
pub async fn apply(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    reason: &str,
) -> Result<(event_participations::Model, AttendeeAppModel, events::Model), AppError> {
    apply_with_answers(ctx, actor, event_pid, reason, &[]).await
}

/// Submit a new attendee registration application with intake answers (`API-17`, `Finding 29`).
pub async fn apply_with_answers(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    reason: &str,
    intake_answers: &[crate::models::attendee_application_answers::IntakeAnswerInput],
) -> Result<(event_participations::Model, AttendeeAppModel, events::Model), AppError> {
    apply_with_answers_and_attribution(ctx, actor, event_pid, reason, intake_answers, None).await
}

/// Submit a new attendee registration application with intake answers and optional attribution (`P2-F05`).
pub async fn apply_with_answers_and_attribution(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    reason: &str,
    intake_answers: &[crate::models::attendee_application_answers::IntakeAnswerInput],
    attribution: Option<&crate::views::attribution::RegistrationAttributionInput>,
) -> Result<(event_participations::Model, AttendeeAppModel, events::Model), AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        status if !policies::can_register_as_attendee(status) => {
            return Err(AppError::AccountSuspended)
        }
        _ => {}
    }
    let settings = AppSettings::get(ctx)?;
    let cleaned_reason = normalize_reason(reason, &settings.registration)?;
    let _ = parse_pid(event_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (participation, application, event, outbox_id) =
        apply_with_answers_and_attribution_in_tx_with_outbox(
            &tx,
            actor,
            &settings.registration,
            event_pid,
            &cleaned_reason,
            intake_answers,
            attribution,
        )
        .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    realtime::notify_registration_changed(ctx, event.pid, &[actor.id], false, false);

    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %participation.pid,
        application_pid = %application.pid,
        actor_pid = %actor.pid,
        reason_len = application.reason.chars().count(),
        "submitted attendee application"
    );

    Ok((participation, application, event))
}
