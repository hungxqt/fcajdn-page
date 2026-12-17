//! Event read side (design 8.6.1, 8.6.2, `API-16`, `API-30`, `API-76`, `API-85`): no locks, no writes.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::NullOrdering, ColumnTrait, ConnectionTrait, EntityTrait, JoinType, Order,
    QueryFilter, QueryOrder, QuerySelect, RelationTrait,
};
use uuid::Uuid;

use crate::models::profile_links::ProfilePlatform;
use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        event_participations::Model as ParticipationModel,
        events::{EventFilter, EventStatus, ListScope, Model},
        speaker_submission_files::Model as SubmissionFileModel,
        speaker_submissions as speaker_submissions_model, user_avatars,
        user_calendar_feeds::validate_reminder_minutes,
    },
    services::{
        fetch_page,
        icalendar::{
            build_event_ics_with_options, build_session_ics, EventIcsInput, SessionIcsInput,
        },
    },
    settings::AppSettings,
    views::events::{ViewerParticipationView, ViewerParticipations},
};

use super::parse_pid;

/// An event with what `EventView` needs besides the row.
#[derive(Debug)]
pub struct EventWithContext {
    pub event: Model,
    pub viewer_is_admin: bool,
    pub viewer_participations: ViewerParticipations,
    pub is_guest: bool,
    pub pending_application_count: Option<i64>,
    /// Wave 4 (`Finding 23`): caller's active scoped staff role when eligible non-Admin.
    pub viewer_staff_role: Option<crate::authz::EventStaffRole>,
}

/// Admin event list item including the derived pending attendee application count (API-30).
#[derive(Debug, Clone)]
pub struct AdminEventRow {
    pub event: Model,
    pub pending_application_count: i64,
    pub stale_pending_count: i64,
}

/// Admin-only aggregate counts for a single event (`AdminEventView`, `8.24.2`).
#[derive(Debug, Clone, Copy, Default)]
pub struct AdminEventCounts {
    pub pending_application_count: i64,
    pub stale_pending_count: i64,
    pub rsvp_reconfirmation_sent_at: Option<chrono::DateTime<Utc>>,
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
    let stale_pending_count = ParticipationModel::stale_pending_count_for_event(
        &ctx.db,
        event.id,
        settings.registration.default_stale_pending_hours,
    )
    .await?;
    let rsvp_reconfirmation_sent_at =
        crate::models::outbox_events::find_rsvp_reconfirmation_sent_at(
            &ctx.db,
            event.id,
            event.schedule_revision,
        )
        .await?
        .map(|dt| dt.to_utc());
    Ok(AdminEventCounts {
        pending_application_count,
        stale_pending_count,
        rsvp_reconfirmation_sent_at,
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

/// `GET /admin/events` (API-30): every event with its derived pending application count.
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
    let stale = ParticipationModel::stale_pending_counts_by_event_ids(
        &ctx.db,
        &event_ids,
        settings.registration.default_stale_pending_hours,
    )
    .await?;
    let rows = fetched
        .page
        .into_iter()
        .map(|event| {
            let pending_application_count = counts.get(&event.id).copied().unwrap_or(0);
            AdminEventRow {
                pending_application_count,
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

/// The viewer's attendee side (applicant-visible status, so a rejection that has not been e-mailed
/// is reported as `pending`, `INV-08`) and speaker side for one event (`INV-03`).
async fn viewer_participations_of<C: ConnectionTrait>(
    db: &C,
    event: &Model,
    user_id: i64,
) -> Result<ViewerParticipations, AppError> {
    use crate::models::_entities::speaker_submissions;
    let event_status = event.status_enum()?;
    let now = Utc::now();
    let attendee_row = ParticipationModel::find_viewer_attendee(db, event.id, user_id).await?;
    let speaker_row = ParticipationModel::find_active_speaker(db, event.id, user_id).await?;
    let co_speaker_row = ParticipationModel::find_active_co_speaker(db, event.id, user_id).await?;
    let checked_in = if attendee_row.is_some() || speaker_row.is_some() || co_speaker_row.is_some()
    {
        crate::models::event_check_ins::Model::exists_for_event_user(db, event.id, user_id).await?
    } else {
        false
    };
    let attendee = attendee_row.map(|(p, visible)| {
        let can_reconfirm = visible
            == crate::models::event_participations::RegistrationStatus::Registered
            && event_status == EventStatus::Published
            && now < event.starts_at.to_utc()
            && (p.reconfirmation_status == "pending"
                || p.reconfirmation_status == "confirmed"
                || crate::services::rsvp_reconfirmation::is_reconfirmation_window_open_at(
                    event, now,
                ));
        let reconfirmation_open_at = event.rsvp_reconfirmation_enabled.then(|| {
            crate::views::common::rfc3339(
                crate::services::rsvp_reconfirmation::reconfirmation_open_at_utc(event)
                    .fixed_offset(),
            )
        });
        let reconfirmation_auto_release_deadline_at =
            crate::services::rsvp_reconfirmation::auto_release_deadline_at_utc(event)
                .map(|dt| crate::views::common::rfc3339(dt.fixed_offset()));
        ViewerParticipationView {
            kind: "attendee".to_string(),
            status: visible.as_str().to_string(),
            effective_status:
                crate::models::event_participations::effective_status_for_participation_at(
                    "attendee",
                    visible.as_str(),
                    event_status,
                    event.starts_at,
                    now,
                )
                .to_string(),
            participation_id: p.pid,
            checked_in,
            registration_id: Some(p.pid),
            submission_id: None,
            reconfirmation_status: Some(p.reconfirmation_status),
            reconfirmation_requested_at: p
                .reconfirmation_requested_at
                .map(crate::views::common::rfc3339),
            reconfirmation_responded_at: p
                .reconfirmation_responded_at
                .map(crate::views::common::rfc3339),
            reconfirmation_open_at,
            reconfirmation_auto_release_deadline_at,
            can_reconfirm,
        }
    });
    let speaker = match speaker_row {
        Some(p) => {
            let sub = speaker_submissions::Entity::find()
                .filter(speaker_submissions::Column::ParticipationId.eq(p.id))
                .one(db)
                .await?;
            Some(ViewerParticipationView {
                kind: "speaker".to_string(),
                effective_status:
                    crate::models::event_participations::effective_status_for_participation_at(
                        "speaker",
                        &p.status,
                        event_status,
                        event.starts_at,
                        now,
                    )
                    .to_string(),
                status: p.status,
                participation_id: p.pid,
                checked_in,
                registration_id: None,
                submission_id: sub.map(|s| s.pid),
                reconfirmation_status: None,
                reconfirmation_requested_at: None,
                reconfirmation_responded_at: None,
                reconfirmation_open_at: None,
                reconfirmation_auto_release_deadline_at: None,
                can_reconfirm: false,
            })
        }
        None => None,
    };
    let co_speaker = match co_speaker_row {
        Some(p) => {
            let co_submission_id = crate::models::speaker_submission_co_speakers::Model::find_approved_submission_pid_for_co_speaker(
                db,
                event.id,
                user_id,
            )
            .await?;
            Some(ViewerParticipationView {
                kind: "co_speaker".to_string(),
                effective_status:
                    crate::models::event_participations::effective_status_for_participation_at(
                        "speaker",
                        &p.status,
                        event_status,
                        event.starts_at,
                        now,
                    )
                    .to_string(),
                status: p.status,
                participation_id: p.pid,
                checked_in,
                registration_id: None,
                submission_id: co_submission_id,
                reconfirmation_status: None,
                reconfirmation_requested_at: None,
                reconfirmation_responded_at: None,
                reconfirmation_open_at: None,
                reconfirmation_auto_release_deadline_at: None,
                can_reconfirm: false,
            })
        }
        None => None,
    };
    let restriction =
        crate::models::event_participation_restrictions::Model::find_active_for_event_user(
            db, event.id, user_id,
        )
        .await?
        .map(|r| crate::views::events::ViewerRestrictionView {
            source_type: r.source_participation_type,
            reason: Some(r.reason),
            created_at: crate::views::common::rfc3339(r.created_at),
        });
    Ok(ViewerParticipations {
        attendee,
        speaker,
        co_speaker,
        restriction,
    })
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

    let viewer_participations = if let Some(actor) = viewer {
        viewer_participations_of(&ctx.db, &event, actor.id).await?
    } else {
        ViewerParticipations::default()
    };

    let pending_application_count = if viewer_is_admin {
        Some(ParticipationModel::pending_application_count_for_event(&ctx.db, event.id).await?)
    } else {
        None
    };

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
        viewer_participations,
        is_guest,
        pending_application_count,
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
pub struct PublicProgramCoSpeakerRow {
    pub pid: Uuid,
    pub name: String,
    pub headline: Option<String>,
    pub bio: Option<String>,
    pub avatar_url: Option<String>,
    pub github_url: Option<String>,
    pub linkedin_url: Option<String>,
    pub website_url: Option<String>,
    pub has_portfolio: bool,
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
    pub co_speakers: Vec<PublicProgramCoSpeakerRow>,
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
        event_participations::Model::find_viewer_admission_pair(&ctx.db, event.id, actor.id).await?
    } else {
        None
    };
    let viewer_part_pair = viewer_part
        .as_ref()
        .map(|(kind, status)| (kind.as_str(), status.as_str()));

    let part_ids: Vec<i64> = fetched.page.iter().map(|s| s.participation_id).collect();
    let participations = event_participations::Entity::find()
        .filter(event_participations::Column::Id.is_in(part_ids))
        .all(&ctx.db)
        .await?;
    let co_speakers_map =
        crate::models::speaker_submission_co_speakers::Model::find_public_program_entries(
            &ctx.db, &sub_ids,
        )
        .await?;
    let mut user_ids: Vec<i64> = participations.iter().map(|p| p.user_id).collect();
    for entries in co_speakers_map.values() {
        for cs in entries {
            user_ids.push(cs.user_id);
        }
    }
    user_ids.sort_unstable();
    user_ids.dedup();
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
            let co_speakers = co_speakers_map
                .get(&sub.id)
                .map(|entries| {
                    entries
                        .iter()
                        .map(|cs| {
                            let bio = cs
                                .co_speaker_bio
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string)
                                .or_else(|| {
                                    cs.default_speaker_bio
                                        .as_deref()
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map(ToString::to_string)
                                });
                            let headline = cs
                                .user_headline
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string);
                            let avatar_url = avatars_map.get(&cs.user_id).map(|av| {
                                format!("/api/v1/speakers/{}/avatar/{}", cs.user_pid, av.pid)
                            });
                            let has_portfolio = event_status != EventStatus::Cancelled
                                || portfolio_user_ids.contains(&cs.user_id);
                            PublicProgramCoSpeakerRow {
                                pid: cs.user_pid,
                                name: cs.user_name.clone(),
                                headline,
                                bio,
                                avatar_url,
                                github_url: cs.github_url.clone(),
                                linkedin_url: cs.linkedin_url.clone(),
                                website_url: cs.website_url.clone(),
                                has_portfolio,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();

            let include_resources = matches!(
                event_status,
                EventStatus::Published | EventStatus::Completed
            );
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
                speaker_linkedin_url: ProfilePlatform::LinkedIn.href(user.linkedin_url.as_deref()),
                speaker_website_url: user.website_url.clone(),
                speaker_has_portfolio,
                co_speakers,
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
async fn resolve_viewer_online_url_access(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event: &Model,
) -> Result<bool, AppError> {
    let Some(actor) = viewer else {
        return Ok(false);
    };
    if actor.status != AccountStatus::Active {
        return Ok(false);
    }
    let is_admin = policies::can_manage_events(actor.role, actor.status);
    let viewer_part = if is_admin {
        None
    } else {
        ParticipationModel::find_viewer_admission_pair(&ctx.db, event.id, actor.id).await?
    };
    Ok(policies::can_view_online_url(
        is_admin,
        viewer_part
            .as_ref()
            .map(|(kind, status)| (kind.as_str(), status.as_str())),
    ))
}

/// Export a non-draft event as an RFC 5545 iCalendar document (`API-76`, `P4-F07`).
///
/// Online meeting URL visibility strictly follows `policies::can_view_online_url` on the optional
/// authenticated viewer.
pub async fn export_calendar_ics_with_options(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: &str,
    alarm: Option<i16>,
) -> Result<(Uuid, DateTime<Utc>, String), AppError> {
    validate_reminder_minutes(alarm)?;
    let pid = parse_pid(event_pid)?;
    let event = Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let status = event.status_enum()?;
    if status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let include_online_url = resolve_viewer_online_url_access(ctx, viewer, &event).await?;
    let settings = AppSettings::get(ctx)?;
    let ics = build_event_ics_with_options(
        &EventIcsInput {
            event: &event,
            frontend_url: &settings.frontend_url,
            mail_domain: &settings.mail.domain,
            now: Utc::now(),
            include_online_url,
        },
        alarm,
        Some(&settings.mail.from),
    )?;
    Ok((event.pid, event.updated_at.with_timezone(&Utc), ics))
}

/// Export a non-draft event as an RFC 5545 iCalendar document (`API-76`).
pub async fn export_calendar_ics(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: &str,
) -> Result<(Uuid, String), AppError> {
    let (pid, _, ics) = export_calendar_ics_with_options(ctx, viewer, event_pid, None).await?;
    Ok((pid, ics))
}

/// Export a scheduled approved talk session as a single-session RFC 5545 `.ics` file (`P4-F07-T05`).
pub async fn export_session_calendar_ics(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: &str,
    submission_pid: &str,
    alarm: Option<i16>,
) -> Result<(Uuid, DateTime<Utc>, String), AppError> {
    use crate::models::_entities::{event_participations, speaker_submissions, users};

    validate_reminder_minutes(alarm)?;
    let ev_pid = parse_pid(event_pid)?;
    let sub_pid = parse_pid(submission_pid)?;

    let event = Model::find_by_pid(&ctx.db, ev_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let submission = speaker_submissions::Entity::find()
        .inner_join(event_participations::Entity)
        .join(
            JoinType::InnerJoin,
            event_participations::Relation::Users.def(),
        )
        .filter(speaker_submissions::Column::Pid.eq(sub_pid))
        .filter(event_participations::Column::EventId.eq(event.id))
        .filter(event_participations::Column::ParticipationType.eq("speaker"))
        .filter(event_participations::Column::Status.eq("approved"))
        .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
        .filter(speaker_submissions::Column::SessionStartsAt.is_not_null())
        .filter(speaker_submissions::Column::SessionEndsAt.is_not_null())
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let part = event_participations::Entity::find_by_id(submission.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let primary_speaker = users::Entity::find_by_id(part.user_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let co_speakers_map =
        crate::models::speaker_submission_co_speakers::Model::find_public_program_entries(
            &ctx.db,
            &[submission.id],
        )
        .await?;

    let mut speaker_names = vec![primary_speaker.name.clone()];
    if let Some(entries) = co_speakers_map.get(&submission.id) {
        for cs in entries {
            if cs.user_id != primary_speaker.id && !cs.user_name.trim().is_empty() {
                speaker_names.push(cs.user_name.clone());
            }
        }
    }

    let include_online_url = resolve_viewer_online_url_access(ctx, viewer, &event).await?;
    let settings = AppSettings::get(ctx)?;
    let ics = build_session_ics(&SessionIcsInput {
        event: &event,
        submission: &submission,
        speaker_names: &speaker_names,
        frontend_url: &settings.frontend_url,
        mail_domain: &settings.mail.domain,
        include_online_url,
        reminder_minutes: alarm,
        organizer_email: Some(&settings.mail.from),
    })?;
    let last_modified = std::cmp::max(event.updated_at, submission.updated_at).with_timezone(&Utc);
    Ok((submission.pid, last_modified, ics))
}
