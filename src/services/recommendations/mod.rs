//! Personalized Event Recommendations service (`P4-F06`).

pub mod scoring;
pub mod signals;

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::app::AppContext;

use crate::{
    errors::AppError,
    models::{
        _entities::{events, users},
        event_banners, event_series,
    },
    views::{
        event_series::EventSeriesSummaryView,
        events::EventSummaryView,
        recommendations::{EventRecommendationsResponse, RecommendedEventItemView},
    },
};

use self::scoring::score_candidates;

pub const DEFAULT_RECOMMENDATIONS_LIMIT: usize = 6;
pub const MAX_RECOMMENDATIONS_LIMIT: usize = 12;

/// Return up to `limit` upcoming events ranked for the viewer (`P4-F06`).
///
/// - Guest viewers receive `mode = popular_fallback` ranked deterministically.
/// - Signed-in viewers with `personalization_enabled == false` skip all personal
///   preference/history queries and receive chronological upcoming events with `mode = opted_out`.
///
/// # Errors
/// Propagates database query errors.
pub async fn list_recommended_events(
    ctx: &AppContext,
    viewer: Option<&users::Model>,
    limit: usize,
    exclude_full: bool,
) -> Result<EventRecommendationsResponse, AppError> {
    let clamped_limit = limit.clamp(1, MAX_RECOMMENDATIONS_LIMIT);
    let now = Utc::now();

    let (events, candidates, viewer_signals) =
        signals::load_recommendation_inputs(&ctx.db, viewer, now).await?;

    let scored = score_candidates(
        &candidates,
        viewer_signals.as_ref(),
        now,
        clamped_limit,
        exclude_full,
    );

    if scored.items.is_empty() {
        return Ok(EventRecommendationsResponse {
            mode: scored.mode,
            personalization_enabled: scored.personalization_enabled,
            has_profile_interests: scored.has_profile_interests,
            data: Vec::new(),
        });
    }

    let selected_ids: Vec<i64> = scored.items.iter().map(|i| i.event_id).collect();
    let event_by_id: HashMap<i64, events::Model> = events.into_iter().map(|e| (e.id, e)).collect();
    let series_ids: Vec<i64> = selected_ids
        .iter()
        .filter_map(|id| event_by_id.get(id).and_then(|e| e.series_id))
        .collect();

    let banners = event_banners::Model::find_active_for_events(&ctx.db, &selected_ids).await?;
    let series_map = event_series::Model::find_map_by_ids(&ctx.db, &series_ids).await?;

    let data = scored
        .items
        .into_iter()
        .filter_map(|item| {
            let model = event_by_id.get(&item.event_id)?;
            let banner = banners.get(&model.id);
            let series = model
                .series_id
                .and_then(|sid| series_map.get(&sid))
                .map(EventSeriesSummaryView::from_model);
            Some(RecommendedEventItemView {
                event: EventSummaryView::new(model)
                    .with_banner(banner)
                    .with_series(series),
                reasons: item.reasons,
            })
        })
        .collect();

    Ok(EventRecommendationsResponse {
        mode: scored.mode,
        personalization_enabled: scored.personalization_enabled,
        has_profile_interests: scored.has_profile_interests,
        data,
    })
}
