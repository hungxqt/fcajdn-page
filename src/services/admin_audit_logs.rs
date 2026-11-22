//! Unified Admin Audit Log query service (`API-102`, Finding 11).
//!
//! Uses a single `REPEATABLE READ READ ONLY` transaction and batch resolution so actors and live
//! targets never suffer N+1 queries or mixed snapshot reads.

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, FixedOffset};
use loco_rs::{
    app::AppContext,
    model::query::{PageResponse, PaginationQuery},
};
use sea_orm::{
    AccessMode, ColumnTrait, EntityTrait, IsolationLevel, QueryFilter, QueryOrder, TransactionTrait,
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        _entities::{admin_audit_logs, event_participations, events, users},
        admin_audit_logs::{AuditAction, AuditTargetType, EMAIL_OWNERSHIP_POLICY_TARGET_PID},
    },
    services::fetch_page,
};

#[derive(Debug, Clone, Default)]
pub struct AuditLogFilter {
    pub action: Option<AuditAction>,
    pub target_type: Option<AuditTargetType>,
    pub actor_id: Option<Uuid>,
    pub target_id: Option<Uuid>,
    pub from: Option<DateTime<FixedOffset>>,
    pub to: Option<DateTime<FixedOffset>>,
}

fn parse_rfc3339_opt(
    field: &'static str,
    raw: Option<&str>,
) -> Result<Option<DateTime<FixedOffset>>, AppError> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    DateTime::parse_from_rfc3339(trimmed)
        .map(Some)
        .map_err(|_| {
            AppError::validation(
                field,
                "invalid_datetime",
                "Định dạng thời gian RFC3339 không hợp lệ.",
            )
        })
}

impl AuditLogFilter {
    /// Parse and validate query parameters for `GET /api/v1/admin/audit-logs` (`API-102`).
    ///
    /// # Errors
    /// Returns `400 validation_failed` (`invalid_action`, `invalid_target_type`, `invalid_uuid`,
    /// `invalid_datetime`, or `after_from`).
    pub fn parse(
        action: Option<&str>,
        target_type: Option<&str>,
        actor_id: Option<&str>,
        target_id: Option<&str>,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Self, AppError> {
        let action = match action.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(v) => Some(AuditAction::from_str(v).map_err(|_| {
                AppError::validation("action", "invalid_action", "Giá trị action không hợp lệ.")
            })?),
        };
        let target_type = match target_type.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(v) => Some(AuditTargetType::from_str(v).map_err(|_| {
                AppError::validation(
                    "target_type",
                    "invalid_target_type",
                    "Giá trị target_type không hợp lệ.",
                )
            })?),
        };
        let actor_id = match actor_id.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(v) => Some(Uuid::parse_str(v).map_err(|_| {
                AppError::validation("actor_id", "invalid_uuid", "actor_id phải là UUID hợp lệ.")
            })?),
        };
        let target_id = match target_id.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(v) => Some(Uuid::parse_str(v).map_err(|_| {
                AppError::validation(
                    "target_id",
                    "invalid_uuid",
                    "target_id phải là UUID hợp lệ.",
                )
            })?),
        };
        let from = parse_rfc3339_opt("from", from)?;
        let to = parse_rfc3339_opt("to", to)?;
        if let (Some(f), Some(t)) = (from, to) {
            if f > t {
                return Err(AppError::validation(
                    "to",
                    "after_from",
                    "Thời điểm kết thúc phải lớn hơn hoặc bằng thời điểm bắt đầu.",
                ));
            }
        }
        Ok(Self {
            action,
            target_type,
            actor_id,
            target_id,
            from,
            to,
        })
    }
}

#[derive(Debug, Clone)]
pub struct AuditLogRow {
    pub audit: admin_audit_logs::Model,
    pub actor_pid: Uuid,
    pub actor_name: String,
    pub target_display_name: String,
    pub target_exists: bool,
}

fn empty_page(page: &PageParams) -> PageResponse<AuditLogRow> {
    let pq: PaginationQuery = page.to_loco();
    PageResponse {
        page: Vec::new(),
        meta: loco_rs::controller::views::pagination::PagerMeta {
            page: pq.page,
            page_size: pq.page_size,
            total_pages: 0,
            total_items: 0,
        },
    }
}

/// Paginated `REPEATABLE READ READ ONLY` audit log listing with batch actor & live target
/// display resolution.
pub async fn list(
    ctx: &AppContext,
    actor: &Actor,
    filter: AuditLogFilter,
    page: &PageParams,
) -> Result<PageResponse<AuditLogRow>, AppError> {
    if !actor.is_admin() {
        return Err(AppError::Forbidden);
    }

    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;

    let mut select = admin_audit_logs::Entity::find();
    if let Some(action) = filter.action {
        select = select.filter(admin_audit_logs::Column::Action.eq(action.as_str()));
    }
    if let Some(target_type) = filter.target_type {
        select = select.filter(admin_audit_logs::Column::TargetType.eq(target_type.as_str()));
    } else if filter.target_id.is_some() {
        // Keep `(target_type, target_pid, created_at DESC, id DESC)` index usable when filtering
        // only by `target_id`.
        select = select.filter(
            admin_audit_logs::Column::TargetType.is_in(AuditTargetType::ALL.iter().copied()),
        );
    }
    if let Some(actor_pid) = filter.actor_id {
        let Some(actor_row) = users::Entity::find()
            .filter(users::Column::Pid.eq(actor_pid))
            .one(&tx)
            .await?
        else {
            tx.commit().await?;
            return Ok(empty_page(page));
        };
        select = select.filter(admin_audit_logs::Column::ActorUserId.eq(actor_row.id));
    }
    if let Some(target_pid) = filter.target_id {
        select = select.filter(admin_audit_logs::Column::TargetPid.eq(target_pid));
    }
    if let Some(from) = filter.from {
        select = select.filter(admin_audit_logs::Column::CreatedAt.gte(from));
    }
    if let Some(to) = filter.to {
        select = select.filter(admin_audit_logs::Column::CreatedAt.lte(to));
    }

    let select = select
        .order_by_desc(admin_audit_logs::Column::CreatedAt)
        .order_by_desc(admin_audit_logs::Column::Id);

    let fetched = fetch_page(&tx, select, page).await?;
    if fetched.page.is_empty() {
        tx.commit().await?;
        return Ok(PageResponse {
            page: Vec::new(),
            meta: fetched.meta,
        });
    }

    let mut actor_ids: Vec<i64> = fetched.page.iter().map(|r| r.actor_user_id).collect();
    actor_ids.sort_unstable();
    actor_ids.dedup();
    let actors_by_id: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(actor_ids))
        .all(&tx)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let mut user_target_pids = Vec::new();
    let mut event_target_pids = Vec::new();
    let mut reg_target_pids = Vec::new();
    for row in &fetched.page {
        match AuditTargetType::from_str(&row.target_type) {
            Ok(AuditTargetType::User) => user_target_pids.push(row.target_pid),
            Ok(AuditTargetType::Event) => event_target_pids.push(row.target_pid),
            Ok(AuditTargetType::Registration) => reg_target_pids.push(row.target_pid),
            Ok(AuditTargetType::Policy) | Err(_) => {}
        }
    }

    let users_by_pid: HashMap<Uuid, users::Model> = if user_target_pids.is_empty() {
        HashMap::new()
    } else {
        user_target_pids.sort_unstable();
        user_target_pids.dedup();
        users::Entity::find()
            .filter(users::Column::Pid.is_in(user_target_pids))
            .all(&tx)
            .await?
            .into_iter()
            .map(|u| (u.pid, u))
            .collect()
    };

    let events_by_pid: HashMap<Uuid, events::Model> = if event_target_pids.is_empty() {
        HashMap::new()
    } else {
        event_target_pids.sort_unstable();
        event_target_pids.dedup();
        events::Entity::find()
            .filter(events::Column::Pid.is_in(event_target_pids))
            .all(&tx)
            .await?
            .into_iter()
            .map(|e| (e.pid, e))
            .collect()
    };

    let mut reg_display_by_pid: HashMap<Uuid, String> = HashMap::new();
    if !reg_target_pids.is_empty() {
        reg_target_pids.sort_unstable();
        reg_target_pids.dedup();
        let parts = event_participations::Entity::find()
            .filter(event_participations::Column::Pid.is_in(reg_target_pids))
            .all(&tx)
            .await?;

        let mut p_user_ids: Vec<i64> = parts.iter().map(|p| p.user_id).collect();
        p_user_ids.sort_unstable();
        p_user_ids.dedup();
        let p_users: HashMap<i64, String> = if p_user_ids.is_empty() {
            HashMap::new()
        } else {
            users::Entity::find()
                .filter(users::Column::Id.is_in(p_user_ids))
                .all(&tx)
                .await?
                .into_iter()
                .map(|u| (u.id, u.name))
                .collect()
        };

        let mut p_event_ids: Vec<i64> = parts.iter().map(|p| p.event_id).collect();
        p_event_ids.sort_unstable();
        p_event_ids.dedup();
        let p_events: HashMap<i64, String> = if p_event_ids.is_empty() {
            HashMap::new()
        } else {
            events::Entity::find()
                .filter(events::Column::Id.is_in(p_event_ids))
                .all(&tx)
                .await?
                .into_iter()
                .map(|e| (e.id, e.title))
                .collect()
        };

        for p in parts {
            let user_name = p_users.get(&p.user_id).map_or("Người dùng", String::as_str);
            let event_title = p_events.get(&p.event_id).map_or("Sự kiện", String::as_str);
            reg_display_by_pid.insert(p.pid, format!("{user_name} — {event_title}"));
        }
    }

    tx.commit().await?;

    let mut rows = Vec::with_capacity(fetched.page.len());
    for audit in fetched.page {
        let actor_model = actors_by_id
            .get(&audit.actor_user_id)
            .ok_or_else(|| AppError::Internal("admin_audit_logs missing actor user".into()))?;
        let (target_display_name, target_exists) =
            match AuditTargetType::from_str(&audit.target_type) {
                Ok(AuditTargetType::User) => match users_by_pid.get(&audit.target_pid) {
                    Some(u) => (u.name.clone(), true),
                    None => ("Người dùng không còn tồn tại".to_string(), false),
                },
                Ok(AuditTargetType::Event) => match events_by_pid.get(&audit.target_pid) {
                    Some(e) => (e.title.clone(), true),
                    None => {
                        let default_label = if audit.action == "event.draft_deleted" {
                            "Bản nháp đã xóa"
                        } else {
                            "Sự kiện đã xóa"
                        };
                        let fallback = audit
                            .metadata
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or(default_label)
                            .to_string();
                        (fallback, false)
                    }
                },
                Ok(AuditTargetType::Registration) => {
                    match reg_display_by_pid.get(&audit.target_pid) {
                        Some(label) => (label.clone(), true),
                        None => ("Đăng ký không còn tồn tại".to_string(), false),
                    }
                }
                Ok(AuditTargetType::Policy) => (
                    "Chính sách sở hữu email".to_string(),
                    audit.target_pid == EMAIL_OWNERSHIP_POLICY_TARGET_PID,
                ),
                Err(_) => (audit.target_pid.to_string(), false),
            };

        rows.push(AuditLogRow {
            actor_pid: actor_model.pid,
            actor_name: actor_model.name.clone(),
            audit,
            target_display_name,
            target_exists,
        });
    }

    Ok(PageResponse {
        page: rows,
        meta: fetched.meta,
    })
}
