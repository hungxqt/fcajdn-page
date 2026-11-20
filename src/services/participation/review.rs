//! Admin attendee application approval (`API-50`, v1.10 priority & extra-slot ledgers)
//! and rejection (`API-51`) workflows.

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, DatabaseTransaction, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect,
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        _entities::users,
        attendee_applications::{
            ApprovalPriorityFields, Model as AttendeeAppModel, APPROVAL_OVERRIDE_REASON_MAX_LENGTH,
        },
        attendee_approval_priority_audits::{
            Model as PriorityAuditModel, NewApprovalPriorityAudit, PriorityAuditQueueCategory,
        },
        email_notifications::ApplicationDecision,
        event_extra_slot_allocations::{
            Model as ExtraSlotModel, STATUS_ALLOCATED, STATUS_CONSUMED, STATUS_RELEASED_REJECTED,
        },
        event_participations::{
            self, CapacitySource, GeneralPendingPriorityItem, ParticipationType, RegistrationStatus,
        },
        events::{self, EventStatus},
    },
    services::{begin_locking_tx, outbox, waitlist},
    settings::{AppSettings, RegistrationSettings, WaitlistSettings},
};

use super::validation::{
    ensure_active_review_admin, normalize_optional_approval_override_reason,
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
    pub(crate) extra_slots: Vec<ExtraSlotModel>,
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

    // 2. event_participations FOR UPDATE
    let part = event_participations::Model::find_by_id_for_update(tx, part_pre.id)
        .await?
        .filter(|p| p.participation_type == ParticipationType::Attendee.as_str())
        .ok_or(AppError::NotFound)?;

    // 3b. attendee_applications FOR UPDATE (optional for legacy pre-v1.4 rows)
    let application = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;

    // 4. event_extra_slot_allocations FOR UPDATE (ascending id, `5.13.2`)
    let extra_slots = ExtraSlotModel::find_for_participation_for_update(tx, part.id).await?;

    // 5. users FOR SHARE in ascending id order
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
        extra_slots,
        applicant,
        admin_row,
    })
}

/// Approve a `pending` attendee application inside an existing transaction (design 6.11.8 T2, 8.12.1).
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
    approve_with_priority_in_tx_with_outbox(
        tx,
        admin,
        settings,
        &WaitlistSettings::default(),
        registration_pid,
        review_note,
        false,
        None,
    )
    .await
}

/// Full v1.10 transactional attendee approval (`API-50`, design `5.13.1` #4, `5.13.2`, `FR-FAIR-02`,
/// `FR-XSLOT-05`):
/// - Branch A (`esa.status == 'allocated'`): consumes the targeted extra slot (`capacity_source = 'targeted_extra'`),
///   increments `extra_registered_count` & `registered_count`, decrements `allocated_extra_count`,
///   independent of `general_registered_count` and general priority order.
/// - Branch B (no `'allocated'` extra slot): checks `general_registered_count < base_capacity`
///   (`409 event_full`) and enforces `(registered_at ASC, id ASC)` priority among
///   `eligible_general_pending` (`409 approval_priority_violation` unless `override_priority == true`
///   with valid `override_reason`, recording `attendee_approval_priority_audits`).
#[allow(clippy::too_many_arguments)]
pub async fn approve_with_priority_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    waitlist_settings: &WaitlistSettings,
    registration_pid: &str,
    review_note: Option<String>,
    override_priority: bool,
    override_reason: Option<String>,
) -> Result<(AttendeeReviewOutcome, Option<i64>), AppError> {
    ensure_active_review_admin(admin)?;
    let cleaned_note = normalize_optional_review_note(review_note, settings)?;
    let cleaned_override_reason = normalize_optional_approval_override_reason(override_reason)?;
    let pid = parse_pid(registration_pid)?;

    // Unlocked pre-read to obtain parent `event_id` for strict DAG lock ordering (`5.13.2`).
    let part_pre = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(pid))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // (1) Lock `events FOR UPDATE`
    let mut event = events::Entity::find_by_id(part_pre.event_id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // (2) Lock all `pending` attendee rows of `event.id` plus `part_pre.id` in ascending `id` order
    let locked_parts = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(
            Condition::any()
                .add(event_participations::Column::Status.eq(RegistrationStatus::Pending.as_str()))
                .add(event_participations::Column::Id.eq(part_pre.id)),
        )
        .order_by_asc(event_participations::Column::Id)
        .lock_exclusive()
        .all(tx)
        .await?;
    let part = locked_parts
        .into_iter()
        .find(|p| p.id == part_pre.id)
        .ok_or(AppError::NotFound)?;

    // (3b) Lock `attendee_applications FOR UPDATE`
    let application = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;

    // (4) Lock `event_extra_slot_allocations FOR UPDATE` (ascending id)
    let allocs = ExtraSlotModel::find_for_participation_for_update(tx, part.id).await?;
    let allocated_slot = allocs.into_iter().find(|a| a.status == STATUS_ALLOCATED);

    // Pre-compute general priority ranks BEFORE locking `users` so `skipped_head_user_id` is locked
    // in the single ascending `users FOR SHARE` batch (`5.13.2` anti-inversion proof).
    let now_utc = Utc::now();
    let priority_ranks: Vec<GeneralPendingPriorityItem> = if allocated_slot.is_none()
        && part.status == RegistrationStatus::Pending.as_str()
        && event.is_live_published(now_utc)
    {
        event_participations::Model::eligible_general_pending_priority_ranks(tx, event.id).await?
    } else {
        Vec::new()
    };

    // (5) Lock `users (actor ∪ applicant ∪ optional skipped_head_user)` in ascending `id` `FOR SHARE`
    let mut user_ids = vec![admin.id, part.user_id];
    if let Some(head) = priority_ranks.first() {
        user_ids.push(head.user_id);
    }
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

    // Active admin & self-review prevention BEFORE idempotency (`7.10`, `8.12.1`, `tc_app_18`)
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

    let event_status = event.status_enum()?;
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
    // Q54 & FR-FAIR-06: approval allowed after registration_closes_at, strictly before starts_at.
    if event.starts_at <= now_utc {
        return Err(AppError::EventNotOpenForRegistration { reason: "started" });
    }
    if applicant.account_status()? != AccountStatus::Active {
        return Err(AppError::ApplicantNotActive);
    }

    let now = now_utc.fixed_offset();

    // Branch A: applicant holds an active `'allocated'` targeted extra slot (`FR-XSLOT-05`)
    if let Some(esa) = allocated_slot {
        let updated_part = event_participations::Model::guarded_approve_attendee(
            tx,
            part.id,
            CapacitySource::TargetedExtra,
            now,
        )
        .await?;

        let updated_app = app
            .into_active_model()
            .record_approval_review(
                tx,
                admin_row.id,
                cleaned_note,
                ApprovalPriorityFields {
                    overridden: false,
                    override_reason: None,
                    skipped_head_participation_id: None,
                    priority_rank_at_decision: None,
                },
                now,
            )
            .await?;

        let mut esa_am = esa.into_active_model();
        esa_am.status = Set(STATUS_CONSUMED.to_string());
        esa_am.consumed_at = Set(Some(now));
        esa_am.updated_at = Set(now);
        esa_am.update(tx).await?;

        events::Model::bump_registered_count(tx, event.id, CapacitySource::TargetedExtra).await?;
        event.registered_count += 1;
        event.extra_registered_count += 1;
        event.allocated_extra_count -= 1;

        crate::models::event_tickets::Model::issue_in_tx(tx, &updated_part).await?;
        let outbox_id = outbox::insert_attendee_application_reviewed(
            tx,
            updated_app.id,
            ApplicationDecision::Approved,
        )
        .await?;

        return Ok((
            AttendeeReviewOutcome {
                participation: updated_part,
                application: Some(updated_app),
                event,
                applicant,
                reviewer: Some(admin_row),
                transitioned: true,
            },
            outbox_id,
        ));
    }

    // Branch B: ordinary general ledger approval (`FR-FAIR-02`, `FR-FAIR-03`)
    if event.general_registered_count >= event.capacity {
        let effective_venue_limit =
            waitlist_settings.effective_venue_limit(Some(event.venue_capacity_limit));
        let can_grant_extra_slot = event.effective_capacity_at(now_utc) < effective_venue_limit;
        return Err(AppError::GeneralCapacityFull {
            base_capacity: event.capacity,
            general_registered_count: event.general_registered_count,
            can_grant_extra_slot,
        });
    }

    let priority_rank = priority_ranks
        .iter()
        .find(|item| item.participation_id == part.id)
        .map_or(1, |item| item.priority_rank);
    let ahead_count = (priority_rank - 1).max(0);
    let general_seats_remaining_before = event.general_seats_remaining();

    let override_meta = if ahead_count > 0 {
        let head = priority_ranks.first().ok_or_else(|| {
            AppError::Internal("ahead_count > 0 with empty priority_ranks".into())
        })?;
        if !override_priority {
            return Err(AppError::ApprovalPriorityViolation {
                head_registration_id: head.participation_pid,
                priority_rank,
                ahead_count,
                general_seats_remaining: general_seats_remaining_before,
            });
        }
        if !policies::can_override_approval_priority(&fresh_admin, part.user_id) {
            return Err(AppError::Forbidden);
        }
        let Some(reason_text) = cleaned_override_reason else {
            return Err(AppError::validation_with_params(
                "override_reason",
                "required",
                &format!(
                    "Vui lòng nhập lý do duyệt vượt thứ tự ưu tiên (1 đến {} ký tự).",
                    APPROVAL_OVERRIDE_REASON_MAX_LENGTH
                ),
                json!({
                    "min": 1,
                    "max": APPROVAL_OVERRIDE_REASON_MAX_LENGTH,
                }),
            ));
        };
        Some((head.clone(), reason_text))
    } else {
        None
    };

    let selected_queue_category = if app.waitlisted_at.is_some() {
        PriorityAuditQueueCategory::PromotedWaitlist
    } else {
        PriorityAuditQueueCategory::DirectPending
    };
    let original_registered_at = part.registered_at;

    let updated_part = event_participations::Model::guarded_approve_attendee(
        tx,
        part.id,
        CapacitySource::General,
        now,
    )
    .await?;

    let priority_fields = if let Some((ref head, ref reason_text)) = override_meta {
        ApprovalPriorityFields {
            overridden: true,
            override_reason: Some(reason_text.clone()),
            skipped_head_participation_id: Some(head.participation_id),
            priority_rank_at_decision: Some(priority_rank),
        }
    } else {
        ApprovalPriorityFields {
            overridden: false,
            override_reason: None,
            skipped_head_participation_id: None,
            priority_rank_at_decision: Some(1),
        }
    };
    let updated_app = app
        .into_active_model()
        .record_approval_review(tx, admin_row.id, cleaned_note, priority_fields, now)
        .await?;

    if let Some((head, reason_text)) = override_meta {
        PriorityAuditModel::record_in_tx(
            tx,
            NewApprovalPriorityAudit {
                event_id: event.id,
                selected_participation_id: updated_part.id,
                selected_application_id: updated_app.id,
                selected_user_id: updated_part.user_id,
                selected_registered_at: original_registered_at,
                selected_queue_category,
                priority_rank,
                ahead_count,
                skipped_head_participation_id: head.participation_id,
                skipped_head_user_id: head.user_id,
                skipped_head_registered_at: head.registered_at,
                general_seats_remaining_before,
                actor_id: admin_row.id,
                override_reason: &reason_text,
            },
        )
        .await?;
    }

    events::Model::bump_registered_count(tx, event.id, CapacitySource::General).await?;
    event.registered_count += 1;
    event.general_registered_count += 1;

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

/// Admin approve an attendee registration application (`POST /api/v1/admin/registrations/{id}/approve`, API-50).
pub async fn approve(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: Option<String>,
) -> Result<AttendeeReviewOutcome, AppError> {
    approve_v110(ctx, admin, registration_pid, review_note, false, None).await
}

/// Admin approve an attendee registration application with v1.10 priority override support (`API-50`).
pub async fn approve_v110(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: Option<String>,
    override_priority: bool,
    override_reason: Option<String>,
) -> Result<AttendeeReviewOutcome, AppError> {
    ensure_active_review_admin(admin)?;
    let settings = AppSettings::get(ctx)?;
    let cleaned_note = normalize_optional_review_note(review_note, &settings.registration)?;
    let cleaned_override_reason = normalize_optional_approval_override_reason(override_reason)?;
    let _ = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (outcome, outbox_id) = approve_with_priority_in_tx_with_outbox(
        &tx,
        admin,
        &settings.registration,
        &settings.waitlist,
        registration_pid,
        cleaned_note,
        override_priority,
        cleaned_override_reason,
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
        override_priority,
        has_note = outcome.application.as_ref().is_some_and(|a| a.review_note.is_some()),
        "attendee application approved"
    );

    Ok(outcome)
}

/// Reject a `pending` attendee application inside an existing transaction (design 6.11.8 T3, 8.12.2).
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
/// idempotent repeat). Auto-promotion outbox rows written by the transaction are not returned
/// (the outbox sweeper delivers them); use [`reject_in_tx_full`] to enqueue them.
pub async fn reject_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: &str,
) -> Result<(AttendeeReviewOutcome, Option<i64>), AppError> {
    reject_in_tx_full(tx, admin, settings, registration_pid, review_note)
        .await
        .map(|(outcome, decision, _)| (outcome, decision))
}

/// [`reject_in_tx_with_outbox`] plus the ids of the `waitlist.promoted` outbox rows written by the
/// FIFO auto-promotion that runs after T3 (D1).
pub async fn reject_in_tx_full(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    registration_pid: &str,
    review_note: &str,
) -> Result<(AttendeeReviewOutcome, Option<i64>, Vec<i64>), AppError> {
    ensure_active_review_admin(admin)?;
    let cleaned_note = normalize_required_review_note(review_note, settings)?;
    let pid = parse_pid(registration_pid)?;

    let mut ctx = lock_application_for_review(tx, admin, pid).await?;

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
            Vec::new(),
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

    let event_status = ctx.event.status_enum()?;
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
        .await?;

    let outbox_id = outbox::insert_attendee_application_reviewed(
        tx,
        updated_app.id,
        ApplicationDecision::Rejected,
    )
    .await?;

    // v1.10 (`FR-XSLOT-07.2`): if the rejected pending row held an `'allocated'` targeted extra
    // slot, release it (`released_rejected`), decrement `allocated_extra_count`, and DO NOT
    // trigger general `auto_fifo`!
    let promoted_ids = if let Some(esa) = ctx
        .extra_slots
        .into_iter()
        .find(|a| a.status == STATUS_ALLOCATED)
    {
        let mut esa_am = esa.into_active_model();
        esa_am.status = Set(STATUS_RELEASED_REJECTED.to_string());
        esa_am.released_at = Set(Some(now));
        esa_am.updated_at = Set(now);
        esa_am.update(tx).await?;
        events::Model::drop_allocated_extra_count(tx, ctx.event.id).await?;
        ctx.event.allocated_extra_count = (ctx.event.allocated_extra_count - 1).max(0);
        Vec::new()
    } else {
        // General pending row rejected: frees a general review slot -> run `auto_fifo`.
        waitlist::promote_eligible_in_tx(tx, &mut ctx.event).await?
    };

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
        promoted_ids,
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
    let (outcome, outbox_id, promoted_ids) = reject_in_tx_full(
        &tx,
        admin,
        &settings.registration,
        registration_pid,
        &cleaned_note,
    )
    .await?;
    tx.commit().await?;
    for id in outbox_id.into_iter().chain(promoted_ids) {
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
