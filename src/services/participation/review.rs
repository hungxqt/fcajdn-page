//! Admin attendee application approval (`API-50`) and rejection (`API-51`) workflows.
//!
//! Curated model (plan 2.4): approval is manual and never blocked by capacity or review order;
//! when it would exceed the target `N` or the room limit it answers
//! `409 confirmation_required` until the client repeats it with `confirm_over_limit = true`.
//! Rejection stores the internal note, notifies the applicant immediately, and promotes nobody.

use std::sync::Arc;

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        _entities::users,
        admin_audit_logs::{AuditPayload, Model as AuditModel},
        attendee_applications::Model as AttendeeAppModel,
        email_notifications::ApplicationDecision,
        event_participations::{self, ParticipationType, RegistrationStatus},
        events::{self, capacity_warnings, EventStatus},
    },
    services::{
        analytics::CommunityImpactCache,
        begin_locking_tx, event_staff,
        moderation::{self, ModerationAction, ModerationDomain},
        outbox, realtime,
    },
    settings::{AppSettings, RegistrationSettings},
};

use super::validation::{
    normalize_optional_review_note, normalize_required_review_note, parse_pid, sorted_unique_pair,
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
    #[allow(dead_code)]
    pub(crate) staff_role: Option<EventStaffRole>,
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
    event_staff::ensure_organizer_or_admin_candidate(tx, admin).await?;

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
    if admin.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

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

    // 3b. event_staff_assignments FOR SHARE (strictly before `users FOR SHARE`)
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event.status_enum()?, admin).await?;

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

    // Active caller, scoped staff check, & self-review prevention BEFORE status/idempotency checks.
    let fresh_admin = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };
    if fresh_admin.status != AccountStatus::Active
        || !policies::can_review_attendee_application_for_event(
            &fresh_admin,
            admin_row.email_verified_at.is_some(),
            staff_role,
            part.user_id,
        )
    {
        return Err(AppError::Forbidden);
    }

    Ok(LockedReviewContext {
        event,
        part,
        application,
        applicant,
        admin_row,
        staff_role,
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
    event_staff::ensure_organizer_or_admin_candidate(tx, admin).await?;
    let cleaned_note = normalize_optional_review_note(review_note, settings)?;
    let pid = parse_pid(registration_pid)?;

    let LockedReviewContext {
        mut event,
        part,
        application,
        applicant,
        admin_row,
        ..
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
    let confirm_reconfirmation =
        crate::services::rsvp_reconfirmation::is_reconfirmation_window_open_at(&event, now_utc);
    let updated_part = event_participations::Model::guarded_approve_attendee_with_reconfirmation(
        tx,
        part.id,
        confirm_reconfirmation,
        now,
    )
    .await?;
    let updated_app = app
        .into_active_model()
        .record_approval(tx, admin_row.id, cleaned_note, "pending", now)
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
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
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
    if outcome.transitioned {
        if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
            cache.invalidate().await;
        }
        realtime::notify_registration_changed(
            ctx,
            outcome.event.pid,
            &[outcome.applicant.id],
            true,
            true,
        );
        if let Err(err) =
            crate::services::chatops::triggers::on_capacity_updated(ctx, &outcome.event).await
        {
            tracing::warn!(
                event_pid = %outcome.event.pid,
                error = %err,
                "failed to evaluate ChatOps capacity threshold"
            );
        }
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
    reject_in_tx_with_outbox_and_request_id(
        tx,
        admin,
        settings,
        registration_pid,
        review_note,
        None,
    )
    .await
}

/// [`reject_in_tx_with_outbox`] with an optional request correlation identifier for audit metadata.
pub async fn reject_in_tx_with_outbox_and_request_id(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: &str,
    request_id: Option<String>,
) -> Result<(AttendeeReviewOutcome, Option<i64>), AppError> {
    reject_in_tx_with_outbox_inner(
        tx,
        admin,
        settings,
        registration_pid,
        review_note,
        None,
        request_id,
    )
    .await
}

async fn reject_in_tx_with_outbox_inner(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: &str,
    expected_status: Option<&str>,
    request_id: Option<String>,
) -> Result<(AttendeeReviewOutcome, Option<i64>), AppError> {
    event_staff::ensure_organizer_or_admin_candidate(tx, admin).await?;
    let cleaned_note = normalize_required_review_note(review_note, settings)?;
    let pid = parse_pid(registration_pid)?;

    let mut ctx = lock_application_for_review(tx, admin, pid).await?;

    if expected_status
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some_and(|expected| ctx.part.status != expected)
    {
        return Err(AppError::InvalidStateTransition {
            from: ctx.part.status,
            to: "rejected".to_string(),
        });
    }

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

    let prev_status = ctx.part.registration_status_enum()?;
    if !ModerationAction::Reject.allows_attendee_source(prev_status) {
        return Err(AppError::RegistrationNotPending {
            status: Some(ctx.part.status),
        });
    }

    let app = ctx.application.ok_or_else(|| {
        AppError::Internal(format!(
            "attendee participation {} missing attendee_applications row",
            ctx.part.id
        ))
    })?;

    let now_utc = Utc::now();
    let now = now_utc.fixed_offset();
    let was_registered = prev_status == RegistrationStatus::Registered;
    if was_registered {
        moderation::ensure_post_approval_moderation_allowed(
            tx,
            &ctx.event,
            ctx.part.id,
            now_utc,
            ModerationDomain::Attendee,
        )
        .await?;
    } else {
        moderation::ensure_event_published_for_moderation(&ctx.event, ModerationDomain::Attendee)?;
    }

    let updated_part = event_participations::Model::guarded_transition_attendee(
        tx,
        ctx.part.id,
        prev_status,
        RegistrationStatus::Rejected,
        None,
        now,
    )
    .await?;

    let ticket_invalidated = if was_registered {
        events::Model::drop_registered_count(tx, ctx.event.id).await?;
        ctx.event.registered_count -= 1;
        crate::models::event_tickets::Model::invalidate_for_participations_in_tx(
            tx,
            &[updated_part.id],
            Some(ctx.admin_row.id),
            Some(&cleaned_note),
            now,
        )
        .await?
            > 0
    } else {
        false
    };

    let updated_app = app
        .into_active_model()
        .record_decision(
            tx,
            ctx.admin_row.id,
            Some(cleaned_note.clone()),
            prev_status.as_str(),
            now,
        )
        .await?
        .into_active_model()
        .mark_rejection_notified(tx, now)
        .await?;

    AuditModel::record_in_tx(
        tx,
        ctx.admin_row.id,
        updated_part.pid,
        AuditPayload::AttendeeRejected {
            event_pid: ctx.event.pid,
            registration_id: updated_part.pid,
            applicant_user_id: ctx.applicant.pid,
            previous_status: prev_status.as_str(),
            reason: cleaned_note,
            ticket_invalidated,
            request_id,
        },
    )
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
    reject_with_request_id(ctx, admin, registration_pid, review_note, None).await
}

/// [`reject`] with an optional request correlation identifier for audit metadata.
pub async fn reject_with_request_id(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: &str,
    request_id: Option<String>,
) -> Result<AttendeeReviewOutcome, AppError> {
    reject_with_expected_status_and_request_id(
        ctx,
        admin,
        registration_pid,
        review_note,
        None,
        request_id,
    )
    .await
}

/// [`reject_with_request_id`] enforcing an optional expected participation status inside the transaction.
pub async fn reject_with_expected_status_and_request_id(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: &str,
    expected_status: Option<&str>,
    request_id: Option<String>,
) -> Result<AttendeeReviewOutcome, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let settings = AppSettings::get(ctx)?;
    let cleaned_note = normalize_required_review_note(review_note, &settings.registration)?;
    let _ = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (outcome, outbox_id) = reject_in_tx_with_outbox_inner(
        &tx,
        admin,
        &settings.registration,
        registration_pid,
        &cleaned_note,
        expected_status,
        request_id,
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    if outcome.transitioned {
        realtime::notify_registration_changed(
            ctx,
            outcome.event.pid,
            &[outcome.applicant.id],
            false,
            false,
        );
        realtime::notify_audit_logged(ctx);
        if let Err(err) =
            crate::services::chatops::triggers::on_capacity_updated(ctx, &outcome.event).await
        {
            tracing::warn!(
                event_pid = %outcome.event.pid,
                error = %err,
                "failed to evaluate ChatOps capacity threshold"
            );
        }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchDecision {
    Approve,
    Reject,
}

impl BatchDecision {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Reject => "reject",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "approve" => Ok(Self::Approve),
            "reject" => Ok(Self::Reject),
            _ => Err(AppError::validation(
                "decision",
                "invalid_value",
                "decision must be 'approve' or 'reject'.",
            )),
        }
    }

    #[must_use]
    const fn target_status(self) -> &'static str {
        match self {
            Self::Approve => "registered",
            Self::Reject => "rejected",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchReviewItemOutcome {
    pub id: uuid::Uuid,
    pub status: String,
    pub effective_status: String,
    pub outcome: &'static str,
    pub ticket_issued: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchReviewOutcome {
    pub event_pid: uuid::Uuid,
    pub decision: BatchDecision,
    pub processed_count: usize,
    pub approved_count: usize,
    pub rejected_count: usize,
    pub already_target_count: usize,
    pub items: Vec<BatchReviewItemOutcome>,
}

fn validate_batch_review_args(
    admin: &Actor,
    settings: &RegistrationSettings,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
) -> Result<Option<String>, AppError> {
    if admin.status == AccountStatus::Deactivated {
        return Err(AppError::AccountDeactivated);
    }
    super::validation::validate_batch_registration_ids(registration_ids, settings)?;
    match decision {
        BatchDecision::Approve => {
            super::validation::normalize_optional_review_note(review_note, settings)
        }
        BatchDecision::Reject => {
            let raw = review_note.as_deref().unwrap_or("");
            Ok(Some(super::validation::normalize_required_review_note(
                raw, settings,
            )?))
        }
    }
}

/// Transactional batch approve/reject for curated pending attendee applications (`API-116`).
///
/// Global lock order (`design 5.13.2`):
/// 1. `events` (`FOR UPDATE`)
/// 2. `event_participations` (`FOR UPDATE ORDER BY id ASC`)
/// 3. `attendee_applications` (`FOR UPDATE ORDER BY id ASC`)
/// 4. `event_staff_assignments` (`FOR SHARE ORDER BY id ASC`)
/// 5. `users` (`FOR SHARE ORDER BY id ASC`, covering `admin.id` and all applicants)
/// 6. Leaf `outbox_events` inserts (on `approve` only; rejections defer email to `finalize`)
///
/// Error precedence: `404` -> `403` (active admin/co_organizer + zero self-review across entire
/// batch) -> `409` (`invalid_state_transition` -> `event_not_open_for_registration` ->
/// `applicant_not_active` -> `confirmation_required`).
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub async fn batch_review_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    event_pid: uuid::Uuid,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
    confirm_over_limit: bool,
) -> Result<(BatchReviewOutcome, Vec<i64>), AppError> {
    batch_review_in_tx_with_outbox_and_request_id(
        tx,
        admin,
        settings,
        event_pid,
        decision,
        registration_ids,
        review_note,
        confirm_over_limit,
        None,
    )
    .await
}

/// [`batch_review_in_tx_with_outbox`] with an optional request correlation identifier for audit logs.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub async fn batch_review_in_tx_with_outbox_and_request_id(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    event_pid: uuid::Uuid,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
    confirm_over_limit: bool,
    request_id: Option<String>,
) -> Result<(BatchReviewOutcome, Vec<i64>), AppError> {
    use std::collections::{HashMap, HashSet};

    use crate::{
        errors::BatchStateConflict,
        models::{attendee_applications, event_tickets, users},
    };

    event_staff::ensure_organizer_or_admin_candidate(tx, admin).await?;
    let normalized_note =
        validate_batch_review_args(admin, settings, decision, registration_ids, review_note)?;

    // (1) Lock event FOR UPDATE (missing or Draft returns 404 before child locks / 403 / 409).
    let event = events::Model::find_by_pid_for_update(tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    // (2) Lock all attendee participations for this event FOR UPDATE ORDER BY id ASC
    let locked_parts = event_participations::Model::find_event_attendees_by_pids_for_update(
        tx,
        event.id,
        registration_ids,
    )
    .await?;
    if locked_parts.len() != registration_ids.len() {
        return Err(AppError::NotFound);
    }

    let part_ids: Vec<i64> = locked_parts.iter().map(|p| p.id).collect();
    let part_by_pid: HashMap<uuid::Uuid, &event_participations::Model> =
        locked_parts.iter().map(|p| (p.pid, p)).collect();
    for pid in registration_ids {
        if !part_by_pid.contains_key(pid) {
            return Err(AppError::NotFound);
        }
    }

    // (3) Lock attendee_applications FOR UPDATE ORDER BY id ASC
    let mut apps_by_part_id =
        attendee_applications::Model::find_map_by_participation_ids_for_update(tx, &part_ids)
            .await?;
    for part in &locked_parts {
        if !apps_by_part_id.contains_key(&part.id) {
            return Err(AppError::Internal(format!(
                "missing attendee_applications row for attendee participation id {}",
                part.id
            )));
        }
    }

    // (4) Lock event_staff_assignments FOR SHARE strictly before users FOR SHARE
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event_status, admin).await?;

    // (5) Lock users FOR SHARE ORDER BY id ASC (admin + all applicants)
    let mut user_ids = Vec::with_capacity(locked_parts.len() + 1);
    user_ids.push(admin.id);
    for part in &locked_parts {
        user_ids.push(part.user_id);
    }
    let locked_users = users::Model::find_by_ids_for_share(tx, &user_ids).await?;
    let users_by_id: HashMap<i64, users::Model> =
        locked_users.into_iter().map(|u| (u.id, u)).collect();

    let fresh_admin = users_by_id.get(&admin.id).ok_or(AppError::Forbidden)?;
    let fresh_actor = Actor {
        id: fresh_admin.id,
        pid: fresh_admin.pid,
        role: fresh_admin.role()?,
        status: fresh_admin.account_status()?,
    };
    if fresh_actor.status != AccountStatus::Active
        || !policies::can_access_event_as_staff(
            &fresh_actor,
            fresh_admin.email_verified_at.is_some(),
            staff_role,
            EventStaffRole::CoOrganizer,
        )
    {
        return Err(AppError::Forbidden);
    }

    // 403 self-review check across the ENTIRE batch before any 409 conflict checks.
    for pid in registration_ids {
        let part = part_by_pid[pid];
        if part.user_id == fresh_admin.id {
            return Err(AppError::CannotReviewOwnSubmission);
        }
    }

    let now_utc = Utc::now();
    let now = now_utc.fixed_offset();

    // (6) 409 invalid_state_transition:
    //     Approve accepts `pending` (or idempotent `registered`);
    //     Reject accepts `pending` or `registered` (or idempotent `rejected`).
    let target_status = decision.target_status();
    let mut conflicts = Vec::new();
    for pid in registration_ids {
        let part = part_by_pid[pid];
        let status_enum = part.registration_status_enum()?;
        let actionable = match decision {
            BatchDecision::Approve => status_enum == RegistrationStatus::Pending,
            BatchDecision::Reject => ModerationAction::Reject.allows_attendee_source(status_enum),
        };
        if !actionable && part.status != target_status {
            conflicts.push(BatchStateConflict {
                registration_id: *pid,
                status: part.status.clone(),
            });
        }
    }
    if !conflicts.is_empty() {
        return Err(AppError::BatchInvalidStateTransition {
            to: target_status,
            conflicts,
        });
    }

    let pending_part_ids: HashSet<i64> = locked_parts
        .iter()
        .filter(|p| p.status != target_status)
        .map(|p| p.id)
        .collect();

    // Idempotent replay when every requested row is already in target_status.
    if pending_part_ids.is_empty() {
        if decision == BatchDecision::Approve {
            // Ensure ticket existence across idempotent replays without altering metadata/counters.
            for part in &locked_parts {
                event_tickets::Model::issue_in_tx(tx, part).await?;
            }
        }
        let items = registration_ids
            .iter()
            .map(|pid| {
                let part = part_by_pid[pid];
                let status_enum = part.registration_status_enum()?;
                let effective_status = event_participations::effective_attendee_status(
                    status_enum,
                    event_status,
                    event.starts_at,
                    now_utc,
                )
                .to_string();
                let outcome = match decision {
                    BatchDecision::Approve => "already_registered",
                    BatchDecision::Reject => "already_rejected",
                };
                Ok(BatchReviewItemOutcome {
                    id: *pid,
                    status: part.status.clone(),
                    effective_status,
                    outcome,
                    ticket_issued: false,
                })
            })
            .collect::<Result<Vec<_>, AppError>>()?;

        return Ok((
            BatchReviewOutcome {
                event_pid: event.pid,
                decision,
                processed_count: items.len(),
                approved_count: 0,
                rejected_count: 0,
                already_target_count: items.len(),
                items,
            },
            Vec::new(),
        ));
    }

    // (7) 409 event_not_open_for_registration
    match event_status {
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
    if decision == BatchDecision::Approve && event.starts_at <= now_utc {
        return Err(AppError::EventNotOpenForRegistration { reason: "started" });
    }
    if decision == BatchDecision::Reject {
        for part in &locked_parts {
            if pending_part_ids.contains(&part.id)
                && part.status == RegistrationStatus::Registered.as_str()
            {
                moderation::ensure_post_approval_moderation_allowed(
                    tx,
                    &event,
                    part.id,
                    now_utc,
                    ModerationDomain::Attendee,
                )
                .await?;
            }
        }
    }

    // (8) 409 applicant_not_active (approve only; Q57 allows rejecting suspended accounts)
    if decision == BatchDecision::Approve {
        let mut inactive_pids = Vec::new();
        for pid in registration_ids {
            let part = part_by_pid[pid];
            if !pending_part_ids.contains(&part.id) {
                continue;
            }
            let applicant = users_by_id.get(&part.user_id).ok_or_else(|| {
                AppError::Internal(format!("missing user row id {}", part.user_id))
            })?;
            if applicant.account_status()? != AccountStatus::Active {
                inactive_pids.push(*pid);
            }
        }
        if !inactive_pids.is_empty() {
            return Err(AppError::BatchApplicantNotActive {
                registration_ids: inactive_pids,
            });
        }
    }

    let pending_count = i32::try_from(pending_part_ids.len())
        .map_err(|_| AppError::Internal("pending_count overflow".into()))?;

    // (9) 409 confirmation_required when exceeding soft target N or room limit without confirmation.
    if decision == BatchDecision::Approve && pending_count > 0 {
        let warnings = capacity_warnings(&event.capacity_counts(), pending_count, 0);
        if !warnings.is_empty() && !confirm_over_limit {
            return Err(AppError::ConfirmationRequired {
                warnings: warnings.codes(),
            });
        }
    }

    // (10) Execute mutations in ascending participation `id` order (`locked_parts`).
    let mut outbox_ids = Vec::with_capacity(pending_part_ids.len());
    let mut item_by_pid: HashMap<uuid::Uuid, BatchReviewItemOutcome> =
        HashMap::with_capacity(locked_parts.len());
    let mut approved_count = 0usize;
    let mut rejected_count = 0usize;
    let mut already_target_count = 0usize;

    match decision {
        BatchDecision::Approve => {
            for part in &locked_parts {
                if !pending_part_ids.contains(&part.id) {
                    event_tickets::Model::issue_in_tx(tx, part).await?;
                    let status_enum = part.registration_status_enum()?;
                    let effective_status = event_participations::effective_attendee_status(
                        status_enum,
                        event_status,
                        event.starts_at,
                        now_utc,
                    )
                    .to_string();
                    already_target_count += 1;
                    item_by_pid.insert(
                        part.pid,
                        BatchReviewItemOutcome {
                            id: part.pid,
                            status: part.status.clone(),
                            effective_status,
                            outcome: "already_registered",
                            ticket_issued: false,
                        },
                    );
                    continue;
                }

                let confirm_reconfirmation =
                    crate::services::rsvp_reconfirmation::is_reconfirmation_window_open_at(
                        &event, now_utc,
                    );
                let updated_part =
                    event_participations::Model::guarded_approve_attendee_with_reconfirmation(
                        tx,
                        part.id,
                        confirm_reconfirmation,
                        now,
                    )
                    .await?;

                let app = apps_by_part_id.remove(&part.id).ok_or_else(|| {
                    AppError::Internal(format!(
                        "missing attendee_applications row for participation id {}",
                        part.id
                    ))
                })?;
                let updated_app = app
                    .into_active_model()
                    .record_approval(tx, fresh_admin.id, normalized_note.clone(), "pending", now)
                    .await?;

                let _ticket = event_tickets::Model::issue_in_tx(tx, &updated_part).await?;
                if let Some(outbox_id) = outbox::insert_attendee_application_reviewed(
                    tx,
                    updated_app.id,
                    ApplicationDecision::Approved,
                )
                .await?
                {
                    outbox_ids.push(outbox_id);
                }

                let effective_status = event_participations::effective_attendee_status(
                    updated_part.registration_status_enum()?,
                    event_status,
                    event.starts_at,
                    now_utc,
                )
                .to_string();
                approved_count += 1;
                item_by_pid.insert(
                    part.pid,
                    BatchReviewItemOutcome {
                        id: part.pid,
                        status: updated_part.status,
                        effective_status,
                        outcome: "approved",
                        ticket_issued: true,
                    },
                );
            }

            if pending_count > 0 {
                events::Model::bump_registered_count_by(tx, event.id, pending_count).await?;
            }

            let items = registration_ids
                .iter()
                .map(|pid| {
                    item_by_pid.remove(pid).ok_or_else(|| {
                        AppError::Internal(format!("missing batch item outcome for {pid}"))
                    })
                })
                .collect::<Result<Vec<_>, AppError>>()?;

            Ok((
                BatchReviewOutcome {
                    event_pid: event.pid,
                    decision,
                    processed_count: items.len(),
                    approved_count,
                    rejected_count: 0,
                    already_target_count,
                    items,
                },
                outbox_ids,
            ))
        }
        BatchDecision::Reject => {
            for part in &locked_parts {
                if !pending_part_ids.contains(&part.id) {
                    let status_enum = part.registration_status_enum()?;
                    let effective_status = event_participations::effective_attendee_status(
                        status_enum,
                        event_status,
                        event.starts_at,
                        now_utc,
                    )
                    .to_string();
                    already_target_count += 1;
                    item_by_pid.insert(
                        part.pid,
                        BatchReviewItemOutcome {
                            id: part.pid,
                            status: part.status.clone(),
                            effective_status,
                            outcome: "already_rejected",
                            ticket_issued: false,
                        },
                    );
                    continue;
                }

                let prev_status = part.registration_status_enum()?;
                let was_registered = prev_status == RegistrationStatus::Registered;
                let updated_part = event_participations::Model::guarded_transition_attendee(
                    tx,
                    part.id,
                    prev_status,
                    RegistrationStatus::Rejected,
                    None,
                    now,
                )
                .await?;

                let ticket_invalidated = if was_registered {
                    events::Model::drop_registered_count(tx, event.id).await?;
                    event_tickets::Model::invalidate_for_participations_in_tx(
                        tx,
                        &[updated_part.id],
                        Some(fresh_admin.id),
                        normalized_note.as_deref(),
                        now,
                    )
                    .await?
                        > 0
                } else {
                    false
                };

                let app = apps_by_part_id.remove(&part.id).ok_or_else(|| {
                    AppError::Internal(format!(
                        "missing attendee_applications row for participation id {}",
                        part.id
                    ))
                })?;
                let updated_app = app
                    .into_active_model()
                    .record_decision(
                        tx,
                        fresh_admin.id,
                        normalized_note.clone(),
                        prev_status.as_str(),
                        now,
                    )
                    .await?
                    .into_active_model()
                    .mark_rejection_notified(tx, now)
                    .await?;

                let applicant_pid = users_by_id
                    .get(&part.user_id)
                    .ok_or_else(|| {
                        AppError::Internal(format!("missing user row id {}", part.user_id))
                    })?
                    .pid;
                AuditModel::record_in_tx(
                    tx,
                    fresh_admin.id,
                    updated_part.pid,
                    AuditPayload::AttendeeRejected {
                        event_pid: event.pid,
                        registration_id: updated_part.pid,
                        applicant_user_id: applicant_pid,
                        previous_status: prev_status.as_str(),
                        reason: normalized_note.clone().unwrap_or_default(),
                        ticket_invalidated,
                        request_id: request_id.clone(),
                    },
                )
                .await?;

                if let Some(outbox_id) = outbox::insert_attendee_application_reviewed(
                    tx,
                    updated_app.id,
                    ApplicationDecision::Rejected,
                )
                .await?
                {
                    outbox_ids.push(outbox_id);
                }

                let effective_status = event_participations::effective_attendee_status(
                    updated_part.registration_status_enum()?,
                    event_status,
                    event.starts_at,
                    now_utc,
                )
                .to_string();
                rejected_count += 1;
                item_by_pid.insert(
                    part.pid,
                    BatchReviewItemOutcome {
                        id: part.pid,
                        status: updated_part.status,
                        effective_status,
                        outcome: "rejected",
                        ticket_issued: false,
                    },
                );
            }

            let items = registration_ids
                .iter()
                .map(|pid| {
                    item_by_pid.remove(pid).ok_or_else(|| {
                        AppError::Internal(format!("missing batch item outcome for {pid}"))
                    })
                })
                .collect::<Result<Vec<_>, AppError>>()?;

            Ok((
                BatchReviewOutcome {
                    event_pid: event.pid,
                    decision,
                    processed_count: items.len(),
                    approved_count: 0,
                    rejected_count,
                    already_target_count,
                    items,
                },
                outbox_ids,
            ))
        }
    }
}

/// Transactional batch approve/reject inside a caller-owned transaction (without post-commit queue push).
#[allow(clippy::too_many_arguments)]
pub async fn batch_review_in_tx(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    event_pid: uuid::Uuid,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
    confirm_over_limit: bool,
) -> Result<BatchReviewOutcome, AppError> {
    let (outcome, _) = batch_review_in_tx_with_outbox(
        tx,
        admin,
        settings,
        event_pid,
        decision,
        registration_ids,
        review_note,
        confirm_over_limit,
    )
    .await?;
    Ok(outcome)
}

/// Execute `API-116` batch review with commit + post-commit outbox dispatch + non-PII structured log.
pub async fn batch_review(
    ctx: &AppContext,
    admin: &Actor,
    event_pid: uuid::Uuid,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
    confirm_over_limit: bool,
) -> Result<BatchReviewOutcome, AppError> {
    batch_review_with_request_id(
        ctx,
        admin,
        event_pid,
        decision,
        registration_ids,
        review_note,
        confirm_over_limit,
        None,
    )
    .await
}

/// [`batch_review`] with an optional request correlation identifier for audit logs.
#[allow(clippy::too_many_arguments)]
pub async fn batch_review_with_request_id(
    ctx: &AppContext,
    admin: &Actor,
    event_pid: uuid::Uuid,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
    confirm_over_limit: bool,
    request_id: Option<String>,
) -> Result<BatchReviewOutcome, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let settings = AppSettings::get(ctx)?;
    let _ = validate_batch_review_args(
        admin,
        &settings.registration,
        decision,
        registration_ids,
        review_note.clone(),
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (outcome, outbox_ids) = batch_review_in_tx_with_outbox_and_request_id(
        &tx,
        admin,
        &settings.registration,
        event_pid,
        decision,
        registration_ids,
        review_note,
        confirm_over_limit,
        request_id,
    )
    .await?;
    tx.commit().await?;

    for outbox_id in outbox_ids {
        outbox::enqueue_after_commit(ctx, outbox_id).await;
    }
    if outcome.approved_count > 0 || outcome.rejected_count > 0 {
        if outcome.approved_count > 0 {
            if let Some(cache) = ctx.shared_store.get::<Arc<CommunityImpactCache>>() {
                cache.invalidate().await;
            }
        }
        let changed_pids: Vec<Uuid> = outcome
            .items
            .iter()
            .filter(|i| matches!(i.outcome, "approved" | "rejected"))
            .map(|i| i.id)
            .collect();
        let mut affected_user_ids: Vec<i64> = if changed_pids.is_empty() {
            Vec::new()
        } else {
            event_participations::Entity::find()
                .filter(event_participations::Column::Pid.is_in(changed_pids))
                .all(&ctx.db)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.user_id)
                .collect()
        };
        affected_user_ids.sort_unstable();
        affected_user_ids.dedup();
        realtime::notify_registration_changed(
            ctx,
            outcome.event_pid,
            &affected_user_ids,
            outcome.approved_count > 0,
            outcome.approved_count > 0,
        );
        if outcome.rejected_count > 0 {
            realtime::notify_audit_logged(ctx);
        }
    }
    if outcome.approved_count > 0 {
        match events::Model::find_by_pid(&ctx.db, outcome.event_pid).await {
            Ok(Some(ev)) => {
                if let Err(err) =
                    crate::services::chatops::triggers::on_capacity_updated(ctx, &ev).await
                {
                    tracing::warn!(
                        event_pid = %outcome.event_pid,
                        error = %err,
                        "failed to evaluate ChatOps capacity threshold after batch review"
                    );
                }
            }
            Ok(None) => {}
            Err(err) => {
                tracing::warn!(
                    event_pid = %outcome.event_pid,
                    error = %err,
                    "failed to reload event for ChatOps capacity threshold check"
                );
            }
        }
    }

    tracing::info!(
        event_id = %outcome.event_pid,
        reviewer_id = %admin.pid,
        decision = %outcome.decision.as_str(),
        processed_count = outcome.processed_count,
        approved_count = outcome.approved_count,
        rejected_count = outcome.rejected_count,
        already_target_count = outcome.already_target_count,
        confirm_over_limit,
        "batch_review completed"
    );

    Ok(outcome)
}
