//! Scoped event staff assignment management and runtime scope verification (`Finding 23`,
//! `API-118..121`).
//!
//! Global lock order (`docs/SYSTEM_DESIGN.md` & F23 §2.2):
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> detail table ->
//! `event_staff_assignments` (`FOR UPDATE` on assign/revoke, `FOR SHARE` on scoped actions) ->
//! `users FOR SHARE` (`id ASC`).

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseTransaction, EntityTrait, IntoActiveModel, JoinType, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, RelationTrait,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    extractors::listing::{parse_vn_search_patterns, PageParams},
    models::{
        _entities::{
            event_banners, event_staff_assignments as esa_entity, events as events_entity,
            user_avatars, users as users_entity,
        },
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        event_banners::Model as EventBannerModel,
        event_participations::Model as ParticipationModel,
        event_staff_assignments::{
            ActiveModel as EsaActiveModel, Model as EsaModel, MyStaffEventRow,
            StaffAssignmentStatus, StaffEventCounts, StaffEventStatusFilter, StaffEventsSort,
            StaffListStatusFilter,
        },
        events::{self, EventStatus},
        user_avatars::AvatarStatus,
    },
    services::{
        begin_locking_tx,
        realtime::{self, ControlSignal, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
};

/// Hydrated row for `API-118..120`.
#[derive(Debug, Clone)]
pub struct AdminEventStaffItem {
    pub assignment: EsaModel,
    pub role: EventStaffRole,
    pub event: events_entity::Model,
    pub user: users_entity::Model,
    pub avatar: Option<user_avatars::Model>,
    pub granted_by: users_entity::Model,
    pub revoked_by: Option<users_entity::Model>,
}

/// Hydrated row for `API-121`.
#[derive(Debug, Clone)]
pub struct MyStaffEventItem {
    pub row: MyStaffEventRow,
    pub banner: Option<event_banners::Model>,
}

/// Outcome of `POST /api/v1/admin/events/{event_id}/staff` (`API-119`).
#[derive(Debug, Clone)]
pub struct AssignStaffOutcome {
    pub item: AdminEventStaffItem,
    pub created: bool,
}

#[derive(Debug, Clone)]
pub enum StaffTargetIdentifier {
    UserId(Uuid),
    Email(String),
}

#[derive(Debug, Clone, Default)]
pub struct MyStaffEventsFilter {
    pub status: StaffEventStatusFilter,
    pub staff_role: Option<EventStaffRole>,
    pub q: Option<String>,
    pub sort: StaffEventsSort,
}

impl MyStaffEventsFilter {
    pub fn parse(
        status: Option<&str>,
        staff_role: Option<&str>,
        q: Option<&str>,
        sort: Option<&str>,
    ) -> Result<Self, AppError> {
        let status = StaffEventStatusFilter::parse(status)?;
        let staff_role = staff_role
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(EventStaffRole::parse_input)
            .transpose()?;
        let q = q
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(ref query) = q {
            let _ = parse_vn_search_patterns(query)?;
        }
        let sort = StaffEventsSort::parse(sort)?;
        Ok(Self {
            status,
            staff_role,
            q,
            sort,
        })
    }
}

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn sorted_pair(a: i64, b: i64) -> Vec<i64> {
    if a == b {
        vec![a]
    } else if a < b {
        vec![a, b]
    } else {
        vec![b, a]
    }
}

async fn hydrate_staff_items<C: ConnectionTrait>(
    db: &C,
    event: &events_entity::Model,
    rows: Vec<EsaModel>,
) -> Result<Vec<AdminEventStaffItem>, AppError> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut user_ids: Vec<i64> = Vec::with_capacity(rows.len() * 3);
    let mut staff_user_ids: Vec<i64> = Vec::with_capacity(rows.len());
    for row in &rows {
        user_ids.push(row.user_id);
        staff_user_ids.push(row.user_id);
        user_ids.push(row.granted_by);
        if let Some(rev) = row.revoked_by {
            user_ids.push(rev);
        }
    }
    user_ids.sort_unstable();
    user_ids.dedup();
    staff_user_ids.sort_unstable();
    staff_user_ids.dedup();

    let users_map: HashMap<i64, users_entity::Model> = users_entity::Entity::find()
        .filter(users_entity::Column::Id.is_in(user_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let avatars_map: HashMap<i64, user_avatars::Model> = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.is_in(staff_user_ids))
        .filter(user_avatars::Column::Status.eq(AvatarStatus::Active.as_str()))
        .all(db)
        .await?
        .into_iter()
        .map(|a| (a.user_id, a))
        .collect();

    let mut items = Vec::with_capacity(rows.len());
    for assignment in rows {
        let role = assignment.role_enum()?;
        let user = users_map
            .get(&assignment.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("staff assignment missing user".into()))?;
        let granted_by = users_map
            .get(&assignment.granted_by)
            .cloned()
            .ok_or_else(|| AppError::Internal("staff assignment missing granted_by user".into()))?;
        let revoked_by = assignment
            .revoked_by
            .and_then(|id| users_map.get(&id).cloned());
        let avatar = avatars_map.get(&assignment.user_id).cloned();
        items.push(AdminEventStaffItem {
            assignment,
            role,
            event: event.clone(),
            user,
            avatar,
            granted_by,
            revoked_by,
        });
    }
    Ok(items)
}

/// `GET /api/v1/admin/events/{event_id}/staff` (`API-118`): global Admin only.
pub async fn list_event_staff(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    status_filter: StaffListStatusFilter,
    page: &PageParams,
) -> Result<(PageResponse<AdminEventStaffItem>, StaffEventCounts), AppError> {
    if !policies::can_manage_event_staff(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let pid = parse_pid(event_pid)?;
    let event = events::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let summary = EsaModel::summary_counts_for_event(&ctx.db, event.id).await?;
    let page_rows = EsaModel::fetch_page_for_event(&ctx.db, event.id, status_filter, page).await?;
    let items = hydrate_staff_items(&ctx.db, &event, page_rows.page).await?;
    Ok((
        PageResponse {
            page: items,
            meta: page_rows.meta,
        },
        summary,
    ))
}

/// `POST /api/v1/admin/events/{event_id}/staff` (`API-119`): global Admin only.
///
/// Lock order: `events FOR UPDATE` -> `event_staff_assignments FOR UPDATE` ->
/// `users FOR SHARE` (`id ASC`) -> insert/update -> `admin_audit_logs`.
pub async fn assign_or_update_staff(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    target: StaffTargetIdentifier,
    role: EventStaffRole,
) -> Result<AssignStaffOutcome, AppError> {
    if !policies::can_manage_event_staff(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let pid = parse_pid(event_pid)?;

    // Unlocked target pre-resolution so locking follows canonical order.
    let target_pre_id: i64 = match &target {
        StaffTargetIdentifier::UserId(uid) => {
            users_entity::Entity::find()
                .filter(users_entity::Column::Pid.eq(*uid))
                .one(&ctx.db)
                .await?
                .ok_or(AppError::UserNotFound)?
                .id
        }
        StaffTargetIdentifier::Email(email) => {
            let normalized = email.trim().to_ascii_lowercase();
            users_entity::Entity::find()
                .filter(Expr::cust_with_values(
                    r#"lower("users"."email") = $1"#,
                    [normalized],
                ))
                .one(&ctx.db)
                .await?
                .ok_or(AppError::UserNotFound)?
                .id
        }
    };

    let tx = begin_locking_tx(&ctx.db).await?;

    // 1. events FOR UPDATE
    let event = events::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;

    // 2. Existing active assignment on (event.id, target_pre_id) FOR UPDATE
    let existing = EsaModel::find_active_for_update(&tx, event.id, target_pre_id).await?;
    let active_count = EsaModel::count_active_for_event_in_tx(&tx, event.id).await?;

    // 3. users FOR SHARE in ascending id order
    let user_ids = sorted_pair(actor.id, target_pre_id);
    let user_rows = crate::models::users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
    let admin_row = user_rows
        .iter()
        .find(|u| u.id == actor.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;
    let target_user = user_rows
        .iter()
        .find(|u| u.id == target_pre_id)
        .cloned()
        .ok_or(AppError::UserNotFound)?;

    // Re-check caller privilege on locked user row before checking event/target state.
    if !policies::can_manage_event_staff(admin_row.role()?, admin_row.account_status()?) {
        return Err(AppError::Forbidden);
    }

    // Eligibility checks on locked target user (`409 staff_user_ineligible`).
    if target_user.account_status()? != AccountStatus::Active {
        return Err(AppError::StaffUserIneligible {
            reason: "not_active",
        });
    }
    if target_user.email_verified_at.is_none() {
        return Err(AppError::StaffUserIneligible {
            reason: "email_not_verified",
        });
    }
    if target_user.role()? == Role::Admin {
        return Err(AppError::StaffUserIneligible {
            reason: "already_global_admin",
        });
    }

    // Event lifecycle check: allowed only on `draft | published`.
    let event_status = event.status_enum()?;
    if !matches!(event_status, EventStatus::Draft | EventStatus::Published) {
        return Err(AppError::InvalidStateTransition {
            from: event_status.as_str().to_string(),
            to: "staff_assigned".to_string(),
        });
    }

    let (assignment, created) = if let Some(current) = existing {
        let current_role = current.role_enum()?;
        if current_role == role {
            // Idempotent repeat: return 200 without overwriting timestamps or creating audit noise.
            let mut items = hydrate_staff_items(&tx, &event, vec![current]).await?;
            let item = items
                .pop()
                .ok_or_else(|| AppError::Internal("hydrated staff item missing".into()))?;
            tx.commit().await?;
            return Ok(AssignStaffOutcome {
                item,
                created: false,
            });
        }
        let mut am = current.into_active_model();
        am.staff_role = Set(role.as_str().to_string());
        let updated = am.update(&tx).await?;
        AdminAuditModel::record_in_tx(
            &tx,
            admin_row.id,
            event.pid,
            AuditPayload::EventStaffAssigned {
                staff_assignment_id: updated.pid,
                staff_user_id: target_user.pid,
                staff_role: role.as_str(),
                previous_staff_role: Some(current_role.as_str()),
            },
        )
        .await?;
        (updated, false)
    } else {
        let limit = settings.event_staff.max_active_per_event;
        if active_count >= limit {
            return Err(AppError::StaffLimitReached { limit });
        }
        let inserted = EsaActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(Some(event.id)),
            event_pid: Set(event.pid),
            user_id: Set(target_user.id),
            staff_role: Set(role.as_str().to_string()),
            status: Set(StaffAssignmentStatus::Active.as_str().to_string()),
            granted_by: Set(admin_row.id),
            revoked_by: Set(None),
            revoked_at: Set(None),
            ..Default::default()
        }
        .insert(&tx)
        .await?;
        AdminAuditModel::record_in_tx(
            &tx,
            admin_row.id,
            event.pid,
            AuditPayload::EventStaffAssigned {
                staff_assignment_id: inserted.pid,
                staff_user_id: target_user.pid,
                staff_role: role.as_str(),
                previous_staff_role: None,
            },
        )
        .await?;
        (inserted, true)
    };

    let mut items = hydrate_staff_items(&tx, &event, vec![assignment]).await?;
    let item = items
        .pop()
        .ok_or_else(|| AppError::Internal("hydrated staff item missing".into()))?;
    tx.commit().await?;

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::AdminDashboard,
        event.pid,
        format!("event:{}:staff", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "me:staff",
        EventAudience::User(target_user.id),
    );
    realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(target_user.id));
    realtime::notify_audit_logged(ctx);

    tracing::info!(
        event_pid = %event.pid,
        assignment_pid = %item.assignment.pid,
        target_user_pid = %target_user.pid,
        staff_role = role.as_str(),
        created,
        admin_pid = %admin_row.pid,
        "event staff assignment saved"
    );

    Ok(AssignStaffOutcome { item, created })
}

/// `POST /api/v1/admin/events/{event_id}/staff/{staff_id}/revoke` (`API-120`): global Admin only.
/// Allowed across all 4 event statuses; idempotent `200 OK` when already revoked.
pub async fn revoke_staff(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    staff_pid: &str,
) -> Result<AdminEventStaffItem, AppError> {
    if !policies::can_manage_event_staff(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let ev_pid = parse_pid(event_pid)?;
    let assignment_pid = parse_pid(staff_pid)?;

    let tx = begin_locking_tx(&ctx.db).await?;

    // 1. events FOR UPDATE
    let event = events::Model::find_by_pid_for_update(&tx, ev_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    // 2. event_staff_assignments FOR UPDATE
    let assignment = EsaModel::find_by_pid_for_event_for_update(&tx, event.id, assignment_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    // 3. users FOR SHARE (admin & assigned user)
    let user_ids = sorted_pair(actor.id, assignment.user_id);
    let user_rows = crate::models::users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
    let admin_row = user_rows
        .iter()
        .find(|u| u.id == actor.id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;
    let target_user = user_rows
        .iter()
        .find(|u| u.id == assignment.user_id)
        .cloned()
        .ok_or_else(|| AppError::Internal("staff assignment missing user".into()))?;

    if !policies::can_manage_event_staff(admin_row.role()?, admin_row.account_status()?) {
        return Err(AppError::Forbidden);
    }

    let final_assignment = if assignment.status_enum()? == StaffAssignmentStatus::Revoked {
        assignment
    } else {
        let role = assignment.role_enum()?;
        let mut am = assignment.into_active_model();
        am.status = Set(StaffAssignmentStatus::Revoked.as_str().to_string());
        am.revoked_by = Set(Some(admin_row.id));
        am.revoked_at = Set(Some(Utc::now().into()));
        let updated = am.update(&tx).await?;
        if target_user.role()? != Role::Admin {
            let now_fixed = Utc::now().fixed_offset();
            let open_prep_task_ids: Vec<i64> =
                crate::models::_entities::event_prep_tasks::Entity::find()
                    .select_only()
                    .column(crate::models::_entities::event_prep_tasks::Column::Id)
                    .filter(
                        crate::models::_entities::event_prep_tasks::Column::EventId.eq(event.id),
                    )
                    .filter(
                        crate::models::_entities::event_prep_tasks::Column::AssigneeUserId
                            .eq(target_user.id),
                    )
                    .filter(
                        crate::models::_entities::event_prep_tasks::Column::Status
                            .is_in(["todo", "in_progress"]),
                    )
                    .order_by_asc(crate::models::_entities::event_prep_tasks::Column::Id)
                    .lock(sea_orm::sea_query::LockType::Update)
                    .into_tuple()
                    .all(&tx)
                    .await?;
            if !open_prep_task_ids.is_empty() {
                crate::models::_entities::event_prep_tasks::Entity::update_many()
                    .col_expr(
                        crate::models::_entities::event_prep_tasks::Column::AssigneeUserId,
                        Expr::value(Option::<i64>::None),
                    )
                    .col_expr(
                        crate::models::_entities::event_prep_tasks::Column::UpdatedBy,
                        Expr::value(Some(admin_row.id)),
                    )
                    .col_expr(
                        crate::models::_entities::event_prep_tasks::Column::UpdatedAt,
                        Expr::value(now_fixed),
                    )
                    .filter(
                        crate::models::_entities::event_prep_tasks::Column::Id
                            .is_in(open_prep_task_ids),
                    )
                    .exec(&tx)
                    .await?;
            }
        }
        AdminAuditModel::record_in_tx(
            &tx,
            admin_row.id,
            event.pid,
            AuditPayload::EventStaffRevoked {
                staff_assignment_id: updated.pid,
                staff_user_id: target_user.pid,
                staff_role: role.as_str(),
            },
        )
        .await?;
        updated
    };

    let mut items = hydrate_staff_items(&tx, &event, vec![final_assignment]).await?;
    let item = items
        .pop()
        .ok_or_else(|| AppError::Internal("hydrated staff item missing".into()))?;
    tx.commit().await?;

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::AdminDashboard,
        event.pid,
        format!("event:{}:staff", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "me:staff",
        EventAudience::User(target_user.id),
    );
    realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(target_user.id));
    realtime::notify_audit_logged(ctx);

    tracing::info!(
        event_pid = %event.pid,
        assignment_pid = %item.assignment.pid,
        admin_pid = %admin_row.pid,
        "event staff assignment revoked"
    );

    Ok(item)
}

/// `GET /api/v1/me/staff-events` (`API-121`): active assignments on non-draft events for the
/// authenticated user. Returns an empty page when inactive or email-unverified.
pub async fn list_my_staff_events(
    ctx: &AppContext,
    actor: &Actor,
    actor_email_verified: bool,
    filter: MyStaffEventsFilter,
    page: &PageParams,
) -> Result<PageResponse<MyStaffEventItem>, AppError> {
    if actor.status != AccountStatus::Active || !actor_email_verified {
        return Ok(PageResponse {
            page: Vec::new(),
            meta: loco_rs::controller::views::pagination::PagerMeta {
                page: page.page,
                page_size: page.page_size,
                total_pages: 0,
                total_items: 0,
            },
        });
    }

    let mut select = esa_entity::Entity::find()
        .join(JoinType::InnerJoin, esa_entity::Relation::Events.def())
        .filter(esa_entity::Column::UserId.eq(actor.id))
        .filter(esa_entity::Column::Status.eq(StaffAssignmentStatus::Active.as_str()))
        .filter(esa_entity::Column::EventId.is_not_null())
        .filter(events_entity::Column::Status.ne(EventStatus::Draft.as_str()));

    if let Some(status_str) = filter.status.as_db_status() {
        select = select.filter(events_entity::Column::Status.eq(status_str));
    }
    if let Some(role) = filter.staff_role {
        select = select.filter(esa_entity::Column::StaffRole.eq(role.as_str()));
    }
    if let Some(q) = filter.q.as_deref() {
        let (folded_pattern, _) = parse_vn_search_patterns(q)?;
        select = select.filter(Condition::all().add(Expr::cust_with_values(
            r#"public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)"#,
            [folded_pattern],
        )));
    }

    let select = match filter.sort {
        StaffEventsSort::StartsAtAsc => select
            .order_by_asc(events_entity::Column::StartsAt)
            .order_by_asc(esa_entity::Column::Id),
        StaffEventsSort::StartsAtDesc => select
            .order_by_desc(events_entity::Column::StartsAt)
            .order_by_desc(esa_entity::Column::Id),
        StaffEventsSort::CheckInPriority => events::order_by_check_in_priority(select),
    };

    let page_size = page.page_size;
    let page_num = page.page;
    let paginator = select.paginate(&ctx.db, page_size);
    let total_items = paginator.num_items().await?;
    let total_pages = if total_items == 0 {
        0
    } else {
        total_items.div_ceil(page_size)
    };
    let rows = paginator.fetch_page(page_num.saturating_sub(1)).await?;

    if rows.is_empty() {
        return Ok(PageResponse {
            page: Vec::new(),
            meta: loco_rs::controller::views::pagination::PagerMeta {
                page: page_num,
                page_size,
                total_pages,
                total_items,
            },
        });
    }

    let event_ids: Vec<i64> = rows.iter().filter_map(|r| r.event_id).collect();
    let events_map: HashMap<i64, events_entity::Model> = events_entity::Entity::find()
        .filter(events_entity::Column::Id.is_in(event_ids.clone()))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();
    let banners = EventBannerModel::find_active_for_events(&ctx.db, &event_ids).await?;

    let mut co_organizer_event_ids: Vec<i64> = Vec::new();
    for r in &rows {
        if r.role_enum()? == EventStaffRole::CoOrganizer {
            if let Some(eid) = r.event_id {
                co_organizer_event_ids.push(eid);
            }
        }
    }
    co_organizer_event_ids.sort_unstable();
    co_organizer_event_ids.dedup();

    let pending_counts = if co_organizer_event_ids.is_empty() {
        HashMap::new()
    } else {
        ParticipationModel::pending_application_counts_by_event_ids(
            &ctx.db,
            &co_organizer_event_ids,
        )
        .await?
    };

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let eid = row
            .event_id
            .ok_or_else(|| AppError::Internal("active staff assignment missing event_id".into()))?;
        let event = events_map
            .get(&eid)
            .cloned()
            .ok_or_else(|| AppError::Internal("staff assignment missing event row".into()))?;
        let staff_role = row.role_enum()?;
        let pending_application_count = if staff_role == EventStaffRole::CoOrganizer {
            Some(pending_counts.get(&eid).copied().unwrap_or(0))
        } else {
            None
        };
        let banner = banners.get(&eid).cloned();
        items.push(MyStaffEventItem {
            row: MyStaffEventRow {
                event,
                staff_role,
                assigned_at: row.created_at.to_utc(),
                pending_application_count,
            },
            banner,
        });
    }

    Ok(PageResponse {
        page: items,
        meta: loco_rs::controller::views::pagination::PagerMeta {
            page: page_num,
            page_size,
            total_pages,
            total_items,
        },
    })
}

/// Reusable unlocked authorization helper for single-event scoped endpoints (`API-36`, `API-68`,
/// `API-72`, `API-82..83`, etc.). Draft events remain hidden (`404 NotFound`) from non-Admin staff.
pub async fn require_event_access<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    event_status: EventStatus,
    actor: &Actor,
    required_role: EventStaffRole,
) -> Result<Option<EventStaffRole>, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if actor.role == Role::Admin {
        return Ok(None);
    }
    if !EsaModel::has_any_active_eligible_role(db, actor.id, required_role).await? {
        return Err(AppError::Forbidden);
    }
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let Some(role) =
        EsaModel::verify_active_eligible_role(db, event_id, actor.id, required_role).await?
    else {
        return Err(AppError::Forbidden);
    };
    Ok(Some(role))
}

/// Transactional helper: acquires `event_staff_assignments FOR SHARE` (before `users FOR SHARE`) for
/// non-Admin callers on non-draft events and returns `Option<EventStaffRole>` for subsequent policy
/// evaluation against the `users FOR SHARE` row.
pub async fn lock_event_staff_role_in_tx(
    tx: &DatabaseTransaction,
    event_id: i64,
    event_status: EventStatus,
    actor: &Actor,
) -> Result<Option<EventStaffRole>, AppError> {
    if actor.role == Role::Admin {
        return Ok(None);
    }
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let assignment = EsaModel::find_active_for_share(tx, event_id, actor.id).await?;
    assignment.map(|a| a.role_enum()).transpose()
}

/// Single-item organizer pre-check (Step A of F23 §2.4): non-Admin callers with zero active
/// `co_organizer` assignments immediately get `403 Forbidden` before looking up target rows.
pub async fn ensure_organizer_or_admin_candidate<C: ConnectionTrait>(
    db: &C,
    actor: &Actor,
) -> Result<(), AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if actor.role == Role::Admin {
        return Ok(());
    }
    if !EsaModel::has_any_active_eligible_role(db, actor.id, EventStaffRole::CoOrganizer).await? {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

/// Cross-event list scope guard (`API-38`, `API-52`, `API-66`, F23 §2.4):
/// - Global active `Admin`: `event_id` optional (`Ok(None)`).
/// - Non-Admin with zero active eligible `co_organizer` roles: `403 Forbidden`.
/// - Non-Admin co-organizer omitting `event_id`: `400 validation_failed` (`event_id_required`).
/// - Non-Admin co-organizer passing `event_id` for missing/draft event -> `404 NotFound`, or
///   unassigned event -> `403 Forbidden`.
pub async fn resolve_cross_event_list_scope<C: ConnectionTrait>(
    db: &C,
    actor: &Actor,
    event_pid: Option<Uuid>,
) -> Result<Option<(events_entity::Model, Option<EventStaffRole>)>, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if actor.role == Role::Admin {
        if let Some(pid) = event_pid {
            let Some(ev) = events::Model::find_by_pid(db, pid).await? else {
                return Ok(None);
            };
            return Ok(Some((ev, None)));
        }
        return Ok(None);
    }

    if !EsaModel::has_any_active_eligible_role(db, actor.id, EventStaffRole::CoOrganizer).await? {
        return Err(AppError::Forbidden);
    }
    let Some(pid) = event_pid else {
        return Err(AppError::validation(
            "event_id",
            "event_id_required",
            "Đồng tổ chức bắt buộc phải cung cấp tham số event_id của sự kiện được phân quyền.",
        ));
    };
    let event = events::Model::find_by_pid(db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let Some(role) =
        EsaModel::verify_active_eligible_role(db, event.id, actor.id, EventStaffRole::CoOrganizer)
            .await?
    else {
        return Err(AppError::Forbidden);
    };
    Ok(Some((event, Some(role))))
}
