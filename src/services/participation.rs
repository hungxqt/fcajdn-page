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
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction,
    EntityTrait, ExprTrait, IntoActiveModel, JoinType, QueryFilter, QueryOrder, QuerySelect,
    RelationTrait, Select,
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::{
        listing::{invalid_sort, PageParams},
        valid_json::clean_multi_line,
    },
    models::{
        _entities::{
            attendee_applications,
            event_participations::{self, Relation as ParticipationRelation},
            speaker_submissions, users,
        },
        attendee_applications::Model as AttendeeAppModel,
        email_notifications::ApplicationDecision,
        event_participations::{ParticipationType, RegistrationStatus},
        events::{self, EventStatus},
    },
    services::{begin_locking_tx, fetch_page, outbox, waitlist},
    settings::{AppSettings, RegistrationSettings},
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

/// `registered_count = registered_count + 1` as a SQL expression.
async fn bump_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).add(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .exec(tx)
        .await?;
    Ok(())
}

/// The decrement is guarded: it never goes below 0.
async fn drop_counter(tx: &DatabaseTransaction, event_id: i64) -> Result<(), AppError> {
    let result = events::Entity::update_many()
        .col_expr(
            events::Column::RegisteredCount,
            Expr::col(events::Column::RegisteredCount).sub(1),
        )
        .col_expr(events::Column::UpdatedAt, Expr::cust("now()"))
        .filter(events::Column::Id.eq(event_id))
        .filter(events::Column::RegisteredCount.gt(0))
        .exec(tx)
        .await?;
    if result.rows_affected == 0 {
        return Err(AppError::Internal(format!(
            "registered_count underflow on event id {event_id}"
        )));
    }
    Ok(())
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
    if !policies::can_register_as_attendee(actor.status) {
        return Err(AppError::AccountSuspended);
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
    // overtakes a non-empty (eligible) waiting list (D2). The window is open at this point, so
    // the waiting list can always be joined.
    if event.registered_count >= event.capacity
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
    if !policies::can_register_as_attendee(actor.status) {
        return Err(AppError::AccountSuspended);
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

    // 3. attendee_applications FOR UPDATE (optional for legacy pre-v1.4 rows)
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
    ensure_active_review_admin(admin)?;
    let cleaned_note = normalize_optional_review_note(review_note, settings)?;
    let pid = parse_pid(registration_pid)?;

    let mut ctx = lock_application_for_review(tx, admin, pid).await?;

    // Idempotent 200 if already registered (never modify note/reviewer/counter; ensure ticket exists)
    if ctx.part.status == RegistrationStatus::Registered.as_str() {
        crate::models::event_tickets::Model::issue_in_tx(tx, &ctx.part).await?;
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
        EventStatus::Published => {}
    }
    // Note: Q54 allows approval after registration_closes_at, until starts_at.
    if ctx.event.starts_at <= Utc::now() {
        return Err(AppError::EventNotOpenForRegistration { reason: "started" });
    }

    if ctx.applicant.account_status()? != AccountStatus::Active {
        return Err(AppError::ApplicantNotActive);
    }

    if ctx.event.registered_count >= ctx.event.capacity {
        return Err(AppError::EventFull {
            capacity: Some(ctx.event.capacity),
            waitlist_available: None,
        });
    }

    let now = Utc::now().fixed_offset();
    let updated_part = guarded_transition_attendee(
        tx,
        ctx.part.id,
        RegistrationStatus::Pending,
        RegistrationStatus::Registered,
        None,
        now,
    )
    .await?;

    let mut app_am = app.into_active_model();
    app_am.reviewed_by = Set(Some(ctx.admin_row.id));
    app_am.reviewed_at = Set(Some(now));
    app_am.review_note = Set(cleaned_note);
    app_am.updated_at = Set(now);
    let updated_app = app_am.update(tx).await?;

    bump_counter(tx, ctx.event.id).await?;
    ctx.event.registered_count += 1;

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
            event: ctx.event,
            applicant: ctx.applicant,
            reviewer: Some(ctx.admin_row),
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
    ensure_active_review_admin(admin)?;
    let settings = AppSettings::get(ctx)?;
    let cleaned_note = normalize_optional_review_note(review_note, &settings.registration)?;
    let _ = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (outcome, outbox_id) = approve_in_tx_with_outbox(
        &tx,
        admin,
        &settings.registration,
        registration_pid,
        cleaned_note,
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

    // T3 frees a pending slot: promote the FIFO head of the waiting list (D1).
    let promoted_ids = waitlist::promote_eligible_in_tx(tx, &mut ctx.event).await?;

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

    // Child read after parent lock (read-only metadata for response DTO)
    let app = AttendeeAppModel::find_by_participation_id(tx, part.id).await?;

    // 3. Idempotent return if already cancelled
    if part.status == RegistrationStatus::Cancelled.as_str() {
        return Ok((part, app, event, prev_status, Vec::new()));
    }

    // 4. Rejected applications cannot be cancelled/withdrawn
    if part.status == RegistrationStatus::Rejected.as_str() {
        return Err(AppError::RegistrationNotActive {
            status: Some(part.status),
        });
    }

    // 5. Event status check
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

    // 6. Branch strictly on post-lock status (T4 vs T5)
    let mut promote = false;
    let updated_part = match RegistrationStatus::from_str(&part.status)? {
        // T9: leaving the waiting list never frees a seat or a pending slot.
        RegistrationStatus::Waitlisted => {
            if now_utc >= event.starts_at {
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
            if now_utc >= event.starts_at {
                return Err(AppError::WithdrawalWindowClosed);
            }
            promote = true;
            guarded_transition_attendee(
                tx,
                part.id,
                RegistrationStatus::Pending,
                RegistrationStatus::Cancelled,
                Some(now_utc),
                now,
            )
            .await?
        }
        RegistrationStatus::Registered => {
            let deadline = event.cancellation_deadline.unwrap_or(event.starts_at);
            if now_utc >= deadline {
                return Err(AppError::CancellationWindowClosed);
            }
            let updated = guarded_transition_attendee(
                tx,
                part.id,
                RegistrationStatus::Registered,
                RegistrationStatus::Cancelled,
                Some(now_utc),
                now,
            )
            .await?;
            drop_counter(tx, event.id).await?;
            event.registered_count -= 1;
            promote = true;
            updated
        }
        RegistrationStatus::Rejected | RegistrationStatus::Cancelled => {
            return Err(AppError::Internal(format!(
                "unexpected registration status after guard: {}",
                part.status
            )));
        }
    };

    // T4 and T5 free a pending slot or a seat: promote the FIFO head of the waiting list (D1).
    let promoted_ids = if promote {
        waitlist::promote_eligible_in_tx(tx, &mut event).await?
    } else {
        Vec::new()
    };

    Ok((updated_part, app, event, prev_status, promoted_ids))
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
    pub descending: bool,
}

impl AttendeeFilter {
    pub fn parse(status: Option<&str>, sort: Option<&str>) -> Result<Self, AppError> {
        let status = parse_status(status)?.unwrap_or(RegistrationStatus::Registered);
        let descending = match sort {
            None | Some("applied_at") | Some("registered_at") => false,
            Some("-applied_at") | Some("-registered_at") => true,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self { status, descending })
    }
}

/// Summary counts for `GET /api/v1/admin/events/{event_id}/registrations` (API-36, design 8.6.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttendeeSummary {
    pub waitlisted: i64,
    pub pending: i64,
    pub registered: i64,
    pub rejected: i64,
    pub cancelled: i64,
    pub capacity: i32,
    pub seats_remaining: i32,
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

    let select = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(filter.status.as_str()));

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
        rows.push(AttendeeApplicationRow {
            participation: part,
            application,
            attendee,
            email,
            reviewer,
            source_submission_pid,
            promoted_by_user,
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

    let summary = AttendeeSummary {
        waitlisted,
        pending,
        registered: i64::from(event.registered_count),
        rejected,
        cancelled,
        capacity: event.capacity,
        seats_remaining: std::cmp::max(0, event.capacity - event.registered_count),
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

/// Parsed filter for cross-event admin review queue (`GET /api/v1/admin/registrations`, API-52).
#[derive(Debug)]
pub struct AdminQueueFilter {
    pub event_id: Option<Uuid>,
    pub status: RegistrationStatus,
    pub descending: bool,
}

impl AdminQueueFilter {
    /// Parse `event_id`, `status` (defaults to `pending`), and `sort` (`applied_at` oldest-first default).
    pub fn parse(
        event_id: Option<&str>,
        status: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let event_id = parse_optional_event_id(event_id)?;
        let status = parse_status(status)?.unwrap_or(RegistrationStatus::Pending);
        let descending = match sort {
            None | Some("applied_at") | Some("registered_at") => false,
            Some("-applied_at") | Some("-registered_at") => true,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self {
            event_id,
            status,
            descending,
        })
    }
}

/// UI/UX advisory reason why `approve` would fail for an application (design 8.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApproveBlockReason {
    OwnApplication,
    NotPending,
    EventNotOpen,
    Started,
    ApplicantNotActive,
    EventFull,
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
        }
    }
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
    if !policies::can_review_attendee_application(admin, applicant.id) {
        return Some(ApproveBlockReason::OwnApplication);
    }
    if part.status != RegistrationStatus::Pending.as_str() {
        return Some(ApproveBlockReason::NotPending);
    }
    if event.status != EventStatus::Published.as_str() {
        return Some(ApproveBlockReason::EventNotOpen);
    }
    if event.starts_at <= now {
        return Some(ApproveBlockReason::Started);
    }
    if applicant.account_status().ok() != Some(AccountStatus::Active) {
        return Some(ApproveBlockReason::ApplicantNotActive);
    }
    if event.registered_count >= event.capacity {
        return Some(ApproveBlockReason::EventFull);
    }
    None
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

/// One row for `AdminRegistrationView` (`GET /api/v1/admin/registrations` and `/{id}`, API-52/53).
#[derive(Debug, Clone)]
pub struct AdminApplicationRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub event: events::Model,
    pub applicant: users::Model,
    pub reviewer: Option<users::Model>,
    /// `pid` of the source speaker submission of a fallback application (v1.7).
    pub source_submission_pid: Option<Uuid>,
    /// Admin who promoted a waitlisted entry (`None` for auto-promotion or no promotion).
    pub promoted_by_user: Option<users::Model>,
    pub can_approve: bool,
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

/// List attendee applications across events for admin review (`GET /api/v1/admin/registrations`, API-52).
pub async fn admin_list_applications(
    ctx: &AppContext,
    actor: &Actor,
    filter: AdminQueueFilter,
    page: &PageParams,
) -> Result<PageResponse<AdminApplicationRow>, AppError> {
    ensure_active_review_admin(actor)?;

    let mut select = event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(filter.status.as_str()));

    if let Some(event_pid) = filter.event_id {
        select = select.filter(events::Column::Pid.eq(event_pid));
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
    let mut event_ids: Vec<i64> = fetched.page.iter().map(|r| r.event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();

    let events_by_id: HashMap<i64, events::Model> = if event_ids.is_empty() {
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

    let (apps, users_by_id) = batch_load_users_and_apps(ctx, &fetched.page).await?;
    let source_pids = source_submission_pids(&ctx.db, apps.values()).await?;
    let now = Utc::now();

    let mut rows = Vec::with_capacity(fetched.page.len());
    for part in fetched.page {
        let event = events_by_id
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without event".into()))?;
        let applicant = users_by_id
            .get(&part.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without user".into()))?;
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
        let approve_blocked_reason =
            compute_approve_block_reason(actor, &applicant, &part, &event, now);
        let can_approve = approve_blocked_reason.is_none();
        let can_reject = can_reject_application(actor, applicant.id, &part, &event);
        rows.push(AdminApplicationRow {
            participation: part,
            application,
            event,
            applicant,
            reviewer,
            source_submission_pid,
            promoted_by_user,
            can_approve,
            can_reject,
            approve_blocked_reason,
        });
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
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

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or_else(|| AppError::Internal("registration without event".into()))?;
    let applicant = users::Entity::find_by_id(part.user_id)
        .one(&ctx.db)
        .await?
        .ok_or_else(|| AppError::Internal("registration without user".into()))?;
    let application = AttendeeAppModel::find_by_participation_id(&ctx.db, part.id).await?;
    let reviewer = match application.as_ref().and_then(|a| a.reviewed_by) {
        Some(reviewer_id) => users::Entity::find_by_id(reviewer_id).one(&ctx.db).await?,
        None => None,
    };
    let (source_submission_pid, promoted_by_user) =
        audit_extras(&ctx.db, application.as_ref()).await?;

    let now = Utc::now();
    let approve_blocked_reason =
        compute_approve_block_reason(actor, &applicant, &part, &event, now);
    let can_approve = approve_blocked_reason.is_none();
    let can_reject = can_reject_application(actor, applicant.id, &part, &event);

    Ok(AdminApplicationRow {
        participation: part,
        application,
        event,
        applicant,
        reviewer,
        source_submission_pid,
        promoted_by_user,
        can_approve,
        can_reject,
        approve_blocked_reason,
    })
}
