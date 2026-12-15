//! Application services for Pre-Event Lab / Setup Checklists (`P2-F03`).

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect, Statement, TransactionTrait, Value,
};
use uuid::Uuid;

use crate::{
    authz::{self, policies, AccountStatus, Actor, EventStaffRole},
    errors::AppError,
    models::{
        _entities::{
            event_lab_checklist_items, event_lab_checklist_progress, events,
            lab_checklist_template_items, lab_checklist_templates, users,
        },
        admin_audit_logs::{AuditPayload, Model as AuditLogModel},
        event_staff_assignments::Model as EsaModel,
        events::{EventStatus, Model as EventModel},
        lab_checklists::{
            self, apply_template_items_in_tx, compute_admin_readiness, is_confirmed_participant,
            list_active_event_items, percentage_one_decimal, sync_event_items_in_tx,
            validate_checklist_items, validate_template_metadata, LabChecklistStatus,
            MAX_LAB_CHECKLIST_ITEMS,
        },
    },
    services::{
        event_staff,
        realtime::{self, EventAudience, RealtimeModule},
    },
    views::{
        common::rfc3339,
        lab_checklists::{
            AdminEventLabChecklistView, AdminEventLabReadinessView, AdminLabChecklistItemStatView,
            ApplyLabChecklistTemplateRequest, ApplyLabTemplateMode,
            CreateLabChecklistTemplateRequest, EventLabChecklistItemView, EventLabChecklistView,
            LabChecklistTemplateView, ReplaceEventLabChecklistRequest,
            UpdateLabChecklistTemplateRequest,
        },
    },
};

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::NotFound)
}

async fn load_active_actor_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    actor_token_version: Option<i32>,
) -> Result<(Actor, bool), AppError> {
    let locked_users = users::Model::find_by_ids_for_share(tx, &[actor.id]).await?;
    let caller_row = locked_users
        .into_iter()
        .find(|u| u.id == actor.id)
        .ok_or(AppError::Unauthorized)?;
    if let Some(expected_tv) = actor_token_version {
        if caller_row.token_version != expected_tv {
            return Err(AppError::Unauthorized);
        }
    }
    match caller_row.account_status()? {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
    }
    let fresh = Actor {
        id: caller_row.id,
        pid: caller_row.pid,
        role: caller_row.role()?,
        status: caller_row.account_status()?,
    };
    Ok((fresh, caller_row.email_verified_at.is_some()))
}

async fn authorize_event_organizer_read(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
) -> Result<events::Model, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let event = EventModel::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if actor.role != authz::Role::Admin && event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let caller = users::Entity::find_by_id(actor.id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    let staff_role = if actor.role == authz::Role::Admin {
        None
    } else {
        EsaModel::verify_active_eligible_role(
            &ctx.db,
            event.id,
            actor.id,
            authz::EventStaffRole::CoOrganizer,
        )
        .await?
    };
    if !policies::can_manage_lab_checklists(actor, caller.email_verified_at.is_some(), staff_role) {
        return Err(AppError::Forbidden);
    }
    Ok(event)
}

async fn authorize_event_organizer_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
) -> Result<events::Model, AppError> {
    let event = EventModel::find_by_pid_for_update(tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if actor.role != authz::Role::Admin && event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event_status, actor).await?;
    let (fresh_caller, email_verified) =
        load_active_actor_in_tx(tx, actor, Some(actor_token_version)).await?;
    if !policies::can_manage_lab_checklists(&fresh_caller, email_verified, staff_role) {
        return Err(AppError::Forbidden);
    }
    Ok(event)
}

async fn ensure_template_organizer_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    actor_token_version: i32,
) -> Result<Actor, AppError> {
    let (fresh_caller, email_verified) =
        load_active_actor_in_tx(tx, actor, Some(actor_token_version)).await?;
    if fresh_caller.role == authz::Role::Admin {
        return Ok(fresh_caller);
    }
    if !email_verified
        || !EsaModel::has_any_active_eligible_role(
            tx,
            fresh_caller.id,
            authz::EventStaffRole::CoOrganizer,
        )
        .await?
    {
        return Err(AppError::Forbidden);
    }
    Ok(fresh_caller)
}

async fn load_template_items<C: ConnectionTrait>(
    db: &C,
    template_id: i64,
) -> Result<Vec<lab_checklist_template_items::Model>, AppError> {
    Ok(lab_checklist_template_items::Entity::find()
        .filter(lab_checklist_template_items::Column::TemplateId.eq(template_id))
        .order_by_asc(lab_checklist_template_items::Column::DisplayOrder)
        .order_by_asc(lab_checklist_template_items::Column::Id)
        .all(db)
        .await?)
}

async fn load_source_template_pids<C: ConnectionTrait>(
    db: &C,
    items: &[event_lab_checklist_items::Model],
) -> Result<HashMap<i64, Uuid>, AppError> {
    let ids: Vec<i64> = items
        .iter()
        .filter_map(|item| item.source_template_id)
        .collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let templates = lab_checklist_templates::Entity::find()
        .filter(lab_checklist_templates::Column::Id.is_in(ids))
        .all(db)
        .await?;
    Ok(templates.into_iter().map(|t| (t.id, t.pid)).collect())
}

async fn build_admin_event_view<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
) -> Result<AdminEventLabChecklistView, AppError> {
    let active_items = list_active_event_items(db, event.id).await?;
    let template_pids = load_source_template_pids(db, &active_items).await?;
    let metrics = compute_admin_readiness(db, event.id, &active_items).await?;

    let total_items = i32::try_from(active_items.len()).unwrap_or(i32::MAX);
    let required_items =
        i32::try_from(active_items.iter().filter(|i| i.is_required).count()).unwrap_or(i32::MAX);
    let total_estimated_minutes: i32 = active_items
        .iter()
        .filter_map(|i| i.estimated_minutes.map(i32::from))
        .sum();

    let stat_items = active_items
        .iter()
        .map(|item| {
            let completed_count = metrics
                .per_item_completed_counts
                .get(&item.id)
                .copied()
                .unwrap_or(0);
            let completed_pct =
                percentage_one_decimal(completed_count, metrics.confirmed_attendee_count);
            let source_pid = item
                .source_template_id
                .and_then(|id| template_pids.get(&id).copied());
            AdminLabChecklistItemStatView::from_model(
                item,
                source_pid,
                completed_count,
                completed_pct,
            )
        })
        .collect();

    Ok(AdminEventLabChecklistView {
        event_id: event.pid,
        total_items,
        required_items,
        total_estimated_minutes,
        readiness: AdminEventLabReadinessView::from_metrics(metrics, stat_items),
    })
}

async fn build_public_event_checklist_view<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
    viewer: Option<&Actor>,
) -> Result<EventLabChecklistView, AppError> {
    let active_items = list_active_event_items(db, event.id).await?;
    let total_items = i32::try_from(active_items.len()).unwrap_or(i32::MAX);
    let required_items =
        i32::try_from(active_items.iter().filter(|i| i.is_required).count()).unwrap_or(i32::MAX);
    let total_estimated_minutes: i32 = active_items
        .iter()
        .filter_map(|i| i.estimated_minutes.map(i32::from))
        .sum();

    let active_viewer = viewer.filter(|a| a.status == AccountStatus::Active);
    let is_confirmed = if let Some(actor) = active_viewer {
        is_confirmed_participant(db, event.id, actor.id).await?
    } else {
        false
    };

    if is_confirmed {
        let Some(actor) = active_viewer else {
            unreachable!("active_viewer verified above");
        };
        let event_status = event.status_enum()?;
        let can_track_progress = policies::can_track_lab_checklist(actor, true, event_status);

        let progress_rows = event_lab_checklist_progress::Entity::find()
            .filter(event_lab_checklist_progress::Column::EventId.eq(event.id))
            .filter(event_lab_checklist_progress::Column::UserId.eq(actor.id))
            .all(db)
            .await?;
        let completed_map: HashMap<i64, DateTime<FixedOffset>> = progress_rows
            .into_iter()
            .map(|p| (p.item_id, p.completed_at))
            .collect();

        let mut completed_total = 0_i32;
        let mut completed_required = 0_i32;
        let items: Vec<EventLabChecklistItemView> = active_items
            .iter()
            .map(|item| {
                let ts = completed_map.get(&item.id).copied();
                let is_done = ts.is_some();
                if is_done {
                    completed_total += 1;
                    if item.is_required {
                        completed_required += 1;
                    }
                }
                EventLabChecklistItemView {
                    id: item.pid,
                    title: item.title.clone(),
                    description: item.description.clone(),
                    category: item.category.clone(),
                    resource_url: item.resource_url.clone(),
                    resource_label: item.resource_label.clone(),
                    estimated_minutes: item.estimated_minutes,
                    is_required: item.is_required,
                    display_order: item.display_order,
                    completed: Some(is_done),
                    completed_at: ts.map(rfc3339),
                }
            })
            .collect();

        let my_ready = if total_items == 0 {
            true
        } else if required_items > 0 {
            completed_required >= required_items
        } else {
            completed_total >= total_items
        };

        Ok(EventLabChecklistView {
            event_id: event.pid,
            can_track_progress,
            total_items,
            required_items,
            total_estimated_minutes,
            my_completed_items: Some(completed_total),
            my_completed_required_items: Some(completed_required),
            my_ready: Some(my_ready),
            items,
        })
    } else {
        let items = active_items
            .into_iter()
            .map(|item| EventLabChecklistItemView {
                id: item.pid,
                title: item.title,
                description: item.description,
                category: item.category,
                resource_url: item.resource_url,
                resource_label: item.resource_label,
                estimated_minutes: item.estimated_minutes,
                is_required: item.is_required,
                display_order: item.display_order,
                completed: None,
                completed_at: None,
            })
            .collect();

        Ok(EventLabChecklistView {
            event_id: event.pid,
            can_track_progress: false,
            total_items,
            required_items,
            total_estimated_minutes,
            my_completed_items: None,
            my_completed_required_items: None,
            my_ready: None,
            items,
        })
    }
}

/// Fetch active lab prerequisites for an event (`GET /api/v1/events/{event_id}/lab-checklist`).
/// Progress fields are populated ONLY for active confirmed participants.
///
/// # Errors
/// Returns `404` when the event is missing or is a `draft` invisible to the caller.
pub async fn get_event_lab_checklist(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid_raw: &str,
) -> Result<EventLabChecklistView, AppError> {
    let event_pid = parse_pid(event_pid_raw)?;
    let event = EventModel::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let status = event.status_enum()?;
    if status == EventStatus::Draft {
        let Some(actor) = viewer else {
            return Err(AppError::NotFound);
        };
        if actor.status != AccountStatus::Active {
            return Err(AppError::NotFound);
        }
        if actor.role != authz::Role::Admin {
            let Some(staff_role) = EsaModel::verify_active_eligible_role(
                &ctx.db,
                event.id,
                actor.id,
                authz::EventStaffRole::CoOrganizer,
            )
            .await?
            else {
                return Err(AppError::NotFound);
            };
            if staff_role != authz::EventStaffRole::CoOrganizer {
                return Err(AppError::NotFound);
            }
        }
    }
    build_public_event_checklist_view(&ctx.db, &event, viewer).await
}

/// Toggle an active checklist item completion state for a confirmed participant
/// (`PUT /api/v1/events/{event_id}/lab-checklist/items/{item_id}/progress`).
///
/// # Errors
/// Returns `403 lab_checklist_ineligible` for non-confirmed callers,
/// `409 lab_checklist_locked` when the event is `completed` or `cancelled`,
/// and `404 lab_checklist_item_not_found` when the item is missing or archived.
pub async fn toggle_participant_progress(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    item_pid_raw: &str,
    completed: bool,
) -> Result<EventLabChecklistView, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let event_pid = parse_pid(event_pid_raw)?;
    let item_pid =
        Uuid::parse_str(item_pid_raw.trim()).map_err(|_| AppError::LabChecklistItemNotFound)?;

    let tx = ctx.db.begin().await?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let status = event.status_enum()?;
    if status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    if !is_confirmed_participant(&tx, event.id, actor.id).await? {
        return Err(AppError::LabChecklistIneligible);
    }
    if status != EventStatus::Published {
        return Err(AppError::LabChecklistLocked);
    }

    let item = event_lab_checklist_items::Entity::find()
        .filter(event_lab_checklist_items::Column::EventId.eq(event.id))
        .filter(event_lab_checklist_items::Column::Pid.eq(item_pid))
        .filter(event_lab_checklist_items::Column::Status.eq(LabChecklistStatus::Active.as_str()))
        .one(&tx)
        .await?
        .ok_or(AppError::LabChecklistItemNotFound)?;

    if completed {
        let now = Utc::now().fixed_offset();
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO event_lab_checklist_progress (item_id, user_id, event_id, completed_at)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (item_id, user_id) DO NOTHING",
            [
                item.id.into(),
                actor.id.into(),
                event.id.into(),
                Value::from(now),
            ],
        ))
        .await?;
    } else {
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "DELETE FROM event_lab_checklist_progress
              WHERE item_id = $1 AND user_id = $2",
            [item.id.into(), actor.id.into()],
        ))
        .await?;
    }

    let view = build_public_event_checklist_view(&tx, &event, Some(actor)).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:lab", event.pid),
        EventAudience::User(actor.id),
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:lab", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    Ok(view)
}

/// Fetch active items and aggregate readiness stats for an organizer
/// (`GET /api/v1/admin/events/{event_id}/lab-checklist`).
///
/// # Errors
/// Returns `403` for unauthorized staff/members or `404` for missing events.
pub async fn get_admin_event_lab_checklist(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<AdminEventLabChecklistView, AppError> {
    let event_pid = parse_pid(event_pid_raw)?;
    let event = authorize_event_organizer_read(ctx, actor, event_pid).await?;
    build_admin_event_view(&ctx.db, &event).await
}

/// Declaratively update/replace active lab checklist items for an event
/// (`PUT /api/v1/admin/events/{event_id}/lab-checklist`).
///
/// # Errors
/// Returns `400 validation_failed`, `403 Forbidden`, or `404` on invalid item IDs or event.
pub async fn replace_event_lab_checklist(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid_raw: &str,
    req: ReplaceEventLabChecklistRequest,
) -> Result<AdminEventLabChecklistView, AppError> {
    let event_pid = parse_pid(event_pid_raw)?;
    let validated = validate_checklist_items(&req.items, false)?;

    let tx = ctx.db.begin().await?;
    let event = authorize_event_organizer_in_tx(&tx, actor, actor_token_version, event_pid).await?;
    let archived_count = sync_event_items_in_tx(&tx, event.id, &validated).await?;

    AuditLogModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::LabChecklistUpdated {
            event_id: event.pid,
            active_count: validated.len(),
            archived_count,
            mode: "declarative_sync",
        },
    )
    .await?;

    let view = build_admin_event_view(&tx, &event).await?;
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
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:lab", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// Apply an active reusable template to an event (`POST /api/v1/admin/events/{event_id}/lab-checklist/apply-template`).
///
/// # Errors
/// Returns `404 lab_checklist_template_not_found` for missing/archived templates or
/// `400 validation_failed` if appending exceeds 30 active items.
pub async fn apply_template_to_event(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid_raw: &str,
    req: ApplyLabChecklistTemplateRequest,
) -> Result<AdminEventLabChecklistView, AppError> {
    let event_pid = parse_pid(event_pid_raw)?;
    let tx = ctx.db.begin().await?;
    let event = authorize_event_organizer_in_tx(&tx, actor, actor_token_version, event_pid).await?;

    let template = lab_checklist_templates::Entity::find()
        .filter(lab_checklist_templates::Column::Pid.eq(req.template_id))
        .filter(lab_checklist_templates::Column::Status.eq(LabChecklistStatus::Active.as_str()))
        .one(&tx)
        .await?
        .ok_or(AppError::LabChecklistTemplateNotFound)?;

    let template_items = load_template_items(&tx, template.id).await?;
    let (active_count, archived_count) =
        apply_template_items_in_tx(&tx, event.id, template.id, &template_items, req.mode).await?;

    AuditLogModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::LabChecklistUpdated {
            event_id: event.pid,
            active_count,
            archived_count,
            mode: match req.mode {
                ApplyLabTemplateMode::Append => "apply_template_append",
                ApplyLabTemplateMode::Replace => "apply_template_replace",
            },
        },
    )
    .await?;

    let view = build_admin_event_view(&tx, &event).await?;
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
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:lab", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// List all active reusable lab checklist templates (`GET /api/v1/admin/lab-checklist-templates`).
///
/// # Errors
/// Returns `403` unless caller is an active global Admin or has an active `co_organizer` role.
pub async fn list_templates(
    ctx: &AppContext,
    actor: &Actor,
) -> Result<Vec<LabChecklistTemplateView>, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let templates = lab_checklist_templates::Entity::find()
        .filter(lab_checklist_templates::Column::Status.eq(LabChecklistStatus::Active.as_str()))
        .order_by_desc(lab_checklist_templates::Column::UpdatedAt)
        .order_by_desc(lab_checklist_templates::Column::Id)
        .all(&ctx.db)
        .await?;

    if templates.is_empty() {
        return Ok(Vec::new());
    }

    let template_ids: Vec<i64> = templates.iter().map(|t| t.id).collect();
    let all_items = lab_checklist_template_items::Entity::find()
        .filter(lab_checklist_template_items::Column::TemplateId.is_in(template_ids))
        .order_by_asc(lab_checklist_template_items::Column::DisplayOrder)
        .order_by_asc(lab_checklist_template_items::Column::Id)
        .all(&ctx.db)
        .await?;

    let mut items_by_template: BTreeMap<i64, Vec<lab_checklist_template_items::Model>> =
        BTreeMap::new();
    for item in all_items {
        items_by_template
            .entry(item.template_id)
            .or_default()
            .push(item);
    }

    Ok(templates
        .iter()
        .map(|tpl| {
            let items = items_by_template
                .get(&tpl.id)
                .map_or(&[][..], Vec::as_slice);
            LabChecklistTemplateView::from_models(tpl, items)
        })
        .collect())
}

/// Create a reusable lab checklist template from explicit items or cloned from an event's active items
/// (`POST /api/v1/admin/lab-checklist-templates`).
///
/// # Errors
/// Returns `400 validation_failed`, `403`, or `404` when `clone_from_event_id` is missing.
pub async fn create_template(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    req: CreateLabChecklistTemplateRequest,
) -> Result<LabChecklistTemplateView, AppError> {
    let (name, description) = validate_template_metadata(&req.name, req.description.as_deref())?;

    let explicit_validated = match req.items.as_ref() {
        Some(items) => Some(validate_checklist_items(items, true)?),
        None => None,
    };
    if explicit_validated.is_none() && req.clone_from_event_id.is_none() {
        return Err(AppError::validation(
            "items",
            "min_items",
            "Template must contain at least one checklist item.",
        ));
    }

    let tx = ctx.db.begin().await?;
    let caller = ensure_template_organizer_in_tx(&tx, actor, actor_token_version).await?;

    let items_to_store = if let Some(validated) = explicit_validated {
        validated
    } else if let Some(source_event_pid) = req.clone_from_event_id {
        let source_event =
            authorize_event_organizer_in_tx(&tx, &caller, actor_token_version, source_event_pid)
                .await?;
        let active_event_items = list_active_event_items(&tx, source_event.id).await?;
        if active_event_items.is_empty() {
            return Err(AppError::validation(
                "clone_from_event_id",
                "empty_checklist",
                "Source event has no active lab checklist items to save as a template.",
            ));
        }
        active_event_items
            .into_iter()
            .take(MAX_LAB_CHECKLIST_ITEMS)
            .enumerate()
            .map(|(idx, item)| {
                let category = item
                    .category
                    .parse::<lab_checklists::LabChecklistCategory>()
                    .unwrap_or(lab_checklists::LabChecklistCategory::Other);
                lab_checklists::ValidatedLabChecklistItem {
                    id: None,
                    title: item.title,
                    description: item.description,
                    category,
                    resource_url: item.resource_url,
                    resource_label: item.resource_label,
                    estimated_minutes: item.estimated_minutes,
                    is_required: item.is_required,
                    display_order: i16::try_from(idx).unwrap_or(item.display_order),
                }
            })
            .collect()
    } else {
        unreachable!("checked non-none above");
    };

    let now = Utc::now().fixed_offset();
    let template_pid = Uuid::new_v4();
    let template = lab_checklist_templates::ActiveModel {
        pid: Set(template_pid),
        name: Set(name),
        description: Set(description),
        status: Set(LabChecklistStatus::Active.as_str().to_string()),
        created_by: Set(caller.id),
        updated_by: Set(Some(caller.id)),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    let mut stored_items = Vec::with_capacity(items_to_store.len());
    for item in &items_to_store {
        let inserted = lab_checklist_template_items::ActiveModel {
            pid: Set(Uuid::new_v4()),
            template_id: Set(template.id),
            title: Set(item.title.clone()),
            description: Set(item.description.clone()),
            category: Set(item.category.as_str().to_string()),
            resource_url: Set(item.resource_url.clone()),
            resource_label: Set(item.resource_label.clone()),
            estimated_minutes: Set(item.estimated_minutes),
            is_required: Set(item.is_required),
            display_order: Set(item.display_order),
            created_at: Set(now),
            ..Default::default()
        }
        .insert(&tx)
        .await?;
        stored_items.push(inserted);
    }

    AuditLogModel::record_in_tx(
        &tx,
        caller.id,
        template.pid,
        AuditPayload::LabChecklistTemplateCreated {
            template_id: template.pid,
            item_count: stored_items.len(),
            cloned_from_event_id: req.clone_from_event_id,
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:prep_templates",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    Ok(LabChecklistTemplateView::from_models(
        &template,
        &stored_items,
    ))
}

/// Update template metadata and items declaratively (`PUT /api/v1/admin/lab-checklist-templates/{template_id}`).
///
/// # Errors
/// Returns `400 validation_failed`, `403`, or `404 lab_checklist_template_not_found`.
pub async fn update_template(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    template_pid_raw: &str,
    req: UpdateLabChecklistTemplateRequest,
) -> Result<LabChecklistTemplateView, AppError> {
    let template_pid = Uuid::parse_str(template_pid_raw.trim())
        .map_err(|_| AppError::LabChecklistTemplateNotFound)?;
    let (name, description) = validate_template_metadata(&req.name, req.description.as_deref())?;
    let validated_items = validate_checklist_items(&req.items, true)?;

    let tx = ctx.db.begin().await?;
    let caller = ensure_template_organizer_in_tx(&tx, actor, actor_token_version).await?;

    let template = lab_checklist_templates::Entity::find()
        .filter(lab_checklist_templates::Column::Pid.eq(template_pid))
        .filter(lab_checklist_templates::Column::Status.eq(LabChecklistStatus::Active.as_str()))
        .one(&tx)
        .await?
        .ok_or(AppError::LabChecklistTemplateNotFound)?;

    let now = Utc::now().fixed_offset();
    let mut active_tpl = template.into_active_model();
    active_tpl.name = Set(name);
    active_tpl.description = Set(description);
    active_tpl.updated_by = Set(Some(caller.id));
    active_tpl.updated_at = Set(now);
    let updated_tpl = active_tpl.update(&tx).await?;

    tx.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "DELETE FROM lab_checklist_template_items WHERE template_id = $1",
        [updated_tpl.id.into()],
    ))
    .await?;

    let mut stored_items = Vec::with_capacity(validated_items.len());
    for item in &validated_items {
        let inserted = lab_checklist_template_items::ActiveModel {
            pid: Set(Uuid::new_v4()),
            template_id: Set(updated_tpl.id),
            title: Set(item.title.clone()),
            description: Set(item.description.clone()),
            category: Set(item.category.as_str().to_string()),
            resource_url: Set(item.resource_url.clone()),
            resource_label: Set(item.resource_label.clone()),
            estimated_minutes: Set(item.estimated_minutes),
            is_required: Set(item.is_required),
            display_order: Set(item.display_order),
            created_at: Set(now),
            ..Default::default()
        }
        .insert(&tx)
        .await?;
        stored_items.push(inserted);
    }

    AuditLogModel::record_in_tx(
        &tx,
        caller.id,
        updated_tpl.pid,
        AuditPayload::LabChecklistTemplateUpdated {
            template_id: updated_tpl.pid,
            item_count: stored_items.len(),
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::AdminDashboard,
        "admin:prep_templates",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    Ok(LabChecklistTemplateView::from_models(
        &updated_tpl,
        &stored_items,
    ))
}

/// Archive a reusable template in place (`POST /api/v1/admin/lab-checklist-templates/{template_id}/archive`).
/// Strictly restricted to active global `Admin`.
///
/// # Errors
/// Returns `403 Forbidden` for non-admin or `404 lab_checklist_template_not_found`.
pub async fn archive_template(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    template_pid_raw: &str,
) -> Result<LabChecklistTemplateView, AppError> {
    let template_pid = Uuid::parse_str(template_pid_raw.trim())
        .map_err(|_| AppError::LabChecklistTemplateNotFound)?;

    let tx = ctx.db.begin().await?;
    let (fresh_caller, _) = load_active_actor_in_tx(&tx, actor, Some(actor_token_version)).await?;
    if !policies::can_manage_events(fresh_caller.role, fresh_caller.status) {
        return Err(AppError::Forbidden);
    }

    let template = lab_checklist_templates::Entity::find()
        .filter(lab_checklist_templates::Column::Pid.eq(template_pid))
        .one(&tx)
        .await?
        .ok_or(AppError::LabChecklistTemplateNotFound)?;

    let archived_changed = template.status != LabChecklistStatus::Archived.as_str();
    let updated = if template.status == LabChecklistStatus::Archived.as_str() {
        template
    } else {
        let now = Utc::now().fixed_offset();
        let mut active = template.into_active_model();
        active.status = Set(LabChecklistStatus::Archived.as_str().to_string());
        active.updated_by = Set(Some(fresh_caller.id));
        active.updated_at = Set(now);
        let saved = active.update(&tx).await?;
        AuditLogModel::record_in_tx(
            &tx,
            fresh_caller.id,
            saved.pid,
            AuditPayload::LabChecklistTemplateArchived {
                template_id: saved.pid,
            },
        )
        .await?;
        saved
    };

    let items = load_template_items(&tx, updated.id).await?;
    tx.commit().await?;
    if archived_changed {
        realtime::publish(
            ctx,
            RealtimeModule::AdminDashboard,
            "admin:prep_templates",
            EventAudience::AdminOnly,
        );
        realtime::notify_audit_logged(ctx);
    }
    Ok(LabChecklistTemplateView::from_models(&updated, &items))
}
