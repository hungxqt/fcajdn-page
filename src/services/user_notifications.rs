//! Persistent in-app notification service (`API-125..127`, Wave 4 Finding 25).

use loco_rs::app::AppContext;
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    extractors::listing::PageParams,
    models::user_notifications,
    services::realtime::{self, EventAudience, RealtimeModule},
    views::user_notifications::{
        MarkAllNotificationsReadResponse, MarkNotificationReadResponse,
        UserNotificationListResponse, UserNotificationView,
    },
};

/// List authenticated user's in-app notifications (`API-125`).
///
/// # Errors
/// Propagates database errors.
pub async fn list_for_actor(
    ctx: &AppContext,
    actor: &Actor,
    unread_only: bool,
    page: PageParams,
) -> Result<UserNotificationListResponse, AppError> {
    let (rows, meta, unread_count) =
        user_notifications::Model::list_for_user(&ctx.db, actor.id, unread_only, page).await?;
    Ok(UserNotificationListResponse {
        data: rows
            .into_iter()
            .map(UserNotificationView::from_row)
            .collect(),
        meta,
        unread_count,
    })
}

/// Mark one notification read for the authenticated owner (`API-126`).
///
/// # Errors
/// Returns `400 validation_failed` on malformed UUID, `404 not_found` on missing or non-owner.
pub async fn mark_read(
    ctx: &AppContext,
    actor: &Actor,
    notification_id_raw: &str,
) -> Result<MarkNotificationReadResponse, AppError> {
    let pid = Uuid::parse_str(notification_id_raw.trim()).map_err(|_| {
        AppError::validation(
            "notification_id",
            "invalid_uuid",
            "Notification ID must be a valid UUID.",
        )
    })?;
    let (row, unread_count) =
        user_notifications::Model::mark_read_for_user(&ctx.db, actor.id, pid).await?;
    realtime::publish(
        ctx,
        RealtimeModule::Announcements,
        "me:notifications",
        EventAudience::User(actor.id),
    );
    Ok(MarkNotificationReadResponse {
        notification: UserNotificationView::from_row(row),
        unread_count,
    })
}

/// Mark all unread notifications read for the authenticated owner (`API-127`).
///
/// # Errors
/// Propagates database errors.
pub async fn mark_all_read(
    ctx: &AppContext,
    actor: &Actor,
) -> Result<MarkAllNotificationsReadResponse, AppError> {
    let updated_count =
        user_notifications::Model::mark_all_read_for_user(&ctx.db, actor.id).await?;
    if updated_count > 0 {
        realtime::publish(
            ctx,
            RealtimeModule::Announcements,
            "me:notifications",
            EventAudience::User(actor.id),
        );
    }
    Ok(MarkAllNotificationsReadResponse {
        updated_count,
        unread_count: 0,
    })
}
