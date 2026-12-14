//! Admin speaker proposal review endpoints (API-38 to API-41, design 8.9).
//! All endpoints require `RequireAdmin`.

use axum::Extension;
use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{
    controller::middleware::request_id::LocoRequestId,
    prelude::{
        debug_handler, format, get, patch, post, AppContext, Path, Response, Result, Routes, State,
    },
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    authz::{Actor, Role},
    extractors::{
        current_user::{RequireAdmin, StaffOrAdmin},
        listing::PageParams,
        valid_json::{
            double_option, multi_line, present, single_line_double_option, single_line_opt,
            OptionalValidJson, ValidJson, ValidQuery,
        },
    },
    models::{
        _entities::{
            event_participations, events, speaker_profiles, speaker_submission_files,
            speaker_submissions as sub_entities, users,
        },
        speaker_profiles as speaker_profiles_model,
    },
    services::{
        moderation::extract_request_id,
        speaker_submissions::{self, AdminScheduleAndSharingPatch, AdminSubmissionsFilter},
        submission_files,
    },
    views::{
        common::{rfc3339, ListResponse},
        registrations::ParticipationRestrictionView,
        speaker_submissions::{
            AdminSpeakerSubmissionSummaryView, AdminSpeakerSubmissionView, DownloadUrlView,
        },
    },
};

#[derive(Debug, Deserialize, Validate)]
pub struct AdminSubmissionsQuery {
    pub event_id: Option<String>,
    pub status: Option<String>,
    #[serde(default)]
    pub reviewable: bool,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(
        min = 2,
        max = 100,
        message = "The search query must be between 2 and 100 characters."
    ))]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct AdminApproveParams {
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The note must not exceed 1,000 characters."
    ))]
    pub review_note: Option<String>,
    #[serde(default)]
    pub confirm_over_limit: bool,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct PrivateNotesParams {
    pub private_notes: Option<String>,
}

#[allow(clippy::too_many_arguments)]
async fn build_admin_submission_view(
    ctx: &AppContext,
    actor: &Actor,
    sub: &sub_entities::Model,
    part: &event_participations::Model,
    event: &events::Model,
    applicant: &users::Model,
    reviewer: Option<&users::Model>,
    profile_opt: Option<Option<speaker_profiles::Model>>,
    active_file_opt: Option<Option<speaker_submission_files::Model>>,
) -> Result<AdminSpeakerSubmissionView> {
    let loaded_profile = match profile_opt {
        Some(p) => p,
        None => speaker_profiles_model::Model::find_by_user_id(&ctx.db, applicant.id).await?,
    };
    let loaded_file = match active_file_opt {
        Some(f) => f,
        None => speaker_submissions::load_active_file(ctx, sub.id).await?,
    };
    let extras =
        speaker_submissions::load_submission_detail_extras(ctx, actor, sub, part, event, applicant)
            .await?;
    Ok(AdminSpeakerSubmissionView::new(
        sub,
        part,
        event,
        applicant,
        loaded_profile.as_ref(),
        reviewer,
    )
    .with_file(loaded_file.as_ref())
    .with_moderation_context(
        extras.approver.as_ref(),
        extras.has_checked_in,
        extras.review,
        extras
            .active_restriction
            .as_ref()
            .map(ParticipationRestrictionView::from_row),
    ))
}

#[debug_handler]
async fn update_private_notes(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<PrivateNotesParams>,
) -> Result<Response> {
    let (sub, part, event, applicant, reviewer) = speaker_submissions::admin_update_private_notes(
        &ctx,
        &admin.actor,
        &id,
        params.private_notes,
    )
    .await?;
    format::json(
        build_admin_submission_view(
            &ctx,
            &admin.actor,
            &sub,
            &part,
            &event,
            &applicant,
            reviewer.as_ref(),
            None,
            None,
        )
        .await?,
    )
}

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRejectParams {
    #[serde(deserialize_with = "multi_line")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The rejection note must be between 1 and 1,000 characters."
    ))]
    pub review_note: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRevokeParams {
    #[serde(deserialize_with = "multi_line")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The revocation reason must be between 1 and 1,000 characters."
    ))]
    pub review_note: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRequestChangesParams {
    #[serde(deserialize_with = "multi_line")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "The change request must be between 1 and 1,000 characters."
    ))]
    pub review_note: String,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct AdminUpdateScheduleParams {
    #[serde(default, deserialize_with = "double_option")]
    pub session_starts_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default, deserialize_with = "double_option")]
    pub session_ends_at: Option<Option<DateTime<FixedOffset>>>,
    #[serde(default, deserialize_with = "single_line_double_option")]
    pub session_room: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub display_order: Option<i32>,
    #[serde(default, deserialize_with = "present")]
    pub admin_share_slides_approved: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub admin_public_slides_approved: Option<bool>,
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::single_line_nonempty_double_option"
    )]
    pub recording_url: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::single_line_nonempty_double_option"
    )]
    pub repo_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub resources_locked_by_admin: Option<bool>,
}

/// `GET /api/v1/admin/speaker-submissions` (API-38).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    ValidQuery(query): ValidQuery<AdminSubmissionsQuery>,
) -> Result<Response> {
    let page = speaker_submissions::admin_list(
        &ctx,
        &admin.actor,
        AdminSubmissionsFilter {
            event_id: query.event_id,
            status: query.status,
            reviewable: query.reviewable,
            sort: query.sort,
            q: query.q,
        },
        &query.page,
    )
    .await?;

    let sub_ids: Vec<i64> = page.page.iter().map(|(s, _, _, _, _)| s.id).collect();
    let files_map = speaker_submissions::load_active_files_map(&ctx, &sub_ids).await?;
    let extras =
        speaker_submissions::load_submission_summary_extras(&ctx, &admin.actor, &page.page).await?;
    let actor_is_admin = admin.actor.role == Role::Admin;
    let now = Utc::now();
    format::json(ListResponse::from_page(
        page,
        |(sub, part, event, user, profile)| {
            let staff_role = extras.staff_roles_by_event.get(&event.id).copied();
            let actor_email_verified = actor_is_admin || staff_role.is_some();
            let has_checked_in = extras.checked_in_part_ids.contains(&part.id);
            let review = speaker_submissions::compute_speaker_review_hints(
                &admin.actor,
                actor_email_verified,
                staff_role,
                &user,
                &part,
                &event,
                has_checked_in,
                now,
            );
            let active_restriction = extras
                .restrictions_by_pair
                .get(&(event.id, user.id))
                .map(ParticipationRestrictionView::from_row);
            AdminSpeakerSubmissionSummaryView::new(&sub, &part, &event, &user, profile.as_ref())
                .with_has_file(files_map.contains_key(&sub.id))
                .with_moderation_context(has_checked_in, review, active_restriction)
        },
    ))
}

/// `GET /api/v1/admin/speaker-submissions/{id}` (API-39).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(id): Path<String>,
) -> Result<Response> {
    let (sub, part, event, applicant, profile, reviewer) =
        speaker_submissions::admin_get(&ctx, &admin.actor, &id).await?;
    format::json(
        build_admin_submission_view(
            &ctx,
            &admin.actor,
            &sub,
            &part,
            &event,
            &applicant,
            reviewer.as_ref(),
            Some(profile),
            None,
        )
        .await?,
    )
}

/// `POST /api/v1/admin/speaker-submissions/{id}/approve` (API-40).
#[debug_handler]
async fn approve(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(id): Path<String>,
    OptionalValidJson(params): OptionalValidJson<AdminApproveParams>,
) -> Result<Response> {
    let (sub, part, event, applicant, reviewer) =
        speaker_submissions::admin_approve_with_confirmation(
            &ctx,
            &admin.actor,
            &id,
            params.review_note,
            params.confirm_over_limit,
        )
        .await?;

    format::json(
        build_admin_submission_view(
            &ctx,
            &admin.actor,
            &sub,
            &part,
            &event,
            &applicant,
            reviewer.as_ref(),
            None,
            None,
        )
        .await?,
    )
}

/// `POST /api/v1/admin/speaker-submissions/{id}/reject` (API-41).
#[debug_handler]
async fn reject(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<AdminRejectParams>,
) -> Result<Response> {
    let request_id = extract_request_id(maybe_req_id);
    let (sub, part, event, applicant, reviewer) =
        speaker_submissions::admin_reject_with_request_id(
            &ctx,
            &admin.actor,
            &id,
            params.review_note,
            request_id,
        )
        .await?;

    format::json(
        build_admin_submission_view(
            &ctx,
            &admin.actor,
            &sub,
            &part,
            &event,
            &applicant,
            reviewer.as_ref(),
            None,
            None,
        )
        .await?,
    )
}

/// `POST /api/v1/admin/speaker-submissions/{id}/revoke` (`API-98`, `Q42`).
#[debug_handler]
async fn revoke(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    maybe_req_id: Option<Extension<LocoRequestId>>,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<AdminRevokeParams>,
) -> Result<Response> {
    let request_id = extract_request_id(maybe_req_id);
    let (sub, part, event, applicant, reviewer) =
        speaker_submissions::admin_revoke_with_request_id(
            &ctx,
            &admin.actor,
            &id,
            params.review_note,
            request_id,
        )
        .await?;

    format::render().header("Cache-Control", "no-store").json(
        build_admin_submission_view(
            &ctx,
            &admin.actor,
            &sub,
            &part,
            &event,
            &applicant,
            reviewer.as_ref(),
            None,
            None,
        )
        .await?,
    )
}

/// `POST /api/v1/admin/speaker-submissions/{id}/request-changes` (`API-99`).
#[debug_handler]
async fn request_changes(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<AdminRequestChangesParams>,
) -> Result<Response> {
    let (sub, part, event, applicant, reviewer) =
        speaker_submissions::admin_request_changes(&ctx, &admin.actor, &id, params.review_note)
            .await?;

    format::render().header("Cache-Control", "no-store").json(
        build_admin_submission_view(
            &ctx,
            &admin.actor,
            &sub,
            &part,
            &event,
            &applicant,
            reviewer.as_ref(),
            None,
            None,
        )
        .await?,
    )
}

/// `GET /api/v1/admin/speaker-submissions/{id}/files/{file_id}/download-url` (API-42).
#[debug_handler]
async fn download_url(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path((id, file_id)): Path<(String, String)>,
) -> Result<Response> {
    match submission_files::presign_download_for_admin(&ctx, &admin.actor, &id, &file_id).await {
        Ok(res) => format::render()
            .header("Cache-Control", "no-store")
            .json(DownloadUrlView {
                url: res.url.clone(),
                download_url: res.url,
                expires_at: rfc3339(res.expires_at.fixed_offset()),
            }),
        Err(err) => crate::controllers::speaker_submissions::map_submission_file_err(err),
    }
}

/// `PATCH /api/v1/admin/speaker-submissions/{id}/schedule` (API-73).
#[debug_handler]
async fn update_schedule(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<AdminUpdateScheduleParams>,
) -> Result<Response> {
    let (sub, part, event, applicant, reviewer, active_file) =
        speaker_submissions::admin_update_schedule_and_sharing(
            &ctx,
            &admin.actor,
            &id,
            AdminScheduleAndSharingPatch {
                session_starts_at: params
                    .session_starts_at
                    .map(|opt| opt.map(|dt| dt.to_utc())),
                session_ends_at: params.session_ends_at.map(|opt| opt.map(|dt| dt.to_utc())),
                session_room: params.session_room,
                display_order: params.display_order,
                admin_share_slides_approved: params.admin_share_slides_approved,
                admin_public_slides_approved: params.admin_public_slides_approved,
                recording_url: params.recording_url,
                repo_url: params.repo_url,
                resources_locked_by_admin: params.resources_locked_by_admin,
            },
        )
        .await?;

    format::json(
        build_admin_submission_view(
            &ctx,
            &admin.actor,
            &sub,
            &part,
            &event,
            &applicant,
            reviewer.as_ref(),
            None,
            Some(active_file),
        )
        .await?,
    )
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/speaker-submissions")
        .add("", get(index))
        .add("/{id}", get(show).patch(update_schedule))
        .add("/{id}/approve", post(approve))
        .add("/{id}/private-notes", patch(update_private_notes))
        .add("/{id}/reject", post(reject))
        .add("/{id}/revoke", post(revoke))
        .add("/{id}/request-changes", post(request_changes))
        .add("/{id}/schedule", patch(update_schedule))
        .add("/{id}/files/{file_id}/download-url", get(download_url))
        .add("/{id}/files/{file_id}/download", get(download_url))
}
