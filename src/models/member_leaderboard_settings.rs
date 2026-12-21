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
}
