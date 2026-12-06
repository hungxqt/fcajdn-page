//! Lifetime cohort & period timeline queries (`P4-F05`).
//!
//! Uses an unbounded `lifetime_first_participation` CTE across all eligible
//! (`published`, `completed`) events so attendees from pre-window events are
//! never misclassified as `new_attendees` when viewing a shorter time window.

use sea_orm::{DatabaseConnection, DbBackend, FromQueryResult, Statement};

use crate::{
    errors::AppError,
    services::analytics::ReportingGranularity,
    views::admin_analytics::AnalyticsCohortPointView,
};

#[derive(Debug, FromQueryResult)]
struct CohortRow {
    period_key: String,
    events_count: i64,
    unique_attendees: i64,
    new_attendees: i64,
    returning_attendees: i64,
    registrations_count: i64,
    check_ins_count: i64,
    knowledge_sharing_hours: f64,
}

pub async fn load_cohort_timeline(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
    granularity: ReportingGranularity,
    reporting_timezone: &str,
) -> Result<Vec<AnalyticsCohortPointView>, AppError> {
    let bucket_expr = granularity.sql_bucket_expr("e.starts_at", "$3");
    let sql = format!(
        "WITH eligible_all_events AS (
            SELECT
                e.id,
                e.series_id,
                e.status,
                e.starts_at,
                e.ends_at,
                {bucket_expr} AS period_key
            FROM events e
            WHERE e.status IN ('published', 'completed')
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
        ),
        window_events AS (
            SELECT *
            FROM eligible_all_events e
            WHERE ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
        ),
        all_confirmed_participations AS (
            SELECT DISTINCT
                ep.user_id,
                e.id AS event_id,
                e.period_key
            FROM event_participations ep
            JOIN eligible_all_events e ON e.id = ep.event_id
            WHERE (ep.participation_type = 'attendee' AND ep.status = 'registered')
               OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
        ),
        lifetime_first_participation AS (
            SELECT
                user_id,
                MIN(period_key) AS first_period_key
            FROM all_confirmed_participations
            GROUP BY user_id
        ),
        window_participations_per_period AS (
            SELECT
                we.period_key,
                acp.user_id,
                lfp.first_period_key
            FROM window_events we
            JOIN all_confirmed_participations acp ON acp.event_id = we.id
            JOIN lifetime_first_participation lfp ON lfp.user_id = acp.user_id
            GROUP BY we.period_key, acp.user_id, lfp.first_period_key
        ),
        period_cohorts AS (
            SELECT
                period_key,
                COUNT(*)::bigint AS unique_attendees,
                COUNT(*) FILTER (WHERE first_period_key = period_key)::bigint AS new_attendees,
                COUNT(*) FILTER (WHERE first_period_key < period_key)::bigint AS returning_attendees
            FROM window_participations_per_period
            GROUP BY period_key
        ),
        period_reg_checkin AS (
            SELECT
                we.period_key,
                COUNT(DISTINCT we.id)::bigint AS events_count,
                COUNT(DISTINCT ep.id) FILTER (
                    WHERE ep.participation_type = 'attendee' AND ep.status = 'registered'
                )::bigint AS registrations_count,
                COUNT(DISTINCT ci.id)::bigint AS check_ins_count
            FROM window_events we
            LEFT JOIN event_participations ep ON ep.event_id = we.id
            LEFT JOIN event_check_ins ci ON ci.event_id = we.id
            GROUP BY we.period_key
        ),
        period_talk_hours AS (
            SELECT
                we.period_key,
                ROUND(
                    (COALESCE(SUM(
                        CASE
                            WHEN ss.session_starts_at IS NOT NULL
                             AND ss.session_ends_at IS NOT NULL
                             AND ss.session_ends_at > ss.session_starts_at
                            THEN LEAST(
                                240.0::double precision,
                                EXTRACT(EPOCH FROM (ss.session_ends_at - ss.session_starts_at))::double precision / 60.0::double precision
                            )
                            WHEN ss.estimated_duration_minutes IS NOT NULL AND ss.estimated_duration_minutes > 0
                            THEN LEAST(240.0::double precision, ss.estimated_duration_minutes::double precision)
                            ELSE 30.0::double precision
                        END
                    ), 0.0::double precision) / 60.0::double precision)::numeric,
                    2
                )::double precision AS knowledge_sharing_hours
            FROM window_events we
            JOIN event_participations ep
              ON ep.event_id = we.id
             AND ep.participation_type IN ('speaker', 'co_speaker')
             AND ep.status = 'approved'
            JOIN speaker_submissions ss
              ON ss.participation_id = ep.id
            WHERE we.status = 'completed'
            GROUP BY we.period_key
        )
        SELECT
            prc.period_key,
            prc.events_count,
            COALESCE(pc.unique_attendees, 0::bigint) AS unique_attendees,
            COALESCE(pc.new_attendees, 0::bigint) AS new_attendees,
            COALESCE(pc.returning_attendees, 0::bigint) AS returning_attendees,
            prc.registrations_count,
            prc.check_ins_count,
            COALESCE(pth.knowledge_sharing_hours, 0.0::double precision) AS knowledge_sharing_hours
        FROM period_reg_checkin prc
        LEFT JOIN period_cohorts pc ON pc.period_key = prc.period_key
        LEFT JOIN period_talk_hours pth ON pth.period_key = prc.period_key
        ORDER BY prc.period_key ASC"
    );

    let rows = CohortRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        vec![
            months_opt.into(),
            series_db_id.into(),
            reporting_timezone.to_string().into(),
        ],
    ))
    .all(db)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| AnalyticsCohortPointView {
            month: row.period_key.clone(),
            period_key: row.period_key,
            events_count: row.events_count,
            unique_attendees: row.unique_attendees,
            new_attendees: row.new_attendees,
            returning_attendees: row.returning_attendees,
            registrations_count: row.registrations_count,
            check_ins_count: row.check_ins_count,
            knowledge_sharing_hours: row.knowledge_sharing_hours,
        })
        .collect())
}
