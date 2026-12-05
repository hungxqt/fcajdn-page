//! Domain validation, persistence helpers, cloning, readiness metrics, and 24h reminder summary
//! queries for Pre-Event Lab / Setup Checklists (`P2-F03`).

use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
};

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    FromQueryResult, IntoActiveModel, QueryFilter, QueryOrder, Statement, Value,
};
use serde_json::{json, Value as JsonValue};
use uuid::Uuid;

pub use super::_entities::{
    event_lab_checklist_items, event_lab_checklist_progress, lab_checklist_template_items,
    lab_checklist_templates,
};

impl sea_orm::ActiveModelBehavior for lab_checklist_templates::ActiveModel {}
impl sea_orm::ActiveModelBehavior for lab_checklist_template_items::ActiveModel {}
impl sea_orm::ActiveModelBehavior for event_lab_checklist_items::ActiveModel {}
impl sea_orm::ActiveModelBehavior for event_lab_checklist_progress::ActiveModel {}
use crate::{
    errors::AppError,
    extractors::valid_json::{
        clean_multi_line, clean_single_line, normalize_https_resource_url_patch,
    },
    views::lab_checklists::{ApplyLabTemplateMode, LabChecklistItemInput},
};

pub const MAX_LAB_CHECKLIST_ITEMS: usize = 30;
pub const LAB_TEMPLATE_NAME_MIN_CHARS: usize = 2;
pub const LAB_TEMPLATE_NAME_MAX_CHARS: usize = 120;
pub const LAB_TEMPLATE_DESCRIPTION_MAX_CHARS: usize = 500;
pub const LAB_ITEM_TITLE_MIN_CHARS: usize = 3;
pub const LAB_ITEM_TITLE_MAX_CHARS: usize = 160;
pub const LAB_ITEM_DESCRIPTION_MAX_CHARS: usize = 1000;
pub const LAB_ITEM_RESOURCE_URL_MIN_CHARS: usize = 9;
pub const LAB_ITEM_RESOURCE_URL_MAX_CHARS: usize = 500;
pub const LAB_ITEM_RESOURCE_LABEL_MAX_CHARS: usize = 80;
pub const LAB_ITEM_ESTIMATED_MINUTES_MIN: i16 = 1;
pub const LAB_ITEM_ESTIMATED_MINUTES_MAX: i16 = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LabChecklistCategory {
    AwsAccount,
    CliTools,
    Repository,
    Documentation,
    HardwareNetwork,
    Other,
}

impl LabChecklistCategory {
    pub const ALL: [&'static str; 6] = [
        "aws_account",
        "cli_tools",
        "repository",
        "documentation",
        "hardware_network",
        "other",
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AwsAccount => "aws_account",
            Self::CliTools => "cli_tools",
            Self::Repository => "repository",
            Self::Documentation => "documentation",
            Self::HardwareNetwork => "hardware_network",
            Self::Other => "other",
        }
    }
}

impl FromStr for LabChecklistCategory {
    type Err = ();

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "aws_account" => Ok(Self::AwsAccount),
            "cli_tools" => Ok(Self::CliTools),
            "repository" => Ok(Self::Repository),
            "documentation" => Ok(Self::Documentation),
            "hardware_network" => Ok(Self::HardwareNetwork),
            "other" => Ok(Self::Other),
            _ => Err(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabChecklistStatus {
    Active,
    Archived,
}

impl LabChecklistStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedLabChecklistItem {
    pub id: Option<Uuid>,
    pub title: String,
    pub description: Option<String>,
    pub category: LabChecklistCategory,
    pub resource_url: Option<String>,
    pub resource_label: Option<String>,
    pub estimated_minutes: Option<i16>,
    pub is_required: bool,
    pub display_order: i16,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdminLabReadinessMetrics {
    pub confirmed_attendee_count: i64,
    pub fully_ready_count: i64,
    pub fully_ready_pct: f64,
    pub started_count: i64,
    pub not_started_count: i64,
    pub per_item_completed_counts: HashMap<i64, i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderChecklistCounts {
    pub total_items: usize,
    pub required_items: usize,
    pub completed_items: usize,
    pub completed_required_items: usize,
}

fn push_field_error(
    out: &mut serde_json::Map<String, JsonValue>,
    field: impl Into<String>,
    code: &str,
    message: impl Into<String>,
) {
    let entry = out
        .entry(field.into())
        .or_insert_with(|| JsonValue::Array(Vec::new()));
    if let JsonValue::Array(items) = entry {
        items.push(json!({ "code": code, "message": message.into() }));
    }
}

/// Validate and normalize template name (`2..=120` chars) and optional description (`<= 500` chars).
///
/// # Errors
/// Returns `400 validation_failed` on invalid lengths or control characters.
pub fn validate_template_metadata(
    raw_name: &str,
    raw_description: Option<&str>,
) -> std::result::Result<(String, Option<String>), AppError> {
    let mut errors = serde_json::Map::new();
    let name = match clean_single_line(raw_name) {
        Ok(cleaned) => cleaned,
        Err(_) => {
            push_field_error(
                &mut errors,
                "name",
                "invalid",
                "Template name contains invalid characters.",
            );
            String::new()
        }
    };
    let name_len = name.chars().count();
    if !errors.contains_key("name")
        && !(LAB_TEMPLATE_NAME_MIN_CHARS..=LAB_TEMPLATE_NAME_MAX_CHARS).contains(&name_len)
    {
        push_field_error(
            &mut errors,
            "name",
            "length",
            "Template name must be between 2 and 120 characters.",
        );
    }

    let description = match raw_description {
        Some(raw) => match clean_multi_line(raw) {
            Ok(cleaned) if !cleaned.is_empty() => {
                if cleaned.chars().count() > LAB_TEMPLATE_DESCRIPTION_MAX_CHARS {
                    push_field_error(
                        &mut errors,
                        "description",
                        "length",
                        "Template description must not exceed 500 characters.",
                    );
                }
                Some(cleaned)
            }
            Ok(_) => None,
            Err(_) => {
                push_field_error(
                    &mut errors,
                    "description",
                    "invalid",
                    "Template description contains invalid characters.",
                );
                None
            }
        },
        None => None,
    };

    if errors.is_empty() {
        Ok((name, description))
    } else {
        Err(AppError::ValidationFailed(JsonValue::Object(errors)))
    }
}

/// Validate an optional `https://` resource URL for a checklist item (`<= 500` chars).
///
/// # Errors
/// Returns `400 validation_failed` with field `resource_url`.
pub fn validate_checklist_resource_url(
    raw: Option<String>,
) -> std::result::Result<Option<String>, AppError> {
    match normalize_https_resource_url_patch("resource_url", Some(raw))? {
        Some(Some(normalized)) => {
            let len = normalized.chars().count();
            if !(LAB_ITEM_RESOURCE_URL_MIN_CHARS..=LAB_ITEM_RESOURCE_URL_MAX_CHARS).contains(&len) {
                return Err(AppError::validation(
                    "resource_url",
                    "url",
                    "Resource URL must be a valid https:// URL.",
                ));
            }
            Ok(Some(normalized))
        }
        Some(None) | None => Ok(None),
    }
}

/// Validate a batch of checklist items for an event or reusable template.
///
/// # Errors
/// Returns `400 validation_failed` with indexed `items.{idx}.{field}` errors when invalid.
pub fn validate_checklist_items(
    inputs: &[LabChecklistItemInput],
    require_non_empty: bool,
) -> std::result::Result<Vec<ValidatedLabChecklistItem>, AppError> {
    let mut errors = serde_json::Map::new();
    if require_non_empty && inputs.is_empty() {
        push_field_error(
            &mut errors,
            "items",
            "min_items",
            "Template must contain at least one checklist item.",
        );
    }
    if inputs.len() > MAX_LAB_CHECKLIST_ITEMS {
        push_field_error(
            &mut errors,
            "items",
            "max_items",
            format!("At most {MAX_LAB_CHECKLIST_ITEMS} active lab checklist items are allowed."),
        );
    }

    let mut seen_ids = HashSet::new();
    let mut out = Vec::with_capacity(inputs.len().min(MAX_LAB_CHECKLIST_ITEMS));

    for (idx, item) in inputs.iter().enumerate() {
        if let Some(pid) = item.id {
            if !seen_ids.insert(pid) {
                push_field_error(
                    &mut errors,
                    format!("items.{idx}.id"),
                    "duplicate",
                    "Duplicate checklist item id in payload.",
                );
            }
        }

        let title = match clean_single_line(&item.title) {
            Ok(cleaned) => cleaned,
            Err(_) => {
                push_field_error(
                    &mut errors,
                    format!("items.{idx}.title"),
                    "invalid",
                    "Checklist item title contains invalid characters.",
                );
                String::new()
            }
        };
        let title_len = title.chars().count();
        if !errors.contains_key(&format!("items.{idx}.title"))
            && !(LAB_ITEM_TITLE_MIN_CHARS..=LAB_ITEM_TITLE_MAX_CHARS).contains(&title_len)
        {
            push_field_error(
                &mut errors,
                format!("items.{idx}.title"),
                "length",
                "Checklist item title must be between 3 and 160 characters.",
            );
        }

        let description = match item.description.as_deref() {
            Some(raw) => match clean_multi_line(raw) {
                Ok(cleaned) if !cleaned.is_empty() => {
                    if cleaned.chars().count() > LAB_ITEM_DESCRIPTION_MAX_CHARS {
                        push_field_error(
                            &mut errors,
                            format!("items.{idx}.description"),
                            "length",
                            "Checklist item description must not exceed 1,000 characters.",
                        );
                    }
                    Some(cleaned)
                }
                Ok(_) => None,
                Err(_) => {
                    push_field_error(
                        &mut errors,
                        format!("items.{idx}.description"),
                        "invalid",
                        "Checklist item description contains invalid characters.",
                    );
                    None
                }
            },
            None => None,
        };

        let category = match LabChecklistCategory::from_str(item.category.trim()) {
            Ok(cat) => Some(cat),
            Err(()) => {
                push_field_error(
                    &mut errors,
                    format!("items.{idx}.category"),
                    "invalid",
                    "Category must be one of aws_account, cli_tools, repository, documentation, hardware_network, other.",
                );
                None
            }
        };

        let resource_url = match validate_checklist_resource_url(item.resource_url.clone()) {
            Ok(url) => url,
            Err(AppError::ValidationFailed(val)) => {
                if let Some(arr) = val.get("resource_url").and_then(JsonValue::as_array) {
                    for err_obj in arr {
                        let code = err_obj
                            .get("code")
                            .and_then(JsonValue::as_str)
                            .unwrap_or("url");
                        let msg = err_obj
                            .get("message")
                            .and_then(JsonValue::as_str)
                            .unwrap_or("Resource URL must use https://.");
                        push_field_error(
                            &mut errors,
                            format!("items.{idx}.resource_url"),
                            code,
                            msg,
                        );
                    }
                }
                None
            }
            Err(other) => return Err(other),
        };

        let resource_label = match item.resource_label.as_deref() {
            Some(raw) => match clean_single_line(raw) {
                Ok(cleaned) if !cleaned.is_empty() => {
                    if cleaned.chars().count() > LAB_ITEM_RESOURCE_LABEL_MAX_CHARS {
                        push_field_error(
                            &mut errors,
                            format!("items.{idx}.resource_label"),
                            "length",
                            "Resource label must not exceed 80 characters.",
                        );
                    }
                    Some(cleaned)
                }
                Ok(_) => None,
                Err(_) => {
                    push_field_error(
                        &mut errors,
                        format!("items.{idx}.resource_label"),
                        "invalid",
                        "Resource label contains invalid characters.",
                    );
                    None
                }
            },
            None => None,
        };

        if let Some(mins) = item.estimated_minutes {
            if !(LAB_ITEM_ESTIMATED_MINUTES_MIN..=LAB_ITEM_ESTIMATED_MINUTES_MAX).contains(&mins) {
                push_field_error(
                    &mut errors,
                    format!("items.{idx}.estimated_minutes"),
                    "out_of_range",
                    "Estimated minutes must be between 1 and 240.",
                );
            }
        }

        let display_order = i16::try_from(idx).unwrap_or(i16::MAX);
        if let Some(cat) = category {
            out.push(ValidatedLabChecklistItem {
                id: item.id,
                title,
                description,
                category: cat,
                resource_url,
                resource_label,
                estimated_minutes: item.estimated_minutes,
                is_required: item.is_required,
                display_order,
            });
        }
    }

    if errors.is_empty() {
        Ok(out)
    } else {
        Err(AppError::ValidationFailed(JsonValue::Object(errors)))
    }
}

/// Convert active checklist item count & completed count into percentage rounded to 1 decimal place.
#[must_use]
pub fn percentage_one_decimal(count: i64, denominator: i64) -> f64 {
    if denominator <= 0 || count <= 0 {
        return 0.0;
    }
    ((count as f64) * 1000.0 / (denominator as f64)).round() / 10.0
}

/// Compute aggregate readiness stats (`confirmed_attendee_count`, `fully_ready_count`,
/// `started_count`, `not_started_count`, and per-item completion counts) in one indexed pass.
///
/// # Errors
/// Propagates database errors cleanly.
pub async fn compute_admin_readiness<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    active_items: &[event_lab_checklist_items::Model],
) -> std::result::Result<AdminLabReadinessMetrics, DbErr> {
    #[derive(Debug, FromQueryResult)]
    struct CountRow {
        cnt: i64,
    }
    #[derive(Debug, FromQueryResult)]
    struct SummaryRow {
        started_count: i64,
        fully_ready_count: i64,
    }
    #[derive(Debug, FromQueryResult)]
    struct ItemCountRow {
        item_id: i64,
        completed_count: i64,
    }

    let confirmed_attendee_count = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT COUNT(*)::bigint AS cnt
         FROM event_participations
         WHERE event_id = $1
           AND participation_type = 'attendee'
           AND status = 'registered'",
        [event_id.into()],
    ))
    .one(db)
    .await?
    .map_or(0, |r| r.cnt);

    if active_items.is_empty() || confirmed_attendee_count == 0 {
        return Ok(AdminLabReadinessMetrics {
            confirmed_attendee_count,
            fully_ready_count: 0,
            fully_ready_pct: 0.0,
            started_count: 0,
            not_started_count: confirmed_attendee_count,
            per_item_completed_counts: HashMap::new(),
        });
    }

    let total_items = i64::try_from(active_items.len()).unwrap_or(0);
    let required_items =
        i64::try_from(active_items.iter().filter(|i| i.is_required).count()).unwrap_or(0);

    let summary = SummaryRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           COUNT(*) FILTER (WHERE active_done > 0)::bigint AS started_count,
           COUNT(*) FILTER (
             WHERE ($2::bigint > 0 AND req_done >= $2::bigint)
                OR ($2::bigint = 0 AND $3::bigint > 0 AND active_done >= $3::bigint)
           )::bigint AS fully_ready_count
         FROM (
           SELECT
             ep.user_id,
             COUNT(i.id) AS active_done,
             COUNT(i.id) FILTER (WHERE i.is_required) AS req_done
           FROM event_participations ep
           LEFT JOIN event_lab_checklist_progress p
             ON p.event_id = ep.event_id AND p.user_id = ep.user_id
           LEFT JOIN event_lab_checklist_items i
             ON i.id = p.item_id AND i.event_id = ep.event_id AND i.status = 'active'
           WHERE ep.event_id = $1
             AND ep.participation_type = 'attendee'
             AND ep.status = 'registered'
           GROUP BY ep.user_id
         ) sub",
        [event_id.into(), required_items.into(), total_items.into()],
    ))
    .one(db)
    .await?
    .unwrap_or(SummaryRow {
        started_count: 0,
        fully_ready_count: 0,
    });

    let item_counts = ItemCountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           i.id AS item_id,
           COUNT(ep.user_id)::bigint AS completed_count
         FROM event_lab_checklist_items i
         LEFT JOIN event_lab_checklist_progress p
           ON p.item_id = i.id AND p.event_id = i.event_id
         LEFT JOIN event_participations ep
           ON ep.event_id = i.event_id
          AND ep.user_id = p.user_id
          AND ep.participation_type = 'attendee'
          AND ep.status = 'registered'
         WHERE i.event_id = $1 AND i.status = 'active'
         GROUP BY i.id",
        [event_id.into()],
    ))
    .all(db)
    .await?;

    let per_item_completed_counts = item_counts
        .into_iter()
        .map(|row| (row.item_id, row.completed_count))
        .collect();

    let not_started_count = (confirmed_attendee_count - summary.started_count).max(0);
    let fully_ready_pct =
        percentage_one_decimal(summary.fully_ready_count, confirmed_attendee_count);

    Ok(AdminLabReadinessMetrics {
        confirmed_attendee_count,
        fully_ready_count: summary.fully_ready_count,
        fully_ready_pct,
        started_count: summary.started_count,
        not_started_count,
        per_item_completed_counts,
    })
}

/// Fetch active checklist item counts and a recipient's personal completions for `event_reminder_24h`.
/// Returns `Ok(None)` when the event has zero active lab checklist items.
///
/// # Errors
/// Propagates database errors.
pub async fn load_reminder_checklist_counts<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> std::result::Result<Option<ReminderChecklistCounts>, DbErr> {
    #[derive(Debug, FromQueryResult)]
    struct ReminderRow {
        total_items: i64,
        required_items: i64,
        completed_items: i64,
        completed_required_items: i64,
    }

    let row = ReminderRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           COUNT(i.id)::bigint AS total_items,
           COUNT(i.id) FILTER (WHERE i.is_required)::bigint AS required_items,
           COUNT(p.item_id)::bigint AS completed_items,
           COUNT(p.item_id) FILTER (WHERE i.is_required)::bigint AS completed_required_items
         FROM event_lab_checklist_items i
         LEFT JOIN event_lab_checklist_progress p
           ON p.item_id = i.id AND p.user_id = $2
         WHERE i.event_id = $1 AND i.status = 'active'",
        [event_id.into(), user_id.into()],
    ))
    .one(db)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    if row.total_items <= 0 {
        return Ok(None);
    }

    Ok(Some(ReminderChecklistCounts {
        total_items: usize::try_from(row.total_items).unwrap_or(0),
        required_items: usize::try_from(row.required_items).unwrap_or(0),
        completed_items: usize::try_from(row.completed_items).unwrap_or(0),
        completed_required_items: usize::try_from(row.completed_required_items).unwrap_or(0),
    }))
}

/// Check if `user_id` currently holds a confirmed participation on `event_id`
/// (`attendee/registered`, `speaker/approved`, or `co_speaker/approved`).
///
/// # Errors
/// Propagates database errors.
pub async fn is_confirmed_participant<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> std::result::Result<bool, DbErr> {
    #[derive(Debug, FromQueryResult)]
    struct ExistsRow {
        confirmed: bool,
    }
    let row = ExistsRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT EXISTS (
           SELECT 1
             FROM event_participations ep
            WHERE ep.event_id = $1
              AND ep.user_id = $2
              AND (
                (ep.participation_type = 'attendee' AND ep.status = 'registered')
                OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
              )
         ) AS confirmed",
        [event_id.into(), user_id.into()],
    ))
    .one(db)
    .await?;

    Ok(row.is_some_and(|r| r.confirmed))
}

/// List all active checklist items for `event_id` ordered by `(display_order ASC, id ASC)`.
///
/// # Errors
/// Propagates database errors.
pub async fn list_active_event_items<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> std::result::Result<Vec<event_lab_checklist_items::Model>, DbErr> {
    event_lab_checklist_items::Entity::find()
        .filter(event_lab_checklist_items::Column::EventId.eq(event_id))
        .filter(event_lab_checklist_items::Column::Status.eq(LabChecklistStatus::Active.as_str()))
        .order_by_asc(event_lab_checklist_items::Column::DisplayOrder)
        .order_by_asc(event_lab_checklist_items::Column::Id)
        .all(db)
        .await
}

/// Copy all `active` lab checklist items from `source_event_id` to newly cloned `target_event_id`.
/// Generates fresh `pid`s and excludes `archived` items; never copies participant progress.
///
/// # Errors
/// Propagates database errors so the enclosing clone transaction rolls back atomically.
pub async fn clone_active_for_event(
    tx: &DatabaseTransaction,
    source_event_id: i64,
    target_event_id: i64,
) -> ModelResult<usize> {
    let source_items = list_active_event_items(tx, source_event_id).await?;
    let now = Utc::now().fixed_offset();
    let count = source_items.len();

    for (idx, src) in source_items.into_iter().enumerate() {
        let display_order = i16::try_from(idx).unwrap_or(src.display_order);
        event_lab_checklist_items::ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(target_event_id),
            source_template_id: Set(src.source_template_id),
            title: Set(src.title),
            description: Set(src.description),
            category: Set(src.category),
            resource_url: Set(src.resource_url),
            resource_label: Set(src.resource_label),
            estimated_minutes: Set(src.estimated_minutes),
            is_required: Set(src.is_required),
            display_order: Set(display_order),
            status: Set(LabChecklistStatus::Active.as_str().to_string()),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(tx)
        .await?;
    }

    Ok(count)
}

/// Declaratively sync active checklist items for `event_id` inside `tx`:
/// existing active items matching `id` update in place (preserving attendee progress),
/// omitted previously-active items are archived in place, and new items insert cleanly.
///
/// # Errors
/// Returns `404 lab_checklist_item_not_found` if any supplied `id` is not an active item on `event_id`.
pub async fn sync_event_items_in_tx(
    tx: &DatabaseTransaction,
    event_id: i64,
    validated: &[ValidatedLabChecklistItem],
) -> std::result::Result<usize, AppError> {
    let existing = list_active_event_items(tx, event_id).await?;
    let mut existing_by_pid: HashMap<Uuid, event_lab_checklist_items::Model> =
        existing.into_iter().map(|m| (m.pid, m)).collect();
    let now = Utc::now().fixed_offset();

    for item in validated {
        if let Some(pid) = item.id {
            let model = existing_by_pid
                .remove(&pid)
                .ok_or(AppError::LabChecklistItemNotFound)?;
            let mut active = model.into_active_model();
            active.title = Set(item.title.clone());
            active.description = Set(item.description.clone());
            active.category = Set(item.category.as_str().to_string());
            active.resource_url = Set(item.resource_url.clone());
            active.resource_label = Set(item.resource_label.clone());
            active.estimated_minutes = Set(item.estimated_minutes);
            active.is_required = Set(item.is_required);
            active.display_order = Set(item.display_order);
            active.updated_at = Set(now);
            active.update(tx).await?;
        } else {
            event_lab_checklist_items::ActiveModel {
                pid: Set(Uuid::new_v4()),
                event_id: Set(event_id),
                source_template_id: Set(None),
                title: Set(item.title.clone()),
                description: Set(item.description.clone()),
                category: Set(item.category.as_str().to_string()),
                resource_url: Set(item.resource_url.clone()),
                resource_label: Set(item.resource_label.clone()),
                estimated_minutes: Set(item.estimated_minutes),
                is_required: Set(item.is_required),
                display_order: Set(item.display_order),
                status: Set(LabChecklistStatus::Active.as_str().to_string()),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(tx)
            .await?;
        }
    }

    let archived_count = existing_by_pid.len();
    for omitted in existing_by_pid.into_values() {
        let mut active = omitted.into_active_model();
        active.status = Set(LabChecklistStatus::Archived.as_str().to_string());
        active.updated_at = Set(now);
        active.update(tx).await?;
    }

    Ok(archived_count)
}

/// Apply `template_items` (from `template_id`) to `event_id` inside `tx` in `append` or `replace` mode.
/// Returns the number of previously active items that were archived (`0` for `append`).
///
/// # Errors
/// Returns `400 validation_failed` if appending would exceed `MAX_LAB_CHECKLIST_ITEMS` (30).
pub async fn apply_template_items_in_tx(
    tx: &DatabaseTransaction,
    event_id: i64,
    template_id: i64,
    template_items: &[lab_checklist_template_items::Model],
    mode: ApplyLabTemplateMode,
) -> std::result::Result<(usize, usize), AppError> {
    let existing = list_active_event_items(tx, event_id).await?;
    let now = Utc::now().fixed_offset();

    let (archived_count, start_order) = match mode {
        ApplyLabTemplateMode::Replace => {
            let count = existing.len();
            if count > 0 {
                tx.execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "UPDATE event_lab_checklist_items
                        SET status = 'archived', updated_at = $2
                      WHERE event_id = $1 AND status = 'active'",
                    [event_id.into(), Value::from(now)],
                ))
                .await?;
            }
            (count, 0_i16)
        }
        ApplyLabTemplateMode::Append => {
            if existing.len() + template_items.len() > MAX_LAB_CHECKLIST_ITEMS {
                return Err(AppError::validation(
                    "items",
                    "max_items",
                    &format!(
                        "Event cannot exceed {MAX_LAB_CHECKLIST_ITEMS} active lab checklist items."
                    ),
                ));
            }
            // Normalize existing orders densely when needed so appended items stay within 0..=49.
            let max_existing = existing.iter().map(|i| i.display_order).max();
            let needed_tail = i16::try_from(template_items.len()).unwrap_or(0);
            let next_start = match max_existing {
                None => 0_i16,
                Some(max_ord) if max_ord + needed_tail < 50 => max_ord + 1,
                Some(_) => {
                    for (idx, item) in existing.into_iter().enumerate() {
                        let order = i16::try_from(idx).unwrap_or(item.display_order);
                        if item.display_order != order {
                            let mut active = item.into_active_model();
                            active.display_order = Set(order);
                            active.updated_at = Set(now);
                            active.update(tx).await?;
                        }
                    }
                    let count = list_active_event_items(tx, event_id).await?.len();
                    i16::try_from(count).unwrap_or(0)
                }
            };
            (0_usize, next_start)
        }
    };

    for (idx, tpl_item) in template_items.iter().enumerate() {
        let display_order = start_order + i16::try_from(idx).unwrap_or(0);
        event_lab_checklist_items::ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(event_id),
            source_template_id: Set(Some(template_id)),
            title: Set(tpl_item.title.clone()),
            description: Set(tpl_item.description.clone()),
            category: Set(tpl_item.category.clone()),
            resource_url: Set(tpl_item.resource_url.clone()),
            resource_label: Set(tpl_item.resource_label.clone()),
            estimated_minutes: Set(tpl_item.estimated_minutes),
            is_required: Set(tpl_item.is_required),
            display_order: Set(display_order),
            status: Set(LabChecklistStatus::Active.as_str().to_string()),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(tx)
        .await?;
    }

    let final_active_count = list_active_event_items(tx, event_id).await?.len();
    Ok((final_active_count, archived_count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item() -> LabChecklistItemInput {
        LabChecklistItemInput {
            id: None,
            title: "Install AWS CLI v2".to_string(),
            description: Some("Run `aws --version`".to_string()),
            category: "cli_tools".to_string(),
            resource_url: Some("https://docs.aws.amazon.com/cli".to_string()),
            resource_label: Some("Install guide".to_string()),
            estimated_minutes: Some(15),
            is_required: true,
        }
    }

    #[test]
    fn validates_https_urls_and_rejects_unsafe_schemes() {
        assert!(validate_checklist_items(&[sample_item()], false).is_ok());

        for bad_url in [
            "http://example.com/setup",
            "javascript:alert(1)",
            "data:text/html,<script>",
            "ftp://files.example.com",
            "not a url with spaces",
        ] {
            let mut item = sample_item();
            item.resource_url = Some(bad_url.to_string());
            let err = validate_checklist_items(&[item], false).unwrap_err();
            assert_eq!(err.code(), "validation_failed", "bad_url={bad_url}");
        }
    }

    #[test]
    fn validates_category_bounds_and_item_cap() {
        let mut bad_cat = sample_item();
        bad_cat.category = "invalid_cat".to_string();
        assert_eq!(
            validate_checklist_items(&[bad_cat], false)
                .unwrap_err()
                .code(),
            "validation_failed"
        );

        let mut zero_mins = sample_item();
        zero_mins.estimated_minutes = Some(0);
        assert_eq!(
            validate_checklist_items(&[zero_mins], false)
                .unwrap_err()
                .code(),
            "validation_failed"
        );

        let mut over_mins = sample_item();
        over_mins.estimated_minutes = Some(241);
        assert_eq!(
            validate_checklist_items(&[over_mins], false)
                .unwrap_err()
                .code(),
            "validation_failed"
        );

        let too_many: Vec<LabChecklistItemInput> = (0..=MAX_LAB_CHECKLIST_ITEMS)
            .map(|_| sample_item())
            .collect();
        assert_eq!(
            validate_checklist_items(&too_many, false)
                .unwrap_err()
                .code(),
            "validation_failed"
        );

        assert_eq!(
            validate_checklist_items(&[], true).unwrap_err().code(),
            "validation_failed"
        );
        assert!(validate_checklist_items(&[], false).is_ok());
    }

    #[test]
    fn percentage_rounding_handles_zero_and_normal_denominators() {
        assert!((percentage_one_decimal(0, 0) - 0.0).abs() < 1e-6);
        assert!((percentage_one_decimal(3, 0) - 0.0).abs() < 1e-6);
        assert!((percentage_one_decimal(1, 3) - 33.3).abs() < 1e-6);
        assert!((percentage_one_decimal(2, 3) - 66.7).abs() < 1e-6);
        assert!((percentage_one_decimal(4, 4) - 100.0).abs() < 1e-6);
    }
}
