//! Persistent in-app notification center model (Wave 4 Finding 25).
//!
//! Materialized inside the same transaction as outbox fan-outs/single-recipient dispatches so
//! users receive instant inbox updates even when email delivery is skipped due to `v1.6`
//! unproven mailbox ownership or F24 active email suppression.

use std::collections::HashMap;

use chrono::Utc;
use sea_orm::{
    prelude::*, ActiveValue::Set, ConnectionTrait, DatabaseBackend, QueryFilter, QueryOrder,
    Statement,
};
use uuid::Uuid;

use crate::{
    authz::policies, errors::AppError, extractors::listing::PageParams, models::_entities::events,
    services::fetch_page,
};

pub use super::_entities::user_notifications::{ActiveModel, Column, Entity, Model};
pub type UserNotifications = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = Set(Utc::now().into());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

#[derive(Debug, Clone)]
pub struct UserNotificationRow {
    pub notification: Model,
    pub event_pid: Option<Uuid>,
}

async fn resolve_event_pids<C: ConnectionTrait>(
    db: &C,
    rows: &[Model],
) -> Result<HashMap<i64, Uuid>, DbErr> {
    let event_ids: Vec<i64> = rows.iter().filter_map(|r| r.event_id).collect();
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let found = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids))
        .all(db)
        .await?;
    Ok(found.into_iter().map(|e| (e.id, e.pid)).collect())
}

impl Model {
    /// Count unread in-app notifications for `user_id` using partial index `ix_user_notifications_user_unread`.
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn count_unread_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> Result<i64, DbErr> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                r"SELECT count(*)::bigint AS unread_count
  FROM user_notifications
 WHERE user_id = $1::bigint
   AND read_at IS NULL",
                vec![user_id.into()],
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("user_notifications:count_unread_no_row".into()))?;
        row.try_get("", "unread_count")
    }

    /// List paginated notifications owned by `user_id` (`API-125`), plus current `unread_count`.
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn list_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
        unread_only: bool,
        page: PageParams,
    ) -> Result<
        (
            Vec<UserNotificationRow>,
            loco_rs::controller::views::pagination::PagerMeta,
            i64,
        ),
        AppError,
    > {
        let mut select = Entity::find().filter(Column::UserId.eq(user_id));
        if unread_only {
            select = select.filter(Column::ReadAt.is_null());
        }
        let ordered = select
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id);
        let fetched = fetch_page(db, ordered, &page).await?;
        let unread_count = Self::count_unread_for_user(db, user_id).await?;
        let event_pids = resolve_event_pids(db, &fetched.page).await?;
        let data = fetched
            .page
            .into_iter()
            .map(|notification| {
                let event_pid = notification
                    .event_id
                    .and_then(|eid| event_pids.get(&eid).copied());
                UserNotificationRow {
                    notification,
                    event_pid,
                }
            })
            .collect();
        Ok((data, fetched.meta, unread_count))
    }

    /// Mark a single notification as read (`API-126`). Owner-only (`BL-06` -> `404 not_found` on mismatch).
    /// Idempotent when `read_at` is already set.
    ///
    /// # Errors
    /// Returns [`AppError::NotFound`] or database errors.
    pub async fn mark_read_for_user<C: ConnectionTrait>(
        db: &C,
        actor_user_id: i64,
        notification_pid: Uuid,
    ) -> Result<(UserNotificationRow, i64), AppError> {
        let Some(existing) = Entity::find()
            .filter(Column::Pid.eq(notification_pid))
            .one(db)
            .await?
        else {
            return Err(AppError::NotFound);
        };
        if !policies::can_access_own_notification(actor_user_id, existing.user_id) {
            return Err(AppError::NotFound);
        }

        let notification = if existing.read_at.is_some() {
            existing
        } else {
            let updated = Entity::find()
                .from_raw_sql(Statement::from_sql_and_values(
                    DatabaseBackend::Postgres,
                    r"UPDATE user_notifications
   SET read_at = now(),
       updated_at = now()
 WHERE id = $1::bigint
   AND user_id = $2::bigint
   AND read_at IS NULL
RETURNING *",
                    vec![existing.id.into(), actor_user_id.into()],
                ))
                .one(db)
                .await?;
            match updated {
                Some(row) => row,
                None => Entity::find_by_id(existing.id)
                    .one(db)
                    .await?
                    .ok_or(AppError::NotFound)?,
            }
        };

        let event_pid = match notification.event_id {
            Some(eid) => events::Entity::find_by_id(eid)
                .one(db)
                .await?
                .map(|e| e.pid),
            None => None,
        };
        let unread_count = Self::count_unread_for_user(db, actor_user_id).await?;
        Ok((
            UserNotificationRow {
                notification,
                event_pid,
            },
            unread_count,
        ))
    }

    /// Mark all unread notifications for `actor_user_id` as read (`API-127`).
    ///
    /// # Errors
    /// Propagates any database error.
    pub async fn mark_all_read_for_user<C: ConnectionTrait>(
        db: &C,
        actor_user_id: i64,
    ) -> Result<u64, DbErr> {
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                r"UPDATE user_notifications
   SET read_at = now(),
       updated_at = now()
 WHERE user_id = $1::bigint
   AND read_at IS NULL",
                vec![actor_user_id.into()],
            ))
            .await?;
        Ok(res.rows_affected())
    }
}
