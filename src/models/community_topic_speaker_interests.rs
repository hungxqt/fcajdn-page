//! Community topic speaker interest model (`P4-F03`).
//!
//! Tracks signed-in members who signal willingness to present a requested topic.
//! Enforces strict column projection (zero PII / zero email) on admin listings.

use chrono::Utc;
use sea_orm::{
    prelude::*, ActiveValue::Set, ConnectionTrait, DatabaseBackend, DatabaseTransaction, DbErr,
    EntityTrait, FromQueryResult, QueryFilter, Statement,
};
use uuid::Uuid;

pub use super::_entities::community_topic_speaker_interests::{
    self, ActiveModel, Column, Entity, Model, Relation,
};
use crate::errors::AppError;

pub const SPEAKER_INTEREST_NOTE_MAX_LEN: usize = 300;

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

/// Normalize optional speaker pitch note (empty/whitespace -> `None`, max 300 chars).
pub fn sanitize_speaker_interest_note(raw: Option<String>) -> Result<Option<String>, AppError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > SPEAKER_INTEREST_NOTE_MAX_LEN {
        return Err(AppError::validation(
            "note",
            "too_long",
            "Speaker pitch note must be 300 characters or fewer.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

#[derive(Debug, Clone)]
pub struct AdminSpeakerInterestRow {
    pub user_pid: Uuid,
    pub user_name: String,
    pub note: Option<String>,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Debug, FromQueryResult)]
struct ViewerInterestRow {
    topic_request_id: i64,
    note: Option<String>,
}

#[derive(Debug, FromQueryResult)]
struct AdminSpeakerInterestQueryRow {
    user_pid: Uuid,
    user_name: String,
    note: Option<String>,
    created_at: DateTimeWithTimeZone,
    updated_at: DateTimeWithTimeZone,
}

impl Model {
    /// Batch-fetch viewer's speaker-interest notes keyed by `topic_request_id`.
    pub async fn interest_notes_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        topic_ids: &[i64],
    ) -> Result<std::collections::HashMap<i64, Option<String>>, DbErr> {
        if topic_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let rows = ViewerInterestRow::find_by_statement(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT topic_request_id, note
               FROM community_topic_speaker_interests
              WHERE user_id = $1::bigint
                AND topic_request_id = ANY($2::bigint[])",
            vec![user_id.into(), topic_ids.to_vec().into()],
        ))
        .all(db)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.topic_request_id, r.note))
            .collect())
    }

    /// Upsert speaker interest on `(topic_request_id, user_id)` inside an active transaction.
    /// Returns the persisted row.
    pub async fn upsert_in_tx(
        tx: &DatabaseTransaction,
        topic_request_id: i64,
        user_id: i64,
        note: Option<String>,
    ) -> Result<Self, DbErr> {
        Self::find_by_statement(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO community_topic_speaker_interests (topic_request_id, user_id, note)
             VALUES ($1::bigint, $2::bigint, $3::text)
             ON CONFLICT (topic_request_id, user_id) DO UPDATE
               SET note = EXCLUDED.note,
                   updated_at = now()
             RETURNING topic_request_id, user_id, note, created_at, updated_at",
            vec![topic_request_id.into(), user_id.into(), note.into()],
        ))
        .one(tx)
        .await?
        .ok_or_else(|| DbErr::Custom("community_topic_speaker_interests:upsert_no_row".into()))
    }

    /// Delete speaker interest for `(topic_request_id, user_id)` inside an active transaction.
    pub async fn delete_in_tx(
        tx: &DatabaseTransaction,
        topic_request_id: i64,
        user_id: i64,
    ) -> Result<bool, DbErr> {
        let res = Entity::delete_many()
            .filter(Column::TopicRequestId.eq(topic_request_id))
            .filter(Column::UserId.eq(user_id))
            .exec(tx)
            .await?;
        Ok(res.rows_affected > 0)
    }

    /// Admin-only list of interested speakers for `topic_request_id` (excludes PII like email).
    pub async fn list_for_topic_admin<C: ConnectionTrait>(
        db: &C,
        topic_request_id: i64,
    ) -> Result<Vec<AdminSpeakerInterestRow>, DbErr> {
        let rows = AdminSpeakerInterestQueryRow::find_by_statement(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT u.pid AS user_pid,
                    u.name AS user_name,
                    si.note AS note,
                    si.created_at AS created_at,
                    si.updated_at AS updated_at
               FROM community_topic_speaker_interests si
               JOIN users u ON u.id = si.user_id
              WHERE si.topic_request_id = $1::bigint
              ORDER BY si.created_at ASC, si.user_id ASC",
            vec![topic_request_id.into()],
        ))
        .all(db)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| AdminSpeakerInterestRow {
                user_pid: r.user_pid,
                user_name: r.user_name,
                note: r.note,
                created_at: r.created_at,
                updated_at: r.updated_at,
            })
            .collect())
    }
}
