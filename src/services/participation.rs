//! Attendee participation service (design 6.11, 8.6.6, 8.7, 8.12, 9.5, 9.10).
//!
//! Global lock order (5.6, 6.11.8):
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `attendee_applications FOR UPDATE`
//! -> `users FOR SHARE` (sorted ascending by `id`) -> outbox insert (leaf; hooked in R4).
//!
//! Only `approve_in_tx` transitions `pending -> registered` and increments `events.registered_count`.
//! Historical `rejected`/`cancelled` rows are never reactivated; re-applying inserts new rows.

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition,
    DatabaseTransaction, EntityTrait, IntoActiveModel, JoinType, QueryFilter, QueryOrder,
    QuerySelect, RelationTrait, Select,
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::{
        listing::{invalid_sort, parse_vn_search_patterns, PageParams},
        valid_json::clean_multi_line,
    },
    models::{
        _entities::{
            attendee_applications,
            event_participations::{self, Relation as ParticipationRelation},
            speaker_submissions, users,
        },
        attendee_applications::{
            pending_age_and_stalled, Model as AttendeeAppModel, APPROVAL_OVERRIDE_REASON_MAX_LENGTH,
        },
        attendee_approval_priority_audits::{
            Model as PriorityAuditModel, NewApprovalPriorityAudit, PriorityAuditQueueCategory,
        },
        email_notifications::ApplicationDecision,
        event_check_ins::{self, UserAttendanceSummary},
        event_extra_slot_allocations::{
            Model as ExtraSlotModel, STATUS_ALLOCATED, STATUS_CONSUMED, STATUS_RELEASED_CANCELLED,
            STATUS_RELEASED_REJECTED, STATUS_RELEASED_WITHDRAWN,
        },
        event_participations::{
            attendee_application_relation, CapacitySource, GeneralPendingPriorityItem,
            LifecycleFilter, ParticipationType, QueueCategory, RegistrationStatus,
        },
        events::{self, EventStatus},
    },
    services::{begin_locking_tx, fetch_page, outbox, waitlist},
    settings::{AppSettings, RegistrationSettings, WaitlistSettings},
};

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// Parse an optional `event_id` query filter into a UUID (`400 validation_failed` on malformed UUID).
pub(crate) fn parse_optional_event_id(raw: Option<&str>) -> Result<Option<Uuid>, AppError> {
    raw.map(|value| {
        Uuid::parse_str(value).map_err(|_| {
            AppError::validation(
                "event_id",
                "invalid_event_id",
                "Giá trị event_id không hợp lệ.",
            )
        })
    })
    .transpose()
}

/// `errors.reason` for an event that is not (or no longer) open for attendee applications/actions.
pub(crate) const fn not_open_reason(status: EventStatus) -> &'static str {
    match status {
        EventStatus::Cancelled => "cancelled",
        EventStatus::Completed => "completed",
        EventStatus::Draft | EventStatus::Published => "registration_closed",
    }
}

pub(crate) fn sorted_unique_pair(a: i64, b: i64) -> Vec<i64> {
    match a.cmp(&b) {
        std::cmp::Ordering::Equal => vec![a],
        std::cmp::Ordering::Less => vec![a, b],
        std::cmp::Ordering::Greater => vec![b, a],
    }
}

pub(crate) fn normalize_reason(
    raw: &str,
    settings: &RegistrationSettings,
) -> Result<String, AppError> {
    normalize_reason_for_field(raw, settings, "reason")
}

/// Normalize an attendee reason with the `settings.registration` limits, reporting errors under
/// `field` (`reason` for API-17/65, `attendee_fallback_reason` for API-21/24).
pub(crate) fn normalize_reason_for_field(
    raw: &str,
    settings: &RegistrationSettings,
    field: &str,
) -> Result<String, AppError> {
    let cleaned = clean_multi_line(raw).map_err(|_| {
        AppError::validation(field, "contains_nul", "Giá trị không được chứa ký tự NUL.")
    })?;
    let len = cleaned.chars().count();
    let params = json!({
        "min": settings.reason_min_length,
        "max": settings.reason_max_length,
    });
    if len == 0 {
        return Err(AppError::validation_with_params(
            field,
            "required",
            &format!(
                "Vui lòng nhập lý do tham gia ({} đến {} ký tự).",
                settings.reason_min_length, settings.reason_max_length
            ),
            params,
        ));
    }
    if len < settings.reason_min_length || len > settings.reason_max_length {
        return Err(AppError::validation_with_params(
            field,
            "length",
            &format!(
                "Lý do tham dự phải từ {} đến {} ký tự.",
                settings.reason_min_length, settings.reason_max_length
            ),
            params,
        ));
    }
    Ok(cleaned)
}

fn normalize_optional_review_note(
    raw: Option<String>,
    settings: &RegistrationSettings,
) -> Result<Option<String>, AppError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    let cleaned = clean_multi_line(&text).map_err(|_| {
        AppError::validation(
            "review_note",
            "contains_nul",
            "Giá trị không được chứa ký tự NUL.",
        )
    })?;
    if cleaned.is_empty() {
        return Ok(None);
    }
    if cleaned.chars().count() > settings.review_note_max_length {
        return Err(AppError::validation_with_params(
            "review_note",
            "length",
            &format!(
                "Ghi chú đánh giá tối đa {} ký tự.",
                settings.review_note_max_length
            ),
            json!({
                "min": 1,
                "max": settings.review_note_max_length,
            }),
        ));
    }
    Ok(Some(cleaned))
}

pub(crate) fn normalize_required_review_note(
    raw: &str,
    settings: &RegistrationSettings,
) -> Result<String, AppError> {
    let cleaned = clean_multi_line(raw).map_err(|_| {
        AppError::validation(
            "review_note",
            "contains_nul",
            "Giá trị không được chứa ký tự NUL.",
        )
    })?;
    let len = cleaned.chars().count();
    let params = json!({
        "min": 1,
        "max": settings.review_note_max_length,
    });
    if len == 0 {
        return Err(AppError::validation_with_params(
            "review_note",
            "required",
            &format!(
                "Vui lòng nhập lý do từ chối (1 đến {} ký tự).",
                settings.review_note_max_length
            ),
            params,
        ));
    }
    if len > settings.review_note_max_length {
        return Err(AppError::validation_with_params(
            "review_note",
            "length",
            &format!(
                "Ghi chú đánh giá phải từ 1 đến {} ký tự.",
                settings.review_note_max_length
            ),
            params,
        ));
    }
    Ok(cleaned)
}

fn normalize_optional_approval_override_reason(
    raw: Option<String>,
) -> Result<Option<String>, AppError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    let cleaned = clean_multi_line(&text).map_err(|_| {
        AppError::validation(
            "override_reason",
            "contains_nul",
            "Giá trị không được chứa ký tự NUL.",
        )
    })?;
    if cleaned.is_empty() {
        return Ok(None);
    }
    if cleaned.chars().count() > APPROVAL_OVERRIDE_REASON_MAX_LENGTH {
        return Err(AppError::validation_with_params(
            "override_reason",
            "length",
            &format!(
                "Lý do duyệt vượt thứ tự ưu tiên tối đa {} ký tự.",
                APPROVAL_OVERRIDE_REASON_MAX_LENGTH
            ),
            json!({
                "min": 1,
                "max": APPROVAL_OVERRIDE_REASON_MAX_LENGTH,
            }),
        ));
    }
    Ok(Some(cleaned))
}

/// Increment `registered_count` and `general_registered_count` on an ordinary general approval.
async fn bump_general_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    use sea_orm::ExprTrait;
    events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).add(1),
        )
        .col_expr(
            events::Column::GeneralRegisteredCount,
            Expr::col(events::Column::GeneralRegisteredCount).add(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .exec(tx)
        .await?;
    Ok(())
}

/// Consume one `'allocated'` targeted extra slot (`allocated_extra_count - 1`,
/// `extra_registered_count + 1`, `registered_count + 1`; `general_registered_count` untouched).
async fn consume_extra_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    use sea_orm::ExprTrait;
    let result = events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).add(1),
        )
        .col_expr(
            events::Column::ExtraRegisteredCount,
            Expr::col(events::Column::ExtraRegisteredCount).add(1),
        )
        .col_expr(
            events::Column::AllocatedExtraCount,
            Expr::col(events::Column::AllocatedExtraCount).sub(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .filter(events::Column::AllocatedExtraCount.gt(0))
        .exec(tx)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::Internal(format!(
            "allocated_extra_count underflow when consuming extra slot on event id {event_id}"
        )));
    }
    Ok(())
}

/// Decrement `registered_count` and `general_registered_count` (guarded > 0).
async fn drop_general_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    use sea_orm::ExprTrait;
    let result = events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).sub(1),
        )
        .col_expr(
            events::Column::GeneralRegisteredCount,
            Expr::col(events::Column::GeneralRegisteredCount).sub(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .filter(events::Column::RegisteredCount.gt(0))
        .filter(events::Column::GeneralRegisteredCount.gt(0))
        .exec(tx)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::Internal(format!(
            "general_registered_count underflow on event id {event_id}"
        )));
    }
    Ok(())
}

/// Decrement `registered_count` and `extra_registered_count` (guarded > 0; `general_registered_count` untouched).
async fn drop_extra_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    use sea_orm::ExprTrait;
    let result = events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).sub(1),
        )
        .col_expr(
            events::Column::ExtraRegisteredCount,
            Expr::col(events::Column::ExtraRegisteredCount).sub(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .filter(events::Column::RegisteredCount.gt(0))
        .filter(events::Column::ExtraRegisteredCount.gt(0))
        .exec(tx)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::Internal(format!(
            "extra_registered_count underflow on event id {event_id}"
        )));
    }
    Ok(())
}

/// Decrement `allocated_extra_count` when an `'allocated'` extra slot is withdrawn or rejected.
async fn drop_allocated_extra_counter(
    tx: &DatabaseTransaction,
    event_id: i64,
) -> Result<(), AppError> {
    use sea_orm::ExprTrait;
    let result = events::Entity::update_many()
        .col_expr(
            events::Column::AllocatedExtraCount,
            Expr::col(events::Column::AllocatedExtraCount).sub(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .filter(events::Column::AllocatedExtraCount.gt(0))
        .exec(tx)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::Internal(format!(
            "allocated_extra_count underflow on event id {event_id}"
        )));
    }
    Ok(())
}

async fn guarded_approve_attendee(
    tx: &DatabaseTransaction,
    participation_id: i64,
    capacity_source: CapacitySource,
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Result<event_participations::Model, AppError> {
    let result = event_participations::Entity::update_many()
        .col_expr(
            event_participations::Column::Status,
            Expr::value(RegistrationStatus::Registered.as_str()),
        )
        .col_expr(
            event_participations::Column::CapacitySource,
            Expr::value(Some(capacity_source.as_str().to_string())),
        )
        .col_expr(event_participations::Column::RegisteredAt, Expr::value(now))
        .col_expr(event_participations::Column::UpdatedAt, Expr::value(now))
        .filter(event_participations::Column::Id.eq(participation_id))
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Pending.as_str()))
        .exec(tx)
        .await?;
    if result.rows_affected != 1 {
        return Err(AppError::Internal(format!(
            "expected 1 participation approval transition for id {participation_id}, affected {}",
            result.rows_affected
        )));
    }
    event_participations::Entity::find_by_id(participation_id)
        .one(tx)
        .await?
        .ok_or_else(|| AppError::Internal("updated participation missing".into()))
}

pub(crate) async fn guarded_transition_attendee(
    tx: &DatabaseTransaction,
    participation_id: i64,
    from_status: RegistrationStatus,
    to_status: RegistrationStatus,
    cancelled_at: Option<DateTime<Utc>>,
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Result<event_participations::Model, AppError> {
    let mut query = event_participations::Entity::update_many()
        .col_expr(
            event_participations::Column::Status,
            Expr::value(to_status.as_str()),
        )
        .col_expr(event_participations::Column::UpdatedAt, Expr::value(now))
        .filter(event_participations::Column::Id.eq(participation_id))
        .filter(event_participations::Column::Status.eq(from_status.as_str()));

    if let Some(ts) = cancelled_at {
        query = query.col_expr(
            event_participations::Column::CancelledAt,
            Expr::value(Some(ts.fixed_offset())),
        );
    }

    let result = query.exec(tx).await?;
    if result.rows_affected != 1 {
        return Err(AppError::Internal(format!(
            "expected 1 participation transition ({} -> {}) for id {participation_id}, affected {}",
            from_status.as_str(),
            to_status.as_str(),
            result.rows_affected
        )));
    }
    event_participations::Entity::find_by_id(participation_id)
        .one(tx)
        .await?
        .ok_or_else(|| AppError::Internal("updated participation missing".into()))
}

// ---------------------------------------------------------------------------------------------
// Attendee application write paths (T1 apply, T2 approve, T3 reject, T4/T5 cancel)
// ---------------------------------------------------------------------------------------------

/// Per-user conflict checks of API-17 / API-65 over all locked `(event, user)` rows, in
/// ascending id order: `already_registered`, `already_applied`, `already_waitlisted` (v1.7) and
/// `participation_conflict` (speaker `pending`/`approved`). Returns the number of attendee rows
/// (all statuses) for the `max_applications_per_event` quota.
pub(crate) async fn check_attendee_conflicts(
    tx: &DatabaseTransaction,
    participations: &[event_participations::Model],
) -> Result<u64, AppError> {
    let mut attendee_attempts: u64 = 0;
    for p in participations {
        if p.participation_type == ParticipationType::Attendee.as_str() {
            attendee_attempts += 1;
        }
        match (p.participation_type.as_str(), p.status.as_str()) {
            ("attendee", "registered") => {
                return Err(AppError::AlreadyRegistered {
                    registration_id: Some(p.pid),
                });
            }
            ("attendee", "pending") => {
                return Err(AppError::AlreadyApplied {
                    registration_id: Some(p.pid),
                });
            }
            ("attendee", "waitlisted") => {
                return Err(AppError::AlreadyWaitlisted {
                    registration_id: Some(p.pid),
                });
            }
            ("speaker", "pending" | "approved") => {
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
            _ => {}
        }
    }
    Ok(attendee_attempts)
}

/// Submit a new attendee registration application inside an existing transaction (design 6.11.8, T1).
///
/// Lock order: `events FOR UPDATE` -> `event_participations FOR UPDATE` -> outbox insert (leaf).
/// Does NOT modify `events` or hold a seat (`registered_count` is untouched).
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

    let closes_at = event.registration_closes_at.unwrap_or(event.starts_at);
    if Utc::now() >= closes_at {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(event_status),
        });
    }

    // 2. Lock all (event_id, user_id) rows across history & types in ascending id order
    let participations =
        event_participations::Model::find_all_for_update(tx, event.id, actor.id).await?;

    // 3. Exclusivity, active-status, and per-event application limit checks
    let attendee_attempts = check_attendee_conflicts(tx, &participations).await?;

    if attendee_attempts >= settings.max_applications_per_event {
        return Err(AppError::ApplicationLimitReached {
            limit: settings.max_applications_per_event,
        });
    }

    // Capacity check (no seat held, Q53) plus the v1.7 Bypass Guard: a direct application never
    // overtakes a non-empty (eligible) waiting list (D2, v1.10 `FR-FAIR-03`).
    if event.general_registered_count >= event.capacity
        || waitlist::eligible_waitlist_count(tx, event.id).await? > 0
    {
        return Err(AppError::EventFull {
            capacity: Some(event.capacity),
            waitlist_available: Some(true),
        });
    }

    // 4. Insert NEW pending participation and 1:1 attendee_application (never reactivate)
    let now = Utc::now().fixed_offset();
    let part_model = event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        user_id: Set(actor.id),
        participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
        status: Set(RegistrationStatus::Pending.as_str().to_string()),
        registered_at: Set(now),
        cancelled_at: Set(None),
        ..Default::default()
    };
    let participation = part_model.insert(tx).await?;

    let app_model = attendee_applications::ActiveModel {
        pid: Set(Uuid::new_v4()),
        participation_id: Set(participation.id),
        participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
        reason: Set(cleaned_reason),
        submitted_at: Set(now),
        reviewed_by: Set(None),
        reviewed_at: Set(None),
        review_note: Set(None),
        ..Default::default()
    };
    let application = app_model.insert(tx).await?;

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
    let (participation, application, event, outbox_id) = apply_in_tx_with_outbox(
        &tx,
        actor,
        &settings.registration,
        event_pid,
        &cleaned_reason,
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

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
    let part = event_participations::Entity::find_by_id(part_pre.id)
        .lock_exclusive()
        .one(tx)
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
        crate::models::event_participations::Model::eligible_general_pending_priority_ranks(
            tx, event.id,
        )
        .await?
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
        let updated_part =
            guarded_approve_attendee(tx, part.id, CapacitySource::TargetedExtra, now).await?;

        let mut app_am = app.into_active_model();
        app_am.reviewed_by = Set(Some(admin_row.id));
        app_am.reviewed_at = Set(Some(now));
        app_am.review_note = Set(cleaned_note);
        app_am.approval_priority_overridden = Set(false);
        app_am.approval_override_reason = Set(None);
        app_am.approval_skipped_head_participation_id = Set(None);
        app_am.approval_priority_rank_at_decision = Set(None);
        app_am.updated_at = Set(now);
        let updated_app = app_am.update(tx).await?;

        let mut esa_am = esa.into_active_model();
        esa_am.status = Set(STATUS_CONSUMED.to_string());
        esa_am.consumed_at = Set(Some(now));
        esa_am.updated_at = Set(now);
        esa_am.update(tx).await?;

        consume_extra_counter(tx, event.id).await?;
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

    let updated_part = guarded_approve_attendee(tx, part.id, CapacitySource::General, now).await?;

    let mut app_am = app.into_active_model();
    app_am.reviewed_by = Set(Some(admin_row.id));
    app_am.reviewed_at = Set(Some(now));
    app_am.review_note = Set(cleaned_note);
    if let Some((ref head, ref reason_text)) = override_meta {
        app_am.approval_priority_overridden = Set(true);
        app_am.approval_override_reason = Set(Some(reason_text.clone()));
        app_am.approval_skipped_head_participation_id = Set(Some(head.participation_id));
        app_am.approval_priority_rank_at_decision = Set(Some(priority_rank));
    } else {
        app_am.approval_priority_overridden = Set(false);
        app_am.approval_override_reason = Set(None);
        app_am.approval_skipped_head_participation_id = Set(None);
        app_am.approval_priority_rank_at_decision = Set(Some(1));
    }
    app_am.updated_at = Set(now);
    let updated_app = app_am.update(tx).await?;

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

    bump_general_counter(tx, event.id).await?;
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
    let updated_part = guarded_transition_attendee(
        tx,
        ctx.part.id,
        RegistrationStatus::Pending,
        RegistrationStatus::Rejected,
        None,
        now,
    )
    .await?;

    let mut app_am = app.into_active_model();
    app_am.reviewed_by = Set(Some(ctx.admin_row.id));
    app_am.reviewed_at = Set(Some(now));
    app_am.review_note = Set(Some(cleaned_note));
    app_am.updated_at = Set(now);
    let updated_app = app_am.update(tx).await?;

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
        drop_allocated_extra_counter(tx, ctx.event.id).await?;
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

/// Withdraw a `pending` attendee application (T4) or cancel a `registered` registration (T5)
/// inside an existing transaction (design 6.11.8, 8.7.2).
///
/// Returns `(participation, application, event, previous_status)` where `previous_status` is the
/// post-lock status observed before any transition. Auto-promotion outbox rows written by the
/// transaction are not returned (the outbox sweeper delivers them); use [`cancel_in_tx_full`] to
/// enqueue them.
pub async fn cancel_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    owned: &event_participations::Model,
) -> Result<
    (
        event_participations::Model,
        Option<AttendeeAppModel>,
        events::Model,
        String,
    ),
    AppError,
> {
    cancel_in_tx_full(tx, actor, owned)
        .await
        .map(|(part, app, event, prev, _)| (part, app, event, prev))
}

/// [`cancel_in_tx`] plus the ids of the `waitlist.promoted` outbox rows written by the FIFO
/// auto-promotion that runs after T4 and T5 (D1). T9 (`waitlisted -> cancelled`) never promotes.
pub async fn cancel_in_tx_full(
    tx: &DatabaseTransaction,
    actor: &Actor,
    owned: &event_participations::Model,
) -> Result<
    (
        event_participations::Model,
        Option<AttendeeAppModel>,
        events::Model,
        String,
        Vec<i64>,
    ),
    AppError,
> {
    // 1. events FOR UPDATE
    let mut event = events::Entity::find_by_id(owned.event_id)
        .lock_exclusive()
        .one(tx)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;

    // 2. event_participations FOR UPDATE
    let part = event_participations::Entity::find_by_id(owned.id)
        .lock_exclusive()
        .one(tx)
        .await?
        .filter(|r| {
            policies::can_cancel_own_participation(actor.id, r.user_id)
                && r.participation_type == ParticipationType::Attendee.as_str()
        })
        .ok_or(AppError::NotFound)?;

    let prev_status = part.status.clone();

    // 3b. attendee_applications FOR UPDATE (optional for legacy pre-v1.4 rows)
    let app = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;

    // 4. event_extra_slot_allocations FOR UPDATE (ascending id, `5.13.2`)
    let extra_slots = ExtraSlotModel::find_for_participation_for_update(tx, part.id).await?;

    // 5. Idempotent return if already cancelled
    if part.status == RegistrationStatus::Cancelled.as_str() {
        return Ok((part, app, event, prev_status, Vec::new()));
    }

    // 6. Rejected applications cannot be cancelled/withdrawn
    if part.status == RegistrationStatus::Rejected.as_str() {
        return Err(AppError::RegistrationNotActive {
            status: Some(part.status),
        });
    }

    // 7. Event status check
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

    let now_utc = Utc::now();
    let now = now_utc.fixed_offset();

    // 8. Branch strictly on post-lock status (T4 vs T5 vs T9, v1.10 `FR-XSLOT-07`)
    let (updated_part, promoted_ids) =
        cancel_attendee_after_locks_in_tx(tx, &mut event, part, extra_slots, now_utc, now, true)
            .await?;

    Ok((updated_part, app, event, prev_status, promoted_ids))
}

async fn cancel_attendee_after_locks_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
    part: event_participations::Model,
    extra_slots: Vec<crate::models::_entities::event_extra_slot_allocations::Model>,
    now_utc: DateTime<Utc>,
    now: chrono::DateTime<chrono::FixedOffset>,
    enforce_deadlines: bool,
) -> Result<(event_participations::Model, Vec<i64>), AppError> {
    let mut promote = false;
    let updated_part = match RegistrationStatus::from_str(&part.status)? {
        // T9: leaving the waiting list never frees a seat or a pending slot.
        RegistrationStatus::Waitlisted => {
            if enforce_deadlines && now_utc >= event.starts_at {
                return Err(AppError::WithdrawalWindowClosed);
            }
            guarded_transition_attendee(
                tx,
                part.id,
                RegistrationStatus::Waitlisted,
                RegistrationStatus::Cancelled,
                Some(now_utc),
                now,
            )
            .await?
        }
        RegistrationStatus::Pending => {
            if enforce_deadlines && now_utc >= event.starts_at {
                return Err(AppError::WithdrawalWindowClosed);
            }
            let updated = guarded_transition_attendee(
                tx,
                part.id,
                RegistrationStatus::Pending,
                RegistrationStatus::Cancelled,
                Some(now_utc),
                now,
            )
            .await?;
            if let Some(esa) = extra_slots
                .into_iter()
                .find(|a| a.status == STATUS_ALLOCATED)
            {
                let mut esa_am = esa.into_active_model();
                esa_am.status = Set(STATUS_RELEASED_WITHDRAWN.to_string());
                esa_am.released_at = Set(Some(now));
                esa_am.updated_at = Set(now);
                esa_am.update(tx).await?;
                drop_allocated_extra_counter(tx, event.id).await?;
                event.allocated_extra_count = (event.allocated_extra_count - 1).max(0);
                // Withdrawing a targeted extra-slot pending row never opens a general review slot!
                promote = false;
            } else {
                promote = true;
            }
            updated
        }
        RegistrationStatus::Registered => {
            if enforce_deadlines {
                let deadline = event.cancellation_deadline.unwrap_or(event.starts_at);
                if now_utc >= deadline {
                    return Err(AppError::CancellationWindowClosed);
                }
            }
            let cap_source = part.capacity_source_enum()?;
            let updated = guarded_transition_attendee(
                tx,
                part.id,
                RegistrationStatus::Registered,
                RegistrationStatus::Cancelled,
                Some(now_utc),
                now,
            )
            .await?;
            match cap_source {
                Some(CapacitySource::TargetedExtra) => {
                    if let Some(esa) = extra_slots
                        .into_iter()
                        .find(|a| a.status == STATUS_CONSUMED)
                    {
                        let mut esa_am = esa.into_active_model();
                        esa_am.status = Set(STATUS_RELEASED_CANCELLED.to_string());
                        esa_am.released_at = Set(Some(now));
                        esa_am.updated_at = Set(now);
                        esa_am.update(tx).await?;
                    }
                    drop_extra_counter(tx, event.id).await?;
                    event.registered_count -= 1;
                    event.extra_registered_count -= 1;
                    // Never decrement `general_registered_count` and never trigger general `auto_fifo`!
                    promote = false;
                }
                Some(CapacitySource::General) | None => {
                    drop_general_counter(tx, event.id).await?;
                    event.registered_count -= 1;
                    event.general_registered_count -= 1;
                    promote = true;
                }
            }
            updated
        }
        RegistrationStatus::Rejected | RegistrationStatus::Cancelled => {
            return Err(AppError::Internal(format!(
                "unexpected registration status after guard: {}",
                part.status
            )));
        }
    };

    // General T4 and T5 free a general pending slot or general seat: promote FIFO head (`FR-FAIR-07`).
    let promoted_ids = if promote {
        waitlist::promote_eligible_in_tx(tx, event).await?
    } else {
        Vec::new()
    };

    Ok((updated_part, promoted_ids))
}

/// Shared deactivation primitive for `identity::deactivate_account` (`API-90`).
/// Caller must already hold `events FOR UPDATE` and `part FOR UPDATE` on `event`.
/// Locks `attendee_applications` and `event_extra_slot_allocations` before transitioning,
/// freeing v1.10 two-ledger counters / extra slots and auto-promoting eligible general waitlist rows.
pub(crate) async fn deactivate_attendee_participation_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
    part: event_participations::Model,
    now_utc: DateTime<Utc>,
    now_fixed: chrono::DateTime<chrono::FixedOffset>,
) -> Result<Vec<i64>, AppError> {
    let _app = AttendeeAppModel::find_by_participation_id_for_update(tx, part.id).await?;
    let extra_slots = ExtraSlotModel::find_for_participation_for_update(tx, part.id).await?;
    let (_, promoted_ids) =
        cancel_attendee_after_locks_in_tx(tx, event, part, extra_slots, now_utc, now_fixed, false)
            .await?;
    Ok(promoted_ids)
}

/// Withdraw/cancel the actor's own attendee application or registration (`API-20`), returning any linked application.
pub async fn cancel_with_application(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<
    (
        event_participations::Model,
        Option<AttendeeAppModel>,
        events::Model,
    ),
    AppError,
> {
    let pid = parse_pid(registration_pid)?;

    // Pre-read owner-scoped attendee record before acquiring locks
    let owned = event_participations::Model::find_own_attendee_by_pid(&ctx.db, pid, actor.id)
        .await?
        .filter(|r| policies::can_cancel_own_participation(actor.id, r.user_id))
        .ok_or(AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (registration, application, event, prev_status, promoted_ids) =
        cancel_in_tx_full(&tx, actor, &owned).await?;
    tx.commit().await?;
    for id in promoted_ids {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %registration.pid,
        actor_pid = %actor.pid,
        previous_status = %prev_status,
        "attendee registration cancelled"
    );

    Ok((registration, application, event))
}

/// Withdraw/cancel the actor's own attendee participation (`API-20`).
pub async fn cancel(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<(event_participations::Model, events::Model), AppError> {
    let (registration, _, event) = cancel_with_application(ctx, actor, registration_pid).await?;
    Ok((registration, event))
}

// ---------------------------------------------------------------------------------------------
// Read, list, queue & summary queries (API-18, API-19, API-36, API-52, API-53)
// ---------------------------------------------------------------------------------------------

fn invalid_status() -> AppError {
    AppError::validation("status", "invalid_status", "Giá trị status không hợp lệ.")
}

fn parse_status(raw: Option<&str>) -> Result<Option<RegistrationStatus>, AppError> {
    raw.map(|v| RegistrationStatus::from_str(v).map_err(|_| invalid_status()))
        .transpose()
}

/// `time` query parameter of `/me/*` lists relative to `event.starts_at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeFilter {
    Upcoming,
    Past,
    #[default]
    All,
}

/// `sort` of `GET /me/registrations` (`applied_at`/`-applied_at`, aliasing `registered_at`/`-registered_at`,
/// plus `event_starts_at`/`-event_starts_at`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MySort {
    AppliedAtAsc,
    #[default]
    AppliedAtDesc,
    EventStartsAtAsc,
    EventStartsAtDesc,
}

/// Parsed filter of `GET /me/registrations` (API-18).
#[derive(Debug, Default)]
pub struct MyRegistrationFilter {
    pub status: Option<RegistrationStatus>,
    pub time: TimeFilter,
    pub event_id: Option<Uuid>,
    pub sort: MySort,
}

/// Parse the `time` query parameter (`upcoming`, `past`, `all`; default `all`) for `/me/*` lists.
///
/// # Errors
/// `validation_failed` on `time` (`invalid_time`) for any other value.
pub fn parse_time_filter(value: Option<&str>) -> Result<TimeFilter, AppError> {
    match value {
        None | Some("all") => Ok(TimeFilter::All),
        Some("upcoming") => Ok(TimeFilter::Upcoming),
        Some("past") => Ok(TimeFilter::Past),
        Some(_) => Err(AppError::validation(
            "time",
            "invalid_time",
            "Giá trị time không hợp lệ.",
        )),
    }
}

/// Apply `TimeFilter` on an already-joined `events` query in SQL before pagination.
pub(crate) fn apply_event_time_filter<E: EntityTrait>(
    select: Select<E>,
    time: TimeFilter,
) -> Select<E> {
    let now = Utc::now().fixed_offset();
    match time {
        TimeFilter::Upcoming => select.filter(events::Column::StartsAt.gte(now)),
        TimeFilter::Past => select.filter(events::Column::StartsAt.lt(now)),
        TimeFilter::All => select,
    }
}

impl MyRegistrationFilter {
    /// Parse `status`, `time`, and `sort` (legacy 3-arg compatibility wrapper without `event_id`).
    pub fn parse(
        status: Option<&str>,
        time: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        Self::parse_v14(status, time, None, sort)
    }

    /// Parse `status`, `time`, optional `event_id` UUID, and `sort` (`-applied_at` default).
    pub fn parse_v14(
        status: Option<&str>,
        time: Option<&str>,
        event_id: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let status = parse_status(status)?;
        let time = parse_time_filter(time)?;
        let event_id = parse_optional_event_id(event_id)?;
        let sort = match sort {
            None | Some("-applied_at") | Some("-registered_at") => MySort::AppliedAtDesc,
            Some("applied_at") | Some("registered_at") => MySort::AppliedAtAsc,
            Some("event_starts_at") => MySort::EventStartsAtAsc,
            Some("-event_starts_at") => MySort::EventStartsAtDesc,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self {
            status,
            time,
            event_id,
            sort,
        })
    }
}

/// One item in `GET /me/registrations` / `GET /me/registrations/{id}` (v1.4).
#[derive(Debug, Clone)]
pub struct MyApplicationRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub event: events::Model,
    /// `pid` of the speaker submission a fallback application originates from (v1.7).
    pub source_submission_pid: Option<Uuid>,
    /// 1-based FIFO position among eligible waitlisted rows (D7); `None` unless it applies.
    pub waitlist_position: Option<i64>,
}

/// `pid` of the source speaker submissions of `applications`, keyed by submission id.
pub(crate) async fn source_submission_pids<'a, I>(
    db: &impl sea_orm::ConnectionTrait,
    applications: I,
) -> Result<HashMap<i64, Uuid>, AppError>
where
    I: IntoIterator<Item = &'a AttendeeAppModel>,
{
    let ids: Vec<i64> = applications
        .into_iter()
        .filter_map(|a| a.source_speaker_submission_id)
        .collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(speaker_submissions::Entity::find()
        .filter(speaker_submissions::Column::Id.is_in(ids))
        .all(db)
        .await?
        .into_iter()
        .map(|s| (s.id, s.pid))
        .collect())
}

/// `GET /me/registrations`: caller's historical & active attendee applications with application metadata.
pub async fn list_mine_with_applications(
    ctx: &AppContext,
    actor: &Actor,
    filter: MyRegistrationFilter,
    page: &PageParams,
) -> Result<PageResponse<MyApplicationRow>, AppError> {
    let mut select = event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::UserId.eq(actor.id));

    if let Some(status) = filter.status {
        select = select.filter(event_participations::Column::Status.eq(status.as_str()));
    }
    if let Some(event_pid) = filter.event_id {
        select = select.filter(events::Column::Pid.eq(event_pid));
    }
    let select = apply_event_time_filter(select, filter.time);
    let select = match filter.sort {
        MySort::AppliedAtAsc => select
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id),
        MySort::AppliedAtDesc => select
            .order_by_desc(event_participations::Column::RegisteredAt)
            .order_by_desc(event_participations::Column::Id),
        MySort::EventStartsAtAsc => select
            .order_by_asc(events::Column::StartsAt)
            .order_by_asc(event_participations::Column::Id),
        MySort::EventStartsAtDesc => select
            .order_by_desc(events::Column::StartsAt)
            .order_by_desc(event_participations::Column::Id),
    };

    let fetched = fetch_page(&ctx.db, select, page).await?;
    let mut event_ids: Vec<i64> = fetched.page.iter().map(|r| r.event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();

    let by_event_id: HashMap<i64, events::Model> = if event_ids.is_empty() {
        HashMap::new()
    } else {
        events::Entity::find()
            .filter(events::Column::Id.is_in(event_ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|e| (e.id, e))
            .collect()
    };

    let part_ids: Vec<i64> = fetched.page.iter().map(|r| r.id).collect();
    let apps_by_part_id =
        AttendeeAppModel::find_map_by_participation_ids(&ctx.db, &part_ids).await?;
    let source_pids = source_submission_pids(&ctx.db, apps_by_part_id.values()).await?;
    // Waiting-list positions only matter for the actor's own waitlisted rows of published events.
    let waitlisted_event_ids: Vec<i64> = fetched
        .page
        .iter()
        .filter(|r| r.status == RegistrationStatus::Waitlisted.as_str())
        .map(|r| r.event_id)
        .collect();
    let positions = waitlist::fifo_positions_for_events(&ctx.db, &waitlisted_event_ids).await?;
    let actor_active = actor.status == AccountStatus::Active;

    let mut rows = Vec::with_capacity(fetched.page.len());
    for part in fetched.page {
        let event = by_event_id
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without event".into()))?;
        let application = apps_by_part_id.get(&part.id).cloned();
        let source_submission_pid = application
            .as_ref()
            .and_then(|a| a.source_speaker_submission_id)
            .and_then(|id| source_pids.get(&id).copied());
        let waitlist_position = if actor_active && waitlist::position_applies(&part, &event) {
            positions.get(&part.id).copied()
        } else {
            None
        };
        rows.push(MyApplicationRow {
            participation: part,
            application,
            event,
            source_submission_pid,
            waitlist_position,
        });
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// `GET /me/registrations/{id}`: caller's own attendee application/registration with optional application row.
pub async fn get_mine_with_application(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
) -> Result<MyApplicationRow, AppError> {
    let pid = parse_pid(pid)?;
    let part = event_participations::Model::find_own_attendee_by_pid(&ctx.db, pid, actor.id)
        .await?
        .filter(|r| policies::can_view_own_participation(actor.id, r.user_id))
        .ok_or(AppError::NotFound)?;
    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;
    let application = AttendeeAppModel::find_by_participation_id(&ctx.db, part.id).await?;
    let source_submission_pid = match application
        .as_ref()
        .and_then(|a| a.source_speaker_submission_id)
    {
        Some(id) => speaker_submissions::Entity::find_by_id(id)
            .one(&ctx.db)
            .await?
            .map(|s| s.pid),
        None => None,
    };
    let waitlist_position = if actor.status == AccountStatus::Active {
        waitlist::waitlist_position_for_event(&ctx.db, &part, &event).await?
    } else {
        None
    };
    Ok(MyApplicationRow {
        participation: part,
        application,
        event,
        source_submission_pid,
        waitlist_position,
    })
}

/// Compatibility wrapper for `GET /me/registrations` until R3 updates `controllers/registrations.rs`.
pub async fn list_mine(
    ctx: &AppContext,
    actor: &Actor,
    filter: MyRegistrationFilter,
    page: &PageParams,
) -> Result<PageResponse<(event_participations::Model, events::Model)>, AppError> {
    let res = list_mine_with_applications(ctx, actor, filter, page).await?;
    Ok(PageResponse {
        page: res
            .page
            .into_iter()
            .map(|r| (r.participation, r.event))
            .collect(),
        meta: res.meta,
    })
}

/// Compatibility wrapper for `GET /me/registrations/{id}` until R3 updates `controllers/registrations.rs`.
pub async fn get_mine(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
) -> Result<(event_participations::Model, events::Model), AppError> {
    let row = get_mine_with_application(ctx, actor, pid).await?;
    Ok((row.participation, row.event))
}

/// Parsed filter of per-event attendee list (`GET /api/v1/admin/events/{event_id}/registrations`, API-36).
#[derive(Debug)]
pub struct AttendeeFilter {
    pub status: RegistrationStatus,
    pub q: Option<String>,
    pub descending: bool,
}

impl AttendeeFilter {
    pub fn parse(status: Option<&str>, sort: Option<&str>) -> Result<Self, AppError> {
        Self::parse_with_q(status, None, sort)
    }

    pub fn parse_with_q(
        status: Option<&str>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let status = parse_status(status)?.unwrap_or(RegistrationStatus::Registered);
        let q = q
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref query) = q {
            let _ = parse_vn_search_patterns(query)?;
        }
        let descending = match sort {
            None | Some("applied_at") | Some("registered_at") => false,
            Some("-applied_at") | Some("-registered_at") => true,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self {
            status,
            q,
            descending,
        })
    }

    #[must_use]
    pub fn with_q(mut self, q: Option<String>) -> Self {
        self.q = q.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        self
    }
}

/// Summary counts for `GET /api/v1/admin/events/{event_id}/registrations` (API-36, design 8.6.6, 8.24.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttendeeSummary {
    pub waitlisted: i64,
    pub pending: i64,
    pub registered: i64,
    pub checked_in: i64,
    pub rejected: i64,
    pub cancelled: i64,
    pub capacity: i32,
    pub seats_remaining: i32,
    pub base_capacity: i32,
    pub general_registered: i32,
    pub extra_registered: i32,
    pub allocated_extra: i32,
    pub active_allocated_extra: i32,
    pub expired_extra: i64,
    pub effective_capacity: i32,
    pub stalled_pending: i64,
}

/// One attendee/application row for `list_attendees_v14` (API-36).
#[derive(Debug, Clone)]
pub struct AttendeeApplicationRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub attendee: users::Model,
    pub email: Option<String>,
    pub reviewer: Option<users::Model>,
    /// `pid` of the source speaker submission of a fallback application (v1.7).
    pub source_submission_pid: Option<Uuid>,
    /// Admin who promoted a waitlisted entry (`None` for auto-promotion or no promotion).
    pub promoted_by_user: Option<users::Model>,
    /// Recorded check-in for this registered attendee (`API-36`, v1.8).
    pub check_in: Option<event_check_ins::Model>,
}

/// Legacy single attendee item for compatibility until R3 updates `controllers/admin_events.rs`.
#[derive(Debug, Clone)]
pub struct AttendeeRow {
    pub registration: event_participations::Model,
    pub attendee_pid: Uuid,
    pub name: String,
    pub email: Option<String>,
}

async fn batch_load_users_and_apps(
    ctx: &AppContext,
    parts: &[event_participations::Model],
) -> Result<(HashMap<i64, AttendeeAppModel>, HashMap<i64, users::Model>), AppError> {
    let part_ids: Vec<i64> = parts.iter().map(|r| r.id).collect();
    let apps = AttendeeAppModel::find_map_by_participation_ids(&ctx.db, &part_ids).await?;

    let mut user_ids: Vec<i64> = parts.iter().map(|r| r.user_id).collect();
    user_ids.extend(apps.values().filter_map(|a| a.reviewed_by));
    user_ids.extend(apps.values().filter_map(|a| a.promoted_by));
    user_ids.sort_unstable();
    user_ids.dedup();

    let users_by_id: HashMap<i64, users::Model> = if user_ids.is_empty() {
        HashMap::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(user_ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect()
    };

    Ok((apps, users_by_id))
}

/// List attendee participations and applications of one event with summary counts (API-36, design 8.6.6).
pub async fn list_attendees_v14(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    filter: AttendeeFilter,
    page: &PageParams,
) -> Result<(PageResponse<AttendeeApplicationRow>, AttendeeSummary), AppError> {
    if !policies::can_manage_events(actor.role, actor.status)
        || !policies::can_view_attendees(actor.role)
    {
        return Err(AppError::Forbidden);
    }
    let pid = parse_pid(event_pid)?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let mut select = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(filter.status.as_str()));

    if let Some(q) = filter.q.as_deref() {
        let (folded_pattern, raw_pattern) = parse_vn_search_patterns(q)?;
        select = select
            .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
            .filter(
                Condition::any()
                    .add(Expr::cust_with_values(
                        r#"public.f_vn_fold("users"."name") LIKE $1 ESCAPE chr(92)"#,
                        [folded_pattern],
                    ))
                    .add(Expr::cust_with_values(
                        r#"lower("users"."email") LIKE $1 ESCAPE chr(92)"#,
                        [raw_pattern],
                    )),
            );
    }

    let select = if filter.descending {
        select
            .order_by_desc(event_participations::Column::RegisteredAt)
            .order_by_desc(event_participations::Column::Id)
    } else {
        select
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id)
    };

    let fetched = fetch_page(&ctx.db, select, page).await?;
    let (apps, users_by_id) = batch_load_users_and_apps(ctx, &fetched.page).await?;
    let source_pids = source_submission_pids(&ctx.db, apps.values()).await?;
    let registered_user_ids: Vec<i64> = fetched
        .page
        .iter()
        .filter(|p| p.status == RegistrationStatus::Registered.as_str())
        .map(|p| p.user_id)
        .collect();
    let check_ins_by_user = event_check_ins::Model::event_attendee_check_ins_map(
        &ctx.db,
        event.id,
        &registered_user_ids,
    )
    .await?;
    let show_email = policies::can_view_attendees(actor.role);

    let mut rows = Vec::with_capacity(fetched.page.len());
    for part in fetched.page {
        let attendee = users_by_id
            .get(&part.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without user".into()))?;
        let application = apps.get(&part.id).cloned();
        let reviewer = application
            .as_ref()
            .and_then(|a| a.reviewed_by)
            .and_then(|id| users_by_id.get(&id).cloned());
        let email = show_email.then(|| attendee.email.clone());
        let source_submission_pid = application
            .as_ref()
            .and_then(|a| a.source_speaker_submission_id)
            .and_then(|id| source_pids.get(&id).copied());
        let promoted_by_user = application
            .as_ref()
            .and_then(|a| a.promoted_by)
            .and_then(|id| users_by_id.get(&id).cloned());
        let check_in = (part.status == RegistrationStatus::Registered.as_str())
            .then(|| check_ins_by_user.get(&part.user_id).cloned())
            .flatten();
        rows.push(AttendeeApplicationRow {
            participation: part,
            application,
            attendee,
            email,
            reviewer,
            source_submission_pid,
            promoted_by_user,
            check_in,
        });
    }

    let status_counts: Vec<(String, i64)> = event_participations::Entity::find()
        .select_only()
        .column(event_participations::Column::Status)
        .column_as(event_participations::Column::Id.count(), "cnt")
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .group_by(event_participations::Column::Status)
        .into_tuple::<(String, i64)>()
        .all(&ctx.db)
        .await?;

    let mut waitlisted = 0_i64;
    let mut pending = 0_i64;
    let mut rejected = 0_i64;
    let mut cancelled = 0_i64;
    for (st, cnt) in status_counts {
        match st.as_str() {
            "waitlisted" => waitlisted = cnt,
            "pending" => pending = cnt,
            "rejected" => rejected = cnt,
            "cancelled" => cancelled = cnt,
            _ => {}
        }
    }

    let checked_in =
        event_check_ins::Model::count_event_attendee_check_ins(&ctx.db, event.id).await?;
    let settings = AppSettings::get(ctx)?;
    let now = Utc::now();
    let event_status = event.status_enum()?;
    let slot_counts = ExtraSlotModel::status_counts_for_event(&ctx.db, event.id).await?;
    let expired_extra = slot_counts.effective_expired_count(
        event_status,
        event.starts_at,
        now,
        event.allocated_extra_count,
    );
    let stalled_map = AttendeeAppModel::stalled_pending_stats_by_event_ids(
        &ctx.db,
        &[event.id],
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
    let stalled_pending = stalled_map
        .get(&event.id)
        .map_or(0, |s| s.stalled_pending_count);

    let summary = AttendeeSummary {
        waitlisted,
        pending,
        registered: i64::from(event.registered_count),
        checked_in,
        rejected,
        cancelled,
        capacity: event.capacity,
        seats_remaining: event.general_seats_remaining(),
        base_capacity: event.capacity,
        general_registered: event.general_registered_count,
        extra_registered: event.extra_registered_count,
        allocated_extra: event.allocated_extra_count,
        active_allocated_extra: event.active_allocated_extra_count_at(now),
        expired_extra,
        effective_capacity: event.effective_capacity_at(now),
        stalled_pending,
    };

    Ok((
        PageResponse {
            page: rows,
            meta: fetched.meta,
        },
        summary,
    ))
}

/// Compatibility wrapper for `GET /api/v1/admin/events/{event_id}/registrations` until R3 updates `controllers/admin_events.rs`.
pub async fn list_attendees(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    filter: AttendeeFilter,
    page: &PageParams,
) -> Result<PageResponse<AttendeeRow>, AppError> {
    let (res, _) = list_attendees_v14(ctx, actor, event_pid, filter, page).await?;
    Ok(PageResponse {
        page: res
            .page
            .into_iter()
            .map(|r| AttendeeRow {
                registration: r.participation,
                attendee_pid: r.attendee.pid,
                name: r.attendee.name,
                email: r.email,
            })
            .collect(),
        meta: res.meta,
    })
}

/// Sort order for `GET /api/v1/admin/registrations` (`API-52`, design `8.24.3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AdminQueueSort {
    /// `(ep.registered_at ASC, ep.id ASC)` — default for `status=pending`.
    #[default]
    Priority,
    /// `(ep.registered_at ASC, ep.id ASC)` (`applied_at` / `registered_at`).
    AppliedAtAsc,
    /// `(ep.registered_at DESC, ep.id DESC)` (`-applied_at` / `-registered_at`).
    AppliedAtDesc,
    /// `COALESCE(aa.promoted_at, aa.submitted_at, ep.registered_at) ASC, ep.id ASC`.
    PendingSinceAsc,
    /// `COALESCE(aa.promoted_at, aa.submitted_at, ep.registered_at) DESC, ep.id DESC`.
    PendingSinceDesc,
}

/// Parsed filter for cross-event admin review queue (`GET /api/v1/admin/registrations`, API-52).
#[derive(Debug)]
pub struct AdminQueueFilter {
    pub event_id: Option<Uuid>,
    pub status: RegistrationStatus,
    pub lifecycle: LifecycleFilter,
    pub queue_category: Option<QueueCategory>,
    pub stalled: Option<bool>,
    pub q: Option<String>,
    pub sort: AdminQueueSort,
}

impl AdminQueueFilter {
    /// Legacy 3-argument parser (`lifecycle = All`, no category/stalled filter).
    pub fn parse(
        event_id: Option<&str>,
        status: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        Self::parse_v110(event_id, status, None, None, None, sort)
    }

    /// Parse full `API-52` v1.10 query parameters (`8.24.3`).
    pub fn parse_v110(
        event_id: Option<&str>,
        status: Option<&str>,
        lifecycle: Option<&str>,
        queue_category: Option<&str>,
        stalled: Option<bool>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        Self::parse_v110_with_q(
            event_id,
            status,
            lifecycle,
            queue_category,
            stalled,
            None,
            sort,
        )
    }

    /// Parse full `API-52` v1.10 + Wave 2 Finding 6 `q` query parameters.
    #[allow(clippy::too_many_arguments)]
    pub fn parse_v110_with_q(
        event_id: Option<&str>,
        status: Option<&str>,
        lifecycle: Option<&str>,
        queue_category: Option<&str>,
        stalled: Option<bool>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let event_id = parse_optional_event_id(event_id)?;
        let status = parse_status(status)?.unwrap_or(RegistrationStatus::Pending);
        let lifecycle = LifecycleFilter::parse(lifecycle)?;
        let queue_category = QueueCategory::parse_filter(queue_category)?;
        let q = q
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref query) = q {
            let _ = parse_vn_search_patterns(query)?;
        }
        let sort = match sort.map(str::trim).filter(|s| !s.is_empty()) {
            None if status == RegistrationStatus::Pending => AdminQueueSort::Priority,
            None | Some("applied_at") | Some("registered_at") => AdminQueueSort::AppliedAtAsc,
            Some("priority") => AdminQueueSort::Priority,
            Some("-applied_at") | Some("-registered_at") => AdminQueueSort::AppliedAtDesc,
            Some("pending_since") => AdminQueueSort::PendingSinceAsc,
            Some("-pending_since") => AdminQueueSort::PendingSinceDesc,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self {
            event_id,
            status,
            lifecycle,
            queue_category,
            stalled,
            q,
            sort,
        })
    }
}

/// UI/UX advisory reason why `approve` would fail for an application (design 8.12, 8.24.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApproveBlockReason {
    OwnApplication,
    NotPending,
    EventNotOpen,
    Started,
    ApplicantNotActive,
    EventFull,
    PriorityAhead,
}

impl ApproveBlockReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OwnApplication => "own_application",
            Self::NotPending => "not_pending",
            Self::EventNotOpen => "event_not_open",
            Self::Started => "started",
            Self::ApplicantNotActive => "applicant_not_active",
            Self::EventFull => "event_full",
            Self::PriorityAhead => "priority_ahead",
        }
    }
}

/// Compute `(can_approve, can_approve_with_priority_override, approve_blocked_reason)` matching
/// `API-50` two-ledger + priority server enforcement (`8.24.3`).
#[must_use]
pub fn compute_review_hints(
    admin: &Actor,
    applicant: &users::Model,
    part: &event_participations::Model,
    event: &events::Model,
    has_allocated_extra_slot: bool,
    priority_rank: Option<i64>,
    now: DateTime<Utc>,
) -> (bool, bool, Option<ApproveBlockReason>) {
    if !policies::can_review_attendee_application(admin, applicant.id) {
        return (false, false, Some(ApproveBlockReason::OwnApplication));
    }
    if part.status != RegistrationStatus::Pending.as_str() {
        return (false, false, Some(ApproveBlockReason::NotPending));
    }
    if event.status != EventStatus::Published.as_str() {
        return (false, false, Some(ApproveBlockReason::EventNotOpen));
    }
    if event.starts_at <= now {
        return (false, false, Some(ApproveBlockReason::Started));
    }
    if applicant.account_status().ok() != Some(AccountStatus::Active) {
        return (false, false, Some(ApproveBlockReason::ApplicantNotActive));
    }
    if has_allocated_extra_slot {
        return (true, false, None);
    }
    if event.general_registered_count >= event.capacity {
        return (false, false, Some(ApproveBlockReason::EventFull));
    }
    if priority_rank.is_some_and(|r| r > 1) {
        return (false, true, Some(ApproveBlockReason::PriorityAhead));
    }
    (true, false, None)
}

/// Compute advisory `approve_blocked_reason` matching API-50 server enforcement precedence (design 8.12).
#[must_use]
pub fn compute_approve_block_reason(
    admin: &Actor,
    applicant: &users::Model,
    part: &event_participations::Model,
    event: &events::Model,
    now: DateTime<Utc>,
) -> Option<ApproveBlockReason> {
    compute_review_hints(admin, applicant, part, event, false, None, now).2
}

/// Advisory `can_reject` matching API-51 rules (published events remain rejectable after `starts_at`).
#[must_use]
pub fn can_reject_application(
    admin: &Actor,
    applicant_id: i64,
    part: &event_participations::Model,
    event: &events::Model,
) -> bool {
    policies::can_review_attendee_application(admin, applicant_id)
        && part.status == RegistrationStatus::Pending.as_str()
        && event.status == EventStatus::Published.as_str()
}

/// One row for `AdminRegistrationView` (`GET /api/v1/admin/registrations` and `/{id}`, API-50..53, 67, 69).
#[derive(Debug, Clone)]
pub struct AdminApplicationRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub event: events::Model,
    pub applicant: users::Model,
    pub applicant_attendance: UserAttendanceSummary,
    pub reviewer: Option<users::Model>,
    /// `pid` of the source speaker submission of a fallback application (v1.7).
    pub source_submission_pid: Option<Uuid>,
    /// Admin who promoted a waitlisted entry (`None` for auto-promotion or no promotion).
    pub promoted_by_user: Option<users::Model>,
    pub queue_category: QueueCategory,
    pub priority_rank: Option<i64>,
    pub ahead_count: i64,
    pub requires_priority_override: bool,
    pub pending_since: Option<DateTime<Utc>>,
    pub pending_age_seconds: Option<i64>,
    pub is_stalled: bool,
    pub extra_slot: Option<ExtraSlotModel>,
    pub eligible_general_pending_count: i64,
    pub open_general_review_slots: i64,
    pub can_approve: bool,
    pub can_approve_with_priority_override: bool,
    pub can_reject: bool,
    pub approve_blocked_reason: Option<ApproveBlockReason>,
}

fn ensure_active_review_admin(actor: &Actor) -> Result<(), AppError> {
    if !policies::can_review_attendee_applications(actor.role)
        || actor.status != AccountStatus::Active
    {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

async fn batch_priority_ranks_by_participation_id<C: sea_orm::ConnectionTrait>(
    db: &C,
    live_event_ids: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    use sea_orm::{DbBackend, FromQueryResult, Statement, Value};

    #[derive(Debug, FromQueryResult)]
    struct RankRow {
        participation_id: i64,
        priority_rank: i64,
    }

    if live_event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = RankRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT ep.id AS participation_id,
                ROW_NUMBER() OVER (
                  PARTITION BY ep.event_id
                  ORDER BY ep.registered_at ASC, ep.id ASC
                )::bigint AS priority_rank
           FROM event_participations ep
           JOIN events e ON e.id = ep.event_id
           JOIN users u ON u.id = ep.user_id
          WHERE ep.event_id = ANY($1::bigint[])
            AND ep.participation_type = 'attendee'
            AND ep.status = 'pending'
            AND e.status = 'published'
            AND e.starts_at > now()
            AND u.status = 'active'
            AND NOT EXISTS (
              SELECT 1 FROM event_extra_slot_allocations esa
               WHERE esa.participation_id = ep.id
                 AND esa.status = 'allocated'
            )",
        vec![Value::from(live_event_ids.to_vec())],
    ))
    .all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.participation_id, r.priority_rank))
        .collect())
}

/// List attendee applications across events for admin review (`GET /api/v1/admin/registrations`, API-52).
pub async fn admin_list_applications(
    ctx: &AppContext,
    actor: &Actor,
    filter: AdminQueueFilter,
    page: &PageParams,
) -> Result<PageResponse<AdminApplicationRow>, AppError> {
    ensure_active_review_admin(actor)?;
    let settings = AppSettings::get(ctx)?;

    let mut select = event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .join(JoinType::LeftJoin, attendee_application_relation())
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(filter.status.as_str()));

    if let Some(event_pid) = filter.event_id {
        select = select.filter(events::Column::Pid.eq(event_pid));
    }

    match filter.lifecycle {
        LifecycleFilter::All => {}
        LifecycleFilter::Active => {
            select = select
                .filter(events::Column::Status.eq(EventStatus::Published.as_str()))
                .filter(Expr::cust(r#""events"."starts_at" > now()"#));
        }
        LifecycleFilter::Expired => {
            select = select.filter(
                Condition::any()
                    .add(events::Column::Status.ne(EventStatus::Published.as_str()))
                    .add(Expr::cust(r#""events"."starts_at" <= now()"#)),
            );
        }
    }

    if let Some(cat) = filter.queue_category {
        let targeted_pred = r#"(("event_participations"."capacity_source" = 'targeted_extra') OR EXISTS (SELECT 1 FROM "event_extra_slot_allocations" "esa" WHERE "esa"."participation_id" = "event_participations"."id" AND "esa"."status" IN ('allocated', 'consumed')))"#;
        select = match cat {
            QueueCategory::TargetedExtra => select.filter(Expr::cust(targeted_pred)),
            QueueCategory::PromotedWaitlist => select.filter(Expr::cust(format!(
                r#"(NOT {targeted_pred}) AND "attendee_applications"."waitlisted_at" IS NOT NULL"#
            ))),
            QueueCategory::DirectPending => select.filter(Expr::cust(format!(
                r#"(NOT {targeted_pred}) AND "attendee_applications"."waitlisted_at" IS NULL"#
            ))),
        };
    }

    if let Some(stalled_flag) = filter.stalled {
        let threshold_secs = settings.waitlist.pending_review_threshold_seconds();
        let stalled_pred = r#"("event_participations"."status" = 'pending' AND "events"."status" = 'published' AND "events"."starts_at" > now() AND "users"."status" = 'active' AND EXTRACT(EPOCH FROM (now() - COALESCE("attendee_applications"."promoted_at", "attendee_applications"."submitted_at", "event_participations"."registered_at")))::bigint >= $1)"#;
        if stalled_flag {
            select = select.filter(Expr::cust_with_values(stalled_pred, [threshold_secs]));
        } else {
            select = select.filter(Expr::cust_with_values(
                format!("NOT {stalled_pred}"),
                [threshold_secs],
            ));
        }
    }

    if let Some(q) = filter.q.as_deref() {
        let (folded_pattern, raw_pattern) = parse_vn_search_patterns(q)?;
        select = select.filter(
            Condition::any()
                .add(Expr::cust_with_values(
                    r#"public.f_vn_fold("users"."name") LIKE $1 ESCAPE chr(92)"#,
                    [folded_pattern.clone()],
                ))
                .add(Expr::cust_with_values(
                    r#"lower("users"."email") LIKE $1 ESCAPE chr(92)"#,
                    [raw_pattern],
                ))
                .add(Expr::cust_with_values(
                    r#"public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)"#,
                    [folded_pattern],
                )),
        );
    }

    let pending_since_expr = r#"COALESCE("attendee_applications"."promoted_at", "attendee_applications"."submitted_at", "event_participations"."registered_at")"#;
    let select = match filter.sort {
        AdminQueueSort::Priority | AdminQueueSort::AppliedAtAsc => select
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id),
        AdminQueueSort::AppliedAtDesc => select
            .order_by_desc(event_participations::Column::RegisteredAt)
            .order_by_desc(event_participations::Column::Id),
        AdminQueueSort::PendingSinceAsc => select
            .order_by_asc(Expr::cust(pending_since_expr))
            .order_by_asc(event_participations::Column::Id),
        AdminQueueSort::PendingSinceDesc => select
            .order_by_desc(Expr::cust(pending_since_expr))
            .order_by_desc(event_participations::Column::Id),
    };

    let fetched = fetch_page(&ctx.db, select, page).await?;
    hydrate_admin_application_rows(ctx, actor, &settings, fetched.page)
        .await
        .map(|rows| PageResponse {
            page: rows,
            meta: fetched.meta,
        })
}

async fn hydrate_admin_application_rows(
    ctx: &AppContext,
    actor: &Actor,
    settings: &AppSettings,
    parts: Vec<event_participations::Model>,
) -> Result<Vec<AdminApplicationRow>, AppError> {
    if parts.is_empty() {
        return Ok(Vec::new());
    }
    let mut event_ids: Vec<i64> = parts.iter().map(|r| r.event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();

    let events_by_id: HashMap<i64, events::Model> = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids.iter().copied()))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();

    let (apps, users_by_id) = batch_load_users_and_apps(ctx, &parts).await?;
    let source_pids = source_submission_pids(&ctx.db, apps.values()).await?;
    let applicant_ids: Vec<i64> = parts.iter().map(|p| p.user_id).collect();
    let attendance_by_user =
        event_check_ins::Model::batch_user_attendance_summaries(&ctx.db, &applicant_ids).await?;
    let part_ids: Vec<i64> = parts.iter().map(|p| p.id).collect();
    let extra_slots_by_part =
        ExtraSlotModel::find_latest_relevant_by_participation_ids(&ctx.db, &part_ids).await?;
    let eligible_general_pending_by_event =
        crate::models::event_participations::Model::eligible_general_pending_counts_by_event_ids(
            &ctx.db, &event_ids,
        )
        .await?;

    let now = Utc::now();
    let live_event_ids: Vec<i64> = events_by_id
        .values()
        .filter(|e| e.is_live_published(now))
        .map(|e| e.id)
        .collect();
    let priority_ranks_by_part =
        batch_priority_ranks_by_participation_id(&ctx.db, &live_event_ids).await?;

    let mut rows = Vec::with_capacity(parts.len());
    for part in parts {
        let event = events_by_id
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without event".into()))?;
        let event_status = event.status_enum()?;
        let applicant = users_by_id
            .get(&part.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without user".into()))?;
        let applicant_active = applicant.account_status().ok() == Some(AccountStatus::Active);
        let applicant_attendance = attendance_by_user
            .get(&applicant.id)
            .copied()
            .unwrap_or_default();
        let application = apps.get(&part.id).cloned();
        let reviewer = application
            .as_ref()
            .and_then(|a| a.reviewed_by)
            .and_then(|id| users_by_id.get(&id).cloned());
        let source_submission_pid = application
            .as_ref()
            .and_then(|a| a.source_speaker_submission_id)
            .and_then(|id| source_pids.get(&id).copied());
        let promoted_by_user = application
            .as_ref()
            .and_then(|a| a.promoted_by)
            .and_then(|id| users_by_id.get(&id).cloned());

        let extra_slot = extra_slots_by_part.get(&part.id).cloned();
        let has_active_db_extra_slot = extra_slot
            .as_ref()
            .is_some_and(|a| matches!(a.status.as_str(), STATUS_ALLOCATED | STATUS_CONSUMED));
        let has_live_allocated_extra_slot = extra_slot
            .as_ref()
            .is_some_and(|a| a.status == STATUS_ALLOCATED)
            && event.is_live_published(now);

        let queue_category = QueueCategory::classify(
            part.capacity_source.as_deref(),
            has_active_db_extra_slot,
            application
                .as_ref()
                .is_some_and(|a| a.waitlisted_at.is_some()),
        );
        let priority_rank = priority_ranks_by_part.get(&part.id).copied();
        let ahead_count = priority_rank.map_or(0, |r| (r - 1).max(0));
        let requires_priority_override = ahead_count > 0;
        let (pending_since, pending_age_seconds, is_stalled) = pending_age_and_stalled(
            &part.status,
            part.registered_at,
            application.as_ref(),
            event_status,
            event.starts_at,
            applicant_active,
            now,
            settings.waitlist.pending_review_threshold_hours,
        );

        let eligible_general_pending_count = eligible_general_pending_by_event
            .get(&event.id)
            .copied()
            .unwrap_or(0);
        let open_general_review_slots =
            event.open_general_review_slots_at(now, eligible_general_pending_count);

        let (can_approve, can_approve_with_priority_override, approve_blocked_reason) =
            compute_review_hints(
                actor,
                &applicant,
                &part,
                &event,
                has_live_allocated_extra_slot,
                priority_rank,
                now,
            );
        let can_reject = can_reject_application(actor, applicant.id, &part, &event);

        rows.push(AdminApplicationRow {
            participation: part,
            application,
            event,
            applicant,
            applicant_attendance,
            reviewer,
            source_submission_pid,
            promoted_by_user,
            queue_category,
            priority_rank,
            ahead_count,
            requires_priority_override,
            pending_since,
            pending_age_seconds,
            is_stalled,
            extra_slot,
            eligible_general_pending_count,
            open_general_review_slots,
            can_approve,
            can_approve_with_priority_override,
            can_reject,
            approve_blocked_reason,
        });
    }
    Ok(rows)
}

/// v1.7 audit extras of one application for admin views: `pid` of the source speaker submission
/// and the Admin who promoted it off the waiting list (`None` for auto-promotion).
///
/// # Errors
/// A database error.
pub async fn audit_extras(
    db: &impl sea_orm::ConnectionTrait,
    application: Option<&AttendeeAppModel>,
) -> Result<(Option<Uuid>, Option<users::Model>), AppError> {
    let promoted_by_user = match application.and_then(|a| a.promoted_by) {
        Some(promoter_id) => users::Entity::find_by_id(promoter_id).one(db).await?,
        None => None,
    };
    let source_submission_pid = match application.and_then(|a| a.source_speaker_submission_id) {
        Some(id) => speaker_submissions::Entity::find_by_id(id)
            .one(db)
            .await?
            .map(|s| s.pid),
        None => None,
    };
    Ok((source_submission_pid, promoted_by_user))
}

/// Get one attendee application detail for admin review (`GET /api/v1/admin/registrations/{id}`, API-53).
pub async fn admin_get_application(
    ctx: &AppContext,
    actor: &Actor,
    registration_pid: &str,
) -> Result<AdminApplicationRow, AppError> {
    ensure_active_review_admin(actor)?;
    let settings = AppSettings::get(ctx)?;
    let pid = parse_pid(registration_pid)?;

    let part = event_participations::Entity::find()
        .filter(event_participations::Column::Pid.eq(pid))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let mut rows = hydrate_admin_application_rows(ctx, actor, &settings, vec![part]).await?;
    rows.pop()
        .ok_or_else(|| AppError::Internal("admin_get_application hydration empty".into()))
}
