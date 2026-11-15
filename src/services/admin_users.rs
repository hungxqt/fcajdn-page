//! Admin user management: list, detail, suspend, reactivate, revoke speaker (design 7.8-7.10.1).
//!
//! Lock order: target `users` row only (design 5.6). The admin's own row is not re-locked (PLAN D7).
//! Every service checks its policy itself, on values read from the locked target row.

use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, EntityTrait,
    IntoActiveModel, PaginatorTrait, QueryFilter, QueryOrder,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::{ilike_pattern, invalid_sort, PageParams},
    models::_entities::{event_participations, users},
    services::{begin_locking_tx, fetch_page, identity},
};

/// `sort` of the user list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UserSort {
    CreatedAtAsc,
    #[default]
    CreatedAtDesc,
    EmailAsc,
}

impl UserSort {
    /// `created_at`, `-created_at` (default) or `email`.
    ///
    /// # Errors
    /// `validation_failed` on `sort` for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("-created_at") => Ok(Self::CreatedAtDesc),
            Some("created_at") => Ok(Self::CreatedAtAsc),
            Some("email") => Ok(Self::EmailAsc),
            Some(_) => Err(invalid_sort()),
        }
    }
}

/// Filters of the user list, already parsed.
#[derive(Debug, Default)]
pub struct UserFilter {
    pub role: Option<Role>,
    pub status: Option<AccountStatus>,
    /// Raw search text (2-100 chars); escaped here.
    pub q: Option<String>,
    pub sort: UserSort,
}

/// Parse a `role` string (`user` or `admin`).
///
/// # Errors
/// `validation_failed` on `role` for an unknown value.
pub fn parse_role(value: &str) -> Result<Role, AppError> {
    value
        .parse::<Role>()
        .map_err(|_| AppError::validation("role", "invalid_role", "Giá trị role không hợp lệ."))
}

/// Parse the `role` filter.
///
/// # Errors
/// `validation_failed` on `role` for an unknown value.
pub fn parse_role_filter(value: Option<&str>) -> Result<Option<Role>, AppError> {
    value.map(parse_role).transpose()
}

/// Parse the `status` filter.
///
/// # Errors
/// `validation_failed` on `status` for an unknown value.
pub fn parse_status_filter(value: Option<&str>) -> Result<Option<AccountStatus>, AppError> {
    value
        .map(|v| {
            v.parse::<AccountStatus>().map_err(|_| {
                AppError::validation("status", "invalid_status", "Giá trị status không hợp lệ.")
            })
        })
        .transpose()
}

fn now() -> chrono::DateTime<chrono::FixedOffset> {
    chrono::Utc::now().fixed_offset()
}

/// A path id that is not a UUID cannot name anything: `404`, never `400`.
fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn require_admin(actor: &Actor) -> Result<(), AppError> {
    if actor.is_admin() {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

/// Page through users.
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn list(
    ctx: &AppContext,
    actor: &Actor,
    filter: UserFilter,
    page: &PageParams,
) -> Result<PageResponse<users::Model>, AppError> {
    require_admin(actor)?;
    let mut select = users::Entity::find();
    if let Some(role) = filter.role {
        select = select.filter(users::Column::Role.eq(role.as_str()));
    }
    if let Some(status) = filter.status {
        select = select.filter(users::Column::Status.eq(status.as_str()));
    }
    if let Some(q) = filter.q.as_deref() {
        // Bind parameters only; `\`, `%` and `_` in `q` are literal thanks to `ESCAPE '\'`.
        let pattern = ilike_pattern(q);
        // sea-query renders `ilike(LikeExpr)` as `ILIKE ('..' ESCAPE ..)`, which Postgres rejects,
        // so the (constant) SQL text is written out and `q` still travels as a bind value. The escape
        // character is `chr(92)` (a backslash) because the custom-SQL tokenizer mangles a literal one.
        let like = |column: &str| {
            Expr::cust_with_values(
                format!(r#""users"."{column}" ILIKE $1 ESCAPE chr(92)"#),
                [pattern.clone()],
            )
        };
        select = select.filter(Condition::any().add(like("email")).add(like("name")));
    }
    let select = match filter.sort {
        UserSort::CreatedAtAsc => select
            .order_by_asc(users::Column::CreatedAt)
            .order_by_asc(users::Column::Id),
        UserSort::CreatedAtDesc => select
            .order_by_desc(users::Column::CreatedAt)
            .order_by_desc(users::Column::Id),
        UserSort::EmailAsc => select
            .order_by_asc(users::Column::Email)
            .order_by_asc(users::Column::Id),
    };
    fetch_page(&ctx.db, select, page).await
}

/// One user by `pid`.
///
/// # Errors
/// `forbidden` for a non-admin, `not_found` for an unknown or malformed id.
pub async fn get(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
) -> Result<users::Model, AppError> {
    require_admin(actor)?;
    let pid = parse_pid(user_pid)?;
    users::Entity::find()
        .filter(users::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)
}

/// One user by `pid` with the number of events they are the speaker of, in any status (E13), and the number of
/// their `registered` registrations (R8).
///
/// # Errors
/// `forbidden` for a non-admin, `not_found` for an unknown or malformed id.
pub async fn get_detail(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
) -> Result<(users::Model, u64, u64), AppError> {
    let user = get(ctx, actor, user_pid).await?;
    let speaker_submissions = event_participations::Entity::find()
        .filter(event_participations::Column::UserId.eq(user.id))
        .filter(event_participations::Column::ParticipationType.eq("speaker"))
        .count(&ctx.db)
        .await?;
    let registrations = event_participations::Entity::find()
        .filter(event_participations::Column::UserId.eq(user.id))
        .filter(event_participations::Column::ParticipationType.eq("attendee"))
        .count(&ctx.db)
        .await?;
    Ok((user, speaker_submissions, registrations))
}

/// Suspend an account (7.9). Already suspended: returned unchanged, no second `token_version`
/// bump.
///
/// # Errors
/// `not_found`, `forbidden` (self or admin target, TC-AZ-09), database errors.
pub async fn suspend(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    reason: String,
) -> Result<users::Model, AppError> {
    let pid = parse_pid(user_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let target = users::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if !policies::can_change_user_status(actor, target.id, target.role()?) {
        return Err(AppError::Forbidden);
    }
    if target.account_status()? == AccountStatus::Suspended {
        return Ok(target);
    }
    let updated = identity::suspend_in_tx(&tx, target.id, Some(actor.id), &reason).await?;
    tx.commit().await?;
    tracing::info!(
        actor_pid = %actor.pid,
        target_pid = %updated.pid,
        reason_len = reason.chars().count(),
        "user_suspended"
    );
    Ok(updated)
}

/// Reactivate a suspended account (7.9). `token_version` stays unchanged. Already active:
/// returned unchanged.
///
/// # Errors
/// `not_found`, `forbidden` (self or admin target), database errors.
pub async fn reactivate(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
) -> Result<users::Model, AppError> {
    let pid = parse_pid(user_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let target = users::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if !policies::can_change_user_status(actor, target.id, target.role()?) {
        return Err(AppError::Forbidden);
    }
    if target.account_status()? == AccountStatus::Active {
        return Ok(target);
    }
    let mut am = target.into_active_model();
    am.status = Set(AccountStatus::Active.as_str().to_string());
    am.status_reason = Set(None);
    am.status_changed_at = Set(Some(now()));
    am.status_changed_by = Set(Some(actor.id));
    let updated = am.update(&tx).await?;
    tx.commit().await?;
    tracing::info!(actor_pid = %actor.pid, target_pid = %updated.pid, "user_reactivated");
    Ok(updated)
}

/// Change a user's global role (`user` <-> `admin`). Same role: returned unchanged with no
/// `token_version` bump. A real role change increments `token_version` to invalidate stale JWTs.
///
/// # Errors
/// `not_found`, `forbidden` (non-admin actor or self target), database errors.
pub async fn change_role(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    new_role: Role,
) -> Result<users::Model, AppError> {
    require_admin(actor)?;
    let pid = parse_pid(user_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let target = users::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if !policies::can_change_user_role(actor, target.id) {
        return Err(AppError::Forbidden);
    }
    let previous_role = target.role()?;
    if previous_role == new_role {
        return Ok(target);
    }
    let token_version = target.token_version + 1;
    let mut am = target.into_active_model();
    am.role = Set(new_role.as_str().to_string());
    am.token_version = Set(token_version);
    let updated = am.update(&tx).await?;
    tx.commit().await?;
    tracing::info!(
        actor_pid = %actor.pid,
        target_pid = %updated.pid,
        previous_role = previous_role.as_str(),
        new_role = new_role.as_str(),
        "user_role_changed"
    );
    Ok(updated)
}
