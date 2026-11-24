//! Domain model & SQL helpers for `event_feedbacks` (`API-78`, `API-79`, `API-82`, `API-83`).

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{controller::views::pagination::PagerMeta, model::query::PageResponse};
use sea_orm::{
    entity::prelude::*, ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend,
    FromQueryResult, Statement, Value as SeaValue,
};
use uuid::Uuid;

pub use super::_entities::event_feedbacks::{ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub type EventFeedbacks = Entity;

/// 1..=5 star distribution counts (`API-81`, `API-82`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RatingDistribution {
    pub one: i64,
    pub two: i64,
    pub three: i64,
    pub four: i64,
    pub five: i64,
}

/// Aggregate rating statistics (`API-81`, `API-82`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RatingAggregate {
    pub rating_count: i64,
    pub average_rating: Option<f64>,
    pub distribution: RatingDistribution,
}

/// Round `sum / count` to 2 decimal places (`None` when `count == 0`).
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn rounded_average(sum: i64, count: i64) -> Option<f64> {
    if count <= 0 {
        None
    } else {
        Some(((sum as f64 / count as f64) * 100.0).round() / 100.0)
    }
}

/// One row of `GET /api/v1/admin/events/{event_id}/feedback?scope=event` (`API-83`).
#[derive(Debug, Clone, FromQueryResult)]
pub struct AdminEventFeedbackRow {
    pub pid: Uuid,
    pub overall_rating: i16,
    pub comment: Option<String>,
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
    /// Atomic `INSERT ... ON CONFLICT (event_id, user_id) DO UPDATE` inside an open transaction.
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
        participation_id: i64,
        user_id: i64,
        overall_rating: i16,
        comment: Option<&str>,
    ) -> Result<(Self, bool), AppError> {
        let candidate_pid = Uuid::new_v4();
        let comment_val: SeaValue = comment.map(str::to_owned).into();
        // `ON CONFLICT (event_id, user_id)` does not arbitrate `uq_event_feedbacks_participation`,
        // so racing writers could still hit that unique index with a 23505. Serialize writers of
        // the same (event, user) pair for the rest of the transaction instead.
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            [format!("event_feedbacks:{event_id}:{user_id}").into()],
        ))
        .await?;
        let row = tx
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"INSERT INTO event_feedbacks
                    (pid, event_id, participation_id, user_id, overall_rating, comment)
                  VALUES ($1, $2, $3, $4, $5, $6)
                  ON CONFLICT (event_id, user_id)
                  DO UPDATE SET
                    participation_id = EXCLUDED.participation_id,
                    overall_rating   = EXCLUDED.overall_rating,
                    comment          = EXCLUDED.comment,
                    updated_at       = now()
                  RETURNING id, (pid = $1) AS inserted",
                [
                    candidate_pid.into(),
                    event_id.into(),
                    participation_id.into(),
                    user_id.into(),
                    overall_rating.into(),
                    comment_val,
                ],
            ))
            .await?
            .ok_or_else(|| AppError::Internal("event_feedbacks upsert returned no row".into()))?;

        let id: i64 = row.try_get("", "id")?;
        let inserted: bool = row.try_get("", "inserted")?;
        let model = Entity::find_by_id(id)
            .one(tx)
            .await?
            .ok_or_else(|| AppError::Internal("upserted event_feedbacks row missing".into()))?;
        Ok((model, inserted))
    }

    /// Load caller's own `event_feedbacks` row for `(event_id, user_id)` (`API-78`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn find_by_event_and_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    /// Compute overall event feedback rating count, 2-decimal average, and 1..=5 distribution (`API-82`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn aggregate_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<RatingAggregate, AppError> {
        let agg = AggregateRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT COUNT(*)::bigint AS rating_count,
                     COALESCE(SUM(overall_rating), 0)::bigint AS rating_sum,
                     COUNT(*) FILTER (WHERE overall_rating = 1)::bigint AS c1,
                     COUNT(*) FILTER (WHERE overall_rating = 2)::bigint AS c2,
                     COUNT(*) FILTER (WHERE overall_rating = 3)::bigint AS c3,
                     COUNT(*) FILTER (WHERE overall_rating = 4)::bigint AS c4,
                     COUNT(*) FILTER (WHERE overall_rating = 5)::bigint AS c5
                FROM event_feedbacks
               WHERE event_id = $1",
            [event_id.into()],
        ))
        .one(db)
        .await?
        .ok_or_else(|| AppError::Internal("event_feedbacks aggregate returned no row".into()))?;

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

    /// Paginated Admin query for overall event feedback (`API-83`, `scope=event`).
    ///
    /// # Errors
    /// Returns database errors.
    pub async fn find_admin_page<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        rating_filter: Option<i16>,
        page: u64,
        page_size: u64,
    ) -> Result<PageResponse<AdminEventFeedbackRow>, AppError> {
        let (where_sql, base_params): (&str, Vec<SeaValue>) = match rating_filter {
            Some(r) => (
                "WHERE ef.event_id = $1 AND ef.overall_rating = $2",
                vec![event_id.into(), r.into()],
            ),
            None => ("WHERE ef.event_id = $1", vec![event_id.into()]),
        };

        let count_row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!(
                    "SELECT COUNT(*)::bigint AS total_items \
                       FROM event_feedbacks ef \
                       JOIN users u ON u.id = ef.user_id \
                      {where_sql}"
                ),
                base_params.clone(),
            ))
            .await?
            .ok_or_else(|| AppError::Internal("event_feedbacks count returned no row".into()))?;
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

        let rows = AdminEventFeedbackRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                r"SELECT ef.pid,
                         ef.overall_rating,
                         ef.comment,
                         u.pid AS attendee_pid,
                         u.name AS attendee_name,
                         ef.created_at,
                         ef.updated_at
                    FROM event_feedbacks ef
                    JOIN users u ON u.id = ef.user_id
                   {where_sql}
                   ORDER BY ef.created_at DESC, ef.id DESC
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

impl ActiveModel {}
impl Entity {}
