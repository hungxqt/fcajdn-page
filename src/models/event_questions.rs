//! Live event & session Q&A questions model (`Finding 32`).

use std::str::FromStr;

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    QueryFilter, QueryOrder, Statement,
};
use uuid::Uuid;

pub use super::_entities::event_questions::{self, ActiveModel, Column, Entity, Model, Relation};
use crate::errors::AppError;

pub const BODY_MIN_LEN: usize = 5;
pub const BODY_MAX_LEN: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuestionStatus {
    PendingModeration,
    Open,
    Answered,
    Hidden,
}

impl QuestionStatus {
    pub const ALL: [Self; 4] = [
        Self::PendingModeration,
        Self::Open,
        Self::Answered,
        Self::Hidden,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PendingModeration => "pending_moderation",
            Self::Open => "open",
            Self::Answered => "answered",
            Self::Hidden => "hidden",
        }
    }
}

impl FromStr for QuestionStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending_moderation" => Ok(Self::PendingModeration),
            "open" => Ok(Self::Open),
            "answered" => Ok(Self::Answered),
            "hidden" => Ok(Self::Hidden),
            _ => Err(AppError::validation(
                "status",
                "invalid_status",
                "Question status must be open, answered, or hidden.",
            )),
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = Set(Utc::now().fixed_offset());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

impl Model {
    pub fn status_enum(&self) -> Result<QuestionStatus, AppError> {
        self.status.parse().map_err(|_| {
            AppError::Internal(format!(
                "unknown event_questions.status in database: {}",
                self.status
            ))
        })
    }

    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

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

    pub async fn count_by_user_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<usize> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT COUNT(*) AS n
                   FROM event_questions
                  WHERE event_id = $1::bigint
                    AND author_user_id = $2::bigint",
                vec![event_id.into(), user_id.into()],
            ))
            .await?
            .ok_or_else(|| ModelError::msg("question count query returned no row"))?;
        let n = row.try_get::<i64>("", "n")?;
        Ok(usize::try_from(n.max(0)).unwrap_or(usize::MAX))
    }

    pub async fn list_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        submission_id: Option<i64>,
        viewer_id: Option<i64>,
        can_manage: bool,
        include_hidden: bool,
    ) -> ModelResult<Vec<Self>> {
        let mut select = Entity::find().filter(Column::EventId.eq(event_id));
        if let Some(sub_id) = submission_id {
            select = select.filter(Column::SubmissionId.eq(sub_id));
        }

        if can_manage && include_hidden {
            // Managers with `include_hidden=true` inspect all statuses.
        } else if can_manage {
            select =
                select.filter(Column::Status.is_in(["open", "answered", "pending_moderation"]));
        } else if let Some(uid) = viewer_id {
            select = select.filter(
                sea_orm::Condition::any()
                    .add(Column::Status.is_in(["open", "answered"]))
                    .add(
                        sea_orm::Condition::all()
                            .add(Column::AuthorUserId.eq(uid))
                            .add(Column::Status.eq("pending_moderation")),
                    ),
            );
        } else {
            select = select.filter(Column::Status.is_in(["open", "answered"]));
        }

        Ok(select
            .order_by_desc(Column::IsPinned)
            .order_by_desc(Column::UpvoteCount)
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .all(db)
            .await?)
    }

    pub async fn adjust_upvote_count_in_tx(
        tx: &DatabaseTransaction,
        question: Self,
        delta: i32,
    ) -> ModelResult<Self> {
        let next = std::cmp::Ord::max(question.upvote_count + delta, 0);
        let mut am: ActiveModel = question.into();
        am.upvote_count = Set(next);
        am.updated_at = Set(Utc::now().fixed_offset());
        Ok(sea_orm::ActiveModelTrait::update(am, tx).await?)
    }

    /// Reconciliation invariant for `ops_report`: stored `upvote_count` vs actual `event_question_upvotes`.
    pub async fn upvote_counter_mismatch_count<C: ConnectionTrait>(db: &C) -> ModelResult<i64> {
        let row = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT COUNT(*) AS drift FROM (
                   SELECT q.id
                     FROM event_questions q
                     LEFT JOIN event_question_upvotes u ON u.question_id = q.id
                    GROUP BY q.id
                   HAVING q.upvote_count <> COUNT(u.user_id)
                 ) sub",
            ))
            .await?
            .ok_or_else(|| ModelError::msg("qa upvote mismatch query returned no row"))?;
        Ok(row.try_get::<i64>("", "drift")?)
    }
}
