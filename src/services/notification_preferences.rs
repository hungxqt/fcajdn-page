//! Notification preferences of the signed-in user (#11, #12) and the public unsubscribe (#13)
//! (design 6.8, 8.4, 10.6). `event_published` is opt-in (a missing row reads as `false`);
//! `post_event_followup` is opt-out (a missing row reads as `true`).

use std::str::FromStr;

use loco_rs::app::AppContext;
use sea_orm::{
    prelude::DateTimeWithTimeZone, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter,
    TransactionTrait,
};

use crate::{
    errors::AppError,
    models::{
        _entities::users,
        notification_preferences::{Model as Preference, NotificationType},
    },
    services::unsubscribe_tokens,
    settings::AppSettings,
};

/// One catalogue type with the user's setting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreferenceState {
    pub notification_type: NotificationType,
    pub email_enabled: bool,
    pub consented_at: Option<DateTimeWithTimeZone>,
}

/// Every catalogue type, in catalogue order, with `false` / `None` where the user has no row.
async fn states<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
) -> Result<Vec<PreferenceState>, AppError> {
    let rows = Preference::find_for_user(db, user_id).await?;
    Ok(NotificationType::ALL
        .into_iter()
        .map(|t| {
            let row = rows.iter().find(|r| r.notification_type == t.as_str());
            PreferenceState {
                notification_type: t,
                email_enabled: row.map_or(t.default_email_enabled(), |r| r.email_enabled),
                consented_at: row.and_then(|r| r.consented_at),
            }
        })
        .collect())
}

/// `GET /me/notification-preferences`.
///
/// # Errors
/// A database error.
pub async fn list(ctx: &AppContext, user_id: i64) -> Result<Vec<PreferenceState>, AppError> {
    states(&ctx.db, user_id).await
}

/// `PUT /me/notification-preferences`: validate the whole list first (an unknown or duplicate type
/// rejects everything), then upsert every entry in one transaction and return the full list.
/// An empty list changes nothing. `consented_at` moves only on a false-or-absent to true change.
///
/// # Errors
/// `validation_failed` on `type` (`unknown_type`, `duplicate_type`), or a database error.
pub async fn update(
    ctx: &AppContext,
    user_id: i64,
    changes: &[(String, bool)],
) -> Result<Vec<PreferenceState>, AppError> {
    let mut parsed: Vec<(NotificationType, bool)> = Vec::with_capacity(changes.len());
    for (raw, enabled) in changes {
        let kind = NotificationType::from_str(raw)?;
        if parsed.iter().any(|(seen, _)| *seen == kind) {
            return Err(AppError::validation(
                "type",
                "duplicate_type",
                "Each notification type may appear only once.",
            ));
        }
        parsed.push((kind, *enabled));
    }
    let tx = ctx.db.begin().await?;
    for (kind, enabled) in parsed {
        Preference::upsert(&tx, user_id, kind, enabled).await?;
    }
    let result = states(&tx, user_id).await?;
    tx.commit().await?;
    Ok(result)
}

/// `POST /notification-preferences/unsubscribe`: verify the token, then switch the type off
/// (creating a disabled row if none exists; `consented_at` is kept). Idempotent.
///
/// # Errors
/// `invalid_token` for a bad token, an unknown user or a type outside the catalogue; database
/// errors.
pub async fn unsubscribe(ctx: &AppContext, token: &str) -> Result<NotificationType, AppError> {
    let settings = AppSettings::get(ctx)?;
    let (user_pid, kind) = unsubscribe_tokens::verify(
        settings.notifications.unsubscribe_token_secret.expose(),
        token,
    )?;
    let kind = NotificationType::from_str(&kind).map_err(|_| AppError::InvalidToken)?;
    let user = users::Entity::find()
        .filter(users::Column::Pid.eq(user_pid))
        .one(&ctx.db)
        .await?;
    let Some(user) = user else {
        return Err(AppError::InvalidToken);
    };
    Preference::upsert(&ctx.db, user.id, kind, false).await?;
    Ok(kind)
}

/// List all scoped series/topic-tag `event_published` subscriptions for `user_id`.
pub async fn list_subscriptions(
    ctx: &AppContext,
    user_id: i64,
) -> Result<Vec<crate::models::notification_preferences::ScopedSubscriptionRow>, AppError> {
    Ok(Preference::find_subscriptions_for_user(&ctx.db, user_id).await?)
}

/// Create or update a scoped series or topic-tag `event_published` subscription for `user_id`.
pub async fn upsert_subscription(
    ctx: &AppContext,
    user_id: i64,
    series_id: Option<uuid::Uuid>,
    topic_tag: Option<String>,
    email_enabled: bool,
) -> Result<Vec<crate::models::notification_preferences::ScopedSubscriptionRow>, AppError> {
    match (series_id, topic_tag) {
        (Some(series_pid), None) => {
            let series = crate::models::event_series::Model::find_by_pid(&ctx.db, series_pid)
                .await?
                .ok_or(AppError::EventSeriesNotFound)?;
            Preference::upsert_series_subscription(&ctx.db, user_id, series.id, email_enabled)
                .await?;
        }
        (None, Some(raw_tag)) => {
            let cleaned = crate::models::events::sanitize_event_topic_tags(vec![raw_tag])?;
            let Some(tag) = cleaned.into_iter().next() else {
                return Err(AppError::validation(
                    "topic_tag",
                    "required",
                    "Enter a topic tag to subscribe to.",
                ));
            };
            Preference::upsert_topic_tag_subscription(&ctx.db, user_id, &tag, email_enabled)
                .await?;
        }
        (Some(_), Some(_)) | (None, None) => {
            return Err(AppError::validation(
                "scope",
                "invalid_scope",
                "Specify either series_id or topic_tag.",
            ));
        }
    }
    list_subscriptions(ctx, user_id).await
}

/// Remove a scoped subscription identified by `"series:<pid>"` or `"tag:<topic_tag>"`.
pub async fn delete_subscription(
    ctx: &AppContext,
    user_id: i64,
    scope_key: &str,
) -> Result<(), AppError> {
    let key = scope_key.trim();
    if let Some(raw_pid) = key.strip_prefix("series:") {
        let series_pid = uuid::Uuid::parse_str(raw_pid.trim()).map_err(|_| AppError::NotFound)?;
        let series = crate::models::event_series::Model::find_by_pid(&ctx.db, series_pid)
            .await?
            .ok_or(AppError::EventSeriesNotFound)?;
        let affected = Preference::delete_series_subscription(&ctx.db, user_id, series.id).await?;
        if affected == 0 {
            return Err(AppError::NotFound);
        }
        return Ok(());
    }
    if let Some(raw_tag) = key.strip_prefix("tag:") {
        let tag = raw_tag.trim().to_ascii_lowercase();
        if tag.is_empty() {
            return Err(AppError::NotFound);
        }
        let affected = Preference::delete_topic_tag_subscription(&ctx.db, user_id, &tag).await?;
        if affected == 0 {
            return Err(AppError::NotFound);
        }
        return Ok(());
    }
    Err(AppError::NotFound)
}
