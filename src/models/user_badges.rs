//! User achievement badge award storage.

use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement};
use uuid::Uuid;

pub use super::_entities::user_badges::{self, ActiveModel, Column, Entity, Model, Relation};

impl ActiveModelBehavior for ActiveModel {}

#[derive(Debug, Clone, FromQueryResult)]
pub struct CatalogBadgeStatusRow {
    pub badge_pid: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub icon_key: String,
    pub criteria_kind: String,
    pub threshold: i32,
    pub award_pid: Option<Uuid>,
    pub event_pid: Option<Uuid>,
    pub awarded_at: Option<DateTimeWithTimeZone>,
}

impl Model {
    /// Return every catalog badge alongside this user's award status (if earned).
    pub async fn catalog_status_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Vec<CatalogBadgeStatusRow>> {
        Ok(
            CatalogBadgeStatusRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT b.pid AS badge_pid,
                        b.slug,
                        b.name,
                        b.description,
                        b.icon_key,
                        b.criteria_kind,
                        b.threshold,
                        ub.pid AS award_pid,
                        e.pid AS event_pid,
                        ub.awarded_at
                   FROM badges b
                   LEFT JOIN user_badges ub
                     ON ub.badge_id = b.id AND ub.user_id = $1::bigint
                   LEFT JOIN events e
                     ON e.id = ub.event_id
                  ORDER BY (ub.awarded_at IS NULL) ASC, ub.awarded_at DESC NULLS LAST, b.id ASC",
                vec![user_id.into()],
            ))
            .all(db)
            .await?,
        )
    }

    /// Idempotently grant the named badge slug to `user_id` (`ON CONFLICT DO NOTHING`).
    pub async fn award_slug_idempotent<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        slug: &str,
        event_id: Option<i64>,
    ) -> ModelResult<()> {
        db.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO user_badges (pid, user_id, badge_id, event_id, awarded_at)
             SELECT gen_random_uuid(), $1::bigint, b.id, $3::bigint, now()
               FROM badges b
              WHERE b.slug = $2::text
             ON CONFLICT (user_id, badge_id) DO NOTHING",
            vec![user_id.into(), slug.into(), event_id.into()],
        ))
        .await?;
        Ok(())
    }
}
