//! Domain model for `event_photo_albums` (one album config per event, created lazily).

use std::{fmt, str::FromStr};

use async_trait::async_trait;
use chrono::Utc;
use loco_rs::model::ModelResult;
use sea_orm::{
    entity::prelude::*, query::QuerySelect, ConnectionTrait, DatabaseBackend, DatabaseTransaction,
    DbErr, Set, Statement,
};
use serde::{Deserialize, Serialize};

pub use super::_entities::event_photo_albums::{ActiveModel, Column, Entity, Model, Relation};
use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlbumVisibility {
    Hidden,
    ParticipantsOnly,
    Public,
}

impl AlbumVisibility {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::ParticipantsOnly => "participants_only",
            Self::Public => "public",
        }
    }
}

impl fmt::Display for AlbumVisibility {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for AlbumVisibility {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "hidden" => Ok(Self::Hidden),
            "participants_only" => Ok(Self::ParticipantsOnly),
            "public" => Ok(Self::Public),
            _ => Err(AppError::validation(
                "visibility",
                "invalid",
                "Album visibility must be hidden, participants_only, or public.",
            )),
        }
    }
}

#[async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(mut self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let now = Utc::now().fixed_offset();
        if insert {
            if !self.created_at.is_set() {
                self.created_at = Set(now);
            }
            if !self.updated_at.is_set() {
                self.updated_at = Set(now);
            }
        } else {
            self.updated_at = Set(now);
        }
        Ok(self)
    }
}

impl Model {
    /// Parse the persisted `visibility` column into [`AlbumVisibility`].
    pub fn visibility_enum(&self) -> Result<AlbumVisibility, AppError> {
        self.visibility.parse()
    }

    pub async fn find_by_event_id<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .one(db)
            .await?)
    }

    pub async fn find_by_event_id_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Acquire `FOR UPDATE` on an event's album row, creating a default `'hidden'` album if none exists.
    ///
    /// Callers must already hold `events FOR UPDATE` per the global lock order.
    pub async fn lock_or_create_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        actor_id: i64,
    ) -> Result<Self, AppError> {
        if let Some(existing) = Self::find_by_event_id_for_update(tx, event_id).await? {
            return Ok(existing);
        }
        tx.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "INSERT INTO event_photo_albums (event_id, visibility, updated_by)
             VALUES ($1, 'hidden', $2)
             ON CONFLICT (event_id) DO NOTHING",
            [event_id.into(), actor_id.into()],
        ))
        .await?;
        Self::find_by_event_id_for_update(tx, event_id)
            .await?
            .ok_or_else(|| {
                AppError::Internal("event_photo_albums row missing after insert".to_string())
            })
    }

    /// Clear `cover_photo_id` on the locked album row if it points to `photo_id`.
    pub async fn clear_cover_if_matches_in_tx(
        tx: &DatabaseTransaction,
        album: Self,
        photo_id: i64,
        actor_id: Option<i64>,
    ) -> Result<Self, AppError> {
        if album.cover_photo_id != Some(photo_id) {
            return Ok(album);
        }
        let mut am: ActiveModel = album.into();
        am.cover_photo_id = Set(None);
        if let Some(uid) = actor_id {
            am.updated_by = Set(Some(uid));
        }
        Ok(am.update(tx).await?)
    }
}
