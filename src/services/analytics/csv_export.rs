//! Formula-safe RFC-4180 analytics CSV exporter (`P4-F05`).

use loco_rs::app::AppContext;
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    services::analytics::{organizer, AdminAnalyticsQueryOptions},
    views::{admin_analytics::AdminAnalyticsOverviewView, roster_csv::format_csv_cell},
};

fn push_csv_row(out: &mut String, cols: &[&str]) {
    for (idx, col) in cols.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&format_csv_cell(col));
    }
    out.push('\n');
}

#[must_use]
pub fn render_overview_csv(report: &AdminAnalyticsOverviewView) -> String {
    let mut out = String::from("\u{FEFF}");
    push_csv_row(
        &mut out,
        &[
            "section",
            "period_or_key",
            "metric_or_label",
            "value_primary",
            "value_secondary",
            "notes",
        ],
    );

    let k = &report.kpis;
    let avg_rating = k
        .avg_feedback_rating
        .map_or_else(|| "n/a".to_string(), |r| format!("{r:.2}"));
    let latency = report
        .ops_friction
        .median_approval_latency_hours
        .map_or_else(|| "n/a".to_string(), |h| format!("{h:.2}h"));

    let kpi_rows: [(&str, String, String, &str); 26] = [
        (
            "metadata",
            report.granularity.clone(),
            report.timezone.clone(),
            if report.all_time {
                "all_time"
            } else {
                "windowed"
            },
        ),
        (
            "total_events",
            k.total_events.to_string(),
            k.completed_events.to_string(),
            "published + completed",
        ),
        (
            "draft_and_cancelled_events",
            k.draft_events.to_string(),
            k.cancelled_events.to_string(),
            "excluded from KPI denominators",
        ),
        (
            "community_members",
            k.total_community_members.to_string(),
            k.active_community_members.to_string(),
            "total active vs verified active",
        ),
        (
            "accounts_all_statuses",
            k.total_accounts_all_statuses.to_string(),
            String::new(),
            "all user accounts",
        ),
        (
            "unique_participants",
            k.unique_participants.to_string(),
            k.repeat_attendee_count.to_string(),
            "window unique vs window repeat",
        ),
        (
            "total_registrations",
            k.total_registrations.to_string(),
            format!("{:.1}%", k.overall_check_in_rate_pct),
            "registrations & check-in rate",
        ),
        (
            "total_check_ins",
            k.total_check_ins.to_string(),
            format!("{:.1}%", k.overall_check_in_rate_pct),
            "verified attendance",
        ),
        (
            "retention_rate_pct",
            format!("{:.1}%", k.retention_rate_pct),
            format!("{:.1}%", k.lifetime_return_rate_pct),
            "window repeat vs lifetime return",
        ),
        (
            "tracked_conversion_rate_pct",
            format!("{:.1}%", k.tracked_conversion_rate_pct),
            format!("{:.1}%", k.no_show_rate_pct),
            "tracked events check-in vs no-show",
        ),
        (
            "knowledge_sharing_hours",
            format!("{:.2}", k.knowledge_sharing_hours),
            format!("{:.2}", k.participant_learning_hours),
            "speaker talk hours vs participant learning hours",
        ),
        (
            "events_per_month",
            format!("{:.2}", k.events_per_month),
            k.tracked_events_count.to_string(),
            "cadence & tracked completed events",
        ),
        (
            "reconfirmation_confirmed_rate_pct",
            format!("{:.1}%", k.reconfirmation_confirmed_rate_pct),
            k.seats_released_via_reconfirmation.to_string(),
            "confirmed rate & seats released",
        ),
        (
            "speaker_submissions",
            k.total_speaker_submissions.to_string(),
            k.approved_speaker_submissions.to_string(),
            "total vs approved",
        ),
        (
            "speaker_cohort",
            report.speakers.unique_approved_speakers.to_string(),
            report.speakers.first_time_speakers.to_string(),
            "unique approved vs first-time",
        ),
        (
            "speaker_repeat_and_co_speakers",
            report.speakers.repeat_speakers.to_string(),
            report.speakers.co_speakers_approved.to_string(),
            "repeat speakers vs approved co-speakers",
        ),
        (
            "volunteer_shifts_and_hours",
            report.volunteers.completed_assignments.to_string(),
            format!("{:.2}", report.volunteers.volunteer_hours),
            "completed shifts & volunteer hours",
        ),
        (
            "volunteer_fill_and_completion",
            format!("{:.1}%", report.volunteers.role_fill_rate_pct),
            format!("{:.1}%", report.volunteers.completion_rate_pct),
            "role fill vs completion",
        ),
        (
            "resources_federated_and_accesses",
            report.resources.total_federated_resources.to_string(),
            report.resources.total_resource_accesses.to_string(),
            "federated items & total accesses",
        ),
        (
            "topic_requests_and_delivered",
            report.topics.total_requests.to_string(),
            report.topics.delivered_requests.to_string(),
            "active topic requests vs delivered",
        ),
        (
            "topic_votes_and_rate",
            report.topics.total_votes.to_string(),
            format!("{:.1}%", report.topics.delivery_rate_pct),
            "votes & delivery rate",
        ),
        (
            "engagement_qa_and_polls",
            report.engagement.total_qa_questions.to_string(),
            report.engagement.total_poll_votes.to_string(),
            "Q&A questions & poll votes",
        ),
        (
            "engagement_reactions_and_photos",
            report.engagement.total_reactions.to_string(),
            report.engagement.total_photos.to_string(),
            "reactions & ready photos",
        ),
        (
            "avg_feedback_rating",
            avg_rating,
            report.engagement.total_feedback_responses.to_string(),
            "mean score & response count",
        ),
        (
            "ops_pending_and_cancelled",
            report.ops_friction.pending_applications_count.to_string(),
            report
                .ops_friction
                .cancelled_registrations_count
                .to_string(),
            "pending apps vs cancelled RSVPs",
        ),
        (
            "ops_median_approval_latency",
            latency,
            report.ops_friction.no_show_count.to_string(),
            "median approval hours & no-shows",
        ),
    ];

    for (key, primary, secondary, note) in kpi_rows {
        push_csv_row(&mut out, &["kpi", key, key, &primary, &secondary, note]);
    }

    for c in &report.cohorts {
        push_csv_row(
            &mut out,
            &[
                "cohort",
                &c.period_key,
                &format!("events:{}", c.events_count),
                &c.unique_attendees.to_string(),
                &format!("new:{}|ret:{}", c.new_attendees, c.returning_attendees),
                &format!(
                    "regs:{}|checkins:{}|hours:{:.2}",
                    c.registrations_count, c.check_ins_count, c.knowledge_sharing_hours
                ),
            ],
        );
    }

    for s in &report.series_breakdown {
        push_csv_row(
            &mut out,
            &[
                "series",
                &s.slug,
                &s.title,
                &s.total_registered.to_string(),
                &s.total_checked_in.to_string(),
                &format!("{:.1}%", s.check_in_rate_pct),
            ],
        );
    }

    for t in &report.topic_tags_breakdown {
        push_csv_row(
            &mut out,
            &[
                "tag",
                &t.tag,
                &format!("events:{}", t.events_count),
                &t.total_registered.to_string(),
                &t.total_checked_in.to_string(),
                "",
            ],
        );
    }

    for ch in &report.attribution_channels {
        push_csv_row(
            &mut out,
            &[
                "attribution",
                &ch.source,
                &ch.registrations_count.to_string(),
                &ch.check_ins_count.to_string(),
                &format!("{:.1}%", ch.check_in_rate_pct),
                &format!("share:{:.1}%", ch.share_of_registrations_pct),
            ],
        );
    }

    for row in &report.attribution_summary.by_channel {
        push_csv_row(
            &mut out,
            &[
                "attribution_channel",
                &row.source_channel,
                &row.applied_count.to_string(),
                &row.confirmed_count.to_string(),
                &row.checked_in_count.to_string(),
                &format!(
                    "{:.1}% / {:.1}%",
                    row.confirm_rate_pct, row.show_up_rate_pct
                ),
            ],
        );
    }

    for row in &report.attribution_summary.top_sources {
        push_csv_row(
            &mut out,
            &[
                "attribution_source",
                &row.source_key,
                &row.applied_count.to_string(),
                &row.confirmed_count.to_string(),
                &row.checked_in_count.to_string(),
                &row.source_channel,
            ],
        );
    }

    for row in &report.attribution_summary.top_campaigns {
        push_csv_row(
            &mut out,
            &[
                "attribution_campaign",
                &format!("{}:{}", row.utm_source, row.utm_campaign),
                &row.applied_count.to_string(),
                &row.confirmed_count.to_string(),
                &row.checked_in_count.to_string(),
                "",
            ],
        );
    }

    for tp in &report.topics.top_topics {
        push_csv_row(
            &mut out,
            &[
                "topic_demand",
                &tp.status,
                &tp.title,
                &tp.votes_count.to_string(),
                if tp.is_delivered { "delivered" } else { "open" },
                "",
            ],
        );
    }

    out
}

pub async fn overview_csv(
    ctx: &AppContext,
    actor: &Actor,
    months: Option<i32>,
    series_pid: Option<Uuid>,
) -> Result<String, AppError> {
    let report = organizer::overview(ctx, actor, months, series_pid).await?;
    Ok(render_overview_csv(&report))
}

pub async fn overview_csv_with_options(
    ctx: &AppContext,
    actor: &Actor,
    options: AdminAnalyticsQueryOptions,
) -> Result<String, AppError> {
    let report = organizer::overview_with_options(ctx, actor, options).await?;
    Ok(render_overview_csv(&report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::{
        admin_analytics::{
            AdminAttributionChannelView, AdminEngagementAnalyticsView, AdminOpsFrictionView,
            AdminResourceAnalyticsView, AdminSpeakerAnalyticsView, AdminTopicAnalyticsView,
            AdminVolunteerAnalyticsView, AnalyticsCohortPointView, AnalyticsFunnelView,
            AnalyticsKpiSummaryView, AnalyticsSeriesPerformanceView, AnalyticsTagPerformanceView,
        },
        attribution::AttributionSummaryView,
    };

    #[test]
    fn overview_csv_neutralizes_formula_prefixes_with_utf8_bom() {
        let report = AdminAnalyticsOverviewView {
            granularity: "monthly".to_string(),
            timezone: "Asia/Ho_Chi_Minh".to_string(),
            all_time: false,
            kpis: AnalyticsKpiSummaryView {
                total_events: 1,
                published_events: 0,
                completed_events: 1,
                draft_events: 0,
                cancelled_events: 0,
                total_registrations: 10,
                total_check_ins: 8,
                overall_check_in_rate_pct: 80.0,
                total_speaker_submissions: 2,
                approved_speaker_submissions: 1,
                repeat_attendee_count: 2,
                retention_rate_pct: 25.0,
                total_qa_questions: 3,
                avg_feedback_rating: Some(4.8),
                total_community_members: 50,
                total_accounts_all_statuses: 52,
                active_community_members: 48,
                unique_participants: 8,
                window_repeat_rate_pct: 25.0,
                lifetime_return_rate_pct: 50.0,
                events_per_month: 0.5,
                tracked_events_count: 1,
                tracked_conversion_rate_pct: 80.0,
                no_show_rate_pct: 20.0,
                knowledge_sharing_hours: 1.5,
                participant_learning_hours: 12.0,
                reconfirmation_confirmed_rate_pct: 100.0,
                seats_released_via_reconfirmation: 0,
            },
            cohorts: vec![AnalyticsCohortPointView {
                month: "2026-11".to_string(),
                period_key: "2026-11".to_string(),
                events_count: 1,
                unique_attendees: 8,
                new_attendees: 6,
                returning_attendees: 2,
                registrations_count: 10,
                check_ins_count: 8,
                knowledge_sharing_hours: 1.5,
            }],
            funnel: AnalyticsFunnelView {
                attendee_applied: 10,
                attendee_approved: 10,
                attendee_checked_in: 8,
                speaker_applied: 2,
                speaker_approved: 1,
                feedback_submitted: 5,
            },
            series_breakdown: vec![AnalyticsSeriesPerformanceView {
                id: Uuid::nil(),
                slug: "bad-series".to_string(),
                title: "=HYPERLINK(\"http://evil.example\")".to_string(),
                events_count: 1,
                total_registered: 10,
                total_checked_in: 8,
                check_in_rate_pct: 80.0,
            }],
            topic_tags_breakdown: vec![AnalyticsTagPerformanceView {
                tag: "+cmd|'/C calc'".to_string(),
                events_count: 1,
                total_registered: 10,
                total_checked_in: 8,
            }],
            attribution_summary: AttributionSummaryView::default(),
            speakers: AdminSpeakerAnalyticsView {
                total_submissions: 2,
                approved_submissions: 1,
                rejected_submissions: 0,
                pending_submissions: 1,
                approval_rate_pct: 50.0,
                unique_approved_speakers: 1,
                first_time_speakers: 1,
                repeat_speakers: 0,
                co_speakers_approved: 0,
                submissions_with_slides: 1,
                submissions_with_recording: 1,
                submissions_with_repo: 1,
            },
            volunteers: AdminVolunteerAnalyticsView {
                total_roles: 1,
                total_capacity: 4,
                approved_assignments: 2,
                completed_assignments: 2,
                no_show_assignments: 0,
                unique_volunteers: 2,
                role_fill_rate_pct: 50.0,
                completion_rate_pct: 100.0,
                volunteer_hours: 4.0,
            },
            resources: AdminResourceAnalyticsView {
                published_curated_resources: 1,
                total_federated_resources: 4,
                curated_access_count: 12,
                derived_access_count: 5,
                total_resource_accesses: 17,
                healthy_resources: 4,
                broken_resources: 0,
                top_categories: vec![],
            },
            topics: AdminTopicAnalyticsView {
                total_requests: 1,
                open_requests: 1,
                accepted_for_cfp_requests: 0,
                scheduled_requests: 0,
                delivered_requests: 0,
                total_votes: 4,
                unique_voters: 4,
                delivery_rate_pct: 0.0,
                top_topics: vec![],
            },
            engagement: AdminEngagementAnalyticsView {
                total_qa_questions: 3,
                answered_qa_questions: 2,
                total_reactions: 12,
                total_polls: 1,
                total_poll_votes: 7,
                total_feedback_responses: 5,
                avg_feedback_rating: Some(4.8),
                total_photo_albums: 1,
                total_photos: 6,
            },
            attribution_channels: vec![AdminAttributionChannelView {
                source: "@SUM(A1:A2)".to_string(),
                registrations_count: 5,
                check_ins_count: 4,
                check_in_rate_pct: 80.0,
                share_of_registrations_pct: 50.0,
            }],
            ops_friction: AdminOpsFrictionView {
                pending_applications_count: 0,
                rejected_applications_count: 0,
                waitlisted_registrations_count: 0,
                cancelled_registrations_count: 0,
                reconfirmation_requested_count: 10,
                reconfirmation_confirmed_count: 10,
                reconfirmation_declined_count: 0,
                reconfirmation_expired_count: 0,
                no_show_count: 2,
                no_show_rate_pct: 20.0,
                median_approval_latency_hours: Some(1.25),
            },
        };

        let csv = render_overview_csv(&report);
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("'=HYPERLINK("));
        assert!(csv.contains("'+cmd|"));
        assert!(csv.contains("'@SUM(A1:A2)"));
    }
}
