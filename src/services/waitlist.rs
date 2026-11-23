//! Waiting list service (design 2.3.5, 6.11.10, 8.21, 9.13; v1.7, ADR-032).
//!
//! A `waitlisted` attendee row never consumes capacity and never sees `online_url`. Promotion
//! (`waitlisted -> pending`) is not a seat: only API-50 (`participation::approve`) increments
//! `events.registered_count`, and it rechecks capacity.
//!
//! Global lock order (5.6): `events FOR UPDATE` -> `event_participations` (ascending id) ->
//! `attendee_applications` -> `users FOR SHARE` (ascending id) -> inserts -> outbox insert (leaf).
//! Every write to a waiting-list row holds `events FOR UPDATE` first, so the unlocked
//! `JOIN users` used to evaluate `users.status = 'active'` (READ COMMITTED) is safe.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseTransaction, DbBackend, EntityTrait, IntoActiveModel, JoinType, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, RelationTrait, Select, Statement,
};
use serde_json::json;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::{invalid_sort, parse_vn_search_patterns, PageParams},
    models::{
        _entities::{
            attendee_applications,
            event_participations::{self, Relation as ParticipationRelation},
            users,
        },
        admin_audit_logs::{self, AuditPayload},
        attendee_applications::{
            Model as AttendeeAppModel, PromotionMode, SOURCE_TYPE_DIRECT,
            SOURCE_TYPE_SPEAKER_FALLBACK,
        },
        email_notifications::ApplicationDecision,
        event_check_ins::{self, UserAttendanceSummary},
        event_extra_slot_allocations::{
            self as extra_slots, ExtraSlotListFilter, ExtraSlotStatus, Model as ExtraSlotModel,
            NewExtraSlotAllocation, ACTIVE_ALLOCATION_STATUSES, STATUS_ALLOCATED, STATUS_CONSUMED,
            STATUS_EXPIRED, STATUS_REVOKED,
        },
        event_participations::{
            attendee_application_relation, effective_attendee_status, LifecycleFilter,
            ParticipationType, RegistrationStatus,
        },
        events::{self, EventStatus},
    },
    services::{
        begin_locking_tx, event_staff, fetch_page, outbox,
        participation::{
            self, guarded_transition_attendee, lock_application_for_review, normalize_reason,
            normalize_required_review_note, not_open_reason, AdminApplicationRow,
        },
    },
    settings::{AppSettings, RegistrationSettings, WaitlistSettings},
};

/// `waitlist.promoted` payload `promoted_mode` values (design 10.18, v1.10).
pub const MODE_AUTO_FIFO: &str = "auto_fifo";
pub const MODE_ADMIN_FIFO: &str = "admin_fifo";
pub const MODE_ADMIN_OVERRIDE: &str = "admin_override";
pub const MODE_ADMIN_BATCH: &str = "admin_batch";
pub const MODE_TARGETED_EXTRA: &str = "targeted_extra";

/// Max length of the `q` filter of API-66.
pub const SEARCH_MAX_LENGTH: usize = 100;

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn to_i64(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

// ---------------------------------------------------------------------------------------------
// Counters & FIFO position (D2, D7, D9)
// ---------------------------------------------------------------------------------------------

/// Attendee rows of an event in `status` whose user is `active` (plain join, no user lock).
fn attendee_rows_of_active_users(
    event_id: i64,
    status: RegistrationStatus,
) -> Select<event_participations::Entity> {
    event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(status.as_str()))
        .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
}

/// `eligible_waitlist_count`: attendee `waitlisted` rows of the event whose user is `active`
/// (D2). Read under `events FOR UPDATE`, without locking `users`.
///
/// # Errors
/// A database error.
pub async fn eligible_waitlist_count<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<i64, AppError> {
    Ok(to_i64(
        attendee_rows_of_active_users(event_id, RegistrationStatus::Waitlisted)
            .count(db)
            .await?,
    ))
}

/// `active_pending_count`: attendee `pending` rows of the event whose user is `active` (D1).
///
/// # Errors
/// A database error.
pub async fn active_pending_count<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<i64, AppError> {
    Ok(to_i64(
        attendee_rows_of_active_users(event_id, RegistrationStatus::Pending)
            .count(db)
            .await?,
    ))
}

/// Whether a FIFO position can be reported for `part` at all (D7): `waitlisted`, event
/// `published` and `now < starts_at`.
#[must_use]
pub fn position_applies(part: &event_participations::Model, event: &events::Model) -> bool {
    part.status == RegistrationStatus::Waitlisted.as_str()
        && event.status == EventStatus::Published.as_str()
        && Utc::now() < event.starts_at
}

/// 1-based FIFO positions (`registered_at ASC, id ASC`) of the eligible waitlisted rows
/// (`users.status = 'active'`) on live `published` events (`starts_at > now()`, `FR-FAIR-06`),
/// keyed by participation id.
///
/// # Errors
/// A database error.
pub async fn fifo_positions_for_events<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, i64)> = event_participations::Entity::find()
        .select_only()
        .column(event_participations::Column::Id)
        .column(event_participations::Column::EventId)
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .filter(event_participations::Column::EventId.is_in(event_ids.iter().copied()))
        .filter(events::Column::Status.eq(EventStatus::Published.as_str()))
        .filter(Expr::cust(r#""events"."starts_at" > now()"#))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Waitlisted.as_str()))
        .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
        .order_by_asc(event_participations::Column::EventId)
        .order_by_asc(event_participations::Column::RegisteredAt)
        .order_by_asc(event_participations::Column::Id)
        .into_tuple::<(i64, i64)>()
        .all(db)
        .await?;
    let mut positions = HashMap::with_capacity(rows.len());
    let mut current_event = None;
    let mut next = 0_i64;
    for (id, event_id) in rows {
        if current_event != Some(event_id) {
            current_event = Some(event_id);
            next = 0;
        }
        next += 1;
        positions.insert(id, next);
    }
    Ok(positions)
}

/// [`waitlist_position`] for a caller that already holds the event row.
///
/// # Errors
/// A database error.
pub async fn waitlist_position_for_event<C: ConnectionTrait>(
    db: &C,
    part: &event_participations::Model,
    event: &events::Model,
) -> Result<Option<i64>, AppError> {
    if !position_applies(part, event) {
        return Ok(None);
    }
    let owner_active = users::Entity::find_by_id(part.user_id)
        .one(db)
        .await?
        .is_some_and(|u| u.status == AccountStatus::Active.as_str());
    if !owner_active {
        return Ok(None);
    }
    let ahead = attendee_rows_of_active_users(event.id, RegistrationStatus::Waitlisted)
        .filter(
            Condition::any()
                .add(event_participations::Column::RegisteredAt.lt(part.registered_at))
                .add(
                    Condition::all()
                        .add(event_participations::Column::RegisteredAt.eq(part.registered_at))
                        .add(event_participations::Column::Id.lt(part.id)),
                ),
        )
        .count(db)
        .await?;
    Ok(Some(to_i64(ahead) + 1))
}

/// `waitlist_position` of RegistrationView (D7): 1-based FIFO position among the eligible
/// waitlisted rows, only while the row is `waitlisted`, the event is `published`,
/// `now < starts_at` and the owner is `active`; otherwise `None`.
///
/// # Errors
/// A database error.
pub async fn waitlist_position<C: ConnectionTrait>(
    db: &C,
    part: &event_participations::Model,
) -> Result<Option<i64>, AppError> {
    if part.status != RegistrationStatus::Waitlisted.as_str() {
        return Ok(None);
    }
    let Some(event) = events::Entity::find_by_id(part.event_id).one(db).await? else {
        return Ok(None);
    };
    waitlist_position_for_event(db, part, &event).await
}

/// `published` and `now < coalesce(registration_closes_at, starts_at)`.
fn registration_window_open(event: &events::Model) -> bool {
    event.status == EventStatus::Published.as_str()
        && Utc::now() < event.registration_closes_at.unwrap_or(event.starts_at)
}

/// `registration_window.waitlist_available` (D9, v1.10 `FR-FAIR-03`): `published` and the
/// registration window is open and (`general_registered_count >= capacity` or an eligible
/// waitlisted row exists). Never leaks targeted extra-slot allocations.
///
/// # Errors
/// A database error.
pub async fn waitlist_available<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
) -> Result<bool, AppError> {
    if !registration_window_open(event) {
        return Ok(false);
    }
    if event.general_registered_count >= event.capacity {
        return Ok(true);
    }
    Ok(eligible_waitlist_count(db, event.id).await? > 0)
}

/// [`waitlist_available`] for several events with one query, keyed by event id (list views).
///
/// # Errors
/// A database error.
pub async fn waitlist_available_for_events<C: ConnectionTrait>(
    db: &C,
    events: &[&events::Model],
) -> Result<HashMap<i64, bool>, AppError> {
    let mut available: HashMap<i64, bool> = HashMap::with_capacity(events.len());
    let mut to_check = Vec::new();
    for event in events {
        if !registration_window_open(event) {
            available.insert(event.id, false);
        } else if event.general_registered_count >= event.capacity {
            available.insert(event.id, true);
        } else {
            to_check.push(event.id);
        }
    }
    if !to_check.is_empty() {
        let rows: Vec<i64> = event_participations::Entity::find()
            .select_only()
            .column(event_participations::Column::EventId)
            .distinct()
            .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
            .filter(event_participations::Column::EventId.is_in(to_check.iter().copied()))
            .filter(
                event_participations::Column::ParticipationType
                    .eq(ParticipationType::Attendee.as_str()),
            )
            .filter(
                event_participations::Column::Status.eq(RegistrationStatus::Waitlisted.as_str()),
            )
            .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
            .into_tuple::<i64>()
            .all(db)
            .await?;
        for id in to_check {
            available.insert(id, rows.contains(&id));
        }
    }
    Ok(available)
}

/// Number of attendee `waitlisted` rows per event (Admin-only `waitlisted_count`, design 8.5.1);
/// events without any are absent from the map.
///
/// # Errors
/// A database error.
pub async fn waitlisted_counts_for_events<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, i64)> = event_participations::Entity::find()
        .select_only()
        .column(event_participations::Column::EventId)
        .column_as(event_participations::Column::Id.count(), "cnt")
        .filter(event_participations::Column::EventId.is_in(event_ids.iter().copied()))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Waitlisted.as_str()))
        .group_by(event_participations::Column::EventId)
        .into_tuple::<(i64, i64)>()
        .all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

// ---------------------------------------------------------------------------------------------
// FIFO selection & promotion primitives
// ---------------------------------------------------------------------------------------------

/// Select and lock (`FOR UPDATE OF ep` only: `users` is joined, never locked) up to `limit`
/// eligible waitlisted rows of the event in FIFO order (design 6.11.10 step 6b).
async fn select_and_lock_fifo_candidates(
    tx: &DatabaseTransaction,
    event_id: i64,
    limit: i64,
) -> Result<Vec<event_participations::Model>, AppError> {
    if limit <= 0 {
        return Ok(Vec::new());
    }
    let rows = tx
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT ep.id
  FROM event_participations ep
  JOIN users u ON u.id = ep.user_id AND u.status = 'active'
 WHERE ep.event_id = $1 AND ep.participation_type = 'attendee' AND ep.status = 'waitlisted'
 ORDER BY ep.registered_at ASC, ep.id ASC
 LIMIT $2
 FOR UPDATE OF ep",
            [event_id.into(), limit.into()],
        ))
        .await?;
    let ids = rows
        .iter()
        .map(|r| r.try_get::<i64>("", "id"))
        .collect::<Result<Vec<_>, _>>()?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(ids))
        .order_by_asc(event_participations::Column::RegisteredAt)
        .order_by_asc(event_participations::Column::Id)
        .all(tx)
        .await?)
}

/// Lock the attendee applications of `participation_ids` in ascending id order and key them by
/// `participation_id`.
async fn lock_applications(
    tx: &DatabaseTransaction,
    participation_ids: &[i64],
) -> Result<HashMap<i64, AttendeeAppModel>, AppError> {
    if participation_ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(attendee_applications::Entity::find()
        .filter(
            attendee_applications::Column::ParticipationId.is_in(participation_ids.iter().copied()),
        )
        .order_by_asc(attendee_applications::Column::Id)
        .lock_exclusive()
        .all(tx)
        .await?
        .into_iter()
        .map(|a| (a.participation_id, a))
        .collect())
}

/// Input specification for [`promote_candidates_in_tx`] (`5.13.1` #1).
pub struct PromotionCandidateSpec<'a> {
    pub part: &'a event_participations::Model,
    pub app: AttendeeAppModel,
    pub promoted_by: Option<i64>,
    pub mode: PromotionMode,
    pub original_waitlist_position: i64,
    pub override_reason: Option<String>,
}

/// One promoted waiting-list entry.
pub struct Promotion {
    pub participation: event_participations::Model,
    pub application: AttendeeAppModel,
    pub outbox_id: Option<i64>,
}

/// Shared promotion primitive (`5.13.1` #1, `FR-FAIR-02`, `FR-FAIR-04`): transitions each
/// `waitlisted` candidate to `pending` while strictly preserving `ep.registered_at` and
/// `aa.waitlisted_at`, recording `promotion_mode`, `original_waitlist_position`, and optional
/// `promotion_override_reason`.
///
/// Emits `waitlist.promoted` outbox rows for general modes (`AutoFifo`, `AdminFifo`,
/// `AdminOverride`, `AdminBatch`). For `TargetedExtra`, the caller (`grant_extra_slots`) emits
/// `extra_slot.allocated` instead so the beneficiary never receives duplicate emails.
pub async fn promote_candidates_in_tx(
    tx: &DatabaseTransaction,
    specs: Vec<PromotionCandidateSpec<'_>>,
    now: DateTime<FixedOffset>,
) -> Result<Vec<Promotion>, AppError> {
    let mut out = Vec::with_capacity(specs.len());
    for spec in specs {
        let participation = guarded_transition_attendee(
            tx,
            spec.part.id,
            RegistrationStatus::Waitlisted,
            RegistrationStatus::Pending,
            None,
            now,
        )
        .await?;
        let mut am = spec.app.into_active_model();
        am.promoted_at = Set(Some(now));
        am.promoted_by = Set(spec.promoted_by);
        am.promotion_mode = Set(Some(spec.mode.as_str().to_string()));
        am.original_waitlist_position = Set(Some(spec.original_waitlist_position));
        am.promotion_override_reason = Set(spec.override_reason);
        am.updated_at = Set(now);
        let application = am.update(tx).await?;
        let outbox_id = if spec.mode == PromotionMode::TargetedExtra {
            None
        } else {
            outbox::insert_waitlist_promoted(tx, application.id, spec.mode.as_str()).await?
        };
        out.push(Promotion {
            participation,
            application,
            outbox_id,
        });
    }
    Ok(out)
}

/// Auto-FIFO promotion on the general ledger (`5.13.1` #2, `FR-FAIR-03`, `FR-FAIR-04`).
///
/// Caller MUST hold `events FOR UPDATE`. Takes **zero `users` locks**: active user filtering uses
/// the plain `JOIN users u ON u.id = ep.user_id AND u.status = 'active'` under `READ COMMITTED`,
/// and `promoted_by = NULL`.
///
/// Uses `open_general_review_slots = max(0, capacity - general_registered_count - eligible_general_pending_count)`,
/// excluding targeted `'allocated'` extra-slot pending rows.
///
/// # Errors
/// A database error (including `55P03` lock timeouts).
pub async fn auto_promote_fifo_in_tx(
    tx: &DatabaseTransaction,
    event: &events::Model,
) -> Result<Vec<i64>, AppError> {
    let now = Utc::now();
    if !event.is_live_published(now) {
        return Ok(Vec::new());
    }
    let eligible_general_pending =
        crate::models::event_participations::Model::eligible_general_pending_count_for_event(
            tx, event.id,
        )
        .await?;
    let slots = event.open_general_review_slots_at(now, eligible_general_pending);
    if slots <= 0 {
        return Ok(Vec::new());
    }
    let candidates = select_and_lock_fifo_candidates(tx, event.id, slots).await?;
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let part_ids: Vec<i64> = candidates.iter().map(|c| c.id).collect();
    let mut apps = lock_applications(tx, &part_ids).await?;
    // Zero `users` locks here (`5.13.1` #2): prevents lock inversion when callers already hold
    // `users FOR SHARE` for `(actor ∪ target)`.

    let mut specs = Vec::with_capacity(candidates.len());
    for (idx, part) in candidates.iter().enumerate() {
        let app = apps.remove(&part.id).ok_or_else(|| {
            AppError::Internal(format!(
                "waitlisted participation {} missing attendee_applications row",
                part.id
            ))
        })?;
        specs.push(PromotionCandidateSpec {
            part,
            app,
            promoted_by: None,
            mode: PromotionMode::AutoFifo,
            original_waitlist_position: to_i64(idx as u64) + 1,
            override_reason: None,
        });
    }
    let promoted = promote_candidates_in_tx(tx, specs, now.fixed_offset()).await?;
    let outbox_ids: Vec<i64> = promoted.into_iter().filter_map(|p| p.outbox_id).collect();
    tracing::info!(
        event_pid = %event.pid,
        promoted = candidates.len(),
        "auto-promoted waiting list entries"
    );
    Ok(outbox_ids)
}

/// Compatibility wrapper around [`auto_promote_fifo_in_tx`] for callers passing `&mut events::Model`.
///
/// # Errors
/// A database error.
pub async fn promote_eligible_in_tx(
    tx: &DatabaseTransaction,
    event: &mut events::Model,
) -> Result<Vec<i64>, AppError> {
    auto_promote_fifo_in_tx(tx, event).await
}

// ---------------------------------------------------------------------------------------------
// API-65: join the waiting list directly
// ---------------------------------------------------------------------------------------------

/// Join the waiting list inside an existing transaction (API-65, design 8.21.1, D3). Returns the
/// new participation, its application, the event and the `waitlist.joined` outbox id.
///
/// Check order: draft 404, cancelled/completed 409, window closed 409, per-user conflicts,
/// `application_limit_reached`, then the Bypass Guard (`event_not_full`).
///
/// # Errors
/// See the order above; `account_suspended`, `validation_failed`, database errors.
pub async fn join_in_tx(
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
    join_with_answers_in_tx(tx, actor, settings, event_pid, reason, &[]).await
}

/// [`join_in_tx`] with custom intake question answers (`Finding 29`, `API-65`).
pub async fn join_with_answers_in_tx(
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
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        status if !policies::can_join_waitlist(status) => return Err(AppError::AccountSuspended),
        _ => {}
    }
    let cleaned_reason = normalize_reason(reason, settings)?;
    let pid = parse_pid(event_pid)?;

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
    // No grandfathering for a direct join: the window must be open.
    let closes_at = event.registration_closes_at.unwrap_or(event.starts_at);
    if Utc::now() >= closes_at {
        return Err(AppError::EventNotOpenForRegistration {
            reason: not_open_reason(event_status),
        });
    }

    // Validate intake questions under the event lock before checking seat/list state so stale forms
    // return 422 `invalid_intake_questions`.
    let active_questions =
        crate::models::event_intake_questions::Model::find_active_for_event(tx, event.id).await?;
    let validated_answers =
        crate::models::event_intake_questions::Model::validate_submission_answers(
            &active_questions,
            intake_answers,
            "answers.",
        )?;

    let participations =
        event_participations::Model::find_all_for_update(tx, event.id, actor.id).await?;
    let attendee_attempts = participation::check_attendee_conflicts(tx, &participations).await?;
    if attendee_attempts >= settings.max_applications_per_event {
        return Err(AppError::ApplicationLimitReached {
            limit: settings.max_applications_per_event,
        });
    }

    // Bypass Guard (D3, v1.10 `FR-FAIR-03`): only a full general ledger or a non-empty eligible
    // waiting list accepts joins.
    if event.general_registered_count < event.capacity
        && eligible_waitlist_count(tx, event.id).await? == 0
    {
        return Err(AppError::EventNotFull);
    }

    let now = Utc::now().fixed_offset();
    let participation_row = event_participations::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        user_id: Set(actor.id),
        participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
        status: Set(RegistrationStatus::Waitlisted.as_str().to_string()),
        registered_at: Set(now),
        cancelled_at: Set(None),
        ..Default::default()
    }
    .insert(tx)
    .await?;

    let application = attendee_applications::ActiveModel {
        pid: Set(Uuid::new_v4()),
        participation_id: Set(participation_row.id),
        participation_type: Set(ParticipationType::Attendee.as_str().to_string()),
        reason: Set(cleaned_reason),
        submitted_at: Set(now),
        source_type: Set(SOURCE_TYPE_DIRECT.to_string()),
        source_speaker_submission_id: Set(None),
        waitlisted_at: Set(Some(now)),
        reviewed_by: Set(None),
        reviewed_at: Set(None),
        review_note: Set(None),
        ..Default::default()
    }
    .insert(tx)
    .await?;

    crate::models::attendee_application_answers::Model::insert_batch_in_tx(
        tx,
        application.id,
        &validated_answers,
    )
    .await?;

    let outbox_id = outbox::insert_waitlist_joined(tx, application.id, SOURCE_TYPE_DIRECT).await?;
    Ok((participation_row, application, event, outbox_id))
}

/// Join the waiting list (`POST /api/v1/events/{event_id}/waitlist`, API-65).
///
/// # Errors
/// See [`join_in_tx`].
pub async fn join(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    reason: &str,
) -> Result<(event_participations::Model, AttendeeAppModel, events::Model), AppError> {
    join_with_answers(ctx, actor, event_pid, reason, &[]).await
}

/// Join the waiting list with intake answers (`API-65`, `Finding 29`).
pub async fn join_with_answers(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    reason: &str,
    intake_answers: &[crate::models::attendee_application_answers::IntakeAnswerInput],
) -> Result<(event_participations::Model, AttendeeAppModel, events::Model), AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        status if !policies::can_join_waitlist(status) => return Err(AppError::AccountSuspended),
        _ => {}
    }
    let settings = AppSettings::get(ctx)?;
    let cleaned_reason = normalize_reason(reason, &settings.registration)?;
    let _ = parse_pid(event_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let (participation_row, application, event, outbox_id) = join_with_answers_in_tx(
        &tx,
        actor,
        &settings.registration,
        event_pid,
        &cleaned_reason,
        intake_answers,
    )
    .await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        event_pid = %event.pid,
        registration_pid = %participation_row.pid,
        application_pid = %application.pid,
        actor_pid = %actor.pid,
        reason_len = application.reason.chars().count(),
        "joined waiting list"
    );
    Ok((participation_row, application, event))
}

// ---------------------------------------------------------------------------------------------
// API-66: admin list
// ---------------------------------------------------------------------------------------------

/// Parsed query of `GET /api/v1/admin/waitlist` (API-66).
#[derive(Debug, Default)]
pub struct WaitlistFilter {
    pub event_id: Option<Uuid>,
    /// `direct` or `speaker_fallback`.
    pub source_type: Option<String>,
    /// `active`, `suspended`, or `deactivated` (default: all).
    pub applicant_status: Option<AccountStatus>,
    /// `all` (default), `active` (`published && starts_at > now()`), or `expired` (`8.24.3`).
    pub lifecycle: LifecycleFilter,
    pub q: Option<String>,
    /// `-waitlisted_at` (newest first); default FIFO.
    pub descending: bool,
}

impl WaitlistFilter {
    /// Parse and validate the API-66 query parameters.
    ///
    /// # Errors
    /// `validation_failed` on `event_id`, `source_type`, `applicant_status`, `lifecycle`, `q`
    /// (longer than 100 characters after trimming) or `sort`.
    pub fn parse(
        event_id: Option<&str>,
        source_type: Option<&str>,
        applicant_status: Option<&str>,
        lifecycle: Option<&str>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let event_id = participation::parse_optional_event_id(event_id)?;
        let source_type = match source_type {
            None => None,
            Some(v @ (SOURCE_TYPE_DIRECT | SOURCE_TYPE_SPEAKER_FALLBACK)) => Some(v.to_string()),
            Some(_) => {
                return Err(AppError::validation(
                    "source_type",
                    "invalid_source_type",
                    "Giá trị source_type không hợp lệ.",
                ))
            }
        };
        let applicant_status = match applicant_status {
            None => None,
            Some("active") => Some(AccountStatus::Active),
            Some("suspended") => Some(AccountStatus::Suspended),
            Some("deactivated") => Some(AccountStatus::Deactivated),
            Some(_) => {
                return Err(AppError::validation(
                    "applicant_status",
                    "invalid_applicant_status",
                    "Giá trị applicant_status không hợp lệ.",
                ))
            }
        };
        let lifecycle = LifecycleFilter::parse(lifecycle)?;
        let q = match q.map(str::trim).filter(|t| !t.is_empty()) {
            None => None,
            Some(text) if text.chars().count() > SEARCH_MAX_LENGTH => {
                return Err(AppError::validation_with_params(
                    "q",
                    "length",
                    "q tối đa 100 ký tự.",
                    json!({ "max": SEARCH_MAX_LENGTH }),
                ))
            }
            Some(text) => Some(text.to_string()),
        };
        let descending = match sort {
            None | Some("waitlisted_at") => false,
            Some("-waitlisted_at") => true,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self {
            event_id,
            source_type,
            applicant_status,
            lifecycle,
            q,
            descending,
        })
    }
}

/// One item of `GET /api/v1/admin/waitlist` (API-66, design 8.21.2, 8.24.3).
#[derive(Debug, Clone)]
pub struct WaitlistRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    pub event: events::Model,
    pub applicant: users::Model,
    pub applicant_attendance: UserAttendanceSummary,
    /// `pid` of the source speaker submission of a fallback entry.
    pub source_submission_pid: Option<Uuid>,
    pub seats_remaining: i32,
    pub active_pending_count: i64,
    pub open_general_review_slots: i64,
    pub allocated_extra_count: i32,
    pub stalled_pending_count: i64,
    pub effective_status: &'static str,
    /// 1-based FIFO position among eligible rows; `None` for suspended users or when
    /// `effective_status != "waitlisted"`.
    pub fifo_position: Option<i64>,
    pub is_eligible_for_auto_promote: bool,
    pub can_promote_fifo: bool,
    pub can_promote_with_override: bool,
}

/// List the waiting list for Admins (`GET /api/v1/admin/waitlist`, API-66).
///
/// # Errors
/// `forbidden` for non-admins or suspended admins, database errors.
pub async fn admin_list(
    ctx: &AppContext,
    actor: &Actor,
    filter: WaitlistFilter,
    page: &PageParams,
) -> Result<PageResponse<WaitlistRow>, AppError> {
    let scope =
        event_staff::resolve_cross_event_list_scope(&ctx.db, actor, filter.event_id).await?;
    let settings = AppSettings::get(ctx)?;

    let mut select = event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .join(JoinType::InnerJoin, attendee_application_relation())
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(RegistrationStatus::Waitlisted.as_str()));
    if let Some(event_pid) = scope.as_ref().map(|(e, _)| e.pid).or(filter.event_id) {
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
    if let Some(source_type) = filter.source_type.as_deref() {
        select = select.filter(attendee_applications::Column::SourceType.eq(source_type));
    }
    if let Some(status) = filter.applicant_status {
        select = select.filter(users::Column::Status.eq(status.as_str()));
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
    if fetched.page.is_empty() {
        return Ok(PageResponse {
            page: Vec::new(),
            meta: fetched.meta,
        });
    }

    let mut event_ids: Vec<i64> = fetched.page.iter().map(|p| p.event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();
    let events_by_id: HashMap<i64, events::Model> = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids.iter().copied()))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();
    let user_ids: Vec<i64> = fetched.page.iter().map(|p| p.user_id).collect();
    let attendance_by_user =
        event_check_ins::Model::batch_user_attendance_summaries(&ctx.db, &user_ids).await?;
    let users_by_id: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let part_ids: Vec<i64> = fetched.page.iter().map(|p| p.id).collect();
    let apps = AttendeeAppModel::find_map_by_participation_ids(&ctx.db, &part_ids).await?;
    let app_ids: Vec<i64> = apps.values().map(|a| a.id).collect();
    let mut answers_by_app_id =
        crate::models::attendee_application_answers::Model::find_views_by_application_ids(
            &ctx.db, &app_ids,
        )
        .await?;
    let source_pids = participation::source_submission_pids(&ctx.db, apps.values()).await?;
    let positions = fifo_positions_for_events(&ctx.db, &event_ids).await?;
    let eligible_general_pending_counts =
        crate::models::event_participations::Model::eligible_general_pending_counts_by_event_ids(
            &ctx.db, &event_ids,
        )
        .await?;
    let stalled_stats = AttendeeAppModel::stalled_pending_stats_by_event_ids(
        &ctx.db,
        &event_ids,
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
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
        let applicant_attendance = attendance_by_user
            .get(&applicant.id)
            .copied()
            .unwrap_or_default();
        let application = apps.get(&part.id).cloned();
        let answers = application
            .as_ref()
            .and_then(|a| answers_by_app_id.remove(&a.id))
            .unwrap_or_default();
        let source_submission_pid = application
            .as_ref()
            .and_then(|a| a.source_speaker_submission_id)
            .and_then(|id| source_pids.get(&id).copied());
        let event_status = event.status_enum()?;
        let effective_status = effective_attendee_status(
            RegistrationStatus::Waitlisted,
            event_status,
            event.starts_at,
            now,
        );
        let applicant_active = applicant.status == AccountStatus::Active.as_str();
        let fifo_position = if applicant_active && effective_status == "waitlisted" {
            positions.get(&part.id).copied()
        } else {
            None
        };
        let promotable = actor.id != applicant.id
            && applicant_active
            && event_status == EventStatus::Published
            && now < event.starts_at;
        let eligible_general_pending = eligible_general_pending_counts
            .get(&event.id)
            .copied()
            .unwrap_or(0);
        let open_general_review_slots =
            event.open_general_review_slots_at(now, eligible_general_pending);
        let stalled_pending_count = stalled_stats
            .get(&event.id)
            .map_or(0, |s| s.stalled_pending_count);
        rows.push(WaitlistRow {
            seats_remaining: event.general_seats_remaining(),
            active_pending_count: eligible_general_pending,
            open_general_review_slots,
            allocated_extra_count: event.active_allocated_extra_count_at(now),
            stalled_pending_count,
            effective_status,
            is_eligible_for_auto_promote: fifo_position.is_some(),
            can_promote_fifo: promotable && fifo_position == Some(1),
            can_promote_with_override: promotable,
            fifo_position,
            participation: part,
            application,
            answers,
            event,
            applicant,
            applicant_attendance,
            source_submission_pid,
        });
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

// ---------------------------------------------------------------------------------------------
// API-67: promote one entry
// ---------------------------------------------------------------------------------------------

fn normalize_bounded_reason(
    field: &str,
    raw: &str,
    max_len: usize,
    empty_msg: &str,
    len_msg: &str,
) -> Result<String, AppError> {
    let cleaned = crate::extractors::valid_json::clean_multi_line(raw).map_err(|_| {
        AppError::validation(field, "contains_nul", "Giá trị không được chứa ký tự NUL.")
    })?;
    let len = cleaned.chars().count();
    let params = json!({ "min": 1, "max": max_len });
    if len == 0 {
        return Err(AppError::validation_with_params(
            field, "required", empty_msg, params,
        ));
    }
    if len > max_len {
        return Err(AppError::validation_with_params(
            field, "length", len_msg, params,
        ));
    }
    Ok(cleaned)
}

fn normalize_override_reason(raw: &str, settings: &WaitlistSettings) -> Result<String, AppError> {
    normalize_bounded_reason(
        "override_reason",
        raw,
        settings.override_reason_max_length,
        &format!(
            "Vui lòng nhập lý do bỏ qua thứ tự FIFO (1 đến {} ký tự).",
            settings.override_reason_max_length
        ),
        &format!(
            "Lý do bỏ qua thứ tự FIFO phải từ 1 đến {} ký tự.",
            settings.override_reason_max_length
        ),
    )
}

/// `errors.reason` for an event that no longer accepts waiting-list actions.
pub(crate) fn not_open_for_waitlist_action(event: &events::Model) -> Result<(), AppError> {
    match event.status_enum()? {
        EventStatus::Draft => Err(AppError::NotFound),
        EventStatus::Cancelled => Err(AppError::EventNotOpenForRegistration {
            reason: "cancelled",
        }),
        EventStatus::Completed => Err(AppError::EventNotOpenForRegistration {
            reason: "completed",
        }),
        EventStatus::Published => {
            if event.starts_at <= Utc::now() {
                Err(AppError::EventNotOpenForRegistration { reason: "started" })
            } else {
                Ok(())
            }
        }
    }
}

/// Promote one waitlisted entry to `pending` (`POST /api/v1/admin/waitlist/{id}/promote`,
/// API-67, design 8.21.3, v1.10 `FR-FAIR-04.3`). A promoted entry is awaiting review, not a seat.
///
/// Check order (after the self-action guard): idempotent 200 when already `pending` with
/// `promoted_at`; `registration_not_waitlisted`; event published and `now < starts_at`;
/// `applicant_not_active`; FIFO head (unless `override_fifo`); `effective_pending_cap` backlog cap.
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed` (`override_reason`), `registration_not_waitlisted`,
/// `event_not_open_for_registration`, `applicant_not_active`, `waitlist_fifo_violation`,
/// `pending_backlog_limit_reached`.
pub async fn promote(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    override_fifo: bool,
    override_reason: Option<&str>,
) -> Result<AdminApplicationRow, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let settings = AppSettings::get(ctx)?;
    let reason = if override_fifo {
        Some(normalize_override_reason(
            override_reason.unwrap_or_default(),
            &settings.waitlist,
        )?)
    } else {
        None
    };
    let pid = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let outbox_id =
        promote_in_tx(&tx, admin, &settings.waitlist, pid, override_fifo, reason).await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    tracing::info!(
        registration_pid = %pid,
        admin_pid = %admin.pid,
        override_fifo,
        promoted = outbox_id.is_some(),
        "waiting list entry promoted"
    );
    participation::admin_get_application(ctx, admin, registration_pid).await
}

async fn promote_in_tx(
    tx: &DatabaseTransaction,
    admin: &Actor,
    waitlist_settings: &WaitlistSettings,
    registration_pid: Uuid,
    override_fifo: bool,
    override_reason: Option<String>,
) -> Result<Option<i64>, AppError> {
    // events -> participation -> application -> users (self-action guard inside).
    let ctx = lock_application_for_review(tx, admin, registration_pid).await?;
    let fresh_admin = Actor {
        id: ctx.admin_row.id,
        pid: ctx.admin_row.pid,
        role: ctx.admin_row.role()?,
        status: ctx.admin_row.account_status()?,
    };
    if !policies::can_promote_waitlist_entry_for_event(
        &fresh_admin,
        ctx.admin_row.email_verified_at.is_some(),
        ctx.staff_role,
        ctx.part.user_id,
    ) {
        return Err(AppError::Forbidden);
    }

    // Idempotent 200: already promoted (never overwrite the audit trail or re-notify).
    if ctx.part.status == RegistrationStatus::Pending.as_str()
        && ctx
            .application
            .as_ref()
            .is_some_and(|a| a.promoted_at.is_some())
    {
        return Ok(None);
    }
    if ctx.part.status != RegistrationStatus::Waitlisted.as_str() {
        return Err(AppError::RegistrationNotWaitlisted {
            status: Some(ctx.part.status),
        });
    }
    not_open_for_waitlist_action(&ctx.event)?;
    if ctx.applicant.account_status()? != AccountStatus::Active {
        return Err(AppError::ApplicantNotActive);
    }

    let ahead_filter = Condition::any()
        .add(event_participations::Column::RegisteredAt.lt(ctx.part.registered_at))
        .add(
            Condition::all()
                .add(event_participations::Column::RegisteredAt.eq(ctx.part.registered_at))
                .add(event_participations::Column::Id.lt(ctx.part.id)),
        );
    let ahead_count = to_i64(
        attendee_rows_of_active_users(ctx.event.id, RegistrationStatus::Waitlisted)
            .filter(ahead_filter.clone())
            .count(tx)
            .await?,
    );
    let fifo_position = ahead_count + 1;
    if fifo_position > 1 && !override_fifo {
        let head = attendee_rows_of_active_users(ctx.event.id, RegistrationStatus::Waitlisted)
            .filter(ahead_filter)
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id)
            .one(tx)
            .await?;
        return Err(AppError::WaitlistFifoViolation {
            head_registration_id: head.map(|h| h.pid),
        });
    }

    let now = Utc::now();
    let eligible_general_pending =
        crate::models::event_participations::Model::eligible_general_pending_count_for_event(
            tx,
            ctx.event.id,
        )
        .await?;
    let open_slots = ctx
        .event
        .open_general_review_slots_at(now, eligible_general_pending);
    let cap = waitlist_settings.effective_pending_cap(open_slots);
    if eligible_general_pending + 1 > cap {
        return Err(AppError::PendingBacklogLimitReached {
            current_general_pending: eligible_general_pending,
            requested_promote_count: 1,
            max_allowed_additional: (cap - eligible_general_pending).max(0),
        });
    }

    let app = ctx.application.ok_or_else(|| {
        AppError::Internal(format!(
            "waitlisted participation {} missing attendee_applications row",
            ctx.part.id
        ))
    })?;
    let (mode, saved_override_reason) = if fifo_position > 1 {
        (PromotionMode::AdminOverride, override_reason)
    } else {
        (PromotionMode::AdminFifo, None)
    };
    let audit_reason = saved_override_reason.clone();
    let mut promoted = promote_candidates_in_tx(
        tx,
        vec![PromotionCandidateSpec {
            part: &ctx.part,
            app,
            promoted_by: Some(ctx.admin_row.id),
            mode,
            original_waitlist_position: fifo_position,
            override_reason: saved_override_reason,
        }],
        now.fixed_offset(),
    )
    .await?;
    if !promoted.is_empty() {
        admin_audit_logs::Model::record_in_tx(
            tx,
            fresh_admin.id,
            ctx.part.pid,
            AuditPayload::WaitlistPromoted {
                event_pid: ctx.event.pid,
                applicant_user_id: ctx.applicant.pid,
                override_fifo: fifo_position > 1,
                promoted_mode: mode.as_str(),
                reason: audit_reason,
            },
        )
        .await?;
    }
    Ok(promoted.pop().and_then(|p| p.outbox_id))
}

// ---------------------------------------------------------------------------------------------
// API-68: promote the next N entries
// ---------------------------------------------------------------------------------------------

/// One entry promoted by API-68.
#[derive(Debug, Clone)]
pub struct PromotedEntry {
    pub registration_pid: Uuid,
    pub user_pid: Uuid,
    pub promoted_at: DateTime<FixedOffset>,
}

/// Result of API-68 (design 8.21.4).
#[derive(Debug, Clone)]
pub struct PromoteNextOutcome {
    pub event: events::Model,
    pub requested_count: i64,
    pub promoted: Vec<PromotedEntry>,
    pub remaining_eligible_waitlist_count: i64,
}

/// Promote the next `count` eligible waitlisted entries in FIFO order
/// (`POST /api/v1/admin/events/{event_id}/waitlist/promote-next`, API-68, design 8.21.4,
/// v1.10 `FR-FAIR-04.4`).
///
/// `count` defaults to 1 and must be within `1..=settings.waitlist.max_batch_promote`. The whole
/// request is refused with `403 forbidden` when the admin's own entry is among the selected
/// candidates, so FIFO is never silently skipped.
///
/// Enforces both `effective_pending_cap` (`409 pending_backlog_limit_reached`) and explicit
/// `confirm_over_capacity` (`409 over_capacity_confirmation_required`) when `N > open_general_review_slots`.
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed` (`count`), `event_not_open_for_registration`,
/// `pending_backlog_limit_reached`, `over_capacity_confirmation_required`.
pub async fn promote_next(
    ctx: &AppContext,
    admin: &Actor,
    event_pid: &str,
    count: Option<i64>,
    confirm_over_capacity: bool,
) -> Result<PromoteNextOutcome, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let settings = AppSettings::get(ctx)?;
    let max = i64::try_from(settings.waitlist.max_batch_promote).unwrap_or(i64::MAX);
    let requested = count.unwrap_or(1);
    if !(1..=max).contains(&requested) {
        return Err(AppError::validation_with_params(
            "count",
            "range",
            &format!("count phải từ 1 đến {max}."),
            json!({ "min": 1, "max": max }),
        ));
    }
    let pid = parse_pid(event_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if admin.role != Role::Admin && event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let candidates = select_and_lock_fifo_candidates(&tx, event.id, requested).await?;
    let candidate_user_ids: Vec<i64> = candidates.iter().map(|c| c.user_id).collect();
    let part_ids: Vec<i64> = candidates.iter().map(|c| c.id).collect();
    let mut apps = lock_applications(&tx, &part_ids).await?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, event.status_enum()?, admin)
            .await?;
    let mut user_ids = candidate_user_ids.clone();
    user_ids.push(admin.id);
    let user_rows = crate::models::users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
    let admin_row = user_rows
        .iter()
        .find(|u| u.id == admin.id)
        .ok_or(AppError::Unauthorized)?;
    let fresh_admin = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };
    let admin_verified = admin_row.email_verified_at.is_some();
    if !policies::can_manage_waitlist_for_event(&fresh_admin, admin_verified, staff_role) {
        return Err(AppError::Forbidden);
    }
    not_open_for_waitlist_action(&event)?;
    if !policies::can_promote_waitlist_batch_for_event(
        &fresh_admin,
        admin_verified,
        staff_role,
        &candidate_user_ids,
    ) {
        return Err(AppError::Forbidden);
    }
    let user_pids: HashMap<i64, Uuid> = user_rows.iter().map(|u| (u.id, u.pid)).collect();

    let n = to_i64(candidates.len() as u64);
    let now = Utc::now();
    if n > 0 {
        let eligible_general_pending =
            crate::models::event_participations::Model::eligible_general_pending_count_for_event(
                &tx, event.id,
            )
            .await?;
        let open_slots = event.open_general_review_slots_at(now, eligible_general_pending);
        let cap = settings.waitlist.effective_pending_cap(open_slots);
        if eligible_general_pending + n > cap {
            return Err(AppError::PendingBacklogLimitReached {
                current_general_pending: eligible_general_pending,
                requested_promote_count: n,
                max_allowed_additional: (cap - eligible_general_pending).max(0),
            });
        }
        if n > open_slots && !confirm_over_capacity {
            return Err(AppError::OverCapacityConfirmationRequired {
                candidate_promote_count: n,
                open_general_review_slots: open_slots,
                over_capacity_count: n - open_slots,
                base_capacity: event.capacity,
                general_registered_count: event.general_registered_count,
                eligible_general_pending_count: eligible_general_pending,
            });
        }
    }

    let mut specs = Vec::with_capacity(candidates.len());
    for (idx, part) in candidates.iter().enumerate() {
        let app = apps.remove(&part.id).ok_or_else(|| {
            AppError::Internal(format!(
                "waitlisted participation {} missing attendee_applications row",
                part.id
            ))
        })?;
        specs.push(PromotionCandidateSpec {
            part,
            app,
            promoted_by: Some(fresh_admin.id),
            mode: PromotionMode::AdminBatch,
            original_waitlist_position: to_i64(idx as u64) + 1,
            override_reason: None,
        });
    }
    let done_list = promote_candidates_in_tx(&tx, specs, now.fixed_offset()).await?;
    let mut promoted = Vec::with_capacity(done_list.len());
    let mut outbox_ids = Vec::new();
    for done in done_list {
        outbox_ids.extend(done.outbox_id);
        let user_id = done.participation.user_id;
        let applicant_user_id = user_pids.get(&user_id).copied().ok_or_else(|| {
            AppError::Internal(format!(
                "missing locked user pid for waitlist candidate user_id={user_id}"
            ))
        })?;
        admin_audit_logs::Model::record_in_tx(
            &tx,
            fresh_admin.id,
            done.participation.pid,
            AuditPayload::WaitlistPromoted {
                event_pid: event.pid,
                applicant_user_id,
                override_fifo: false,
                promoted_mode: MODE_ADMIN_BATCH,
                reason: None,
            },
        )
        .await?;
        promoted.push(PromotedEntry {
            registration_pid: done.participation.pid,
            user_pid: applicant_user_id,
            promoted_at: done
                .application
                .promoted_at
                .unwrap_or_else(|| now.fixed_offset()),
        });
    }
    let remaining = eligible_waitlist_count(&tx, event.id).await?;
    tx.commit().await?;
    for id in outbox_ids {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    tracing::info!(
        event_pid = %event.pid,
        admin_pid = %admin.pid,
        requested = requested,
        promoted = promoted.len(),
        "waiting list batch promoted"
    );
    Ok(PromoteNextOutcome {
        event,
        requested_count: requested,
        promoted,
        remaining_eligible_waitlist_count: remaining,
    })
}

// ---------------------------------------------------------------------------------------------
// API-69: reject a waitlisted entry
// ---------------------------------------------------------------------------------------------

/// Reject a waitlisted entry (`POST /api/v1/admin/waitlist/{id}/reject`, API-69, design 8.21.5).
/// Idempotent `200` when already `rejected`; allowed after `starts_at` while the event is
/// `published`; never promotes and never touches `registered_count`.
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed` (`review_note`), `registration_not_waitlisted`,
/// `event_not_open_for_registration`.
pub async fn reject(
    ctx: &AppContext,
    admin: &Actor,
    registration_pid: &str,
    review_note: &str,
) -> Result<AdminApplicationRow, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let settings = AppSettings::get(ctx)?;
    let note = normalize_required_review_note(review_note, &settings.registration)?;
    let pid = parse_pid(registration_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let outbox_id = reject_in_tx(&tx, admin, pid, note).await?;
    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    tracing::info!(
        registration_pid = %pid,
        admin_pid = %admin.pid,
        rejected = outbox_id.is_some(),
        "waiting list entry rejected"
    );
    participation::admin_get_application(ctx, admin, registration_pid).await
}

async fn reject_in_tx(
    tx: &DatabaseTransaction,
    admin: &Actor,
    registration_pid: Uuid,
    note: String,
) -> Result<Option<i64>, AppError> {
    let ctx = lock_application_for_review(tx, admin, registration_pid).await?;
    let fresh_admin = Actor {
        id: ctx.admin_row.id,
        pid: ctx.admin_row.pid,
        role: ctx.admin_row.role()?,
        status: ctx.admin_row.account_status()?,
    };
    if !policies::can_reject_waitlist_entry_for_event(
        &fresh_admin,
        ctx.admin_row.email_verified_at.is_some(),
        ctx.staff_role,
        ctx.part.user_id,
    ) {
        return Err(AppError::Forbidden);
    }

    if ctx.part.status == RegistrationStatus::Rejected.as_str() {
        return Ok(None);
    }
    if ctx.part.status != RegistrationStatus::Waitlisted.as_str() {
        return Err(AppError::RegistrationNotWaitlisted {
            status: Some(ctx.part.status),
        });
    }
    match ctx.event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "cancelled",
            })
        }
        EventStatus::Completed => {
            return Err(AppError::EventNotOpenForRegistration {
                reason: "completed",
            })
        }
        // Published events stay rejectable after `starts_at` so Admins can close the entry out.
        EventStatus::Published => {}
    }
    let app = ctx.application.ok_or_else(|| {
        AppError::Internal(format!(
            "waitlisted participation {} missing attendee_applications row",
            ctx.part.id
        ))
    })?;

    let now = Utc::now().fixed_offset();
    guarded_transition_attendee(
        tx,
        ctx.part.id,
        RegistrationStatus::Waitlisted,
        RegistrationStatus::Rejected,
        None,
        now,
    )
    .await?;
    let mut am = app.into_active_model();
    am.reviewed_by = Set(Some(ctx.admin_row.id));
    am.reviewed_at = Set(Some(now));
    am.review_note = Set(Some(note));
    am.updated_at = Set(now);
    let updated = am.update(tx).await?;
    Ok(
        outbox::insert_attendee_application_reviewed(tx, updated.id, ApplicationDecision::Rejected)
            .await?,
    )
}

// ---------------------------------------------------------------------------------------------
// API-86, API-87, API-88: targeted extra-slot allocations (v1.10 Workstream C)
// ---------------------------------------------------------------------------------------------

/// Enriched targeted extra-slot allocation record for `ExtraSlotAllocationView` (`8.24.4`).
#[derive(Debug, Clone)]
pub struct ExtraSlotAllocationRecord {
    pub allocation: ExtraSlotModel,
    pub event_pid: Uuid,
    pub registration_pid: Uuid,
    pub beneficiary: users::Model,
    pub participation_status: String,
    pub effective_status: &'static str,
    pub granted_by: users::Model,
    pub revoked_by: Option<users::Model>,
}

/// Input parameters for [`grant_extra_slots`] (`API-86`).
#[derive(Debug, Clone)]
pub struct GrantExtraSlotsInput<'a> {
    pub registration_ids: &'a [String],
    pub grant_reason: &'a str,
    pub override_fifo: bool,
    pub fifo_override_reason: Option<&'a str>,
}

/// Outcome of [`grant_extra_slots`] (`API-86`).
#[derive(Debug, Clone)]
pub struct GrantExtraSlotsOutcome {
    pub event_pid: Uuid,
    pub granted_count: usize,
    pub promoted_from_waitlist_count: usize,
    pub auto_promoted_general_count: i32,
    pub allocations: Vec<ExtraSlotAllocationRecord>,
    pub capacity: crate::services::events::EventCapacityBreakdown,
}

async fn hydrate_extra_slot_records<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
    allocations: Vec<ExtraSlotModel>,
) -> Result<Vec<ExtraSlotAllocationRecord>, AppError> {
    if allocations.is_empty() {
        return Ok(Vec::new());
    }
    let event_status = event.status_enum()?;
    let now = Utc::now();

    let mut part_ids: Vec<i64> = allocations.iter().map(|a| a.participation_id).collect();
    part_ids.sort_unstable();
    part_ids.dedup();
    let parts_by_id: HashMap<i64, event_participations::Model> =
        event_participations::Entity::find()
            .filter(event_participations::Column::Id.is_in(part_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect();

    let mut user_ids: Vec<i64> = Vec::with_capacity(allocations.len() * 3);
    for a in &allocations {
        user_ids.push(a.beneficiary_user_id);
        user_ids.push(a.granted_by);
        if let Some(rev) = a.revoked_by {
            user_ids.push(rev);
        }
    }
    user_ids.sort_unstable();
    user_ids.dedup();
    let users_by_id: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let mut out = Vec::with_capacity(allocations.len());
    for allocation in allocations {
        let part = parts_by_id
            .get(&allocation.participation_id)
            .ok_or_else(|| AppError::Internal("extra slot without participation".into()))?;
        let beneficiary = users_by_id
            .get(&allocation.beneficiary_user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("extra slot without beneficiary".into()))?;
        let granted_by = users_by_id
            .get(&allocation.granted_by)
            .cloned()
            .ok_or_else(|| AppError::Internal("extra slot without grantor".into()))?;
        let revoked_by = allocation
            .revoked_by
            .and_then(|id| users_by_id.get(&id).cloned());
        let effective_status =
            allocation.effective_status_at(event_status, event.starts_at, now)?;
        out.push(ExtraSlotAllocationRecord {
            allocation,
            event_pid: event.pid,
            registration_pid: part.pid,
            beneficiary,
            participation_status: part.status.clone(),
            effective_status,
            granted_by,
            revoked_by,
        });
    }
    Ok(out)
}

/// Grant one or more targeted extra slots in a single atomic transaction
/// (`POST /api/v1/admin/events/{event_id}/extra-slots`, `API-86`, design `5.13.2`, `FR-XSLOT-02..04`).
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed`, `event_not_open_for_registration`,
/// `applicant_not_active`, `extra_slot_ineligible_status`, `extra_slot_already_allocated`,
/// `capacity_exceeds_venue_limit`, `waitlist_fifo_violation`.
pub async fn grant_extra_slots(
    ctx: &AppContext,
    admin: &Actor,
    event_pid: &str,
    input: GrantExtraSlotsInput<'_>,
) -> Result<GrantExtraSlotsOutcome, AppError> {
    if !policies::can_manage_events(admin.role, admin.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let max_batch = settings.waitlist.max_batch_extra_slots;
    if input.registration_ids.is_empty() || input.registration_ids.len() > max_batch {
        return Err(AppError::validation_with_params(
            "registration_ids",
            if input.registration_ids.is_empty() {
                "required"
            } else {
                "length"
            },
            &format!("registration_ids phải có từ 1 đến {max_batch} phần tử."),
            json!({ "min": 1, "max": max_batch }),
        ));
    }
    let mut target_pids = Vec::with_capacity(input.registration_ids.len());
    let mut seen_pids = HashSet::with_capacity(input.registration_ids.len());
    for raw_id in input.registration_ids {
        let uid = Uuid::parse_str(raw_id.trim()).map_err(|_| {
            AppError::validation(
                "registration_ids",
                "invalid_uuid",
                "Mỗi phần tử trong registration_ids phải là UUID hợp lệ.",
            )
        })?;
        if !seen_pids.insert(uid) {
            return Err(AppError::validation(
                "registration_ids",
                "duplicate",
                "Danh sách registration_ids không được chứa phần tử trùng lặp.",
            ));
        }
        target_pids.push(uid);
    }

    let cleaned_grant_reason = normalize_bounded_reason(
        "grant_reason",
        input.grant_reason,
        extra_slots::REASON_MAX_LENGTH,
        "Vui lòng nhập lý do cấp suất bổ sung (1 đến 500 ký tự).",
        "Lý do cấp suất bổ sung phải từ 1 đến 500 ký tự.",
    )?;
    let cleaned_fifo_reason = if input.override_fifo {
        Some(normalize_bounded_reason(
            "fifo_override_reason",
            input.fifo_override_reason.unwrap_or_default(),
            extra_slots::REASON_MAX_LENGTH,
            "Vui lòng nhập lý do bỏ qua thứ tự FIFO (1 đến 500 ký tự).",
            "Lý do bỏ qua thứ tự FIFO phải từ 1 đến 500 ký tự.",
        )?)
    } else {
        None
    };

    let ev_uuid = parse_pid(event_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    // (1) Lock `events FOR UPDATE`
    let event = events::Model::find_by_pid_for_update(&tx, ev_uuid)
        .await?
        .ok_or(AppError::NotFound)?;
    not_open_for_waitlist_action(&event)?;

    // (2) Lock all target attendee rows + all waitlisted attendee rows on `event.id` in ascending `id` order
    let locked_parts = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(
            Condition::any()
                .add(
                    event_participations::Column::Status
                        .eq(RegistrationStatus::Waitlisted.as_str()),
                )
                .add(event_participations::Column::Pid.is_in(target_pids.iter().copied())),
        )
        .order_by_asc(event_participations::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let parts_by_pid: HashMap<Uuid, event_participations::Model> =
        locked_parts.iter().map(|p| (p.pid, p.clone())).collect();
    let mut target_parts = Vec::with_capacity(target_pids.len());
    for pid in &target_pids {
        let Some(p) = parts_by_pid.get(pid).cloned() else {
            // Check admin status/self first if admin is invalid; otherwise missing target -> 404.
            let admin_check = crate::models::users::Model::find_by_ids_for_share(&tx, &[admin.id])
                .await?
                .into_iter()
                .next()
                .ok_or(AppError::Unauthorized)?;
            if admin_check.role()? != Role::Admin
                || admin_check.account_status()? != AccountStatus::Active
            {
                return Err(AppError::Forbidden);
            }
            return Err(AppError::NotFound);
        };
        target_parts.push(p);
    }

    let mut target_part_ids: Vec<i64> = target_parts.iter().map(|p| p.id).collect();
    target_part_ids.sort_unstable();
    target_part_ids.dedup();
    let beneficiary_user_ids: Vec<i64> = target_parts.iter().map(|p| p.user_id).collect();

    // (3b) Lock `attendee_applications` in ascending `id` order
    let mut apps_by_part_id: HashMap<i64, AttendeeAppModel> =
        AttendeeAppModel::find_by_participation_ids_for_update(&tx, &target_part_ids)
            .await?
            .into_iter()
            .map(|a| (a.participation_id, a))
            .collect();

    // (4) Lock active `event_extra_slot_allocations` for target participations or beneficiaries in ascending `id` order
    let existing_active_allocs = extra_slots::Entity::find()
        .filter(extra_slots::Column::EventId.eq(event.id))
        .filter(extra_slots::Column::Status.is_in(ACTIVE_ALLOCATION_STATUSES))
        .filter(
            Condition::any()
                .add(extra_slots::Column::ParticipationId.is_in(target_part_ids.iter().copied()))
                .add(
                    extra_slots::Column::BeneficiaryUserId
                        .is_in(beneficiary_user_ids.iter().copied()),
                ),
        )
        .order_by_asc(extra_slots::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    // (5) Lock `users` (`admin ∪ beneficiaries`) in a single ascending `id` `FOR SHARE` query
    let mut lock_user_ids = beneficiary_user_ids.clone();
    lock_user_ids.push(admin.id);
    let locked_users =
        crate::models::users::Model::find_by_ids_for_share(&tx, &lock_user_ids).await?;
    let users_map: HashMap<i64, users::Model> =
        locked_users.into_iter().map(|u| (u.id, u)).collect();
    let admin_row = users_map.get(&admin.id).ok_or(AppError::Unauthorized)?;
    let fresh_admin = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };
    if !policies::can_grant_extra_slots(&fresh_admin, &beneficiary_user_ids) {
        return Err(AppError::Forbidden);
    }

    // Validate each target row (`applicant_not_active`, `extra_slot_ineligible_status`, `extra_slot_already_allocated`)
    for part in &target_parts {
        let beneficiary = users_map
            .get(&part.user_id)
            .ok_or_else(|| AppError::Internal("target participation without user".into()))?;
        if beneficiary.account_status()? != AccountStatus::Active {
            return Err(AppError::ApplicantNotActive);
        }
        if !matches!(
            part.status.as_str(),
            val if val == RegistrationStatus::Waitlisted.as_str()
                || val == RegistrationStatus::Pending.as_str()
        ) {
            return Err(AppError::ExtraSlotIneligibleStatus {
                registration_id: part.pid,
                current_status: part.status.clone(),
            });
        }
        if let Some(existing) = existing_active_allocs
            .iter()
            .find(|a| a.participation_id == part.id || a.beneficiary_user_id == part.user_id)
        {
            return Err(AppError::ExtraSlotAlreadyAllocated {
                registration_id: Some(part.pid),
                existing_allocation_id: Some(existing.pid),
            });
        }
    }

    // Physical venue limit check (`FR-XSLOT-02`)
    let batch_len_i32 = i32::try_from(target_parts.len()).unwrap_or(i32::MAX);
    let global_max = settings.waitlist.max_venue_capacity;
    let effective_venue_limit = settings
        .waitlist
        .effective_venue_limit(event.venue_capacity_limit);
    let active_extra_after = event
        .allocated_extra_count
        .saturating_add(event.extra_registered_count)
        .saturating_add(batch_len_i32);
    let effective_after = event.capacity.saturating_add(active_extra_after);
    if effective_after > effective_venue_limit {
        return Err(AppError::CapacityExceedsVenueLimit {
            requested_capacity: Some(event.capacity),
            active_extra_capacity: Some(active_extra_after),
            effective_capacity: Some(effective_after),
            venue_capacity_limit: Some(effective_venue_limit),
            global_max_venue_capacity: Some(global_max),
        });
    }

    // Batch FIFO check on `S_wl` (`FR-XSLOT-03`)
    let w_elig: Vec<event_participations::Model> =
        attendee_rows_of_active_users(event.id, RegistrationStatus::Waitlisted)
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id)
            .all(&tx)
            .await?;
    let w_elig_pos: HashMap<i64, usize> = w_elig
        .iter()
        .enumerate()
        .map(|(idx, p)| (p.id, idx))
        .collect();
    let selected_wl_ids: HashSet<i64> = target_parts
        .iter()
        .filter(|p| p.status == RegistrationStatus::Waitlisted.as_str())
        .map(|p| p.id)
        .collect();

    let mut wl_fifo_meta: HashMap<i64, (i64, bool)> = HashMap::new();
    for part in &target_parts {
        if part.status == RegistrationStatus::Waitlisted.as_str() {
            let idx = w_elig_pos.get(&part.id).copied().ok_or_else(|| {
                AppError::Internal("active waitlisted target missing from W_elig".into())
            })?;
            let pos = to_i64(idx as u64) + 1;
            let unselected_ahead: Vec<&event_participations::Model> = w_elig[..idx]
                .iter()
                .filter(|u| !selected_wl_ids.contains(&u.id))
                .collect();
            let row_overrode_fifo = !unselected_ahead.is_empty();
            if row_overrode_fifo && !input.override_fifo {
                return Err(AppError::WaitlistBatchFifoViolation {
                    registration_id: part.pid,
                    fifo_position: pos,
                    skipped_ahead_count: to_i64(unselected_ahead.len() as u64),
                    first_unselected_head_registration_id: unselected_ahead[0].pid,
                });
            }
            wl_fifo_meta.insert(part.id, (pos, row_overrode_fifo));
        }
    }

    // Apply mutations (`FR-XSLOT-03`, `FR-XSLOT-04`)
    let now_fixed = Utc::now().fixed_offset();
    let mut promoted_from_waitlist_count = 0_usize;
    let mut converted_general_pending_count = 0_usize;
    let mut created_allocations = Vec::with_capacity(target_parts.len());
    let mut outbox_ids = Vec::new();

    for part in &target_parts {
        let app = apps_by_part_id.remove(&part.id).ok_or_else(|| {
            AppError::Internal(format!(
                "attendee participation {} missing attendee_applications row",
                part.id
            ))
        })?;
        let app_id = app.id;
        let existing_orig_pos = app.original_waitlist_position;

        let (fifo_override, fifo_override_reason_ref, orig_pos) =
            if part.status == RegistrationStatus::Waitlisted.as_str() {
                promoted_from_waitlist_count += 1;
                let (pos, row_overrode) = wl_fifo_meta.get(&part.id).copied().unwrap_or((1, false));
                let row_reason = if row_overrode {
                    cleaned_fifo_reason.clone()
                } else {
                    None
                };
                promote_candidates_in_tx(
                    &tx,
                    vec![PromotionCandidateSpec {
                        part,
                        app,
                        promoted_by: Some(fresh_admin.id),
                        mode: PromotionMode::TargetedExtra,
                        original_waitlist_position: pos,
                        override_reason: row_reason,
                    }],
                    now_fixed,
                )
                .await?;
                (
                    row_overrode,
                    if row_overrode {
                        cleaned_fifo_reason.as_deref()
                    } else {
                        None
                    },
                    Some(pos),
                )
            } else {
                converted_general_pending_count += 1;
                (false, None, existing_orig_pos)
            };

        let inserted = ExtraSlotModel::insert_allocated_in_tx(
            &tx,
            NewExtraSlotAllocation {
                event_id: event.id,
                participation_id: part.id,
                application_id: app_id,
                beneficiary_user_id: part.user_id,
                granted_by: fresh_admin.id,
                grant_reason: &cleaned_grant_reason,
                fifo_override,
                fifo_override_reason: fifo_override_reason_ref,
                original_fifo_position: orig_pos,
                now: now_fixed,
            },
        )
        .await?;
        if let Some(ob_id) = outbox::insert_extra_slot_allocated(&tx, inserted.id).await? {
            outbox_ids.push(ob_id);
        }
        created_allocations.push(inserted);
    }

    let new_allocated_extra = event.allocated_extra_count.saturating_add(batch_len_i32);
    let mut ev_am = event.into_active_model();
    ev_am.allocated_extra_count = Set(new_allocated_extra);
    ev_am.updated_at = Set(now_fixed);
    let updated_event = ev_am.update(&tx).await?;

    // If any pre-existing general `pending` row moved onto `targeted_extra`, it freed a general
    // review slot (`FR-XSLOT-04`): run `auto_promote_fifo_in_tx` (0 user locks!).
    let auto_promoted_general_count = if converted_general_pending_count > 0 {
        let auto_ids = auto_promote_fifo_in_tx(&tx, &updated_event).await?;
        let count = i32::try_from(auto_ids.len()).unwrap_or(i32::MAX);
        outbox_ids.extend(auto_ids);
        count
    } else {
        0
    };

    tx.commit().await?;
    for id in outbox_ids {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    tracing::info!(
        event_pid = %updated_event.pid,
        admin_pid = %admin.pid,
        granted_count = created_allocations.len(),
        promoted_from_waitlist_count,
        auto_promoted_general_count,
        "targeted extra slots granted"
    );

    let granted_count = created_allocations.len();
    let allocations =
        hydrate_extra_slot_records(&ctx.db, &updated_event, created_allocations).await?;
    let capacity = crate::services::events::build_capacity_breakdown(
        &ctx.db,
        &settings,
        &updated_event,
        auto_promoted_general_count,
    )
    .await?;

    Ok(GrantExtraSlotsOutcome {
        event_pid: updated_event.pid,
        granted_count,
        promoted_from_waitlist_count,
        auto_promoted_general_count,
        allocations,
        capacity,
    })
}

/// List targeted extra-slot allocations for any existing event (`GET /api/v1/admin/events/{event_id}/extra-slots`,
/// `API-87`, design `FR-XSLOT-08`, `8.24.4`). Works `200 OK` across `draft`, `published` (upcoming
/// or started), `completed`, and `cancelled` events.
///
/// # Errors
/// `forbidden`, `not_found` (missing event), `validation_failed` (`status`, `page`), database errors.
pub async fn list_extra_slots(
    ctx: &AppContext,
    admin: &Actor,
    event_pid: &str,
    status_raw: Option<&str>,
    page: &PageParams,
) -> Result<PageResponse<ExtraSlotAllocationRecord>, AppError> {
    if !admin.is_admin() {
        return Err(AppError::Forbidden);
    }
    let filter = ExtraSlotListFilter::parse(status_raw)?;
    let ev_uuid = parse_pid(event_pid)?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(ev_uuid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let event_status = event.status_enum()?;
    let now = Utc::now();

    let mut select = extra_slots::Entity::find().filter(extra_slots::Column::EventId.eq(event.id));
    match filter {
        ExtraSlotListFilter::All => {}
        ExtraSlotListFilter::Active => {
            if event_status == EventStatus::Published && now < event.starts_at.to_utc() {
                select = select
                    .filter(extra_slots::Column::Status.is_in([STATUS_CONSUMED, STATUS_ALLOCATED]));
            } else {
                select = select.filter(extra_slots::Column::Status.eq(STATUS_CONSUMED));
            }
        }
        ExtraSlotListFilter::ExpiredEffective => {
            if event_status == EventStatus::Published && now >= event.starts_at.to_utc() {
                select = select
                    .filter(extra_slots::Column::Status.is_in([STATUS_EXPIRED, STATUS_ALLOCATED]));
            } else {
                select = select.filter(extra_slots::Column::Status.eq(STATUS_EXPIRED));
            }
        }
        ExtraSlotListFilter::Exact(ExtraSlotStatus::Expired) => {
            select = select.filter(extra_slots::Column::Status.eq(STATUS_EXPIRED));
        }
        ExtraSlotListFilter::Exact(st) => {
            select = select.filter(extra_slots::Column::Status.eq(st.as_str()));
        }
    }
    let select = select
        .order_by_desc(extra_slots::Column::CreatedAt)
        .order_by_desc(extra_slots::Column::Id);

    let fetched = fetch_page(&ctx.db, select, page).await?;
    let records = hydrate_extra_slot_records(&ctx.db, &event, fetched.page).await?;
    Ok(PageResponse {
        page: records,
        meta: fetched.meta,
    })
}

/// Revoke an unconsumed `'allocated'` targeted extra slot
/// (`POST /api/v1/admin/extra-slots/{allocation_id}/revoke`, `API-88`, design `5.13.2`, `FR-XSLOT-06`).
///
/// Keeps the participation at `'pending'` (returning it to `eligible_general_pending` at its
/// original `(registered_at, id)` rank) and NEVER triggers `auto_fifo`.
///
/// # Errors
/// `forbidden`, `not_found`, `validation_failed`, `extra_slot_not_revocable`,
/// `event_not_open_for_registration`.
pub async fn revoke_extra_slot(
    ctx: &AppContext,
    admin: &Actor,
    allocation_pid: &str,
    reason: &str,
) -> Result<ExtraSlotAllocationRecord, AppError> {
    if !policies::can_manage_events(admin.role, admin.status) {
        return Err(AppError::Forbidden);
    }
    let cleaned_reason = normalize_bounded_reason(
        "reason",
        reason,
        extra_slots::REASON_MAX_LENGTH,
        "Vui lòng nhập lý do thu hồi suất bổ sung (1 đến 500 ký tự).",
        "Lý do thu hồi suất bổ sung phải từ 1 đến 500 ký tự.",
    )?;
    let alloc_uuid = parse_pid(allocation_pid)?;

    // Unlocked pre-read to obtain immutable `event_id` before locking `events` (`5.13.2`).
    let pre = ExtraSlotModel::find_by_pid(&ctx.db, alloc_uuid)
        .await?
        .ok_or(AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    // (1) Lock `events FOR UPDATE`
    let event = events::Entity::find_by_id(pre.event_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    // (2) Lock `event_participations FOR UPDATE`
    let _part = event_participations::Entity::find_by_id(pre.participation_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    // (3b) Lock `attendee_applications FOR UPDATE`
    let _app = attendee_applications::Entity::find_by_id(pre.application_id)
        .lock_exclusive()
        .one(&tx)
        .await?;
    // (4) Lock `event_extra_slot_allocations FOR UPDATE`
    let esa = ExtraSlotModel::find_by_id_for_update(&tx, pre.id)
        .await?
        .ok_or(AppError::NotFound)?;
    // (5) Lock `users (admin ∪ beneficiary)` in ascending `id` `FOR SHARE`
    let user_rows = crate::models::users::Model::find_by_ids_for_share(
        &tx,
        &[admin.id, esa.beneficiary_user_id],
    )
    .await?;
    let admin_row = user_rows
        .iter()
        .find(|u| u.id == admin.id)
        .ok_or(AppError::Unauthorized)?;
    let fresh_admin = Actor {
        id: admin_row.id,
        pid: admin_row.pid,
        role: admin_row.role()?,
        status: admin_row.account_status()?,
    };
    if !policies::can_revoke_extra_slot(&fresh_admin, esa.beneficiary_user_id) {
        return Err(AppError::Forbidden);
    }

    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let now = Utc::now();
    if esa.status != STATUS_ALLOCATED {
        let cur = esa
            .effective_status_at(event_status, event.starts_at, now)?
            .to_string();
        return Err(AppError::ExtraSlotNotRevocable {
            current_status: cur,
        });
    }
    match event_status {
        EventStatus::Published if now >= event.starts_at.to_utc() => {
            return Err(AppError::EventNotOpenForRegistration { reason: "started" });
        }
        EventStatus::Completed | EventStatus::Cancelled => {
            let cur = esa
                .effective_status_at(event_status, event.starts_at, now)?
                .to_string();
            return Err(AppError::ExtraSlotNotRevocable {
                current_status: cur,
            });
        }
        EventStatus::Published => {}
        EventStatus::Draft => unreachable!(),
    }

    let now_fixed = now.fixed_offset();
    let mut esa_am = esa.into_active_model();
    esa_am.status = Set(STATUS_REVOKED.to_string());
    esa_am.revoked_by = Set(Some(fresh_admin.id));
    esa_am.revoked_reason = Set(Some(cleaned_reason));
    esa_am.released_at = Set(Some(now_fixed));
    esa_am.updated_at = Set(now_fixed);
    let updated_esa = esa_am.update(&tx).await?;

    let new_allocated = (event.allocated_extra_count - 1).max(0);
    let mut ev_am = event.into_active_model();
    ev_am.allocated_extra_count = Set(new_allocated);
    ev_am.updated_at = Set(now_fixed);
    let updated_event = ev_am.update(&tx).await?;

    tx.commit().await?;

    tracing::info!(
        allocation_pid = %updated_esa.pid,
        event_pid = %updated_event.pid,
        admin_pid = %admin.pid,
        "targeted extra slot revoked"
    );

    let mut records =
        hydrate_extra_slot_records(&ctx.db, &updated_event, vec![updated_esa]).await?;
    records
        .pop()
        .ok_or_else(|| AppError::Internal("revoked allocation hydration empty".into()))
}
