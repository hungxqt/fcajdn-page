//! Admin speaker proposal review endpoints (API-38 to API-41, design 8.9).
//! All endpoints require `RequireAdmin`.

use chrono::{DateTime, FixedOffset};
use loco_rs::prelude::{
    debug_handler, format, get, patch, post, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::StaffOrAdmin,
        listing::PageParams,
        valid_json::{
            double_option, multi_line, present, single_line, single_line_double_option,
            single_line_opt, OptionalValidJson, ValidJson, ValidQuery,
        },
    },
    services::{
        speaker_submissions::{self, AdminScheduleAndSharingPatch, AdminSubmissionsFilter},
        submission_files,
    },
    views::{
        common::{rfc3339, ListResponse},
        speaker_submissions::{
            AdminSpeakerSubmissionSummaryView, AdminSpeakerSubmissionView, AttendeeFallbackView,
            DownloadUrlView,
        },
    },
};

#[derive(Debug, Deserialize, Validate)]
pub struct AdminSubmissionsQuery {
    pub event_id: Option<String>,
    pub status: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(min = 2, max = 100, message = "q phải từ 2 đến 100 ký tự."))]
    pub q: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct AdminApproveParams {
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(min = 1, max = 1000, message = "Ghi chú tối đa 1000 ký tự."))]
    pub review_note: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRejectParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "Ghi chú từ chối phải từ 1 đến 1000 ký tự."
    ))]
    pub review_note: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRevokeParams {
    #[serde(deserialize_with = "multi_line")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "Lý do thu hồi phải từ 1 đến 1000 ký tự."
    ))]
    pub review_note: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AdminRequestChangesParams {
    #[serde(deserialize_with = "multi_line")]
    #[validate(length(
        min = 1,
        max = 1000,
        message = "Nội dung yêu cầu chỉnh sửa phải từ 1 đến 1000 ký tự."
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
            sort: query.sort,
            q: query.q,
        },
        &query.page,
    )
    .await?;

    let sub_ids: Vec<i64> = page.page.iter().map(|(s, _, _, _, _)| s.id).collect();
    let files_map = speaker_submissions::load_active_files_map(&ctx, &sub_ids).await?;
    let fallbacks = speaker_submissions::load_fallback_view_data(&ctx.db, &sub_ids).await?;

    format::json(ListResponse::from_page(
        page,
        |(sub, part, event, user, profile)| {
            let fallback = fallbacks
                .get(&sub.id)
                .map_or_else(AttendeeFallbackView::none, |(fb, activated)| {
                    AttendeeFallbackView::build(Some(fb), activated.as_ref(), &event)
                });
            AdminSpeakerSubmissionSummaryView::new(&sub, &part, &event, &user, profile.as_ref())
                .with_has_file(files_map.contains_key(&sub.id))
                .with_fallback(&fallback)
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
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallbacks = speaker_submissions::load_fallback_view_data(&ctx.db, &[sub.id]).await?;
    let mut fallback_answers =
        speaker_submissions::load_fallback_answers_map(&ctx.db, &fallbacks).await?;
    let fallback = fallbacks
        .get(&sub.id)
        .map_or_else(AttendeeFallbackView::none, |(fb, activated)| {
            AttendeeFallbackView::build(Some(fb), activated.as_ref(), &event)
                .with_answers(fallback_answers.remove(&sub.id).unwrap_or_default())
        });

    format::json(
        AdminSpeakerSubmissionView::new(
            &sub,
            &part,
            &event,
            &applicant,
            profile.as_ref(),
            reviewer.as_ref(),
        )
        .with_file(active_file.as_ref())
        .with_fallback(fallback),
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
    let (sub, part, event, applicant, reviewer, fallback) =
        speaker_submissions::admin_approve(&ctx, &admin.actor, &id, params.review_note).await?;

    let profile =
        crate::models::speaker_profiles::Model::find_by_user_id(&ctx.db, applicant.id).await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;

    format::json(
        AdminSpeakerSubmissionView::new(
            &sub,
            &part,
            &event,
            &applicant,
            profile.as_ref(),
            reviewer.as_ref(),
        )
        .with_file(active_file.as_ref())
        .with_fallback(fallback_view),
    )
}

/// `POST /api/v1/admin/speaker-submissions/{id}/reject` (API-41).
#[debug_handler]
async fn reject(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<AdminRejectParams>,
) -> Result<Response> {
    let (sub, part, event, applicant, reviewer, fallback) =
        speaker_submissions::admin_reject(&ctx, &admin.actor, &id, params.review_note).await?;

    let profile =
        crate::models::speaker_profiles::Model::find_by_user_id(&ctx.db, applicant.id).await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;

    format::json(
        AdminSpeakerSubmissionView::new(
            &sub,
            &part,
            &event,
            &applicant,
            profile.as_ref(),
            reviewer.as_ref(),
        )
        .with_file(active_file.as_ref())
        .with_fallback(fallback_view),
    )
}

/// `POST /api/v1/admin/speaker-submissions/{id}/revoke` (`API-98`, `Q42`).
#[debug_handler]
async fn revoke(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<AdminRevokeParams>,
) -> Result<Response> {
    let (sub, part, event, applicant, reviewer, fallback) =
        speaker_submissions::admin_revoke(&ctx, &admin.actor, &id, params.review_note).await?;

    let profile =
        crate::models::speaker_profiles::Model::find_by_user_id(&ctx.db, applicant.id).await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;

    format::render().header("Cache-Control", "no-store").json(
        AdminSpeakerSubmissionView::new(
            &sub,
            &part,
            &event,
            &applicant,
            profile.as_ref(),
            reviewer.as_ref(),
        )
        .with_file(active_file.as_ref())
        .with_fallback(fallback_view),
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
    let (sub, part, event, applicant, reviewer, fallback) =
        speaker_submissions::admin_request_changes(&ctx, &admin.actor, &id, params.review_note)
            .await?;

    let profile =
        crate::models::speaker_profiles::Model::find_by_user_id(&ctx.db, applicant.id).await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;

    format::render().header("Cache-Control", "no-store").json(
        AdminSpeakerSubmissionView::new(
            &sub,
            &part,
            &event,
            &applicant,
            profile.as_ref(),
            reviewer.as_ref(),
        )
        .with_file(active_file.as_ref())
        .with_fallback(fallback_view),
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
    let (sub, part, event, applicant, reviewer, fallback, active_file) =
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
                recording_url: params.recording_url,
                repo_url: params.repo_url,
                resources_locked_by_admin: params.resources_locked_by_admin,
            },
        )
        .await?;

    let profile =
        crate::models::speaker_profiles::Model::find_by_user_id(&ctx.db, applicant.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;

    format::json(
        AdminSpeakerSubmissionView::new(
            &sub,
            &part,
            &event,
            &applicant,
            profile.as_ref(),
            reviewer.as_ref(),
        )
        .with_file(active_file.as_ref())
        .with_fallback(fallback_view),
    )
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/speaker-submissions")
        .add("", get(index))
        .add("/{id}", get(show))
        .add("/{id}/approve", post(approve))
        .add("/{id}/reject", post(reject))
        .add("/{id}/revoke", post(revoke))
        .add("/{id}/request-changes", post(request_changes))
        .add("/{id}/schedule", patch(update_schedule))
        .add("/{id}/files/{file_id}/download-url", get(download_url))
        .add("/{id}/files/{file_id}/download", get(download_url))
}
