//! Context-aware UI hint dismissal service.

use loco_rs::app::AppContext;

use crate::{
    authz::{AccountStatus, Actor},
    errors::AppError,
    models::user_ui_hint_dismissals::{self, validate_hint_key},
};

pub async fn list_dismissed(ctx: &AppContext, actor: &Actor) -> Result<Vec<String>, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    Ok(user_ui_hint_dismissals::Model::list_keys_for_user(&ctx.db, actor.id).await?)
}

pub async fn dismiss(
    ctx: &AppContext,
    actor: &Actor,
    raw_key: &str,
) -> Result<Vec<String>, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    let clean_key = validate_hint_key(raw_key)?;
    user_ui_hint_dismissals::Model::dismiss_idempotent(&ctx.db, actor.id, &clean_key).await?;
    Ok(user_ui_hint_dismissals::Model::list_keys_for_user(&ctx.db, actor.id).await?)
}
