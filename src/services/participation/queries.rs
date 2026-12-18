//! Read, listing, queue hydration, review-hint, and audit-extra queries for attendee participation
//! (`API-18`, `API-19`, `API-36`, `API-52`, `API-53`).

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, AccessMode, ColumnTrait, Condition, EntityTrait, IsolationLevel, JoinType,
    QueryFilter, QueryOrder, QuerySelect, RelationTrait, Select, TransactionTrait, Value,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    extractors::listing::{invalid_sort, parse_vn_search_patterns, PageParams},
    models::{
        _entities::{event_participation_restrictions, users},
        attendee_applications::{
            applicant_visible_status_condition, pending_age_and_stalled, Model as AttendeeAppModel,
        },
        event_check_ins::{self, UserAttendanceSummary},
        event_participation_restrictions as restriction_model,
        event_participations::{
            self, attendee_application_relation, ParticipationType, ReconfirmationCounts,
            ReconfirmationStatus, RegistrationStatus, Relation as ParticipationRelation,
        },
        events::{self, EventStatus},
        profile_links::ProfilePlatform,
        users::{CLOUD_EXPERIENCE_BANDS, OCCUPATION_STATUSES},
    },
    services::fetch_page,
    settings::AppSettings,
    views::roster_csv::{append_roster_csv_rows, render_roster_csv_with_intake},
};

use super::review::AttendeeReviewOutcome;
use super::validation::{parse_optional_event_id, parse_pid};
use crate::services::event_staff;

fn invalid_status() -> AppError {
    AppError::validation("status", "invalid_status", "The status value is invalid.")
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

fn stale_requires_pending() -> AppError {
    AppError::validation(
        "status",
        "requires_pending_status",
        "Tham số stale_hours chỉ hỗ trợ khi status=pending.",
    )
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
                return Err(stale_requires_pending());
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
            "The time value is invalid.",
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
    /// Staff check-in timestamp for this user on `event` (`Finding 27`), `None` if absent.
    pub checked_in_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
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
        .join(JoinType::LeftJoin, attendee_application_relation())
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::UserId.eq(actor.id));

    if let Some(status) = filter.status {
        select = select.filter(applicant_visible_status_condition(status));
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
        let checked_in_at = checked_in_map.get(&event.id).copied();
        rows.push(MyApplicationRow {
            participation: part,
            application,
            answers,
            event,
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
    pub reconfirmation_status: Option<ReconfirmationStatus>,
    pub descending: bool,
}

fn parse_reconfirmation_status(
    raw: Option<&str>,
) -> Result<Option<ReconfirmationStatus>, AppError> {
    raw.map(|v| {
        ReconfirmationStatus::from_str(v).map_err(|_| {
            AppError::validation(
                "reconfirmation_status",
                "invalid_reconfirmation_status",
                "The reconfirmation_status value is invalid.",
            )
        })
    })
    .transpose()
}

impl AttendeeFilter {
    pub fn parse(status: Option<&str>, sort: Option<&str>) -> Result<Self, AppError> {
        Self::parse_full_with_reconfirmation(status, None, None, None, sort)
    }

    pub fn parse_with_q(
        status: Option<&str>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        Self::parse_full_with_reconfirmation(status, q, None, None, sort)
    }

    pub fn parse_full(
        status: Option<&str>,
        q: Option<&str>,
        stale_hours: Option<u32>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        Self::parse_full_with_reconfirmation(status, q, stale_hours, None, sort)
    }

    pub fn parse_full_with_reconfirmation(
        status: Option<&str>,
        q: Option<&str>,
        stale_hours: Option<u32>,
        reconfirmation_status: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let reconf = parse_reconfirmation_status(reconfirmation_status)?;
        let default_status = if matches!(
            reconf,
            Some(ReconfirmationStatus::Released | ReconfirmationStatus::AutoReleased)
        ) {
            RegistrationStatus::Cancelled
        } else {
            RegistrationStatus::Registered
        };
        let (status, stale_hours) =
            resolve_status_with_stale_hours(status, default_status, stale_hours)?;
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
            reconfirmation_status: reconf,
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
    pub pending: i64,
    pub registered: i64,
    pub checked_in: i64,
    pub rejected: i64,
    pub cancelled: i64,
    pub revoked: i64,
    pub capacity: i32,
    pub seats_remaining: i32,
    pub stale_pending_count: i64,
    pub reconfirmation_counts: ReconfirmationCounts,
}

/// One attendee/application row for `list_attendees_v14` (API-36).
/// Hydrated active restriction row plus resolved creator/lifter actors.
#[derive(Debug, Clone)]
pub struct ActiveRestrictionRow {
    pub restriction: event_participation_restrictions::Model,
    pub created_by: Option<users::Model>,
    pub lifted_by: Option<users::Model>,
}

/// Batch-load active self-service participation restrictions along with their creator/lifter user rows.
pub(crate) async fn load_active_restriction_rows(
    ctx: &AppContext,
    pairs: &[(i64, i64)],
) -> Result<HashMap<(i64, i64), ActiveRestrictionRow>, AppError> {
    let raw = restriction_model::Model::active_map_for_pairs(&ctx.db, pairs).await?;
    if raw.is_empty() {
        return Ok(HashMap::new());
    }
    let mut actor_ids: Vec<i64> = raw
        .values()
        .flat_map(|r| [r.created_by, r.lifted_by].into_iter().flatten())
        .collect();
    actor_ids.sort_unstable();
    actor_ids.dedup();
    let actor_map: HashMap<i64, users::Model> = if actor_ids.is_empty() {
        HashMap::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(actor_ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect()
    };
    Ok(raw
        .into_iter()
        .map(|(k, r)| {
            let created_by = r.created_by.and_then(|id| actor_map.get(&id).cloned());
            let lifted_by = r.lifted_by.and_then(|id| actor_map.get(&id).cloned());
            (
                k,
                ActiveRestrictionRow {
                    restriction: r,
                    created_by,
                    lifted_by,
                },
            )
        })
        .collect())
}

#[derive(Debug, Clone)]
pub struct AttendeeApplicationRow {
    pub participation: event_participations::Model,
    pub application: Option<AttendeeAppModel>,
    pub answers: Vec<crate::views::intake_questions::ApplicationAnswerView>,
    pub attendee: users::Model,
    pub email: Option<String>,
    pub reviewer: Option<users::Model>,
    pub approver: Option<users::Model>,
    /// Recorded check-in for this registered attendee (`API-36`, v1.8).
    pub check_in: Option<event_check_ins::Model>,
    pub has_checked_in: bool,
    pub can_approve: bool,
    pub can_reject: bool,
    pub can_revoke: bool,
    pub approve_blocked_reason: Option<ApproveBlockReason>,
    pub reject_blocked_reason: Option<ModerationBlockReason>,
    pub revoke_blocked_reason: Option<ModerationBlockReason>,
    pub active_restriction: Option<ActiveRestrictionRow>,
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
    user_ids.extend(apps.values().filter_map(|a| a.approved_by));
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

fn select_event_attendees(
    event_id: i64,
    filter: &AttendeeFilter,
    project_user: bool,
) -> Result<Select<event_participations::Entity>, AppError> {
    let mut select = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        )
        .filter(event_participations::Column::Status.eq(filter.status.as_str()));

    if project_user || filter.q.is_some() {
        select = select.join(JoinType::InnerJoin, ParticipationRelation::Users.def());
    }
    if let Some(q) = filter.q.as_deref() {
        let (folded_pattern, raw_pattern) = parse_vn_search_patterns(q)?;
        select = select.filter(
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
        select = select.filter(Expr::cust_with_values(
            r#""event_participations"."registered_at" <= now() - make_interval(hours => $1)"#,
            [i32::try_from(hours).unwrap_or(i32::MAX)],
        ));
    }

    if let Some(rc) = filter.reconfirmation_status {
        select = select.filter(event_participations::Column::ReconfirmationStatus.eq(rc.as_str()));
    }

    Ok(if filter.descending {
        select
            .order_by_desc(event_participations::Column::RegisteredAt)
            .order_by_desc(event_participations::Column::Id)
    } else {
        select
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id)
    })
}

/// Export the exact matching attendee set in API-36 order, without hydrating the review view.
pub async fn export_registrations_csv(
    ctx: &AppContext,
    event_pid: &str,
    filter: &AttendeeFilter,
    expected_count: u64,
) -> Result<(Uuid, String), AppError> {
    let pid = parse_pid(event_pid)?;
    let tx = ctx
        .db
        .begin_with_config(
            Some(sea_orm::IsolationLevel::RepeatableRead),
            Some(sea_orm::AccessMode::ReadOnly),
        )
        .await?;
    let event = events::Model::find_by_pid(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    let select = select_event_attendees(event.id, filter, true)?;
    // One extra row detects a stale low count without loading the rest of a larger result.
    let limit = expected_count.saturating_add(1).min(i64::MAX as u64);
    let rows = event_participations::Model::find_attendee_roster(&tx, select, limit).await?;
    if rows.len() as u64 != expected_count {
        return Err(AppError::ExportCountChanged);
    }
    let active_questions =
        crate::models::event_intake_questions::Model::find_active_for_event(&tx, event.id).await?;
    let now = Utc::now();
    if active_questions.is_empty() {
        tx.commit().await?;
        let csv = render_roster_csv_with_intake(
            &rows,
            event_status,
            event.starts_at,
            now,
            &active_questions,
            &HashMap::new(),
        );
        return Ok((event.pid, csv));
    }

    let mut csv = render_roster_csv_with_intake(
        &[],
        event_status,
        event.starts_at,
        now,
        &active_questions,
        &HashMap::new(),
    );
    // Keep at most one batch of intake answers in memory. Preserve the selection's order.
    const ANSWER_BATCH_ROWS: usize = 1024;
    for batch in rows.chunks(ANSWER_BATCH_ROWS) {
        let app_ids: Vec<i64> = batch.iter().filter_map(|row| row.application_id).collect();
        let answers =
            crate::models::attendee_application_answers::Model::find_views_by_application_ids(
                &tx, &app_ids,
            )
            .await?;
        append_roster_csv_rows(
            &mut csv,
            batch,
            event_status,
            event.starts_at,
            now,
            &active_questions,
            &answers,
        );
    }

    tx.commit().await?;
    Ok((event.pid, csv))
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

    let select = select_event_attendees(event.id, &filter, false)?;
    let fetched = fetch_page(&ctx.db, select, page).await?;
    let (apps, users_by_id) = batch_load_users_and_apps(ctx, &fetched.page).await?;
    let app_ids: Vec<i64> = apps.values().map(|a| a.id).collect();
    let mut answers_by_app_id =
        crate::models::attendee_application_answers::Model::find_views_by_application_ids(
            &ctx.db, &app_ids,
        )
        .await?;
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
    let part_ids: Vec<i64> = fetched.page.iter().map(|p| p.id).collect();
    let checked_in_part_ids =
        event_check_ins::Model::checked_in_participation_ids(&ctx.db, &part_ids).await?;
    let event_user_pairs: Vec<(i64, i64)> = fetched
        .page
        .iter()
        .map(|p| (p.event_id, p.user_id))
        .collect();
    let restrictions_by_pair = load_active_restriction_rows(ctx, &event_user_pairs).await?;
    let show_email = policies::can_view_event_attendees(actor, actor_email_verified, staff_role);
    let now = Utc::now();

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
        let approver = application
            .as_ref()
            .and_then(|a| a.approved_by)
            .and_then(|id| users_by_id.get(&id).cloned());
        let email = show_email.then(|| attendee.email.clone());
        let check_in = (part.status == RegistrationStatus::Registered.as_str())
            .then(|| check_ins_by_user.get(&part.user_id).cloned())
            .flatten();
        let has_checked_in = checked_in_part_ids.contains(&part.id) || check_in.is_some();
        let (can_approve, approve_blocked_reason) = compute_review_hints_for_event(
            actor,
            actor_email_verified,
            staff_role,
            &attendee,
            &part,
            &event,
            now,
        );
        let (can_reject, reject_blocked_reason, can_revoke, revoke_blocked_reason) =
            compute_attendee_moderation_hints_for_event(
                actor,
                actor_email_verified,
                staff_role,
                attendee.id,
                &part,
                &event,
                has_checked_in,
                now,
            );
        let active_restriction = restrictions_by_pair
            .get(&(part.event_id, part.user_id))
            .cloned();
        rows.push(AttendeeApplicationRow {
            participation: part,
            application,
            answers,
            attendee,
            email,
            reviewer,
            approver,
            check_in,
            has_checked_in,
            can_approve,
            can_reject,
            can_revoke,
            approve_blocked_reason,
            reject_blocked_reason,
            revoke_blocked_reason,
            active_restriction,
        });
    }

    let status_counts =
        event_participations::Model::attendee_status_counts_for_event(&ctx.db, event.id).await?;
    let checked_in =
        event_check_ins::Model::count_event_attendee_check_ins(&ctx.db, event.id).await?;
    let settings = AppSettings::get(ctx)?;
    let stale_pending_count = event_participations::Model::stale_pending_count_for_event(
        &ctx.db,
        event.id,
        settings.registration.default_stale_pending_hours,
    )
    .await?;
    let reconfirmation_counts =
        event_participations::Model::reconfirmation_counts_for_event(&ctx.db, event.id).await?;

    let summary = AttendeeSummary {
        pending: status_counts.pending,
        registered: i64::from(event.registered_count),
        checked_in,
        rejected: status_counts.rejected,
        cancelled: status_counts.cancelled,
        revoked: status_counts.revoked,
        capacity: event.capacity,
        seats_remaining: (event.capacity - event.registered_count).max(0),
        stale_pending_count,
        reconfirmation_counts,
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
    /// `(ep.registered_at ASC, ep.id ASC)` (`applied_at` / `registered_at`, the default).
    #[default]
    AppliedAtAsc,
    /// `(ep.registered_at DESC, ep.id DESC)` (`-applied_at` / `-registered_at`).
    AppliedAtDesc,
    /// Applicants with a LinkedIn or Facebook link first, then `ep.registered_at ASC, ep.id ASC`.
    LinksFirst,
}

/// Match the users whose stored values pass the shared profile link validator.
const HAS_PROFILE_LINK_SQL: &str = r#""users"."id" = ANY($1::bigint[])"#;

/// Parsed filter for cross-event admin review queue (`GET /api/v1/admin/registrations`, API-52).
#[derive(Debug)]
pub struct AdminQueueFilter {
    pub event_id: Option<Uuid>,
    /// `None` represents an explicit `status=all`. An omitted status defaults to pending.
    pub status: Option<RegistrationStatus>,
    pub stale_hours: Option<u32>,
    pub q: Option<String>,
    pub sort: AdminQueueSort,
    /// `users.occupation_status` (`student` or `working`).
    pub occupation_status: Option<&'static str>,
    /// `users.cloud_experience_band` (`lt_1`, `1_3`, `3_5`, `gt_5`).
    pub cloud_experience_band: Option<&'static str>,
    /// `Some(true)`: at least one profile link; `Some(false)`: none.
    pub has_links: Option<bool>,
}

fn pick_allowed(
    raw: Option<&str>,
    allowed: &'static [&'static str],
    field: &'static str,
) -> Result<Option<&'static str>, AppError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(value) => allowed
            .iter()
            .copied()
            .find(|a| *a == value)
            .map(Some)
            .ok_or_else(|| {
                AppError::validation(field, "invalid_value", "The filter value is not allowed.")
            }),
    }
}

impl AdminQueueFilter {
    /// Add the applicant-profile filters of `API-52`.
    ///
    /// # Errors
    /// `validation_failed` on `occupation_status`, `cloud_experience_band` or `has_links`.
    pub fn with_profile_filters(
        mut self,
        occupation_status: Option<&str>,
        cloud_experience_band: Option<&str>,
        has_links: Option<&str>,
    ) -> Result<Self, AppError> {
        self.occupation_status =
            pick_allowed(occupation_status, &OCCUPATION_STATUSES, "occupation_status")?;
        self.cloud_experience_band = pick_allowed(
            cloud_experience_band,
            &CLOUD_EXPERIENCE_BANDS,
            "cloud_experience_band",
        )?;
        self.has_links = match has_links.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some("true") => Some(true),
            Some("false") => Some(false),
            Some(_) => {
                return Err(AppError::validation(
                    "has_links",
                    "invalid_value",
                    "has_links must be true or false.",
                ))
            }
        };
        Ok(self)
    }

    /// Parse `event_id`, `status` and `sort` with no search.
    pub fn parse(
        event_id: Option<&str>,
        status: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        Self::parse_with_q(event_id, status, None, sort)
    }

    /// Parse the `API-52` query parameters.
    pub fn parse_with_q(
        event_id: Option<&str>,
        status: Option<&str>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        Self::parse_full(event_id, status, None, q, sort)
    }

    /// Parse full `API-52` + Finding 6 `q` + Finding 20 `stale_hours` query parameters.
    pub fn parse_full(
        event_id: Option<&str>,
        status: Option<&str>,
        stale_hours: Option<u32>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let event_id = parse_optional_event_id(event_id)?;
        let (status, stale_hours) = if status == Some("all") {
            if validate_stale_hours(stale_hours)?.is_some() {
                return Err(stale_requires_pending());
            }
            (None, None)
        } else {
            let (status, stale_hours) =
                resolve_status_with_stale_hours(status, RegistrationStatus::Pending, stale_hours)?;
            (Some(status), stale_hours)
        };
        let q = q
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref query) = q {
            let _ = parse_vn_search_patterns(query)?;
        }
        let sort = match sort.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("applied_at") | Some("registered_at") => AdminQueueSort::AppliedAtAsc,
            Some("-applied_at") | Some("-registered_at") => AdminQueueSort::AppliedAtDesc,
            Some("links_first") => AdminQueueSort::LinksFirst,
            Some(_) => return Err(invalid_sort()),
        };
        Ok(Self {
            event_id,
            status,
            stale_hours,
            q,
            sort,
            occupation_status: None,
            cloud_experience_band: None,
            has_links: None,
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
        }
    }
}

/// Compute approval eligibility and its advisory block reason.
#[must_use]
pub fn compute_review_hints(
    admin: &Actor,
    applicant: &users::Model,
    part: &event_participations::Model,
    event: &events::Model,
    now: DateTime<Utc>,
) -> (bool, Option<ApproveBlockReason>) {
    compute_review_hints_for_event(
        admin,
        admin.role == Role::Admin,
        None,
        applicant,
        part,
        event,
        now,
    )
}

/// Scoped F23 version of [`compute_review_hints`] supporting `co_organizer` staff.
#[must_use]
pub fn compute_review_hints_for_event(
    admin: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    applicant: &users::Model,
    part: &event_participations::Model,
    event: &events::Model,
    now: DateTime<Utc>,
) -> (bool, Option<ApproveBlockReason>) {
    if !policies::can_review_attendee_application_for_event(
        admin,
        actor_email_verified,
        staff_role,
        applicant.id,
    ) {
        return (false, Some(ApproveBlockReason::OwnApplication));
    }
    if part.status != RegistrationStatus::Pending.as_str() {
        return (false, Some(ApproveBlockReason::NotPending));
    }
    if event.status != EventStatus::Published.as_str() {
        return (false, Some(ApproveBlockReason::EventNotOpen));
    }
    if event.starts_at <= now {
        return (false, Some(ApproveBlockReason::Started));
    }
    if applicant.account_status().ok() != Some(AccountStatus::Active) {
        return (false, Some(ApproveBlockReason::ApplicantNotActive));
    }
    (true, None)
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
    compute_review_hints(admin, applicant, part, event, now).1
}

/// Advisory block reason for Reject / Revoke moderation actions in admin & organizer UIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModerationBlockReason {
    AdminOnly,
    OwnApplication,
    EventNotOpen,
    Started,
    CheckedIn,
    NotModeratable,
}

impl ModerationBlockReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AdminOnly => "admin_only",
            Self::OwnApplication => "own_application",
            Self::EventNotOpen => "event_not_open",
            Self::Started => "started",
            Self::CheckedIn => "checked_in",
            Self::NotModeratable => "not_moderatable",
        }
    }
}

/// Compute advisory `(can_reject, reject_blocked_reason, can_revoke, revoke_blocked_reason)` for
/// an attendee participation matching backend enforcement precedence.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_attendee_moderation_hints_for_event(
    admin: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    applicant_id: i64,
    part: &event_participations::Model,
    event: &events::Model,
    has_checked_in: bool,
    now: DateTime<Utc>,
) -> (
    bool,
    Option<ModerationBlockReason>,
    bool,
    Option<ModerationBlockReason>,
) {
    let common_state_block = || -> Option<ModerationBlockReason> {
        let is_pending = part.status == RegistrationStatus::Pending.as_str();
        let is_registered = part.status == RegistrationStatus::Registered.as_str();
        if !is_pending && !is_registered {
            return Some(ModerationBlockReason::NotModeratable);
        }
        if event.status != EventStatus::Published.as_str() {
            return Some(ModerationBlockReason::EventNotOpen);
        }
        if is_registered {
            if event.starts_at <= now {
                return Some(ModerationBlockReason::Started);
            }
            if has_checked_in {
                return Some(ModerationBlockReason::CheckedIn);
            }
        }
        None
    };

    let reject_block = if !policies::can_review_attendee_application_for_event(
        admin,
        actor_email_verified,
        staff_role,
        applicant_id,
    ) {
        Some(ModerationBlockReason::OwnApplication)
    } else {
        common_state_block()
    };

    let revoke_block = if admin.role != Role::Admin {
        Some(ModerationBlockReason::AdminOnly)
    } else if !policies::can_revoke_attendee_for_event(admin, applicant_id) {
        Some(ModerationBlockReason::OwnApplication)
    } else {
        common_state_block()
    };

    (
        reject_block.is_none(),
        reject_block,
        revoke_block.is_none(),
        revoke_block,
    )
}

/// Advisory `can_reject` matching API-51 rules (published events remain rejectable while pending,
/// and registered rows remain rejectable prior to `starts_at` if not checked in).
#[must_use]
pub fn can_reject_application(
    admin: &Actor,
    applicant_id: i64,
    part: &event_participations::Model,
    event: &events::Model,
) -> bool {
    can_reject_application_for_event(
        admin,
        admin.role == Role::Admin,
        None,
        applicant_id,
        part,
        event,
    )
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
    compute_attendee_moderation_hints_for_event(
        admin,
        actor_email_verified,
        staff_role,
        applicant_id,
        part,
        event,
        false,
        Utc::now(),
    )
    .0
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
    pub approver: Option<users::Model>,
    pub has_checked_in: bool,
    pub pending_age_seconds: Option<i64>,
    pub can_approve: bool,
    pub can_reject: bool,
    pub can_revoke: bool,
    pub approve_blocked_reason: Option<ApproveBlockReason>,
    pub reject_blocked_reason: Option<ModerationBlockReason>,
    pub revoke_blocked_reason: Option<ModerationBlockReason>,
    pub active_restriction: Option<ActiveRestrictionRow>,
}

/// List attendee applications across events for admin review (`GET /api/v1/admin/registrations`, API-52).
pub async fn admin_list_applications(
    ctx: &AppContext,
    actor: &Actor,
    filter: AdminQueueFilter,
    page: &PageParams,
) -> Result<PageResponse<AdminApplicationRow>, AppError> {
    let scope =
        event_staff::resolve_cross_event_list_scope(&ctx.db, actor, filter.event_id).await?;
    let staff_role = scope.as_ref().and_then(|(_, role)| *role);
    let effective_event_pid = scope.as_ref().map(|(ev, _)| ev.pid).or(filter.event_id);
    let settings = AppSettings::get(ctx)?;

    let mut select = event_participations::Entity::find()
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
        .join(JoinType::LeftJoin, attendee_application_relation())
        .filter(
            event_participations::Column::ParticipationType
                .eq(ParticipationType::Attendee.as_str()),
        );

    if let Some(status) = filter.status {
        select = select.filter(event_participations::Column::Status.eq(status.as_str()));
    }
    if let Some(event_pid) = effective_event_pid {
        select = select.filter(events::Column::Pid.eq(event_pid));
    }

    if let Some(value) = filter.occupation_status {
        select = select.filter(users::Column::OccupationStatus.eq(value));
    }
    if let Some(value) = filter.cloud_experience_band {
        select = select.filter(users::Column::CloudExperienceBand.eq(value));
    }
    if let Some(hours) = filter.stale_hours {
        select = select.filter(Expr::cust_with_values(
            r#""event_participations"."registered_at" <= now() - make_interval(hours => $1)"#,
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

    let tx = if filter.has_links.is_some() || filter.sort == AdminQueueSort::LinksFirst {
        let tx = ctx
            .db
            .begin_with_config(
                Some(IsolationLevel::RepeatableRead),
                Some(AccessMode::ReadOnly),
            )
            .await?;
        // Only inspect unique, in-scope applicants with a stored link. Keep their
        // classification and the SQL count/page reads on the same snapshot.
        let candidates = select
            .clone()
            .filter(
                Condition::any()
                    .add(users::Column::LinkedinUrl.is_not_null())
                    .add(users::Column::FacebookUrl.is_not_null()),
            )
            .select_only()
            .column(users::Column::Id)
            .column(users::Column::LinkedinUrl)
            .column(users::Column::FacebookUrl)
            .distinct()
            .into_tuple::<(i64, Option<String>, Option<String>)>()
            .all(&tx)
            .await?;
        let linked_user_ids: Vec<i64> = candidates
            .into_iter()
            .filter_map(|(id, linkedin, facebook)| {
                (ProfilePlatform::LinkedIn
                    .href(linkedin.as_deref())
                    .is_some()
                    || ProfilePlatform::Facebook
                        .href(facebook.as_deref())
                        .is_some())
                .then_some(id)
            })
            .collect();

        if let Some(has_links) = filter.has_links {
            select = select.filter(Expr::cust_with_values(
                format!("({HAS_PROFILE_LINK_SQL}) = $2"),
                [Value::from(linked_user_ids), has_links.into()],
            ));
        } else {
            select = select.order_by_desc(Expr::cust_with_values(
                HAS_PROFILE_LINK_SQL,
                [Value::from(linked_user_ids)],
            ));
        }
        Some(tx)
    } else {
        None
    };

    let select = match filter.sort {
        AdminQueueSort::AppliedAtAsc | AdminQueueSort::LinksFirst => select
            .order_by_asc(event_participations::Column::RegisteredAt)
            .order_by_asc(event_participations::Column::Id),
        AdminQueueSort::AppliedAtDesc => select
            .order_by_desc(event_participations::Column::RegisteredAt)
            .order_by_desc(event_participations::Column::Id),
    };
    let fetched = if let Some(tx) = tx {
        let fetched = fetch_page(&tx, select, page).await?;
        tx.commit().await?;
        fetched
    } else {
        fetch_page(&ctx.db, select, page).await?
    };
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
    let applicant_ids: Vec<i64> = parts.iter().map(|p| p.user_id).collect();
    let attendance_by_user =
        event_check_ins::Model::batch_user_attendance_summaries(&ctx.db, &applicant_ids).await?;
    let part_ids: Vec<i64> = parts.iter().map(|p| p.id).collect();
    let checked_in_part_ids =
        event_check_ins::Model::checked_in_participation_ids(&ctx.db, &part_ids).await?;
    let event_user_pairs: Vec<(i64, i64)> = parts.iter().map(|p| (p.event_id, p.user_id)).collect();
    let restrictions_by_pair = load_active_restriction_rows(ctx, &event_user_pairs).await?;

    let now = Utc::now();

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
        let approver = application
            .as_ref()
            .and_then(|a| a.approved_by)
            .and_then(|id| users_by_id.get(&id).cloned());

        let (_, pending_age_seconds, _) = pending_age_and_stalled(
            &part.status,
            part.registered_at,
            application.as_ref(),
            event_status,
            event.starts_at,
            applicant_active,
            now,
            settings.participation.pending_review_threshold_hours,
        );

        let has_checked_in = checked_in_part_ids.contains(&part.id);
        let actor_email_verified = actor.role == Role::Admin || staff_role.is_some();
        let (can_approve, approve_blocked_reason) = compute_review_hints_for_event(
            actor,
            actor_email_verified,
            staff_role,
            &applicant,
            &part,
            &event,
            now,
        );
        let (can_reject, reject_blocked_reason, can_revoke, revoke_blocked_reason) =
            compute_attendee_moderation_hints_for_event(
                actor,
                actor_email_verified,
                staff_role,
                applicant.id,
                &part,
                &event,
                has_checked_in,
                now,
            );
        let active_restriction = restrictions_by_pair
            .get(&(part.event_id, part.user_id))
            .cloned();

        rows.push(AdminApplicationRow {
            participation: part,
            application,
            answers,
            event,
            applicant,
            applicant_attendance,
            reviewer,
            approver,
            has_checked_in,
            pending_age_seconds,
            can_approve,
            can_reject,
            can_revoke,
            approve_blocked_reason,
            reject_blocked_reason,
            revoke_blocked_reason,
            active_restriction,
        });
    }
    Ok(rows)
}

/// Hydrate fields that are not already part of a successful review transaction.
pub async fn admin_review_row(
    ctx: &AppContext,
    actor: &Actor,
    outcome: AttendeeReviewOutcome,
) -> Result<AdminApplicationRow, AppError> {
    let AttendeeReviewOutcome {
        participation,
        application,
        event,
        applicant,
        reviewer,
        ..
    } = outcome;
    let answers = if let Some(app) = &application {
        crate::models::attendee_application_answers::Model::find_views_by_application_ids(
            &ctx.db,
            &[app.id],
        )
        .await?
        .remove(&app.id)
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    let applicant_attendance =
        event_check_ins::Model::batch_user_attendance_summaries(&ctx.db, &[applicant.id])
            .await?
            .remove(&applicant.id)
            .unwrap_or_default();

    // Every successful mutation ends in a non-pending status. The mutation already
    // checked review access, and an admin's own registration can only be revoked.
    let approve_blocked_reason = if actor.id == applicant.id {
        ApproveBlockReason::OwnApplication
    } else {
        ApproveBlockReason::NotPending
    };
    let staff_role = if actor.role == Role::Admin {
        None
    } else {
        Some(EventStaffRole::CoOrganizer)
    };
    let actor_email_verified = actor.role == Role::Admin || staff_role.is_some();
    let approver = match application.as_ref().and_then(|a| a.approved_by) {
        Some(id) if reviewer.as_ref().is_some_and(|r| r.id == id) => reviewer.clone(),
        Some(id) => users::Entity::find_by_id(id).one(&ctx.db).await?,
        None => None,
    };
    let has_checked_in =
        event_check_ins::Model::checked_in_participation_ids(&ctx.db, &[participation.id])
            .await?
            .contains(&participation.id);
    let active_restriction = load_active_restriction_rows(ctx, &[(event.id, applicant.id)])
        .await?
        .remove(&(event.id, applicant.id));
    let (can_reject, reject_blocked_reason, can_revoke, revoke_blocked_reason) =
        compute_attendee_moderation_hints_for_event(
            actor,
            actor_email_verified,
            staff_role,
            applicant.id,
            &participation,
            &event,
            has_checked_in,
            Utc::now(),
        );
    Ok(AdminApplicationRow {
        participation,
        application,
        answers,
        event,
        applicant,
        applicant_attendance,
        reviewer,
        approver,
        has_checked_in,
        pending_age_seconds: None,
        can_approve: false,
        can_reject,
        can_revoke,
        approve_blocked_reason: Some(approve_blocked_reason),
        reject_blocked_reason,
        revoke_blocked_reason,
        active_restriction,
    })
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
