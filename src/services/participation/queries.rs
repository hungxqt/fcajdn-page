//! Read, listing, queue hydration, review-hint, and audit-extra queries for attendee participation
//! (`API-18`, `API-19`, `API-36`, `API-52`, `API-53`).

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, ColumnTrait, Condition, ConnectionTrait, EntityTrait, JoinType, QueryFilter,
    QueryOrder, QuerySelect, RelationTrait, Select,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    extractors::listing::{invalid_sort, parse_vn_search_patterns, PageParams},
    models::{
        _entities::{speaker_submissions, users},
        attendee_applications::{pending_age_and_stalled, Model as AttendeeAppModel},
        event_check_ins::{self, UserAttendanceSummary},
        event_extra_slot_allocations::{
            Model as ExtraSlotModel, STATUS_ALLOCATED, STATUS_CONSUMED,
        },
        event_participations::{
            self, attendee_application_relation, LifecycleFilter, ParticipationType, QueueCategory,
            RegistrationStatus, Relation as ParticipationRelation,
        },
        events::{self, EventStatus},
    },
    services::{fetch_page, waitlist},
    settings::AppSettings,
};

use super::validation::{parse_optional_event_id, parse_pid};
use crate::services::event_staff;

fn invalid_status() -> AppError {
    AppError::validation("status", "invalid_status", "Giá trị status không hợp lệ.")
}

fn parse_status(raw: Option<&str>) -> Result<Option<RegistrationStatus>, AppError> {
    raw.map(|v| RegistrationStatus::from_str(v).map_err(|_| invalid_status()))
        .transpose()
}

fn validate_stale_hours(stale_hours: Option<u32>) -> Result<Option<u32>, AppError> {
    use crate::settings::{STALE_PENDING_HOURS_MAX, STALE_PENDING_HOURS_MIN};
    if let Some(hours) = stale_hours {
        if !(STALE_PENDING_HOURS_MIN..=STALE_PENDING_HOURS_MAX).contains(&hours) {
            return Err(AppError::validation_with_params(
                "stale_hours",
                "range",
                &format!(
                    "stale_hours phải từ {STALE_PENDING_HOURS_MIN} đến {STALE_PENDING_HOURS_MAX}."
                ),
                serde_json::json!({
                    "min": STALE_PENDING_HOURS_MIN,
                    "max": STALE_PENDING_HOURS_MAX,
                }),
            ));
        }
    }
    Ok(stale_hours)
}

fn resolve_status_with_stale_hours(
    status: Option<&str>,
    default_status: RegistrationStatus,
    stale_hours: Option<u32>,
) -> Result<(RegistrationStatus, Option<u32>), AppError> {
    let stale_hours = validate_stale_hours(stale_hours)?;
    let parsed_status = parse_status(status)?;
    if stale_hours.is_some() {
        if let Some(explicit) = parsed_status {
            if explicit != RegistrationStatus::Pending {
                return Err(AppError::validation(
                    "status",
                    "requires_pending_status",
                    "Tham số stale_hours chỉ hỗ trợ khi status=pending.",
                ));
            }
        }
        Ok((RegistrationStatus::Pending, stale_hours))
    } else {
        Ok((parsed_status.unwrap_or(default_status), None))
    }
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
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    pub event: events::Model,
    /// `pid` of the speaker submission a fallback application originates from (v1.7).
    pub source_submission_pid: Option<Uuid>,
    /// 1-based FIFO position among eligible waitlisted rows (D7); `None` unless it applies.
    pub waitlist_position: Option<i64>,
    /// Staff check-in timestamp for this user on `event` (`Finding 27`), `None` if absent.
    pub checked_in_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
}

/// `pid` of the source speaker submissions of `applications`, keyed by submission id.
pub(crate) async fn source_submission_pids<'a, I>(
    db: &impl ConnectionTrait,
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
    let all_event_ids: Vec<i64> = by_event_id.keys().copied().collect();
    let checked_in_map = crate::models::event_check_ins::Model::find_checked_in_map_for_user(
        &ctx.db,
        actor.id,
        &all_event_ids,
    )
    .await?;
    let app_ids: Vec<i64> = apps_by_part_id.values().map(|a| a.id).collect();
    let mut answers_by_app_id =
        crate::models::attendee_application_answers::Model::find_views_by_application_ids(
            &ctx.db, &app_ids,
        )
        .await?;
    let actor_active = actor.status == AccountStatus::Active;

    let mut rows = Vec::with_capacity(fetched.page.len());
    for part in fetched.page {
        let event = by_event_id
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without event".into()))?;
        let application = apps_by_part_id.get(&part.id).cloned();
        let answers = application
            .as_ref()
            .and_then(|a| answers_by_app_id.remove(&a.id))
            .unwrap_or_default();
        let source_submission_pid = application
            .as_ref()
            .and_then(|a| a.source_speaker_submission_id)
            .and_then(|id| source_pids.get(&id).copied());
        let waitlist_position = if actor_active && waitlist::position_applies(&part, &event) {
            positions.get(&part.id).copied()
        } else {
            None
        };
        let checked_in_at = checked_in_map.get(&event.id).copied();
        rows.push(MyApplicationRow {
            participation: part,
            application,
            answers,
            event,
            source_submission_pid,
            waitlist_position,
            checked_in_at,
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
    let answers = match application.as_ref() {
        Some(app) => {
            crate::models::attendee_application_answers::Model::find_views_by_application_ids(
                &ctx.db,
                &[app.id],
            )
            .await?
            .remove(&app.id)
            .unwrap_or_default()
        }
        None => Vec::new(),
    };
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
    let checked_in_at = crate::models::event_check_ins::Model::find_checked_in_map_for_user(
        &ctx.db,
        actor.id,
        &[event.id],
    )
    .await?
    .get(&event.id)
    .copied();
    Ok(MyApplicationRow {
        participation: part,
        application,
        answers,
        event,
        source_submission_pid,
        waitlist_position,
        checked_in_at,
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
    pub stale_hours: Option<u32>,
    pub descending: bool,
}

impl AttendeeFilter {
    pub fn parse(status: Option<&str>, sort: Option<&str>) -> Result<Self, AppError> {
        Self::parse_full(status, None, None, sort)
    }

    pub fn parse_with_q(
        status: Option<&str>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        Self::parse_full(status, q, None, sort)
    }

    pub fn parse_full(
        status: Option<&str>,
        q: Option<&str>,
        stale_hours: Option<u32>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let (status, stale_hours) =
            resolve_status_with_stale_hours(status, RegistrationStatus::Registered, stale_hours)?;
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
            stale_hours,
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
    pub stale_pending_count: i64,
}

/// One attendee/application row for `list_attendees_v14` (API-36).
#[derive(Debug, Clone)]
pub struct AttendeeApplicationRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    pub attendee: users::Model,
    pub email: Option<String>,
    pub reviewer: Option<users::Model>,
    /// `pid` of the source speaker submission of a fallback application (v1.7).
    pub source_submission_pid: Option<Uuid>,
    /// Admin who promoted a waitlisted entry (`None` for auto-promotion or no promotion).
    pub promoted_by_user: Option<users::Model>,
    /// Recorded check-in for this registered attendee (`API-36`, v1.8).
    pub check_in: Option<event_check_ins::Model>,
    pub can_approve: bool,
    pub can_approve_with_priority_override: bool,
    pub can_reject: bool,
    pub approve_blocked_reason: Option<ApproveBlockReason>,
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

/// List attendee participations and applications of one event with summary counts (`API-36`,
/// design 8.6.6), also returning the loaded `events::Model` so callers avoid redundant queries.
pub async fn list_attendees_v14_with_event(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    filter: AttendeeFilter,
    page: &PageParams,
) -> Result<
    (
        PageResponse<AttendeeApplicationRow>,
        AttendeeSummary,
        events::Model,
    ),
    AppError,
> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let pid = parse_pid(event_pid)?;
    let event = events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let staff_role = event_staff::require_event_access(
        &ctx.db,
        event.id,
        event.status_enum()?,
        actor,
        EventStaffRole::CoOrganizer,
    )
    .await?;
    let actor_email_verified = true;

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

    if let Some(hours) = filter.stale_hours {
        select = select
            .join(JoinType::LeftJoin, attendee_application_relation())
            .filter(Expr::cust_with_values(
                r#"COALESCE("attendee_applications"."promoted_at", "event_participations"."registered_at") <= now() - make_interval(hours => $1)"#,
                [i32::try_from(hours).unwrap_or(i32::MAX)],
            ));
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
    let app_ids: Vec<i64> = apps.values().map(|a| a.id).collect();
    let mut answers_by_app_id =
        crate::models::attendee_application_answers::Model::find_views_by_application_ids(
            &ctx.db, &app_ids,
        )
        .await?;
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
    let show_email =
        policies::can_view_event_attendees(actor, actor_email_verified, staff_role);
    let now = Utc::now();
    let (extra_slots_by_part, priority_ranks_by_part) =
        if filter.status == RegistrationStatus::Pending && !fetched.page.is_empty() {
            let part_ids: Vec<i64> = fetched.page.iter().map(|p| p.id).collect();
            let extras =
                ExtraSlotModel::find_latest_relevant_by_participation_ids(&ctx.db, &part_ids)
                    .await?;
            let ranks = if event.is_live_published(now) {
                batch_priority_ranks_by_participation_id(&ctx.db, &[event.id]).await?
            } else {
                HashMap::new()
            };
            (extras, ranks)
        } else {
            (HashMap::new(), HashMap::new())
        };

    let mut rows = Vec::with_capacity(fetched.page.len());
    for part in fetched.page {
        let attendee = users_by_id
            .get(&part.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("registration without user".into()))?;
        let application = apps.get(&part.id).cloned();
        let answers = application
            .as_ref()
            .and_then(|a| answers_by_app_id.remove(&a.id))
            .unwrap_or_default();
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
        let has_live_allocated_extra_slot = extra_slots_by_part
            .get(&part.id)
            .is_some_and(|a| a.status == STATUS_ALLOCATED)
            && event.is_live_published(now);
        let priority_rank = priority_ranks_by_part.get(&part.id).copied();
        let (can_approve, can_approve_with_priority_override, approve_blocked_reason) =
            compute_review_hints_for_event(
                actor,
                actor_email_verified,
                staff_role,
                &attendee,
                &part,
                &event,
                has_live_allocated_extra_slot,
                priority_rank,
                now,
            );
        let can_reject = can_reject_application_for_event(
            actor,
            actor_email_verified,
            staff_role,
            attendee.id,
            &part,
            &event,
        );
        rows.push(AttendeeApplicationRow {
            participation: part,
            application,
            answers,
            attendee,
            email,
            reviewer,
            source_submission_pid,
            promoted_by_user,
            check_in,
            can_approve,
            can_approve_with_priority_override,
            can_reject,
            approve_blocked_reason,
        });
    }

    let status_counts =
        event_participations::Model::attendee_status_counts_for_event(&ctx.db, event.id).await?;
    let checked_in =
        event_check_ins::Model::count_event_attendee_check_ins(&ctx.db, event.id).await?;
    let settings = AppSettings::get(ctx)?;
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
    let stale_pending_count = event_participations::Model::stale_pending_count_for_event(
        &ctx.db,
        event.id,
        settings.registration.default_stale_pending_hours,
    )
    .await?;

    let summary = AttendeeSummary {
        waitlisted: status_counts.waitlisted,
        pending: status_counts.pending,
        registered: i64::from(event.registered_count),
        checked_in,
        rejected: status_counts.rejected,
        cancelled: status_counts.cancelled,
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
        stale_pending_count,
    };

    Ok((
        PageResponse {
            page: rows,
            meta: fetched.meta,
        },
        summary,
        event,
    ))
}

/// Compatibility wrapper for `list_attendees_v14_with_event` returning `(page, summary)`.
pub async fn list_attendees_v14(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    filter: AttendeeFilter,
    page: &PageParams,
) -> Result<(PageResponse<AttendeeApplicationRow>, AttendeeSummary), AppError> {
    let (res, summary, _) =
        list_attendees_v14_with_event(ctx, actor, event_pid, filter, page).await?;
    Ok((res, summary))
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
    pub stale_hours: Option<u32>,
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
        Self::parse_full(
            event_id,
            status,
            lifecycle,
            queue_category,
            stalled,
            None,
            q,
            sort,
        )
    }

    /// Parse full `API-52` v1.10 + Finding 6 `q` + Finding 20 `stale_hours` query parameters.
    #[allow(clippy::too_many_arguments)]
    pub fn parse_full(
        event_id: Option<&str>,
        status: Option<&str>,
        lifecycle: Option<&str>,
        queue_category: Option<&str>,
        stalled: Option<bool>,
        stale_hours: Option<u32>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let event_id = parse_optional_event_id(event_id)?;
        let (status, stale_hours) =
            resolve_status_with_stale_hours(status, RegistrationStatus::Pending, stale_hours)?;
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
            stale_hours,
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
    compute_review_hints_for_event(
        admin,
        admin.role == Role::Admin,
        None,
        applicant,
        part,
        event,
        has_allocated_extra_slot,
        priority_rank,
        now,
    )
}

/// Scoped F23 version of [`compute_review_hints`] supporting `co_organizer` staff.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn compute_review_hints_for_event(
    admin: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    applicant: &users::Model,
    part: &event_participations::Model,
    event: &events::Model,
    has_allocated_extra_slot: bool,
    priority_rank: Option<i64>,
    now: DateTime<Utc>,
) -> (bool, bool, Option<ApproveBlockReason>) {
    if !policies::can_review_attendee_application_for_event(
        admin,
        actor_email_verified,
        staff_role,
        applicant.id,
    ) {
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
    can_reject_application_for_event(admin, admin.role == Role::Admin, None, applicant_id, part, event)
}

/// Scoped F23 version of [`can_reject_application`] supporting `co_organizer` staff.
#[must_use]
pub fn can_reject_application_for_event(
    admin: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    applicant_id: i64,
    part: &event_participations::Model,
    event: &events::Model,
) -> bool {
    policies::can_review_attendee_application_for_event(
        admin,
        actor_email_verified,
        staff_role,
        applicant_id,
    ) && part.status == RegistrationStatus::Pending.as_str()
        && event.status == EventStatus::Published.as_str()
}

/// One row for `AdminRegistrationView` (`GET /api/v1/admin/registrations` and `/{id}`, API-50..53, 67, 69).
#[derive(Debug, Clone)]
pub struct AdminApplicationRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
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

async fn batch_priority_ranks_by_participation_id<C: ConnectionTrait>(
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
    let scope = event_staff::resolve_cross_event_list_scope(
        &ctx.db,
        actor,
        filter.event_id,
    )
    .await?;
    let staff_role = scope.as_ref().and_then(|(_, role)| *role);
    let effective_event_pid = scope
        .as_ref()
        .map(|(ev, _)| ev.pid)
        .or(filter.event_id);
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

    if let Some(event_pid) = effective_event_pid {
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

    if let Some(hours) = filter.stale_hours {
        select = select.filter(Expr::cust_with_values(
            r#"COALESCE("attendee_applications"."promoted_at", "event_participations"."registered_at") <= now() - make_interval(hours => $1)"#,
            [i32::try_from(hours).unwrap_or(i32::MAX)],
        ));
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
    hydrate_admin_application_rows(ctx, actor, staff_role, &settings, fetched.page)
        .await
        .map(|rows| PageResponse {
            page: rows,
            meta: fetched.meta,
        })
}

async fn hydrate_admin_application_rows(
    ctx: &AppContext,
    actor: &Actor,
    staff_role: Option<EventStaffRole>,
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
    let app_ids: Vec<i64> = apps.values().map(|a| a.id).collect();
    let mut answers_by_app_id =
        crate::models::attendee_application_answers::Model::find_views_by_application_ids(
            &ctx.db, &app_ids,
        )
        .await?;
    let source_pids = source_submission_pids(&ctx.db, apps.values()).await?;
    let applicant_ids: Vec<i64> = parts.iter().map(|p| p.user_id).collect();
    let attendance_by_user =
        event_check_ins::Model::batch_user_attendance_summaries(&ctx.db, &applicant_ids).await?;
    let part_ids: Vec<i64> = parts.iter().map(|p| p.id).collect();
    let extra_slots_by_part =
        ExtraSlotModel::find_latest_relevant_by_participation_ids(&ctx.db, &part_ids).await?;
    let eligible_general_pending_by_event =
        event_participations::Model::eligible_general_pending_counts_by_event_ids(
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
        let answers = application
            .as_ref()
            .and_then(|a| answers_by_app_id.remove(&a.id))
            .unwrap_or_default();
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

        let actor_email_verified = actor.role == Role::Admin || staff_role.is_some();
        let (can_approve, can_approve_with_priority_override, approve_blocked_reason) =
            compute_review_hints_for_event(
                actor,
                actor_email_verified,
                staff_role,
                &applicant,
                &part,
                &event,
                has_live_allocated_extra_slot,
                priority_rank,
                now,
            );
        let can_reject = can_reject_application_for_event(
            actor,
            actor_email_verified,
            staff_role,
            applicant.id,
            &part,
            &event,
        );

        rows.push(AdminApplicationRow {
            participation: part,
            application,
            answers,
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
    db: &impl ConnectionTrait,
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
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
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

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let staff_role = event_staff::require_event_access(
        &ctx.db,
        event.id,
        event.status_enum()?,
        actor,
        EventStaffRole::CoOrganizer,
    )
    .await?;

    let mut rows =
        hydrate_admin_application_rows(ctx, actor, staff_role, &settings, vec![part]).await?;
    rows.pop()
        .ok_or_else(|| AppError::Internal("admin_get_application hydration empty".into()))
}
