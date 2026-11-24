//! Live interactive reaction stream model (`Finding 42`).

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{ActiveValue::Set, ConnectionTrait, DbBackend, FromQueryResult, Statement};
use uuid::Uuid;

pub use super::_entities::event_reactions::{self, ActiveModel, Column, Entity, Model, Relation};
use crate::errors::AppError;

pub const REACTION_KINDS: [&str; 5] = ["applause", "insightful", "question", "fire", "heart"];

impl ActiveModelBehavior for ActiveModel {}

#[derive(Debug, Clone, FromQueryResult)]
pub struct ReactionCountRow {
    pub reaction_kind: String,
    pub total_count: i64,
}

#[derive(Debug, Clone, FromQueryResult)]
pub struct RecentReactionRow {
    pub pid: Uuid,
    pub reaction_kind: String,
    pub created_at: DateTimeWithTimeZone,
}

pub fn validate_reaction_kind(raw: &str) -> Result<&'static str, AppError> {
    let normalized = raw.trim().to_ascii_lowercase();
    REACTION_KINDS
        .into_iter()
        .find(|&k| k == normalized)
        .ok_or_else(|| {
            AppError::validation(
                "reaction_kind",
                "invalid_reaction_kind",
                "Reaction kind must be one of: applause, insightful, question, fire, heart.",
            )
        })
}

impl Model {
    pub async fn insert_reaction<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
        reaction_kind: &str,
    ) -> ModelResult<Self> {
        let am = ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(event_id),
            user_id: Set(user_id),
            reaction_kind: Set(reaction_kind.to_string()),
            created_at: Set(Utc::now().fixed_offset()),
            ..Default::default()
        };
        Ok(sea_orm::ActiveModelTrait::insert(am, db).await?)
    }

    pub async fn counts_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        window_seconds: i64,
    ) -> ModelResult<Vec<ReactionCountRow>> {
        Ok(
            ReactionCountRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT reaction_kind, COUNT(*) AS total_count
               FROM event_reactions
              WHERE event_id = $1::bigint
                AND created_at >= now() - ($2::bigint * interval '1 second')
              GROUP BY reaction_kind",
                vec![event_id.into(), window_seconds.into()],
            ))
            .all(db)
            .await?,
        )
    }

    pub async fn recent_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        window_seconds: i64,
        limit: i64,
    ) -> ModelResult<Vec<RecentReactionRow>> {
        Ok(
            RecentReactionRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pid, reaction_kind, created_at
               FROM event_reactions
              WHERE event_id = $1::bigint
                AND created_at >= now() - ($2::bigint * interval '1 second')
              ORDER BY created_at DESC, id DESC
              LIMIT $3::bigint",
                vec![event_id.into(), window_seconds.into(), limit.into()],
            ))
            .all(db)
            .await?,
        )
    }
}
