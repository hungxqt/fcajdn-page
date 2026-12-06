//! Organizer longitudinal & cross-domain analytics overview (`P4-F05`).

use loco_rs::app::AppContext;
use uuid::Uuid;

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    services::{
        analytics::{
            cohorts, domains, resolve_series_db_id, AdminAnalyticsQueryOptions,
            ReportingGranularity,
        },
        attribution::load_attribution_summary_scoped,
    },
    settings::AppSettings,
    views::admin_analytics::AdminAnalyticsOverviewView,
};

pub async fn overview(
    ctx: &AppContext,
    actor: &Actor,
    months: Option<i32>,
    series_pid: Option<Uuid>,
) -> Result<AdminAnalyticsOverviewView, AppError> {
    overview_with_options(
        ctx,
        actor,
        AdminAnalyticsQueryOptions {
            months,
            all_time: false,
            granularity: ReportingGranularity::Monthly,
            series_id: series_pid,
        },
    )
    .await
}

pub async fn overview_with_options(
    ctx: &AppContext,
    actor: &Actor,
    options: AdminAnalyticsQueryOptions,
) -> Result<AdminAnalyticsOverviewView, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }

    let settings = AppSettings::get(ctx)?;
    let reporting_timezone = settings.community_impact.reporting_timezone.clone();
    let series_db_id = resolve_series_db_id(ctx, options.series_id).await?;
    let effective_months = options.effective_months();
    let flags = domains::load_all_table_flags(&ctx.db).await?;

    let (cohorts_vec, core, speakers, volunteers, attribution_summary) = tokio::try_join!(
        cohorts::load_cohort_timeline(
            &ctx.db,
            effective_months,
            series_db_id,
            options.granularity,
            &reporting_timezone
        ),
        domains::load_core_domain_snapshot(&ctx.db, effective_months, series_db_id),
        domains::load_speaker_domain(&ctx.db, effective_months, series_db_id),
        domains::load_volunteer_domain(&ctx.db, effective_months, series_db_id, &flags),
        load_attribution_summary_scoped(&ctx.db, effective_months, series_db_id, None),
    )?;

    let (resources, topics, engagement, attribution_channels, series, tags) = tokio::try_join!(
        domains::load_resource_domain(&ctx.db, effective_months, series_db_id, &flags, 0),
        domains::load_topic_domain(&ctx.db, effective_months, &flags),
        domains::load_engagement_domain(&ctx.db, effective_months, series_db_id, &flags),
        domains::load_attribution_channels(&ctx.db, effective_months, series_db_id, &flags),
        domains::load_series_breakdown(&ctx.db, effective_months, series_db_id),
        domains::load_tag_breakdown(&ctx.db, effective_months, series_db_id),
    )?;

    Ok(AdminAnalyticsOverviewView {
        granularity: options.granularity.as_str().to_string(),
        timezone: reporting_timezone,
        all_time: options.all_time,
        kpis: core.kpis,
        cohorts: cohorts_vec,
        funnel: core.funnel,
        series_breakdown: series.admin,
        topic_tags_breakdown: tags.admin,
        attribution_summary,
        speakers: speakers.admin,
        volunteers: volunteers.admin,
        resources: resources.admin,
        topics: topics.admin,
        engagement,
        attribution_channels,
        ops_friction: core.ops_friction,
    })
}
