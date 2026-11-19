//! Speaker submission model (design 6.6). Holds speaker proposal content, bio, tags,
//! and admin review metadata in a 1:1 relationship with an event participation of type `speaker`.

use loco_rs::prelude::*;
use sea_orm::{sea_query::Expr, Condition, DatabaseTransaction, QuerySelect};
use uuid::Uuid;

pub use super::_entities::speaker_submissions::{self, ActiveModel, Column, Entity, Model};
use crate::{errors::AppError, extractors::listing::parse_vn_search_patterns};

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
pub const SESSION_ROOM_MAX_LENGTH: usize = 120;
pub const MAX_DISPLAY_ORDER: i32 = 10_000;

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

    /// Count currently `approved` speaker submissions on `event_id` whose scheduled session window
    /// `[session_starts_at, session_ends_at]` falls outside `[event_starts_at, event_ends_at]`
    /// (`API-32` guard). Unscheduled talks (`session_starts_at IS NULL`) and unapproved/withdrawn
    /// submissions do not count.
    pub async fn count_out_of_bounds_approved_sessions<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        event_starts_at: chrono::DateTime<chrono::Utc>,
        event_ends_at: chrono::DateTime<chrono::Utc>,
    ) -> ModelResult<i64> {
        use super::_entities::event_participations;
        use sea_orm::Condition;

        let count = Entity::find()
            .inner_join(event_participations::Entity)
            .filter(event_participations::Column::EventId.eq(event_id))
            .filter(event_participations::Column::ParticipationType.eq("speaker"))
            .filter(event_participations::Column::Status.eq("approved"))
            .filter(Column::SessionStartsAt.is_not_null())
            .filter(
                Condition::any()
                    .add(Column::SessionStartsAt.lt(event_starts_at.fixed_offset()))
                    .add(Column::SessionEndsAt.gt(event_ends_at.fixed_offset())),
            )
            .count(db)
            .await?;
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }

    /// Finding 6 Vietnamese accent-insensitive / case-insensitive `q` filter for admin speaker
    /// queue search (`API-38`): matches `topic_title`, any element of `tags`, applicant
    /// `users.name` / `lower(users.email)`, or `events.title`. Requires `event_participations`,
    /// `events`, and `users` to be joined on the query.
    ///
    /// # Errors
    /// Returns `AppError::ValidationFailed` if `q` folds to fewer than 2 non-combining chars.
    pub fn vn_search_condition(q: &str) -> Result<Condition, AppError> {
        let (folded_pattern, raw_pattern) = parse_vn_search_patterns(q)?;
        Ok(Condition::any()
            .add(Expr::cust_with_values(
                r#"public.f_vn_fold("speaker_submissions"."topic_title") LIKE $1 ESCAPE chr(92)"#,
                [folded_pattern.clone()],
            ))
            .add(Expr::cust_with_values(
                r#"EXISTS (SELECT 1 FROM unnest("speaker_submissions"."tags") AS t(tag) WHERE public.f_vn_fold(t.tag) LIKE $1 ESCAPE chr(92))"#,
                [folded_pattern.clone()],
            ))
            .add(Expr::cust_with_values(
                r#"public.f_vn_fold("users"."name") LIKE $1 ESCAPE chr(92)"#,
                [folded_pattern.clone()],
            ))
            .add(Expr::cust_with_values(
                r#"lower("users"."email") LIKE $1 ESCAPE chr(92)"#,
                [raw_pattern],
            ))
            .add(Expr::cust_with_values(
                r#"public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)"#,
                [folded_pattern],
            )))
    }
}
