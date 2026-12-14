//! Community topic bank requests model (`Finding 37`).

use std::str::FromStr;

use chrono::Utc;
use loco_rs::{model::query::PageResponse, prelude::*};
use sea_orm::{
    sea_query::{Expr, Func},
    ActiveValue::Set,
    Condition, ConnectionTrait, DatabaseBackend, DatabaseTransaction, DbBackend, EntityTrait,
    ExprTrait, FromQueryResult, IntoActiveModel, QueryFilter, QueryOrder, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::community_topic_requests::{
    self, ActiveModel, Column, Entity, Model, Relation,
};
use crate::{
    errors::AppError,
    extractors::listing::PageParams,
    models::tags::{normalize_tag_list_for_field, normalize_topic_tag_for_field},
    services::fetch_page,
};

pub const TITLE_MIN_LEN: usize = 5;
pub const TITLE_MAX_LEN: usize = 160;
pub const DESCRIPTION_MAX_LEN: usize = 2_000;
pub const MODERATION_NOTE_MAX_LEN: usize = 500;
pub const MAX_TOPIC_TAGS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicRequestStatus {
    Open,
    AcceptedForCfp,
    Scheduled,
    Archived,
    Withdrawn,
}

impl TopicRequestStatus {
    pub const ALL: [Self; 5] = [
        Self::Open,
        Self::AcceptedForCfp,
        Self::Scheduled,
        Self::Archived,
        Self::Withdrawn,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::AcceptedForCfp => "accepted_for_cfp",
            Self::Scheduled => "scheduled",
            Self::Archived => "archived",
            Self::Withdrawn => "withdrawn",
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
            "withdrawn" => Ok(Self::Withdrawn),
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

/// Normalize and validate up to 5 topic tags via the canonical [`crate::models::tags`] rules.
pub fn sanitize_topic_tags(raw: Vec<String>) -> Result<Vec<String>, AppError> {
    normalize_tag_list_for_field(raw, MAX_TOPIC_TAGS, "tags")
}

/// Normalize optional organizer moderation note (empty -> `None`, max 500 chars).
pub fn sanitize_moderation_note(raw: Option<String>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MODERATION_NOTE_MAX_LEN {
        return Err(AppError::validation(
            "moderation_note",
            "too_long",
            "Moderation note must be 500 characters or fewer.",
        ));
    }
    Ok(Some(trimmed.to_string()))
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
    pub include_withdrawn: bool,
    pub viewer_user_id: Option<i64>,
    pub tag: Option<&'a str>,
    pub q_folded_pattern: Option<&'a str>,
    pub sort: TopicRequestSort,
}

#[derive(Debug, Clone, FromQueryResult)]
pub struct SimilarTopicMatch {
    pub id: i64,
    pub pid: Uuid,
    pub title: String,
    pub status: String,
    pub vote_count: i32,
    pub speaker_interest_count: i32,
}

#[derive(Debug, FromQueryResult)]
struct TopicCountsRow {
    vote_count: i32,
    speaker_interest_count: i32,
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

    pub async fn find_by_id<C: ConnectionTrait>(db: &C, id: i64) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).one(db).await?)
    }

    pub async fn find_by_ids_map<C: ConnectionTrait>(
        db: &C,
        ids: &[i64],
    ) -> ModelResult<std::collections::HashMap<i64, Self>> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::Id.is_in(ids.iter().copied()))
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|r| (r.id, r)).collect())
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

    pub async fn lock_by_id_for_update(
        tx: &DatabaseTransaction,
        id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(id).lock_exclusive().one(tx).await?)
    }

    /// Lock two topic rows in ascending `id` order to prevent AB-BA deadlocks during merge.
    pub async fn find_pair_for_update(
        tx: &DatabaseTransaction,
        id_a: i64,
        id_b: i64,
    ) -> ModelResult<Vec<Self>> {
        let ids = if id_a == id_b {
            vec![id_a]
        } else {
            vec![id_a, id_b]
        };
        Ok(Entity::find()
            .filter(Column::Id.is_in(ids))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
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
            if status == TopicRequestStatus::Withdrawn && !filter.include_withdrawn {
                if let Some(viewer_id) = filter.viewer_user_id {
                    select = select.filter(Column::AuthorUserId.eq(viewer_id));
                } else {
                    select = select.filter(Column::Id.lt(0));
                }
            }
        } else if filter.topic_id.is_some() {
            if !filter.include_withdrawn {
                let mut cond =
                    Condition::any().add(Column::Status.ne(TopicRequestStatus::Withdrawn.as_str()));
                if let Some(viewer_id) = filter.viewer_user_id {
                    cond = cond.add(Column::AuthorUserId.eq(viewer_id));
                }
                select = select.filter(cond);
            }
        } else {
            if !filter.include_withdrawn {
                select = select.filter(Column::Status.ne(TopicRequestStatus::Withdrawn.as_str()));
            }
            if !filter.include_archived {
                select = select.filter(Column::Status.ne(TopicRequestStatus::Archived.as_str()));
            }
        }

        if let Some(tag) = filter.tag.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(clean) = normalize_topic_tag_for_field(tag, "tag")? {
                select = select.filter(Expr::cust_with_values(
                    "tags @> array_append('{}'::text[], $1::text)",
                    [Value::from(clean)],
                ));
            }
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

    /// Find active topics similar in title via `pg_trgm` on `public.f_vn_fold(title)`.
    pub async fn find_similar_by_title<C: ConnectionTrait>(
        db: &C,
        raw_query: &str,
        folded_like_substr: &str,
        limit: i64,
    ) -> Result<Vec<SimilarTopicMatch>, DbErr> {
        SimilarTopicMatch::find_by_statement(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT id, pid, title, status, vote_count, speaker_interest_count
               FROM community_topic_requests
              WHERE status IN ('open', 'accepted_for_cfp', 'scheduled')
                AND (
                  public.f_vn_fold(title) % public.f_vn_fold($1::text)
                  OR public.f_vn_fold(title) LIKE '%' || $2::text || '%'
                )
              ORDER BY GREATEST(
                similarity(public.f_vn_fold(title), public.f_vn_fold($1::text)),
                CASE WHEN public.f_vn_fold(title) LIKE '%' || $2::text || '%' THEN 0.5 ELSE 0.0 END
              ) DESC,
              vote_count DESC,
              id DESC
              LIMIT $3::bigint",
            vec![raw_query.into(), folded_like_substr.into(), limit.into()],
        ))
        .all(db)
        .await
    }

    /// Recompute exact `vote_count` and `speaker_interest_count` from child tables in `tx`.
    pub async fn recompute_counts_in_tx(
        tx: &DatabaseTransaction,
        topic_id: i64,
    ) -> Result<(i32, i32), DbErr> {
        let row = TopicCountsRow::find_by_statement(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "UPDATE community_topic_requests ctr
                SET vote_count = (
                      SELECT count(*)::integer FROM community_topic_votes v WHERE v.topic_request_id = ctr.id
                    ),
                    speaker_interest_count = (
                      SELECT count(*)::integer FROM community_topic_speaker_interests si WHERE si.topic_request_id = ctr.id
                    ),
                    updated_at = now()
              WHERE ctr.id = $1::bigint
              RETURNING vote_count, speaker_interest_count",
            vec![topic_id.into()],
        ))
        .one(tx)
        .await?
        .ok_or_else(|| DbErr::Custom("community_topic_requests:recompute_counts_no_row".into()))?;
        Ok((row.vote_count, row.speaker_interest_count))
    }

    /// Count speaker submissions referencing `topic_id`.
    pub async fn count_linked_submissions<C: ConnectionTrait>(
        db: &C,
        topic_id: i64,
    ) -> Result<i64, DbErr> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "SELECT count(*)::bigint AS cnt
                   FROM speaker_submissions
                  WHERE topic_request_id = $1::bigint",
                vec![topic_id.into()],
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("community_topic_requests:count_linked_no_row".into()))?;
        row.try_get("", "cnt")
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

    /// Archive all non-archived, non-withdrawn, unmerged topic requests linked to any of
    /// `completed_event_ids` either directly via `target_event_id` or through an approved
    /// `speaker_submissions.topic_request_id`.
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
                  WHERE ctr.status NOT IN ('archived', 'withdrawn')
                    AND ctr.merged_into_topic_id IS NULL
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
