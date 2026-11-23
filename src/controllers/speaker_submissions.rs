//! Speaker submission author endpoints (API-21 to API-25, design 8.8).

use axum::{
    http::{header, StatusCode},
    response::IntoResponse,
};
use loco_rs::prelude::{
    debug_handler, delete, format, get, patch, post, AppContext, Path, Response, Result, Routes,
    State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    errors::AppError,
    extractors::{
        current_user::CurrentUser,
        listing::PageParams,
        valid_json::{
            double_option, multi_line_opt, single_line, single_line_present, ValidJson, ValidQuery,
        },
    },
    services::{
        speaker_submissions::{
            self, MySubmissionsFilter, NewProposalInput, SpeakerResourcesPatch,
            UpdateProposalInput,
        },
        submission_files::{self, InitUploadInput},
    },
    views::{
        common::{rfc3339, ListResponse},
        speaker_submissions::{
            AttendeeFallbackView, DownloadUrlView, InitUploadView, SpeakerSubmissionView,
            SubmissionFileView, UploadTargetView,
        },
    },
};

#[derive(Debug, Deserialize, Validate)]
pub struct CreateSubmissionParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(
        min = 3,
        max = 200,
        message = "Tiêu đề đề xuất phải từ 3 đến 200 ký tự."
    ))]
    pub topic_title: String,
    #[serde(default, deserialize_with = "multi_line_opt")]
    #[validate(length(max = 5000, message = "Mô tả tối đa 5000 ký tự."))]
    pub topic_description: Option<String>,
    #[serde(default, deserialize_with = "multi_line_opt")]
    #[validate(length(max = 2000, message = "Tiểu sử tối đa 2000 ký tự."))]
    pub speaker_bio: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    #[validate(range(min = 5, max = 480, message = "Thời lượng phải từ 5 đến 480 phút."))]
    pub estimated_duration_minutes: Option<i32>,
    #[serde(default, deserialize_with = "multi_line_opt")]
    #[validate(length(max = 2000, message = "Ghi chú cho ban tổ chức tối đa 2000 ký tự."))]
    pub notes_to_admin: Option<String>,
    /// v1.7: opt in to an attendee fallback application if this proposal is rejected (D5).
    #[serde(default)]
    pub attendee_fallback_requested: Option<bool>,
    /// v1.7: required when `attendee_fallback_requested` is `true`, validated by the service.
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub attendee_fallback_reason: Option<String>,
    /// Finding 29: answers to active per-event intake questions when `attendee_fallback_requested`
    /// is `true`.
    #[serde(default)]
    pub attendee_fallback_answers:
        Vec<crate::models::attendee_application_answers::IntakeAnswerInput>,
    /// Wave 1 Feature 2: speaker opt-in for post-start attendee slide sharing.
    #[serde(default)]
    pub speaker_share_slides: Option<bool>,
    /// Wave 3 Finding 18: persist `speaker_bio` onto `users.default_speaker_bio` atomically.
    #[serde(default)]
    pub save_as_default_bio: Option<bool>,
}

#[derive(Debug, Default, Deserialize, Validate)]
pub struct UpdateSubmissionParams {
    #[serde(default, deserialize_with = "single_line_present")]
    #[validate(length(
        min = 3,
        max = 200,
        message = "Tiêu đề đề xuất phải từ 3 đến 200 ký tự."
    ))]
    pub topic_title: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub topic_description: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub speaker_bio: Option<Option<String>>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub estimated_duration_minutes: Option<Option<i32>>,
    #[serde(default, deserialize_with = "double_option")]
    pub notes_to_admin: Option<Option<String>>,
    /// v1.7: `false` cancels the fallback, `true` requests or keeps it, absent leaves it (D5).
    #[serde(default)]
    pub attendee_fallback_requested: Option<bool>,
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub attendee_fallback_reason: Option<String>,
    /// Finding 29: `None` leaves existing `intake_answers` intact when editing a `requested`
    /// fallback; `Some(...)` replaces and re-validates against current active questions.
    #[serde(default)]
    pub attendee_fallback_answers:
        Option<Vec<crate::models::attendee_application_answers::IntakeAnswerInput>>,
    /// Wave 1 Feature 2: speaker opt-in for post-start attendee slide sharing.
    #[serde(default)]
    pub speaker_share_slides: Option<bool>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateSlideSharingParams {
    pub speaker_share_slides: bool,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateResourcesParams {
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
}

#[derive(Debug, Deserialize, Validate)]
pub struct ListMySubmissionsQuery {
    pub status: Option<String>,
    pub time: Option<String>,
    pub event_id: Option<String>,
    pub sort: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

#[derive(Debug, Deserialize, Validate)]
pub struct InitUploadParams {
    #[serde(deserialize_with = "single_line")]
    pub filename: String,
    #[serde(deserialize_with = "single_line")]
    pub content_type: String,
    pub size_bytes: i64,
}

pub(crate) fn map_submission_file_err(err: AppError) -> Result<Response> {
    if let AppError::StoragePermissionDenied(_) = err {
        return Ok((
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, "5")],
            axum::Json(serde_json::json!({
                "error": err.code(),
                "description": err.description(),
            })),
        )
            .into_response());
    }
    Err(err.into())
}

/// `POST /api/v1/events/{event_id}/speaker-submissions` (API-21).
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CreateSubmissionParams>,
) -> Result<Response> {
    let (submission, participation, event, fallback) = speaker_submissions::submit_proposal(
        &ctx,
        &current.actor,
        &event_id,
        NewProposalInput {
            topic_title: params.topic_title,
            topic_description: params.topic_description,
            speaker_bio: params.speaker_bio,
            tags: params.tags,
            estimated_duration_minutes: params.estimated_duration_minutes,
            notes_to_admin: params.notes_to_admin,
            attendee_fallback_requested: params.attendee_fallback_requested,
            attendee_fallback_reason: params.attendee_fallback_reason,
            attendee_fallback_answers: params.attendee_fallback_answers,
            speaker_share_slides: params.speaker_share_slides,
            save_as_default_bio: params.save_as_default_bio,
        },
    )
    .await?;

    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;
    let view = SpeakerSubmissionView::new(&submission, &participation, &event)
        .with_fallback(fallback_view);
    format::render()
        .status(201)
        .header(
            "Location",
            format!("/api/v1/me/speaker-submissions/{}", submission.pid),
        )
        .json(view)
}

/// `GET /api/v1/me/speaker-submissions` (API-22).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    ValidQuery(query): ValidQuery<ListMySubmissionsQuery>,
) -> Result<Response> {
    let filter = MySubmissionsFilter::parse(
        query.status.as_deref(),
        query.time.as_deref(),
        query.event_id.as_deref(),
        query.sort.as_deref(),
    )?;
    let page = speaker_submissions::list_mine(&ctx, &current.actor, filter, &query.page).await?;

    let sub_ids: Vec<i64> = page.page.iter().map(|(s, _, _)| s.id).collect();
    let files_map = speaker_submissions::load_active_files_map(&ctx, &sub_ids).await?;
    let fallbacks = speaker_submissions::load_fallback_view_data(&ctx.db, &sub_ids).await?;
    let mut fallback_answers =
        speaker_submissions::load_fallback_answers_map(&ctx.db, &fallbacks).await?;

    format::json(ListResponse::from_page(page, |(sub, part, event)| {
        let active_file = files_map.get(&sub.id);
        let fallback = fallbacks
            .get(&sub.id)
            .map_or_else(AttendeeFallbackView::none, |(fb, activated)| {
                AttendeeFallbackView::build(Some(fb), activated.as_ref(), &event)
                    .with_answers(fallback_answers.remove(&sub.id).unwrap_or_default())
            });
        SpeakerSubmissionView::new(&sub, &part, &event)
            .with_file(active_file)
            .with_fallback(fallback)
    }))
}

/// `GET /api/v1/me/speaker-submissions/{id}` (API-23).
#[debug_handler]
async fn show(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let (sub, part, event) = speaker_submissions::get_mine(&ctx, &current.actor, &id).await?;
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
        SpeakerSubmissionView::new(&sub, &part, &event)
            .with_file(active_file.as_ref())
            .with_fallback(fallback),
    )
}

/// `PATCH /api/v1/me/speaker-submissions/{id}` (API-24).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateSubmissionParams>,
) -> Result<Response> {
    if let Some(Some(desc)) = &params.topic_description {
        if desc.chars().count() > 5000 {
            return Err(AppError::validation(
                "topic_description",
                "too_long",
                "Mô tả tối đa 5000 ký tự.",
            )
            .into());
        }
    }
    if let Some(Some(bio)) = &params.speaker_bio {
        if bio.chars().count() > 2000 {
            return Err(AppError::validation(
                "speaker_bio",
                "too_long",
                "Tiểu sử tối đa 2000 ký tự.",
            )
            .into());
        }
    }
    if let Some(Some(dur)) = params.estimated_duration_minutes {
        if !(5..=480).contains(&dur) {
            return Err(AppError::validation(
                "estimated_duration_minutes",
                "out_of_range",
                "Thời lượng phải từ 5 đến 480 phút.",
            )
            .into());
        }
    }
    if let Some(Some(notes)) = &params.notes_to_admin {
        if notes.chars().count() > 2000 {
            return Err(AppError::validation(
                "notes_to_admin",
                "too_long",
                "Ghi chú cho ban tổ chức tối đa 2000 ký tự.",
            )
            .into());
        }
    }

    let (sub, part, event, fallback) = speaker_submissions::edit_pending_proposal(
        &ctx,
        &current.actor,
        &id,
        UpdateProposalInput {
            topic_title: params.topic_title,
            topic_description: params.topic_description,
            speaker_bio: params.speaker_bio,
            tags: params.tags,
            estimated_duration_minutes: params.estimated_duration_minutes,
            notes_to_admin: params.notes_to_admin,
            attendee_fallback_requested: params.attendee_fallback_requested,
            attendee_fallback_reason: params.attendee_fallback_reason,
            attendee_fallback_answers: params.attendee_fallback_answers,
            speaker_share_slides: params.speaker_share_slides,
        },
    )
    .await?;

    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;
    format::json(
        SpeakerSubmissionView::new(&sub, &part, &event)
            .with_file(active_file.as_ref())
            .with_fallback(fallback_view),
    )
}

/// `PATCH /api/v1/me/speaker-submissions/{id}/slide-sharing` (API-74).
#[debug_handler]
async fn update_slide_sharing(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateSlideSharingParams>,
) -> Result<Response> {
    let (sub, part, event, fallback) = speaker_submissions::update_owner_slide_sharing(
        &ctx,
        &current.actor,
        &id,
        params.speaker_share_slides,
    )
    .await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;
    format::json(
        SpeakerSubmissionView::new(&sub, &part, &event)
            .with_file(active_file.as_ref())
            .with_fallback(fallback_view),
    )
}

/// `PATCH /api/v1/me/speaker-submissions/{id}/resources` (`API-129`).
#[debug_handler]
async fn update_resources(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateResourcesParams>,
) -> Result<Response> {
    let (sub, part, event, fallback) = speaker_submissions::update_owner_resources(
        &ctx,
        &current.actor,
        &id,
        SpeakerResourcesPatch {
            recording_url: params.recording_url,
            repo_url: params.repo_url,
        },
    )
    .await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;
    format::json(
        SpeakerSubmissionView::new(&sub, &part, &event)
            .with_file(active_file.as_ref())
            .with_fallback(fallback_view),
    )
}
#[debug_handler]
async fn withdraw(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let (sub, part, event, fallback) =
        speaker_submissions::withdraw_proposal(&ctx, &current.actor, &id).await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;
    format::json(
        SpeakerSubmissionView::new(&sub, &part, &event)
            .with_file(active_file.as_ref())
            .with_fallback(fallback_view),
    )
}

/// `POST /api/v1/me/speaker-submissions/{id}/resubmit` (`API-100`).
#[debug_handler]
async fn resubmit(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let (sub, part, event, fallback) =
        speaker_submissions::resubmit_proposal(&ctx, &current.actor, &id).await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    let fallback_view =
        speaker_submissions::build_fallback_view(&ctx.db, &fallback, &event).await?;
    format::render().header("Cache-Control", "no-store").json(
        SpeakerSubmissionView::new(&sub, &part, &event)
            .with_file(active_file.as_ref())
            .with_fallback(fallback_view),
    )
}

/// `POST /api/v1/me/speaker-submissions/{id}/files` (API-26).
#[debug_handler]
async fn init_upload(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<InitUploadParams>,
) -> Result<Response> {
    let res = submission_files::init_upload(
        &ctx,
        &current.actor,
        &id,
        InitUploadInput {
            filename: params.filename,
            content_type: params.content_type,
            size_bytes: params.size_bytes,
        },
    )
    .await?;

    format::render().status(201).json(InitUploadView {
        file: SubmissionFileView::new(&res.file),
        upload: UploadTargetView {
            method: res.method,
            url: res.url,
            headers: res.headers,
            expires_at: rfc3339(res.expires_at.fixed_offset()),
        },
    })
}

/// `POST /api/v1/me/speaker-submissions/{id}/files/{file_id}/complete` (API-27).
#[debug_handler]
async fn complete_upload(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((id, file_id)): Path<(String, String)>,
) -> Result<Response> {
    match submission_files::complete_upload(&ctx, &current.actor, &id, &file_id).await {
        Ok(file) => format::json(SubmissionFileView::new(&file)),
        Err(err) => map_submission_file_err(err),
    }
}

/// `DELETE /api/v1/me/speaker-submissions/{id}/files/{file_id}` (API-28).
#[debug_handler]
async fn delete_file(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((id, file_id)): Path<(String, String)>,
) -> Result<Response> {
    submission_files::delete_file(&ctx, &current.actor, &id, &file_id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `GET /api/v1/me/speaker-submissions/{id}/files/{file_id}/download-url` (API-29).
#[debug_handler]
async fn download_url(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((id, file_id)): Path<(String, String)>,
) -> Result<Response> {
    match submission_files::presign_download_for_author(&ctx, &current.actor, &id, &file_id).await {
        Ok(res) => format::render()
            .header("Cache-Control", "no-store")
            .json(DownloadUrlView {
                url: res.url.clone(),
                download_url: res.url,
                expires_at: rfc3339(res.expires_at.fixed_offset()),
            }),
        Err(err) => map_submission_file_err(err),
    }
}

pub fn event_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/events")
        .add("/{event_id}/speaker-submissions", post(create))
}

    pub fn me_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/speaker-submissions")
        .add("", get(index))
        .add("/{id}", get(show))
        .add("/{id}", patch(update))
        .add("/{id}/slide-sharing", patch(update_slide_sharing))
        .add("/{id}/resources", patch(update_resources))
        .add("/{id}/withdraw", post(withdraw))
        .add("/{id}/resubmit", post(resubmit))
        .add("/{id}/files", post(init_upload))
        .add("/{id}/files/{file_id}/complete", post(complete_upload))
        .add("/{id}/files/{file_id}", delete(delete_file))
        .add("/{id}/files/{file_id}/download-url", get(download_url))
        .add("/{id}/files/{file_id}/download", get(download_url))
}

/// Compatibility aliases for `/api/v1/speaker-submissions/{id}/files*`.
pub fn alias_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/speaker-submissions")
        .add("/{id}/files", post(init_upload))
        .add("/{id}/files/presign", post(init_upload))
        .add("/{id}/files/upload-url", post(init_upload))
        .add("/{id}/files/{file_id}/complete", post(complete_upload))
        .add("/{id}/files/{file_id}", delete(delete_file))
        .add("/{id}/files/{file_id}/download", get(download_url))
        .add("/{id}/files/{file_id}/download-url", get(download_url))
}
