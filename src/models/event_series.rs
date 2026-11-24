//! Event series and regional chapters model (`Finding 34`).

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    FromQueryResult, QueryFilter, QueryOrder, Statement, Value,
};
use uuid::Uuid;

pub use super::_entities::event_series::{self, ActiveModel, Column, Entity, Model, Relation};
use crate::errors::AppError;

pub const SLUG_MIN_LEN: usize = 2;
pub const SLUG_MAX_LEN: usize = 80;
pub const TITLE_MIN_LEN: usize = 3;
pub const TITLE_MAX_LEN: usize = 160;
pub const DESCRIPTION_MAX_LEN: usize = 4_000;
pub const REGION_MAX_LEN: usize = 100;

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

/// Series row paired with public event counts (`published` total and upcoming).
#[derive(Debug, Clone, FromQueryResult)]
pub struct SeriesWithCountsRow {
    pub id: i64,
    pub pid: Uuid,
    pub slug: String,
    pub title: String,
    pub description: Option<String>,
    pub region: Option<String>,
    pub is_archived: bool,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
    pub public_event_count: i64,
    pub upcoming_event_count: i64,
}

/// Validate a series URL slug (`^[a-z0-9]+(?:-[a-z0-9]+)*$`, 2..=80 chars).
pub fn normalize_and_validate_slug(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let len = trimmed.len();
    if !(SLUG_MIN_LEN..=SLUG_MAX_LEN).contains(&len) {
        return Err(AppError::validation(
            "slug",
            "invalid_slug",
            "Series slug must use lowercase letters, numbers, and hyphens (2-80 chars).",
        ));
    }
    let bytes = trimmed.as_bytes();
    if bytes.first() == Some(&b'-') || bytes.last() == Some(&b'-') {
        return Err(AppError::validation(
            "slug",
            "invalid_slug",
            "Series slug must use lowercase letters, numbers, and hyphens (2-80 chars).",
        ));
    }
    let mut prev_hyphen = false;
    for &b in bytes {
        let valid = matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-');
        if !valid || (b == b'-' && prev_hyphen) {
            return Err(AppError::validation(
                "slug",
                "invalid_slug",
                "Series slug must use lowercase letters, numbers, and hyphens (2-80 chars).",
            ));
        }
        prev_hyphen = b == b'-';
    }
    Ok(trimmed)
}

/// Validate `title`, `description`, `region` fields against `ck_event_series_*`.
pub fn validate_series_fields(
    title: &str,
    description: Option<&str>,
    region: Option<&str>,
) -> Result<(String, Option<String>, Option<String>), AppError> {
    let title_clean = title.trim().to_string();
    let title_len = title_clean.chars().count();
    if !(TITLE_MIN_LEN..=TITLE_MAX_LEN).contains(&title_len) {
        return Err(AppError::validation(
            "title",
            "invalid_length",
            "Series title must be between 3 and 160 characters.",
        ));
    }

    let desc_clean = description
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    if desc_clean
        .as_ref()
        .is_some_and(|d| d.chars().count() > DESCRIPTION_MAX_LEN)
    {
        return Err(AppError::validation(
            "description",
            "too_long",
            "Series description must not exceed 4,000 characters.",
        ));
    }

    let region_clean = region
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    if region_clean
        .as_ref()
        .is_some_and(|r| r.chars().count() > REGION_MAX_LEN)
    {
        return Err(AppError::validation(
            "region",
            "too_long",
            "Series region must be between 1 and 100 characters.",
        ));
    }

    Ok((title_clean, desc_clean, region_clean))
}

impl Model {
    /// Find series by public UUID.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// Find series by either public UUID or slug string.
    pub async fn find_by_pid_or_slug<C: ConnectionTrait>(
        db: &C,
        id_or_slug: &str,
    ) -> ModelResult<Option<Self>> {
        if let Ok(pid) = Uuid::parse_str(id_or_slug.trim()) {
            return Self::find_by_pid(db, pid).await;
        }
        let slug = id_or_slug.trim().to_ascii_lowercase();
        Ok(Entity::find().filter(Column::Slug.eq(slug)).one(db).await?)
    }

    /// Lock series `FOR SHARE` by UUID inside a transaction.
    pub async fn find_by_pid_for_share(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_shared()
            .one(tx)
            .await?)
    }

    /// Lock series `FOR UPDATE` by UUID inside a transaction.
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

    /// Batch load series keyed by numeric `id` for event summary hydration.
    pub async fn find_map_by_ids<C: ConnectionTrait>(
        db: &C,
        ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let mut unique = ids.to_vec();
        unique.sort_unstable();
        unique.dedup();
        let rows = Entity::find()
            .filter(Column::Id.is_in(unique))
            .order_by_asc(Column::Id)
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|s| (s.id, s)).collect())
    }

    /// List series with public event counts.
    pub async fn list_with_counts<C: ConnectionTrait>(
        db: &C,
        include_archived: bool,
    ) -> ModelResult<Vec<SeriesWithCountsRow>> {
        Ok(SeriesWithCountsRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT es.id,
                    es.pid,
                    es.slug,
                    es.title,
                    es.description,
                    es.region,
                    es.is_archived,
                    es.created_at,
                    es.updated_at,
                    COUNT(e.id) FILTER (WHERE e.status IN ('published', 'completed'))::bigint AS public_event_count,
                    COUNT(e.id) FILTER (WHERE e.status = 'published' AND e.ends_at > now())::bigint AS upcoming_event_count
               FROM event_series es
               LEFT JOIN events e ON e.series_id = es.id
              WHERE ($1::boolean OR NOT es.is_archived)
              GROUP BY es.id
              ORDER BY es.is_archived ASC, es.title ASC, es.id ASC",
            vec![Value::from(include_archived)],
        ))
        .all(db)
        .await?)
    }
}
