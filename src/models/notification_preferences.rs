//! Per-user notification preferences (design 6.8). One row per (user, type); the absence of a row
//! means "not opted in". Recipients of a fan-out are selected in SQL by the outbox service, not
//! through these helpers.

use std::str::FromStr;

use loco_rs::prelude::*;
use sea_orm::{DbBackend, FromQueryResult, Statement};

pub use super::_entities::notification_preferences::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

/// The catalogue of notification types (`ck_notification_preferences_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationType {
    EventPublished,
    PostEventFollowup,
    VolunteerUpdates,
    TopicRequestStatusChanged,
}

impl NotificationType {
    /// Every type in the catalogue, in a stable order.
    pub const ALL: [Self; 4] = [
        Self::EventPublished,
        Self::PostEventFollowup,
        Self::VolunteerUpdates,
        Self::TopicRequestStatusChanged,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EventPublished => "event_published",
            Self::PostEventFollowup => "post_event_followup",
            Self::VolunteerUpdates => "volunteer_updates",
            Self::TopicRequestStatusChanged => "topic_request_status_changed",
        }
    }

    /// Whether users receive this notification type by default when no explicit preference row
    /// exists in `notification_preferences` (`event_published` is strict opt-in;
    /// `post_event_followup`, `volunteer_updates`, and `topic_request_status_changed` are enabled until unsubscribed).
    #[must_use]
    pub const fn default_email_enabled(self) -> bool {
        match self {
            Self::EventPublished => false,
            Self::PostEventFollowup | Self::VolunteerUpdates | Self::TopicRequestStatusChanged => {
                true
            }
        }
    }
}

impl FromStr for NotificationType {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "event_published" => Ok(Self::EventPublished),
            "post_event_followup" => Ok(Self::PostEventFollowup),
            "volunteer_updates" => Ok(Self::VolunteerUpdates),
            "topic_request_status_changed" => Ok(Self::TopicRequestStatusChanged),
            _ => Err(AppError::validation(
                "type",
                "unknown_type",
                "Unknown notification type.",
            )),
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if !insert {
            // V3: nothing else maintains `updated_at`.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

/// `INSERT ... ON CONFLICT (user_id, notification_type) DO UPDATE`: `consented_at` is stamped
/// only when the preference turns on (no row or disabled -> enabled); re-enabling an enabled row
/// and disabling keep the previous value (design 6.8: the time it was last turned on).
const UPSERT_SQL: &str = "INSERT INTO notification_preferences \
     (user_id, notification_type, email_enabled, consented_at) \
     VALUES ($1, $2, $3, CASE WHEN $3 THEN now() ELSE NULL END) \
     ON CONFLICT (user_id, notification_type) WHERE series_id IS NULL AND topic_tag IS NULL DO UPDATE SET \
       email_enabled = EXCLUDED.email_enabled, \
       consented_at = CASE WHEN EXCLUDED.email_enabled \
                           AND NOT notification_preferences.email_enabled THEN now() \
                           ELSE notification_preferences.consented_at END, \
       updated_at = now() \
     RETURNING *";

/// Scoped event notification subscription hydrated with series summary when applicable (`Finding 34`).
#[derive(Debug, Clone, FromQueryResult)]
pub struct ScopedSubscriptionRow {
    pub series_pid: Option<Uuid>,
    pub series_slug: Option<String>,
    pub series_title: Option<String>,
    pub topic_tag: Option<String>,
    pub email_enabled: bool,
    pub consented_at: Option<DateTimeWithTimeZone>,
}

const UPSERT_SERIES_SQL: &str = "INSERT INTO notification_preferences \
     (user_id, notification_type, series_id, email_enabled, consented_at) \
     VALUES ($1, 'event_published', $2, $3, CASE WHEN $3 THEN now() ELSE NULL END) \
     ON CONFLICT (user_id, notification_type, series_id) WHERE series_id IS NOT NULL DO UPDATE SET \
       email_enabled = EXCLUDED.email_enabled, \
       consented_at = CASE WHEN EXCLUDED.email_enabled \
                           AND NOT notification_preferences.email_enabled THEN now() \
                           ELSE notification_preferences.consented_at END, \
       updated_at = now() \
     RETURNING *";

const UPSERT_TAG_SQL: &str = "INSERT INTO notification_preferences \
     (user_id, notification_type, topic_tag, email_enabled, consented_at) \
     VALUES ($1, 'event_published', $2, $3, CASE WHEN $3 THEN now() ELSE NULL END) \
     ON CONFLICT (user_id, notification_type, topic_tag) WHERE topic_tag IS NOT NULL DO UPDATE SET \
       email_enabled = EXCLUDED.email_enabled, \
       consented_at = CASE WHEN EXCLUDED.email_enabled \
                           AND NOT notification_preferences.email_enabled THEN now() \
                           ELSE notification_preferences.consented_at END, \
       updated_at = now() \
     RETURNING *";

impl Model {
    /// All stored global preference rows of a user, ordered by type.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_for_user<C: ConnectionTrait>(db: &C, user_id: i64) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::SeriesId.is_null())
            .filter(Column::TopicTag.is_null())
            .order_by_asc(Column::NotificationType)
            .all(db)
            .await?)
    }

    /// Create or update the preference. `consented_at` is stamped only on a false-or-absent to true change.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn upsert<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        notification_type: NotificationType,
        email_enabled: bool,
    ) -> ModelResult<Self> {
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            UPSERT_SQL,
            [
                user_id.into(),
                notification_type.as_str().into(),
                email_enabled.into(),
            ],
        );
        Self::find_by_statement(stmt)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::msg("upsert returned no row"))
    }

    /// True only when a global row exists with `email_enabled = true`.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn is_enabled<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        notification_type: NotificationType,
    ) -> ModelResult<bool> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::NotificationType.eq(notification_type.as_str()))
            .filter(Column::SeriesId.is_null())
            .filter(Column::TopicTag.is_null())
            .filter(Column::EmailEnabled.eq(true))
            .one(db)
            .await?
            .is_some())
    }

    /// All scoped (`series_id` or `topic_tag`) `event_published` subscriptions for `user_id`.
    pub async fn find_subscriptions_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Vec<ScopedSubscriptionRow>> {
        Ok(
            ScopedSubscriptionRow::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT es.pid AS series_pid,
                    es.slug AS series_slug,
                    es.title AS series_title,
                    p.topic_tag,
                    p.email_enabled,
                    p.consented_at
               FROM notification_preferences p
               LEFT JOIN event_series es ON es.id = p.series_id
              WHERE p.user_id = $1::bigint
                AND p.notification_type = 'event_published'
                AND (p.series_id IS NOT NULL OR p.topic_tag IS NOT NULL)
              ORDER BY es.title ASC NULLS LAST, p.topic_tag ASC NULLS LAST, p.id ASC",
                vec![user_id.into()],
            ))
            .all(db)
            .await?,
        )
    }

    /// Create or update a scoped series subscription for `user_id`.
    pub async fn upsert_series_subscription<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        series_id: i64,
        email_enabled: bool,
    ) -> ModelResult<Self> {
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            UPSERT_SERIES_SQL,
            vec![user_id.into(), series_id.into(), email_enabled.into()],
        );
        Self::find_by_statement(stmt)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::msg("series subscription upsert returned no row"))
    }

    /// Create or update a scoped topic tag subscription for `user_id`.
    pub async fn upsert_topic_tag_subscription<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        topic_tag: &str,
        email_enabled: bool,
    ) -> ModelResult<Self> {
        let stmt = Statement::from_sql_and_values(
            DbBackend::Postgres,
            UPSERT_TAG_SQL,
            vec![user_id.into(), topic_tag.into(), email_enabled.into()],
        );
        Self::find_by_statement(stmt)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::msg("topic_tag subscription upsert returned no row"))
    }

    /// Delete a series subscription for `user_id`.
    pub async fn delete_series_subscription<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        series_id: i64,
    ) -> ModelResult<u64> {
        let res = Entity::delete_many()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::NotificationType.eq(NotificationType::EventPublished.as_str()))
            .filter(Column::SeriesId.eq(series_id))
            .exec(db)
            .await?;
        Ok(res.rows_affected)
    }

    /// Delete a topic tag subscription for `user_id`.
    pub async fn delete_topic_tag_subscription<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        topic_tag: &str,
    ) -> ModelResult<u64> {
        let res = Entity::delete_many()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::NotificationType.eq(NotificationType::EventPublished.as_str()))
            .filter(Column::TopicTag.eq(topic_tag))
            .exec(db)
            .await?;
        Ok(res.rows_affected)
    }

    /// Disable all enabled email notification preferences for a user (used on account closure).
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn disable_all_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<u64> {
        let now = chrono::Utc::now().fixed_offset();
        let res = Entity::update_many()
            .col_expr(Column::EmailEnabled, sea_orm::sea_query::Expr::value(false))
            .col_expr(Column::UpdatedAt, sea_orm::sea_query::Expr::value(now))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::EmailEnabled.eq(true))
            .exec(db)
            .await?;
        Ok(res.rows_affected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_round_trips_and_rejects_unknown() {
        for t in NotificationType::ALL {
            assert_eq!(t.as_str().parse::<NotificationType>().unwrap(), t);
        }
        assert!("newsletter".parse::<NotificationType>().is_err());
        assert!("".parse::<NotificationType>().is_err());
    }
}
