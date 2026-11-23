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
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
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
    services::{begin_locking_tx, event_staff, outbox, waitlist},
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

    // 2. event_participations FOR UPDATE
    let part = event_participations::Model::find_by_id_for_update(tx, part_pre.id)
        .await?
        .filter(|p| p.participation_type == ParticipationType::Attendee.as_str())
        .ok_or(AppError::NotFound)?;

    // 3b. attendee_applications FOR UPDATE (optional for legacy pre-v1.4 rows)
    let application = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;

    // 4. event_extra_slot_allocations FOR UPDATE (ascending id, `5.13.2`)
    let extra_slots = ExtraSlotModel::find_for_participation_for_update(tx, part.id).await?;

    // 4b. event_staff_assignments FOR SHARE (strictly before `users FOR SHARE`)
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event.status_enum()?, admin)
            .await?;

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
        extra_slots,
        applicant,
        admin_row,
        staff_role,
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
    event_staff::ensure_organizer_or_admin_candidate(tx, admin).await?;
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
    if admin.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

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

    // (4b) Lock `event_staff_assignments FOR SHARE` strictly before `users FOR SHARE`
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event.status_enum()?, admin)
            .await?;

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

    // Active caller, scoped staff check, & self-review prevention BEFORE idempotency (`7.10`, `8.12.1`, `tc_app_18`)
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
            waitlist_settings.effective_venue_limit(event.venue_capacity_limit);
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
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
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
    event_staff::ensure_organizer_or_admin_candidate(tx, admin).await?;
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
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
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
    pub waitlist_promoted_count: usize,
    pub items: Vec<BatchReviewItemOutcome>,
}

fn validate_batch_review_args(
    admin: &Actor,
    settings: &RegistrationSettings,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
) -> Result<Option<String>, AppError> {
    ensure_active_review_admin(admin)?;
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
/// 4. `event_extra_slot_allocations` (`FOR UPDATE ORDER BY id ASC`)
/// 5. `users` (`FOR SHARE ORDER BY id ASC`, covering `admin.id` and all applicants)
/// 6. Optional single `waitlist::promote_eligible_in_tx` pass after batch reject
/// 7. Leaf `outbox_events` inserts
///
/// Error precedence: `404` -> `403` (active admin + zero self-review across entire batch) ->
/// `409` (`invalid_state_transition` -> `event_not_open_for_registration` ->
/// `applicant_not_active` -> `event_full`).
#[allow(clippy::too_many_lines)]
pub async fn batch_review_in_tx_with_outbox(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    event_pid: uuid::Uuid,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
) -> Result<(BatchReviewOutcome, Vec<i64>), AppError> {
    use std::collections::{HashMap, HashSet};

    use chrono::Utc;
    use sea_orm::{ActiveModelTrait, ActiveValue::Set, IntoActiveModel};

    use crate::{
        authz::{policies, AccountStatus},
        errors::BatchStateConflict,
        models::{
            attendee_applications::{self, ApprovalPriorityFields},
            email_notifications::ApplicationDecision,
            event_extra_slot_allocations::{
                self, STATUS_ALLOCATED, STATUS_CONSUMED, STATUS_RELEASED_REJECTED,
            },
            event_tickets, users,
        },
    };

    let normalized_note =
        validate_batch_review_args(admin, settings, decision, registration_ids, review_note)?;

    // (1) Lock event FOR UPDATE (missing or Draft returns 404 before child locks / 403 / 409).
    let mut event = events::Model::find_by_pid_for_update(tx, event_pid)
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

    // (4) Lock active extra-slot allocations FOR UPDATE ORDER BY id ASC
    let active_extras =
        event_extra_slot_allocations::Model::find_active_for_participations_for_update(
            tx, &part_ids,
        )
        .await?;
    let mut extra_alloc_by_part_id: HashMap<i64, event_extra_slot_allocations::Model> =
        HashMap::with_capacity(active_extras.len());
    for alloc in active_extras {
        extra_alloc_by_part_id.insert(alloc.participation_id, alloc);
    }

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
    if !policies::can_review_attendee_applications(fresh_admin.role()?)
        || fresh_admin.account_status()? != AccountStatus::Active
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

    // (6) 409 invalid_state_transition: every item must be pending or already target_status.
    let target_status = decision.target_status();
    let mut conflicts = Vec::new();
    for pid in registration_ids {
        let part = part_by_pid[pid];
        if part.status != RegistrationStatus::Pending.as_str() && part.status != target_status {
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
        .filter(|p| p.status == RegistrationStatus::Pending.as_str())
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
                waitlist_promoted_count: 0,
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

    // Partition pending rows between general capacity and allocated targeted extra slots (v1.10).
    let mut general_pending_count: i32 = 0;
    let mut extra_pending_count: i32 = 0;
    for part in &locked_parts {
        if !pending_part_ids.contains(&part.id) {
            continue;
        }
        if let Some(esa) = extra_alloc_by_part_id.get(&part.id) {
            if esa.status != STATUS_ALLOCATED {
                return Err(AppError::Internal(format!(
                    "pending participation id {} linked to non-allocated extra slot status {}",
                    part.id, esa.status
                )));
            }
            extra_pending_count += 1;
        } else {
            general_pending_count += 1;
        }
    }

    // (9) 409 event_full (general capacity ledger; extra-slot pending rows bypass general cap)
    if decision == BatchDecision::Approve && general_pending_count > 0 {
        let needed = i64::from(event.general_registered_count) + i64::from(general_pending_count);
        if needed > i64::from(event.capacity) {
            return Err(AppError::BatchEventFull {
                capacity: event.capacity,
                registered_count: event.general_registered_count,
                seats_remaining: event.general_seats_remaining(),
                requested_count: general_pending_count,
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

                let source = if extra_alloc_by_part_id.contains_key(&part.id) {
                    CapacitySource::TargetedExtra
                } else {
                    CapacitySource::General
                };
                let updated_part =
                    event_participations::Model::guarded_approve_attendee(tx, part.id, source, now)
                        .await?;

                if let Some(esa) = extra_alloc_by_part_id.remove(&part.id) {
                    let mut esa_am = esa.into_active_model();
                    esa_am.status = Set(STATUS_CONSUMED.to_string());
                    esa_am.consumed_at = Set(Some(now));
                    esa_am.updated_at = Set(now);
                    esa_am.update(tx).await?;
                }

                let app = apps_by_part_id.remove(&part.id).ok_or_else(|| {
                    AppError::Internal(format!(
                        "missing attendee_applications row for participation id {}",
                        part.id
                    ))
                })?;
                let updated_app = app
                    .into_active_model()
                    .record_approval_review(
                        tx,
                        fresh_admin.id,
                        normalized_note.clone(),
                        ApprovalPriorityFields {
                            overridden: false,
                            override_reason: None,
                            skipped_head_participation_id: None,
                            priority_rank_at_decision: None,
                        },
                        now,
                    )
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

            if general_pending_count > 0 {
                events::Model::bump_registered_count_by(
                    tx,
                    event.id,
                    CapacitySource::General,
                    general_pending_count,
                )
                .await?;
            }
            if extra_pending_count > 0 {
                events::Model::bump_registered_count_by(
                    tx,
                    event.id,
                    CapacitySource::TargetedExtra,
                    extra_pending_count,
                )
                .await?;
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
                    waitlist_promoted_count: 0,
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

                let updated_part = event_participations::Model::guarded_transition_attendee(
                    tx,
                    part.id,
                    RegistrationStatus::Pending,
                    RegistrationStatus::Rejected,
                    None,
                    now,
                )
                .await?;

                if let Some(esa) = extra_alloc_by_part_id.remove(&part.id) {
                    let mut esa_am = esa.into_active_model();
                    esa_am.status = Set(STATUS_RELEASED_REJECTED.to_string());
                    esa_am.released_at = Set(Some(now));
                    esa_am.updated_at = Set(now);
                    esa_am.update(tx).await?;
                }

                let app = apps_by_part_id.remove(&part.id).ok_or_else(|| {
                    AppError::Internal(format!(
                        "missing attendee_applications row for participation id {}",
                        part.id
                    ))
                })?;
                let updated_app = app
                    .into_active_model()
                    .record_review(tx, fresh_admin.id, normalized_note.clone(), now)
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

            if extra_pending_count > 0 {
                events::Model::drop_allocated_extra_count_by(tx, event.id, extra_pending_count)
                    .await?;
                event.allocated_extra_count =
                    (event.allocated_extra_count - extra_pending_count).max(0);
            }

            // Run a single FIFO promotion pass only when general pending slots were freed.
            let waitlist_promoted_count = if general_pending_count > 0 {
                let promoted_outbox_ids = waitlist::promote_eligible_in_tx(tx, &mut event).await?;
                let count = promoted_outbox_ids.len();
                outbox_ids.extend(promoted_outbox_ids);
                count
            } else {
                0
            };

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
                    waitlist_promoted_count,
                    items,
                },
                outbox_ids,
            ))
        }
    }
}

/// Transactional batch approve/reject inside a caller-owned transaction (without post-commit queue push).
pub async fn batch_review_in_tx(
    tx: &DatabaseTransaction,
    admin: &Actor,
    settings: &RegistrationSettings,
    event_pid: uuid::Uuid,
    decision: BatchDecision,
    registration_ids: &[uuid::Uuid],
    review_note: Option<String>,
) -> Result<BatchReviewOutcome, AppError> {
    let (outcome, _) = batch_review_in_tx_with_outbox(
        tx,
        admin,
        settings,
        event_pid,
        decision,
        registration_ids,
        review_note,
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
) -> Result<BatchReviewOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let _ = validate_batch_review_args(
        admin,
        &settings.registration,
        decision,
        registration_ids,
        review_note.clone(),
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (outcome, outbox_ids) = batch_review_in_tx_with_outbox(
        &tx,
        admin,
        &settings.registration,
        event_pid,
        decision,
        registration_ids,
        review_note,
    )
    .await?;
    tx.commit().await?;

    for outbox_id in outbox_ids {
        outbox::enqueue_after_commit(ctx, outbox_id).await;
    }

    tracing::info!(
        event_id = %outcome.event_pid,
        reviewer_id = %admin.pid,
        decision = %outcome.decision.as_str(),
        processed_count = outcome.processed_count,
        approved_count = outcome.approved_count,
        rejected_count = outcome.rejected_count,
        already_target_count = outcome.already_target_count,
        waitlist_promoted_count = outcome.waitlist_promoted_count,
        "batch_review completed"
    );

    Ok(outcome)
}
