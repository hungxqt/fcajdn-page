//! Notification preferences of the signed-in user (#11, #12) and the public unsubscribe (#13)
//! (design 6.8, 8.4, 10.6). Opt-in means no row: a missing row reads as `email_enabled = false`.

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
                email_enabled: row.is_some_and(|r| r.email_enabled),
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
