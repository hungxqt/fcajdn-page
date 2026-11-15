//! Speaker submission model (design 6.6). Holds speaker proposal content, bio, tags,
//! and admin review metadata in a 1:1 relationship with an event participation of type `speaker`.

use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, QuerySelect};
use uuid::Uuid;

pub use super::_entities::speaker_submissions::{self, ActiveModel, Column, Entity, Model};

pub const TOPIC_TITLE_MIN_LENGTH: usize = 3;
pub const TOPIC_TITLE_MAX_LENGTH: usize = 200;
pub const TOPIC_DESCRIPTION_MAX_LENGTH: usize = 5000;
pub const SPEAKER_BIO_MAX_LENGTH: usize = 2000;
pub const NOTES_TO_ADMIN_MAX_LENGTH: usize = 2000;
pub const REVIEW_NOTE_MIN_LENGTH: usize = 1;
pub const REVIEW_NOTE_MAX_LENGTH: usize = 1000;
pub const MAX_TAGS_COUNT: usize = 10;
pub const MIN_DURATION_MINUTES: i32 = 5;
pub const MAX_DURATION_MINUTES: i32 = 480;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            this.pid = ActiveValue::Set(Uuid::new_v4());
        } else {
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Find submission by public UUID.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// `SELECT ... FOR UPDATE` by public UUID.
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

    /// Find submission by `participation_id`.
    pub async fn find_by_participation_id<C: ConnectionTrait>(
        db: &C,
        participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by `participation_id`.
    pub async fn find_by_participation_id_for_update(
        tx: &DatabaseTransaction,
        participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }
}
