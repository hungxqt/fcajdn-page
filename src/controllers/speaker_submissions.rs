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
            double_option, multi_line_opt, present, single_line, single_line_present, ValidJson,
            ValidQuery,
        },
    },
    models::attendee_application_answers::IntakeAnswerInput,
    services::{
        http_rate_limit::{self, RateLimitScope},
        speaker_submissions::{
            self, MySubmissionsFilter, NewProposalInput, SpeakerResourcesPatch, UpdateProposalInput,
        },
        submission_files::{self, InitUploadInput},
    },
    views::{
        common::{rfc3339, ListResponse},
        speaker_submissions::{
            DownloadUrlView, InitUploadView, SpeakerSubmissionView, SubmissionFileView,
            UploadTargetView,
        },
    },
};

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct CreateSubmissionParams {
    #[serde(deserialize_with = "single_line")]
    #[validate(length(
        min = 3,
        max = 200,
        message = "The proposal title must be between 3 and 200 characters."
    ))]
    pub topic_title: String,
    #[serde(default, deserialize_with = "multi_line_opt")]
    #[validate(length(
        max = 5000,
        message = "The description must not exceed 5,000 characters."
    ))]
    pub topic_description: Option<String>,
    #[serde(default, deserialize_with = "multi_line_opt")]
    #[validate(length(
        max = 2000,
        message = "The biography must not exceed 2,000 characters."
    ))]
    pub speaker_bio: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    #[validate(range(
        min = 5,
        max = 480,
        message = "The duration must be between 5 and 480 minutes."
    ))]
    pub estimated_duration_minutes: Option<i32>,
    #[serde(default, deserialize_with = "multi_line_opt")]
    #[validate(length(
        max = 2000,
        message = "The note to organizers must not exceed 2,000 characters."
    ))]
    pub notes_to_admin: Option<String>,
    /// Submit an attendee application in parallel with this speaker proposal.
    #[serde(default)]
    pub apply_as_attendee: Option<bool>,
    #[serde(default)]
    pub attendee_reason: Option<String>,
    #[serde(default)]
    pub attendee_answers: Vec<IntakeAnswerInput>,
    /// Wave 1 Feature 2: speaker opt-in for post-start attendee slide sharing.
    #[serde(default)]
    pub speaker_share_slides: Option<bool>,
    /// Phase 4 P4-F02: optional post-event public download opt-in.
    #[serde(default)]
    pub speaker_allow_public_slides: Option<bool>,
    /// Wave 3 Finding 18: persist `speaker_bio` onto `users.default_speaker_bio` atomically.
    #[serde(default)]
    pub save_as_default_bio: Option<bool>,
    #[serde(default)]
    pub topic_request_id: Option<uuid::Uuid>,
}

#[derive(Debug, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateSubmissionParams {
    #[serde(default, deserialize_with = "single_line_present")]
    #[validate(length(
        min = 3,
        max = 200,
        message = "The proposal title must be between 3 and 200 characters."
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
    /// Wave 1 Feature 2: speaker opt-in for post-start attendee slide sharing.
    #[serde(default)]
    pub speaker_share_slides: Option<bool>,
    /// Phase 4 P4-F02: optional post-event public download opt-in.
    #[serde(default)]
    pub speaker_allow_public_slides: Option<bool>,
}

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateSlideSharingParams {
    #[serde(default, deserialize_with = "present")]
    pub speaker_share_slides: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub speaker_allow_public_slides: Option<bool>,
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

// API-21 reports invalid attendee fields as 422, using the shared validation response body.
fn create_submission_error(error: AppError) -> loco_rs::Error {
    let invalid_attendee = matches!(
        &error,
        AppError::ValidationFailed(fields) if fields.as_object().is_some_and(|fields|
            fields.keys().any(|field| field == "attendee_reason" || field.starts_with("attendee_answers."))
        )
    );
    match (loco_rs::Error::from(error), invalid_attendee) {
        (loco_rs::Error::CustomError(_, mut detail), true) => {
            if detail
                .errors
                .as_ref()
                .and_then(|fields| fields.pointer("/attendee_reason/0/code"))
                .and_then(serde_json::Value::as_str)
                == Some("required")
            {
                detail.description = Some(
                    "An attendance reason is required. Reload this page to enter one, then submit again."
                        .into(),
                );
            }
            loco_rs::Error::CustomError(StatusCode::UNPROCESSABLE_ENTITY, detail)
        }
        (error, _) => error,
    }
}

/// `POST /api/v1/events/{event_id}/speaker-submissions` (API-21).
#[debug_handler]
async fn create(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(event_id): Path<String>,
    ValidJson(params): ValidJson<CreateSubmissionParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    let (submission, participation, event, attendee_result) =
        speaker_submissions::submit_proposal_with_attendee_answers(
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
                apply_as_attendee: params.apply_as_attendee,
                attendee_reason: params.attendee_reason,
                speaker_share_slides: params.speaker_share_slides,
                speaker_allow_public_slides: params.speaker_allow_public_slides,
                save_as_default_bio: params.save_as_default_bio,
                topic_request_id: params.topic_request_id,
            },
            &params.attendee_answers,
        )
        .await
        .map_err(create_submission_error)?;

    let view = SpeakerSubmissionView::new(&submission, &participation, &event)
        .with_attendee_application_result(Some(attendee_result));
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
    format::json(ListResponse::from_page(page, |(sub, part, event)| {
        let active_file = files_map.get(&sub.id);
        SpeakerSubmissionView::new(&sub, &part, &event).with_file(active_file)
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
    format::json(SpeakerSubmissionView::new(&sub, &part, &event).with_file(active_file.as_ref()))
}

/// `PATCH /api/v1/me/speaker-submissions/{id}` (API-24).
#[debug_handler]
async fn update(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateSubmissionParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    if let Some(Some(desc)) = &params.topic_description {
        if desc.chars().count() > 5000 {
            return Err(AppError::validation(
                "topic_description",
                "too_long",
                "The description must not exceed 5,000 characters.",
            )
            .into());
        }
    }
    if let Some(Some(bio)) = &params.speaker_bio {
        if bio.chars().count() > 2000 {
            return Err(AppError::validation(
                "speaker_bio",
                "too_long",
                "The biography must not exceed 2,000 characters.",
            )
            .into());
        }
    }
    if let Some(Some(dur)) = params.estimated_duration_minutes {
        if !(5..=480).contains(&dur) {
            return Err(AppError::validation(
                "estimated_duration_minutes",
                "out_of_range",
                "The duration must be between 5 and 480 minutes.",
            )
            .into());
        }
    }
    if let Some(Some(notes)) = &params.notes_to_admin {
        if notes.chars().count() > 2000 {
            return Err(AppError::validation(
                "notes_to_admin",
                "too_long",
                "The note to organizers must not exceed 2,000 characters.",
            )
            .into());
        }
    }

    let (sub, part, event) = speaker_submissions::edit_pending_proposal(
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
            speaker_share_slides: params.speaker_share_slides,
            speaker_allow_public_slides: params.speaker_allow_public_slides,
        },
    )
    .await?;

    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    format::json(SpeakerSubmissionView::new(&sub, &part, &event).with_file(active_file.as_ref()))
}

/// `PATCH /api/v1/me/speaker-submissions/{id}/slide-sharing` (API-74).
#[debug_handler]
async fn update_slide_sharing(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateSlideSharingParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    let (sub, part, event) = speaker_submissions::update_owner_slide_sharing(
        &ctx,
        &current.actor,
        &id,
        params.speaker_share_slides,
        params.speaker_allow_public_slides,
    )
    .await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    format::json(SpeakerSubmissionView::new(&sub, &part, &event).with_file(active_file.as_ref()))
}

/// `PATCH /api/v1/me/speaker-submissions/{id}/resources` (`API-129`).
#[debug_handler]
async fn update_resources(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<UpdateResourcesParams>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    let (sub, part, event) = speaker_submissions::update_owner_resources(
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
    format::json(SpeakerSubmissionView::new(&sub, &part, &event).with_file(active_file.as_ref()))
}

#[debug_handler]
async fn withdraw(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    let (sub, part, event) =
        speaker_submissions::withdraw_proposal(&ctx, &current.actor, &id).await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    format::json(SpeakerSubmissionView::new(&sub, &part, &event).with_file(active_file.as_ref()))
}

/// `POST /api/v1/me/speaker-submissions/{id}/resubmit` (`API-100`).
#[debug_handler]
async fn resubmit(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    if let Some(resp) = http_rate_limit::check_user_scope(
        &ctx,
        current.actor.id,
        RateLimitScope::RegistrationsAndSubmissions,
    )
    .await?
    {
        return Ok(resp);
    }
    let (sub, part, event) =
        speaker_submissions::resubmit_proposal(&ctx, &current.actor, &id).await?;
    let active_file = speaker_submissions::load_active_file(&ctx, sub.id).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(SpeakerSubmissionView::new(&sub, &part, &event).with_file(active_file.as_ref()))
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
        .add("/{id}/co-speakers", get(list_co_speakers))
        .add("/{id}/co-speakers", post(invite_co_speaker))
        .add(
            "/{id}/co-speakers/{invite_id}",
            axum::routing::delete(revoke_co_speaker),
        )
}

#[derive(Debug, Deserialize, validator::Validate)]
#[serde(deny_unknown_fields)]
pub struct InviteCoSpeakerParams {
    #[serde(deserialize_with = "crate::extractors::valid_json::single_line")]
    pub email: String,
}

#[derive(Debug, Default, Deserialize, validator::Validate)]
#[serde(deny_unknown_fields)]
pub struct AcceptCoSpeakerParams {
    #[serde(
        default,
        deserialize_with = "crate::extractors::valid_json::multi_line_opt"
    )]
    pub speaker_bio: Option<String>,
}

/// `GET /api/v1/me/speaker-submissions/{id}/co-speakers`.
#[debug_handler]
async fn list_co_speakers(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let rows = crate::services::speaker_submissions::co_speakers::list_for_submission(
        &ctx,
        &current.actor,
        &id,
    )
    .await?;
    let views: Vec<crate::views::speaker_submissions::CoSpeakerInviteView> = rows
        .iter()
        .map(crate::views::speaker_submissions::CoSpeakerInviteView::from_row)
        .collect();
    format::render()
        .header("Cache-Control", "no-store")
        .json(serde_json::json!({ "data": views }))
}

/// `POST /api/v1/me/speaker-submissions/{id}/co-speakers`.
#[debug_handler]
async fn invite_co_speaker(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<InviteCoSpeakerParams>,
) -> Result<Response> {
    let row = crate::services::speaker_submissions::co_speakers::invite(
        &ctx,
        &current.actor,
        &id,
        &params.email,
    )
    .await?;
    format::render()
        .status(axum::http::StatusCode::CREATED)
        .header("Cache-Control", "no-store")
        .json(crate::views::speaker_submissions::CoSpeakerInviteView::from_row(&row))
}

/// `DELETE /api/v1/me/speaker-submissions/{id}/co-speakers/{invite_id}`.
#[debug_handler]
async fn revoke_co_speaker(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path((id, invite_id)): Path<(String, String)>,
) -> Result<Response> {
    crate::services::speaker_submissions::co_speakers::revoke(
        &ctx,
        &current.actor,
        &id,
        &invite_id,
    )
    .await?;
    format::render()
        .status(axum::http::StatusCode::NO_CONTENT)
        .header("Cache-Control", "no-store")
        .empty()
}

/// `GET /api/v1/me/co-speaker-invitations`.
#[debug_handler]
async fn list_my_invitations(
    State(ctx): State<AppContext>,
    current: CurrentUser,
) -> Result<Response> {
    let rows =
        crate::services::speaker_submissions::co_speakers::list_mine(&ctx, &current.actor).await?;
    let views: Vec<crate::views::speaker_submissions::MyCoSpeakerInvitationView> = rows
        .iter()
        .map(crate::views::speaker_submissions::MyCoSpeakerInvitationView::from_row)
        .collect();
    format::render()
        .header("Cache-Control", "no-store")
        .json(serde_json::json!({ "data": views }))
}

/// `POST /api/v1/me/co-speaker-invitations/{id}/accept`.
#[debug_handler]
async fn accept_co_speaker_invitation(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
    ValidJson(params): ValidJson<AcceptCoSpeakerParams>,
) -> Result<Response> {
    let row = crate::services::speaker_submissions::co_speakers::accept(
        &ctx,
        &current.actor,
        &id,
        params.speaker_bio,
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(crate::views::speaker_submissions::MyCoSpeakerInvitationView::from_row(&row))
}

/// `POST /api/v1/me/co-speaker-invitations/{id}/decline`.
#[debug_handler]
async fn decline_co_speaker_invitation(
    State(ctx): State<AppContext>,
    current: CurrentUser,
    Path(id): Path<String>,
) -> Result<Response> {
    let row = crate::services::speaker_submissions::co_speakers::decline(&ctx, &current.actor, &id)
        .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(crate::views::speaker_submissions::MyCoSpeakerInvitationView::from_row(&row))
}

/// Routes under `/api/v1/me/co-speaker-invitations` (`Finding 31`).
pub fn co_speaker_routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/me/co-speaker-invitations")
        .add("", get(list_my_invitations))
        .add("/{id}/accept", post(accept_co_speaker_invitation))
        .add("/{id}/decline", post(decline_co_speaker_invitation))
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
