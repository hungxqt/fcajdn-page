//! Co-speaker invitations and confirmed multi-speaker collaborators (`Finding 31`).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    sea_query::Expr, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, FromQueryResult,
    QueryFilter, QueryOrder, QuerySelect, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::speaker_submission_co_speakers::{
    self, ActiveModel, Column, Entity, Model, Relation,
};
use crate::models::profile_links::ProfilePlatform;

pub const MAX_CO_SPEAKERS_PER_SUBMISSION: usize = 4;

pub const STATUS_PENDING: &str = "pending";
pub const STATUS_ACCEPTED: &str = "accepted";
pub const STATUS_DECLINED: &str = "declined";
pub const STATUS_REVOKED: &str = "revoked";

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = ActiveValue::Set(Utc::now().fixed_offset());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

/// Hydrated co-speaker invitation row owned by the invited user.
#[derive(Debug, Clone, FromQueryResult)]
pub struct MyCoSpeakerInvitationRow {
    pub invite_pid: Uuid,
    pub invite_status: String,
    pub speaker_bio: Option<String>,
    pub responded_at: Option<DateTime<FixedOffset>>,
    pub created_at: DateTime<FixedOffset>,
    pub submission_pid: Uuid,
    pub submission_topic_title: String,
    pub submission_status: String,
    pub session_starts_at: Option<DateTime<FixedOffset>>,
    pub session_ends_at: Option<DateTime<FixedOffset>>,
    pub session_room: Option<String>,
    pub event_pid: Uuid,
    pub event_title: String,
    pub event_status: String,
    pub event_starts_at: DateTime<FixedOffset>,
    pub event_ends_at: DateTime<FixedOffset>,
    pub invited_by_pid: Uuid,
    pub invited_by_name: String,
    pub co_speaker_participation_pid: Option<Uuid>,
}

/// Portfolio talk entry when user participated as an accepted co-speaker on an approved public talk.
#[derive(Debug, Clone, FromQueryResult)]
pub struct CoSpeakerPortfolioTalkRow {
    pub submission_pid: Uuid,
    pub event_pid: Uuid,
    pub event_title: String,
    pub event_starts_at: DateTime<FixedOffset>,
    pub event_status: String,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub session_starts_at: Option<DateTime<FixedOffset>>,
    pub session_ends_at: Option<DateTime<FixedOffset>>,
    pub session_room: Option<String>,
    pub recording_url: Option<String>,
    pub repo_url: Option<String>,
}

/// Public program co-speaker entry loaded in batch for an event.
#[derive(Debug, Clone, FromQueryResult)]
pub struct PublicCoSpeakerEntryRow {
    pub submission_id: i64,
    pub user_id: i64,
    pub user_pid: Uuid,
    pub user_name: String,
    pub user_headline: Option<String>,
    pub co_speaker_bio: Option<String>,
    pub default_speaker_bio: Option<String>,
    pub github_url: Option<String>,
    pub linkedin_url: Option<String>,
    pub website_url: Option<String>,
}

impl Model {
    /// Find invitation by public UUID.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// Lock invitation row `FOR UPDATE` by public UUID inside a transaction.
    pub async fn find_by_pid_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Lock all co-speaker rows for a submission in ascending `id` order.
    pub async fn find_for_submission_for_update(
        tx: &DatabaseTransaction,
        submission_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// List all co-speaker rows for one submission in invitation order.
    pub async fn list_for_submission<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// Count active (`pending` or `accepted`) co-speakers on a submission.
    pub async fn count_active_for_submission<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
    ) -> ModelResult<usize> {
        let count = Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .filter(Column::Status.is_in([STATUS_PENDING, STATUS_ACCEPTED]))
            .count(db)
            .await?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    /// Return true if `(event_id, user_id)` still has any OTHER accepted co-speaker row on an
    /// approved primary submission for `event_id`.
    pub async fn has_other_accepted_approved_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
        exclude_submission_id: i64,
    ) -> ModelResult<bool> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT 1 AS hit
                 FROM speaker_submission_co_speakers cs
                 JOIN speaker_submissions ss ON ss.id = cs.submission_id
                 JOIN event_participations ep ON ep.id = ss.participation_id
                 WHERE cs.event_id = $1
                   AND cs.user_id = $2
                   AND cs.submission_id <> $3
                   AND cs.status = 'accepted'
                   AND ep.participation_type = 'speaker'
                   AND ep.status = 'approved'
                 LIMIT 1",
                vec![
                    event_id.into(),
                    user_id.into(),
                    exclude_submission_id.into(),
                ],
            ))
            .await?;
        Ok(row.is_some())
    }

    /// List all co-speaker invitations received by `user_id`.
    pub async fn list_invitations_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Vec<MyCoSpeakerInvitationRow>> {
        Ok(
            MyCoSpeakerInvitationRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT cs.pid AS invite_pid,
                    cs.status AS invite_status,
                    cs.speaker_bio,
                    cs.responded_at,
                    cs.created_at,
                    ss.pid AS submission_pid,
                    ss.topic_title AS submission_topic_title,
                    ep_sub.status AS submission_status,
                    ss.session_starts_at,
                    ss.session_ends_at,
                    ss.session_room,
                    e.pid AS event_pid,
                    e.title AS event_title,
                    e.status AS event_status,
                    e.starts_at AS event_starts_at,
                    e.ends_at AS event_ends_at,
                    inv.pid AS invited_by_pid,
                    inv.name AS invited_by_name,
                    ep_co.pid AS co_speaker_participation_pid
               FROM speaker_submission_co_speakers cs
               JOIN speaker_submissions ss ON ss.id = cs.submission_id
               JOIN event_participations ep_sub ON ep_sub.id = ss.participation_id
               JOIN events e ON e.id = cs.event_id
               JOIN users inv ON inv.id = cs.invited_by
               LEFT JOIN event_participations ep_co
                      ON ep_co.event_id = cs.event_id
                     AND ep_co.user_id = cs.user_id
                     AND ep_co.participation_type = 'co_speaker'
                     AND ep_co.status = 'approved'
              WHERE cs.user_id = $1
                AND e.status <> 'draft'
              ORDER BY cs.created_at DESC, cs.id DESC",
                vec![Value::from(user_id)],
            ))
            .all(db)
            .await?,
        )
    }

    /// Batch-load accepted active co-speakers for a list of approved submissions on an event program.
    pub async fn find_public_program_entries<C: ConnectionTrait>(
        db: &C,
        submission_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Vec<PublicCoSpeakerEntryRow>>> {
        if submission_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = PublicCoSpeakerEntryRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT cs.submission_id,
                    u.id AS user_id,
                    u.pid AS user_pid,
                    u.name AS user_name,
                    u.headline AS user_headline,
                    cs.speaker_bio AS co_speaker_bio,
                    u.default_speaker_bio,
                    u.github_url,
                    u.linkedin_url,
                    u.website_url
               FROM speaker_submission_co_speakers cs
               JOIN users u ON u.id = cs.user_id
              WHERE cs.submission_id = ANY($1::bigint[])
                AND cs.status = 'accepted'
                AND u.status = 'active'
              ORDER BY cs.submission_id ASC, cs.id ASC",
            vec![Value::from(submission_ids.to_vec())],
        ))
        .all(db)
        .await?;

        let mut grouped: HashMap<i64, Vec<PublicCoSpeakerEntryRow>> = HashMap::new();
        for mut row in rows {
            row.linkedin_url = ProfilePlatform::LinkedIn.href(row.linkedin_url.as_deref());
            grouped.entry(row.submission_id).or_default().push(row);
        }
        Ok(grouped)
    }

    /// True if `user_id` is an accepted co-speaker on at least one `speaker/approved` submission
    /// for a non-draft event.
    pub async fn has_approved_non_draft_talk<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<bool> {
        let hit = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT 1 AS hit
                 FROM speaker_submission_co_speakers cs
                 JOIN speaker_submissions ss ON ss.id = cs.submission_id
                 JOIN event_participations ep ON ep.id = ss.participation_id
                 JOIN events e ON e.id = cs.event_id
                WHERE cs.user_id = $1
                  AND cs.status = 'accepted'
                  AND ep.participation_type = 'speaker'
                  AND ep.status = 'approved'
                  AND e.status <> 'draft'
                LIMIT 1",
                vec![Value::from(user_id)],
            ))
            .await?;
        Ok(hit.is_some())
    }

    /// Distinct `user_id`s from `user_ids` holding at least one accepted co-speaker role on a
    /// `published | completed` approved talk.
    pub async fn find_ids_with_approved_public_talks<C: ConnectionTrait>(
        db: &C,
        user_ids: &[i64],
    ) -> ModelResult<HashSet<i64>> {
        if user_ids.is_empty() {
            return Ok(HashSet::new());
        }
        let rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT DISTINCT cs.user_id
                   FROM speaker_submission_co_speakers cs
                   JOIN speaker_submissions ss ON ss.id = cs.submission_id
                   JOIN event_participations ep ON ep.id = ss.participation_id
                   JOIN events e ON e.id = cs.event_id
                  WHERE cs.user_id = ANY($1::bigint[])
                    AND cs.status = 'accepted'
                    AND ep.participation_type = 'speaker'
                    AND ep.status = 'approved'
                    AND e.status IN ('published', 'completed')",
                vec![Value::from(user_ids.to_vec())],
            ))
            .await?;
        let mut set = HashSet::with_capacity(rows.len());
        for row in rows {
            set.insert(row.try_get::<i64>("", "user_id")?);
        }
        Ok(set)
    }

    /// Public portfolio talks where `user_id` is an accepted co-speaker (`published | completed`).
    pub async fn list_approved_public_portfolio_talks<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Vec<CoSpeakerPortfolioTalkRow>> {
        Ok(CoSpeakerPortfolioTalkRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT ss.pid AS submission_pid,
                    e.pid AS event_pid,
                    e.title AS event_title,
                    e.starts_at AS event_starts_at,
                    e.status AS event_status,
                    ss.topic_title,
                    ss.topic_description,
                    ss.session_starts_at,
                    ss.session_ends_at,
                    ss.session_room,
                    ss.recording_url,
                    ss.repo_url
               FROM speaker_submission_co_speakers cs
               JOIN speaker_submissions ss ON ss.id = cs.submission_id
               JOIN event_participations ep ON ep.id = ss.participation_id
               JOIN events e ON e.id = cs.event_id
              WHERE cs.user_id = $1
                AND cs.status = 'accepted'
                AND ep.participation_type = 'speaker'
                AND ep.status = 'approved'
                AND e.status IN ('published', 'completed')
              ORDER BY e.starts_at DESC, COALESCE(ss.session_starts_at, e.starts_at) DESC, ss.id DESC",
            vec![Value::from(user_id)],
        ))
        .all(db)
        .await?)
    }

    /// Resolve approved `topic_title` for `(event_id, user_id)` when issuing a co-speaker certificate.
    pub async fn find_approved_topic_title_for_event_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<String>> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT ss.topic_title
                   FROM speaker_submission_co_speakers cs
                   JOIN speaker_submissions ss ON ss.id = cs.submission_id
                   JOIN event_participations ep ON ep.id = ss.participation_id
                  WHERE cs.event_id = $1
                    AND cs.user_id = $2
                    AND cs.status = 'accepted'
                    AND ep.participation_type = 'speaker'
                    AND ep.status = 'approved'
                  ORDER BY cs.id ASC
                  LIMIT 1",
                vec![event_id.into(), user_id.into()],
            ))
            .await?;
        row.map(|r| r.try_get::<String>("", "topic_title"))
            .transpose()
            .map_err(Into::into)
    }

    /// Return true if `user_id` holds an active `accepted` (non-revoked) co-speaker link
    /// on `submission_id`.
    pub async fn is_accepted_active_for_submission<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
        user_id: i64,
    ) -> ModelResult<bool> {
        let count = Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::Status.eq(STATUS_ACCEPTED))
            .filter(Column::RevokedAt.is_null())
            .count(db)
            .await?;
        Ok(count > 0)
    }

    /// Return the public UUID (`speaker_submissions.pid`) of the approved primary submission for
    /// which `user_id` is an accepted active co-speaker at `event_id`.
    pub async fn find_approved_submission_pid_for_co_speaker<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Uuid>> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT ss.pid
                   FROM speaker_submission_co_speakers cs
                   JOIN speaker_submissions ss ON ss.id = cs.submission_id
                   JOIN event_participations ep ON ep.id = ss.participation_id
                  WHERE cs.event_id = $1
                    AND cs.user_id = $2
                    AND cs.status = 'accepted'
                    AND cs.revoked_at IS NULL
                    AND ep.participation_type = 'speaker'
                    AND ep.status = 'approved'
                  ORDER BY ss.id ASC
                  LIMIT 1",
                vec![event_id.into(), user_id.into()],
            ))
            .await?;
        row.map(|r| r.try_get::<Uuid>("", "pid"))
            .transpose()
            .map_err(Into::into)
    }

    /// Return accepted active co-speaker display names for `submission_id` in stable order.
    pub async fn accepted_display_names_for_submission<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
    ) -> ModelResult<Vec<String>> {
        let rows = db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT u.name
                   FROM speaker_submission_co_speakers cs
                   JOIN users u ON u.id = cs.user_id
                  WHERE cs.submission_id = $1
                    AND cs.status = 'accepted'
                    AND cs.revoked_at IS NULL
                  ORDER BY cs.responded_at ASC NULLS LAST, cs.id ASC",
                vec![submission_id.into()],
            ))
            .await?;
        rows.into_iter()
            .map(|r| r.try_get::<String>("", "name"))
            .collect::<Result<Vec<String>, DbErr>>()
            .map_err(Into::into)
    }

    /// Mark all `pending` or `accepted` rows for `submission_id` as `revoked` inside a transaction
    /// and return all user IDs whose active `accepted` invite was revoked.
    pub async fn revoke_all_for_submission_in_tx(
        tx: &DatabaseTransaction,
        submission_id: i64,
        now: DateTime<FixedOffset>,
    ) -> ModelResult<Vec<i64>> {
        let rows = Entity::update_many()
            .col_expr(Column::Status, Expr::value(STATUS_REVOKED))
            .col_expr(Column::RevokedAt, Expr::value(Some(now)))
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::SubmissionId.eq(submission_id))
            .filter(Column::Status.is_in([STATUS_PENDING, STATUS_ACCEPTED]))
            .exec_with_returning(tx)
            .await?;
        Ok(rows.into_iter().map(|r| r.user_id).collect())
    }
}
