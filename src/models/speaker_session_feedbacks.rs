//! Domain model & SQL helpers for `speaker_session_feedbacks` (`API-78`, `API-80..83`).

use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{controller::views::pagination::PagerMeta, model::query::PageResponse};
use sea_orm::{
    entity::prelude::*, ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend,
    FromQueryResult, Statement, Value as SeaValue,
};
use uuid::Uuid;

pub use super::_entities::speaker_session_feedbacks::{ActiveModel, Column, Entity, Model};
use super::{
    _entities::speaker_submissions,
    event_feedbacks::{rounded_average, RatingAggregate, RatingDistribution},
};
use crate::errors::AppError;

pub type SpeakerSessionFeedbacks = Entity;

/// Strictly anonymized speaker comment row (`API-81`): carries ONLY `rating` and `comment`.
#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct AnonymizedSpeakerCommentRow {
    pub rating: i16,
    pub comment: String,
}

/// One row of `GET /api/v1/admin/events/{event_id}/feedback?scope=sessions` (`API-83`).
#[derive(Debug, Clone, FromQueryResult)]
pub struct AdminSessionFeedbackRow {
    pub pid: Uuid,
    pub rating: i16,
    pub comment: Option<String>,
    pub submission_pid: Uuid,
    pub topic_title: String,
    pub speaker_name: String,
    pub attendee_pid: Uuid,
    pub attendee_name: String,
    pub created_at: DateTime<FixedOffset>,
    pub updated_at: DateTime<FixedOffset>,
}

#[derive(Debug, FromQueryResult)]
struct AggregateRow {
    rating_count: i64,
    rating_sum: i64,
    c1: i64,
    c2: i64,
    c3: i64,
    c4: i64,
    c5: i64,
}

#[derive(Debug, FromQueryResult)]
struct BatchSessionStatsRow {
    submission_id: i64,
    rating_count: i64,
    rating_sum: i64,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            if this.pid.is_not_set() {
                this.pid = Set(Uuid::new_v4());
            }
        } else if this.updated_at.is_unchanged() {
            this.updated_at = Set(Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Atomic `INSERT ... ON CONFLICT (submission_id, user_id) DO UPDATE` inside an open transaction.
    ///
    /// Returns `(model, inserted)` where `inserted` is `true` on initial insert (`201 Created`)
    /// and `false` when an existing row was updated (`200 OK`), determined race-freely via
    /// `(pid = $1)`.
    ///
    /// # Errors
    /// Returns database / constraint errors.
    pub async fn upsert_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        submission_id: i64,
        attendee_participation_id: i64,
        user_id: i64,
        rating: i16,
        comment: Option<&str>,
    ) -> Result<(Self, bool), AppError> {
        let candidate_pid = Uuid::new_v4();
        let comment_val: SeaValue = comment.map(str::to_owned).into();
        // Same reason as `event_feedbacks::upsert_in_tx`: serialize writers of one
        // (submission, user) pair so a second unique index cannot raise a 23505.
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            [format!("speaker_session_feedbacks:{submission_id}:{user_id}").into()],
        ))
        .await?;
        let row = tx
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"INSERT INTO speaker_session_feedbacks
                    (pid, event_id, submission_id, attendee_participation_id, user_id, rating, comment)
                  VALUES ($1, $2, $3, $4, $5, $6, $7)
                  ON CONFLICT (submission_id, user_id)
                  DO UPDATE SET
                    attendee_participation_id = EXCLUDED.attendee_participation_id,
                    rating                    = EXCLUDED.rating,
                    comment                   = EXCLUDED.comment,
                    updated_at                = now()
                  RETURNING id, (pid = $1) AS inserted",
                [
                    candidate_pid.into(),
                    event_id.into(),
                    submission_id.into(),
                    attendee_participation_id.into(),
                    user_id.into(),
                    rating.into(),
                    comment_val,
                ],
            ))
            .await?
            .ok_or_else(|| {
                AppError::Internal("speaker_session_feedbacks upsert returned no row".into())
            })?;

        let id: i64 = row.try_get("", "id")?;
        let inserted: bool = row.try_get("", "inserted")?;
        let model = Entity::find_by_id(id).one(tx).await?.ok_or_else(|| {
            AppError::Internal("upserted speaker_session_feedbacks row missing".into())
        })?;
        Ok((model, inserted))
    }

    /// Load caller's own session feedbacks on `event_id` paired with each submission's `pid` (`API-78`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn find_by_event_and_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<Vec<(Uuid, Self)>, AppError> {
        let rows = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .find_also_related(speaker_submissions::Entity)
            .all(db)
            .await?;

        let mut out = Vec::with_capacity(rows.len());
        for (fb, sub_opt) in rows {
            if let Some(sub) = sub_opt {
                out.push((sub.pid, fb));
            }
        }
        Ok(out)
    }

    /// Compute aggregate rating stats for one speaker submission (`API-81`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn aggregate_for_submission<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
    ) -> Result<RatingAggregate, AppError> {
        let agg = AggregateRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT COUNT(*)::bigint AS rating_count,
                     COALESCE(SUM(rating), 0)::bigint AS rating_sum,
                     COUNT(*) FILTER (WHERE rating = 1)::bigint AS c1,
                     COUNT(*) FILTER (WHERE rating = 2)::bigint AS c2,
                     COUNT(*) FILTER (WHERE rating = 3)::bigint AS c3,
                     COUNT(*) FILTER (WHERE rating = 4)::bigint AS c4,
                     COUNT(*) FILTER (WHERE rating = 5)::bigint AS c5
                FROM speaker_session_feedbacks
               WHERE submission_id = $1",
            [submission_id.into()],
        ))
        .one(db)
        .await?
        .ok_or_else(|| {
            AppError::Internal("speaker_session_feedbacks aggregate returned no row".into())
        })?;

        Ok(RatingAggregate {
            rating_count: agg.rating_count,
            average_rating: rounded_average(agg.rating_sum, agg.rating_count),
            distribution: RatingDistribution {
                one: agg.c1,
                two: agg.c2,
                three: agg.c3,
                four: agg.c4,
                five: agg.c5,
            },
        })
    }

    /// Load strictly anonymized written comments (`rating` + `comment` ONLY) for `submission_id`,
    /// sorted deterministically by `(rating DESC, sha256(submission_pid || ':' || comment))` so
    /// comment ordering never exposes submission timestamps or insertion IDs (`API-81`, P2-F04).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn anonymized_comments_for_submission<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
        submission_pid: Uuid,
    ) -> Result<Vec<AnonymizedSpeakerCommentRow>, AppError> {
        let mut rows =
            AnonymizedSpeakerCommentRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT sf.rating, sf.comment
                    FROM speaker_session_feedbacks sf
                   WHERE sf.submission_id = $1
                     AND sf.comment IS NOT NULL",
                [submission_id.into()],
            ))
            .all(db)
            .await?;
        sort_anonymized_comments(&mut rows, submission_pid);
        Ok(rows)
    }

    /// Batch-compute `(rating_count, average_rating)` keyed by `submission_id` (`API-82`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn batch_stats_for_submissions<C: ConnectionTrait>(
        db: &C,
        submission_ids: &[i64],
    ) -> Result<HashMap<i64, (i64, Option<f64>)>, AppError> {
        if submission_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique_ids: Vec<i64> = submission_ids.to_vec();
        unique_ids.sort_unstable();
        unique_ids.dedup();

        let rows = BatchSessionStatsRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT submission_id,
                     COUNT(*)::bigint AS rating_count,
                     COALESCE(SUM(rating), 0)::bigint AS rating_sum
                FROM speaker_session_feedbacks
               WHERE submission_id = ANY($1::bigint[])
               GROUP BY submission_id",
            [unique_ids.into()],
        ))
        .all(db)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.submission_id,
                    (
                        r.rating_count,
                        rounded_average(r.rating_sum, r.rating_count),
                    ),
                )
            })
            .collect())
    }

    /// Paginated Admin query for session feedback (`API-83`, `scope=sessions`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn find_admin_page<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        submission_id: Option<i64>,
        rating_filter: Option<i16>,
        page: u64,
        page_size: u64,
    ) -> Result<PageResponse<AdminSessionFeedbackRow>, AppError> {
        let mut clauses = vec!["sf.event_id = $1".to_string()];
        let mut base_params: Vec<SeaValue> = vec![event_id.into()];

        if let Some(sub_id) = submission_id {
            let idx = base_params.len() + 1;
            clauses.push(format!("sf.submission_id = ${idx}"));
            base_params.push(sub_id.into());
        }
        if let Some(r) = rating_filter {
            let idx = base_params.len() + 1;
            clauses.push(format!("sf.rating = ${idx}"));
            base_params.push(r.into());
        }
        let where_sql = format!("WHERE {}", clauses.join(" AND "));

        let joins_sql = r"FROM speaker_session_feedbacks sf
                          JOIN users attendee ON attendee.id = sf.user_id
                          JOIN speaker_submissions ss ON ss.id = sf.submission_id
                          JOIN event_participations sp ON sp.id = ss.participation_id
                          JOIN users speaker ON speaker.id = sp.user_id";

        let count_row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!("SELECT COUNT(*)::bigint AS total_items {joins_sql} {where_sql}"),
                base_params.clone(),
            ))
            .await?
            .ok_or_else(|| {
                AppError::Internal("speaker_session_feedbacks count returned no row".into())
            })?;
        let total_items_i64: i64 = count_row.try_get("", "total_items")?;
        let total_items = u64::try_from(total_items_i64.max(0)).unwrap_or(0);
        let total_pages = if total_items == 0 {
            0
        } else {
            total_items.div_ceil(page_size)
        };

        if total_items == 0 {
            return Ok(PageResponse {
                page: Vec::new(),
                meta: PagerMeta {
                    page,
                    page_size,
                    total_pages,
                    total_items,
                },
            });
        }

        let limit = i64::try_from(page_size).unwrap_or(100);
        let offset =
            i64::try_from(page.saturating_sub(1).saturating_mul(page_size)).unwrap_or(i64::MAX);
        let limit_idx = base_params.len() + 1;
        let offset_idx = base_params.len() + 2;
        let mut params = base_params;
        params.push(limit.into());
        params.push(offset.into());

        let rows = AdminSessionFeedbackRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                r"SELECT sf.pid,
                         sf.rating,
                         sf.comment,
                         ss.pid AS submission_pid,
                         ss.topic_title,
                         speaker.name AS speaker_name,
                         attendee.pid AS attendee_pid,
                         attendee.name AS attendee_name,
                         sf.created_at,
                         sf.updated_at
                    {joins_sql}
                    {where_sql}
                   ORDER BY sf.created_at DESC, sf.id DESC
                   LIMIT ${limit_idx} OFFSET ${offset_idx}"
            ),
            params,
        ))
        .all(db)
        .await?;

        Ok(PageResponse {
            page: rows,
            meta: PagerMeta {
                page,
                page_size,
                total_pages,
                total_items,
            },
        })
    }
}

/// Deterministically order anonymized speaker comments by
/// `(rating DESC, sha256(submission_pid || ':' || comment))` so output never depends on database
/// row IDs or submission timestamps (`P2-F04`).
pub fn sort_anonymized_comments(
    comments: &mut [AnonymizedSpeakerCommentRow],
    submission_pid: Uuid,
) {
    use sha2::{Digest, Sha256};

    let pid_prefix = submission_pid.to_string();
    comments.sort_by_cached_key(|row| {
        let mut hasher = Sha256::new();
        hasher.update(pid_prefix.as_bytes());
        hasher.update(b":");
        hasher.update(row.comment.as_bytes());
        let hash: [u8; 32] = hasher.finalize().into();
        (std::cmp::Reverse(row.rating), hash, row.comment.clone())
    });
}

impl ActiveModel {}
impl Entity {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_anonymized_comments_orders_by_rating_desc_then_deterministic_hash() {
        let pid = Uuid::from_u128(0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10);
        let mut a = vec![
            AnonymizedSpeakerCommentRow {
                rating: 4,
                comment: "Alpha comment".to_string(),
            },
            AnonymizedSpeakerCommentRow {
                rating: 5,
                comment: "Five star second".to_string(),
            },
            AnonymizedSpeakerCommentRow {
                rating: 4,
                comment: "Bravo comment".to_string(),
            },
            AnonymizedSpeakerCommentRow {
                rating: 5,
                comment: "Five star first".to_string(),
            },
        ];
        let mut b = a.clone();
        b.reverse();

        sort_anonymized_comments(&mut a, pid);
        sort_anonymized_comments(&mut b, pid);

        assert_eq!(a.len(), 4);
        assert_eq!(a[0].rating, 5);
        assert_eq!(a[1].rating, 5);
        assert_eq!(a[2].rating, 4);
        assert_eq!(a[3].rating, 4);
        let ordered_a: Vec<(i16, &str)> =
            a.iter().map(|r| (r.rating, r.comment.as_str())).collect();
        let ordered_b: Vec<(i16, &str)> =
            b.iter().map(|r| (r.rating, r.comment.as_str())).collect();
        assert_eq!(ordered_a, ordered_b);
    }
}
