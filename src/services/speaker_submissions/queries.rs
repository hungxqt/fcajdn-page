//! Owner and admin read queries for speaker submissions and active presentation files
//! (API-22, API-23, API-38, API-39).

use std::{collections::HashMap, str::FromStr};

use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    ColumnTrait, EntityTrait, JoinType, QueryFilter, QueryOrder, QuerySelect, RelationTrait,
};
use uuid::Uuid;

use crate::{
    authz::{policies, Actor, EventStaffRole},
    errors::AppError,
    extractors::listing::{invalid_sort, PageParams},
    models::{
        _entities::{
            event_participations::{self, Relation as ParticipationRelation},
            events, speaker_submission_files as file_entities,
            speaker_submissions::{self, Relation as SubmissionRelation},
            users,
        },
        event_participations::{ParticipationType, SpeakerParticipationStatus},
        events as events_model, speaker_profiles, speaker_submission_files,
        speaker_submissions as speaker_submissions_model,
    },
    services::{
        event_staff, fetch_page,
        participation::{self, TimeFilter},
    },
};

use super::parse_pid;

/// Fetch applicant's own proposal by PID (API-23).
pub async fn get_mine(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
    ),
    AppError,
> {
    let pid = parse_pid(submission_pid)?;
    let sub = speaker_submissions_model::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    if !policies::can_view_own_participation(actor.id, part.user_id) {
        return Err(AppError::NotFound);
    }

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    Ok((sub, part, event))
}

/// `sort` of `GET /me/speaker-submissions` (API-22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MySubmissionsSort {
    SubmittedAtAsc,
    #[default]
    SubmittedAtDesc,
    EventStartsAtAsc,
    EventStartsAtDesc,
}

impl MySubmissionsSort {
    /// `submitted_at`, `-submitted_at` (default), `event_starts_at`, or `-event_starts_at`.
    ///
    /// # Errors
    /// `validation_failed` on `sort` (`invalid_sort`) for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("-submitted_at") => Ok(Self::SubmittedAtDesc),
            Some("submitted_at") => Ok(Self::SubmittedAtAsc),
            Some("event_starts_at") => Ok(Self::EventStartsAtAsc),
            Some("-event_starts_at") => Ok(Self::EventStartsAtDesc),
            Some(_) => Err(invalid_sort()),
        }
    }
}

/// Query filter for author's proposal list (API-22).
#[derive(Debug, Default)]
pub struct MySubmissionsFilter {
    pub status: Option<SpeakerParticipationStatus>,
    pub time: TimeFilter,
    pub event_id: Option<Uuid>,
    pub sort: MySubmissionsSort,
}

impl MySubmissionsFilter {
    /// Parse and validate API-22 filters before executing SQL pagination.
    ///
    /// # Errors
    /// `validation_failed` on `status` (`invalid_status`), `time` (`invalid_time`),
    /// `event_id` (`invalid_event_id`), or `sort` (`invalid_sort`).
    pub fn parse(
        status: Option<&str>,
        time: Option<&str>,
        event_id: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let status = status
            .map(|raw| {
                SpeakerParticipationStatus::from_str(raw).map_err(|_| {
                    AppError::validation("status", "invalid_status", "The status value is invalid.")
                })
            })
            .transpose()?;
        let time = participation::parse_time_filter(time)?;
        let event_id = event_id
            .map(|raw| {
                Uuid::parse_str(raw).map_err(|_| {
                    AppError::validation(
                        "event_id",
                        "invalid_event_id",
                        "The event_id value is invalid.",
                    )
                })
            })
            .transpose()?;
        let sort = MySubmissionsSort::parse(sort)?;
        Ok(Self {
            status,
            time,
            event_id,
            sort,
        })
    }
}

/// List applicant's own proposals (API-22).
pub async fn list_mine(
    ctx: &AppContext,
    actor: &Actor,
    filter: MySubmissionsFilter,
    page: &PageParams,
) -> Result<
    PageResponse<(
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
    )>,
    AppError,
> {
    let mut select = speaker_submissions::Entity::find()
        .join(
            JoinType::InnerJoin,
            SubmissionRelation::EventParticipations.def(),
        )
        .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
        .filter(
            event_participations::Column::ParticipationType.eq(ParticipationType::Speaker.as_str()),
        )
        .filter(event_participations::Column::UserId.eq(actor.id));

    if let Some(status) = filter.status {
        select = select.filter(event_participations::Column::Status.eq(status.as_str()));
    }
    if let Some(event_pid) = filter.event_id {
        select = select.filter(events::Column::Pid.eq(event_pid));
    }
    let select = participation::apply_event_time_filter(select, filter.time);
    let select = match filter.sort {
        MySubmissionsSort::SubmittedAtAsc => select
            .order_by_asc(speaker_submissions::Column::SubmittedAt)
            .order_by_asc(speaker_submissions::Column::Id),
        MySubmissionsSort::SubmittedAtDesc => select
            .order_by_desc(speaker_submissions::Column::SubmittedAt)
            .order_by_desc(speaker_submissions::Column::Id),
        MySubmissionsSort::EventStartsAtAsc => select
            .order_by_asc(events::Column::StartsAt)
            .order_by_asc(speaker_submissions::Column::Id),
        MySubmissionsSort::EventStartsAtDesc => select
            .order_by_desc(events::Column::StartsAt)
            .order_by_desc(speaker_submissions::Column::Id),
    };

    let fetched = fetch_page(&ctx.db, select, page).await?;
    if fetched.page.is_empty() {
        return Ok(PageResponse {
            page: Vec::new(),
            meta: fetched.meta,
        });
    }

    let part_ids: Vec<i64> = fetched.page.iter().map(|s| s.participation_id).collect();
    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(part_ids))
        .all(&ctx.db)
        .await?;
    let event_ids: Vec<i64> = participations.iter().map(|p| p.event_id).collect();
    let events_map: HashMap<i64, events::Model> = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();
    let parts_map: HashMap<i64, event_participations::Model> =
        participations.into_iter().map(|p| (p.id, p)).collect();

    let mut rows = Vec::with_capacity(fetched.page.len());
    for sub in fetched.page {
        let part = parts_map
            .get(&sub.participation_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("submission without participation".into()))?;
        let event = events_map
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("participation without event".into()))?;
        rows.push((sub, part, event));
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// Admin filter for proposal list (API-38).
#[derive(Debug, Default)]
pub struct AdminSubmissionsFilter {
    pub event_id: Option<String>,
    pub status: Option<String>,
    pub sort: Option<String>,
    pub q: Option<String>,
}

/// Admin list proposals (API-38).
pub async fn admin_list(
    ctx: &AppContext,
    admin: &Actor,
    filter: AdminSubmissionsFilter,
    page: &PageParams,
) -> Result<
    PageResponse<(
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<speaker_profiles::Model>,
    )>,
    AppError,
> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;
    let filter_event_pid = filter.event_id.as_deref().map(parse_pid).transpose()?;
    let scope =
        event_staff::resolve_cross_event_list_scope(&ctx.db, admin, filter_event_pid).await?;

    let mut select = speaker_submissions::Entity::find().join(
        JoinType::InnerJoin,
        SubmissionRelation::EventParticipations.def(),
    );

    if let Some(q) = filter.q.as_deref() {
        let search_cond = speaker_submissions_model::Model::vn_search_condition(q)?;
        select = select
            .join(JoinType::InnerJoin, ParticipationRelation::Events.def())
            .join(JoinType::InnerJoin, ParticipationRelation::Users.def())
            .filter(search_cond);
    }

    if let Some((event, _)) = scope {
        select = select.filter(event_participations::Column::EventId.eq(event.id));
    } else if let Some(pid) = filter_event_pid {
        let event = events_model::Model::find_by_pid(&ctx.db, pid)
            .await?
            .ok_or(AppError::NotFound)?;
        select = select.filter(event_participations::Column::EventId.eq(event.id));
    }

    if let Some(status) = filter.status {
        select = select.filter(event_participations::Column::Status.eq(status));
    }

    let select = match filter.sort.as_deref() {
        None | Some("submitted_at") => select
            .order_by_asc(speaker_submissions::Column::SubmittedAt)
            .order_by_asc(speaker_submissions::Column::Id),
        Some("-submitted_at") => select
            .order_by_desc(speaker_submissions::Column::SubmittedAt)
            .order_by_desc(speaker_submissions::Column::Id),
        Some(_) => return Err(invalid_sort()),
    };

    let fetched = fetch_page(&ctx.db, select, page).await?;

    let part_ids: Vec<i64> = fetched.page.iter().map(|s| s.participation_id).collect();
    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(part_ids))
        .all(&ctx.db)
        .await?;
    let event_ids: Vec<i64> = participations.iter().map(|p| p.event_id).collect();
    let user_ids: Vec<i64> = participations.iter().map(|p| p.user_id).collect();

    let events_map: HashMap<i64, events::Model> = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();

    let users_map: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids.clone()))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let profiles_map: HashMap<i64, speaker_profiles::Model> = speaker_profiles::Entity::find()
        .filter(speaker_profiles::Column::UserId.is_in(user_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|p| (p.user_id, p))
        .collect();

    let parts_map: HashMap<i64, event_participations::Model> =
        participations.into_iter().map(|p| (p.id, p)).collect();

    let mut rows = Vec::with_capacity(fetched.page.len());
    for sub in fetched.page {
        let part = parts_map
            .get(&sub.participation_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("submission without participation".into()))?;
        let event = events_map
            .get(&part.event_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("participation without event".into()))?;
        let user = users_map
            .get(&part.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("participation without user".into()))?;
        let profile = profiles_map.get(&user.id).cloned();
        rows.push((sub, part, event, user, profile));
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// Admin get proposal detail (API-39).
pub async fn admin_get(
    ctx: &AppContext,
    admin: &Actor,
    submission_pid: &str,
) -> Result<
    (
        speaker_submissions::Model,
        event_participations::Model,
        events::Model,
        users::Model,
        Option<speaker_profiles::Model>,
        Option<users::Model>,
    ),
    AppError,
> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, admin).await?;

    let pid = parse_pid(submission_pid)?;

    let sub = speaker_submissions_model::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let _ = event_staff::require_event_access(
        &ctx.db,
        event.id,
        event.status_enum()?,
        admin,
        EventStaffRole::CoOrganizer,
    )
    .await?;

    let applicant = users::Entity::find_by_id(part.user_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let profile = speaker_profiles::Model::find_by_user_id(&ctx.db, applicant.id).await?;

    let reviewer = if let Some(r_id) = sub.reviewed_by {
        users::Entity::find_by_id(r_id).one(&ctx.db).await?
    } else {
        None
    };

    Ok((sub, part, event, applicant, profile, reviewer))
}

/// Load the current `active` presentation file for a submission, if any.
pub async fn load_active_file(
    ctx: &AppContext,
    submission_id: i64,
) -> Result<Option<file_entities::Model>, AppError> {
    Ok(speaker_submission_files::Model::find_active_for_submission(&ctx.db, submission_id).await?)
}

/// Batch load `active` presentation files keyed by `submission_id`.
pub async fn load_active_files_map(
    ctx: &AppContext,
    submission_ids: &[i64],
) -> Result<HashMap<i64, file_entities::Model>, AppError> {
    Ok(
        speaker_submission_files::Model::find_active_map_for_submissions(&ctx.db, submission_ids)
            .await?,
    )
}
