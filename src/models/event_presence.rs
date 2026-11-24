//! Ephemeral PostgreSQL live presence & Q&A typing indicator model (`UNLOGGED`).

use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement};

pub use super::_entities::event_presence::{self, ActiveModel, Column, Entity, Model, Relation};
use crate::errors::AppError;

pub const VALID_SURFACES: [&str; 3] = ["event", "qa", "program"];

impl ActiveModelBehavior for ActiveModel {}

#[derive(Debug, Clone, FromQueryResult)]
pub struct PresenceSummaryRow {
    pub active_count: i64,
    pub typing_count: i64,
    pub event_surface_count: i64,
    pub qa_surface_count: i64,
    pub program_surface_count: i64,
}

pub fn validate_surface(raw: Option<&str>) -> Result<&'static str, AppError> {
    let normalized = raw.map(str::trim).filter(|s| !s.is_empty());
    match normalized {
        None => Ok("event"),
        Some(s) => VALID_SURFACES.into_iter().find(|&v| v == s).ok_or_else(|| {
            AppError::validation(
                "surface",
                "invalid_surface",
                "Presence surface must be event, qa, or program.",
            )
        }),
    }
}

impl Model {
    pub async fn upsert_heartbeat<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
        surface: &str,
        is_typing: bool,
    ) -> ModelResult<()> {
        db.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO event_presence (event_id, user_id, surface, is_typing, last_seen_at)
             VALUES ($1::bigint, $2::bigint, $3::text, $4::boolean, now())
             ON CONFLICT (event_id, user_id) DO UPDATE SET
               surface = EXCLUDED.surface,
               is_typing = EXCLUDED.is_typing,
               last_seen_at = now()",
            vec![
                event_id.into(),
                user_id.into(),
                surface.into(),
                is_typing.into(),
            ],
        ))
        .await?;
        Ok(())
    }

    pub async fn summary_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        ttl_seconds: i64,
    ) -> ModelResult<PresenceSummaryRow> {
        let row = PresenceSummaryRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT COUNT(*) AS active_count,
                    COUNT(*) FILTER (WHERE is_typing AND surface = 'qa') AS typing_count,
                    COUNT(*) FILTER (WHERE surface = 'event') AS event_surface_count,
                    COUNT(*) FILTER (WHERE surface = 'qa') AS qa_surface_count,
                    COUNT(*) FILTER (WHERE surface = 'program') AS program_surface_count
               FROM event_presence
              WHERE event_id = $1::bigint
                AND last_seen_at >= now() - ($2::bigint * interval '1 second')",
            vec![event_id.into(), ttl_seconds.into()],
        ))
        .one(db)
        .await?;
        Ok(row.unwrap_or(PresenceSummaryRow {
            active_count: 0,
            typing_count: 0,
            event_surface_count: 0,
            qa_surface_count: 0,
            program_surface_count: 0,
        }))
    }
}
