//! Modular domain analytics queries (M01–M16) (`P4-F05`).

use sea_orm::{DatabaseConnection, DbBackend, FromQueryResult, Statement};
use uuid::Uuid;

use crate::{
    errors::AppError,
    services::analytics::{round_1, round_2, round_pct},
    views::{
        admin_analytics::{
            AdminAttributionChannelView, AdminDistributionBucketView,
            AdminEngagementAnalyticsView, AdminOpsFrictionView, AdminResourceAnalyticsView,
            AdminSpeakerAnalyticsView, AdminTopicAnalyticsView, AdminTopicHighlightView,
            AdminVolunteerAnalyticsView, AnalyticsFunnelView, AnalyticsKpiSummaryView,
            AnalyticsSeriesPerformanceView, AnalyticsTagPerformanceView,
        },
        community_impact::{
            PublicResourceImpactView, PublicSeriesHighlightView, PublicSpeakerImpactView,
            PublicTagImpactView, PublicTopicImpactView, PublicVolunteerImpactView,
        },
    },
};

#[derive(Debug, FromQueryResult)]
struct RegclassFlags {
    has_volunteers: bool,
    has_resources: bool,
    has_resource_counters: bool,
    has_polls: bool,
    has_photo_albums: bool,
    has_attributions: bool,
    has_topics: bool,
}

async fn load_table_flags(db: &DatabaseConnection) -> Result<RegclassFlags, AppError> {
    let row = RegclassFlags::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        "SELECT
            (to_regclass('public.event_volunteer_roles') IS NOT NULL
             AND to_regclass('public.event_volunteer_assignments') IS NOT NULL) AS has_volunteers,
            (to_regclass('public.community_resources') IS NOT NULL) AS has_resources,
            (to_regclass('public.resource_access_counters') IS NOT NULL) AS has_resource_counters,
            (to_regclass('public.event_polls') IS NOT NULL
             AND to_regclass('public.event_poll_vote_submissions') IS NOT NULL) AS has_polls,
            (to_regclass('public.event_photo_albums') IS NOT NULL
             AND to_regclass('public.event_photos') IS NOT NULL) AS has_photo_albums,
            (to_regclass('public.event_attributions') IS NOT NULL) AS has_attributions,
            (to_regclass('public.community_topic_requests') IS NOT NULL
             AND to_regclass('public.community_topic_votes') IS NOT NULL) AS has_topics",
    ))
    .one(db)
    .await?
    .unwrap_or(RegclassFlags {
        has_volunteers: false,
        has_resources: false,
        has_resource_counters: false,
        has_polls: false,
        has_photo_albums: false,
        has_attributions: false,
        has_topics: false,
    });
    Ok(row)
}

#[derive(Debug, Clone)]
pub struct CoreDomainSnapshot {
    pub kpis: AnalyticsKpiSummaryView,
    pub upcoming_events: i64,
    pub feedback_response_count: i64,
    pub funnel: AnalyticsFunnelView,
    pub ops_friction: AdminOpsFrictionView,
}

#[derive(Debug, FromQueryResult)]
struct CoreKpiRow {
    total_accounts_all_statuses: i64,
    total_community_members: i64,
    active_community_members: i64,
    total_events: i64,
    published_events: i64,
    completed_events: i64,
    upcoming_events: i64,
    draft_events: i64,
    cancelled_events: i64,
    total_registrations: i64,
    total_check_ins: i64,
    total_speaker_submissions: i64,
    approved_speaker_submissions: i64,
    unique_participants: i64,
    repeat_attendee_count: i64,
    lifetime_returning_participants: i64,
    tracked_events_count: i64,
    tracked_registered_count: i64,
    tracked_checked_in_count: i64,
    tracked_no_show_count: i64,
    knowledge_sharing_hours: f64,
    participant_learning_hours: f64,
    total_qa_questions: i64,
    feedback_response_count: i64,
    avg_feedback_rating: Option<f64>,
    attendee_applied: i64,
    attendee_approved: i64,
    attendee_checked_in: i64,
    speaker_applied: i64,
    speaker_approved: i64,
    pending_applications_count: i64,
    rejected_applications_count: i64,
    waitlisted_registrations_count: i64,
    cancelled_registrations_count: i64,
    reconfirmation_requested_count: i64,
    reconfirmation_confirmed_count: i64,
    reconfirmation_declined_count: i64,
    reconfirmation_expired_count: i64,
    median_approval_latency_hours: Option<f64>,
    window_span_months: f64,
}

pub async fn load_core_domain_snapshot(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
) -> Result<CoreDomainSnapshot, AppError> {
    let sql = "WITH all_window_events AS (
            SELECT e.id, e.series_id, e.status, e.starts_at, e.ends_at
            FROM events e
            WHERE ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
        ),
        window_events AS (
            SELECT *
            FROM all_window_events
            WHERE status IN ('published', 'completed')
        ),
        eligible_lifetime_events AS (
            SELECT e.id, e.starts_at
            FROM events e
            WHERE e.status IN ('published', 'completed')
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
        ),
        window_confirmed AS (
            SELECT ep.user_id, COUNT(DISTINCT we.id)::bigint AS event_count
            FROM event_participations ep
            JOIN window_events we ON we.id = ep.event_id
            WHERE (ep.participation_type = 'attendee' AND ep.status = 'registered')
               OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
            GROUP BY ep.user_id
        ),
        lifetime_confirmed AS (
            SELECT ep.user_id, COUNT(DISTINCT ele.id)::bigint AS lifetime_event_count
            FROM event_participations ep
            JOIN eligible_lifetime_events ele ON ele.id = ep.event_id
            WHERE (ep.participation_type = 'attendee' AND ep.status = 'registered')
               OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
            GROUP BY ep.user_id
        ),
        cohort_totals AS (
            SELECT
                COUNT(wc.user_id)::bigint AS unique_participants,
                COUNT(wc.user_id) FILTER (WHERE wc.event_count >= 2)::bigint AS repeat_attendee_count,
                COUNT(wc.user_id) FILTER (WHERE COALESCE(lc.lifetime_event_count, 0) >= 2)::bigint AS lifetime_returning_participants
            FROM window_confirmed wc
            LEFT JOIN lifetime_confirmed lc ON lc.user_id = wc.user_id
        ),
        tracked_events AS (
            SELECT DISTINCT ci.event_id
            FROM event_check_ins ci
            JOIN window_events we ON we.id = ci.event_id
            WHERE we.status = 'completed'
        ),
        tracked_stats AS (
            SELECT
                COUNT(DISTINCT te.event_id)::bigint AS tracked_events_count,
                COUNT(DISTINCT ep.id) FILTER (
                    WHERE te.event_id IS NOT NULL
                      AND ep.participation_type = 'attendee'
                      AND ep.status = 'registered'
                      AND EXISTS (SELECT 1 FROM event_tickets et WHERE et.participation_id = ep.id)
                )::bigint AS tracked_registered_count,
                COUNT(DISTINCT ep.id) FILTER (
                    WHERE te.event_id IS NOT NULL
                      AND ep.participation_type = 'attendee'
                      AND ep.status = 'registered'
                      AND EXISTS (
                          SELECT 1 FROM event_check_ins ci
                          WHERE ci.event_id = ep.event_id AND ci.user_id = ep.user_id
                      )
                )::bigint AS tracked_checked_in_count,
                COUNT(DISTINCT ep.id) FILTER (
                    WHERE te.event_id IS NOT NULL
                      AND ep.participation_type = 'attendee'
                      AND ep.status = 'registered'
                      AND EXISTS (SELECT 1 FROM event_tickets et WHERE et.participation_id = ep.id)
                      AND NOT EXISTS (
                          SELECT 1 FROM event_check_ins ci
                          WHERE ci.event_id = ep.event_id AND ci.user_id = ep.user_id
                      )
                )::bigint AS tracked_no_show_count
            FROM tracked_events te
            LEFT JOIN event_participations ep ON ep.event_id = te.event_id
        ),
        completed_talk_minutes_by_event AS (
            SELECT
                we.id AS event_id,
                COALESCE(SUM(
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
                ), 0.0::double precision) AS talk_minutes
            FROM window_events we
            JOIN event_participations ep
              ON ep.event_id = we.id
             AND ep.participation_type IN ('speaker', 'co_speaker')
             AND ep.status = 'approved'
            JOIN speaker_submissions ss ON ss.participation_id = ep.id
            WHERE we.status = 'completed'
            GROUP BY we.id
        ),
        completed_checkins_by_event AS (
            SELECT
                we.id AS event_id,
                COUNT(DISTINCT ci.user_id)::double precision AS checked_in_users
            FROM window_events we
            LEFT JOIN event_check_ins ci ON ci.event_id = we.id
            WHERE we.status = 'completed'
            GROUP BY we.id
        ),
        learning_hours AS (
            SELECT
                ROUND(
                    (COALESCE(SUM(COALESCE(ctm.talk_minutes, 0.0::double precision)), 0.0::double precision) / 60.0::double precision)::numeric,
                    2
                )::double precision AS knowledge_sharing_hours,
                ROUND(
                    (COALESCE(SUM(
                        COALESCE(ccb.checked_in_users, 0.0::double precision) * (
                            CASE
                                WHEN COALESCE(ctm.talk_minutes, 0.0::double precision) > 0.0::double precision
                                THEN COALESCE(ctm.talk_minutes, 0.0::double precision)
                                ELSE LEAST(
                                    480.0::double precision,
                                    GREATEST(
                                        0.0::double precision,
                                        EXTRACT(EPOCH FROM (we.ends_at - we.starts_at))::double precision / 60.0::double precision
                                    )
                                )
                            END
                        ) / 60.0::double precision
                    ), 0.0::double precision)::numeric,
                    2
                )::double precision AS participant_learning_hours
            FROM window_events we
            LEFT JOIN completed_talk_minutes_by_event ctm ON ctm.event_id = we.id
            LEFT JOIN completed_checkins_by_event ccb ON ccb.event_id = we.id
            WHERE we.status = 'completed'
        ),
        reconf_stats AS (
            SELECT
                COUNT(*) FILTER (
                    WHERE ep.participation_type = 'attendee'
                      AND (ep.reconfirmation_status <> 'not_requested' OR ep.reconfirmation_requested_at IS NOT NULL)
                )::bigint AS reconfirmation_requested_count,
                COUNT(*) FILTER (
                    WHERE ep.participation_type = 'attendee'
                      AND ep.reconfirmation_status = 'confirmed'
                )::bigint AS reconfirmation_confirmed_count,
                COUNT(*) FILTER (
                    WHERE ep.participation_type = 'attendee'
                      AND ep.reconfirmation_status = 'released'
                )::bigint AS reconfirmation_declined_count,
                COUNT(*) FILTER (
                    WHERE ep.participation_type = 'attendee'
                      AND ep.reconfirmation_status = 'auto_released'
                )::bigint AS reconfirmation_expired_count,
                COUNT(*) FILTER (
                    WHERE ep.participation_type = 'attendee' AND ep.status = 'pending'
                )::bigint AS pending_applications_count,
                COUNT(*) FILTER (
                    WHERE ep.participation_type = 'attendee' AND ep.status = 'rejected'
                )::bigint AS rejected_applications_count,
                COUNT(*) FILTER (
                    WHERE ep.participation_type = 'attendee' AND ep.status = 'waitlisted'
                )::bigint AS waitlisted_registrations_count,
                COUNT(*) FILTER (
                    WHERE ep.participation_type = 'attendee' AND ep.status = 'cancelled'
                )::bigint AS cancelled_registrations_count
            FROM event_participations ep
            JOIN window_events we ON we.id = ep.event_id
        ),
        approval_latency AS (
            SELECT
                ROUND(
                    (PERCENTILE_CONT(0.5) WITHIN GROUP (
                        ORDER BY EXTRACT(EPOCH FROM (COALESCE(aa.approved_at, aa.reviewed_at) - aa.submitted_at))::double precision / 3600.0::double precision
                    ) FILTER (
                        WHERE COALESCE(aa.approved_at, aa.reviewed_at) IS NOT NULL
                          AND COALESCE(aa.approved_at, aa.reviewed_at) >= aa.submitted_at
                    ))::numeric,
                    2
                )::double precision AS median_approval_latency_hours
            FROM attendee_applications aa
            JOIN event_participations ep ON ep.id = aa.participation_id
            JOIN window_events we ON we.id = ep.event_id
        )
        SELECT
            (SELECT COUNT(*)::bigint FROM users) AS total_accounts_all_statuses,
            (SELECT COUNT(*)::bigint FROM users WHERE status = 'active') AS total_community_members,
            (SELECT COUNT(*)::bigint FROM users WHERE status = 'active' AND email_verified_at IS NOT NULL) AS active_community_members,
            (SELECT COUNT(*)::bigint FROM window_events) AS total_events,
            (SELECT COUNT(*)::bigint FROM window_events WHERE status = 'published') AS published_events,
            (SELECT COUNT(*)::bigint FROM window_events WHERE status = 'completed') AS completed_events,
            (SELECT COUNT(*)::bigint FROM window_events WHERE status = 'published' AND starts_at > now()) AS upcoming_events,
            (SELECT COUNT(*)::bigint FROM all_window_events WHERE status = 'draft') AS draft_events,
            (SELECT COUNT(*)::bigint FROM all_window_events WHERE status = 'cancelled') AS cancelled_events,
            (SELECT COUNT(*)::bigint FROM event_participations ep JOIN window_events we ON we.id = ep.event_id WHERE ep.participation_type = 'attendee' AND ep.status = 'registered') AS total_registrations,
            (SELECT COUNT(*)::bigint FROM event_check_ins ci JOIN window_events we ON we.id = ci.event_id) AS total_check_ins,
            (SELECT COUNT(*)::bigint FROM event_participations ep JOIN window_events we ON we.id = ep.event_id WHERE ep.participation_type = 'speaker') AS total_speaker_submissions,
            (SELECT COUNT(*)::bigint FROM event_participations ep JOIN window_events we ON we.id = ep.event_id WHERE ep.participation_type = 'speaker' AND ep.status = 'approved') AS approved_speaker_submissions,
            (SELECT unique_participants FROM cohort_totals) AS unique_participants,
            (SELECT repeat_attendee_count FROM cohort_totals) AS repeat_attendee_count,
            (SELECT lifetime_returning_participants FROM cohort_totals) AS lifetime_returning_participants,
            (SELECT tracked_events_count FROM tracked_stats) AS tracked_events_count,
            (SELECT tracked_registered_count FROM tracked_stats) AS tracked_registered_count,
            (SELECT tracked_checked_in_count FROM tracked_stats) AS tracked_checked_in_count,
            (SELECT tracked_no_show_count FROM tracked_stats) AS tracked_no_show_count,
            (SELECT knowledge_sharing_hours FROM learning_hours) AS knowledge_sharing_hours,
            (SELECT participant_learning_hours FROM learning_hours) AS participant_learning_hours,
            (SELECT COUNT(*)::bigint FROM event_questions eq JOIN window_events we ON we.id = eq.event_id) AS total_qa_questions,
            (SELECT COUNT(*)::bigint FROM event_feedbacks fb JOIN window_events we ON we.id = fb.event_id) AS feedback_response_count,
            (SELECT ROUND(AVG(fb.overall_rating)::numeric, 2)::double precision FROM event_feedbacks fb JOIN window_events we ON we.id = fb.event_id) AS avg_feedback_rating,
            (SELECT COUNT(*)::bigint FROM event_participations ep JOIN window_events we ON we.id = ep.event_id WHERE ep.participation_type = 'attendee') AS attendee_applied,
            (SELECT COUNT(*)::bigint FROM event_participations ep JOIN window_events we ON we.id = ep.event_id WHERE ep.participation_type = 'attendee' AND ep.status = 'registered') AS attendee_approved,
            (SELECT COUNT(DISTINCT ci.id)::bigint FROM event_check_ins ci JOIN event_tickets et ON et.id = ci.ticket_id JOIN event_participations ep ON ep.id = et.participation_id JOIN window_events we ON we.id = ci.event_id WHERE ep.participation_type = 'attendee') AS attendee_checked_in,
            (SELECT COUNT(*)::bigint FROM event_participations ep JOIN window_events we ON we.id = ep.event_id WHERE ep.participation_type = 'speaker') AS speaker_applied,
            (SELECT COUNT(*)::bigint FROM event_participations ep JOIN window_events we ON we.id = ep.event_id WHERE ep.participation_type = 'speaker' AND ep.status = 'approved') AS speaker_approved,
            (SELECT pending_applications_count FROM reconf_stats) AS pending_applications_count,
            (SELECT rejected_applications_count FROM reconf_stats) AS rejected_applications_count,
            (SELECT waitlisted_registrations_count FROM reconf_stats) AS waitlisted_registrations_count,
            (SELECT cancelled_registrations_count FROM reconf_stats) AS cancelled_registrations_count,
            (SELECT reconfirmation_requested_count FROM reconf_stats) AS reconfirmation_requested_count,
            (SELECT reconfirmation_confirmed_count FROM reconf_stats) AS reconfirmation_confirmed_count,
            (SELECT reconfirmation_declined_count FROM reconf_stats) AS reconfirmation_declined_count,
            (SELECT reconfirmation_expired_count FROM reconf_stats) AS reconfirmation_expired_count,
            (SELECT median_approval_latency_hours FROM approval_latency) AS median_approval_latency_hours,
            GREATEST(
                1.0::double precision,
                CASE
                    WHEN $1::int IS NOT NULL THEN $1::double precision
                    ELSE COALESCE(
                        (SELECT EXTRACT(EPOCH FROM (GREATEST(now(), MAX(starts_at)) - MIN(starts_at)))::double precision / (86400.0::double precision * 30.4375::double precision)
                         FROM window_events),
                        1.0::double precision
                    )
                END
            ) AS window_span_months";

    let row = CoreKpiRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        vec![months_opt.into(), series_db_id.into()],
    ))
    .one(db)
    .await?
    .ok_or_else(|| AppError::Internal("analytics core query returned no rows".to_string()))?;

    let overall_check_in_rate_pct = round_pct(row.total_check_ins, row.total_registrations);
    let retention_rate_pct = round_pct(row.repeat_attendee_count, row.unique_participants);
    let window_repeat_rate_pct = retention_rate_pct;
    let lifetime_return_rate_pct =
        round_pct(row.lifetime_returning_participants, row.unique_participants);
    let tracked_conversion_rate_pct =
        round_pct(row.tracked_checked_in_count, row.tracked_registered_count);
    let no_show_rate_pct = round_pct(row.tracked_no_show_count, row.tracked_registered_count);
    let reconfirmation_confirmed_rate_pct = round_pct(
        row.reconfirmation_confirmed_count,
        row.reconfirmation_requested_count,
    );
    let seats_released_via_reconfirmation =
        row.reconfirmation_declined_count + row.reconfirmation_expired_count;
    let events_per_month = if row.total_events <= 0 {
        0.0
    } else {
        round_2(row.total_events as f64 / row.window_span_months.max(1.0))
    };

    Ok(CoreDomainSnapshot {
        kpis: AnalyticsKpiSummaryView {
            total_events: row.total_events,
            published_events: row.published_events,
            completed_events: row.completed_events,
            draft_events: row.draft_events,
            cancelled_events: row.cancelled_events,
            total_registrations: row.total_registrations,
            total_check_ins: row.total_check_ins,
            overall_check_in_rate_pct,
            total_speaker_submissions: row.total_speaker_submissions,
            approved_speaker_submissions: row.approved_speaker_submissions,
            repeat_attendee_count: row.repeat_attendee_count,
            retention_rate_pct,
            total_qa_questions: row.total_qa_questions,
            avg_feedback_rating: row.avg_feedback_rating,
            total_community_members: row.total_community_members,
            total_accounts_all_statuses: row.total_accounts_all_statuses,
            active_community_members: row.active_community_members,
            unique_participants: row.unique_participants,
            window_repeat_rate_pct,
            lifetime_return_rate_pct,
            events_per_month,
            tracked_events_count: row.tracked_events_count,
            tracked_conversion_rate_pct,
            no_show_rate_pct,
            knowledge_sharing_hours: row.knowledge_sharing_hours,
            participant_learning_hours: row.participant_learning_hours,
            reconfirmation_confirmed_rate_pct,
            seats_released_via_reconfirmation,
        },
        upcoming_events: row.upcoming_events,
        feedback_response_count: row.feedback_response_count,
        funnel: AnalyticsFunnelView {
            attendee_applied: row.attendee_applied,
            attendee_approved: row.attendee_approved,
            attendee_checked_in: row.attendee_checked_in,
            speaker_applied: row.speaker_applied,
            speaker_approved: row.speaker_approved,
            feedback_submitted: row.feedback_response_count,
        },
        ops_friction: AdminOpsFrictionView {
            pending_applications_count: row.pending_applications_count,
            rejected_applications_count: row.rejected_applications_count,
            waitlisted_registrations_count: row.waitlisted_registrations_count,
            cancelled_registrations_count: row.cancelled_registrations_count,
            reconfirmation_requested_count: row.reconfirmation_requested_count,
            reconfirmation_confirmed_count: row.reconfirmation_confirmed_count,
            reconfirmation_declined_count: row.reconfirmation_declined_count,
            reconfirmation_expired_count: row.reconfirmation_expired_count,
            no_show_count: row.tracked_no_show_count,
            no_show_rate_pct,
            median_approval_latency_hours: row.median_approval_latency_hours,
        },
    })
}

#[derive(Debug, FromQueryResult)]
struct SpeakerDomainRow {
    total_submissions: i64,
    approved_submissions: i64,
    rejected_submissions: i64,
    pending_submissions: i64,
    unique_approved_speakers: i64,
    first_time_speakers: i64,
    repeat_speakers: i64,
    co_speakers_approved: i64,
    submissions_with_slides: i64,
    submissions_with_recording: i64,
    submissions_with_repo: i64,
    delivered_talks_completed: i64,
}

#[derive(Debug, Clone)]
pub struct SpeakerDomainBundle {
    pub admin: AdminSpeakerAnalyticsView,
    pub public: PublicSpeakerImpactView,
}

pub async fn load_speaker_domain(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
) -> Result<SpeakerDomainBundle, AppError> {
    let sql = "WITH window_events AS (
            SELECT e.id, e.status
            FROM events e
            WHERE e.status IN ('published', 'completed')
              AND ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
        ),
        window_speakers AS (
            SELECT DISTINCT ep.user_id
            FROM event_participations ep
            JOIN window_events we ON we.id = ep.event_id
            WHERE ep.participation_type IN ('speaker', 'co_speaker')
              AND ep.status = 'approved'
        ),
        speaker_lifetime AS (
            SELECT ep.user_id, COUNT(DISTINCT e.id)::bigint AS lifetime_speaker_events
            FROM event_participations ep
            JOIN events e ON e.id = ep.event_id
            WHERE e.status IN ('published', 'completed')
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
              AND ep.participation_type IN ('speaker', 'co_speaker')
              AND ep.status = 'approved'
            GROUP BY ep.user_id
        ),
        sub_stats AS (
            SELECT
                COUNT(ss.id)::bigint AS total_submissions,
                COUNT(ss.id) FILTER (WHERE ep.status = 'approved')::bigint AS approved_submissions,
                COUNT(ss.id) FILTER (WHERE ep.status IN ('rejected', 'revoked'))::bigint AS rejected_submissions,
                COUNT(ss.id) FILTER (WHERE ep.status IN ('pending', 'revision_requested'))::bigint AS pending_submissions,
                COUNT(ss.id) FILTER (
                    WHERE ep.status = 'approved' AND we.status = 'completed'
                )::bigint AS delivered_talks_completed,
                COUNT(DISTINCT ss.id) FILTER (
                    WHERE ep.status = 'approved'
                      AND EXISTS (
                          SELECT 1 FROM speaker_submission_files ssf
                          WHERE ssf.submission_id = ss.id AND ssf.status = 'active'
                      )
                )::bigint AS submissions_with_slides,
                COUNT(DISTINCT ss.id) FILTER (
                    WHERE ep.status = 'approved'
                      AND NULLIF(btrim(COALESCE(ss.recording_url, '')), '') IS NOT NULL
                )::bigint AS submissions_with_recording,
                COUNT(DISTINCT ss.id) FILTER (
                    WHERE ep.status = 'approved'
                      AND NULLIF(btrim(COALESCE(ss.repo_url, '')), '') IS NOT NULL
                )::bigint AS submissions_with_repo
            FROM speaker_submissions ss
            JOIN event_participations ep ON ep.id = ss.participation_id
            JOIN window_events we ON we.id = ep.event_id
        )
        SELECT
            (SELECT total_submissions FROM sub_stats) AS total_submissions,
            (SELECT approved_submissions FROM sub_stats) AS approved_submissions,
            (SELECT rejected_submissions FROM sub_stats) AS rejected_submissions,
            (SELECT pending_submissions FROM sub_stats) AS pending_submissions,
            COUNT(ws.user_id)::bigint AS unique_approved_speakers,
            COUNT(ws.user_id) FILTER (WHERE COALESCE(sl.lifetime_speaker_events, 0) <= 1)::bigint AS first_time_speakers,
            COUNT(ws.user_id) FILTER (WHERE COALESCE(sl.lifetime_speaker_events, 0) >= 2)::bigint AS repeat_speakers,
            (
                SELECT COUNT(DISTINCT ep.id)::bigint
                FROM event_participations ep
                JOIN window_events we ON we.id = ep.event_id
                WHERE ep.participation_type = 'co_speaker' AND ep.status = 'approved'
            ) AS co_speakers_approved,
            (SELECT submissions_with_slides FROM sub_stats) AS submissions_with_slides,
            (SELECT submissions_with_recording FROM sub_stats) AS submissions_with_recording,
            (SELECT submissions_with_repo FROM sub_stats) AS submissions_with_repo,
            (SELECT delivered_talks_completed FROM sub_stats) AS delivered_talks_completed
        FROM window_speakers ws
        LEFT JOIN speaker_lifetime sl ON sl.user_id = ws.user_id";

    let row = SpeakerDomainRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        vec![months_opt.into(), series_db_id.into()],
    ))
    .one(db)
    .await?
    .ok_or_else(|| AppError::Internal("speaker analytics returned no rows".to_string()))?;

    let approval_rate_pct = round_pct(row.approved_submissions, row.total_submissions);

    Ok(SpeakerDomainBundle {
        admin: AdminSpeakerAnalyticsView {
            total_submissions: row.total_submissions,
            approved_submissions: row.approved_submissions,
            rejected_submissions: row.rejected_submissions,
            pending_submissions: row.pending_submissions,
            approval_rate_pct,
            unique_approved_speakers: row.unique_approved_speakers,
            first_time_speakers: row.first_time_speakers,
            repeat_speakers: row.repeat_speakers,
            co_speakers_approved: row.co_speakers_approved,
            submissions_with_slides: row.submissions_with_slides,
            submissions_with_recording: row.submissions_with_recording,
            submissions_with_repo: row.submissions_with_repo,
        },
        public: PublicSpeakerImpactView {
            unique_speakers: row.unique_approved_speakers,
            first_time_speakers: row.first_time_speakers,
            returning_speakers: row.repeat_speakers,
            total_talks_delivered: row.delivered_talks_completed,
        },
    })
}

#[derive(Debug, FromQueryResult)]
struct VolunteerRow {
    total_roles: i64,
    total_capacity: i64,
    approved_assignments: i64,
    completed_assignments: i64,
    no_show_assignments: i64,
    settled_or_completed_event_approved: i64,
    unique_volunteers: i64,
    volunteer_hours: f64,
}

#[derive(Debug, Clone)]
pub struct VolunteerDomainBundle {
    pub admin: AdminVolunteerAnalyticsView,
    pub public: PublicVolunteerImpactView,
}

pub async fn load_volunteer_domain(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
    flags: &RegclassFlags,
) -> Result<VolunteerDomainBundle, AppError> {
    if !flags.has_volunteers {
        return Ok(VolunteerDomainBundle {
            admin: AdminVolunteerAnalyticsView {
                total_roles: 0,
                total_capacity: 0,
                approved_assignments: 0,
                completed_assignments: 0,
                no_show_assignments: 0,
                unique_volunteers: 0,
                role_fill_rate_pct: 0.0,
                completion_rate_pct: 0.0,
                volunteer_hours: 0.0,
            },
            public: PublicVolunteerImpactView {
                unique_volunteers: 0,
                completed_shifts: 0,
                volunteer_hours: 0.0,
            },
        });
    }

    let sql = "WITH window_events AS (
            SELECT e.id, e.status, e.starts_at, e.ends_at
            FROM events e
            WHERE e.status IN ('published', 'completed')
              AND ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
        )
        SELECT
            (SELECT COUNT(*)::bigint FROM event_volunteer_roles evr JOIN window_events we ON we.id = evr.event_id WHERE evr.status <> 'archived') AS total_roles,
            (SELECT COALESCE(SUM(evr.capacity), 0)::bigint FROM event_volunteer_roles evr JOIN window_events we ON we.id = evr.event_id WHERE evr.status <> 'archived') AS total_capacity,
            COUNT(eva.id) FILTER (WHERE eva.status IN ('approved', 'completed', 'no_show'))::bigint AS approved_assignments,
            COUNT(eva.id) FILTER (WHERE eva.status = 'completed')::bigint AS completed_assignments,
            COUNT(eva.id) FILTER (WHERE eva.status = 'no_show')::bigint AS no_show_assignments,
            COUNT(eva.id) FILTER (
                WHERE eva.status IN ('completed', 'no_show')
                   OR (we.status = 'completed' AND eva.status = 'approved')
            )::bigint AS settled_or_completed_event_approved,
            COUNT(DISTINCT eva.user_id) FILTER (WHERE eva.status IN ('approved', 'completed'))::bigint AS unique_volunteers,
            ROUND(
                (COALESCE(SUM(
                    CASE
                        WHEN eva.status = 'completed'
                        THEN LEAST(
                            480.0::double precision,
                            GREATEST(
                                0.0::double precision,
                                EXTRACT(EPOCH FROM (we.ends_at - we.starts_at))::double precision / 60.0::double precision
                            )
                        ) / 60.0::double precision
                        ELSE 0.0::double precision
                    END
                ), 0.0::double precision))::numeric,
                2
            )::double precision AS volunteer_hours
        FROM event_volunteer_assignments eva
        JOIN window_events we ON we.id = eva.event_id";

    let row = VolunteerRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        vec![months_opt.into(), series_db_id.into()],
    ))
    .one(db)
    .await?
    .ok_or_else(|| AppError::Internal("volunteer analytics returned no rows".to_string()))?;

    let active_filled = row.approved_assignments - row.no_show_assignments;
    let role_fill_rate_pct = round_pct(active_filled.max(0), row.total_capacity);
    let completion_rate_pct = round_pct(
        row.completed_assignments,
        row.settled_or_completed_event_approved,
    );

    Ok(VolunteerDomainBundle {
        admin: AdminVolunteerAnalyticsView {
            total_roles: row.total_roles,
            total_capacity: row.total_capacity,
            approved_assignments: row.approved_assignments,
            completed_assignments: row.completed_assignments,
            no_show_assignments: row.no_show_assignments,
            unique_volunteers: row.unique_volunteers,
            role_fill_rate_pct,
            completion_rate_pct,
            volunteer_hours: row.volunteer_hours,
        },
        public: PublicVolunteerImpactView {
            unique_volunteers: row.unique_volunteers,
            completed_shifts: row.completed_assignments,
            volunteer_hours: row.volunteer_hours,
        },
    })
}

#[derive(Debug, FromQueryResult)]
struct ResourceSummaryRow {
    published_curated_resources: i64,
    healthy_curated: i64,
    broken_curated: i64,
    curated_access_count: i64,
    published_slides: i64,
    published_recordings: i64,
    published_repositories: i64,
    supplemental_guides: i64,
    derived_access_count: i64,
}

#[derive(Debug, FromQueryResult)]
struct ResourceCategoryRow {
    label: String,
    count: i64,
}

#[derive(Debug, Clone)]
pub struct ResourceDomainBundle {
    pub admin: AdminResourceAnalyticsView,
    pub public: PublicResourceImpactView,
}

pub async fn load_resource_domain(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
    flags: &RegclassFlags,
    min_public_access_threshold: i64,
) -> Result<ResourceDomainBundle, AppError> {
    let curated_cte = if flags.has_resources {
        "curated AS (
            SELECT
                COUNT(*)::bigint AS published_curated_resources,
                COUNT(*) FILTER (WHERE cr.health_status <> 'broken')::bigint AS healthy_curated,
                COUNT(*) FILTER (WHERE cr.health_status = 'broken')::bigint AS broken_curated,
                COALESCE(SUM(cr.access_count) FILTER (WHERE cr.health_status <> 'broken'), 0)::bigint AS curated_access_count
            FROM community_resources cr
            WHERE cr.status = 'published'
              AND ($1::int IS NULL OR cr.published_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR cr.series_id = $2::bigint)
        )"
    } else {
        "curated AS (
            SELECT
                0::bigint AS published_curated_resources,
                0::bigint AS healthy_curated,
                0::bigint AS broken_curated,
                0::bigint AS curated_access_count
        )"
    };

    let derived_access_sql = if flags.has_resource_counters {
        "COALESCE((
            SELECT SUM(rac.access_count)::bigint
            FROM resource_access_counters rac
            WHERE rac.source_kind IN (
                'speaker_slide', 'speaker_recording', 'speaker_repo',
                'event_recording', 'event_recap', 'photo_album'
            )
        ), 0::bigint)"
    } else {
        "0::bigint"
    };

    let album_count_sql = if flags.has_photo_albums {
        "(SELECT COUNT(*)::bigint
          FROM event_photo_albums epa
          JOIN window_events we ON we.id = epa.event_id
          WHERE epa.visibility = 'public' AND we.starts_at <= now())"
    } else {
        "0::bigint"
    };

    let summary_sql = format!(
        "WITH window_events AS (
            SELECT e.id, e.starts_at, e.recording_url, e.recap_markdown
            FROM events e
            WHERE e.status IN ('published', 'completed')
              AND ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
        ),
        {curated_cte}
        SELECT
            (SELECT published_curated_resources FROM curated) AS published_curated_resources,
            (SELECT healthy_curated FROM curated) AS healthy_curated,
            (SELECT broken_curated FROM curated) AS broken_curated,
            (SELECT curated_access_count FROM curated) AS curated_access_count,
            (
                SELECT COUNT(DISTINCT ss.id)::bigint
                FROM speaker_submissions ss
                JOIN event_participations ep ON ep.id = ss.participation_id
                JOIN window_events we ON we.id = ep.event_id
                JOIN users u ON u.id = ep.user_id
                WHERE ep.participation_type = 'speaker'
                  AND ep.status = 'approved'
                  AND u.status = 'active'
                  AND we.starts_at <= now()
                  AND ss.speaker_share_slides = true
                  AND ss.admin_share_slides_approved = true
                  AND EXISTS (
                      SELECT 1 FROM speaker_submission_files ssf
                      WHERE ssf.submission_id = ss.id AND ssf.status = 'active'
                  )
            ) AS published_slides,
            (
                (SELECT COUNT(DISTINCT ss.id)::bigint
                 FROM speaker_submissions ss
                 JOIN event_participations ep ON ep.id = ss.participation_id
                 JOIN window_events we ON we.id = ep.event_id
                 WHERE ep.participation_type = 'speaker'
                   AND ep.status = 'approved'
                   AND we.starts_at <= now()
                   AND ss.recording_url IS NOT NULL AND btrim(ss.recording_url) <> '')
                +
                (SELECT COUNT(*)::bigint
                 FROM window_events we
                 WHERE we.starts_at <= now()
                   AND we.recording_url IS NOT NULL AND btrim(we.recording_url) <> '')
            ) AS published_recordings,
            (
                SELECT COUNT(DISTINCT ss.id)::bigint
                FROM speaker_submissions ss
                JOIN event_participations ep ON ep.id = ss.participation_id
                JOIN window_events we ON we.id = ep.event_id
                WHERE ep.participation_type = 'speaker'
                  AND ep.status = 'approved'
                  AND we.starts_at <= now()
                  AND ss.repo_url IS NOT NULL AND btrim(ss.repo_url) <> ''
            ) AS published_repositories,
            (
                (SELECT COUNT(*)::bigint
                 FROM window_events we
                 WHERE we.starts_at <= now()
                   AND we.recap_markdown IS NOT NULL AND btrim(we.recap_markdown) <> '')
                + {album_count_sql}
            ) AS supplemental_guides,
            {derived_access_sql} AS derived_access_count"
    );

    let row = ResourceSummaryRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        summary_sql,
        vec![months_opt.into(), series_db_id.into()],
    ))
    .one(db)
    .await?
    .ok_or_else(|| AppError::Internal("resource analytics returned no rows".to_string()))?;

    let mut top_categories = if flags.has_resources {
        ResourceCategoryRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT cr.resource_kind AS label, COUNT(*)::bigint AS count
             FROM community_resources cr
             WHERE cr.status = 'published'
               AND cr.health_status <> 'broken'
               AND ($1::int IS NULL OR cr.published_at >= now() - make_interval(months => $1::int))
               AND ($2::bigint IS NULL OR cr.series_id = $2::bigint)
             GROUP BY cr.resource_kind
             ORDER BY count DESC, cr.resource_kind ASC
             LIMIT 6",
            vec![months_opt.into(), series_db_id.into()],
        ))
        .all(db)
        .await?
        .into_iter()
        .map(|r| AdminDistributionBucketView {
            label: r.label,
            count: r.count,
        })
        .collect::<Vec<_>>()
    } else {
        Vec::new()
    };

    if top_categories.is_empty() && (row.published_slides + row.published_recordings + row.published_repositories > 0) {
        if row.published_slides > 0 {
            top_categories.push(AdminDistributionBucketView {
                label: "slide".to_string(),
                count: row.published_slides,
            });
        }
        if row.published_recordings > 0 {
            top_categories.push(AdminDistributionBucketView {
                label: "recording".to_string(),
                count: row.published_recordings,
            });
        }
        if row.published_repositories > 0 {
            top_categories.push(AdminDistributionBucketView {
                label: "repo".to_string(),
                count: row.published_repositories,
            });
        }
    }

    let derived_items = row.published_slides
        + row.published_recordings
        + row.published_repositories
        + row.supplemental_guides;
    let total_federated_resources = row.published_curated_resources + derived_items;
    let healthy_resources = row.healthy_curated + derived_items;
    let total_resource_accesses = row.curated_access_count + row.derived_access_count;
    let public_total_accesses = if total_resource_accesses >= min_public_access_threshold {
        Some(total_resource_accesses)
    } else {
        None
    };

    Ok(ResourceDomainBundle {
        admin: AdminResourceAnalyticsView {
            published_curated_resources: row.published_curated_resources,
            total_federated_resources,
            curated_access_count: row.curated_access_count,
            derived_access_count: row.derived_access_count,
            total_resource_accesses,
            healthy_resources,
            broken_resources: row.broken_curated,
            top_categories,
        },
        public: PublicResourceImpactView {
            published_resources_total: total_federated_resources,
            published_slides: row.published_slides,
            published_recordings: row.published_recordings,
            published_repositories: row.published_repositories,
            supplemental_guides: row.published_curated_resources + row.supplemental_guides,
            total_resource_accesses: public_total_accesses,
        },
    })
}

#[derive(Debug, FromQueryResult)]
struct TopicSummaryRow {
    total_requests: i64,
    open_requests: i64,
    accepted_for_cfp_requests: i64,
    scheduled_requests: i64,
    delivered_requests: i64,
    total_votes: i64,
    unique_voters: i64,
}

#[derive(Debug, FromQueryResult)]
struct TopicHighlightRow {
    title: String,
    status: String,
    votes_count: i64,
    is_delivered: bool,
}

#[derive(Debug, Clone)]
pub struct TopicDomainBundle {
    pub admin: AdminTopicAnalyticsView,
    pub public: PublicTopicImpactView,
}

pub async fn load_topic_domain(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    flags: &RegclassFlags,
) -> Result<TopicDomainBundle, AppError> {
    if !flags.has_topics {
        return Ok(TopicDomainBundle {
            admin: AdminTopicAnalyticsView {
                total_requests: 0,
                open_requests: 0,
                accepted_for_cfp_requests: 0,
                scheduled_requests: 0,
                delivered_requests: 0,
                total_votes: 0,
                unique_voters: 0,
                delivery_rate_pct: 0.0,
                top_topics: Vec::new(),
            },
            public: PublicTopicImpactView {
                topics_suggested: 0,
                topics_delivered: 0,
                total_votes: 0,
                fulfillment_rate_pct: 0.0,
            },
        });
    }

    let base_cte = "WITH active_topics AS (
            SELECT
                ctr.id,
                ctr.title,
                ctr.status,
                ctr.vote_count,
                (
                    (ctr.target_event_id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM events ev
                        WHERE ev.id = ctr.target_event_id
                          AND ev.status = 'completed'
                    ))
                    OR EXISTS (
                        SELECT 1
                        FROM speaker_submissions ss
                        JOIN event_participations ep ON ep.id = ss.participation_id
                        JOIN events ev ON ev.id = ep.event_id
                        WHERE ss.topic_request_id = ctr.id
                          AND ep.status = 'approved'
                          AND ev.status = 'completed'
                    )
                ) AS is_delivered
            FROM community_topic_requests ctr
            WHERE ctr.status <> 'withdrawn'
              AND ctr.merged_into_topic_id IS NULL
              AND ($1::int IS NULL
                   OR ctr.created_at >= now() - make_interval(months => $1::int)
                   OR ctr.updated_at >= now() - make_interval(months => $1::int))
        )";

    let summary_sql = format!(
        "{base_cte}
        SELECT
            COUNT(*)::bigint AS total_requests,
            COUNT(*) FILTER (WHERE status = 'open')::bigint AS open_requests,
            COUNT(*) FILTER (WHERE status = 'accepted_for_cfp')::bigint AS accepted_for_cfp_requests,
            COUNT(*) FILTER (WHERE status = 'scheduled')::bigint AS scheduled_requests,
            COUNT(*) FILTER (WHERE is_delivered)::bigint AS delivered_requests,
            COALESCE(SUM(vote_count), 0)::bigint AS total_votes,
            COALESCE((
                SELECT COUNT(DISTINCT ctv.user_id)::bigint
                FROM community_topic_votes ctv
                JOIN active_topics at ON at.id = ctv.topic_request_id
            ), 0::bigint) AS unique_voters
        FROM active_topics"
    );

    let row = TopicSummaryRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        summary_sql,
        vec![months_opt.into()],
    ))
    .one(db)
    .await?
    .ok_or_else(|| AppError::Internal("topic analytics returned no rows".to_string()))?;

    let top_sql = format!(
        "{base_cte}
        SELECT
            title,
            status,
            vote_count::bigint AS votes_count,
            is_delivered
        FROM active_topics
        ORDER BY vote_count DESC, is_delivered DESC, id ASC
        LIMIT 8"
    );

    let top_topics = TopicHighlightRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        top_sql,
        vec![months_opt.into()],
    ))
    .all(db)
    .await?
    .into_iter()
    .map(|r| AdminTopicHighlightView {
        title: r.title,
        status: r.status,
        votes_count: r.votes_count,
        is_delivered: r.is_delivered,
    })
    .collect();

    let delivery_rate_pct = round_pct(row.delivered_requests, row.total_requests);

    Ok(TopicDomainBundle {
        admin: AdminTopicAnalyticsView {
            total_requests: row.total_requests,
            open_requests: row.open_requests,
            accepted_for_cfp_requests: row.accepted_for_cfp_requests,
            scheduled_requests: row.scheduled_requests,
            delivered_requests: row.delivered_requests,
            total_votes: row.total_votes,
            unique_voters: row.unique_voters,
            delivery_rate_pct,
            top_topics,
        },
        public: PublicTopicImpactView {
            topics_suggested: row.total_requests,
            topics_delivered: row.delivered_requests,
            total_votes: row.total_votes,
            fulfillment_rate_pct: delivery_rate_pct,
        },
    })
}

#[derive(Debug, FromQueryResult)]
struct EngagementRow {
    total_qa_questions: i64,
    answered_qa_questions: i64,
    total_reactions: i64,
    total_polls: i64,
    total_poll_votes: i64,
    total_feedback_responses: i64,
    avg_feedback_rating: Option<f64>,
    total_photo_albums: i64,
    total_photos: i64,
}

pub async fn load_engagement_domain(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
    flags: &RegclassFlags,
) -> Result<AdminEngagementAnalyticsView, AppError> {
    let polls_count_sql = if flags.has_polls {
        "(SELECT COUNT(*)::bigint FROM event_polls p JOIN window_events we ON we.id = p.event_id WHERE p.status <> 'archived')"
    } else {
        "0::bigint"
    };
    let poll_votes_sql = if flags.has_polls {
        "(SELECT COUNT(*)::bigint FROM event_poll_vote_submissions v JOIN window_events we ON we.id = v.event_id)"
    } else {
        "0::bigint"
    };
    let albums_sql = if flags.has_photo_albums {
        "(SELECT COUNT(*)::bigint FROM event_photo_albums a JOIN window_events we ON we.id = a.event_id WHERE a.visibility = 'public')"
    } else {
        "0::bigint"
    };
    let photos_sql = if flags.has_photo_albums {
        "(SELECT COUNT(*)::bigint FROM event_photos ph JOIN window_events we ON we.id = ph.event_id WHERE ph.status = 'active')"
    } else {
        "0::bigint"
    };

    let sql = format!(
        "WITH window_events AS (
            SELECT e.id
            FROM events e
            WHERE e.status IN ('published', 'completed')
              AND ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
        )
        SELECT
            (SELECT COUNT(*)::bigint FROM event_questions q JOIN window_events we ON we.id = q.event_id) AS total_qa_questions,
            (SELECT COUNT(*)::bigint FROM event_questions q JOIN window_events we ON we.id = q.event_id WHERE q.status = 'answered' OR q.answered_at IS NOT NULL) AS answered_qa_questions,
            (SELECT COUNT(*)::bigint FROM event_reactions r JOIN window_events we ON we.id = r.event_id) AS total_reactions,
            {polls_count_sql} AS total_polls,
            {poll_votes_sql} AS total_poll_votes,
            (SELECT COUNT(*)::bigint FROM event_feedbacks fb JOIN window_events we ON we.id = fb.event_id) AS total_feedback_responses,
            (SELECT ROUND(AVG(fb.overall_rating)::numeric, 2)::double precision FROM event_feedbacks fb JOIN window_events we ON we.id = fb.event_id) AS avg_feedback_rating,
            {albums_sql} AS total_photo_albums,
            {photos_sql} AS total_photos"
    );

    let row = EngagementRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        vec![months_opt.into(), series_db_id.into()],
    ))
    .one(db)
    .await?
    .ok_or_else(|| AppError::Internal("engagement analytics returned no rows".to_string()))?;

    Ok(AdminEngagementAnalyticsView {
        total_qa_questions: row.total_qa_questions,
        answered_qa_questions: row.answered_qa_questions,
        total_reactions: row.total_reactions,
        total_polls: row.total_polls,
        total_poll_votes: row.total_poll_votes,
        total_feedback_responses: row.total_feedback_responses,
        avg_feedback_rating: row.avg_feedback_rating,
        total_photo_albums: row.total_photo_albums,
        total_photos: row.total_photos,
    })
}

#[derive(Debug, FromQueryResult)]
struct AttributionChannelRow {
    source: String,
    registrations_count: i64,
    check_ins_count: i64,
}

pub async fn load_attribution_channels(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
    flags: &RegclassFlags,
) -> Result<Vec<AdminAttributionChannelView>, AppError> {
    if !flags.has_attributions {
        return Ok(Vec::new());
    }

    let sql = "WITH window_events AS (
            SELECT e.id
            FROM events e
            WHERE e.status IN ('published', 'completed')
              AND ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
        )
        SELECT
            CASE
                WHEN ea.source_channel = 'utm'
                 AND NULLIF(btrim(COALESCE(ea.utm_source, '')), '') IS NOT NULL
                THEN btrim(ea.utm_source)
                WHEN ea.source_channel = 'self_reported'
                 AND NULLIF(btrim(COALESCE(ea.self_reported_source, '')), '') IS NOT NULL
                THEN btrim(ea.self_reported_source)
                ELSE ea.source_channel::text
            END AS source,
            COUNT(DISTINCT ep.id)::bigint AS registrations_count,
            COUNT(DISTINCT ci.id)::bigint AS check_ins_count
        FROM event_attributions ea
        JOIN window_events we ON we.id = ea.event_id
        JOIN event_participations ep
          ON (
              ep.id = ea.participation_id
              OR (ea.participation_id IS NULL AND ep.event_id = ea.event_id AND ep.user_id = ea.user_id)
          )
         AND ep.participation_type = 'attendee'
         AND ep.status = 'registered'
        LEFT JOIN event_check_ins ci
          ON ci.event_id = ep.event_id
         AND ci.user_id = ep.user_id
        GROUP BY 1
        ORDER BY registrations_count DESC, check_ins_count DESC, source ASC
        LIMIT 12";

    let rows = AttributionChannelRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        vec![months_opt.into(), series_db_id.into()],
    ))
    .all(db)
    .await?;

    let total_regs: i64 = rows.iter().map(|r| r.registrations_count).sum();
    Ok(rows
        .into_iter()
        .map(|r| AdminAttributionChannelView {
            source: r.source,
            registrations_count: r.registrations_count,
            check_ins_count: r.check_ins_count,
            check_in_rate_pct: round_pct(r.check_ins_count, r.registrations_count),
            share_of_registrations_pct: round_pct(r.registrations_count, total_regs),
        })
        .collect())
}

#[derive(Debug, FromQueryResult)]
struct SeriesPerfRow {
    id: Uuid,
    slug: String,
    title: String,
    events_count: i64,
    total_registered: i64,
    total_checked_in: i64,
    unique_participants: i64,
    knowledge_sharing_hours: f64,
}

#[derive(Debug, Clone)]
pub struct SeriesDomainBundle {
    pub admin: Vec<AnalyticsSeriesPerformanceView>,
    pub public: Vec<PublicSeriesHighlightView>,
}

pub async fn load_series_breakdown(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
) -> Result<SeriesDomainBundle, AppError> {
    let sql = "WITH window_events AS (
            SELECT e.id, e.series_id, e.status
            FROM events e
            WHERE e.status IN ('published', 'completed')
              AND ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
              AND e.series_id IS NOT NULL
        ),
        talk_hours_by_series AS (
            SELECT
                we.series_id,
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
            JOIN speaker_submissions ss ON ss.participation_id = ep.id
            WHERE we.status = 'completed'
            GROUP BY we.series_id
        )
        SELECT
            es.pid AS id,
            es.slug,
            es.title,
            COUNT(DISTINCT we.id)::bigint AS events_count,
            COUNT(DISTINCT ep.id) FILTER (WHERE ep.participation_type = 'attendee' AND ep.status = 'registered')::bigint AS total_registered,
            COUNT(DISTINCT ci.id)::bigint AS total_checked_in,
            COUNT(DISTINCT ep.user_id) FILTER (
                WHERE (ep.participation_type = 'attendee' AND ep.status = 'registered')
                   OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
            )::bigint AS unique_participants,
            COALESCE(MAX(th.knowledge_sharing_hours), 0.0::double precision) AS knowledge_sharing_hours
        FROM event_series es
        JOIN window_events we ON we.series_id = es.id
        LEFT JOIN event_participations ep ON ep.event_id = we.id
        LEFT JOIN event_check_ins ci ON ci.event_id = we.id
        LEFT JOIN talk_hours_by_series th ON th.series_id = es.id
        GROUP BY es.id, es.pid, es.slug, es.title
        ORDER BY events_count DESC, unique_participants DESC, es.title ASC
        LIMIT 25";

    let rows = SeriesPerfRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        vec![months_opt.into(), series_db_id.into()],
    ))
    .all(db)
    .await?;

    let mut admin = Vec::with_capacity(rows.len());
    let mut public = Vec::with_capacity(rows.len().min(8));
    for r in rows {
        let check_in_rate_pct = round_pct(r.total_checked_in, r.total_registered);
        admin.push(AnalyticsSeriesPerformanceView {
            id: r.id,
            slug: r.slug.clone(),
            title: r.title.clone(),
            events_count: r.events_count,
            total_registered: r.total_registered,
            total_checked_in: r.total_checked_in,
            check_in_rate_pct,
        });
        if public.len() < 8 {
            public.push(PublicSeriesHighlightView {
                id: r.id,
                slug: r.slug,
                title: r.title,
                events_count: r.events_count,
                unique_participants: r.unique_participants,
                knowledge_sharing_hours: round_1(r.knowledge_sharing_hours),
            });
        }
    }

    Ok(SeriesDomainBundle { admin, public })
}

#[derive(Debug, FromQueryResult)]
struct TagPerfRow {
    tag: String,
    events_count: i64,
    total_registered: i64,
    total_checked_in: i64,
    unique_participants: i64,
}

#[derive(Debug, Clone)]
pub struct TagDomainBundle {
    pub admin: Vec<AnalyticsTagPerformanceView>,
    pub public: Vec<PublicTagImpactView>,
}

pub async fn load_tag_breakdown(
    db: &DatabaseConnection,
    months_opt: Option<i32>,
    series_db_id: Option<i64>,
) -> Result<TagDomainBundle, AppError> {
    let sql = "WITH tagged_events AS (
            SELECT
                e.id,
                LOWER(btrim(tag_raw)) AS tag
            FROM events e
            CROSS JOIN LATERAL UNNEST(e.topic_tags) AS tag_raw
            WHERE e.status IN ('published', 'completed')
              AND ($1::int IS NULL OR e.starts_at >= now() - make_interval(months => $1::int))
              AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
              AND btrim(tag_raw) <> ''
        )
        SELECT
            te.tag,
            COUNT(DISTINCT te.id)::bigint AS events_count,
            COUNT(DISTINCT ep.id) FILTER (WHERE ep.participation_type = 'attendee' AND ep.status = 'registered')::bigint AS total_registered,
            COUNT(DISTINCT ci.id)::bigint AS total_checked_in,
            COUNT(DISTINCT ep.user_id) FILTER (
                WHERE (ep.participation_type = 'attendee' AND ep.status = 'registered')
                   OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
            )::bigint AS unique_participants
        FROM tagged_events te
        LEFT JOIN event_participations ep ON ep.event_id = te.id
        LEFT JOIN event_check_ins ci ON ci.event_id = te.id
        GROUP BY te.tag
        ORDER BY events_count DESC, unique_participants DESC, te.tag ASC
        LIMIT 25";

    let rows = TagPerfRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        vec![months_opt.into(), series_db_id.into()],
    ))
    .all(db)
    .await?;

    let mut admin = Vec::with_capacity(rows.len());
    let mut public = Vec::new();
    for r in rows {
        // K-anonymity guard for public tag facets: require at least 2 distinct events.
        if r.events_count >= 2 && public.len() < 12 {
            public.push(PublicTagImpactView {
                tag: r.tag.clone(),
                events_count: r.events_count,
                unique_participants: r.unique_participants,
            });
        }
        admin.push(AnalyticsTagPerformanceView {
            tag: r.tag,
            events_count: r.events_count,
            total_registered: r.total_registered,
            total_checked_in: r.total_checked_in,
        });
    }

    Ok(TagDomainBundle { admin, public })
}

pub async fn load_all_table_flags(db: &DatabaseConnection) -> Result<RegclassFlags, AppError> {
    load_table_flags(db).await
}

pub use RegclassFlags as AnalyticsTableFlags;
