//! Admin event feedback summary & paginated moderation endpoints (`API-82`, `API-83`, Plan 5):
//! - `GET /api/v1/admin/events/{event_id}/feedback-summary` (`API-82`)
//! - `GET /api/v1/admin/events/{event_id}/feedback` (`API-83`)

use loco_rs::prelude::{
    debug_handler, format, get, AppContext, Path, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    authz::Role,
    extractors::{current_user::StaffOrAdmin, listing::lenient_u64, valid_json::ValidQuery},
    services::feedback::{self, AdminFeedbackListParams, ADMIN_FEEDBACK_DEFAULT_PAGE_SIZE},
    views::{
        common::ListResponse,
        feedback::{
            feedback_speaker_profile_ids, AdminEventFeedbackSummaryView, AdminFeedbackItemView,
        },
        tickets::with_no_store,
    },
};

const fn default_page() -> u64 {
    1
}

const fn default_feedback_page_size() -> u64 {
    ADMIN_FEEDBACK_DEFAULT_PAGE_SIZE
}

#[derive(Debug, Deserialize, Validate)]
pub struct AdminEventFeedbackQuery {
    pub scope: Option<String>,
    pub submission_id: Option<String>,
    pub rating: Option<String>,
    #[serde(default = "default_page", deserialize_with = "lenient_u64")]
    #[validate(range(
        min = 1,
        max = 1_000_000,
        message = "page must be between 1 and 1000000."
    ))]
    pub page: u64,
    #[serde(
        default = "default_feedback_page_size",
        deserialize_with = "lenient_u64"
    )]
    #[validate(range(min = 1, max = 100, message = "page_size must be between 1 and 100."))]
    pub page_size: u64,
}

/// `GET /api/v1/admin/events/{event_id}/feedback-summary` (`API-82`).
#[debug_handler]
async fn summary(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
) -> Result<Response> {
    let summary = feedback::admin_event_feedback_summary(&ctx, &admin.actor, &event_id).await?;
    let mut view = AdminEventFeedbackSummaryView::from(summary);
    let profile_ids = feedback_speaker_profile_ids(
        &ctx.db,
        admin.actor.role == Role::Admin,
        view.sessions
            .iter()
            .map(|session| session.submission_id)
            .collect(),
    )
    .await?;
    for session in &mut view.sessions {
        session.speaker_profile_id = profile_ids.get(&session.submission_id).copied();
    }
    format::json(view)
}

/// `GET /api/v1/admin/events/{event_id}/feedback` (`API-83`).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    StaffOrAdmin(admin): StaffOrAdmin,
    Path(event_id): Path<String>,
    ValidQuery(query): ValidQuery<AdminEventFeedbackQuery>,
) -> Result<Response> {
    let page = feedback::admin_list_event_feedback(
        &ctx,
        &admin.actor,
        &event_id,
        AdminFeedbackListParams {
            scope: query.scope.as_deref(),
            submission_id: query.submission_id.as_deref(),
            rating: query.rating.as_deref(),
            page: query.page,
            page_size: query.page_size,
        },
    )
    .await?;
    let mut view = ListResponse::from_page(page, AdminFeedbackItemView::from_row);
    let submissions = view
        .data
        .iter_mut()
        .filter_map(|item| item.submission.as_mut())
        .collect::<Vec<_>>();
    let profile_ids = feedback_speaker_profile_ids(
        &ctx.db,
        admin.actor.role == Role::Admin,
        submissions.iter().map(|submission| submission.id).collect(),
    )
    .await?;
    for submission in submissions {
        submission.speaker_profile_id = profile_ids.get(&submission.id).copied();
    }
    format::json(view)
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/events")
        .add(
            "/{event_id}/feedback-summary",
            get(summary).layer(axum::middleware::map_response(with_no_store)),
        )
        .add(
            "/{event_id}/feedback",
            get(index).layer(axum::middleware::map_response(with_no_store)),
        )
}
