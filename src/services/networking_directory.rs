//! Attendee Networking Directory service (`P2-F02`): opt-in consent, strict allowlist
//! search/filtering, facet counts, and event-scoped avatar streaming.

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter,
    QuerySelect,
};
use uuid::Uuid;

use crate::models::profile_links::ProfilePlatform;
use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        _entities::{events, users},
        event_directory_opt_ins::{self, DirectoryQueryFilter, MAX_DIRECTORY_PAGE_SIZE},
        event_staff_assignments,
        events::EventStatus,
        tags::{normalize_tag_list_for_field, CANONICAL_AWS_FOCUS_TAGS, MAX_DIRECTORY_FOCUS_TAGS},
        user_avatars,
    },
    services::{
        avatars::{self, AvatarDownload},
        begin_locking_tx,
        identity::ensure_active_status,
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
    views::{
        common::PageMeta,
        networking_directory::{
            DirectoryConsentView, DirectoryFacetsView, DirectoryListResponse, DirectoryMemberView,
            DirectoryProfilePreviewView, TagSuggestionView, TagSuggestionsResponse,
        },
    },
};

/// Input for `PUT /api/v1/events/{event_id}/directory/me`.
#[derive(Debug, Clone)]
pub struct UpsertConsentInput {
    pub opted_in: bool,
    pub show_linkedin: Option<bool>,
    pub show_github: bool,
    pub focus_tags: Vec<String>,
    pub networking_note: Option<String>,
    pub save_tags_to_profile: bool,
}

async fn resolve_event_by_pid(
    ctx: &AppContext,
    event_id_raw: &str,
) -> Result<events::Model, AppError> {
    let pid = Uuid::parse_str(event_id_raw.trim()).map_err(|_| AppError::NotFound)?;
    events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)
}

async fn load_active_user(ctx: &AppContext, actor: &Actor) -> Result<users::Model, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Unauthorized);
    }
    let user = users::Entity::find_by_id(actor.id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    ensure_active_status(user.account_status()?)?;
    Ok(user)
}

fn ensure_non_draft_or_admin(
    event: &events::Model,
    actor: &Actor,
) -> Result<EventStatus, AppError> {
    let status = event.status_enum()?;
    if status == EventStatus::Draft && actor.role != Role::Admin {
        return Err(AppError::NotFound);
    }
    Ok(status)
}

async fn build_consent_view(
    ctx: &AppContext,
    event: &events::Model,
    event_status: EventStatus,
    user: &users::Model,
    is_confirmed_participant: bool,
    row: Option<&event_directory_opt_ins::Model>,
) -> Result<DirectoryConsentView, AppError> {
    let has_avatar = user.avatar_version > 0
        && user_avatars::Model::find_active_for_user(&ctx.db, user.id)
            .await?
            .is_some();
    let role_badges =
        event_directory_opt_ins::Model::viewer_role_badges(&ctx.db, event.id, user.id).await?;
    let directory_enabled = event.networking_directory_enabled
        && !matches!(event_status, EventStatus::Draft | EventStatus::Cancelled);
    let can_opt_in = directory_enabled && is_confirmed_participant;
    let preview = DirectoryProfilePreviewView::from_user(user, has_avatar, role_badges);
    Ok(DirectoryConsentView::from_opt_in(
        event.pid,
        directory_enabled,
        can_opt_in,
        row,
        preview,
    ))
}

/// Paginated, searchable, facet-counted Attendee Networking Directory listing.
pub async fn list_directory(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    filter: &DirectoryQueryFilter,
    page: u64,
    per_page: u64,
) -> Result<DirectoryListResponse, AppError> {
    if page == 0 || page > crate::extractors::listing::MAX_PAGE {
        return Err(AppError::validation(
            "page",
            "range",
            "page must be between 1 and 1000000.",
        ));
    }
    if per_page == 0 || per_page > MAX_DIRECTORY_PAGE_SIZE {
        return Err(AppError::validation(
            "per_page",
            "range",
            "per_page must be between 1 and 24.",
        ));
    }

    let user = load_active_user(ctx, actor).await?;
    let event = resolve_event_by_pid(ctx, event_id_raw).await?;
    let event_status = ensure_non_draft_or_admin(&event, actor)?;

    let is_confirmed =
        event_directory_opt_ins::Model::is_confirmed_participant(&ctx.db, event.id, user.id)
            .await?;
    let staff_role =
        event_staff_assignments::Model::find_active_role(&ctx.db, event.id, user.id).await?;
    let email_verified = user.email_verified_at.is_some();

    // Check participant/staff/admin eligibility BEFORE directory_enabled so outsiders
    // cannot probe per-event directory toggle state.
    let eligible_if_enabled = actor.role == Role::Admin
        || is_confirmed
        || policies::can_access_event_as_staff(
            actor,
            email_verified,
            staff_role,
            EventStaffRole::CheckInStaff,
        );
    if !eligible_if_enabled {
        return Err(AppError::DirectoryIneligible);
    }

    if !policies::can_access_event_directory(
        actor,
        email_verified,
        event_status,
        event.networking_directory_enabled,
        is_confirmed,
        staff_role,
    ) {
        return Err(AppError::DirectoryDisabled);
    }

    let (rows, total_items) = event_directory_opt_ins::Model::list_directory_page(
        &ctx.db, event.id, filter, page, per_page,
    )
    .await?;
    let (facet_summary, tag_rows) =
        event_directory_opt_ins::Model::directory_facets(&ctx.db, event.id).await?;
    let my_row =
        event_directory_opt_ins::Model::find_by_event_user(&ctx.db, event.id, user.id).await?;
    let my_consent = build_consent_view(
        ctx,
        &event,
        event_status,
        &user,
        is_confirmed,
        my_row.as_ref(),
    )
    .await?;

    let total_pages = if total_items == 0 {
        0
    } else {
        total_items.div_ceil(per_page)
    };

    Ok(DirectoryListResponse {
        event_id: event.pid,
        directory_enabled: event.networking_directory_enabled,
        data: rows.into_iter().map(DirectoryMemberView::from).collect(),
        meta: PageMeta {
            page,
            page_size: per_page,
            total_pages,
            total_items,
        },
        facets: DirectoryFacetsView::from_rows(facet_summary, tag_rows),
        my_consent,
    })
}

/// Fetch caller's own consent state and card preview for `event_id`.
pub async fn get_my_consent(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
) -> Result<DirectoryConsentView, AppError> {
    let user = load_active_user(ctx, actor).await?;
    let event = resolve_event_by_pid(ctx, event_id_raw).await?;
    let event_status = ensure_non_draft_or_admin(&event, actor)?;

    let is_confirmed =
        event_directory_opt_ins::Model::is_confirmed_participant(&ctx.db, event.id, user.id)
            .await?;
    let staff_role =
        event_staff_assignments::Model::find_active_role(&ctx.db, event.id, user.id).await?;
    let existing_row =
        event_directory_opt_ins::Model::find_by_event_user(&ctx.db, event.id, user.id).await?;

    let is_staff_or_admin = actor.role == Role::Admin
        || policies::can_access_event_as_staff(
            actor,
            user.email_verified_at.is_some(),
            staff_role,
            EventStaffRole::CheckInStaff,
        );

    if !is_confirmed && existing_row.is_none() && !is_staff_or_admin {
        return Err(AppError::DirectoryIneligible);
    }

    build_consent_view(
        ctx,
        &event,
        event_status,
        &user,
        is_confirmed,
        existing_row.as_ref(),
    )
    .await
}

/// Upsert caller's opt-in state and display preferences for `event_id`.
///
/// Withdrawing (`opted_in = false`) is ALWAYS permitted even when the event is disabled or
/// cancelled, so members never lose control over removing themselves from visibility.
pub async fn upsert_my_consent(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    input: UpsertConsentInput,
) -> Result<DirectoryConsentView, AppError> {
    let event_pid = Uuid::parse_str(event_id_raw.trim()).map_err(|_| AppError::NotFound)?;
    let focus_tags =
        normalize_tag_list_for_field(input.focus_tags, MAX_DIRECTORY_FOCUS_TAGS, "focus_tags")?;
    let networking_note =
        event_directory_opt_ins::normalize_networking_note(input.networking_note)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Entity::find()
        .filter(crate::models::_entities::events::Column::Pid.eq(event_pid))
        .lock_shared()
        .one(&tx)
        .await?
    else {
        return Err(AppError::NotFound);
    };
    let event_status = ensure_non_draft_or_admin(&event, actor)?;

    let Some(user) = crate::models::users::Model::find_by_id_for_update(&tx, actor.id).await?
    else {
        return Err(AppError::Unauthorized);
    };
    ensure_active_status(user.account_status()?)?;

    let is_confirmed =
        event_directory_opt_ins::Model::is_confirmed_participant(&tx, event.id, user.id).await?;
    let existing =
        event_directory_opt_ins::Model::find_by_event_user_for_update(&tx, event.id, user.id)
            .await?;

    let now = Utc::now().fixed_offset();

    let updated_opt_in = if input.opted_in {
        if !is_confirmed {
            return Err(AppError::DirectoryIneligible);
        }
        if !event.networking_directory_enabled
            || matches!(event_status, EventStatus::Draft | EventStatus::Cancelled)
        {
            return Err(AppError::DirectoryDisabled);
        }
        let locked_row = match existing {
            Some(row) => row,
            None => {
                event_directory_opt_ins::Model::ensure_row_locked_in_tx(&tx, event.id, user.id)
                    .await?
            }
        };
        let shares_linkedin = locked_row.opted_in && locked_row.show_linkedin;
        let show_linkedin = input.show_linkedin.unwrap_or(shares_linkedin)
            && (shares_linkedin
                || ProfilePlatform::LinkedIn
                    .href(user.linkedin_url.as_deref())
                    .is_some());
        event_directory_opt_ins::Model::apply_consent_in_tx(
            &tx,
            locked_row,
            true,
            show_linkedin,
            input.show_github,
            focus_tags.clone(),
            networking_note,
            now,
        )
        .await?
    } else {
        let locked_row = match existing {
            Some(row) => row,
            None if is_confirmed => {
                event_directory_opt_ins::Model::ensure_row_locked_in_tx(&tx, event.id, user.id)
                    .await?
            }
            None => return Err(AppError::DirectoryIneligible),
        };
        let show_linkedin = input.show_linkedin.unwrap_or(locked_row.show_linkedin);
        event_directory_opt_ins::Model::apply_consent_in_tx(
            &tx,
            locked_row,
            false,
            show_linkedin,
            input.show_github,
            focus_tags.clone(),
            networking_note,
            now,
        )
        .await?
    };

    let updated_user = if input.save_tags_to_profile && is_confirmed {
        let mut am = user.into_active_model();
        am.technical_interests = Set(focus_tags);
        am.update(&tx).await?
    } else {
        user
    };

    tx.commit().await?;

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Community,
        event.pid,
        format!("event:{}:directory", event.pid),
        EventAudience::EventParticipants {
            event_pid: event.pid,
        },
    );

    build_consent_view(
        ctx,
        &event,
        event_status,
        &updated_user,
        is_confirmed,
        Some(&updated_opt_in),
    )
    .await
}

/// Immediate consent withdrawal (`DELETE /api/v1/events/{event_id}/directory/me`).
///
/// Always succeeds for the active user even if the event was cancelled, directory was disabled,
/// or participation status changed after opt-in.
pub async fn withdraw_my_consent(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
) -> Result<DirectoryConsentView, AppError> {
    let event_pid = Uuid::parse_str(event_id_raw.trim()).map_err(|_| AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Entity::find()
        .filter(crate::models::_entities::events::Column::Pid.eq(event_pid))
        .lock_shared()
        .one(&tx)
        .await?
    else {
        return Err(AppError::NotFound);
    };
    let event_status = ensure_non_draft_or_admin(&event, actor)?;

    let Some(user) = crate::models::users::Model::find_by_id_for_update(&tx, actor.id).await?
    else {
        return Err(AppError::Unauthorized);
    };
    ensure_active_status(user.account_status()?)?;

    let existing =
        event_directory_opt_ins::Model::find_by_event_user_for_update(&tx, event.id, user.id)
            .await?;
    let now = Utc::now().fixed_offset();
    let updated_opt_in = if let Some(row) = existing {
        Some(event_directory_opt_ins::Model::withdraw_consent_in_tx(&tx, row, now).await?)
    } else {
        None
    };

    let is_confirmed =
        event_directory_opt_ins::Model::is_confirmed_participant(&tx, event.id, user.id).await?;
    tx.commit().await?;

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Community,
        event.pid,
        format!("event:{}:directory", event.pid),
        EventAudience::EventParticipants {
            event_pid: event.pid,
        },
    );

    build_consent_view(
        ctx,
        &event,
        event_status,
        &user,
        is_confirmed,
        updated_opt_in.as_ref(),
    )
    .await
}

/// Event-scoped avatar download (`GET /api/v1/events/{event_id}/directory/{member_id}/avatar`).
pub async fn fetch_member_avatar(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    member_id_raw: &str,
) -> Result<AvatarDownload, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let caller = load_active_user(ctx, actor).await?;
    let event = resolve_event_by_pid(ctx, event_id_raw).await?;
    let event_status = ensure_non_draft_or_admin(&event, actor)?;

    let is_confirmed =
        event_directory_opt_ins::Model::is_confirmed_participant(&ctx.db, event.id, caller.id)
            .await?;
    let staff_role =
        event_staff_assignments::Model::find_active_role(&ctx.db, event.id, caller.id).await?;
    let email_verified = caller.email_verified_at.is_some();

    let eligible_if_enabled = actor.role == Role::Admin
        || is_confirmed
        || policies::can_access_event_as_staff(
            actor,
            email_verified,
            staff_role,
            EventStaffRole::CheckInStaff,
        );
    if !eligible_if_enabled {
        return Err(AppError::DirectoryIneligible);
    }

    if !policies::can_access_event_directory(
        actor,
        email_verified,
        event_status,
        event.networking_directory_enabled,
        is_confirmed,
        staff_role,
    ) {
        return Err(AppError::DirectoryDisabled);
    }

    let member_pid = Uuid::parse_str(member_id_raw.trim()).map_err(|_| AppError::NotFound)?;
    let target = crate::models::users::Model::find_by_pid(&ctx.db, &member_pid.to_string())
        .await
        .map_err(|_| AppError::NotFound)?;
    if target.account_status()? != AccountStatus::Active {
        return Err(AppError::NotFound);
    }

    if !event_directory_opt_ins::Model::is_directory_eligible_member(&ctx.db, event.id, target.id)
        .await?
    {
        return Err(AppError::NotFound);
    }

    let avatar = user_avatars::Model::find_active_for_user(&ctx.db, target.id)
        .await?
        .ok_or(AppError::NotFound)?;

    avatars::read_stored_avatar_bytes(ctx, &settings, &target, &avatar).await
}

/// Static canonical AWS/cloud tag taxonomy (`GET /api/v1/tags/suggestions`).
#[must_use]
pub fn list_tag_suggestions() -> TagSuggestionsResponse {
    TagSuggestionsResponse {
        tags: CANONICAL_AWS_FOCUS_TAGS
            .iter()
            .map(|(slug, label)| TagSuggestionView {
                slug: (*slug).to_string(),
                label: (*label).to_string(),
            })
            .collect(),
    }
}
