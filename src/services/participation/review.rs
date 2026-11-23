//! Admin attendee application approval (`API-50`) and rejection (`API-51`) workflows.
//!
//! Curated model (plan 2.4): approval is manual and never blocked by capacity or review order;
//! when it would exceed the target `N` or the room limit it answers
//! `409 confirmation_required` until the client repeats it with `confirm_over_limit = true`.
//! Rejection stores the internal note, notifies the applicant immediately, and promotes nobody.

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        _entities::users,
        attendee_applications::Model as AttendeeAppModel,
        email_notifications::ApplicationDecision,
        event_participations::{self, ParticipationType, RegistrationStatus},
        events::{self, capacity_warnings, EventStatus},
    },
    services::{begin_locking_tx, outbox},
    settings::{AppSettings, RegistrationSettings},
};

use super::validation::{
    ensure_active_review_admin, normalize_optional_review_note, normalize_required_review_note,
    parse_pid, sorted_unique_pair,
};

/// Outcome of an admin approve/reject action (`API-50`, `API-51`) and R4 outbox emission seam.
#[derive(Debug, Clone)]
pub struct AttendeeReviewOutcome {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub event: events::Model,
    pub applicant: users::Model,
    pub reviewer: Option<users::Model>,
    /// `true` if `pending -> registered|rejected` actually transitioned in this transaction;
    /// `false` on idempotent repeat.
    pub transitioned: bool,
}

pub(crate) struct LockedReviewContext {
    pub(crate) event: events::Model,
    pub(crate) part: event_participations::Model,
    pub(crate) application: Option<AttendeeAppModel>,
    pub(crate) applicant: users::Model,
    pub(crate) admin_row: users::Model,
}

pub(crate) async fn load_reviewer_opt(
    tx: &DatabaseTransaction,
    reviewed_by: Option<i64>,
    current_admin: &users::Model,
) -> Result<Option<users::Model>, AppError> {
    let Some(reviewer_id) = reviewed_by else {
        return Ok(None);
    };
    if reviewer_id == current_admin.id {
        return Ok(Some(current_admin.clone()));
    }
    Ok(users::Entity::find_by_id(reviewer_id).one(tx).await?)
}

/// Lock an attendee application for an Admin action in the global order
/// `events` -> all `(event, user)` participation rows (ascending id) -> `attendee_applications`
/// -> `users FOR SHARE` (ascending id), then run the active-admin and self-review guards.
pub(crate) async fn lock_application_for_review(
    tx: &DatabaseTransaction,
    admin: &Actor,
    registration_pid: Uuid,
) -> Result<LockedReviewContext, AppError> {
    // Pre-read (unlocked) to discover parent event_id and participant user_id for global lock order.
    let part_pre = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(registration_pid))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // 1. events FOR UPDATE
    let event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // 2. every (event, user) participation row FOR UPDATE, ascending id
    let rows =
        event_participations::Model::find_all_for_update(tx, event.id, part_pre.user_id).await?;
    let part = rows
        .into_iter()
        .find(|p| {
            p.id == part_pre.id && p.participation_type == ParticipationType::Attendee.as_str()
        })
        .ok_or(AppError::NotFound)?;

    // 3. attendee_applications FOR UPDATE
    let application = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;

    // 4. users FOR SHARE in ascending id order
    let user_ids = sorted_unique_pair(admin.id, part.user_id);
    let user_rows = crate::models::users::Model::find_by_ids_for_share(tx, &user_ids).await?;
    let applicant = user_rows
        .iter()
        .find(|u| u.id == part.user_id)
        .cloned()
        .ok_or(AppError::NotFound)?;
    let admin_row = user_rows
        .iter()
        .find(|u| u.id == admin.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;

    // Active admin & self-review prevention BEFORE status/idempotency checks (design 7.10, 8.12.1)
    let fresh_admin = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };
    if fresh_admin.status != AccountStatus::Active
        || !policies::can_review_attendee_application(&fresh_admin, part.user_id)
    {
        return Err(AppError::Forbidden);
    }

    Ok(LockedReviewContext {
        event,
        part,
        application,
        applicant,
        admin_row,
    })
}

/// Approve a `pending` attendee application inside an existing transaction (design 6.11.8 T2, 8.12.1)
/// without confirming soft limits: an approval that would exceed `N` or the room limit answers
/// `409 confirmation_required`.
pub async fn approve_in_tx(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: Option<String>,
) -> Result<AttendeeReviewOutcome, AppError> {
    approve_in_tx_with_outbox(tx, admin, settings, registration_pid, review_note)
        .await
        .map(|(outcome, _)| outcome)
}

/// [`approve_in_tx`] plus the id of the `attendee_application.reviewed` outbox row (`None` on
/// idempotent repeat).
pub async fn approve_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: Option<String>,
) -> Result<(AttendeeReviewOutcome, Option<i64>), AppError> {
    approve_confirmed_in_tx_with_outbox(tx, admin, settings, registration_pid, review_note, false)
        .await
}

/// Transactional attendee approval (`API-50`, plan 2.4): `pending -> registered`, counters +1,
/// ticket issued, approval e-mail enqueued. Never blocked by capacity or review order; when the
/// approval would exceed `N` or the room limit and `confirm_over_limit` is not set it answers
/// `409 confirmation_required { warnings }` (`INV-07`).
pub async fn approve_confirmed_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: Option<String>,
    confirm_over_limit: bool,
) -> Result<(AttendeeReviewOutcome, Option<i64>), AppError> {
    ensure_active_review_admin(admin)?;
    let cleaned_note = normalize_optional_review_note(review_note, settings)?;
    let pid = parse_pid(registration_pid)?;

    let LockedReviewContext {
        mut event,
        part,
        application,
        applicant,
        admin_row,
    } = lock_application_for_review(tx, admin, pid).await?;

    // Idempotent 200 if already registered (never modify note/reviewer/counter; ensure ticket exists)
    if part.status == RegistrationStatus::Registered.as_str() {
        crate::models::event_tickets::Model::issue_in_tx(tx, &part).await?;
        let reviewer = load_reviewer_opt(
            tx,
            application.as_ref().and_then(|a| a.reviewed_by),
            &admin_row,
        )
        .await?;
        return Ok((
            AttendeeReviewOutcome {
                participation: part,
                application,
                event,
                applicant,
                reviewer,
                transitioned: false,
            },
            None,
        ));
    }

    if part.status != RegistrationStatus::Pending.as_str() {
        return Err(AppError::RegistrationNotPending {
            status: Some(part.status),
        });
    }

    let app = application.ok_or_else(|| {
        AppError::Internal(format!(
            "pending attendee participation {} missing attendee_applications row",
            part.id
        ))
    })?;

    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "cancelled",
            });
        }
        EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "completed",
            });
        }
        EventStatus::Published => {}
    }
    // Approval is allowed after registration_closes_at, strictly before starts_at.
    let now_utc = Utc::now();
    if event.starts_at <= now_utc {
        return Err(AppError::EventNotOpenForRegistration { reason: "started" });
    }
    if applicant.account_status()? != AccountStatus::Active {
        return Err(AppError::ApplicantNotActive);
    }

    let warnings = capacity_warnings(&event.capacity_counts(), 1, 0);
    if !warnings.is_empty() && !confirm_over_limit {
        return Err(AppError::ConfirmationRequired {
            warnings: warnings.codes(),
        });
    }

    let now = now_utc.fixed_offset();
    let updated_part =
        event_participations::Model::guarded_approve_attendee(tx, part.id, now).await?;
    let updated_app = app
        .into_active_model()
        .record_review(tx, admin_row.id, cleaned_note, now)
        .await?;

    events::Model::bump_registered_count(tx, event.id).await?;
    event.registered_count += 1;

    crate::models::event_tickets::Model::issue_in_tx(tx, &updated_part).await?;
    let outbox_id = outbox::insert_attendee_application_reviewed(
        tx,
        updated_app.id,
        ApplicationDecision::Approved,
    )
    .await?;

    Ok((
        AttendeeReviewOutcome {
            participation: updated_part,
            application: Some(updated_app),
            event,
            applicant,
            reviewer: Some(admin_row),
            transitioned: true,
        },
        outbox_id,
    ))
}

/// [`approve_confirmed`] without confirming soft limits.
///
/// # Errors
/// `409 confirmation_required` when the approval would exceed `N` or the room limit.
pub async fn approve(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: Option<String>,
) -> Result<AttendeeReviewOutcome, AppError> {
    approve_confirmed(ctx, admin, registration_pid, review_note, false).await
}

/// Admin approve an attendee registration application (`POST /api/v1/admin/registrations/{id}/approve`, API-50).
///
/// # Errors
/// `409 confirmation_required` when the approval would exceed `N` or the room limit and
/// `confirm_over_limit` is `false`.
pub async fn approve_confirmed(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: Option<String>,
    confirm_over_limit: bool,
) -> Result<AttendeeReviewOutcome, AppError> {
    ensure_active_review_admin(admin)?;
    let settings = AppSettings::get(ctx)?;
    let cleaned_note = normalize_optional_review_note(review_note, &settings.registration)?;
    let _ = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (outcome, outbox_id) = approve_confirmed_in_tx_with_outbox(
        &tx,
        admin,
        &settings.registration,
        registration_pid,
        cleaned_note,
        confirm_over_limit,
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        event_pid = %outcome.event.pid,
        registration_pid = %outcome.participation.pid,
        admin_pid = %admin.pid,
        applicant_pid = %outcome.applicant.pid,
        transitioned = outcome.transitioned,
        confirm_over_limit,
        has_note = outcome.application.as_ref().is_some_and(|a| a.review_note.is_some()),
        "attendee application approved"
    );

    Ok(outcome)
}

/// Reject a `pending` attendee application inside an existing transaction (`API-51`).
pub async fn reject_in_tx(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: &str,
) -> Result<AttendeeReviewOutcome, AppError> {
    reject_in_tx_with_outbox(tx, admin, settings, registration_pid, review_note)
        .await
        .map(|(outcome, _)| outcome)
}

/// [`reject_in_tx`] plus the id of the `attendee_application.reviewed` outbox row (`None` on
/// idempotent repeat).
pub async fn reject_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: &str,
) -> Result<(AttendeeReviewOutcome, Option<i64>), AppError> {
    ensure_active_review_admin(admin)?;
    let cleaned_note = normalize_required_review_note(review_note, settings)?;
    let pid = parse_pid(registration_pid)?;

    let ctx = lock_application_for_review(tx, admin, pid).await?;

    // Idempotent 200 if already rejected (preserve original review_note and decision metadata)
    if ctx.part.status == RegistrationStatus::Rejected.as_str() {
        let reviewer = load_reviewer_opt(
            tx,
            ctx.application.as_ref().and_then(|a| a.reviewed_by),
            &ctx.admin_row,
        )
        .await?;
        return Ok((
            AttendeeReviewOutcome {
                participation: ctx.part,
                application: ctx.application,
                event: ctx.event,
                applicant: ctx.applicant,
                reviewer,
                transitioned: false,
            },
            None,
        ));
    }

    if ctx.part.status != RegistrationStatus::Pending.as_str() {
        return Err(AppError::RegistrationNotPending {
            status: Some(ctx.part.status),
        });
    }

    let app = ctx.application.ok_or_else(|| {
        AppError::Internal(format!(
            "pending attendee participation {} missing attendee_applications row",
            ctx.part.id
        ))
    })?;

    match ctx.event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "cancelled",
            });
        }
        EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "completed",
            });
        }
        // Q57: Published events always allow reject, including after starts_at and for suspended applicants.
        EventStatus::Published => {}
    }

    let now = Utc::now().fixed_offset();
    let updated_part = event_participations::Model::guarded_transition_attendee(
        tx,
        ctx.part.id,
        RegistrationStatus::Pending,
        RegistrationStatus::Rejected,
        None,
        now,
    )
    .await?;

    let updated_app = app
        .into_active_model()
        .record_review(tx, ctx.admin_row.id, Some(cleaned_note), now)
        .await?
        .into_active_model()
        .mark_rejection_notified(tx, now)
        .await?;

    let outbox_id = outbox::insert_attendee_application_reviewed(
        tx,
        updated_app.id,
        ApplicationDecision::Rejected,
    )
    .await?;

    Ok((
        AttendeeReviewOutcome {
            participation: updated_part,
            application: Some(updated_app),
            event: ctx.event,
            applicant: ctx.applicant,
            reviewer: Some(ctx.admin_row),
            transitioned: true,
        },
        outbox_id,
    ))
}

/// Admin reject an attendee registration application (`POST /api/v1/admin/registrations/{id}/reject`, API-51).
pub async fn reject(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: &str,
) -> Result<AttendeeReviewOutcome, AppError> {
    ensure_active_review_admin(admin)?;
    let settings = AppSettings::get(ctx)?;
    let cleaned_note = normalize_required_review_note(review_note, &settings.registration)?;
    let _ = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (outcome, outbox_id) = reject_in_tx_with_outbox(
        &tx,
        admin,
        &settings.registration,
        registration_pid,
        &cleaned_note,
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        event_pid = %outcome.event.pid,
        registration_pid = %outcome.participation.pid,
        admin_pid = %admin.pid,
        applicant_pid = %outcome.applicant.pid,
        transitioned = outcome.transitioned,
        note_len = outcome
            .application
            .as_ref()
            .and_then(|a| a.review_note.as_ref())
            .map_or(0, |s| s.chars().count()),
        "attendee application rejected"
    );

    Ok(outcome)
}
