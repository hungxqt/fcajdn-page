//! Strictly PII-free public community impact projection (`P4-F05`).

use chrono::{SecondsFormat, Utc};
use loco_rs::app::AppContext;

use crate::{
    errors::AppError,
    services::analytics::{cohorts, domains, ImpactWindow, ReportingGranularity},
    views::community_impact::{
        PublicCommunityImpactView, PublicImpactHeadlineView, PublicImpactPeriodPointView,
    },
};

pub const PUBLIC_RESOURCE_ACCESS_MIN_THRESHOLD: i64 = 10;

pub async fn build_public_community_impact(
    ctx: &AppContext,
    window: ImpactWindow,
    granularity: ReportingGranularity,
    reporting_timezone: &str,
    min_feedback_responses: i64,
) -> Result<PublicCommunityImpactView, AppError> {
    let months_opt = window.months_back();
    let flags = domains::load_all_table_flags(&ctx.db).await?;

    let (timeline_rows, core, speakers, volunteers) = tokio::try_join!(
        cohorts::load_cohort_timeline(&ctx.db, months_opt, None, granularity, reporting_timezone),
        domains::load_core_domain_snapshot(&ctx.db, months_opt, None),
        domains::load_speaker_domain(&ctx.db, months_opt, None),
        domains::load_volunteer_domain(&ctx.db, months_opt, None, &flags),
    )?;

    let (resources, topics, engagement, series, tags) = tokio::try_join!(
        domains::load_resource_domain(
            &ctx.db,
            months_opt,
            None,
            &flags,
            PUBLIC_RESOURCE_ACCESS_MIN_THRESHOLD
        ),
        domains::load_topic_domain(&ctx.db, months_opt, &flags),
        domains::load_engagement_domain(&ctx.db, months_opt, None, &flags),
        domains::load_series_breakdown(&ctx.db, months_opt, None),
        domains::load_tag_breakdown(&ctx.db, months_opt, None),
    )?;

    let public_rating = if core.feedback_response_count >= min_feedback_responses {
        core.kpis.avg_feedback_rating
    } else {
        None
    };

    let timeline = timeline_rows
        .into_iter()
        .map(|row| PublicImpactPeriodPointView {
            period_key: row.period_key,
            events_count: row.events_count,
            unique_participants: row.unique_attendees,
            new_participants: row.new_attendees,
            returning_participants: row.returning_attendees,
            knowledge_sharing_hours: row.knowledge_sharing_hours,
        })
        .collect();

    Ok(PublicCommunityImpactView {
        generated_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        window: window.as_str().to_string(),
        granularity: granularity.as_str().to_string(),
        timezone: reporting_timezone.to_string(),
        headline: PublicImpactHeadlineView {
            total_community_members: core.kpis.total_community_members,
            active_community_members: core.kpis.active_community_members,
            unique_participants: core.kpis.unique_participants,
            completed_events: core.kpis.completed_events,
            upcoming_events: core.upcoming_events,
            events_per_month: core.kpis.events_per_month,
            knowledge_sharing_hours: core.kpis.knowledge_sharing_hours,
            participant_learning_hours: core.kpis.participant_learning_hours,
            retention_rate_pct: core.kpis.retention_rate_pct,
            total_qa_questions: engagement.total_qa_questions,
            total_reactions: engagement.total_reactions,
            total_poll_votes: engagement.total_poll_votes,
            avg_feedback_rating: public_rating,
            feedback_response_count: core.feedback_response_count,
        },
        timeline,
        speakers: speakers.public,
        volunteers: volunteers.public,
        resources: resources.public,
        topics: topics.public,
        series_highlights: series.public,
        top_tags: tags.public,
    })
}
