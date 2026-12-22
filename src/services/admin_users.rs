//! Admin user management: list, detail, suspend, reactivate, change role (design 7.8-7.10.1,
//! 7.14, 8.10, 8.14, 8.15).
//!
//! Lock order: `users` rows locked in ascending `id` order (active admins + target + actor) to
//! prevent deadlocks and serialize concurrent role changes (V52 / BL-09), followed by
//! `user_avatars` and leaf `account_verification_audits` (design 5.9).
//! Every service checks its policy itself on values read from the freshly locked rows.

use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, AccessMode, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition,
    DatabaseTransaction, DbBackend, EntityTrait, FromQueryResult, IntoActiveModel, IsolationLevel,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Statement, TransactionTrait,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::{invalid_sort, parse_vn_search_patterns, PageParams},
    models::{
        _entities::{event_participations, user_avatars, users},
        account_verification_audits,
        admin_audit_logs::{self, AuditPayload},
        event_check_ins::{
            self, UserAttendanceHistoryRow, UserAttendanceOutcomeFilter, UserAttendanceSummary,
        },
        member_leaderboard_settings, user_avatars as user_avatars_model,
        user_registration_history::{self, UserRegistrationHistoryRow},
        user_totp_credentials,
    },
    services::{
        begin_locking_tx,
        contributions::realtime as contributions_realtime,
        email_ownership_policies, fetch_page, identity,
        realtime::{self, ControlSignal, EventAudience, RealtimeModule},
    },
    views::admin::VerificationAuditView,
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

/// `verification` filter of the user list (design 8.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerificationFilter {
    #[default]
    All,
    Verified,
    Unverified,
}

impl VerificationFilter {
    /// `all` (default), `verified` or `unverified`.
    ///
    /// # Errors
    /// `validation_failed` on `verification` for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("all") => Ok(Self::All),
            Some("verified") => Ok(Self::Verified),
            Some("unverified") => Ok(Self::Unverified),
            Some(_) => Err(AppError::validation(
                "verification",
                "invalid_verification",
                "The verification value is invalid.",
            )),
        }
    }
}

/// Filters of the user list, already parsed.
#[derive(Debug, Default)]
pub struct UserFilter {
    pub role: Option<Role>,
    pub status: Option<AccountStatus>,
    pub verification: VerificationFilter,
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
        .map_err(|_| AppError::validation("role", "invalid_role", "The role value is invalid."))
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
                AppError::validation("status", "invalid_status", "The status value is invalid.")
            })
        })
        .transpose()
}

/// Parse the `verification` filter (`all`, `verified`, `unverified`).
///
/// # Errors
/// `validation_failed` on `verification` for an unknown value.
pub fn parse_verification_filter(value: Option<&str>) -> Result<VerificationFilter, AppError> {
    VerificationFilter::parse(value)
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

/// One row of the admin user list together with its optional active avatar.
#[derive(Debug, Clone)]
pub struct AdminUserListItem {
    pub user: users::Model,
    pub avatar: Option<user_avatars::Model>,
}

/// Page through users inside a `REPEATABLE READ READ ONLY` snapshot so `total_items`,
/// `page` rows, and active avatars come from the exact same MVCC snapshot (design 8.15).
///
/// # Errors
/// `forbidden` for a non-admin, database errors.
pub async fn list(
    ctx: &AppContext,
    actor: &Actor,
    filter: UserFilter,
    page: &PageParams,
) -> Result<PageResponse<AdminUserListItem>, AppError> {
    require_admin(actor)?;
    let mut select = users::Entity::find();
    if let Some(role) = filter.role {
        select = select.filter(users::Column::Role.eq(role.as_str()));
    }
    if let Some(status) = filter.status {
        select = select.filter(users::Column::Status.eq(status.as_str()));
    }
    match filter.verification {
        VerificationFilter::All => {}
        VerificationFilter::Verified => {
            select = select.filter(users::Column::EmailVerifiedAt.is_not_null());
        }
        VerificationFilter::Unverified => {
            select = select.filter(users::Column::EmailVerifiedAt.is_null());
        }
    }
    if let Some(q) = filter.q.as_deref() {
        let (folded_pattern, raw_pattern) = parse_vn_search_patterns(q)?;
        select = select.filter(
            Condition::any()
                .add(Expr::cust_with_values(
                    r#"public.f_vn_fold("users"."name") LIKE $1 ESCAPE chr(92)"#,
                    [folded_pattern],
                ))
                .add(Expr::cust_with_values(
                    r#"lower("users"."email") LIKE $1 ESCAPE chr(92)"#,
                    [raw_pattern],
                )),
        );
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

    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    let page_res = fetch_page(&tx, select, page).await?;
    let user_ids: Vec<i64> = page_res.page.iter().map(|u| u.id).collect();
    let mut avatars = user_avatars_model::Model::find_active_map_for_users(&tx, &user_ids).await?;
    tx.commit().await?;

    let items = page_res
        .page
        .into_iter()
        .map(|user| {
            let avatar = avatars.remove(&user.id);
            AdminUserListItem { user, avatar }
        })
        .collect();
    Ok(PageResponse {
        page: items,
        meta: page_res.meta,
    })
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
/// their attendee participations (all statuses).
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

/// Admin user detail counts, active avatar, attendance summary, and audits for
/// `GET /api/v1/admin/users/{id}` (API-44).
#[derive(Debug, Clone)]
pub struct AdminUserDetail {
    pub user: users::Model,
    pub avatar: Option<user_avatars::Model>,
    pub speaker_submission_count: u64,
    pub registration_count: u64,
    pub pending_application_count: i64,
    pub verification_audit: Option<VerificationAuditView>,
    pub ownership_audit: Option<VerificationAuditView>,
    pub attendance_summary: UserAttendanceSummary,
}

#[derive(Debug, FromQueryResult)]
struct UserParticipationCounts {
    speaker_submission_count: i64,
    registration_count: i64,
    pending_application_count: i64,
}

/// One user by `pid` with active avatar, counts via scalar subqueries (no join row
/// multiplication), and `verification_audit` / `ownership_audit` (design 2.8, 8.14, 8.15, API-44).
///
/// # Errors
/// `forbidden` for a non-admin, `not_found` for an unknown or malformed id.
pub async fn get_detail_with_pending(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
) -> Result<AdminUserDetail, AppError> {
    require_admin(actor)?;
    let pid = parse_pid(user_pid)?;
    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;

    let user = users::Entity::find()
        .filter(users::Column::Pid.eq(pid))
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let counts = UserParticipationCounts::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           (SELECT count(*)::bigint FROM event_participations WHERE user_id = $1 AND participation_type = 'speaker') AS speaker_submission_count,
           (SELECT count(*)::bigint FROM event_participations WHERE user_id = $1 AND participation_type = 'attendee') AS registration_count,
           (SELECT count(*)::bigint FROM event_participations WHERE user_id = $1 AND participation_type = 'attendee' AND status = 'pending') AS pending_application_count",
        [user.id.into()],
    ))
    .one(&tx)
    .await?
    .unwrap_or(UserParticipationCounts {
        speaker_submission_count: 0,
        registration_count: 0,
        pending_application_count: 0,
    });

    let avatar = user_avatars_model::Model::find_active_for_user(&tx, user.id).await?;
    let (ver_audit, own_audit) =
        account_verification_audits::Model::find_with_actor_for_target(&tx, user.id).await?;
    let attendance_summary =
        event_check_ins::Model::batch_user_attendance_summaries(&tx, &[user.id])
            .await?
            .remove(&user.id)
            .unwrap_or_default();
    tx.commit().await?;

    Ok(AdminUserDetail {
        user,
        avatar,
        speaker_submission_count: u64::try_from(counts.speaker_submission_count.max(0))
            .unwrap_or(0),
        registration_count: u64::try_from(counts.registration_count.max(0)).unwrap_or(0),
        pending_application_count: counts.pending_application_count,
        verification_audit: ver_audit
            .as_ref()
            .map(VerificationAuditView::from_with_actor),
        ownership_audit: own_audit
            .as_ref()
            .map(VerificationAuditView::from_with_actor),
        attendance_summary,
    })
}

/// Paginated Admin per-user attendance & no-show history (`GET /api/v1/admin/users/{id}/attendance`,
/// `API-77`).
///
/// Runs inside a `REPEATABLE READ READ ONLY` snapshot matching `API-43`/`API-44`.
///
/// # Errors
/// `forbidden` for non-admin, `not_found` for unknown or malformed `user_pid`, database errors.
pub async fn list_attendance_history(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    outcome: UserAttendanceOutcomeFilter,
    page: u64,
    page_size: u64,
) -> Result<PageResponse<UserAttendanceHistoryRow>, AppError> {
    require_admin(actor)?;
    let pid = parse_pid(user_pid)?;
    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    let user = users::Entity::find()
        .filter(users::Column::Pid.eq(pid))
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let res =
        event_check_ins::Model::find_user_attendance_page(&tx, user.id, outcome, page, page_size)
            .await?;
    tx.commit().await?;
    Ok(res)
}

/// Paginated attendee registrations for a user, with rows and totals from a single snapshot.
///
/// # Errors
/// `forbidden` for non-admin, `not_found` for an unknown or malformed `user_pid`, database errors.
pub async fn list_registration_history(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    page: &PageParams,
) -> Result<PageResponse<UserRegistrationHistoryRow>, AppError> {
    require_admin(actor)?;
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let pid = parse_pid(user_pid)?;
    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    let user_id = users::Entity::find()
        .select_only()
        .column(users::Column::Id)
        .filter(users::Column::Pid.eq(pid))
        .into_tuple::<i64>()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    // API-53 lets an active global Admin view applications on every event, including drafts.
    let can_view_event_attendees = policies::can_view_event_attendees(actor, false, None);
    let result =
        user_registration_history::find_page(&tx, user_id, can_view_event_attendees, page).await?;
    tx.commit().await?;
    Ok(result)
}

fn extract_active_admin_actor(rows: &[users::Model], actor_id: i64) -> Result<Actor, AppError> {
    let fresh_actor = rows
        .iter()
        .find(|u| u.id == actor_id)
        .ok_or(AppError::Forbidden)?
        .to_actor()?;
    if fresh_actor.role != Role::Admin || fresh_actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    Ok(fresh_actor)
}

async fn lock_actor_and_target_for_update(
    tx: &DatabaseTransaction,
    actor_id: i64,
    target_pid: Uuid,
) -> Result<(Actor, users::Model), AppError> {
    let locked_rows = users::Entity::find()
        .filter(
            Condition::any()
                .add(users::Column::Id.eq(actor_id))
                .add(users::Column::Pid.eq(target_pid)),
        )
        .order_by_asc(users::Column::Id)
        .lock_exclusive()
        .all(tx)
        .await?;
    let fresh_actor = extract_active_admin_actor(&locked_rows, actor_id)?;
    let target = locked_rows
        .iter()
        .find(|u| u.pid == target_pid)
        .cloned()
        .ok_or(AppError::NotFound)?;
    Ok((fresh_actor, target))
}

/// Suspend an account (7.9) and return `(user, active_avatar)` for `AdminUserView`.
/// Already suspended: returned unchanged, no second `token_version` bump.
///
/// # Errors
/// `not_found`, `forbidden` (non-admin/suspended actor, self, or admin target, TC-AZ-09),
/// database errors.
pub async fn suspend_with_avatar(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    reason: String,
) -> Result<(users::Model, Option<user_avatars::Model>), AppError> {
    require_admin(actor)?;
    let pid = parse_pid(user_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let (fresh_actor, target) = lock_actor_and_target_for_update(&tx, actor.id, pid).await?;
    if !policies::can_change_user_status(&fresh_actor, target.id, target.role()?) {
        return Err(AppError::Forbidden);
    }
    if target.account_status()? == AccountStatus::Deactivated {
        return Err(AppError::InvalidStateTransition {
            from: AccountStatus::Deactivated.as_str().to_string(),
            to: AccountStatus::Suspended.as_str().to_string(),
        });
    }
    if target.account_status()? == AccountStatus::Suspended {
        let avatar = user_avatars_model::Model::find_active_for_user(&tx, target.id).await?;
        return Ok((target, avatar));
    }
    let was_visible = contributions_realtime::publicly_visible(
        true,
        target.public_profile_enabled,
        member_leaderboard_settings::Model::is_opted_in(&tx, target.id).await?,
    );
    let updated = identity::suspend_in_tx(&tx, target.id, Some(fresh_actor.id), &reason).await?;
    admin_audit_logs::Model::record_in_tx(
        &tx,
        fresh_actor.id,
        updated.pid,
        AuditPayload::UserSuspended {
            reason: updated
                .status_reason
                .clone()
                .unwrap_or_else(|| reason.clone()),
        },
    )
    .await?;
    let avatar = user_avatars_model::Model::find_active_for_user(&tx, updated.id).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:users",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    realtime::publish_control(ctx, ControlSignal::InvalidateUser(updated.id));
    contributions_realtime::publish_visibility_changed(ctx, was_visible, false);
    tracing::info!(
        actor_pid = %fresh_actor.pid,
        target_pid = %updated.pid,
        reason_len = reason.chars().count(),
        "user_suspended"
    );
    Ok((updated, avatar))
}

/// Suspend an account (7.9). Already suspended: returned unchanged, no second `token_version`
/// bump.
///
/// # Errors
/// `not_found`, `forbidden` (non-admin/suspended actor, self, or admin target, TC-AZ-09),
/// database errors.
pub async fn suspend(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    reason: String,
) -> Result<users::Model, AppError> {
    suspend_with_avatar(ctx, actor, user_pid, reason)
        .await
        .map(|(user, _)| user)
}

/// Reactivate a suspended account (7.9) with an optional audit reason and return
/// `(user, active_avatar)` for `AdminUserView`. `token_version` stays unchanged.
/// Already active: returned unchanged without emitting a duplicate audit entry.
///
/// # Errors
/// `not_found`, `forbidden` (non-admin/suspended actor, self, or admin target),
/// `invalid_state_transition` (`deactivated` target), `validation_failed`, database errors.
pub async fn reactivate_with_reason_and_avatar(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    reason: Option<String>,
) -> Result<(users::Model, Option<user_avatars::Model>), AppError> {
    require_admin(actor)?;
    let pid = parse_pid(user_pid)?;
    let normalized_reason = reason
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty());
    if let Some(ref r) = normalized_reason {
        if r.chars().count() > 500 {
            return Err(AppError::validation(
                "reason",
                "length",
                "The reactivation reason must not exceed 500 characters.",
            ));
        }
    }
    let tx = begin_locking_tx(&ctx.db).await?;
    let (fresh_actor, target) = lock_actor_and_target_for_update(&tx, actor.id, pid).await?;
    if !policies::can_change_user_status(&fresh_actor, target.id, target.role()?) {
        return Err(AppError::Forbidden);
    }
    if target.account_status()? == AccountStatus::Deactivated {
        return Err(AppError::InvalidStateTransition {
            from: AccountStatus::Deactivated.as_str().to_string(),
            to: AccountStatus::Active.as_str().to_string(),
        });
    }
    if target.account_status()? == AccountStatus::Active {
        let avatar = user_avatars_model::Model::find_active_for_user(&tx, target.id).await?;
        return Ok((target, avatar));
    }
    let now_visible = contributions_realtime::publicly_visible(
        true,
        target.public_profile_enabled,
        member_leaderboard_settings::Model::is_opted_in(&tx, target.id).await?,
    );
    let mut am = target.into_active_model();
    am.status = Set(AccountStatus::Active.as_str().to_string());
    am.status_reason = Set(None);
    am.status_changed_at = Set(Some(now()));
    am.status_changed_by = Set(Some(fresh_actor.id));
    let updated = am.update(&tx).await?;
    admin_audit_logs::Model::record_in_tx(
        &tx,
        fresh_actor.id,
        updated.pid,
        AuditPayload::UserReactivated {
            reason: normalized_reason,
        },
    )
    .await?;
    let avatar = user_avatars_model::Model::find_active_for_user(&tx, updated.id).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:users",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(updated.id));
    contributions_realtime::publish_visibility_changed(ctx, false, now_visible);
    tracing::info!(actor_pid = %fresh_actor.pid, target_pid = %updated.pid, "user_reactivated");
    Ok((updated, avatar))
}

/// Reactivate a suspended account (7.9) and return `(user, active_avatar)` for `AdminUserView`.
/// `token_version` stays unchanged. Already active: returned unchanged.
///
/// # Errors
/// `not_found`, `forbidden` (non-admin/suspended actor, self, or admin target),
/// `invalid_state_transition` (`deactivated` target), database errors.
pub async fn reactivate_with_avatar(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
) -> Result<(users::Model, Option<user_avatars::Model>), AppError> {
    reactivate_with_reason_and_avatar(ctx, actor, user_pid, None).await
}

/// Reactivate a suspended account (7.9). `token_version` stays unchanged. Already active:
/// returned unchanged.
///
/// # Errors
/// `not_found`, `forbidden` (non-admin/suspended actor, self, or admin target), database errors.
pub async fn reactivate(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
) -> Result<users::Model, AppError> {
    reactivate_with_avatar(ctx, actor, user_pid)
        .await
        .map(|(user, _)| user)
}

/// Change a user's global role (`user` <-> `admin`) and return `(user, active_avatar)` for
/// `AdminUserView`. Same role: returned unchanged with no `token_version` bump.
///
/// # Errors
/// `not_found`, `forbidden` (non-admin/suspended actor or self target), `last_admin_protected`,
/// `service_unavailable` on lock timeout or `token_version` overflow, database errors.
pub async fn change_role_with_avatar(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    new_role: Role,
) -> Result<(users::Model, Option<user_avatars::Model>), AppError> {
    require_admin(actor)?;
    let pid = parse_pid(user_pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let locked_rows = users::Entity::find()
        .filter(
            Condition::any()
                .add(
                    Condition::all()
                        .add(users::Column::Role.eq(Role::Admin.as_str()))
                        .add(users::Column::Status.eq(AccountStatus::Active.as_str())),
                )
                .add(users::Column::Pid.eq(pid))
                .add(users::Column::Id.eq(actor.id)),
        )
        .order_by_asc(users::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let fresh_actor = extract_active_admin_actor(&locked_rows, actor.id)?;

    let target = locked_rows
        .iter()
        .find(|u| u.pid == pid)
        .cloned()
        .ok_or(AppError::NotFound)?;

    if !policies::can_change_user_role(&fresh_actor, target.id) {
        return Err(AppError::Forbidden);
    }

    let target_status = target.account_status()?;
    if target_status == AccountStatus::Deactivated {
        return Err(AppError::InvalidStateTransition {
            from: AccountStatus::Deactivated.as_str().to_string(),
            to: format!("role:{}", new_role.as_str()),
        });
    }

    let previous_role = target.role()?;
    if previous_role == new_role {
        let avatar = user_avatars_model::Model::find_active_for_user(&tx, target.id).await?;
        return Ok((target, avatar));
    }

    let active_admin_count = locked_rows
        .iter()
        .filter(|u| u.role == Role::Admin.as_str() && u.status == AccountStatus::Active.as_str())
        .count();
    if !policies::can_demote_active_admin(
        previous_role,
        target_status,
        new_role,
        active_admin_count,
    ) {
        return Err(AppError::LastAdminProtected);
    }

    if previous_role == Role::Admin
        && target_status == AccountStatus::Active
        && new_role == Role::User
    {
        let active_admin_ids: Vec<i64> = locked_rows
            .iter()
            .filter(|u| {
                u.role == Role::Admin.as_str() && u.status == AccountStatus::Active.as_str()
            })
            .map(|u| u.id)
            .collect();
        let active_mfa_ids =
            user_totp_credentials::Model::find_active_user_ids_for_share(&tx, &active_admin_ids)
                .await?;
        let policy = email_ownership_policies::load_effective_for_share(&tx).await?;
        let target_has_mfa = target.mfa_enabled_at.is_some() && active_mfa_ids.contains(&target.id);
        let active_mfa_admin_count = locked_rows
            .iter()
            .filter(|u| {
                u.role == Role::Admin.as_str()
                    && u.status == AccountStatus::Active.as_str()
                    && u.mfa_enabled_at.is_some()
                    && active_mfa_ids.contains(&u.id)
            })
            .count();
        if !policies::can_demote_active_mfa_admin(
            policy.require_mfa_for_admins,
            previous_role,
            target_status,
            target_has_mfa,
            new_role,
            active_mfa_admin_count,
        ) {
            return Err(AppError::LastMfaAdminProtected);
        }
    }

    let token_version = target
        .token_version
        .checked_add(1)
        .ok_or_else(|| AppError::ServiceUnavailable("token_version overflow".to_string()))?;
    let mut am = target.into_active_model();
    am.role = Set(new_role.as_str().to_string());
    am.token_version = Set(token_version);
    let updated = am.update(&tx).await?;
    crate::models::user_sessions::revoke_all_for_user(
        &tx,
        updated.id,
        crate::models::user_sessions::REASON_ROLE_CHANGED,
    )
    .await?;
    if previous_role == Role::Admin && new_role == Role::User {
        crate::services::contributions::access::revoke_all_in_tx(&tx, updated.id, "role_changed")
            .await?;
    }
    admin_audit_logs::Model::record_in_tx(
        &tx,
        fresh_actor.id,
        updated.pid,
        AuditPayload::UserRoleChanged {
            from_role: previous_role.as_str(),
            to_role: new_role.as_str(),
        },
    )
    .await?;
    let avatar = user_avatars_model::Model::find_active_for_user(&tx, updated.id).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:users",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    realtime::publish_control(ctx, ControlSignal::InvalidateUser(updated.id));
    tracing::info!(
        actor_pid = %fresh_actor.pid,
        target_pid = %updated.pid,
        previous_role = previous_role.as_str(),
        new_role = new_role.as_str(),
        "user_role_changed"
    );
    Ok((updated, avatar))
}

/// Change a user's global role (`user` <-> `admin`). Same role: returned unchanged with no
/// `token_version` bump. A real role change increments `token_version` to invalidate stale JWTs.
///
/// # Errors
/// `not_found`, `forbidden` (non-admin/suspended actor or self target), `last_admin_protected`,
/// database errors.
pub async fn change_role(
    ctx: &AppContext,
    actor: &Actor,
    user_pid: &str,
    new_role: Role,
) -> Result<users::Model, AppError> {
    change_role_with_avatar(ctx, actor, user_pid, new_role)
        .await
        .map(|(user, _)| user)
}

/// Manually verify a user's account gate (`admin_manual`) without establishing email ownership
/// (API-57, design 7.14, 8.14).
///
/// # Errors
/// `not_found`, `forbidden` (non-admin, suspended, demoted under lock, or self target),
/// `unauthorized` (actor `tv` changed under lock), `validation_failed`, `service_unavailable`
/// (manual verification disabled, lock timeout, or generation overflow).
pub async fn verify_account(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    user_pid: &str,
    reason: Option<&str>,
) -> Result<identity::ManualVerifyResult, AppError> {
    require_admin(actor)?;
    let pid = parse_pid(user_pid)?;
    let result = identity::verify_account_manual(ctx, actor, actor_tv, pid, reason).await?;
    if result.changed {
        realtime::publish(
            ctx,
            RealtimeModule::AdminDashboard,
            "admin:users",
            EventAudience::AdminOnly,
        );
        realtime::notify_audit_logged(ctx);
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(result.user.id));
    }
    Ok(result)
}
