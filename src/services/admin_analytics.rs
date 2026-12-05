//! Organizer longitudinal & live event analytics service (`Finding 33` + `Finding 45`).

use std::collections::{BTreeMap, HashSet};

use loco_rs::app::AppContext;
use sea_orm::{DbBackend, FromQueryResult, Statement};
use uuid::Uuid;

use crate::{
    authz::{policies, Actor},
    errors::AppError,
    models::{event_presence, event_reactions},
    settings::AppSettings,
    views::{
        admin_analytics::{
            AdminAnalyticsOverviewView, AdminLiveEventAnalyticsView, AdminLiveReactionCountView,
            AnalyticsCohortPointView, AnalyticsFunnelView, AnalyticsKpiSummaryView,
            AnalyticsSeriesPerformanceView, AnalyticsTagPerformanceView,
        },
        roster_csv::format_csv_cell,
    },
};

fn round_pct(numerator: i64, denominator: i64) -> f64 {
    if denominator <= 0 {
        return 0.0;
    }
    let ratio = (numerator as f64 / denominator as f64) * 100.0;
    (ratio * 10.0).round() / 10.0
}

/// Compute longitudinal analytics overview across events, cohorts, retention, funnel, series, and tags.
pub async fn overview(
    ctx: &AppContext,
    actor: &Actor,
    months_opt: Option<i32>,
    series_pid: Option<Uuid>,
) -> Result<AdminAnalyticsOverviewView, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }

    let months = months_opt.unwrap_or(12).clamp(1, 60);
    let series_id_filter: Option<i64> = if let Some(spid) = series_pid {
        let s = crate::models::event_series::Model::find_by_pid(&ctx.db, spid)
            .await?
            .ok_or(AppError::EventSeriesNotFound)?;
        Some(s.id)
    } else {
        None
    };

    #[derive(Debug, FromQueryResult)]
    struct KpiRow {
        total_events: i64,
        published_events: i64,
        completed_events: i64,
        total_registrations: i64,
        total_check_ins: i64,
        total_speaker_submissions: i64,
        approved_speaker_submissions: i64,
        attendee_applied: i64,
        attendee_checked_in: i64,
        feedback_submitted: i64,
        total_qa_questions: i64,
        avg_feedback_rating: Option<f64>,
    }

    let kpi = KpiRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           COUNT(*) AS total_events,
           COUNT(*) FILTER (WHERE e.status = 'published') AS published_events,
           COUNT(*) FILTER (WHERE e.status = 'completed') AS completed_events,
           COALESCE((
             SELECT COUNT(*)
               FROM event_participations ep
               JOIN events ev ON ev.id = ep.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
                AND ep.participation_type = 'attendee'
                AND ep.status = 'registered'
           ), 0) AS total_registrations,
           COALESCE((
             SELECT COUNT(*)
               FROM event_check_ins ci
               JOIN events ev ON ev.id = ci.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
           ), 0) AS total_check_ins,
           COALESCE((
             SELECT COUNT(*)
               FROM event_participations ep
               JOIN events ev ON ev.id = ep.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
                AND ep.participation_type = 'speaker'
           ), 0) AS total_speaker_submissions,
           COALESCE((
             SELECT COUNT(*)
               FROM event_participations ep
               JOIN events ev ON ev.id = ep.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
                AND ep.participation_type = 'speaker'
                AND ep.status = 'approved'
           ), 0) AS approved_speaker_submissions,
           COALESCE((
             SELECT COUNT(*)
               FROM event_participations ep
               JOIN events ev ON ev.id = ep.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
                AND ep.participation_type = 'attendee'
           ), 0) AS attendee_applied,
           COALESCE((
             SELECT COUNT(*)
               FROM event_check_ins ci
               JOIN event_tickets et ON et.id = ci.ticket_id
               JOIN event_participations ep ON ep.id = et.participation_id
               JOIN events ev ON ev.id = ci.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
                AND ep.participation_type = 'attendee'
           ), 0) AS attendee_checked_in,
           COALESCE((
             SELECT COUNT(*)
               FROM event_feedbacks fb
               JOIN events ev ON ev.id = fb.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
           ), 0) AS feedback_submitted,
           COALESCE((
             SELECT COUNT(*)
               FROM event_questions q
               JOIN events ev ON ev.id = q.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
           ), 0) AS total_qa_questions,
           (
             SELECT AVG(fb.overall_rating)::double precision
               FROM event_feedbacks fb
               JOIN events ev ON ev.id = fb.event_id
              WHERE ev.starts_at >= now() - ($1::integer * interval '1 month')
                AND ($2::bigint IS NULL OR ev.series_id = $2::bigint)
           ) AS avg_feedback_rating
         FROM events e
        WHERE e.starts_at >= now() - ($1::integer * interval '1 month')
          AND ($2::bigint IS NULL OR e.series_id = $2::bigint)",
        vec![months.into(), series_id_filter.into()],
    ))
    .one(&ctx.db)
    .await?
    .unwrap_or(KpiRow {
        total_events: 0,
        published_events: 0,
        completed_events: 0,
        total_registrations: 0,
        total_check_ins: 0,
        total_speaker_submissions: 0,
        approved_speaker_submissions: 0,
        attendee_applied: 0,
        attendee_checked_in: 0,
        feedback_submitted: 0,
        total_qa_questions: 0,
        avg_feedback_rating: None,
    });

    #[derive(Debug, FromQueryResult)]
    struct RetentionRow {
        unique_confirmed: i64,
        repeat_confirmed: i64,
    }

    let ret = RetentionRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           COUNT(*) AS unique_confirmed,
           COUNT(*) FILTER (WHERE ev_cnt >= 2) AS repeat_confirmed
         FROM (
           SELECT ep.user_id, COUNT(DISTINCT ep.event_id) AS ev_cnt
             FROM event_participations ep
             JOIN events e ON e.id = ep.event_id
            WHERE e.starts_at >= now() - ($1::integer * interval '1 month')
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
              AND (
                (ep.participation_type = 'attendee' AND ep.status = 'registered')
                OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
              )
            GROUP BY ep.user_id
         ) per_user",
        vec![months.into(), series_id_filter.into()],
    ))
    .one(&ctx.db)
    .await?
    .unwrap_or(RetentionRow {
        unique_confirmed: 0,
        repeat_confirmed: 0,
    });

    #[derive(Debug, FromQueryResult)]
    struct CohortMonthMeta {
        month: String,
        events_count: i64,
        registrations_count: i64,
        check_ins_count: i64,
    }

    let month_meta = CohortMonthMeta::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "WITH filtered_events AS (
           SELECT id, to_char(starts_at AT TIME ZONE 'UTC', 'YYYY-MM') AS month
             FROM events
            WHERE starts_at >= now() - ($1::integer * interval '1 month')
              AND ($2::bigint IS NULL OR series_id = $2::bigint)
         )
         SELECT fe.month,
                COUNT(DISTINCT fe.id) AS events_count,
                COUNT(DISTINCT ep.id) FILTER (WHERE ep.participation_type = 'attendee' AND ep.status = 'registered') AS registrations_count,
                COUNT(DISTINCT ci.id) AS check_ins_count
           FROM filtered_events fe
           LEFT JOIN event_participations ep ON ep.event_id = fe.id
           LEFT JOIN event_check_ins ci ON ci.event_id = fe.id
          GROUP BY fe.month
          ORDER BY fe.month ASC",
        vec![months.into(), series_id_filter.into()],
    ))
    .all(&ctx.db)
    .await?;

    #[derive(Debug, FromQueryResult)]
    struct CohortUserRow {
        month: String,
        user_id: i64,
    }

    let month_users = CohortUserRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT DISTINCT
                to_char(e.starts_at AT TIME ZONE 'UTC', 'YYYY-MM') AS month,
                ep.user_id
           FROM event_participations ep
           JOIN events e ON e.id = ep.event_id
          WHERE e.starts_at >= now() - ($1::integer * interval '1 month')
            AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
            AND (
              (ep.participation_type = 'attendee' AND ep.status = 'registered')
              OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
            )
          ORDER BY month ASC, ep.user_id ASC",
        vec![months.into(), series_id_filter.into()],
    ))
    .all(&ctx.db)
    .await?;

    let mut users_by_month: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for mu in month_users {
        users_by_month.entry(mu.month).or_default().push(mu.user_id);
    }
    let mut seen_ever: HashSet<i64> = HashSet::new();
    let mut cohorts = Vec::with_capacity(month_meta.len());
    for mm in month_meta {
        let mut new_cnt = 0i64;
        let mut ret_cnt = 0i64;
        let month_list = users_by_month.remove(&mm.month).unwrap_or_default();
        let unique_cnt = i64::try_from(month_list.len()).unwrap_or(i64::MAX);
        for uid in month_list {
            if seen_ever.insert(uid) {
                new_cnt += 1;
            } else {
                ret_cnt += 1;
            }
        }
        cohorts.push(AnalyticsCohortPointView {
            month: mm.month,
            events_count: mm.events_count,
            unique_attendees: unique_cnt,
            new_attendees: new_cnt,
            returning_attendees: ret_cnt,
            registrations_count: mm.registrations_count,
            check_ins_count: mm.check_ins_count,
        });
    }

    #[derive(Debug, FromQueryResult)]
    struct SeriesPerfRow {
        pid: Uuid,
        slug: String,
        title: String,
        events_count: i64,
        total_registered: i64,
        total_checked_in: i64,
    }

    let series_rows = SeriesPerfRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT es.pid,
                es.slug,
                es.title,
                COUNT(DISTINCT e.id) AS events_count,
                COUNT(DISTINCT ep.id) FILTER (WHERE ep.participation_type = 'attendee' AND ep.status = 'registered') AS total_registered,
                COUNT(DISTINCT ci.id) AS total_checked_in
           FROM event_series es
           JOIN events e ON e.series_id = es.id
           LEFT JOIN event_participations ep ON ep.event_id = e.id
           LEFT JOIN event_check_ins ci ON ci.event_id = e.id
          WHERE e.starts_at >= now() - ($1::integer * interval '1 month')
            AND ($2::bigint IS NULL OR es.id = $2::bigint)
          GROUP BY es.id, es.pid, es.slug, es.title
          ORDER BY total_registered DESC, es.title ASC
          LIMIT 50",
        vec![months.into(), series_id_filter.into()],
    ))
    .all(&ctx.db)
    .await?;

    let series_breakdown = series_rows
        .into_iter()
        .map(|r| AnalyticsSeriesPerformanceView {
            id: r.pid,
            slug: r.slug,
            title: r.title,
            events_count: r.events_count,
            total_registered: r.total_registered,
            total_checked_in: r.total_checked_in,
            check_in_rate_pct: round_pct(r.total_checked_in, r.total_registered),
        })
        .collect();

    #[derive(Debug, FromQueryResult)]
    struct TagPerfRow {
        tag: String,
        events_count: i64,
        total_registered: i64,
        total_checked_in: i64,
    }

    let tag_rows = TagPerfRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "WITH tagged_events AS (
           SELECT e.id, unnest(e.topic_tags) AS tag
             FROM events e
            WHERE e.starts_at >= now() - ($1::integer * interval '1 month')
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
         )
         SELECT te.tag,
                COUNT(DISTINCT te.id) AS events_count,
                COUNT(DISTINCT ep.id) FILTER (WHERE ep.participation_type = 'attendee' AND ep.status = 'registered') AS total_registered,
                COUNT(DISTINCT ci.id) AS total_checked_in
           FROM tagged_events te
           LEFT JOIN event_participations ep ON ep.event_id = te.id
           LEFT JOIN event_check_ins ci ON ci.event_id = te.id
          GROUP BY te.tag
          ORDER BY total_registered DESC, events_count DESC, te.tag ASC
          LIMIT 30",
        vec![months.into(), series_id_filter.into()],
    ))
    .all(&ctx.db)
    .await?;

    let topic_tags_breakdown = tag_rows
        .into_iter()
        .map(|t| AnalyticsTagPerformanceView {
            tag: t.tag,
            events_count: t.events_count,
            total_registered: t.total_registered,
            total_checked_in: t.total_checked_in,
        })
        .collect();

    let attribution_summary = crate::services::attribution::load_attribution_summary_scoped(
        &ctx.db,
        Some(months),
        series_id_filter,
        None,
    )
    .await?;

    Ok(AdminAnalyticsOverviewView {
        kpis: AnalyticsKpiSummaryView {
            total_events: kpi.total_events,
            published_events: kpi.published_events,
            completed_events: kpi.completed_events,
            total_registrations: kpi.total_registrations,
            total_check_ins: kpi.total_check_ins,
            overall_check_in_rate_pct: round_pct(kpi.total_check_ins, kpi.total_registrations),
            total_speaker_submissions: kpi.total_speaker_submissions,
            approved_speaker_submissions: kpi.approved_speaker_submissions,
            repeat_attendee_count: ret.repeat_confirmed,
            retention_rate_pct: round_pct(ret.repeat_confirmed, ret.unique_confirmed),
            total_qa_questions: kpi.total_qa_questions,
            avg_feedback_rating: kpi.avg_feedback_rating.map(|v| (v * 100.0).round() / 100.0),
        },
        cohorts,
        funnel: AnalyticsFunnelView {
            attendee_applied: kpi.attendee_applied,
            attendee_approved: kpi.total_registrations,
            attendee_checked_in: kpi.attendee_checked_in,
            speaker_applied: kpi.total_speaker_submissions,
            speaker_approved: kpi.approved_speaker_submissions,
            feedback_submitted: kpi.feedback_submitted,
        },
        series_breakdown,
        topic_tags_breakdown,
        attribution_summary,
    })
}

/// Export longitudinal analytics overview as RFC-4180 formula-injection-safe CSV (`Finding 33`).
pub async fn overview_csv(
    ctx: &AppContext,
    actor: &Actor,
    months_opt: Option<i32>,
    series_pid: Option<Uuid>,
) -> Result<String, AppError> {
    let report = overview(ctx, actor, months_opt, series_pid).await?;
    let mut csv = String::from("\u{FEFF}");
    let push_row = |buf: &mut String, cols: &[String]| {
        let escaped: Vec<String> = cols.iter().map(|c| format_csv_cell(c)).collect();
        buf.push_str(&escaped.join(","));
        buf.push_str("\r\n");
    };

    push_row(
        &mut csv,
        &[
            "section".into(),
            "key".into(),
            "value".into(),
            "extra_1".into(),
            "extra_2".into(),
            "extra_3".into(),
        ],
    );
    push_row(
        &mut csv,
        &[
            "kpi".into(),
            "total_events".into(),
            report.kpis.total_events.to_string(),
            "".into(),
            "".into(),
            "".into(),
        ],
    );
    push_row(
        &mut csv,
        &[
            "kpi".into(),
            "total_registrations".into(),
            report.kpis.total_registrations.to_string(),
            "".into(),
            "".into(),
            "".into(),
        ],
    );
    push_row(
        &mut csv,
        &[
            "kpi".into(),
            "total_check_ins".into(),
            report.kpis.total_check_ins.to_string(),
            format!("{:.1}%", report.kpis.overall_check_in_rate_pct),
            "".into(),
            "".into(),
        ],
    );
    push_row(
        &mut csv,
        &[
            "kpi".into(),
            "repeat_attendees".into(),
            report.kpis.repeat_attendee_count.to_string(),
            format!("{:.1}%", report.kpis.retention_rate_pct),
            "".into(),
            "".into(),
        ],
    );
    push_row(
        &mut csv,
        &[
            "kpi".into(),
            "total_qa_questions".into(),
            report.kpis.total_qa_questions.to_string(),
            "".into(),
            "".into(),
            "".into(),
        ],
    );

    for c in &report.cohorts {
        push_row(
            &mut csv,
            &[
                "cohort".into(),
                c.month.clone(),
                c.unique_attendees.to_string(),
                c.new_attendees.to_string(),
                c.returning_attendees.to_string(),
                c.check_ins_count.to_string(),
            ],
        );
    }

    for s in &report.series_breakdown {
        push_row(
            &mut csv,
            &[
                "series".into(),
                s.slug.clone(),
                s.title.clone(),
                s.events_count.to_string(),
                s.total_registered.to_string(),
                s.total_checked_in.to_string(),
            ],
        );
    }

    for t in &report.topic_tags_breakdown {
        push_row(
            &mut csv,
            &[
                "topic_tag".into(),
                t.tag.clone(),
                t.events_count.to_string(),
                t.total_registered.to_string(),
                t.total_checked_in.to_string(),
                "".into(),
            ],
        );
    }

    for row in &report.attribution_summary.by_channel {
        push_row(
            &mut csv,
            &[
                "attribution_channel".into(),
                row.source_channel.clone(),
                row.applied_count.to_string(),
                row.confirmed_count.to_string(),
                row.checked_in_count.to_string(),
                format!(
                    "{:.1}% / {:.1}%",
                    row.confirm_rate_pct, row.show_up_rate_pct
                ),
            ],
        );
    }

    for row in &report.attribution_summary.top_sources {
        push_row(
            &mut csv,
            &[
                "attribution_source".into(),
                row.source_key.clone(),
                row.applied_count.to_string(),
                row.confirmed_count.to_string(),
                row.checked_in_count.to_string(),
                row.source_channel.clone(),
            ],
        );
    }

    for row in &report.attribution_summary.top_campaigns {
        push_row(
            &mut csv,
            &[
                "attribution_campaign".into(),
                format!("{}:{}", row.utm_source, row.utm_campaign),
                row.applied_count.to_string(),
                row.confirmed_count.to_string(),
                row.checked_in_count.to_string(),
                "".into(),
            ],
        );
    }

    Ok(csv)
}

/// Real-time live event analytics (`Finding 45`).
pub async fn live_event_analytics(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<AdminLiveEventAnalyticsView, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let event = crate::models::events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let settings = AppSettings::get(ctx)?;
    let presence = event_presence::Model::summary_for_event(
        &ctx.db,
        event.id,
        settings.live_interaction.presence_ttl_seconds,
    )
    .await?;

    #[derive(Debug, FromQueryResult)]
    struct LiveCounts {
        checked_in_count: i64,
        qa_total_count: i64,
        qa_open_count: i64,
        qa_answered_count: i64,
        open_polls_count: i64,
        total_polls_count: i64,
        unique_poll_voters_count: i64,
    }

    let counts = LiveCounts::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           (SELECT COUNT(*) FROM event_check_ins WHERE event_id = $1::bigint) AS checked_in_count,
           (SELECT COUNT(*) FROM event_questions WHERE event_id = $1::bigint) AS qa_total_count,
           (SELECT COUNT(*) FROM event_questions WHERE event_id = $1::bigint AND status = 'open') AS qa_open_count,
           (SELECT COUNT(*) FROM event_questions WHERE event_id = $1::bigint AND status = 'answered') AS qa_answered_count,
           (SELECT COUNT(*) FROM event_polls WHERE event_id = $1::bigint AND status = 'open') AS open_polls_count,
           (SELECT COUNT(*) FROM event_polls WHERE event_id = $1::bigint AND status <> 'archived') AS total_polls_count,
           (SELECT COUNT(DISTINCT user_id) FROM event_poll_vote_submissions WHERE event_id = $1::bigint) AS unique_poll_voters_count",
        vec![event.id.into()],
    ))
    .one(&ctx.db)
    .await?
    .unwrap_or(LiveCounts {
        checked_in_count: 0,
        qa_total_count: 0,
        qa_open_count: 0,
        qa_answered_count: 0,
        open_polls_count: 0,
        total_polls_count: 0,
        unique_poll_voters_count: 0,
    });

    let reaction_rows = event_reactions::Model::counts_for_event(&ctx.db, event.id, 3_600).await?;
    let mut reactions_total = 0i64;
    let reactions_by_kind = event_reactions::REACTION_KINDS
        .into_iter()
        .map(|kind| {
            let count = reaction_rows
                .iter()
                .find(|r| r.reaction_kind == kind)
                .map_or(0, |r| r.total_count);
            reactions_total += count;
            AdminLiveReactionCountView {
                reaction_kind: kind.to_string(),
                count,
            }
        })
        .collect();

    Ok(AdminLiveEventAnalyticsView {
        event_id: event.pid,
        event_title: event.title,
        status: event.status,
        registered_count: event.registered_count,
        capacity: event.capacity,
        checked_in_count: counts.checked_in_count,
        check_in_rate_pct: round_pct(counts.checked_in_count, i64::from(event.registered_count)),
        active_presence_count: presence.active_count,
        typing_count: presence.typing_count,
        qa_total_count: counts.qa_total_count,
        qa_open_count: counts.qa_open_count,
        qa_answered_count: counts.qa_answered_count,
        reactions_total,
        reactions_by_kind,
        open_polls_count: counts.open_polls_count,
        total_polls_count: counts.total_polls_count,
        unique_poll_voters_count: counts.unique_poll_voters_count,
    })
}
