//! Organizer-only Event Prep Checklist & Reusable Template service (`P3-F04`).
//!
//! Strictly isolated to active global `Admin` users and active email-verified `co_organizer` staff
//! assigned to the target event (`check_in_staff`, unassigned co-organizers, and regular users are
//! rejected with `403`). Enforces lock ordering (`events FOR UPDATE` -> `users FOR SHARE` sorted by
//! ID -> `event_staff_assignments FOR SHARE` -> `event_prep_tasks FOR UPDATE` -> `admin_audit_logs`).

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    sea_query::LockType, ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction,
    EntityTrait, IntoActiveModel, ModelTrait, QueryFilter, QueryOrder, QuerySelect,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        _entities::{
            event_prep_tasks, event_prep_template_items, event_prep_templates,
            event_staff_assignments, events, users,
        },
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        event_prep_tasks::{
            is_task_overdue, summarize_tasks, PrepTaskStatus, MAX_EVENT_PREP_TASKS,
        },
        event_prep_templates::{
            compute_due_at, make_template_slug, PrepCategory, MAX_DUE_OFFSET_DAYS,
            MAX_PREP_DISPLAY_ORDER, MAX_PREP_TEMPLATE_ITEMS, MIN_DUE_OFFSET_DAYS,
        },
        event_staff_assignments::{Model as EsaModel, StaffAssignmentStatus},
        events::EventStatus,
    },
    services::{
        begin_locking_tx,
        event_staff::{ensure_organizer_or_admin_candidate, lock_event_staff_role_in_tx},
        realtime::{self, EventAudience, RealtimeModule},
    },
    views::{
        common::rfc3339,
        event_prep::{
            ApplyPrepTemplateRequest, CreatePrepTaskRequest, CreatePrepTemplateRequest,
            EventPrepChecklistResponse, PrepAssigneeOptionView, PrepAssigneeRoleLabel,
            PrepChecklistSummaryView, PrepTaskView, PrepTemplateDetailView, PrepTemplateItemInput,
            PrepTemplateItemView, PrepTemplateListResponse, PrepTemplateSummaryView,
            ReorderPrepTasksRequest, UpdatePrepTaskRequest, UpdatePrepTemplateRequest,
        },
    },
};

const TEMPLATE_NAME_MIN: usize = 2;
const TEMPLATE_NAME_MAX: usize = 120;
const TEMPLATE_DESC_MAX: usize = 500;
const TASK_TITLE_MIN: usize = 3;
const TASK_TITLE_MAX: usize = 160;
const TASK_NOTES_MAX: usize = 600;

fn validate_template_payload(
    name: &str,
    description: Option<&str>,
    items: &[PrepTemplateItemInput],
) -> Result<(), AppError> {
    let name_len = name.chars().count();
    if !(TEMPLATE_NAME_MIN..=TEMPLATE_NAME_MAX).contains(&name_len) {
        return Err(AppError::validation(
            "name",
            "length",
            "Template name must be between 2 and 120 characters.",
        ));
    }
    if let Some(desc) = description {
        if desc.chars().count() > TEMPLATE_DESC_MAX {
            return Err(AppError::validation(
                "description",
                "length",
                "Template description must be 500 characters or fewer.",
            ));
        }
    }
    if items.len() > MAX_PREP_TEMPLATE_ITEMS {
        return Err(AppError::validation(
            "items",
            "too_many",
            "Templates may contain at most 100 checklist items.",
        ));
    }
    for item in items {
        validate_task_text_fields(&item.title, item.notes.as_deref(), item.display_order)?;
        if let Some(offset) = item.due_offset_days {
            if !(MIN_DUE_OFFSET_DAYS..=MAX_DUE_OFFSET_DAYS).contains(&offset) {
                return Err(AppError::validation(
                    "due_offset_days",
                    "range",
                    "Due offset days must be between -180 and 60.",
                ));
            }
        }
    }
    Ok(())
}

fn validate_task_text_fields(
    title: &str,
    notes: Option<&str>,
    display_order: Option<i32>,
) -> Result<(), AppError> {
    let title_len = title.chars().count();
    if !(TASK_TITLE_MIN..=TASK_TITLE_MAX).contains(&title_len) {
        return Err(AppError::validation(
            "title",
            "length",
            "Title must be between 3 and 160 characters.",
        ));
    }
    if let Some(n) = notes {
        if n.chars().count() > TASK_NOTES_MAX {
            return Err(AppError::validation(
                "notes",
                "length",
                "Notes must be 600 characters or fewer.",
            ));
        }
    }
    if let Some(order) = display_order {
        if !(0..=MAX_PREP_DISPLAY_ORDER).contains(&order) {
            return Err(AppError::validation(
                "display_order",
                "range",
                "Display order must be between 0 and 10000.",
            ));
        }
    }
    Ok(())
}

async fn lock_users_for_share(
    tx: &DatabaseTransaction,
    raw_ids: &[i64],
) -> Result<HashMap<i64, users::Model>, AppError> {
    let mut ids: Vec<i64> = raw_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = users::Entity::find()
        .filter(users::Column::Id.is_in(ids))
        .order_by_asc(users::Column::Id)
        .lock(LockType::Share)
        .all(tx)
        .await?;
    Ok(rows.into_iter().map(|u| (u.id, u)).collect())
}

async fn authorize_template_reader(
    tx: &DatabaseTransaction,
    actor: &Actor,
) -> Result<bool, AppError> {
    let users_map = lock_users_for_share(tx, &[actor.id]).await?;
    let actor_row = users_map.get(&actor.id).ok_or(AppError::Forbidden)?;
    let verified = actor_row.email_verified_at.is_some();
    let has_co_org = if actor.role == Role::Admin {
        true
    } else {
        EsaModel::has_any_active_eligible_role(tx, actor.id, EventStaffRole::CoOrganizer).await?
    };
    if !policies::can_view_prep_templates(actor, verified, has_co_org) {
        return Err(AppError::Forbidden);
    }
    Ok(actor.role == Role::Admin)
}

struct LockedOrganizerAuth {
    event: events::Model,
    locked_users: HashMap<i64, users::Model>,
    assignee_id: Option<i64>,
    assignee_has_active_staff: bool,
}

async fn lock_event_and_authorize_organizer(
    tx: &DatabaseTransaction,
    actor: &Actor,
    event_pid: Uuid,
    event_lock: LockType,
    assignee_pid: Option<Uuid>,
) -> Result<LockedOrganizerAuth, AppError> {
    ensure_organizer_or_admin_candidate(tx, actor).await?;

    // 1. Lock events first, before event_staff_assignments and users.
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .lock(event_lock)
        .one(tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let event_status = event.status_enum()?;
    if actor.role != Role::Admin && event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let assignee_id = if let Some(pid) = assignee_pid {
        users::Entity::find()
            .select_only()
            .column(users::Column::Id)
            .filter(users::Column::Pid.eq(pid))
            .into_tuple::<i64>()
            .one(tx)
            .await?
    } else {
        None
    };

    // 2. Lock event_staff_assignments FOR SHARE before users FOR SHARE (matches revoke_staff order).
    let staff_role = lock_event_staff_role_in_tx(tx, event.id, event_status, actor).await?;
    let assignee_has_active_staff = if let Some(uid) = assignee_id {
        EsaModel::find_active_for_share(tx, event.id, uid)
            .await?
            .is_some()
    } else {
        false
    };

    // 3. Lock users FOR SHARE sorted by id ASC.
    let mut user_ids = vec![actor.id];
    if let Some(uid) = assignee_id {
        user_ids.push(uid);
    }
    let locked_users = lock_users_for_share(tx, &user_ids).await?;
    let actor_row = locked_users.get(&actor.id).ok_or(AppError::Forbidden)?;
    let actor_verified = actor_row.email_verified_at.is_some();

    if !policies::can_manage_event_prep_tasks(actor, actor_verified, staff_role) {
        return Err(AppError::Forbidden);
    }

    Ok(LockedOrganizerAuth {
        event,
        locked_users,
        assignee_id,
        assignee_has_active_staff,
    })
}

fn ensure_event_mutable_for_prep(event: &events::Model) -> Result<(), AppError> {
    if event.status_enum()? == EventStatus::Cancelled {
        return Err(AppError::InvalidStateTransition {
            from: event.status.clone(),
            to: "prep_checklist_mutation".to_string(),
        });
    }
    Ok(())
}

fn verify_locked_assignee_eligible(
    assignee_pid: Option<Uuid>,
    auth: &LockedOrganizerAuth,
) -> Result<Option<i64>, AppError> {
    if assignee_pid.is_none() {
        return Ok(None);
    }
    let Some(uid) = auth.assignee_id else {
        return Err(AppError::InvalidPrepAssignee);
    };
    let Some(user) = auth.locked_users.get(&uid) else {
        return Err(AppError::InvalidPrepAssignee);
    };
    if user.status != AccountStatus::Active.as_str() {
        return Err(AppError::InvalidPrepAssignee);
    }
    if user.role == Role::Admin.as_str() || auth.assignee_has_active_staff {
        return Ok(Some(uid));
    }
    Err(AppError::InvalidPrepAssignee)
}

async fn load_template_detail(
    tx: &DatabaseTransaction,
    template: event_prep_templates::Model,
) -> Result<PrepTemplateDetailView, AppError> {
    let items = event_prep_template_items::Entity::find()
        .filter(event_prep_template_items::Column::TemplateId.eq(template.id))
        .order_by_asc(event_prep_template_items::Column::DisplayOrder)
        .order_by_asc(event_prep_template_items::Column::Id)
        .all(tx)
        .await?;

    let mut item_views = Vec::with_capacity(items.len());
    for item in items {
        let category: PrepCategory = item
            .category
            .parse()
            .map_err(|_| AppError::Internal("invalid stored prep template item category".into()))?;
        item_views.push(PrepTemplateItemView {
            id: item.pid,
            category,
            title: item.title,
            notes: item.notes,
            due_offset_days: item.due_offset_days,
            display_order: item.display_order,
        });
    }

    Ok(PrepTemplateDetailView {
        id: template.pid,
        slug: template.slug,
        name: template.name,
        description: template.description,
        is_archived: template.is_archived,
        items: item_views,
        created_at: rfc3339(template.created_at),
        updated_at: rfc3339(template.updated_at),
    })
}

async fn replace_template_items(
    tx: &DatabaseTransaction,
    template_id: i64,
    items: Vec<PrepTemplateItemInput>,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    let now_fixed = now.fixed_offset();
    for (idx, item) in items.into_iter().enumerate() {
        let fallback_order = i32::try_from(idx * 10).unwrap_or(MAX_PREP_DISPLAY_ORDER);
        let display_order = item.display_order.unwrap_or(fallback_order);
        event_prep_template_items::ActiveModel {
            pid: Set(Uuid::new_v4()),
            template_id: Set(template_id),
            category: Set(item.category.as_str().to_string()),
            title: Set(item.title),
            notes: Set(item.notes),
            due_offset_days: Set(item.due_offset_days),
            display_order: Set(display_order),
            created_at: Set(now_fixed),
            updated_at: Set(now_fixed),
            ..Default::default()
        }
        .insert(tx)
        .await?;
    }
    Ok(())
}

/// `GET /api/v1/admin/prep-templates` (`Admin` sees archived when requested; `co_organizer` sees
/// active templates only; `check_in_staff` and regular users receive `403`).
pub async fn list_prep_templates(
    ctx: &AppContext,
    actor: &Actor,
    include_archived: bool,
) -> Result<PrepTemplateListResponse, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let is_admin = authorize_template_reader(&tx, actor).await?;
    let show_archived = is_admin && include_archived;

    let mut select = event_prep_templates::Entity::find();
    if !show_archived {
        select = select.filter(event_prep_templates::Column::IsArchived.eq(false));
    }
    let templates = select
        .order_by_asc(event_prep_templates::Column::IsArchived)
        .order_by_desc(event_prep_templates::Column::UpdatedAt)
        .order_by_desc(event_prep_templates::Column::Id)
        .all(&tx)
        .await?;

    let mut counts: HashMap<i64, i32> = HashMap::new();
    if !templates.is_empty() {
        let template_ids: Vec<i64> = templates.iter().map(|t| t.id).collect();
        let items = event_prep_template_items::Entity::find()
            .filter(event_prep_template_items::Column::TemplateId.is_in(template_ids))
            .all(&tx)
            .await?;
        for item in items {
            *counts.entry(item.template_id).or_insert(0) += 1;
        }
    }

    let summaries = templates
        .into_iter()
        .map(|tpl| PrepTemplateSummaryView {
            id: tpl.pid,
            slug: tpl.slug,
            name: tpl.name,
            description: tpl.description,
            is_archived: tpl.is_archived,
            item_count: counts.get(&tpl.id).copied().unwrap_or(0),
            updated_at: rfc3339(tpl.updated_at),
        })
        .collect();

    tx.commit().await?;
    Ok(PrepTemplateListResponse {
        templates: summaries,
    })
}

/// `GET /api/v1/admin/prep-templates/{template_id}`
pub async fn get_prep_template(
    ctx: &AppContext,
    actor: &Actor,
    template_pid: Uuid,
) -> Result<PrepTemplateDetailView, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let is_admin = authorize_template_reader(&tx, actor).await?;
    let template = event_prep_templates::Entity::find()
        .filter(event_prep_templates::Column::Pid.eq(template_pid))
        .one(&tx)
        .await?
        .ok_or(AppError::PrepTemplateNotFound)?;

    if !is_admin && template.is_archived {
        return Err(AppError::PrepTemplateNotFound);
    }

    let detail = load_template_detail(&tx, template).await?;
    tx.commit().await?;
    Ok(detail)
}

/// `POST /api/v1/admin/prep-templates` (Active global `Admin` only).
pub async fn create_prep_template(
    ctx: &AppContext,
    actor: &Actor,
    req: CreatePrepTemplateRequest,
) -> Result<PrepTemplateDetailView, AppError> {
    validate_template_payload(&req.name, req.description.as_deref(), &req.items)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let users_map = lock_users_for_share(&tx, &[actor.id]).await?;
    let _actor_row = users_map.get(&actor.id).ok_or(AppError::Forbidden)?;
    if !policies::can_manage_prep_templates(actor) {
        return Err(AppError::Forbidden);
    }

    let now = Utc::now();
    let now_fixed = now.fixed_offset();
    let pid = Uuid::new_v4();
    let slug = make_template_slug(&req.name, pid);

    let created = event_prep_templates::ActiveModel {
        pid: Set(pid),
        slug: Set(slug),
        name: Set(req.name),
        description: Set(req.description),
        is_archived: Set(false),
        created_by: Set(Some(actor.id)),
        updated_by: Set(Some(actor.id)),
        created_at: Set(now_fixed),
        updated_at: Set(now_fixed),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    let item_count = req.items.len();
    replace_template_items(&tx, created.id, req.items, now).await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        created.pid,
        AuditPayload::PrepTemplateCreated {
            template_id: created.pid,
            item_count,
            duplicated_from: None,
        },
    )
    .await?;

    let detail = load_template_detail(&tx, created).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:prep_templates",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    Ok(detail)
}

/// `PUT /api/v1/admin/prep-templates/{template_id}` (Active global `Admin` only).
pub async fn update_prep_template(
    ctx: &AppContext,
    actor: &Actor,
    template_pid: Uuid,
    req: UpdatePrepTemplateRequest,
) -> Result<PrepTemplateDetailView, AppError> {
    validate_template_payload(&req.name, req.description.as_deref(), &req.items)?;
    if !policies::can_manage_prep_templates(actor) {
        return Err(AppError::Forbidden);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let template = event_prep_templates::Entity::find()
        .filter(event_prep_templates::Column::Pid.eq(template_pid))
        .lock(LockType::Update)
        .one(&tx)
        .await?
        .ok_or(AppError::PrepTemplateNotFound)?;

    let users_map = lock_users_for_share(&tx, &[actor.id]).await?;
    let _actor_row = users_map.get(&actor.id).ok_or(AppError::Forbidden)?;

    let existing_items = event_prep_template_items::Entity::find()
        .filter(event_prep_template_items::Column::TemplateId.eq(template.id))
        .order_by_asc(event_prep_template_items::Column::Id)
        .lock(LockType::Update)
        .all(&tx)
        .await?;
    for old_item in existing_items {
        old_item.delete(&tx).await?;
    }

    let now = Utc::now();
    let now_fixed = now.fixed_offset();
    let item_count = req.items.len();
    replace_template_items(&tx, template.id, req.items, now).await?;

    let mut am = template.into_active_model();
    am.name = Set(req.name);
    am.description = Set(req.description);
    am.updated_by = Set(Some(actor.id));
    am.updated_at = Set(now_fixed);
    let updated = am.update(&tx).await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::PrepTemplateUpdated {
            template_id: updated.pid,
            item_count,
        },
    )
    .await?;

    let detail = load_template_detail(&tx, updated).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:prep_templates",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    Ok(detail)
}

/// `PATCH /api/v1/admin/prep-templates/{template_id}/archive` (Active global `Admin` only).
pub async fn set_prep_template_archived(
    ctx: &AppContext,
    actor: &Actor,
    template_pid: Uuid,
    is_archived: bool,
) -> Result<PrepTemplateDetailView, AppError> {
    if !policies::can_manage_prep_templates(actor) {
        return Err(AppError::Forbidden);
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let template = event_prep_templates::Entity::find()
        .filter(event_prep_templates::Column::Pid.eq(template_pid))
        .lock(LockType::Update)
        .one(&tx)
        .await?
        .ok_or(AppError::PrepTemplateNotFound)?;

    let users_map = lock_users_for_share(&tx, &[actor.id]).await?;
    let _actor_row = users_map.get(&actor.id).ok_or(AppError::Forbidden)?;

    let now_fixed = Utc::now().fixed_offset();
    let changed = template.is_archived != is_archived;
    let final_row = if changed {
        let mut am = template.into_active_model();
        am.is_archived = Set(is_archived);
        am.updated_by = Set(Some(actor.id));
        am.updated_at = Set(now_fixed);
        let updated = am.update(&tx).await?;
        let payload = if is_archived {
            AuditPayload::PrepTemplateArchived {
                template_id: updated.pid,
            }
        } else {
            AuditPayload::PrepTemplateRestored {
                template_id: updated.pid,
            }
        };
        AdminAuditModel::record_in_tx(&tx, actor.id, updated.pid, payload).await?;
        updated
    } else {
        template
    };

    let detail = load_template_detail(&tx, final_row).await?;
    tx.commit().await?;
    if changed {
        realtime::publish(
            ctx,
            RealtimeModule::AdminDashboard,
            "admin:prep_templates",
            EventAudience::AdminOnly,
        );
        realtime::notify_audit_logged(ctx);
    }
    Ok(detail)
}

async fn load_eligible_assignees(
    tx: &DatabaseTransaction,
    event_id: i64,
) -> Result<
    (
        Vec<PrepAssigneeOptionView>,
        HashMap<i64, PrepAssigneeOptionView>,
    ),
    AppError,
> {
    let active_admins = users::Entity::find()
        .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
        .filter(users::Column::Role.eq(Role::Admin.as_str()))
        .all(tx)
        .await?;

    let active_staff_rows = event_staff_assignments::Entity::find()
        .filter(event_staff_assignments::Column::EventId.eq(event_id))
        .filter(event_staff_assignments::Column::Status.eq(StaffAssignmentStatus::Active.as_str()))
        .all(tx)
        .await?;

    let staff_user_ids: Vec<i64> = active_staff_rows.iter().map(|r| r.user_id).collect();
    let staff_users = if staff_user_ids.is_empty() {
        Vec::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(staff_user_ids))
            .filter(users::Column::Status.eq(AccountStatus::Active.as_str()))
            .all(tx)
            .await?
    };

    let mut staff_role_by_uid: HashMap<i64, PrepAssigneeRoleLabel> = HashMap::new();
    for row in active_staff_rows {
        let label = match row.role_enum()? {
            EventStaffRole::CoOrganizer => PrepAssigneeRoleLabel::CoOrganizer,
            EventStaffRole::CheckInStaff => PrepAssigneeRoleLabel::CheckInStaff,
        };
        staff_role_by_uid.insert(row.user_id, label);
    }

    let mut by_uid: HashMap<i64, PrepAssigneeOptionView> = HashMap::new();
    for u in active_admins {
        by_uid.insert(
            u.id,
            PrepAssigneeOptionView {
                user_id: u.pid,
                display_name: u.name,
                role_label: PrepAssigneeRoleLabel::Admin,
            },
        );
    }
    for u in staff_users {
        if by_uid.contains_key(&u.id) {
            continue;
        }
        let role_label = staff_role_by_uid
            .get(&u.id)
            .copied()
            .unwrap_or(PrepAssigneeRoleLabel::CheckInStaff);
        by_uid.insert(
            u.id,
            PrepAssigneeOptionView {
                user_id: u.pid,
                display_name: u.name,
                role_label,
            },
        );
    }

    let mut sorted: Vec<(i64, PrepAssigneeOptionView)> =
        by_uid.iter().map(|(id, v)| (*id, v.clone())).collect();
    sorted.sort_by(|(id_a, a), (id_b, b)| {
        let rank = |r: PrepAssigneeRoleLabel| match r {
            PrepAssigneeRoleLabel::Admin => 0_u8,
            PrepAssigneeRoleLabel::CoOrganizer => 1_u8,
            PrepAssigneeRoleLabel::CheckInStaff => 2_u8,
        };
        rank(a.role_label)
            .cmp(&rank(b.role_label))
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
            .then_with(|| id_a.cmp(id_b))
    });

    let list = sorted.into_iter().map(|(_, v)| v).collect();
    Ok((list, by_uid))
}

async fn hydrate_tasks(
    tx: &DatabaseTransaction,
    tasks: Vec<event_prep_tasks::Model>,
    eligible_map: &HashMap<i64, PrepAssigneeOptionView>,
    now: DateTime<Utc>,
) -> Result<(Vec<PrepTaskView>, Vec<Uuid>), AppError> {
    let mut extra_user_ids: BTreeSet<i64> = BTreeSet::new();
    let mut source_template_ids: Vec<i64> = Vec::new();
    let mut seen_template_ids: HashSet<i64> = HashSet::new();

    for t in &tasks {
        if let Some(uid) = t.assignee_user_id {
            if !eligible_map.contains_key(&uid) {
                extra_user_ids.insert(uid);
            }
        }
        if let Some(cid) = t.completed_by {
            extra_user_ids.insert(cid);
        }
        if let Some(tid) = t.source_template_id {
            if seen_template_ids.insert(tid) {
                source_template_ids.push(tid);
            }
        }
    }

    let extra_users: HashMap<i64, users::Model> = if extra_user_ids.is_empty() {
        HashMap::new()
    } else {
        let ids: Vec<i64> = extra_user_ids.into_iter().collect();
        users::Entity::find()
            .filter(users::Column::Id.is_in(ids))
            .all(tx)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect()
    };

    let applied_template_ids: Vec<Uuid> = if source_template_ids.is_empty() {
        Vec::new()
    } else {
        let tpls = event_prep_templates::Entity::find()
            .filter(event_prep_templates::Column::Id.is_in(source_template_ids.clone()))
            .all(tx)
            .await?;
        let pid_by_id: HashMap<i64, Uuid> = tpls.into_iter().map(|tpl| (tpl.id, tpl.pid)).collect();
        source_template_ids
            .into_iter()
            .filter_map(|id| pid_by_id.get(&id).copied())
            .collect()
    };

    let mut views = Vec::with_capacity(tasks.len());
    for t in tasks {
        let category: PrepCategory = t
            .category
            .parse()
            .map_err(|_| AppError::Internal("invalid stored prep task category".into()))?;
        let status: PrepTaskStatus = t
            .status
            .parse()
            .map_err(|_| AppError::Internal("invalid stored prep task status".into()))?;

        let assignee = t.assignee_user_id.and_then(|uid| {
            eligible_map.get(&uid).cloned().or_else(|| {
                extra_users.get(&uid).map(|u| PrepAssigneeOptionView {
                    user_id: u.pid,
                    display_name: u.name.clone(),
                    role_label: if u.role == Role::Admin.as_str() {
                        PrepAssigneeRoleLabel::Admin
                    } else {
                        PrepAssigneeRoleLabel::CoOrganizer
                    },
                })
            })
        });

        let completed_by_name = t.completed_by.and_then(|cid| {
            eligible_map
                .get(&cid)
                .map(|o| o.display_name.clone())
                .or_else(|| extra_users.get(&cid).map(|u| u.name.clone()))
        });

        let due_utc = t.due_at.map(|d| d.to_utc());
        views.push(PrepTaskView {
            id: t.pid,
            category,
            title: t.title,
            notes: t.notes,
            status,
            assignee,
            due_at: t.due_at.map(rfc3339),
            is_overdue: is_task_overdue(status, due_utc, now),
            display_order: t.display_order,
            completed_at: t.completed_at.map(rfc3339),
            completed_by_name,
            updated_at: rfc3339(t.updated_at),
        });
    }

    Ok((views, applied_template_ids))
}

async fn hydrate_event_prep_checklist(
    tx: &DatabaseTransaction,
    event: &events::Model,
    now: DateTime<Utc>,
) -> Result<EventPrepChecklistResponse, AppError> {
    let tasks = event_prep_tasks::Entity::find()
        .filter(event_prep_tasks::Column::EventId.eq(event.id))
        .order_by_asc(event_prep_tasks::Column::DisplayOrder)
        .order_by_asc(event_prep_tasks::Column::Id)
        .all(tx)
        .await?;

    let mut summary_inputs = Vec::with_capacity(tasks.len());
    for t in &tasks {
        let status: PrepTaskStatus = t
            .status
            .parse()
            .map_err(|_| AppError::Internal("invalid stored prep task status".into()))?;
        summary_inputs.push((status, t.due_at.map(|d| d.to_utc())));
    }
    let metrics = summarize_tasks(summary_inputs, now);

    let (eligible_assignees, eligible_map) = load_eligible_assignees(tx, event.id).await?;
    let (task_views, applied_template_ids) = hydrate_tasks(tx, tasks, &eligible_map, now).await?;

    Ok(EventPrepChecklistResponse {
        event_id: event.pid,
        summary: PrepChecklistSummaryView {
            total_tasks: metrics.total_tasks,
            actionable_tasks: metrics.actionable_tasks,
            todo_count: metrics.todo_count,
            in_progress_count: metrics.in_progress_count,
            done_count: metrics.done_count,
            skipped_count: metrics.skipped_count,
            overdue_count: metrics.overdue_count,
            completion_pct: metrics.completion_pct,
            applied_template_ids,
        },
        tasks: task_views,
        eligible_assignees,
    })
}

async fn compact_task_orders_if_needed(
    tx: &DatabaseTransaction,
    existing: &[event_prep_tasks::Model],
    incoming_count: usize,
    now: DateTime<Utc>,
) -> Result<i32, AppError> {
    let max_existing = existing.iter().map(|t| t.display_order).max();
    let candidate_start = max_existing.map_or(0, |m| m + 10);
    let last_needed = candidate_start
        + i32::try_from(incoming_count.saturating_sub(1) * 10).unwrap_or(MAX_PREP_DISPLAY_ORDER);
    if candidate_start <= MAX_PREP_DISPLAY_ORDER && last_needed <= MAX_PREP_DISPLAY_ORDER {
        return Ok(candidate_start);
    }

    let now_fixed = now.fixed_offset();
    let mut ordered: Vec<&event_prep_tasks::Model> = existing.iter().collect();
    ordered.sort_by_key(|t| (t.display_order, t.id));
    for (idx, row) in ordered.iter().enumerate() {
        let compacted = i32::try_from(idx * 10).unwrap_or(MAX_PREP_DISPLAY_ORDER);
        if row.display_order != compacted {
            let mut am = (*row).clone().into_active_model();
            am.display_order = Set(compacted);
            am.updated_at = Set(now_fixed);
            am.update(tx).await?;
        }
    }
    Ok(i32::try_from(ordered.len() * 10).unwrap_or(MAX_PREP_DISPLAY_ORDER))
}

/// `GET /api/v1/admin/events/{event_id}/prep-tasks`
pub async fn get_event_prep_checklist(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
) -> Result<EventPrepChecklistResponse, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let auth =
        lock_event_and_authorize_organizer(&tx, actor, event_pid, LockType::Share, None).await?;
    let res = hydrate_event_prep_checklist(&tx, &auth.event, Utc::now()).await?;
    tx.commit().await?;
    Ok(res)
}

/// `POST /api/v1/admin/events/{event_id}/prep-tasks/apply-template`
pub async fn apply_prep_template(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
    req: ApplyPrepTemplateRequest,
) -> Result<EventPrepChecklistResponse, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let auth =
        lock_event_and_authorize_organizer(&tx, actor, event_pid, LockType::Update, None).await?;
    let event = auth.event;
    ensure_event_mutable_for_prep(&event)?;

    let template = event_prep_templates::Entity::find()
        .filter(event_prep_templates::Column::Pid.eq(req.template_id))
        .lock(LockType::Share)
        .one(&tx)
        .await?
        .ok_or(AppError::PrepTemplateNotFound)?;

    if template.is_archived {
        return Err(AppError::PrepTemplateArchived);
    }

    let existing_tasks = event_prep_tasks::Entity::find()
        .filter(event_prep_tasks::Column::EventId.eq(event.id))
        .order_by_asc(event_prep_tasks::Column::Id)
        .lock(LockType::Update)
        .all(&tx)
        .await?;

    let allow_duplicate = req.allow_duplicate.unwrap_or(false);
    if !allow_duplicate
        && existing_tasks
            .iter()
            .any(|t| t.source_template_id == Some(template.id))
    {
        return Err(AppError::PrepTemplateAlreadyApplied);
    }

    let template_items = event_prep_template_items::Entity::find()
        .filter(event_prep_template_items::Column::TemplateId.eq(template.id))
        .order_by_asc(event_prep_template_items::Column::DisplayOrder)
        .order_by_asc(event_prep_template_items::Column::Id)
        .all(&tx)
        .await?;

    if existing_tasks.len() + template_items.len() > MAX_EVENT_PREP_TASKS {
        return Err(AppError::PrepTaskLimitReached {
            limit: MAX_EVENT_PREP_TASKS as u64,
        });
    }

    let now = Utc::now();
    let now_fixed = now.fixed_offset();
    let base_order =
        compact_task_orders_if_needed(&tx, &existing_tasks, template_items.len(), now).await?;
    let event_start = Some(event.starts_at.to_utc());
    let created_count = template_items.len();

    for (idx, item) in template_items.into_iter().enumerate() {
        let display_order =
            (base_order + i32::try_from(idx * 10).unwrap_or(0)).min(MAX_PREP_DISPLAY_ORDER);
        let due_at = compute_due_at(event_start, item.due_offset_days).map(Into::into);
        event_prep_tasks::ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(event.id),
            source_template_id: Set(Some(template.id)),
            category: Set(item.category),
            title: Set(item.title),
            notes: Set(item.notes),
            status: Set(PrepTaskStatus::Todo.as_str().to_string()),
            assignee_user_id: Set(None),
            due_at: Set(due_at),
            display_order: Set(display_order),
            completed_at: Set(None),
            completed_by: Set(None),
            created_by: Set(actor.id),
            updated_by: Set(Some(actor.id)),
            created_at: Set(now_fixed),
            updated_at: Set(now_fixed),
            ..Default::default()
        }
        .insert(&tx)
        .await?;
    }

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventPrepTemplateApplied {
            event_id: event.pid,
            template_id: template.pid,
            created_count,
            allow_duplicate,
        },
    )
    .await?;

    let response = hydrate_event_prep_checklist(&tx, &event, now).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::AdminDashboard,
        event.pid,
        format!("event:{}:prep", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(response)
}

/// `POST /api/v1/admin/events/{event_id}/prep-tasks`
pub async fn create_prep_task(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
    req: CreatePrepTaskRequest,
) -> Result<PrepTaskView, AppError> {
    validate_task_text_fields(&req.title, req.notes.as_deref(), req.display_order)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let auth = lock_event_and_authorize_organizer(
        &tx,
        actor,
        event_pid,
        LockType::Update,
        req.assignee_user_id,
    )
    .await?;
    ensure_event_mutable_for_prep(&auth.event)?;

    let assignee_id = verify_locked_assignee_eligible(req.assignee_user_id, &auth)?;
    let event = auth.event;

    let existing_tasks = event_prep_tasks::Entity::find()
        .filter(event_prep_tasks::Column::EventId.eq(event.id))
        .order_by_asc(event_prep_tasks::Column::Id)
        .lock(LockType::Update)
        .all(&tx)
        .await?;
    if existing_tasks.len() >= MAX_EVENT_PREP_TASKS {
        return Err(AppError::PrepTaskLimitReached {
            limit: MAX_EVENT_PREP_TASKS as u64,
        });
    }

    let now = Utc::now();
    let now_fixed = now.fixed_offset();
    let display_order = if let Some(explicit) = req.display_order {
        explicit
    } else {
        compact_task_orders_if_needed(&tx, &existing_tasks, 1, now).await?
    };

    let inserted = event_prep_tasks::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        source_template_id: Set(None),
        category: Set(req.category.as_str().to_string()),
        title: Set(req.title),
        notes: Set(req.notes),
        status: Set(PrepTaskStatus::Todo.as_str().to_string()),
        assignee_user_id: Set(assignee_id),
        due_at: Set(req.due_at),
        display_order: Set(display_order),
        completed_at: Set(None),
        completed_by: Set(None),
        created_by: Set(actor.id),
        updated_by: Set(Some(actor.id)),
        created_at: Set(now_fixed),
        updated_at: Set(now_fixed),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventPrepTaskCreated {
            event_id: event.pid,
            task_id: inserted.pid,
            category: inserted.category.clone(),
            assigned: inserted.assignee_user_id.is_some(),
        },
    )
    .await?;

    let (_, eligible_map) = load_eligible_assignees(&tx, event.id).await?;
    let (mut views, _) = hydrate_tasks(&tx, vec![inserted], &eligible_map, now).await?;
    let view = views
        .pop()
        .ok_or_else(|| AppError::Internal("created prep task hydration missing".into()))?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::AdminDashboard,
        event.pid,
        format!("event:{}:prep", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// `PATCH /api/v1/admin/events/{event_id}/prep-tasks/{task_id}`
pub async fn update_prep_task(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
    task_pid: Uuid,
    req: UpdatePrepTaskRequest,
) -> Result<PrepTaskView, AppError> {
    if let Some(title) = req.title.as_deref() {
        validate_task_text_fields(title, None, None)?;
    }
    if let Some(Some(notes)) = req.notes.as_ref() {
        if notes.chars().count() > TASK_NOTES_MAX {
            return Err(AppError::validation(
                "notes",
                "length",
                "Notes must be 600 characters or fewer.",
            ));
        }
    }
    if let Some(order) = req.display_order {
        if !(0..=MAX_PREP_DISPLAY_ORDER).contains(&order) {
            return Err(AppError::validation(
                "display_order",
                "range",
                "Display order must be between 0 and 10000.",
            ));
        }
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let requested_assignee_pid = req.assignee_user_id.and_then(|opt| opt);
    let auth = lock_event_and_authorize_organizer(
        &tx,
        actor,
        event_pid,
        LockType::Update,
        requested_assignee_pid,
    )
    .await?;
    ensure_event_mutable_for_prep(&auth.event)?;

    let new_assignee_id = verify_locked_assignee_eligible(requested_assignee_pid, &auth)?;
    let event = auth.event;

    let task = event_prep_tasks::Entity::find()
        .filter(event_prep_tasks::Column::EventId.eq(event.id))
        .filter(event_prep_tasks::Column::Pid.eq(task_pid))
        .lock(LockType::Update)
        .one(&tx)
        .await?
        .ok_or(AppError::PrepTaskNotFound)?;

    let prev_status: PrepTaskStatus = task
        .status
        .parse()
        .map_err(|_| AppError::Internal("invalid stored prep task status".into()))?;
    let next_status = req.status.unwrap_or(prev_status);

    let now = Utc::now();
    let now_fixed = now.fixed_offset();
    let next_assignee = match req.assignee_user_id {
        Some(Some(_)) => new_assignee_id,
        Some(None) => None,
        None => task.assignee_user_id,
    };
    let assignee_changed = next_assignee != task.assignee_user_id;

    let mut am = task.into_active_model();
    if let Some(category) = req.category {
        am.category = Set(category.as_str().to_string());
    }
    if let Some(title) = req.title {
        am.title = Set(title);
    }
    if let Some(notes_patch) = req.notes {
        am.notes = Set(notes_patch);
    }
    if let Some(due_patch) = req.due_at {
        am.due_at = Set(due_patch);
    }
    if let Some(order) = req.display_order {
        am.display_order = Set(order);
    }
    if req.assignee_user_id.is_some() {
        am.assignee_user_id = Set(next_assignee);
    }

    am.status = Set(next_status.as_str().to_string());
    if next_status == PrepTaskStatus::Done {
        if prev_status != PrepTaskStatus::Done {
            am.completed_at = Set(Some(now_fixed));
            am.completed_by = Set(Some(actor.id));
        }
    } else {
        am.completed_at = Set(None);
        am.completed_by = Set(None);
    }

    am.updated_by = Set(Some(actor.id));
    am.updated_at = Set(now_fixed);
    let updated = am.update(&tx).await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventPrepTaskUpdated {
            event_id: event.pid,
            task_id: updated.pid,
            status: updated.status.clone(),
            assignee_changed,
        },
    )
    .await?;

    let (_, eligible_map) = load_eligible_assignees(&tx, event.id).await?;
    let (mut views, _) = hydrate_tasks(&tx, vec![updated], &eligible_map, now).await?;
    let view = views
        .pop()
        .ok_or_else(|| AppError::Internal("updated prep task hydration missing".into()))?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::AdminDashboard,
        event.pid,
        format!("event:{}:prep", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// `PUT /api/v1/admin/events/{event_id}/prep-tasks/order`
pub async fn reorder_prep_tasks(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
    req: ReorderPrepTasksRequest,
) -> Result<EventPrepChecklistResponse, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let auth =
        lock_event_and_authorize_organizer(&tx, actor, event_pid, LockType::Update, None).await?;
    let event = auth.event;
    ensure_event_mutable_for_prep(&event)?;

    let existing_tasks = event_prep_tasks::Entity::find()
        .filter(event_prep_tasks::Column::EventId.eq(event.id))
        .order_by_asc(event_prep_tasks::Column::Id)
        .lock(LockType::Update)
        .all(&tx)
        .await?;

    let expected_pids: HashSet<Uuid> = existing_tasks.iter().map(|t| t.pid).collect();
    let seen_pids: HashSet<Uuid> = req.task_ids.iter().copied().collect();
    if req.task_ids.len() != existing_tasks.len()
        || seen_pids.len() != existing_tasks.len()
        || seen_pids != expected_pids
    {
        return Err(AppError::validation(
            "task_ids",
            "mismatch",
            "task_ids must include every existing prep task for this event exactly once.",
        ));
    }

    let now = Utc::now();
    let now_fixed = now.fixed_offset();
    let mut by_pid: HashMap<Uuid, event_prep_tasks::Model> =
        existing_tasks.into_iter().map(|t| (t.pid, t)).collect();
    let task_count = req.task_ids.len();

    for (idx, pid) in req.task_ids.into_iter().enumerate() {
        let Some(task) = by_pid.remove(&pid) else {
            continue;
        };
        let next_order = i32::try_from(idx * 10).unwrap_or(MAX_PREP_DISPLAY_ORDER);
        if task.display_order != next_order {
            let mut am = task.into_active_model();
            am.display_order = Set(next_order);
            am.updated_by = Set(Some(actor.id));
            am.updated_at = Set(now_fixed);
            am.update(&tx).await?;
        }
    }

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventPrepTasksReordered {
            event_id: event.pid,
            task_count,
        },
    )
    .await?;

    let response = hydrate_event_prep_checklist(&tx, &event, now).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::AdminDashboard,
        event.pid,
        format!("event:{}:prep", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(response)
}

/// `DELETE /api/v1/admin/events/{event_id}/prep-tasks/{task_id}`
pub async fn delete_prep_task(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
    task_pid: Uuid,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let auth =
        lock_event_and_authorize_organizer(&tx, actor, event_pid, LockType::Update, None).await?;
    let event = auth.event;
    ensure_event_mutable_for_prep(&event)?;

    let task = event_prep_tasks::Entity::find()
        .filter(event_prep_tasks::Column::EventId.eq(event.id))
        .filter(event_prep_tasks::Column::Pid.eq(task_pid))
        .lock(LockType::Update)
        .one(&tx)
        .await?
        .ok_or(AppError::PrepTaskNotFound)?;

    let deleted_pid = task.pid;
    let deleted_category = task.category.clone();
    task.delete(&tx).await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventPrepTaskDeleted {
            event_id: event.pid,
            task_id: deleted_pid,
            category: deleted_category,
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::AdminDashboard,
        event.pid,
        format!("event:{}:prep", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(())
}
