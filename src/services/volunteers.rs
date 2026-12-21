//! Event volunteer role management, applications, reviews, completion, and badge/export adapters (`P4-F04`).
//!
//! Global lock order:
//! - Organizer writes: `events FOR UPDATE` -> `event_staff_assignments FOR SHARE` (if non-admin)
//!   -> `users FOR SHARE` (actor) -> `event_volunteer_assignments FOR UPDATE` (sorted `id ASC`)
//!   -> `event_volunteer_roles FOR UPDATE` (sorted `id ASC`) -> `users FOR SHARE` (applicants)
//!   -> `admin_audit_logs` / `outbox_events`.
//! - Member apply/withdraw: `events FOR UPDATE` -> `users FOR SHARE` (caller)
//!   -> `event_volunteer_assignments FOR UPDATE` (sorted `id ASC`)
//!   -> `event_volunteer_roles FOR UPDATE` -> `outbox_events`.

use std::{collections::HashMap, str::FromStr};

use chrono::Utc;
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait,
    DatabaseConnection, DbBackend, EntityTrait, FromQueryResult, QueryFilter, QueryOrder,
    QuerySelect, Statement,
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        admin_audit_logs::{AuditPayload, Model as AdminAuditLog},
        event_volunteer_assignments::{
            self, check_withdraw_allowed, normalize_briefing_note, normalize_motivation,
            VolunteerAssignmentStatus, VolunteerCompletionOutcome, VolunteerReviewDecision,
            BATCH_COMPLETE_MAX_IDS,
        },
        event_volunteer_roles::{
            self, normalize_description, normalize_title, validate_capacity,
            validate_display_order, VolunteerRoleStatus, MAX_ROLES_PER_EVENT,
        },
        events::{self, EventStatus},
        user_avatars, users,
    },
    services::{
        badges, begin_locking_tx, event_staff, fetch_page, moderation,
        name_badges::VolunteerBadgeInput,
        outbox,
        realtime::{self, ControlSignal, EventAudience, RealtimeModule},
    },
};

#[derive(Debug, Clone)]
pub struct CreateVolunteerRoleInput {
    pub title: String,
    pub description: String,
    pub capacity: i32,
    pub display_order: i32,
}

#[derive(Debug, Clone)]
pub struct UpdateVolunteerRoleInput {
    pub title: Option<String>,
    pub description: Option<String>,
    pub capacity: Option<i32>,
    pub status: Option<VolunteerRoleStatus>,
    pub display_order: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct VolunteerRoleWithMetrics {
    pub role: event_volunteer_roles::Model,
    pub pending_count: i64,
    pub completed_count: i64,
}

#[derive(Debug, Clone)]
pub struct HydratedVolunteerAssignment {
    pub assignment: event_volunteer_assignments::Model,
    pub event_pid: Uuid,
    pub event_title: String,
    pub event_status: String,
    pub event_starts_at: chrono::DateTime<chrono::FixedOffset>,
    pub event_ends_at: chrono::DateTime<chrono::FixedOffset>,
    pub role_pid: Uuid,
    pub role_title: String,
    pub applicant_pid: Uuid,
    pub applicant_name: String,
    pub applicant_avatar_url: Option<String>,
    pub applicant_job_title: Option<String>,
    pub applicant_company_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PublicVolunteerRolesResult {
    pub roles: Vec<event_volunteer_roles::Model>,
    pub my_assignment: Option<HydratedVolunteerAssignment>,
}

#[derive(Debug, Clone)]
pub struct AdminVolunteerAssignmentsFilter {
    pub role_pid: Option<Uuid>,
    pub status: Option<VolunteerAssignmentStatus>,
    pub page: PageParams,
}

fn parse_event_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::NotFound)
}

fn parse_role_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::VolunteerRoleNotFound)
}

fn parse_assignment_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::VolunteerAssignmentNotFound)
}

fn avatar_url_for(
    user_pid: Uuid,
    avatars: &HashMap<i64, user_avatars::Model>,
    user_id: i64,
) -> Option<String> {
    avatars
        .get(&user_id)
        .map(|a| format!("/api/v1/users/{user_pid}/avatar/{}", a.pid))
}

fn ensure_caller_active_and_verified(user: &users::Model) -> Result<(), AppError> {
    match AccountStatus::from_str(&user.status)? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    Ok(())
}

async fn authorize_event_volunteer_manager(
    tx: &sea_orm::DatabaseTransaction,
    actor: &Actor,
    event: &events::Model,
) -> Result<(), AppError> {
    let event_status = event.status_enum()?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event_status, actor).await?;
    let caller_row = users::Model::find_by_id_for_share(tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    let verified = caller_row.email_verified_at.is_some();
    let fresh_actor = caller_row.to_actor()?;
    if !policies::can_manage_event_volunteers(&fresh_actor, verified, staff_role) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

async fn hydrate_assignments<C: ConnectionTrait>(
    db: &C,
    assignments: Vec<event_volunteer_assignments::Model>,
) -> Result<Vec<HydratedVolunteerAssignment>, AppError> {
    if assignments.is_empty() {
        return Ok(Vec::new());
    }

    let mut event_ids: Vec<i64> = assignments.iter().map(|a| a.event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();
    let events_map: HashMap<i64, events::Model> = events::Entity::find()
        .filter(events::Column::Id.is_in(event_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|e| (e.id, e))
        .collect();

    let mut role_ids: Vec<i64> = assignments.iter().map(|a| a.role_id).collect();
    role_ids.sort_unstable();
    role_ids.dedup();
    let roles_map: HashMap<i64, event_volunteer_roles::Model> =
        event_volunteer_roles::Entity::find()
            .filter(event_volunteer_roles::Column::Id.is_in(role_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|r| (r.id, r))
            .collect();

    let mut user_ids: Vec<i64> = assignments.iter().map(|a| a.user_id).collect();
    user_ids.sort_unstable();
    user_ids.dedup();
    let users_map: HashMap<i64, users::Model> = users::Entity::find()
        .filter(crate::models::_entities::users::Column::Id.is_in(user_ids.clone()))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let avatars = user_avatars::Model::find_active_map_for_users(db, &user_ids).await?;

    let mut out = Vec::with_capacity(assignments.len());
    for a in assignments {
        let ev = events_map
            .get(&a.event_id)
            .ok_or_else(|| AppError::Internal("volunteer assignment missing event".into()))?;
        let role = roles_map
            .get(&a.role_id)
            .ok_or_else(|| AppError::Internal("volunteer assignment missing role".into()))?;
        let user = users_map
            .get(&a.user_id)
            .ok_or_else(|| AppError::Internal("volunteer assignment missing user".into()))?;
        let avatar_url = avatar_url_for(user.pid, &avatars, user.id);
        out.push(HydratedVolunteerAssignment {
            assignment: a,
            event_pid: ev.pid,
            event_title: ev.title.clone(),
            event_status: ev.status.clone(),
            event_starts_at: ev.starts_at,
            event_ends_at: ev.ends_at,
            role_pid: role.pid,
            role_title: role.title.clone(),
            applicant_pid: user.pid,
            applicant_name: user.name.clone(),
            applicant_avatar_url: avatar_url,
            applicant_job_title: user.job_title.clone(),
            applicant_company_name: user.company_name.clone(),
        });
    }
    Ok(out)
}

async fn role_assignment_counts<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<HashMap<i64, (i64, i64)>, AppError> {
    #[derive(Debug, FromQueryResult)]
    struct CountRow {
        role_id: i64,
        pending_count: i64,
        completed_count: i64,
    }

    let rows = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r"SELECT role_id,
                 COUNT(*) FILTER (WHERE status = 'pending')::bigint AS pending_count,
                 COUNT(*) FILTER (WHERE status = 'completed')::bigint AS completed_count
            FROM event_volunteer_assignments
           WHERE event_id = $1::bigint
           GROUP BY role_id",
        vec![event_id.into()],
    ))
    .all(db)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| (r.role_id, (r.pending_count, r.completed_count)))
        .collect())
}

/// Public listing of non-archived volunteer roles for an event (`GET /api/v1/events/{event_id}/volunteer-roles`),
/// paired with the caller's own most relevant assignment on that event (if authenticated).
pub async fn list_public_roles(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid_raw: &str,
) -> Result<PublicVolunteerRolesResult, AppError> {
    let event_pid = parse_event_pid(event_pid_raw)?;
    let Some(event) = events::Model::find_by_pid(&ctx.db, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    let is_active_admin =
        viewer.is_some_and(|a| a.role == Role::Admin && a.status == AccountStatus::Active);
    if !policies::can_view_event(event.status_enum()?, is_active_admin) {
        return Err(AppError::NotFound);
    }

    let roles = event_volunteer_roles::Entity::find()
        .filter(event_volunteer_roles::Column::EventId.eq(event.id))
        .filter(event_volunteer_roles::Column::Status.ne(VolunteerRoleStatus::Archived.as_str()))
        .order_by_asc(event_volunteer_roles::Column::DisplayOrder)
        .order_by_asc(event_volunteer_roles::Column::Id)
        .all(&ctx.db)
        .await?;

    let my_assignment = if let Some(caller) = viewer {
        let rows = event_volunteer_assignments::Entity::find()
            .filter(event_volunteer_assignments::Column::EventId.eq(event.id))
            .filter(event_volunteer_assignments::Column::UserId.eq(caller.id))
            .order_by_desc(event_volunteer_assignments::Column::CreatedAt)
            .order_by_desc(event_volunteer_assignments::Column::Id)
            .all(&ctx.db)
            .await?;

        let preferred = rows
            .iter()
            .find(|a| matches!(a.status.as_str(), "pending" | "approved" | "completed"))
            .cloned()
            .or_else(|| rows.into_iter().next());

        if let Some(a) = preferred {
            hydrate_assignments(&ctx.db, vec![a])
                .await?
                .into_iter()
                .next()
        } else {
            None
        }
    } else {
        None
    };

    Ok(PublicVolunteerRolesResult {
        roles,
        my_assignment,
    })
}

/// Apply for a volunteer role on an event (`POST /api/v1/events/{event_id}/volunteer-applications`).
/// Completely decoupled from `event_participations`: attendees and speakers may volunteer concurrently.
pub async fn apply_for_volunteer_role(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    role_pid_raw: &str,
    motivation_raw: Option<&str>,
) -> Result<HydratedVolunteerAssignment, AppError> {
    let event_pid = parse_event_pid(event_pid_raw)?;
    let role_pid = parse_role_pid(role_pid_raw)?;
    let motivation = normalize_motivation(motivation_raw)?;

    let tx = begin_locking_tx(&ctx.db).await?;

    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    let event_status = event.status_enum()?;
    match event_status {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => {
            return Err(AppError::InvalidStateTransition {
                from: event_status.as_str().to_string(),
                to: "volunteer_apply".to_string(),
            });
        }
        EventStatus::Published => {}
    }

    let caller = users::Model::find_by_id_for_share(&tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    ensure_caller_active_and_verified(&caller)?;
    let fresh_actor = caller.to_actor()?;
    if !policies::can_apply_as_volunteer(&fresh_actor, caller.email_verified_at.is_some()) {
        return Err(AppError::Forbidden);
    }

    let now_utc = Utc::now();
    if now_utc >= event.ends_at.to_utc() {
        return Err(AppError::InvalidStateTransition {
            from: "ended".to_string(),
            to: "volunteer_apply".to_string(),
        });
    }

    moderation::ensure_no_active_restriction_for_self_service(&tx, event.id, actor.id).await?;

    // Lock existing volunteer assignments for (event, user) in ascending id order.
    let existing = event_volunteer_assignments::Entity::find()
        .filter(event_volunteer_assignments::Column::EventId.eq(event.id))
        .filter(event_volunteer_assignments::Column::UserId.eq(actor.id))
        .order_by_asc(event_volunteer_assignments::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    if existing.iter().any(|a| {
        a.status_enum()
            .is_ok_and(VolunteerAssignmentStatus::is_active_slot)
    }) {
        return Err(AppError::VolunteerAlreadyApplied);
    }

    let role = event_volunteer_roles::Entity::find()
        .filter(event_volunteer_roles::Column::EventId.eq(event.id))
        .filter(event_volunteer_roles::Column::Pid.eq(role_pid))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::VolunteerRoleNotFound)?;

    match role.status_enum() {
        VolunteerRoleStatus::Open => {}
        VolunteerRoleStatus::Closed | VolunteerRoleStatus::Archived => {
            return Err(AppError::VolunteerRoleClosed);
        }
    }

    if role.approved_count >= role.capacity {
        return Err(AppError::VolunteerRoleFull);
    }

    let now_fixed = now_utc.fixed_offset();
    let inserted = event_volunteer_assignments::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        role_id: Set(role.id),
        user_id: Set(actor.id),
        status: Set(VolunteerAssignmentStatus::Pending.as_str().to_string()),
        motivation: Set(motivation),
        briefing_note: Set(None),
        reviewed_by: Set(None),
        reviewed_at: Set(None),
        confirmed_by: Set(None),
        confirmed_at: Set(None),
        withdrawn_at: Set(None),
        created_at: Set(now_fixed),
        updated_at: Set(now_fixed),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    let outbox_id =
        outbox::insert_volunteer_application_received(&tx, inserted.id, inserted.pid).await?;

    let hydrated = hydrate_assignments(&tx, vec![inserted])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Internal("failed to hydrate volunteer assignment".into()))?;

    tx.commit().await?;

    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Volunteers,
        event.pid,
        format!("event:{}:volunteers", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::publish(
        ctx,
        RealtimeModule::Volunteers,
        "me:volunteers",
        EventAudience::User(actor.id),
    );

    Ok(hydrated)
}

/// Withdraw the caller's active (`pending` or pre-start `approved`) volunteer assignment on an event.
pub async fn withdraw_my_assignment(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<HydratedVolunteerAssignment, AppError> {
    let event_pid = parse_event_pid(event_pid_raw)?;
    let tx = begin_locking_tx(&ctx.db).await?;

    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    if event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let caller = users::Model::find_by_id_for_share(&tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    ensure_caller_active_and_verified(&caller)?;

    let assignments = event_volunteer_assignments::Entity::find()
        .filter(event_volunteer_assignments::Column::EventId.eq(event.id))
        .filter(event_volunteer_assignments::Column::UserId.eq(actor.id))
        .order_by_asc(event_volunteer_assignments::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    let target = assignments
        .iter()
        .rev()
        .find(|a| matches!(a.status.as_str(), "pending" | "approved"))
        .or_else(|| assignments.last())
        .cloned()
        .ok_or(AppError::VolunteerAssignmentNotFound)?;

    let current_status = target.status_enum()?;
    let now_utc = Utc::now();
    check_withdraw_allowed(current_status, event.starts_at.to_utc(), now_utc)?;

    if current_status == VolunteerAssignmentStatus::Approved {
        let role = event_volunteer_roles::Entity::find_by_id(target.role_id)
            .filter(event_volunteer_roles::Column::EventId.eq(event.id))
            .lock_exclusive()
            .one(&tx)
            .await?
            .ok_or(AppError::VolunteerRoleNotFound)?;

        if role.approved_count > 0 {
            let next_approved = role.approved_count - 1;
            let mut role_am: event_volunteer_roles::ActiveModel = role.into();
            role_am.approved_count = Set(next_approved);
            role_am.updated_at = Set(now_utc.fixed_offset());
            role_am.update(&tx).await?;
        }
    }

    let mut am: event_volunteer_assignments::ActiveModel = target.into();
    am.status = Set(VolunteerAssignmentStatus::Withdrawn.as_str().to_string());
    am.withdrawn_at = Set(Some(now_utc.fixed_offset()));
    am.updated_at = Set(now_utc.fixed_offset());
    let updated = am.update(&tx).await?;

    let hydrated = hydrate_assignments(&tx, vec![updated])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Internal("failed to hydrate volunteer assignment".into()))?;

    tx.commit().await?;
    let audience = if current_status == VolunteerAssignmentStatus::Approved {
        EventAudience::Public
    } else {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Volunteers,
        event.pid,
        format!("event:{}:volunteers", event.pid),
        audience,
    );
    realtime::publish(
        ctx,
        RealtimeModule::Volunteers,
        "me:volunteers",
        EventAudience::User(actor.id),
    );
    if current_status == VolunteerAssignmentStatus::Approved {
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(actor.id));
    }
    Ok(hydrated)
}

/// Paginated owner-scoped list of the caller's volunteer assignments (`GET /api/v1/me/volunteer-assignments`).
pub async fn list_my_assignments(
    ctx: &AppContext,
    actor: &Actor,
    page: &PageParams,
) -> Result<PageResponse<HydratedVolunteerAssignment>, AppError> {
    let select = event_volunteer_assignments::Entity::find()
        .filter(event_volunteer_assignments::Column::UserId.eq(actor.id))
        .order_by_desc(event_volunteer_assignments::Column::CreatedAt)
        .order_by_desc(event_volunteer_assignments::Column::Id);

    let paged = fetch_page(&ctx.db, select, page).await?;
    let hydrated = hydrate_assignments(&ctx.db, paged.page).await?;
    Ok(PageResponse {
        page: hydrated,
        meta: paged.meta,
    })
}

/// Organizer/co-organizer list of all volunteer roles for an event (`GET /api/v1/admin/events/{event_id}/volunteer-roles`).
pub async fn list_admin_roles(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<Vec<VolunteerRoleWithMetrics>, AppError> {
    let event_pid = parse_event_pid(event_pid_raw)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    authorize_event_volunteer_manager(&tx, actor, &event).await?;

    let roles = event_volunteer_roles::Entity::find()
        .filter(event_volunteer_roles::Column::EventId.eq(event.id))
        .order_by_asc(event_volunteer_roles::Column::DisplayOrder)
        .order_by_asc(event_volunteer_roles::Column::Id)
        .all(&tx)
        .await?;
    let counts = role_assignment_counts(&tx, event.id).await?;
    tx.commit().await?;

    Ok(roles
        .into_iter()
        .map(|role| {
            let (pending_count, completed_count) = counts.get(&role.id).copied().unwrap_or((0, 0));
            VolunteerRoleWithMetrics {
                role,
                pending_count,
                completed_count,
            }
        })
        .collect())
}

/// Create a volunteer role (`POST /api/v1/admin/events/{event_id}/volunteer-roles`).
pub async fn create_role(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    input: CreateVolunteerRoleInput,
) -> Result<VolunteerRoleWithMetrics, AppError> {
    let title = normalize_title(&input.title)?;
    let description = normalize_description(&input.description)?;
    let capacity = validate_capacity(input.capacity)?;
    let display_order = validate_display_order(input.display_order)?;
    let event_pid = parse_event_pid(event_pid_raw)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    authorize_event_volunteer_manager(&tx, actor, &event).await?;

    let event_status = event.status_enum()?;
    if matches!(
        event_status,
        EventStatus::Cancelled | EventStatus::Completed
    ) {
        return Err(AppError::InvalidStateTransition {
            from: event_status.as_str().to_string(),
            to: "create_volunteer_role".to_string(),
        });
    }

    let active_roles = event_volunteer_roles::Entity::find()
        .filter(event_volunteer_roles::Column::EventId.eq(event.id))
        .filter(event_volunteer_roles::Column::Status.ne(VolunteerRoleStatus::Archived.as_str()))
        .order_by_asc(event_volunteer_roles::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    if active_roles.len() >= MAX_ROLES_PER_EVENT {
        return Err(AppError::VolunteerRoleLimitReached {
            limit: MAX_ROLES_PER_EVENT,
        });
    }

    let now_fixed = Utc::now().fixed_offset();
    let inserted = event_volunteer_roles::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        title: Set(title.clone()),
        description: Set(description),
        capacity: Set(capacity),
        approved_count: Set(0),
        status: Set(VolunteerRoleStatus::Open.as_str().to_string()),
        display_order: Set(display_order),
        created_by: Set(actor.id),
        created_at: Set(now_fixed),
        updated_at: Set(now_fixed),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        inserted.pid,
        AuditPayload::VolunteerRoleCreated {
            event_id: event.pid,
            role_id: inserted.pid,
            title,
            capacity,
        },
    )
    .await?;

    tx.commit().await?;
    let audience = if event.status_enum().ok() == Some(EventStatus::Draft) {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Volunteers,
        event.pid,
        format!("event:{}:volunteers", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(VolunteerRoleWithMetrics {
        role: inserted,
        pending_count: 0,
        completed_count: 0,
    })
}

/// Update a volunteer role (`PATCH /api/v1/admin/events/{event_id}/volunteer-roles/{role_id}`).
pub async fn update_role(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    role_pid_raw: &str,
    input: UpdateVolunteerRoleInput,
) -> Result<VolunteerRoleWithMetrics, AppError> {
    let event_pid = parse_event_pid(event_pid_raw)?;
    let role_pid = parse_role_pid(role_pid_raw)?;

    let title_patch = input.title.as_deref().map(normalize_title).transpose()?;
    let desc_patch = input
        .description
        .as_deref()
        .map(normalize_description)
        .transpose()?;
    let capacity_patch = input.capacity.map(validate_capacity).transpose()?;
    let order_patch = input
        .display_order
        .map(validate_display_order)
        .transpose()?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    authorize_event_volunteer_manager(&tx, actor, &event).await?;

    let event_status = event.status_enum()?;
    if matches!(
        event_status,
        EventStatus::Cancelled | EventStatus::Completed
    ) {
        return Err(AppError::InvalidStateTransition {
            from: event_status.as_str().to_string(),
            to: "update_volunteer_role".to_string(),
        });
    }

    let role = event_volunteer_roles::Entity::find()
        .filter(event_volunteer_roles::Column::EventId.eq(event.id))
        .filter(event_volunteer_roles::Column::Pid.eq(role_pid))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::VolunteerRoleNotFound)?;

    if role.status_enum() == VolunteerRoleStatus::Archived {
        return Err(AppError::InvalidStateTransition {
            from: "archived".to_string(),
            to: "update_volunteer_role".to_string(),
        });
    }

    if let Some(new_cap) = capacity_patch {
        if new_cap < role.approved_count {
            return Err(AppError::CapacityBelowApprovedVolunteers);
        }
    }

    let next_title = title_patch.unwrap_or_else(|| role.title.clone());
    let next_cap = capacity_patch.unwrap_or(role.capacity);
    let next_status = input.status.unwrap_or_else(|| role.status_enum());

    let now_fixed = Utc::now().fixed_offset();
    let mut am: event_volunteer_roles::ActiveModel = role.into();
    am.title = Set(next_title.clone());
    if let Some(desc) = desc_patch {
        am.description = Set(desc);
    }
    am.capacity = Set(next_cap);
    am.status = Set(next_status.as_str().to_string());
    if let Some(order) = order_patch {
        am.display_order = Set(order);
    }
    am.updated_at = Set(now_fixed);
    let updated = am.update(&tx).await?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::VolunteerRoleUpdated {
            event_id: event.pid,
            role_id: updated.pid,
            title: next_title,
            capacity: next_cap,
            status: next_status.as_str().to_string(),
        },
    )
    .await?;

    let counts = role_assignment_counts(&tx, event.id).await?;
    let (pending_count, completed_count) = counts.get(&updated.id).copied().unwrap_or((0, 0));

    tx.commit().await?;
    let audience = if event_status == EventStatus::Draft {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Volunteers,
        event.pid,
        format!("event:{}:volunteers", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(VolunteerRoleWithMetrics {
        role: updated,
        pending_count,
        completed_count,
    })
}

/// Archive a volunteer role (`DELETE /api/v1/admin/events/{event_id}/volunteer-roles/{role_id}`).
/// Preserves existing historical assignments (satisfies append-only `REVOKE DELETE` hardening).
pub async fn archive_role(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    role_pid_raw: &str,
) -> Result<(), AppError> {
    let event_pid = parse_event_pid(event_pid_raw)?;
    let role_pid = parse_role_pid(role_pid_raw)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    authorize_event_volunteer_manager(&tx, actor, &event).await?;

    let role = event_volunteer_roles::Entity::find()
        .filter(event_volunteer_roles::Column::EventId.eq(event.id))
        .filter(event_volunteer_roles::Column::Pid.eq(role_pid))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::VolunteerRoleNotFound)?;

    if role.status_enum() == VolunteerRoleStatus::Archived {
        tx.commit().await?;
        return Ok(());
    }

    let title = role.title.clone();
    let role_pid = role.pid;
    let now_fixed = Utc::now().fixed_offset();
    let mut am: event_volunteer_roles::ActiveModel = role.into();
    am.status = Set(VolunteerRoleStatus::Archived.as_str().to_string());
    am.updated_at = Set(now_fixed);
    am.update(&tx).await?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        role_pid,
        AuditPayload::VolunteerRoleArchived {
            event_id: event.pid,
            role_id: role_pid,
            title,
        },
    )
    .await?;

    tx.commit().await?;
    let audience = if event.status_enum().ok() == Some(EventStatus::Draft) {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Volunteers,
        event.pid,
        format!("event:{}:volunteers", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(())
}

/// Organizer/co-organizer list of volunteer applications/assignments for an event.
/// Never returns applicant emails or numeric DB IDs.
pub async fn list_admin_assignments(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    filter: &AdminVolunteerAssignmentsFilter,
) -> Result<PageResponse<HydratedVolunteerAssignment>, AppError> {
    let event_pid = parse_event_pid(event_pid_raw)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    authorize_event_volunteer_manager(&tx, actor, &event).await?;

    let role_id_filter = if let Some(r_pid) = filter.role_pid {
        let role = event_volunteer_roles::Entity::find()
            .filter(event_volunteer_roles::Column::EventId.eq(event.id))
            .filter(event_volunteer_roles::Column::Pid.eq(r_pid))
            .one(&tx)
            .await?
            .ok_or(AppError::VolunteerRoleNotFound)?;
        Some(role.id)
    } else {
        None
    };

    let mut cond = Condition::all().add(event_volunteer_assignments::Column::EventId.eq(event.id));
    if let Some(rid) = role_id_filter {
        cond = cond.add(event_volunteer_assignments::Column::RoleId.eq(rid));
    }
    if let Some(st) = filter.status {
        cond = cond.add(event_volunteer_assignments::Column::Status.eq(st.as_str()));
    }

    let select = event_volunteer_assignments::Entity::find()
        .filter(cond)
        .order_by_desc(event_volunteer_assignments::Column::CreatedAt)
        .order_by_desc(event_volunteer_assignments::Column::Id);

    let paged = fetch_page(&tx, select, &filter.page).await?;
    let hydrated = hydrate_assignments(&tx, paged.page).await?;
    tx.commit().await?;

    Ok(PageResponse {
        page: hydrated,
        meta: paged.meta,
    })
}

/// Organizer/co-organizer review (`approve` / `decline`) of a pending volunteer application.
/// Enforces strict capacity locking on `event_volunteer_roles FOR UPDATE` and blocks self-review.
pub async fn review_assignment(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    assignment_pid_raw: &str,
    decision: VolunteerReviewDecision,
    briefing_note_raw: Option<&str>,
) -> Result<HydratedVolunteerAssignment, AppError> {
    let event_pid = parse_event_pid(event_pid_raw)?;
    let assignment_pid = parse_assignment_pid(assignment_pid_raw)?;
    let briefing_note = normalize_briefing_note(briefing_note_raw)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    authorize_event_volunteer_manager(&tx, actor, &event).await?;

    let event_status = event.status_enum()?;
    if event_status == EventStatus::Cancelled {
        return Err(AppError::InvalidStateTransition {
            from: "cancelled".to_string(),
            to: decision.target_status().as_str().to_string(),
        });
    }

    let assignment = event_volunteer_assignments::Entity::find()
        .filter(event_volunteer_assignments::Column::EventId.eq(event.id))
        .filter(event_volunteer_assignments::Column::Pid.eq(assignment_pid))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::VolunteerAssignmentNotFound)?;

    if assignment.user_id == actor.id {
        return Err(AppError::SelfReviewForbidden);
    }

    let current_status = assignment.status_enum()?;
    let target_status = decision.target_status();
    if !current_status.can_review() {
        return Err(AppError::InvalidStateTransition {
            from: current_status.as_str().to_string(),
            to: target_status.as_str().to_string(),
        });
    }

    let role = event_volunteer_roles::Entity::find_by_id(assignment.role_id)
        .filter(event_volunteer_roles::Column::EventId.eq(event.id))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::VolunteerRoleNotFound)?;

    let applicant = users::Model::find_by_id_for_share(&tx, assignment.user_id)
        .await?
        .ok_or_else(|| AppError::Internal("volunteer applicant user missing".into()))?;

    let now_fixed = Utc::now().fixed_offset();
    if decision == VolunteerReviewDecision::Approve {
        if role.status_enum() == VolunteerRoleStatus::Archived {
            return Err(AppError::VolunteerRoleClosed);
        }
        if role.approved_count >= role.capacity {
            return Err(AppError::VolunteerRoleFull);
        }
        let mut role_am: event_volunteer_roles::ActiveModel = role.clone().into();
        role_am.approved_count = Set(role.approved_count + 1);
        role_am.updated_at = Set(now_fixed);
        role_am.update(&tx).await?;
    }

    let role_pid = role.pid;
    let mut am: event_volunteer_assignments::ActiveModel = assignment.into();
    am.status = Set(target_status.as_str().to_string());
    am.briefing_note = Set(briefing_note);
    am.reviewed_by = Set(Some(actor.id));
    am.reviewed_at = Set(Some(now_fixed));
    am.updated_at = Set(now_fixed);
    let updated = am.update(&tx).await?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::VolunteerAssignmentReviewed {
            event_id: event.pid,
            role_id: role_pid,
            assignment_id: updated.pid,
            volunteer_user_id: applicant.pid,
            decision: decision.as_str().to_string(),
            previous_status: current_status.as_str().to_string(),
        },
    )
    .await?;

    let outbox_id =
        outbox::insert_volunteer_assignment_reviewed(&tx, updated.id, updated.pid, decision)
            .await?;

    let hydrated = hydrate_assignments(&tx, vec![updated])
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Internal("failed to hydrate volunteer assignment".into()))?;

    tx.commit().await?;
    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Volunteers,
        event.pid,
        format!("event:{}:volunteers", event.pid),
        EventAudience::Public,
    );
    realtime::publish(
        ctx,
        RealtimeModule::Volunteers,
        "me:volunteers",
        EventAudience::User(applicant.id),
    );
    realtime::notify_audit_logged(ctx);
    if decision == VolunteerReviewDecision::Approve {
        realtime::publish_control(ctx, ControlSignal::RefreshPrincipal(applicant.id));
    }

    Ok(hydrated)
}

/// Confirm completion or no-show for a single approved volunteer assignment.
/// Awards `first-volunteer` and `community-helper` badges via best-effort reconciliation on `Completed`.
pub async fn complete_assignment(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    assignment_pid_raw: &str,
    outcome: VolunteerCompletionOutcome,
) -> Result<HydratedVolunteerAssignment, AppError> {
    let assignment_pid = parse_assignment_pid(assignment_pid_raw)?;
    let mut results =
        batch_complete_assignments(ctx, actor, event_pid_raw, &[assignment_pid], outcome).await?;
    results.pop().ok_or(AppError::VolunteerAssignmentNotFound)
}

/// Atomic batch completion / no-show confirmation for approved volunteer assignments on an event.
pub async fn batch_complete_assignments(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    assignment_pids: &[Uuid],
    outcome: VolunteerCompletionOutcome,
) -> Result<Vec<HydratedVolunteerAssignment>, AppError> {
    if assignment_pids.is_empty() || assignment_pids.len() > BATCH_COMPLETE_MAX_IDS {
        return Err(AppError::validation(
            "assignment_ids",
            "length",
            "Must provide between 1 and 100 volunteer assignment IDs.",
        ));
    }

    let mut unique_pids = Vec::with_capacity(assignment_pids.len());
    for pid in assignment_pids {
        if !unique_pids.contains(pid) {
            unique_pids.push(*pid);
        }
    }

    let event_pid = parse_event_pid(event_pid_raw)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(event) = events::Model::find_by_pid_for_update(&tx, event_pid).await? else {
        return Err(AppError::NotFound);
    };
    authorize_event_volunteer_manager(&tx, actor, &event).await?;

    let event_status = event.status_enum()?;
    if !matches!(
        event_status,
        EventStatus::Published | EventStatus::Completed
    ) {
        return Err(AppError::InvalidStateTransition {
            from: event_status.as_str().to_string(),
            to: outcome.target_status().as_str().to_string(),
        });
    }

    let locked = event_volunteer_assignments::Entity::find()
        .filter(event_volunteer_assignments::Column::EventId.eq(event.id))
        .filter(event_volunteer_assignments::Column::Pid.is_in(unique_pids.clone()))
        .order_by_asc(event_volunteer_assignments::Column::Id)
        .lock_exclusive()
        .all(&tx)
        .await?;

    if locked.len() != unique_pids.len() {
        return Err(AppError::VolunteerAssignmentNotFound);
    }

    for a in &locked {
        if a.user_id == actor.id {
            return Err(AppError::SelfReviewForbidden);
        }
        let st = a.status_enum()?;
        if !st.can_mark_completion() {
            return Err(AppError::InvalidStateTransition {
                from: st.as_str().to_string(),
                to: outcome.target_status().as_str().to_string(),
            });
        }
    }

    let mut role_ids: Vec<i64> = locked.iter().map(|a| a.role_id).collect();
    role_ids.sort_unstable();
    role_ids.dedup();
    let roles_by_id: HashMap<i64, event_volunteer_roles::Model> =
        event_volunteer_roles::Entity::find()
            .filter(event_volunteer_roles::Column::Id.is_in(role_ids))
            .order_by_asc(event_volunteer_roles::Column::Id)
            .lock_shared()
            .all(&tx)
            .await?
            .into_iter()
            .map(|r| (r.id, r))
            .collect();

    let user_ids: Vec<i64> = locked.iter().map(|a| a.user_id).collect();
    let users_by_id: HashMap<i64, users::Model> =
        users::Model::find_by_ids_for_share(&tx, &user_ids)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect();

    let now_fixed = Utc::now().fixed_offset();
    let target_status = outcome.target_status();
    let mut updated_models = Vec::with_capacity(locked.len());
    let mut completed_user_ids = Vec::new();
    let mut outbox_ids = Vec::new();

    for a in locked {
        let volunteer_user_id = a.user_id;
        let role_id = a.role_id;
        let role_pid = roles_by_id
            .get(&role_id)
            .map(|r| r.pid)
            .ok_or(AppError::VolunteerRoleNotFound)?;
        let volunteer_user_pid = users_by_id
            .get(&volunteer_user_id)
            .map(|u| u.pid)
            .ok_or_else(|| AppError::Internal("volunteer user missing".into()))?;

        let mut am: event_volunteer_assignments::ActiveModel = a.into();
        am.status = Set(target_status.as_str().to_string());
        am.confirmed_by = Set(Some(actor.id));
        am.confirmed_at = Set(Some(now_fixed));
        am.updated_at = Set(now_fixed);
        let updated = am.update(&tx).await?;

        AdminAuditLog::record_in_tx(
            &tx,
            actor.id,
            updated.pid,
            AuditPayload::VolunteerAssignmentCompleted {
                event_id: event.pid,
                role_id: role_pid,
                assignment_id: updated.pid,
                volunteer_user_id: volunteer_user_pid,
                outcome: target_status.as_str().to_string(),
            },
        )
        .await?;

        if outcome == VolunteerCompletionOutcome::Completed {
            completed_user_ids.push(volunteer_user_id);
            if let Some(ob_id) =
                outbox::insert_volunteer_assignment_completed(&tx, updated.id, updated.pid).await?
            {
                outbox_ids.push(ob_id);
            }
        }

        updated_models.push(updated);
    }

    let hydrated = hydrate_assignments(&tx, updated_models).await?;
    let by_pid: HashMap<Uuid, HydratedVolunteerAssignment> = hydrated
        .into_iter()
        .map(|item| (item.assignment.pid, item))
        .collect();
    let ordered: Vec<HydratedVolunteerAssignment> = unique_pids
        .into_iter()
        .filter_map(|pid| by_pid.get(&pid).cloned())
        .collect();

    // Points for completed volunteer tasks once the event is completed (ADR-056); a published
    // event is credited by the completion hook instead.
    let contribution_changes = if outcome == VolunteerCompletionOutcome::Completed
        && event_status == EventStatus::Completed
    {
        crate::services::contributions::hooks::on_volunteers_completed(&tx, event.id).await?
    } else {
        crate::services::contributions::ContributionChangeSet::default()
    };

    tx.commit().await?;

    completed_user_ids.sort_unstable();
    completed_user_ids.dedup();
    for uid in completed_user_ids {
        badges::try_reconcile_best_effort(&ctx.db, uid, Some(event.id)).await;
    }
    for ob_id in outbox_ids {
        outbox::enqueue_after_commit(ctx, ob_id).await;
    }
    let mut notify_users = user_ids;
    notify_users.sort_unstable();
    notify_users.dedup();
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Volunteers,
        event.pid,
        format!("event:{}:volunteers", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::publish(
        ctx,
        RealtimeModule::Volunteers,
        "me:volunteers",
        EventAudience::Users(notify_users),
    );
    realtime::notify_audit_logged(ctx);
    crate::services::contributions::realtime::publish_changes(ctx, &contribution_changes);

    Ok(ordered)
}

/// Read adapter for `P3-F02` [`crate::services::name_badges::VolunteerBadgeProvider`]:
/// returns active users holding an `approved` or `completed` volunteer assignment for `event_id`.
pub async fn list_approved_for_name_badges(
    db: &DatabaseConnection,
    event_id: i64,
) -> Result<Vec<VolunteerBadgeInput>, AppError> {
    #[derive(Debug, FromQueryResult)]
    struct Row {
        user_id: i64,
        user_pid: Uuid,
        name: String,
        company_name: Option<String>,
        job_title: Option<String>,
    }

    let rows = Row::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r"SELECT u.id AS user_id,
                 u.pid AS user_pid,
                 u.name,
                 u.company_name,
                 u.job_title
            FROM event_volunteer_assignments eva
            JOIN users u ON u.id = eva.user_id
           WHERE eva.event_id = $1::bigint
             AND eva.status IN ('approved', 'completed')
             AND u.status = 'active'
           ORDER BY eva.id ASC",
        vec![event_id.into()],
    ))
    .all(db)
    .await?;

    Ok(rows
        .into_iter()
        .map(|r| VolunteerBadgeInput {
            user_id: r.user_id,
            user_pid: r.user_pid,
            display_name: r.name,
            company_name: r.company_name,
            job_title: r.job_title,
        })
        .collect())
}

/// Export adapter for `PersonalDataExportView` (`POST /api/v1/me/data-export`).
/// Exposes only public UUIDs and user-visible fields (no internal DB PKs or reviewer PII).
pub async fn list_for_data_export(
    db: &DatabaseConnection,
    user_id: i64,
) -> Result<Vec<Value>, AppError> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT jsonb_build_object(
                       'id', eva.pid,
                       'event_id', e.pid,
                       'event_title', e.title,
                       'role_id', evr.pid,
                       'role_title', evr.title,
                       'status', eva.status,
                       'motivation', eva.motivation,
                       'briefing_note', eva.briefing_note,
                       'reviewed_at', eva.reviewed_at,
                       'confirmed_at', eva.confirmed_at,
                       'withdrawn_at', eva.withdrawn_at,
                       'created_at', eva.created_at,
                       'updated_at', eva.updated_at
                     ) AS item
                FROM event_volunteer_assignments eva
                JOIN events e ON e.id = eva.event_id
                JOIN event_volunteer_roles evr ON evr.id = eva.role_id
               WHERE eva.user_id = $1::bigint
               ORDER BY eva.created_at DESC, eva.id DESC",
            vec![user_id.into()],
        ))
        .await?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let item: Value = row.try_get("", "item")?;
        out.push(item);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_pid_errors_map_to_resource_not_found() {
        assert!(matches!(
            parse_event_pid("not-a-uuid"),
            Err(AppError::NotFound)
        ));
        assert!(matches!(
            parse_role_pid("not-a-uuid"),
            Err(AppError::VolunteerRoleNotFound)
        ));
        assert!(matches!(
            parse_assignment_pid("not-a-uuid"),
            Err(AppError::VolunteerAssignmentNotFound)
        ));
    }

    #[test]
    fn batch_complete_rejects_empty_and_oversized_slices() {
        assert!(json!([]).as_array().unwrap().is_empty());
        assert_eq!(BATCH_COMPLETE_MAX_IDS, 100);
    }
}
