//! Leaderboard opt-in (`member_leaderboard_settings`, design 4.2). A missing row means not opted
//! in; the row is kept when the public profile is turned off.

use loco_rs::prelude::*;

pub use super::_entities::member_leaderboard_settings::{self, ActiveModel, Column, Entity, Model};

pub type MemberLeaderboardSettings = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// # Errors
    /// A database error.
    pub async fn find_by_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> std::result::Result<Option<Self>, DbErr> {
        Entity::find_by_id(user_id).one(db).await
    }

    /// Whether the member opted in (`false` without a row).
    ///
    /// # Errors
    /// A database error.
    pub async fn is_opted_in<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> std::result::Result<bool, DbErr> {
        Ok(Self::find_by_user(db, user_id)
            .await?
            .is_some_and(|row| row.opted_in))
    }

    /// Store the member's choice (upsert). `opted_in_at` records the latest opt-in and is kept
    /// when the member opts out. Call inside the transaction that holds the `users` row.
    ///
    /// # Errors
    /// A database error.
    pub async fn set_opt_in<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        opted_in: bool,
    ) -> std::result::Result<(), DbErr> {
        db.execute_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            "INSERT INTO member_leaderboard_settings (user_id, opted_in, opted_in_at, updated_at)
             VALUES ($1, $2, CASE WHEN $2 THEN now() END, now())
             ON CONFLICT (user_id) DO UPDATE
                SET opted_in = EXCLUDED.opted_in,
                    opted_in_at = CASE WHEN EXCLUDED.opted_in THEN now()
                                       ELSE member_leaderboard_settings.opted_in_at END,
                    updated_at = now()",
            [user_id.into(), opted_in.into()],
        ))
        .await?;
        Ok(())
    }
}
