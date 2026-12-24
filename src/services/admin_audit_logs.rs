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
    sea_query::Expr, AccessMode, ColumnTrait, EntityTrait, IsolationLevel, QueryFilter, QueryOrder,
    TransactionTrait,
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    authz::Actor,
    errors::AppError,
    extractors::listing::{
        reject_cursor_with_explicit_page, CursorScope, PageParams, TimeIdCursor,
    },
    models::{
        _entities::{
            admin_audit_logs, contribution_rules, event_participations,
            event_volunteer_assignments, event_volunteer_roles, events, speaker_submissions,
            sponsors, users,
        },
        admin_audit_logs::{
            AuditAction, AuditTargetType, EMAIL_OWNERSHIP_POLICY_TARGET_PID,
            REALTIME_FEATURE_FLAGS_TARGET_PID,
        },
    },
    services::{contributions, contributions::ContributionKind, fetch_cursor_page, fetch_page},
    views::common::{CursorPageMeta, ListMeta},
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
                "The timestamp must use valid RFC 3339 format.",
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
                AppError::validation("action", "invalid_action", "The action value is invalid.")
            })?),
        };
        let target_type = match target_type.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(v) => Some(AuditTargetType::from_str(v).map_err(|_| {
                AppError::validation(
                    "target_type",
                    "invalid_target_type",
                    "The target_type value is invalid.",
                )
            })?),
        };
        let actor_id = match actor_id.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(v) => Some(Uuid::parse_str(v).map_err(|_| {
                AppError::validation("actor_id", "invalid_uuid", "actor_id must be a valid UUID.")
            })?),
        };
        let target_id = match target_id.map(str::trim).filter(|s| !s.is_empty()) {
            None => None,
            Some(v) => Some(Uuid::parse_str(v).map_err(|_| {
                AppError::validation(
                    "target_id",
                    "invalid_uuid",
                    "target_id must be a valid UUID.",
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
                    "The end time must be greater than or equal to the start time.",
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

fn encode_audit_cursor(row: &admin_audit_logs::Model) -> Option<String> {
    Some(
        TimeIdCursor {
            scope: CursorScope::AuditCreatedAt,
            timestamp: row.created_at.to_utc(),
            id: row.id,
        }
        .encode(),
    )
}

/// Actions of the contribution ledger (`contribution.*`, `contribution_rule.*`), visible only to
/// holders of a `contributions.*` capability (R3-3). `policy.feature_switch_updated` stays visible
/// to every admin.
fn is_contribution_action(action: &str) -> bool {
    action.starts_with("contribution.") || action.starts_with("contribution_rule.")
}

/// Offset or keyset page of [`AuditLogRow`] (`API-102`).
pub struct AuditLogCursorPage {
    pub rows: Vec<AuditLogRow>,
    pub meta: ListMeta,
    pub next_cursor: Option<String>,
}

/// Paginated `REPEATABLE READ READ ONLY` audit log listing with batch actor & live target
/// display resolution (offset mode).
pub async fn list(
    ctx: &AppContext,
    actor: &Actor,
    filter: AuditLogFilter,
    page: &PageParams,
) -> Result<PageResponse<AuditLogRow>, AppError> {
    let res = list_with_cursor(ctx, actor, filter, page, None).await?;
    let meta = match res.meta {
        ListMeta::Page(m) => loco_rs::controller::views::pagination::PagerMeta {
            page: m.page,
            page_size: m.page_size,
            total_pages: m.total_pages,
            total_items: m.total_items,
        },
        ListMeta::Cursor(c) => loco_rs::controller::views::pagination::PagerMeta {
            page: page.page,
            page_size: c.page_size,
            total_pages: 0,
            total_items: 0,
        },
    };
    Ok(PageResponse {
        page: res.rows,
        meta,
    })
}

/// `GET /api/v1/admin/audit-logs` (`API-102`) supporting optional keyset `cursor` (skipping `COUNT(*)`).
pub async fn list_with_cursor(
    ctx: &AppContext,
    actor: &Actor,
    filter: AuditLogFilter,
    page: &PageParams,
    cursor: Option<&str>,
) -> Result<AuditLogCursorPage, AppError> {
    if !actor.is_admin() {
        return Err(AppError::Forbidden);
    }
    let trimmed_cursor = cursor.map(str::trim).filter(|s| !s.is_empty());
    reject_cursor_with_explicit_page(trimmed_cursor, page.page)?;
    let decoded_cursor = match trimmed_cursor {
        Some(raw) => Some(TimeIdCursor::decode(raw, CursorScope::AuditCreatedAt)?),
        None => None,
    };

    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;

    let mut select = admin_audit_logs::Entity::find();
    // R3-3: contribution rows carry internal reasons, so only capability holders see them, in the
    // page and in the counts, also when the request names such an action.
    if !contributions::access::holds_any_in_tx(&tx, actor.id).await? {
        select = select.filter(
            admin_audit_logs::Column::Action.is_not_in(
                AuditAction::ALL
                    .iter()
                    .copied()
                    .filter(|a| is_contribution_action(a)),
            ),
        );
    }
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
            let meta = if decoded_cursor.is_some() {
                ListMeta::Cursor(CursorPageMeta {
                    page_size: page.page_size,
                    has_more: false,
                })
            } else {
                ListMeta::from(empty_page(page).meta)
            };
            return Ok(AuditLogCursorPage {
                rows: Vec::new(),
                meta,
                next_cursor: None,
            });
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
    if let Some(cur) = decoded_cursor {
        select = select.filter(Expr::cust_with_values(
            r#"("admin_audit_logs"."created_at", "admin_audit_logs"."id") < ($1, $2)"#,
            [
                sea_orm::Value::from(cur.timestamp.fixed_offset()),
                sea_orm::Value::from(cur.id),
            ],
        ));
    }

    let select = select
        .order_by_desc(admin_audit_logs::Column::CreatedAt)
        .order_by_desc(admin_audit_logs::Column::Id);

    let (fetched_rows, meta, next_cursor) = if decoded_cursor.is_some() {
        let (rows, cmeta, next_cursor) =
            fetch_cursor_page(&tx, select, page.page_size, encode_audit_cursor).await?;
        (rows, ListMeta::Cursor(cmeta), next_cursor)
    } else {
        let fetched = fetch_page(&tx, select, page).await?;
        let seen = page
            .page
            .saturating_sub(1)
            .saturating_mul(page.page_size)
            .saturating_add(u64::try_from(fetched.page.len()).unwrap_or(0));
        let next_cursor = if seen < fetched.meta.total_items {
            fetched.page.last().and_then(encode_audit_cursor)
        } else {
            None
        };
        (fetched.page, ListMeta::from(fetched.meta), next_cursor)
    };

    if fetched_rows.is_empty() {
        tx.commit().await?;
        return Ok(AuditLogCursorPage {
            rows: Vec::new(),
            meta,
            next_cursor,
        });
    }

    let mut actor_ids: Vec<i64> = fetched_rows.iter().map(|r| r.actor_user_id).collect();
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
    let mut sub_target_pids = Vec::new();
    let mut sponsor_target_pids = Vec::new();
    let mut vol_role_target_pids = Vec::new();
    let mut vol_assign_target_pids = Vec::new();
    let mut rule_target_pids = Vec::new();
    for row in &fetched_rows {
        match AuditTargetType::from_str(&row.target_type) {
            Ok(AuditTargetType::User | AuditTargetType::ContributionMember) => {
                user_target_pids.push(row.target_pid);
            }
            Ok(AuditTargetType::ContributionRule) => rule_target_pids.push(row.target_pid),
            Ok(AuditTargetType::Event) => event_target_pids.push(row.target_pid),
            Ok(AuditTargetType::Registration) => reg_target_pids.push(row.target_pid),
            Ok(AuditTargetType::SpeakerSubmission) => sub_target_pids.push(row.target_pid),
            Ok(AuditTargetType::Sponsor) => sponsor_target_pids.push(row.target_pid),
            Ok(AuditTargetType::VolunteerRole) => vol_role_target_pids.push(row.target_pid),
            Ok(AuditTargetType::VolunteerAssignment) => vol_assign_target_pids.push(row.target_pid),
            Ok(
                AuditTargetType::Policy
                | AuditTargetType::EventSeries
                | AuditTargetType::TopicRequest
                | AuditTargetType::LuckyDraw
                | AuditTargetType::EventPhoto
                | AuditTargetType::LabChecklistTemplate
                | AuditTargetType::EventPoll
                | AuditTargetType::ReferralCode
                | AuditTargetType::PrepTemplate
                | AuditTargetType::ChatopsEndpoint
                | AuditTargetType::CommunityResource,
            )
            | Err(_) => {}
        }
    }

    let vol_roles_by_pid: HashMap<Uuid, event_volunteer_roles::Model> =
        if vol_role_target_pids.is_empty() {
            HashMap::new()
        } else {
            vol_role_target_pids.sort_unstable();
            vol_role_target_pids.dedup();
            event_volunteer_roles::Entity::find()
                .filter(event_volunteer_roles::Column::Pid.is_in(vol_role_target_pids))
                .all(&tx)
                .await?
                .into_iter()
                .map(|r| (r.pid, r))
                .collect()
        };

    let mut vol_assign_display_by_pid: HashMap<Uuid, String> = HashMap::new();
    if !vol_assign_target_pids.is_empty() {
        vol_assign_target_pids.sort_unstable();
        vol_assign_target_pids.dedup();
        let assigns = event_volunteer_assignments::Entity::find()
            .filter(event_volunteer_assignments::Column::Pid.is_in(vol_assign_target_pids))
            .all(&tx)
            .await?;

        let mut v_user_ids: Vec<i64> = assigns.iter().map(|a| a.user_id).collect();
        v_user_ids.sort_unstable();
        v_user_ids.dedup();
        let v_users: HashMap<i64, String> = if v_user_ids.is_empty() {
            HashMap::new()
        } else {
            users::Entity::find()
                .filter(users::Column::Id.is_in(v_user_ids))
                .all(&tx)
                .await?
                .into_iter()
                .map(|u| (u.id, u.name))
                .collect()
        };

        let mut v_role_ids: Vec<i64> = assigns.iter().map(|a| a.role_id).collect();
        v_role_ids.sort_unstable();
        v_role_ids.dedup();
        let v_roles: HashMap<i64, String> = if v_role_ids.is_empty() {
            HashMap::new()
        } else {
            event_volunteer_roles::Entity::find()
                .filter(event_volunteer_roles::Column::Id.is_in(v_role_ids))
                .all(&tx)
                .await?
                .into_iter()
                .map(|r| (r.id, r.title))
                .collect()
        };

        for a in assigns {
            let user_name = v_users.get(&a.user_id).map_or("Volunteer", String::as_str);
            let role_title = v_roles.get(&a.role_id).map_or("Role", String::as_str);
            vol_assign_display_by_pid.insert(a.pid, format!("{user_name} — {role_title}"));
        }
    }

    let sponsors_by_pid: HashMap<Uuid, sponsors::Model> = if sponsor_target_pids.is_empty() {
        HashMap::new()
    } else {
        sponsor_target_pids.sort_unstable();
        sponsor_target_pids.dedup();
        sponsors::Entity::find()
            .filter(sponsors::Column::Pid.is_in(sponsor_target_pids))
            .all(&tx)
            .await?
            .into_iter()
            .map(|s| (s.pid, s))
            .collect()
    };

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
            let user_name = p_users.get(&p.user_id).map_or("User", String::as_str);
            let event_title = p_events.get(&p.event_id).map_or("Event", String::as_str);
            reg_display_by_pid.insert(p.pid, format!("{user_name} — {event_title}"));
        }
    }

    let mut sub_display_by_pid: HashMap<Uuid, String> = HashMap::new();
    if !sub_target_pids.is_empty() {
        sub_target_pids.sort_unstable();
        sub_target_pids.dedup();
        let subs = speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::Pid.is_in(sub_target_pids))
            .all(&tx)
            .await?;
        let s_part_ids: Vec<i64> = subs.iter().map(|s| s.participation_id).collect();
        let s_parts: HashMap<i64, event_participations::Model> = if s_part_ids.is_empty() {
            HashMap::new()
        } else {
            event_participations::Entity::find()
                .filter(event_participations::Column::Id.is_in(s_part_ids))
                .all(&tx)
                .await?
                .into_iter()
                .map(|p| (p.id, p))
                .collect()
        };
        let mut s_user_ids: Vec<i64> = s_parts.values().map(|p| p.user_id).collect();
        s_user_ids.sort_unstable();
        s_user_ids.dedup();
        let s_users: HashMap<i64, String> = if s_user_ids.is_empty() {
            HashMap::new()
        } else {
            users::Entity::find()
                .filter(users::Column::Id.is_in(s_user_ids))
                .all(&tx)
                .await?
                .into_iter()
                .map(|u| (u.id, u.name))
                .collect()
        };
        for s in subs {
            let user_name = s_parts
                .get(&s.participation_id)
                .and_then(|p| s_users.get(&p.user_id))
                .map_or("Speaker", String::as_str);
            sub_display_by_pid.insert(s.pid, format!("{user_name} — {}", s.topic_title));
        }
    }

    let rule_kinds_by_pid: HashMap<Uuid, String> = if rule_target_pids.is_empty() {
        HashMap::new()
    } else {
        rule_target_pids.sort_unstable();
        rule_target_pids.dedup();
        contribution_rules::Entity::find()
            .filter(contribution_rules::Column::Pid.is_in(rule_target_pids))
            .all(&tx)
            .await?
            .into_iter()
            .map(|r| (r.pid, r.kind))
            .collect()
    };

    tx.commit().await?;

    let mut rows = Vec::with_capacity(fetched_rows.len());
    for audit in fetched_rows {
        let actor_model = actors_by_id
            .get(&audit.actor_user_id)
            .ok_or_else(|| AppError::Internal("admin_audit_logs missing actor user".into()))?;
        let (target_display_name, target_exists) =
            match AuditTargetType::from_str(&audit.target_type) {
                Ok(AuditTargetType::User) => match users_by_pid.get(&audit.target_pid) {
                    Some(u) => (u.name.clone(), true),
                    None => ("User no longer exists".to_string(), false),
                },
                Ok(AuditTargetType::Event) => match events_by_pid.get(&audit.target_pid) {
                    Some(e) => (e.title.clone(), true),
                    None => {
                        let default_label = if audit.action == "event.draft_deleted" {
                            "Deleted draft"
                        } else {
                            "Deleted event"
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
                        None => ("Registration no longer exists".to_string(), false),
                    }
                }
                Ok(AuditTargetType::SpeakerSubmission) => {
                    match sub_display_by_pid.get(&audit.target_pid) {
                        Some(label) => (label.clone(), true),
                        None => ("Speaker proposal no longer exists".to_string(), false),
                    }
                }
                Ok(AuditTargetType::Policy) => {
                    if audit.target_pid == REALTIME_FEATURE_FLAGS_TARGET_PID {
                        ("Realtime feature flags".to_string(), true)
                    } else {
                        (
                            "Email ownership policy".to_string(),
                            audit.target_pid == EMAIL_OWNERSHIP_POLICY_TARGET_PID,
                        )
                    }
                }
                Ok(AuditTargetType::EventSeries) => (
                    audit
                        .metadata
                        .get("title")
                        .or_else(|| audit.metadata.get("slug"))
                        .and_then(Value::as_str)
                        .unwrap_or("Event series")
                        .to_string(),
                    true,
                ),
                Ok(AuditTargetType::TopicRequest) => (
                    audit
                        .metadata
                        .get("to_status")
                        .and_then(Value::as_str)
                        .map_or_else(
                            || "Topic request".to_string(),
                            |st| format!("Topic request ({st})"),
                        ),
                    true,
                ),
                Ok(AuditTargetType::LuckyDraw) => {
                    let base = audit
                        .metadata
                        .get("prize_title")
                        .and_then(Value::as_str)
                        .unwrap_or("Lucky draw");
                    let label = audit
                        .metadata
                        .get("round_number")
                        .and_then(Value::as_i64)
                        .map_or_else(
                            || base.to_string(),
                            |round| format!("{base} · Round #{round}"),
                        );
                    (label, true)
                }
                Ok(AuditTargetType::EventPhoto) => {
                    (format!("Event photo ({})", audit.target_pid), false)
                }
                Ok(AuditTargetType::LabChecklistTemplate) => (
                    format!("Lab checklist template ({})", audit.target_pid),
                    true,
                ),
                Ok(AuditTargetType::EventPoll) => (
                    audit
                        .metadata
                        .get("poll_kind")
                        .and_then(Value::as_str)
                        .map_or_else(
                            || "Event poll".to_string(),
                            |kind| format!("Event poll ({kind})"),
                        ),
                    true,
                ),
                Ok(AuditTargetType::ReferralCode) => (
                    audit
                        .metadata
                        .get("code")
                        .and_then(Value::as_str)
                        .map_or_else(
                            || "Referral code".to_string(),
                            |code| format!("Referral code ({code})"),
                        ),
                    true,
                ),
                Ok(AuditTargetType::PrepTemplate) => (
                    format!("Prep checklist template ({})", audit.target_pid),
                    true,
                ),
                Ok(AuditTargetType::Sponsor) => match sponsors_by_pid.get(&audit.target_pid) {
                    Some(s) => (s.name.clone(), true),
                    None => (
                        audit
                            .metadata
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Sponsor")
                            .to_string(),
                        false,
                    ),
                },
                Ok(AuditTargetType::ChatopsEndpoint) => (
                    audit
                        .metadata
                        .get("provider")
                        .and_then(Value::as_str)
                        .map_or_else(
                            || "ChatOps endpoint".to_string(),
                            |provider| format!("ChatOps endpoint ({provider})"),
                        ),
                    true,
                ),
                Ok(AuditTargetType::VolunteerRole) => match vol_roles_by_pid.get(&audit.target_pid)
                {
                    Some(r) => (r.title.clone(), true),
                    None => (
                        audit
                            .metadata
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("Volunteer role no longer exists")
                            .to_string(),
                        false,
                    ),
                },
                Ok(AuditTargetType::VolunteerAssignment) => {
                    match vol_assign_display_by_pid.get(&audit.target_pid) {
                        Some(label) => (label.clone(), true),
                        None => ("Volunteer assignment no longer exists".to_string(), false),
                    }
                }
                Ok(AuditTargetType::CommunityResource) => (
                    audit
                        .metadata
                        .get("title")
                        .or_else(|| audit.metadata.get("outcome_status"))
                        .and_then(Value::as_str)
                        .map_or_else(
                            || "Community resource".to_string(),
                            |s| format!("Community resource ({s})"),
                        ),
                    true,
                ),
                Ok(AuditTargetType::ContributionMember) => {
                    match users_by_pid.get(&audit.target_pid) {
                        Some(u) => (u.name.clone(), true),
                        None => ("Member no longer exists".to_string(), false),
                    }
                }
                Ok(AuditTargetType::ContributionRule) => {
                    match rule_kinds_by_pid.get(&audit.target_pid) {
                        Some(kind) => (
                            ContributionKind::parse(kind).map_or_else(
                                || format!("Contribution rule ({kind})"),
                                |k| format!("Contribution rule ({})", k.label()),
                            ),
                            true,
                        ),
                        None => ("Contribution rule".to_string(), false),
                    }
                }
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

    Ok(AuditLogCursorPage {
        rows,
        meta,
        next_cursor,
    })
}
