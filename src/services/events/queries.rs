//! Event read side (design 8.6.1, 8.6.2, `API-16`, `API-30`, `API-76`, `API-85`): no locks, no writes.

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::NullOrdering, ColumnTrait, ConnectionTrait, EntityTrait, JoinType, Order,
    QueryFilter, QueryOrder, QuerySelect, RelationTrait,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        attendee_applications::Model as AttendeeAppModel,
        event_capacity_audits::{CapacityAuditWithActor, Model as CapacityAuditModel},
        event_extra_slot_allocations::Model as ExtraSlotModel,
        event_participations::Model as ParticipationModel,
        events::{EventFilter, EventStatus, ListScope, Model},
        speaker_submission_files::Model as SubmissionFileModel,
        speaker_submissions as speaker_submissions_model, user_avatars,
    },
    services::{
        fetch_page,
        icalendar::{build_event_ics, EventIcsInput},
        waitlist,
    },
    settings::AppSettings,
    views::events::ViewerParticipationView,
};

use super::parse_pid;

pub const RECENT_CAPACITY_AUDITS_LIMIT: u64 = 10;

/// Full two-ledger capacity breakdown for `AdminEventCapacityView` (`API-84`, `API-85`, `API-86`).
#[derive(Debug, Clone)]
pub struct EventCapacityBreakdown {
    pub event: Model,
    pub is_expired: bool,
    pub effective_venue_limit: i32,
    pub eligible_general_pending_count: i64,
    pub open_general_review_slots: i64,
    pub over_staged_general_pending_count: i64,
    pub targeted_pending_count: i64,
    pub active_allocated_extra_count: i32,
    pub consumed_extra_count: i64,
    pub expired_extra_count: i64,
    pub released_extra_count: i64,
    pub active_extra_capacity: i32,
    pub effective_capacity: i32,
    pub eligible_waitlist_count: i64,
    pub stalled_pending_count: i64,
    pub oldest_pending_age_seconds: Option<i64>,
    pub pending_review_threshold_hours: i64,
    pub auto_promoted_count: i32,
    pub recent_audits: Vec<CapacityAuditWithActor>,
}

/// Assemble [`EventCapacityBreakdown`] for any existing event (`draft`, `published`, `completed`,
/// `cancelled`; design `FR-FAIR-03`, `FR-XSLOT-08`, `8.24.2`).
///
/// # Errors
/// A database error.
pub async fn build_capacity_breakdown<C: ConnectionTrait>(
    db: &C,
    settings: &AppSettings,
    event: &Model,
    auto_promoted_count: i32,
) -> Result<EventCapacityBreakdown, AppError> {
    let event_status = event.status_enum()?;
    let now = Utc::now();
    let is_expired = event.is_expired_at(now);
    let effective_venue_limit = settings
        .waitlist
        .effective_venue_limit(event.venue_capacity_limit);
    let eligible_general_pending_count =
        ParticipationModel::eligible_general_pending_count_for_event(db, event.id).await?;
    let open_general_review_slots =
        event.open_general_review_slots_at(now, eligible_general_pending_count);
    let over_staged_general_pending_count =
        event.over_staged_general_pending_count(eligible_general_pending_count);
    let targeted_pending_count =
        ParticipationModel::targeted_pending_count_for_event(db, event.id).await?;
    let slot_counts = ExtraSlotModel::status_counts_for_event(db, event.id).await?;
    let active_allocated_extra_count = event.active_allocated_extra_count_at(now);
    let expired_extra_count = slot_counts.effective_expired_count(
        event_status,
        event.starts_at,
        now,
        event.allocated_extra_count,
    );
    let active_extra_capacity = event.active_extra_capacity_at(now);
    let effective_capacity = event.effective_capacity_at(now);
    let eligible_waitlist_count = if event.is_live_published(now) {
        waitlist::eligible_waitlist_count(db, event.id).await?
    } else {
        0
    };
    let stalled_map = AttendeeAppModel::stalled_pending_stats_by_event_ids(
        db,
        &[event.id],
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
    let stalled = stalled_map.get(&event.id).copied().unwrap_or_default();
    let recent_audits = CapacityAuditModel::find_recent_with_actors_for_event(
        db,
        event.id,
        RECENT_CAPACITY_AUDITS_LIMIT,
    )
    .await?;

    Ok(EventCapacityBreakdown {
        event: event.clone(),
        is_expired,
        effective_venue_limit,
        eligible_general_pending_count,
        open_general_review_slots,
        over_staged_general_pending_count,
        targeted_pending_count,
        active_allocated_extra_count,
        consumed_extra_count: slot_counts.consumed,
        expired_extra_count,
        released_extra_count: slot_counts.released,
        active_extra_capacity,
        effective_capacity,
        eligible_waitlist_count,
        stalled_pending_count: stalled.stalled_pending_count,
        oldest_pending_age_seconds: stalled.oldest_pending_age_seconds,
        pending_review_threshold_hours: settings.waitlist.pending_review_threshold_hours,
        auto_promoted_count,
        recent_audits,
    })
}

/// Read full two-ledger capacity breakdown (`GET /api/v1/admin/events/{event_id}/capacity`,
/// `API-85`, design `FR-XSLOT-08`, `8.24.2`). Returns `200 OK` on ALL existing events (`draft`,
/// `published`, `completed`, `cancelled`; `404` only if event does not exist).
///
/// # Errors
/// `forbidden`, `not_found`, database errors.
pub async fn get_capacity_breakdown(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<EventCapacityBreakdown, AppError> {
    if !actor.is_admin() {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let pid = parse_pid(event_pid)?;
    let event = Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    build_capacity_breakdown(&ctx.db, &settings, &event, 0).await
}

/// An event with what `EventView` needs besides the row.
#[derive(Debug)]
pub struct EventWithContext {
    pub event: Model,
    pub viewer_is_admin: bool,
    pub viewer_participation: Option<ViewerParticipationView>,
    pub is_guest: bool,
    pub pending_application_count: Option<i64>,
    /// `registration_window.waitlist_available` (v1.7, D9).
    pub waitlist_available: bool,
    /// `viewer.can_join_waitlist` (v1.7, D9): `waitlist_available`, no active participation and an
    /// `active` viewer.
    pub can_join_waitlist: bool,
    /// Wave 4 (`Finding 23`): caller's active scoped staff role when eligible non-Admin.
    pub viewer_staff_role: Option<crate::authz::EventStaffRole>,
}

/// Admin event list item including derived pending attendee application count (API-30, FR-EVT-11)
/// and the v1.7 + v1.10 waiting-list & two-ledger figures.
#[derive(Debug, Clone)]
pub struct AdminEventRow {
    pub event: Model,
    pub pending_application_count: i64,
    pub waitlisted_count: i64,
    pub waitlist_available: bool,
    pub eligible_general_pending_count: i64,
    pub stalled_pending_count: i64,
    pub stale_pending_count: i64,
}

/// Admin-only aggregate counts for a single event (`AdminEventView`, `8.24.2`).
#[derive(Debug, Clone, Copy, Default)]
pub struct AdminEventCounts {
    pub pending_application_count: i64,
    pub waitlisted_count: i64,
    pub waitlist_available: bool,
    pub eligible_general_pending_count: i64,
    pub stalled_pending_count: i64,
    pub stale_pending_count: i64,
}

/// Load [`AdminEventCounts`] for a single event (used by `API-31`, `API-32`, `API-34`, `API-35`).
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn compute_admin_event_counts(
    ctx: &AppContext,
    event: &Model,
) -> Result<AdminEventCounts, AppError> {
    let settings = AppSettings::get(ctx)?;
    let pending_application_count =
        ParticipationModel::pending_application_count_for_event(&ctx.db, event.id).await?;
    let waitlisted_count = waitlist::waitlisted_counts_for_events(&ctx.db, &[event.id])
        .await?
        .get(&event.id)
        .copied()
        .unwrap_or(0);
    let waitlist_available = waitlist::waitlist_available(&ctx.db, event).await?;
    let eligible_general_pending_count =
        ParticipationModel::eligible_general_pending_count_for_event(&ctx.db, event.id).await?;
    let stalled_map = AttendeeAppModel::stalled_pending_stats_by_event_ids(
        &ctx.db,
        &[event.id],
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
    let stalled_pending_count = stalled_map
        .get(&event.id)
        .map_or(0, |s| s.stalled_pending_count);
    let stale_pending_count = ParticipationModel::stale_pending_count_for_event(
        &ctx.db,
        event.id,
        settings.registration.default_stale_pending_hours,
    )
    .await?;
    Ok(AdminEventCounts {
        pending_application_count,
        waitlisted_count,
        waitlist_available,
        eligible_general_pending_count,
        stalled_pending_count,
        stale_pending_count,
    })
}

pub async fn load_admin_event_counts(
    ctx: &AppContext,
    actor: &Actor,
    event: &Model,
) -> Result<AdminEventCounts, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    compute_admin_event_counts(ctx, event).await
}

/// `GET /events` (#24). Drafts never appear.
///
/// # Errors
/// `validation_failed` when the filter asks for drafts or violates scope/range rules, database
/// errors.
pub async fn list_public(
    ctx: &AppContext,
    filter: EventFilter,
    page: &PageParams,
) -> Result<PageResponse<Model>, AppError> {
    Model::find_list_page(&ctx.db, ListScope::Public, filter, page).await
}

/// `GET /admin/events` (#42): every event.
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn list_admin(
    ctx: &AppContext,
    actor: &Actor,
    filter: EventFilter,
    page: &PageParams,
) -> Result<PageResponse<Model>, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    Model::find_list_page(&ctx.db, ListScope::Own, filter, page).await
}

/// `GET /admin/events` (API-30 v1.4 + v1.10): every event with derived pending, waitlist, and
/// stalled figures.
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn list_admin_with_pending_counts(
    ctx: &AppContext,
    actor: &Actor,
    filter: EventFilter,
    page: &PageParams,
) -> Result<PageResponse<AdminEventRow>, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let fetched = Model::find_list_page(&ctx.db, ListScope::Own, filter, page).await?;
    let event_ids: Vec<i64> = fetched.page.iter().map(|e| e.id).collect();
    let counts =
        ParticipationModel::pending_application_counts_by_event_ids(&ctx.db, &event_ids).await?;
    let eligible_general =
        ParticipationModel::eligible_general_pending_counts_by_event_ids(&ctx.db, &event_ids)
            .await?;
    let stalled = AttendeeAppModel::stalled_pending_stats_by_event_ids(
        &ctx.db,
        &event_ids,
        settings.waitlist.pending_review_threshold_hours,
    )
    .await?;
    let stale = ParticipationModel::stale_pending_counts_by_event_ids(
        &ctx.db,
        &event_ids,
        settings.registration.default_stale_pending_hours,
    )
    .await?;
    let waitlisted = waitlist::waitlisted_counts_for_events(&ctx.db, &event_ids).await?;
    let event_refs: Vec<&Model> = fetched.page.iter().collect();
    let available = waitlist::waitlist_available_for_events(&ctx.db, &event_refs).await?;
    let rows = fetched
        .page
        .into_iter()
        .map(|event| {
            let pending_application_count = counts.get(&event.id).copied().unwrap_or(0);
            AdminEventRow {
                pending_application_count,
                waitlisted_count: waitlisted.get(&event.id).copied().unwrap_or(0),
                waitlist_available: available.get(&event.id).copied().unwrap_or(false),
                eligible_general_pending_count: eligible_general
                    .get(&event.id)
                    .copied()
                    .unwrap_or(0),
                stalled_pending_count: stalled
                    .get(&event.id)
                    .map_or(0, |s| s.stalled_pending_count),
                stale_pending_count: stale.get(&event.id).copied().unwrap_or(0),
                event,
            }
        })
        .collect();
    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}

/// Derive `pending_application_count` for one event (admin-only helper for R3 admin handlers).
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn pending_application_count_for_admin(
    ctx: &AppContext,
    actor: &Actor,
    event_id: i64,
) -> Result<i64, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    Ok(ParticipationModel::pending_application_count_for_event(&ctx.db, event_id).await?)
}

/// Admin-only waiting-list figures of one event for `AdminEventView`: `(waitlisted_count,
/// waitlist_available)`.
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn waitlist_figures_for_admin(
    ctx: &AppContext,
    actor: &Actor,
    event: &Model,
) -> Result<(i64, bool), AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let waitlisted = waitlist::waitlisted_counts_for_events(&ctx.db, &[event.id])
        .await?
        .get(&event.id)
        .copied()
        .unwrap_or(0);
    let available = waitlist::waitlist_available(&ctx.db, event).await?;
    Ok((waitlisted, available))
}

/// `GET /events/{id}` (#25). A draft the viewer cannot manage is `404`.
///
/// # Errors
/// `not_found`, database errors.
pub async fn get_for_viewer(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    pid: &str,
) -> Result<EventWithContext, AppError> {
    let pid = parse_pid(pid)?;
    let event = Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let is_guest = viewer.is_none();
    let viewer_is_admin = viewer.is_some_and(|a| policies::can_manage_events(a.role, a.status));

    if !policies::can_view_event(event.status_enum()?, viewer_is_admin) {
        return Err(AppError::NotFound);
    }

    let viewer_participation = if let Some(actor) = viewer {
        use crate::models::_entities::{event_participations, speaker_submissions};
        let p_opt = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event.id))
            .filter(event_participations::Column::UserId.eq(actor.id))
            .filter(
                event_participations::Column::Status
                    .is_in(crate::models::event_participations::ACTIVE_STATUSES),
            )
            .one(&ctx.db)
            .await?;

        if let Some(p) = p_opt {
            let effective_status =
                crate::models::event_participations::effective_status_for_participation_at(
                    &p.participation_type,
                    &p.status,
                    event.status_enum()?,
                    event.starts_at,
                    Utc::now(),
                )
                .to_string();
            if p.participation_type == "attendee" {
                let waitlist_position = if actor.status == AccountStatus::Active {
                    waitlist::waitlist_position_for_event(&ctx.db, &p, &event).await?
                } else {
                    None
                };
                let checked_in = crate::models::event_check_ins::Model::exists_for_event_user(
                    &ctx.db, event.id, actor.id,
                )
                .await?;
                Some(ViewerParticipationView {
                    kind: "attendee".to_string(),
                    status: p.status,
                    effective_status,
                    participation_id: p.pid,
                    checked_in,
                    registration_id: Some(p.pid),
                    submission_id: None,
                    waitlist_position,
                })
            } else if p.participation_type == "speaker" {
                let sub = speaker_submissions::Entity::find()
                    .filter(speaker_submissions::Column::ParticipationId.eq(p.id))
                    .one(&ctx.db)
                    .await?;
                let checked_in = crate::models::event_check_ins::Model::exists_for_event_user(
                    &ctx.db, event.id, actor.id,
                )
                .await?;
                Some(ViewerParticipationView {
                    kind: "speaker".to_string(),
                    status: p.status,
                    effective_status,
                    participation_id: p.pid,
                    checked_in,
                    registration_id: None,
                    submission_id: sub.map(|s| s.pid),
                    waitlist_position: None,
                })
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let pending_application_count = if viewer_is_admin {
        Some(ParticipationModel::pending_application_count_for_event(&ctx.db, event.id).await?)
    } else {
        None
    };

    let waitlist_available = waitlist::waitlist_available(&ctx.db, &event).await?;
    let can_join_waitlist = waitlist_available
        && viewer_participation.is_none()
        && viewer.is_some_and(|a| policies::can_join_waitlist(a.status));

    let viewer_staff_role = if !viewer_is_admin && event.status_enum()? != EventStatus::Draft {
        if let Some(actor) = viewer {
            if actor.status == AccountStatus::Active {
                crate::models::event_staff_assignments::Model::verify_active_eligible_role(
                    &ctx.db,
                    event.id,
                    actor.id,
                    crate::authz::EventStaffRole::CheckInStaff,
                )
                .await?
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    Ok(EventWithContext {
        event,
        viewer_is_admin,
        viewer_participation,
        is_guest,
        pending_application_count,
        waitlist_available,
        can_join_waitlist,
        viewer_staff_role,
    })
}

#[derive(Debug)]
pub struct PublicProgramSharedSlide {
    pub original_filename: String,
    pub file_kind: String,
    pub size_bytes: i64,
    pub can_download: bool,
}

#[derive(Debug)]
pub struct PublicProgramRow {
    pub submission_pid: Uuid,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub session_starts_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
    pub session_ends_at: Option<sea_orm::prelude::DateTimeWithTimeZone>,
    pub session_room: Option<String>,
    pub display_order: i32,
    pub speaker_pid: Uuid,
    pub speaker_name: String,
    pub speaker_headline: Option<String>,
    pub speaker_bio: Option<String>,
    pub speaker_avatar_url: Option<String>,
    pub speaker_github_url: Option<String>,
    pub speaker_linkedin_url: Option<String>,
    pub speaker_website_url: Option<String>,
    pub speaker_has_portfolio: bool,
    pub shared_slide: Option<PublicProgramSharedSlide>,
    pub recording_url: Option<String>,
    pub repo_url: Option<String>,
}

/// Public event program query (API-16).
/// Returns approved speaker submissions for published, completed, or cancelled events in
/// deterministic agenda order (`session_starts_at ASC NULLS LAST, display_order ASC,
/// reviewed_at ASC NULLS LAST, id ASC`).
/// Strips all private fields (`notes_to_admin`, `review_note`, `object_key`, presigned URLs, emails).
pub async fn public_program(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: &str,
    page: &PageParams,
) -> Result<(Model, PageResponse<PublicProgramRow>), AppError> {
    let pid = parse_pid(event_pid)?;
    let event = Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    use crate::models::_entities::{event_participations, speaker_submissions, users};
    let select = speaker_submissions::Entity::find()
        .inner_join(event_participations::Entity)
        .join(
            JoinType::InnerJoin,
            event_participations::Relation::Users.def(),
        )
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::ParticipationType.eq("speaker"))
        .filter(event_participations::Column::Status.eq("approved"))
        .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
        .order_by_with_nulls(
            speaker_submissions::Column::SessionStartsAt,
            Order::Asc,
            NullOrdering::Last,
        )
        .order_by_asc(speaker_submissions::Column::DisplayOrder)
        .order_by_with_nulls(
            speaker_submissions::Column::ReviewedAt,
            Order::Asc,
            NullOrdering::Last,
        )
        .order_by_asc(speaker_submissions::Column::Id);

    let fetched = fetch_page(&ctx.db, select, page).await?;

    let sub_ids: Vec<i64> = fetched.page.iter().map(|s| s.id).collect();
    let active_files =
        SubmissionFileModel::find_active_map_for_submissions(&ctx.db, &sub_ids).await?;

    let viewer_part = if let Some(actor) = viewer {
        event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event.id))
            .filter(event_participations::Column::UserId.eq(actor.id))
            .filter(
                event_participations::Column::Status
                    .is_in(crate::models::event_participations::ACTIVE_STATUSES),
            )
            .one(&ctx.db)
            .await?
    } else {
        None
    };
    let viewer_part_pair = viewer_part
        .as_ref()
        .map(|p| (p.participation_type.as_str(), p.status.as_str()));

    let part_ids: Vec<i64> = fetched.page.iter().map(|s| s.participation_id).collect();
    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(part_ids))
        .all(&ctx.db)
        .await?;
    let user_ids: Vec<i64> = participations.iter().map(|p| p.user_id).collect();
    let users_map: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids.clone()))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let avatars_map = user_avatars::Model::find_active_map_for_users(&ctx.db, &user_ids).await?;
    let portfolio_user_ids = if event_status == EventStatus::Cancelled {
        speaker_submissions_model::Model::find_ids_with_approved_public_talks(&ctx.db, &user_ids)
            .await?
    } else {
        std::collections::HashSet::new()
    };
    let part_map: HashMap<i64, &event_participations::Model> =
        participations.iter().map(|p| (p.id, p)).collect();

    let now = Utc::now();
    let event_starts_utc = event.starts_at.to_utc();

    let rows = fetched
        .page
        .into_iter()
        .filter_map(|sub| {
            let part = part_map.get(&sub.participation_id)?;
            let user = users_map.get(&part.user_id)?;
            let user_status = user.account_status().ok()?;
            if !policies::is_public_program_entry(event_status, &part.status, user_status) {
                return None;
            }
            let active_file = active_files.get(&sub.id);
            let shared_slide = if policies::is_slide_shared_on_program(
                event_status,
                now,
                event_starts_utc,
                "approved",
                sub.speaker_share_slides,
                sub.admin_share_slides_approved,
                active_file.map(|f| f.status.as_str()),
            ) {
                active_file.map(|file| {
                    let can_download = viewer.is_some_and(|actor| {
                        policies::can_download_shared_program_slide(
                            actor,
                            event_status,
                            now,
                            event_starts_utc,
                            viewer_part_pair,
                            "approved",
                            sub.speaker_share_slides,
                            sub.admin_share_slides_approved,
                            Some(file.status.as_str()),
                        )
                    });
                    PublicProgramSharedSlide {
                        original_filename: file.original_filename.clone(),
                        file_kind: file.file_kind.clone(),
                        size_bytes: file.size_bytes.unwrap_or(file.declared_size_bytes),
                        can_download,
                    }
                })
            } else {
                None
            };

            let speaker_bio = sub
                .speaker_bio
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .or_else(|| {
                    user.default_speaker_bio
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string)
                });
            let speaker_headline = user
                .headline
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string);
            let speaker_avatar_url = avatars_map
                .get(&user.id)
                .map(|av| format!("/api/v1/speakers/{}/avatar/{}", user.pid, av.pid));
            let speaker_has_portfolio =
                event_status != EventStatus::Cancelled || portfolio_user_ids.contains(&user.id);

            let include_resources =
                matches!(event_status, EventStatus::Published | EventStatus::Completed);
            let recording_url = if include_resources {
                sub.recording_url
            } else {
                None
            };
            let repo_url = if include_resources {
                sub.repo_url
            } else {
                None
            };

            Some(PublicProgramRow {
                submission_pid: sub.pid,
                topic_title: sub.topic_title,
                topic_description: sub.topic_description,
                tags: sub.tags,
                estimated_duration_minutes: sub.estimated_duration_minutes,
                session_starts_at: sub.session_starts_at,
                session_ends_at: sub.session_ends_at,
                session_room: sub.session_room,
                display_order: sub.display_order,
                speaker_pid: user.pid,
                speaker_name: user.name.clone(),
                speaker_headline,
                speaker_bio,
                speaker_avatar_url,
                speaker_github_url: user.github_url.clone(),
                speaker_linkedin_url: user.linkedin_url.clone(),
                speaker_website_url: user.website_url.clone(),
                speaker_has_portfolio,
                shared_slide,
                recording_url,
                repo_url,
            })
        })
        .collect();

    Ok((
        event,
        PageResponse {
            meta: fetched.meta,
            page: rows,
        },
    ))
}

/// Export an RFC 5545 `.ics` document for a non-draft event (`API-76`), gating `online_url` via
/// `policies::can_view_online_url` on the optional authenticated viewer.
pub async fn export_calendar_ics(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: &str,
) -> Result<(Uuid, String), AppError> {
    let pid = parse_pid(event_pid)?;
    let event = Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let status = event.status_enum()?;
    if status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let include_online_url = if let Some(actor) = viewer {
        if actor.status != AccountStatus::Active {
            false
        } else {
            let is_admin = policies::can_manage_events(actor.role, actor.status);
            let viewer_part = if is_admin {
                None
            } else {
                use crate::models::_entities::event_participations;
                event_participations::Entity::find()
                    .filter(event_participations::Column::EventId.eq(event.id))
                    .filter(event_participations::Column::UserId.eq(actor.id))
                    .filter(
                        event_participations::Column::Status
                            .is_in(crate::models::event_participations::ACTIVE_STATUSES),
                    )
                    .one(&ctx.db)
                    .await?
            };
            policies::can_view_online_url(
                is_admin,
                viewer_part
                    .as_ref()
                    .map(|p| (p.participation_type.as_str(), p.status.as_str())),
            )
        }
    } else {
        false
    };

    let settings = AppSettings::get(ctx)?;
    let ics = build_event_ics(&EventIcsInput {
        event: &event,
        frontend_url: &settings.frontend_url,
        mail_domain: &settings.mail.domain,
        now: Utc::now(),
        include_online_url,
    })?;
    Ok((event.pid, ics))
}
