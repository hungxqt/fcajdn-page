//! Community topic bank requests model (`Finding 37`).

use std::str::FromStr;

use chrono::Utc;
use loco_rs::{model::query::PageResponse, prelude::*};
use sea_orm::{
    sea_query::{Expr, Func},
    ActiveValue::Set,
    ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, ExprTrait, IntoActiveModel,
    QueryFilter, QueryOrder, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::community_topic_requests::{
    self, ActiveModel, Column, Entity, Model, Relation,
};
use crate::{errors::AppError, extractors::listing::PageParams, services::fetch_page};

pub const TITLE_MIN_LEN: usize = 5;
pub const TITLE_MAX_LEN: usize = 160;
pub const DESCRIPTION_MAX_LEN: usize = 2_000;
pub const MAX_TOPIC_TAGS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicRequestStatus {
    Open,
    AcceptedForCfp,
    Scheduled,
    Archived,
}

impl TopicRequestStatus {
    pub const ALL: [Self; 4] = [
        Self::Open,
        Self::AcceptedForCfp,
        Self::Scheduled,
        Self::Archived,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::AcceptedForCfp => "accepted_for_cfp",
            Self::Scheduled => "scheduled",
            Self::Archived => "archived",
        }
    }
}

impl FromStr for TopicRequestStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "open" => Ok(Self::Open),
            "accepted_for_cfp" => Ok(Self::AcceptedForCfp),
            "scheduled" => Ok(Self::Scheduled),
            "archived" => Ok(Self::Archived),
            _ => Err(AppError::validation(
                "status",
                "invalid_status",
                "Invalid topic request status.",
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

/// Normalize and validate up to 5 topic tags (`lowercase`, 2..=50 chars, deduplicated).
pub fn sanitize_topic_tags(raw: Vec<String>) -> Result<Vec<String>, AppError> {
    let mut cleaned: Vec<String> = Vec::with_capacity(raw.len());
    for entry in raw {
        let trimmed = entry.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains(['\r', '\n']) {
            return Err(AppError::validation(
                "tags",
                "invalid_tag",
                "Tags must not contain line breaks.",
            ));
        }
        let len = trimmed.chars().count();
        if !(2..=50).contains(&len) {
            return Err(AppError::validation(
                "tags",
                "invalid_tag_length",
                "Each tag must be between 2 and 50 characters.",
            ));
        }
        if !cleaned.iter().any(|existing| existing == &trimmed) {
            cleaned.push(trimmed);
        }
    }
    if cleaned.len() > MAX_TOPIC_TAGS {
        return Err(AppError::validation(
            "tags",
            "too_many_tags",
            "You can specify up to 5 tags.",
        ));
    }
    Ok(cleaned)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TopicRequestSort {
    #[default]
    Top,
    Recent,
}

impl TopicRequestSort {
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("top") => Ok(Self::Top),
            Some("recent") => Ok(Self::Recent),
            Some(_) => Err(AppError::validation(
                "sort",
                "invalid_sort",
                "Sort must be top or recent.",
            )),
        }
    }
}

pub struct TopicRequestListFilter<'a> {
    pub topic_id: Option<Uuid>,
    pub status: Option<TopicRequestStatus>,
    pub include_archived: bool,
    pub tag: Option<&'a str>,
    pub q_folded_pattern: Option<&'a str>,
    pub sort: TopicRequestSort,
}

impl Model {
    pub fn status_enum(&self) -> Result<TopicRequestStatus, AppError> {
        self.status.parse().map_err(|_| {
            AppError::Internal(format!(
                "unknown community_topic_requests.status in database: {}",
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

    /// Paginated listing with optional ID, status, tag, and title filters.
    pub async fn list_page<C: ConnectionTrait>(
        db: &C,
        filter: TopicRequestListFilter<'_>,
        page: &PageParams,
    ) -> Result<PageResponse<Self>, AppError> {
        let mut select = Entity::find();
        if let Some(topic_id) = filter.topic_id {
            select = select.filter(Column::Pid.eq(topic_id));
        }
        if let Some(status) = filter.status {
            select = select.filter(Column::Status.eq(status.as_str()));
        } else if !filter.include_archived {
            select = select.filter(Column::Status.ne(TopicRequestStatus::Archived.as_str()));
        }

        if let Some(tag) = filter.tag.map(str::trim).filter(|s| !s.is_empty()) {
            let clean = tag.to_ascii_lowercase();
            select = select.filter(Expr::cust_with_values(
                "tags @> array_append('{}'::text[], $1::text)",
                [Value::from(clean)],
            ));
        }

        if let Some(pattern) = filter.q_folded_pattern {
            let folded = Func::cust("public.f_vn_fold").arg(Expr::col(Column::Title));
            select = select.filter(Expr::expr(folded).like(pattern));
        }

        let ordered = match filter.sort {
            TopicRequestSort::Top => select
                .order_by_desc(Column::VoteCount)
                .order_by_desc(Column::CreatedAt)
                .order_by_desc(Column::Id),
            TopicRequestSort::Recent => select
                .order_by_desc(Column::CreatedAt)
                .order_by_desc(Column::Id),
        };

        fetch_page(db, ordered, page).await
    }

    /// Increment `vote_count` by `delta` (+1 or -1) safely within a transaction.
    pub async fn adjust_vote_count_in_tx(
        tx: &DatabaseTransaction,
        topic: Self,
        delta: i32,
    ) -> ModelResult<Self> {
        let now = Utc::now().fixed_offset();
        let next = std::cmp::Ord::max(topic.vote_count + delta, 0);
        let mut am = topic.into_active_model();
        am.vote_count = Set(next);
        am.updated_at = Set(now);
        Ok(sea_orm::ActiveModelTrait::update(am, tx).await?)
    }

    /// Archive all non-archived topic requests linked to any of `completed_event_ids` either directly
    /// via `target_event_id` or through an approved `speaker_submissions.topic_request_id`.
    pub async fn archive_for_completed_events<C: ConnectionTrait>(
        db: &C,
        completed_event_ids: &[i64],
    ) -> Result<u64, DbErr> {
        if completed_event_ids.is_empty() {
            return Ok(0);
        }
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE community_topic_requests ctr
                    SET status = 'archived',
                        updated_at = now()
                  WHERE ctr.status <> 'archived'
                    AND (
                      ctr.target_event_id = ANY($1::bigint[])
                      OR EXISTS (
                        SELECT 1
                          FROM speaker_submissions ss
                          JOIN event_participations ep ON ep.id = ss.participation_id
                         WHERE ss.topic_request_id = ctr.id
                           AND ep.event_id = ANY($1::bigint[])
                           AND ep.participation_type = 'speaker'
                           AND ep.status = 'approved'
                      )
                    )",
                vec![Value::from(completed_event_ids.to_vec())],
            ))
            .await?;
        Ok(res.rows_affected())
    }
}
