//! PostgreSQL signal & candidate loaders for Personalized Event Recommendations (`P4-F06`).
//!
//! Enforces strict privacy and isolation invariants:
//! - Only first-party data owned by the platform is queried; zero cross-user or clickstream reads.
//! - When the viewer has `personalization_enabled == false`, all personal history, follows,
//!   profile interests, topic votes, and speaker profile queries are bypassed completely.
//! - Only `approved` speaker/co-speaker sessions contribute session tags or linked topic IDs so
//!   pending, rejected, withdrawn, or revoked CFP proposals can never leak into recommendations.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, FromQueryResult, QueryFilter, QueryOrder,
    QuerySelect, Statement,
};

use crate::{
    errors::AppError,
    models::_entities::{events, users},
    services::recommendations::scoring::{CandidateEvent, ViewerSignals},
};

const MAX_CANDIDATE_EVENTS: u64 = 200;

#[derive(Debug, FromQueryResult)]
struct EventIdRow {
    event_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct EventTagRow {
    event_id: i64,
    tag: String,
}

#[derive(Debug, FromQueryResult)]
struct EventTopicLinkRow {
    event_id: i64,
    topic_request_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct SeriesBonusRow {
    series_id: i64,
    bonus: i32,
}

#[derive(Debug, FromQueryResult)]
struct SeriesTitleRow {
    id: i64,
    title: String,
}

#[derive(Debug, FromQueryResult)]
struct TagRow {
    tag: String,
}

#[derive(Debug, FromQueryResult)]
struct NotifFollowRow {
    series_id: Option<i64>,
    topic_tag: Option<String>,
}

#[derive(Debug, FromQueryResult)]
struct PastEventRow {
    event_id: i64,
    series_id: Option<i64>,
}

#[derive(Debug, FromQueryResult)]
struct TopicIdRow {
    topic_request_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct BoolRow {
    flag: bool,
}

/// Load upcoming published candidate events plus optional viewer exclusion & preference signals.
///
/// # Errors
/// Propagates database query errors.
pub async fn load_recommendation_inputs<C: ConnectionTrait>(
    db: &C,
    viewer: Option<&users::Model>,
    now: DateTime<Utc>,
) -> Result<
    (
        Vec<events::Model>,
        Vec<CandidateEvent>,
        Option<ViewerSignals>,
    ),
    AppError,
> {
    let candidate_models = events::Entity::find()
        .filter(events::Column::Status.eq("published"))
        .filter(events::Column::EndsAt.gt(now))
        .order_by_asc(events::Column::StartsAt)
        .order_by_asc(events::Column::Id)
        .limit(MAX_CANDIDATE_EVENTS)
        .all(db)
        .await?;

    let viewer_signals = match viewer {
        None => None,
        Some(user) if !user.personalization_enabled => Some(ViewerSignals {
            personalization_enabled: false,
            ..ViewerSignals::default()
        }),
        Some(user) => Some(load_personal_signals(db, user.id).await?),
    };

    if candidate_models.is_empty() {
        return Ok((candidate_models, Vec::new(), viewer_signals));
    }

    let event_ids: Vec<i64> = candidate_models.iter().map(|e| e.id).collect();
    let series_ids: Vec<i64> = candidate_models
        .iter()
        .filter_map(|e| e.series_id)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();

    let (active_event_ids, restricted_event_ids) = match viewer {
        Some(user) => {
            let active = load_active_participation_event_ids(db, user.id, &event_ids).await?;
            let restricted = load_restricted_event_ids(db, user.id, &event_ids).await?;
            (active, restricted)
        }
        None => (HashSet::new(), HashSet::new()),
    };

    let approved_tags_by_event = load_approved_session_tags(db, &event_ids).await?;
    let linked_topics_by_event = load_linked_topic_request_ids(db, &event_ids).await?;
    let series_titles = load_series_titles(db, &series_ids).await?;
    let series_bonuses = load_series_popularity_bonuses(db, &series_ids).await?;

    let candidates = candidate_models
        .iter()
        .map(|model| CandidateEvent {
            event_id: model.id,
            pid: model.pid,
            title: model.title.clone(),
            starts_at: model.starts_at.to_utc(),
            ends_at: model.ends_at.to_utc(),
            status: model.status.clone(),
            registration_opens_at: model.registration_opens_at.map(|ts| ts.to_utc()),
            registration_closes_at: model.registration_closes_at.map(|ts| ts.to_utc()),
            speaker_applications_enabled: model.speaker_applications_enabled,
            speaker_application_closes_at: model
                .speaker_application_closes_at
                .map(|ts| ts.to_utc()),
            capacity: model.capacity,
            registered_count: model.registered_count,
            series_id: model.series_id,
            series_title: model
                .series_id
                .and_then(|sid| series_titles.get(&sid).cloned()),
            series_popularity_bonus: model
                .series_id
                .and_then(|sid| series_bonuses.get(&sid).copied())
                .unwrap_or(0),
            event_topic_tags: model.topic_tags.clone(),
            approved_session_tags: approved_tags_by_event
                .get(&model.id)
                .cloned()
                .unwrap_or_default(),
            linked_topic_request_ids: linked_topics_by_event
                .get(&model.id)
                .cloned()
                .unwrap_or_default(),
            viewer_is_active_participant: active_event_ids.contains(&model.id),
            viewer_is_restricted: restricted_event_ids.contains(&model.id),
        })
        .collect();

    Ok((candidate_models, candidates, viewer_signals))
}

async fn load_active_participation_event_ids<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    event_ids: &[i64],
) -> Result<HashSet<i64>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let rows = EventIdRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT DISTINCT event_id
         FROM event_participations
         WHERE user_id = $1
           AND event_id = ANY($2)
           AND status IN ('registered', 'pending', 'revision_requested', 'approved')",
        vec![user_id.into(), event_ids.to_vec().into()],
    ))
    .all(db)
    .await?;

    Ok(rows.into_iter().map(|r| r.event_id).collect())
}

async fn load_restricted_event_ids<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    event_ids: &[i64],
) -> Result<HashSet<i64>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let rows = EventIdRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT DISTINCT event_id
         FROM event_participation_restrictions
         WHERE user_id = $1
           AND event_id = ANY($2)
           AND status = 'active'
           AND lifted_at IS NULL",
        vec![user_id.into(), event_ids.to_vec().into()],
    ))
    .all(db)
    .await?;

    Ok(rows.into_iter().map(|r| r.event_id).collect())
}

async fn load_approved_session_tags<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
) -> Result<HashMap<i64, Vec<String>>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = EventTagRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT ep.event_id, unnest(ss.tags) AS tag
         FROM event_participations ep
         JOIN speaker_submissions ss ON ss.participation_id = ep.id
         WHERE ep.event_id = ANY($1)
           AND ep.participation_type = 'speaker'
           AND ep.status = 'approved'",
        vec![event_ids.to_vec().into()],
    ))
    .all(db)
    .await?;

    let mut out: HashMap<i64, Vec<String>> = HashMap::new();
    for row in rows {
        out.entry(row.event_id).or_default().push(row.tag);
    }
    Ok(out)
}

async fn load_linked_topic_request_ids<C: ConnectionTrait>(
    db: &C,
    event_ids: &[i64],
) -> Result<HashMap<i64, Vec<i64>>, AppError> {
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = EventTopicLinkRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT target_event_id AS event_id, id AS topic_request_id
         FROM community_topic_requests
         WHERE target_event_id = ANY($1)
           AND status NOT IN ('archived', 'withdrawn')
         UNION
         SELECT ep.event_id, ss.topic_request_id
         FROM event_participations ep
         JOIN speaker_submissions ss ON ss.participation_id = ep.id
         WHERE ep.event_id = ANY($1)
           AND ep.participation_type = 'speaker'
           AND ep.status = 'approved'
           AND ss.topic_request_id IS NOT NULL",
        vec![event_ids.to_vec().into()],
    ))
    .all(db)
    .await?;

    let mut out: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows {
        out.entry(row.event_id)
            .or_default()
            .push(row.topic_request_id);
    }
    Ok(out)
}

async fn load_series_titles<C: ConnectionTrait>(
    db: &C,
    series_ids: &[i64],
) -> Result<HashMap<i64, String>, AppError> {
    if series_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = SeriesTitleRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT id, title FROM event_series WHERE id = ANY($1)",
        vec![series_ids.to_vec().into()],
    ))
    .all(db)
    .await?;

    Ok(rows.into_iter().map(|r| (r.id, r.title)).collect())
}

async fn load_series_popularity_bonuses<C: ConnectionTrait>(
    db: &C,
    series_ids: &[i64],
) -> Result<HashMap<i64, i32>, AppError> {
    if series_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = SeriesBonusRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           e.series_id,
           LEAST(20, ROUND(COALESCE(AVG(COALESCE(cnt.check_in_count, 0)), 0))::integer) AS bonus
         FROM events e
         LEFT JOIN (
           SELECT event_id, COUNT(*)::bigint AS check_in_count
           FROM event_check_ins
           GROUP BY event_id
         ) cnt ON cnt.event_id = e.id
         WHERE e.series_id = ANY($1)
           AND e.status = 'completed'
         GROUP BY e.series_id",
        vec![series_ids.to_vec().into()],
    ))
    .all(db)
    .await?;

    Ok(rows.into_iter().map(|r| (r.series_id, r.bonus)).collect())
}

async fn load_personal_signals<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
) -> Result<ViewerSignals, AppError> {
    // S3: Explicit member interests (`users.interest_tags` from P4-F01 + `users.technical_interests`).
    let profile_tags: Vec<String> = TagRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT DISTINCT unnest(
           COALESCE(interest_tags, '{}'::text[]) || COALESCE(technical_interests, '{}'::text[])
         ) AS tag
         FROM users
         WHERE id = $1",
        vec![user_id.into()],
    ))
    .all(db)
    .await?
    .into_iter()
    .map(|r| r.tag)
    .collect();

    // S1 & S2: Active series/topic notification subscriptions.
    let follow_rows = NotifFollowRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT series_id, topic_tag
         FROM notification_preferences
         WHERE user_id = $1
           AND email_enabled = true
           AND (series_id IS NOT NULL OR topic_tag IS NOT NULL)",
        vec![user_id.into()],
    ))
    .all(db)
    .await?;

    let mut followed_series_ids = HashSet::new();
    let mut followed_topic_tags = Vec::new();
    for row in follow_rows {
        if let Some(sid) = row.series_id {
            followed_series_ids.insert(sid);
        }
        if let Some(tag) = row.topic_tag {
            followed_topic_tags.push(tag);
        }
    }

    // S4: Past checked-in or completed attendance history (trailing 24 months).
    let past_events = PastEventRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT DISTINCT e.id AS event_id, e.series_id
         FROM events e
         WHERE e.ends_at >= now() - interval '24 months'
           AND e.ends_at <= now()
           AND e.status IN ('published', 'completed')
           AND (
             EXISTS (
               SELECT 1 FROM event_check_ins eci
               WHERE eci.event_id = e.id AND eci.user_id = $1
             )
             OR (
               e.status = 'completed'
               AND EXISTS (
                 SELECT 1 FROM event_participations ep
                 WHERE ep.event_id = e.id
                   AND ep.user_id = $1
                   AND (
                     (ep.participation_type = 'attendee' AND ep.status = 'registered')
                     OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
                   )
               )
             )
           )",
        vec![user_id.into()],
    ))
    .all(db)
    .await?;

    let past_attended_series_ids: HashSet<i64> =
        past_events.iter().filter_map(|e| e.series_id).collect();
    let past_event_ids: Vec<i64> = past_events.into_iter().map(|e| e.event_id).collect();
    let past_attended_topic_tags = if past_event_ids.is_empty() {
        Vec::new()
    } else {
        TagRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT DISTINCT unnest(e.topic_tags) AS tag
             FROM events e
             WHERE e.id = ANY($1)
             UNION
             SELECT DISTINCT unnest(ss.tags) AS tag
             FROM event_participations ep
             JOIN speaker_submissions ss ON ss.participation_id = ep.id
             WHERE ep.event_id = ANY($1)
               AND ep.participation_type = 'speaker'
               AND ep.status = 'approved'",
            vec![past_event_ids.into()],
        ))
        .all(db)
        .await?
        .into_iter()
        .map(|r| r.tag)
        .collect()
    };

    // S5: Topic Bank votes & authored topic requests (trailing 18 months).
    let topic_id_rows = TopicIdRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT DISTINCT ctr.id AS topic_request_id
         FROM community_topic_requests ctr
         WHERE ctr.status NOT IN ('archived', 'withdrawn')
           AND (
             (ctr.author_user_id = $1 AND ctr.created_at >= now() - interval '18 months')
             OR EXISTS (
               SELECT 1 FROM community_topic_votes ctv
               WHERE ctv.topic_request_id = ctr.id
                 AND ctv.user_id = $1
                 AND ctv.created_at >= now() - interval '18 months'
             )
           )",
        vec![user_id.into()],
    ))
    .all(db)
    .await?;

    let topic_ids_vec: Vec<i64> = topic_id_rows.iter().map(|r| r.topic_request_id).collect();
    let voted_or_requested_topic_ids: HashSet<i64> = topic_ids_vec.iter().copied().collect();
    let voted_or_requested_topic_tags = if topic_ids_vec.is_empty() {
        Vec::new()
    } else {
        TagRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT DISTINCT unnest(ctr.tags) AS tag
             FROM community_topic_requests ctr
             WHERE ctr.id = ANY($1)",
            vec![topic_ids_vec.into()],
        ))
        .all(db)
        .await?
        .into_iter()
        .map(|r| r.tag)
        .collect()
    };

    // S6: Speaker eligibility & focus tags (prior approved talks or `speaker_profiles` row).
    let is_speaker_eligible = BoolRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT (
           EXISTS (SELECT 1 FROM speaker_profiles WHERE user_id = $1)
           OR EXISTS (
             SELECT 1 FROM event_participations
             WHERE user_id = $1
               AND participation_type IN ('speaker', 'co_speaker')
               AND status = 'approved'
           )
         ) AS flag",
        vec![user_id.into()],
    ))
    .one(db)
    .await?
    .is_some_and(|r| r.flag);

    let mut speaker_focus_tags = if is_speaker_eligible {
        TagRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT DISTINCT unnest(sp.expertise) AS tag
             FROM speaker_profiles sp
             WHERE sp.user_id = $1
             UNION
             SELECT DISTINCT unnest(ss.tags) AS tag
             FROM event_participations ep
             JOIN speaker_submissions ss ON ss.participation_id = ep.id
             WHERE ep.user_id = $1
               AND ep.participation_type = 'speaker'
               AND ep.status = 'approved'
             UNION
             SELECT DISTINCT unnest(ss.tags) AS tag
             FROM speaker_submission_co_speakers co
             JOIN speaker_submissions ss ON ss.id = co.submission_id
             JOIN event_participations ep ON ep.id = ss.participation_id
             WHERE co.user_id = $1
               AND co.status = 'accepted'
               AND ep.status = 'approved'",
            vec![user_id.into()],
        ))
        .all(db)
        .await?
        .into_iter()
        .map(|r| r.tag)
        .collect()
    } else {
        Vec::new()
    };
    if is_speaker_eligible {
        speaker_focus_tags.extend(profile_tags.iter().cloned());
    }

    Ok(ViewerSignals {
        personalization_enabled: true,
        followed_series_ids,
        followed_topic_tags,
        profile_interest_tags: profile_tags,
        past_attended_series_ids,
        past_attended_topic_tags,
        voted_or_requested_topic_ids,
        voted_or_requested_topic_tags,
        is_speaker_eligible,
        speaker_focus_tags,
    })
}
