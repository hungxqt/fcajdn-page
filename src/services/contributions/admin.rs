//! Admin contribution operations (ADR-057, design 4.7; R3-4, R3-5 and R3-11 of the plan).
//!
//! Every write runs in one `begin_locking_tx` (READ COMMITTED, `lock_timeout` 3 s) in the global
//! lock order of SYSTEM_DESIGN 5.6, events before users (R3-4):
//!
//! 1. validate the input and compute the canonical `request_hash`;
//! 2. read the entry, source, event or members without locks;
//! 3. lock the events the rows will name `FOR KEY SHARE` in id order ([`EventLocks`]);
//! 4. lock the actor and every affected member `FOR SHARE` in one ascending-id query;
//! 5. lock the actor's grants `FOR SHARE` and require the capability;
//! 6. idempotency pre-check (a replay returns the stored result, needs no proof, writes nothing);
//! 7. step-up (`admin_security_action`), for new operations only;
//! 8. self check (`contribution_self_adjustment_forbidden`);
//! 9. evidence rows `FOR UPDATE` in id order with the R3-5 re-check;
//! 10. the ledger lock, the idempotency re-check, then the plan (sources are read after the lock);
//! 11. the no-negative check on the net result, then the operation row, evidence, ledger rows and
//!     one audit row; commit; publish.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Duration, FixedOffset, TimeZone, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, Statement, Value,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use validator::Validate;

use super::{
    access::{self, Capability},
    evidence, evidence_sources,
    idempotency::{self, Replay},
    locks::EventLocks,
    realtime as contribution_realtime, reconcile,
    rules::{self, RuleTimeline, RuleVersion},
    ContributionChangeSet, ContributionKind, EntryType, Origin, SourceType, SystemReason,
};
use crate::{
    authz::policies,
    errors::AppError,
    models::{
        _entities::{contribution_entries, users},
        admin_audit_logs::{self, AuditPayload, ContributionTierChange},
        contribution_entries::{member_total, NewEntry},
        contribution_ledger_state,
        sponsors::normalize_public_https_url_with_limit,
    },
    services::{
        begin_locking_tx, realtime,
        step_up::{self, StepUpAction},
    },
    settings::AppSettings,
    views::{
        common::rfc3339,
        contributions::{
            AdminContributionBulkAwardResultView, AdminContributionBulkPreviewMemberView,
            AdminContributionBulkPreviewView, AdminContributionBulkTotalsView,
            AdminContributionEntryRefView, AdminContributionOperationResultView,
            AdminContributionRescoreFallbackView, AdminContributionRescorePreviewView,
            AdminContributionRescoreResultView, AdminContributionRescoreRowView,
            AdminContributionUserRefView,
        },
    },
};

/// Largest evidence URL (design 5.2).
const EVIDENCE_URL_MAX: usize = 2048;
/// Evidence items per operation.
const EVIDENCE_MAX_ITEMS: usize = 3;
/// Bulk award members per request.
const BULK_MAX_MEMBERS: usize = 500;

// ---------------------------------------------------------------------------------------------
// Request bodies (raw) and the caller
// ---------------------------------------------------------------------------------------------

/// One evidence item: exactly one of `evidence_id` (a pending upload of the actor) or `url`.
#[derive(Debug, Clone, Default, Deserialize, Validate)]
pub struct EvidenceItemBody {
    pub evidence_id: Option<String>,
    pub url: Option<String>,
}

/// Record contribution, add or deduct (`POST .../members/{member_id}/entries`) and replace
/// (`POST .../entries/{entry_id}/replace`, R3-11).
#[derive(Debug, Clone, Default, Deserialize, Validate)]
pub struct EntryBody {
    pub entry_type: Option<String>,
    pub kind: Option<String>,
    pub points: Option<i64>,
    pub contributed_at: Option<String>,
    pub event_id: Option<String>,
    pub public_description: Option<String>,
    pub internal_reason: Option<String>,
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceItemBody>,
}

/// `POST .../entries/{entry_id}/reverse`.
#[derive(Debug, Clone, Default, Deserialize, Validate)]
pub struct ReverseBody {
    pub internal_reason: Option<String>,
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceItemBody>,
}

/// `POST .../members/{member_id}/credit-source`.
#[derive(Debug, Clone, Default, Deserialize, Validate)]
pub struct CreditSourceBody {
    pub source_type: Option<String>,
    pub source_id: Option<String>,
    pub internal_reason: Option<String>,
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceItemBody>,
}

/// `POST .../events/{event_id}/bulk-preview` and `bulk-award`.
#[derive(Debug, Clone, Default, Deserialize, Validate)]
pub struct BulkBody {
    pub kind: Option<String>,
    pub points: Option<i64>,
    #[serde(default)]
    pub member_ids: Vec<String>,
    pub public_description: Option<String>,
    pub preview_hash: Option<String>,
    pub internal_reason: Option<String>,
    pub idempotency_key: Option<String>,
    #[serde(default)]
    pub evidence: Vec<EvidenceItemBody>,
}

/// `POST .../rules`.
#[derive(Debug, Clone, Default, Deserialize, Validate)]
pub struct RuleBody {
    pub kind: Option<String>,
    pub points: Option<i64>,
    pub enabled: Option<bool>,
    pub effective_from: Option<String>,
    pub internal_reason: Option<String>,
    pub idempotency_key: Option<String>,
}

/// `POST .../rescore/preview` and `POST .../rescore`.
#[derive(Debug, Clone, Default, Deserialize, Validate)]
pub struct RescoreBody {
    pub kind: Option<String>,
    pub effective_from: Option<String>,
    pub points: Option<i64>,
    pub enabled: Option<bool>,
    pub preview_hash: Option<String>,
    pub internal_reason: Option<String>,
    pub idempotency_key: Option<String>,
}

/// The admin making a write, from `RequireAdmin`.
#[derive(Debug, Clone, Copy)]
pub struct WriteActor<'a> {
    pub user_id: i64,
    pub token_version: i32,
    pub session_id: i64,
    pub step_up_token: Option<&'a str>,
}

/// A write's response body, and whether it is a replay (`Idempotency-Replayed: true`).
#[derive(Debug, Clone, PartialEq)]
pub struct WriteOutcome {
    pub result: serde_json::Value,
    pub replayed: bool,
}

// ---------------------------------------------------------------------------------------------
// Validation (design 5.2)
// ---------------------------------------------------------------------------------------------

fn min_contribution_time() -> DateTime<FixedOffset> {
    FixedOffset::east_opt(7 * 3600)
        .and_then(|tz| tz.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).single())
        .unwrap_or_else(|| Utc::now().fixed_offset())
}

fn now() -> DateTime<FixedOffset> {
    Utc::now().fixed_offset()
}

fn parse_reason(raw: Option<&str>) -> Result<String, AppError> {
    let text = raw.map(str::trim).unwrap_or("");
    if (5..=1000).contains(&text.chars().count()) {
        Ok(text.to_string())
    } else {
        Err(AppError::validation(
            "internal_reason",
            "length",
            "The internal reason must be 5 to 1000 characters.",
        ))
    }
}

fn parse_public_description(raw: Option<&str>, required: bool) -> Result<Option<String>, AppError> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        if required {
            return Err(AppError::validation(
                "public_description",
                "length",
                "A public description of 1 to 280 characters is required.",
            ));
        }
        return Ok(None);
    };
    if text.chars().count() > 280 {
        return Err(AppError::validation(
            "public_description",
            "length",
            "The public description must be at most 280 characters.",
        ));
    }
    if text.chars().any(char::is_control) {
        return Err(AppError::validation(
            "public_description",
            "invalid",
            "The public description must be plain text without control characters.",
        ));
    }
    Ok(Some(text.to_string()))
}

fn parse_time(field: &'static str, raw: Option<&str>) -> Result<DateTime<FixedOffset>, AppError> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(AppError::validation(
            field,
            "required",
            "An RFC 3339 timestamp is required.",
        ));
    };
    DateTime::parse_from_rfc3339(raw).map_err(|_| {
        AppError::validation(
            field,
            "invalid_datetime",
            "The timestamp must use valid RFC 3339 format.",
        )
    })
}

fn parse_pid(raw: &str, not_found: fn() -> AppError) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| not_found())
}

fn out_of_range(field: &'static str, message: &str) -> AppError {
    AppError::validation(field, "out_of_range", message)
}

/// Evidence of a write, in canonical form: file ids de-duplicated and sorted, URLs normalized.
#[derive(Debug, Clone, Default, Serialize)]
struct EvidenceInput {
    file_ids: Vec<Uuid>,
    urls: Vec<String>,
}

impl EvidenceInput {
    fn count(&self) -> usize {
        self.file_ids.len() + self.urls.len()
    }
}

fn parse_evidence(items: &[EvidenceItemBody]) -> Result<EvidenceInput, AppError> {
    let mut files = Vec::new();
    let mut urls: Vec<String> = Vec::new();
    for item in items {
        let id = item
            .evidence_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let url = item.url.as_deref().map(str::trim).filter(|s| !s.is_empty());
        match (id, url) {
            (Some(id), None) => {
                files.push(Uuid::parse_str(id).map_err(|_| AppError::EvidenceNotFound)?);
            }
            (None, Some(url)) => {
                let normalized = normalize_public_https_url_with_limit(
                    "evidence.url",
                    Some(url.to_string()),
                    EVIDENCE_URL_MAX,
                )?
                .ok_or_else(|| {
                    AppError::validation("evidence.url", "required", "The URL is required.")
                })?;
                if !urls.contains(&normalized) {
                    urls.push(normalized);
                }
            }
            _ => {
                return Err(AppError::validation(
                    "evidence",
                    "invalid",
                    "Each evidence item needs exactly one of evidence_id or url.",
                ))
            }
        }
    }
    let evidence = EvidenceInput {
        file_ids: idempotency::dedup_sorted(files),
        urls,
    };
    if evidence.count() > EVIDENCE_MAX_ITEMS {
        return Err(AppError::validation(
            "evidence",
            "length",
            "At most 3 evidence items are allowed.",
        ));
    }
    Ok(evidence)
}

fn parse_points(raw: Option<i64>, min: i64, max: i64) -> Result<i32, AppError> {
    let Some(points) = raw else {
        return Err(AppError::validation(
            "points",
            "required",
            "Points are required.",
        ));
    };
    if points < min || points > max || points == 0 {
        return Err(out_of_range(
            "points",
            &format!("Points must be between {min} and {max} and not 0."),
        ));
    }
    i32::try_from(points).map_err(|_| out_of_range("points", "Points are out of range."))
}

fn manual_kind(raw: Option<&str>) -> Result<ContributionKind, AppError> {
    let raw = raw.map(str::trim).unwrap_or("");
    let Some(kind) = ContributionKind::parse(raw) else {
        return Err(AppError::validation(
            "kind",
            "invalid",
            "Unknown contribution kind.",
        ));
    };
    match kind {
        ContributionKind::OrganizerDuty | ContributionKind::SpecialContribution => Ok(kind),
        other => Err(AppError::ContributionKindNotAllowed {
            kind: other.as_str(),
        }),
    }
}

/// The new row of a record or replace request, after validation.
#[derive(Debug, Clone, Serialize)]
struct ManualRow {
    entry_type: &'static str,
    kind: &'static str,
    points: Option<i32>,
    contributed_at: String,
    event_id: Option<Uuid>,
    public_description: Option<String>,
    #[serde(skip)]
    kind_enum: ContributionKind,
    #[serde(skip)]
    at: DateTime<FixedOffset>,
}

impl ManualRow {
    fn is_award(&self) -> bool {
        self.entry_type == EntryType::Award.as_str()
    }
}

fn parse_manual_row(body: &EntryBody) -> Result<ManualRow, AppError> {
    let entry_type = match body.entry_type.as_deref().map(str::trim) {
        Some("award") => EntryType::Award,
        Some("adjustment") => EntryType::Adjustment,
        _ => {
            return Err(AppError::validation(
                "entry_type",
                "invalid",
                "entry_type must be award or adjustment.",
            ))
        }
    };
    let (kind, points) = if entry_type == EntryType::Award {
        let kind = manual_kind(body.kind.as_deref())?;
        let points = if kind == ContributionKind::SpecialContribution {
            Some(parse_points(body.points, 1, 1000)?)
        } else {
            if body.points.is_some() {
                return Err(AppError::validation(
                    "points",
                    "not_allowed",
                    "Organizer duty uses the points of its rule.",
                ));
            }
            None
        };
        (kind, points)
    } else {
        match body.kind.as_deref().map(str::trim) {
            None | Some("" | "adjustment") => {}
            Some(_) => {
                return Err(AppError::validation(
                    "kind",
                    "invalid",
                    "An adjustment has no kind.",
                ))
            }
        }
        (
            ContributionKind::Adjustment,
            Some(parse_points(body.points, -1000, 1000)?),
        )
    };
    let at = parse_time("contributed_at", body.contributed_at.as_deref())?;
    if at < min_contribution_time() || at > now() + Duration::minutes(5) {
        return Err(out_of_range(
            "contributed_at",
            "contributed_at must be between 2000-01-01 and five minutes from now.",
        ));
    }
    let event_id = match body.event_id.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => Some(Uuid::parse_str(raw).map_err(|_| AppError::NotFound)?),
    };
    let public_description = parse_public_description(
        body.public_description.as_deref(),
        entry_type == EntryType::Adjustment,
    )?;
    Ok(ManualRow {
        entry_type: entry_type.as_str(),
        kind: kind.as_str(),
        points,
        contributed_at: rfc3339(at),
        event_id,
        public_description,
        kind_enum: kind,
        at,
    })
}

fn parse_preview_hash(raw: Option<&str>) -> Result<String, AppError> {
    let hash = raw.map(str::trim).unwrap_or("");
    if hash.len() == 64
        && hash
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    {
        Ok(hash.to_string())
    } else {
        Err(AppError::validation(
            "preview_hash",
            "invalid",
            "preview_hash must be 64 lowercase hex characters.",
        ))
    }
}

fn sha256_hex(value: &serde_json::Value) -> String {
    hex::encode(Sha256::digest(value.to_string().as_bytes()))
}

fn to_json<T: Serialize>(view: &T) -> Result<serde_json::Value, AppError> {
    serde_json::to_value(view).map_err(|e| AppError::Internal(format!("operation result: {e}")))
}

// ---------------------------------------------------------------------------------------------
// Reads without locks
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct EventRow {
    id: i64,
    pid: Uuid,
    title: String,
    status: String,
    starts_at: DateTime<FixedOffset>,
}

impl EventRow {
    fn reference(&self) -> (i64, Uuid, String) {
        (self.id, self.pid, self.title.chars().take(300).collect())
    }
}

async fn event_where<C: ConnectionTrait>(
    db: &C,
    predicate: &str,
    value: Value,
) -> Result<Option<EventRow>, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!("SELECT id, pid, title, status, starts_at FROM events WHERE {predicate}"),
            [value],
        ))
        .await?;
    row.map(|r| {
        Ok(EventRow {
            id: r.try_get("", "id")?,
            pid: r.try_get("", "pid")?,
            title: r.try_get("", "title")?,
            status: r.try_get("", "status")?,
            starts_at: r.try_get("", "starts_at")?,
        })
    })
    .transpose()
}

async fn event_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> Result<Option<EventRow>, AppError> {
    event_where(db, "pid = $1", pid.into()).await
}

async fn event_by_id<C: ConnectionTrait>(db: &C, id: i64) -> Result<Option<EventRow>, AppError> {
    event_where(db, "id = $1", id.into()).await
}

async fn user_by_pid<C: ConnectionTrait>(
    db: &C,
    pid: Uuid,
) -> Result<Option<users::Model>, AppError> {
    Ok(users::Entity::find()
        .filter(users::Column::Pid.eq(pid))
        .one(db)
        .await?)
}

async fn entry_by_pid<C: ConnectionTrait>(
    db: &C,
    pid: Uuid,
) -> Result<Option<contribution_entries::Model>, AppError> {
    Ok(contribution_entries::Entity::find()
        .filter(contribution_entries::Column::Pid.eq(pid))
        .one(db)
        .await?)
}

async fn entry_by_id<C: ConnectionTrait>(
    db: &C,
    id: i64,
) -> Result<contribution_entries::Model, AppError> {
    contribution_entries::Entity::find_by_id(id)
        .one(db)
        .await?
        .ok_or(AppError::NotFound)
}

// ---------------------------------------------------------------------------------------------
// The common steps
// ---------------------------------------------------------------------------------------------

struct Guarded {
    actor: users::Model,
    members: HashMap<i64, users::Model>,
}

impl Guarded {
    fn member_pid(&self, id: i64) -> Uuid {
        self.members.get(&id).map_or_else(Uuid::nil, |u| u.pid)
    }
}

/// Steps 4 and 5: the actor and the affected members `FOR SHARE` in one ascending-id query,
/// then the actor's grants `FOR SHARE`.
async fn guard(
    tx: &DatabaseTransaction,
    w: &WriteActor<'_>,
    member_ids: &[i64],
    capability: Capability,
) -> Result<Guarded, AppError> {
    let mut ids = member_ids.to_vec();
    ids.push(w.user_id);
    ids.sort_unstable();
    ids.dedup();
    let rows = users::Entity::find()
        .filter(users::Column::Id.is_in(ids))
        .order_by_asc(users::Column::Id)
        .lock_shared()
        .all(tx)
        .await?;
    let actor = rows
        .iter()
        .find(|u| u.id == w.user_id)
        .cloned()
        .ok_or(AppError::Unauthorized)?;
    if actor.token_version != w.token_version {
        return Err(AppError::Unauthorized);
    }
    if actor.role != "admin" || actor.status != "active" || actor.email_verified_at.is_none() {
        return Err(AppError::Forbidden);
    }
    access::require_capability_in_tx(tx, actor.id, capability).await?;
    Ok(Guarded {
        actor,
        members: rows.into_iter().map(|u| (u.id, u)).collect(),
    })
}

async fn finish_replay(
    tx: DatabaseTransaction,
    replay: Replay,
    under_ledger_lock: bool,
) -> Result<WriteOutcome, AppError> {
    tx.commit().await?;
    if under_ledger_lock {
        tracing::info!(operation = %replay.operation_pid, "concurrent duplicate contribution operation");
    } else {
        tracing::debug!(operation = %replay.operation_pid, "contribution operation replayed");
    }
    Ok(WriteOutcome {
        result: replay.result,
        replayed: true,
    })
}

async fn require_step_up(
    tx: &DatabaseTransaction,
    settings: &AppSettings,
    actor: &users::Model,
    w: &WriteActor<'_>,
) -> Result<(), AppError> {
    match step_up::authorize_in_tx(
        tx,
        settings,
        actor,
        w.session_id,
        StepUpAction::AdminSecurityAction,
        None,
        w.step_up_token,
        None,
    )
    .await
    {
        Ok(_) => Ok(()),
        Err(err) => {
            if matches!(err, AppError::StepUpRequired { .. }) {
                tracing::info!(actor = %actor.pid, "step-up required for a contribution operation");
            }
            Err(err)
        }
    }
}

fn self_check(
    guarded: &Guarded,
    member_ids: impl IntoIterator<Item = i64>,
) -> Result<(), AppError> {
    for member in member_ids {
        if !policies::can_adjust_contributions(guarded.actor.id, member) {
            tracing::warn!(
                actor = %guarded.actor.pid,
                member = %guarded.member_pid(member),
                "contribution self adjustment refused"
            );
            return Err(AppError::ContributionSelfAdjustmentForbidden);
        }
    }
    Ok(())
}

const EVIDENCE_CHECK_SQL: &str = "SELECT id, (evidence_type = 'file' AND status = 'pending' \
     AND uploaded_by = $2 AND expires_at > now()) AS usable \
     FROM contribution_evidence WHERE pid = ANY($1::uuid[]) ORDER BY id";

async fn evidence_rows<C: ConnectionTrait>(
    db: &C,
    actor_id: i64,
    pids: &[Uuid],
    for_update: bool,
) -> Result<Vec<i64>, AppError> {
    if pids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = if for_update {
        format!("{EVIDENCE_CHECK_SQL} FOR UPDATE")
    } else {
        EVIDENCE_CHECK_SQL.to_string()
    };
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            vec![Value::from(pids.to_vec()), actor_id.into()],
        ))
        .await?;
    if rows.len() != pids.len() {
        return Err(AppError::EvidenceNotFound);
    }
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        if !row.try_get::<bool>("", "usable")? {
            return Err(AppError::EvidenceNotFound);
        }
        ids.push(row.try_get("", "id")?);
    }
    Ok(ids)
}

/// R3-5: ownership is checked and each object is stat'ed before the transaction; ownership is
/// re-checked on the rows locked `FOR UPDATE` in id order after the event locks.
async fn precheck_evidence(
    ctx: &AppContext,
    actor_id: i64,
    evidence: &EvidenceInput,
) -> Result<(), AppError> {
    evidence_rows(&ctx.db, actor_id, &evidence.file_ids, false).await?;
    evidence::ensure_objects_exist(ctx, &evidence.file_ids).await
}

async fn lock_evidence(
    tx: &DatabaseTransaction,
    actor_id: i64,
    evidence: &EvidenceInput,
) -> Result<Vec<i64>, AppError> {
    evidence_rows(tx, actor_id, &evidence.file_ids, true).await
}

async fn ledger_lock(tx: &DatabaseTransaction, locks: &EventLocks) -> Result<(), AppError> {
    contribution_ledger_state::Model::lock_for_write(tx, locks)
        .await
        .map(|_| ())
}

struct NewOperation<'a> {
    pid: Uuid,
    operation_type: &'static str,
    actor_user_id: i64,
    key: Uuid,
    hash: &'a str,
    member_user_id: Option<i64>,
    event_id: Option<i64>,
    internal_reason: &'a str,
    result: &'a serde_json::Value,
}

async fn insert_operation(
    tx: &DatabaseTransaction,
    op: &NewOperation<'_>,
) -> Result<i64, AppError> {
    let row = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO contribution_operations (pid, operation_type, actor_user_id,
                 idempotency_key, request_hash, member_user_id, event_id, internal_reason, result)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
             RETURNING id",
            [
                op.pid.into(),
                op.operation_type.into(),
                op.actor_user_id.into(),
                op.key.into(),
                op.hash.into(),
                op.member_user_id.into(),
                op.event_id.into(),
                op.internal_reason.into(),
                Value::Json(Some(Box::new(op.result.clone()))),
            ],
        ))
        .await?
        .ok_or_else(|| {
            AppError::Internal("contribution operation insert returned no row".into())
        })?;
    Ok(row.try_get("", "id")?)
}

/// Attach the locked pending files and insert the URL references, both `attached`.
async fn attach_evidence(
    tx: &DatabaseTransaction,
    operation_id: i64,
    actor_id: i64,
    file_row_ids: &[i64],
    urls: &[String],
) -> Result<(), AppError> {
    if !file_row_ids.is_empty() {
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE contribution_evidence
                SET status = 'attached', operation_id = $2, attached_at = now()
              WHERE id = ANY($1::bigint[])",
            [Value::from(file_row_ids.to_vec()), operation_id.into()],
        ))
        .await?;
    }
    for url in urls {
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO contribution_evidence (uploaded_by, operation_id, evidence_type, url,
                 status, attached_at)
             VALUES ($1, $2, 'url', $3, 'attached', now())",
            [actor_id.into(), operation_id.into(), url.as_str().into()],
        ))
        .await?;
    }
    Ok(())
}

/// Stamp the operation id and insert the rows. Refuses a row for an event the transaction did
/// not lock, as `reconcile::apply` does.
async fn write_rows(
    tx: &DatabaseTransaction,
    locks: &EventLocks,
    rows: &mut [NewEntry],
    operation_id: i64,
) -> Result<ContributionChangeSet, AppError> {
    for row in rows.iter_mut() {
        row.operation_id = Some(operation_id);
    }
    if let Some(event_id) = rows
        .iter()
        .filter_map(|r| r.event_id)
        .find(|id| !locks.contains(*id))
    {
        return Err(AppError::Internal(format!(
            "contribution ledger row for event {event_id} without an event lock"
        )));
    }
    reconcile::insert_rows(tx, rows).await
}

fn publish(ctx: &AppContext, changes: &ContributionChangeSet) {
    contribution_realtime::publish_changes(ctx, changes);
    realtime::notify_audit_logged(ctx);
}

fn check_not_negative(total: i64, net: i64) -> Result<(), AppError> {
    if net < 0 && total + net < 0 {
        tracing::info!(
            total,
            net,
            "contribution operation would leave a negative total"
        );
        return Err(AppError::ContributionTotalNegative {
            total_after: total + net,
        });
    }
    Ok(())
}

fn net_points(rows: &[NewEntry]) -> i64 {
    rows.iter().map(|r| i64::from(r.points)).sum()
}

fn entry_ref(row: &NewEntry, member_pid: Uuid) -> AdminContributionEntryRefView {
    AdminContributionEntryRefView {
        id: row.pid.unwrap_or_else(Uuid::nil),
        member_id: member_pid,
        entry_type: row.entry_type.as_str().to_string(),
        kind: row.kind.as_str().to_string(),
        points: row.points,
    }
}

fn tier_change(row: &NewEntry, member_pid: Uuid) -> ContributionTierChange {
    ContributionTierChange {
        entry_pid: row.pid.unwrap_or_else(Uuid::nil),
        member_pid,
        kind: row.kind.as_str().to_string(),
        entry_type: row.entry_type.as_str().to_string(),
        points: row.points,
    }
}

fn evidence_count(evidence: &EvidenceInput) -> u32 {
    u32::try_from(evidence.count()).unwrap_or(u32::MAX)
}

/// The ledger row an admin writes in its own name.
#[allow(clippy::too_many_arguments)]
fn admin_row(
    actor_id: i64,
    member_user_id: i64,
    entry_type: EntryType,
    kind: ContributionKind,
    points: i32,
    event: Option<&EventRow>,
    contributed_at: DateTime<FixedOffset>,
    public_description: Option<String>,
    internal_reason: &str,
    rule_id: Option<i64>,
) -> NewEntry {
    let event_ref = event.map(EventRow::reference);
    NewEntry {
        pid: Some(Uuid::new_v4()),
        member_user_id,
        entry_type,
        kind,
        points,
        source_type: None,
        source_id: None,
        source_generation: None,
        event_id: event_ref.as_ref().map(|e| e.0),
        event_pid: event_ref.as_ref().map(|e| e.1),
        event_title_snapshot: event_ref.map(|e| e.2),
        contributed_at,
        public_description,
        internal_reason: Some(internal_reason.to_string()),
        system_reason: None,
        origin: Origin::Admin,
        created_by_user_id: Some(actor_id),
        operation_id: None,
        rule_id,
        reverses_entry_id: None,
        replaces_entry_id: None,
        backfill_run_id: None,
    }
}

fn admin_reversal(
    entry: &contribution_entries::Model,
    actor_id: i64,
    internal_reason: &str,
) -> Result<NewEntry, AppError> {
    let mut row = NewEntry::reversal_of(entry, Origin::Admin, None)?;
    row.pid = Some(Uuid::new_v4());
    row.created_by_user_id = Some(actor_id);
    row.internal_reason = Some(internal_reason.to_string());
    Ok(row)
}

/// A planned row as a ledger model, so the reconciler can plan as if it were written.
fn pending_model(row: &NewEntry, id: i64) -> contribution_entries::Model {
    contribution_entries::Model {
        id,
        pid: row.pid.unwrap_or_else(Uuid::nil),
        member_user_id: row.member_user_id,
        entry_type: row.entry_type.as_str().to_string(),
        kind: row.kind.as_str().to_string(),
        points: row.points,
        source_type: row.source_type.map(|s| s.as_str().to_string()),
        source_id: row.source_id,
        source_generation: row.source_generation,
        event_id: row.event_id,
        event_pid: row.event_pid,
        event_title_snapshot: row.event_title_snapshot.clone(),
        contributed_at: row.contributed_at,
        recorded_at: now(),
        public_description: row.public_description.clone(),
        internal_reason: row.internal_reason.clone(),
        system_reason: row.system_reason.map(|r| r.as_str().to_string()),
        origin: row.origin.as_str().to_string(),
        created_by_user_id: row.created_by_user_id,
        operation_id: row.operation_id,
        rule_id: row.rule_id,
        reverses_entry_id: row.reverses_entry_id,
        replaces_entry_id: row.replaces_entry_id,
        backfill_run_id: row.backfill_run_id,
        revision: 0,
    }
}

fn pending_models(rows: &[NewEntry]) -> Vec<contribution_entries::Model> {
    rows.iter()
        .enumerate()
        .map(|(i, row)| pending_model(row, -1 - i64::try_from(i).unwrap_or(i64::MAX - 1)))
        .collect()
}

/// FR-PTS-14: re-plan the presence tier of `(member, event)` as if `pending` were written, and
/// return the presence rows the re-plan adds, as system rows with `admin_tier_change`.
async fn tier_replan(
    tx: &DatabaseTransaction,
    member_user_id: i64,
    event_id: i64,
    pending: &[NewEntry],
) -> Result<Vec<NewEntry>, AppError> {
    let timeline = RuleTimeline::load(tx).await?;
    let plan =
        reconcile::plan_events_with_pending(tx, &[event_id], &timeline, &pending_models(pending))
            .await?;
    Ok(plan
        .rows
        .into_iter()
        .filter(|r| r.member_user_id == member_user_id && r.kind.is_presence_tier())
        .map(|mut r| {
            r.pid = Some(Uuid::new_v4());
            r.origin = Origin::System;
            r.system_reason = Some(SystemReason::AdminTierChange);
            r.created_by_user_id = None;
            r.backfill_run_id = None;
            r
        })
        .collect())
}

async fn is_reversed<C: ConnectionTrait>(db: &C, entry_id: i64) -> Result<bool, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT EXISTS (SELECT 1 FROM contribution_entries WHERE reverses_entry_id = $1) AS r",
            [entry_id.into()],
        ))
        .await?;
    Ok(row
        .map(|r| r.try_get::<bool>("", "r"))
        .transpose()?
        .unwrap_or(false))
}

async fn ensure_reversible(
    tx: &DatabaseTransaction,
    entry: &contribution_entries::Model,
) -> Result<(), AppError> {
    if entry.entry_type == EntryType::Reversal.as_str() {
        return Err(AppError::ContributionEntryNotReversible {
            reason: "is_reversal",
        });
    }
    if is_reversed(tx, entry.id).await? {
        tracing::info!(entry = %entry.pid, "contribution entry already reversed");
        return Err(AppError::ContributionEntryNotReversible {
            reason: "already_reversed",
        });
    }
    Ok(())
}

async fn has_active_award<C: ConnectionTrait>(
    db: &C,
    member_user_id: i64,
    event_id: i64,
    kind: ContributionKind,
    except_entry_id: i64,
) -> Result<bool, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT EXISTS (
               SELECT 1 FROM contribution_entries e
                WHERE e.member_user_id = $1 AND e.event_id = $2 AND e.kind = $3
                  AND e.entry_type = 'award' AND e.id <> $4
                  AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id)
             ) AS present",
            [
                member_user_id.into(),
                event_id.into(),
                kind.as_str().into(),
                except_entry_id.into(),
            ],
        ))
        .await?;
    Ok(row
        .map(|r| r.try_get::<bool>("", "present"))
        .transpose()?
        .unwrap_or(false))
}

/// Plan the new manual row under the ledger lock: the event state, the 30-day window before the
/// event, the rule in force at `contributed_at` and the one-active-organizer-duty rule.
async fn plan_manual_row(
    tx: &DatabaseTransaction,
    actor_id: i64,
    member_user_id: i64,
    row: &ManualRow,
    event: Option<&EventRow>,
    internal_reason: &str,
    except_entry_id: i64,
) -> Result<NewEntry, AppError> {
    if let Some(event) = event {
        if event.status != "completed" {
            tracing::info!(event = %event.pid, "manual contribution on an event that is not completed");
            return Err(AppError::ContributionEventNotCompleted);
        }
        if row.at < event.starts_at - Duration::days(30) {
            return Err(out_of_range(
                "contributed_at",
                "contributed_at may be at most 30 days before the event starts.",
            ));
        }
    }
    let entry_type = if row.is_award() {
        EntryType::Award
    } else {
        EntryType::Adjustment
    };
    let (points, rule_id) = if entry_type == EntryType::Award {
        let rule = rules::rule_at(tx, row.kind_enum, row.at).await?;
        let Some(rule) = rule.filter(|r| r.enabled) else {
            return Err(AppError::ContributionKindNotAllowed {
                kind: row.kind_enum.as_str(),
            });
        };
        if row.kind_enum == ContributionKind::OrganizerDuty {
            let points = rule.points.ok_or_else(|| {
                AppError::Internal("organizer_duty rule without points".to_string())
            })?;
            (points, rule.id)
        } else {
            (row.points.unwrap_or(0), None)
        }
    } else {
        (row.points.unwrap_or(0), None)
    };
    if row.kind_enum == ContributionKind::OrganizerDuty {
        if let Some(event) = event {
            if has_active_award(
                tx,
                member_user_id,
                event.id,
                ContributionKind::OrganizerDuty,
                except_entry_id,
            )
            .await?
            {
                tracing::info!(event = %event.pid, "second active organizer duty refused");
                return Err(AppError::ContributionAlreadyAwarded);
            }
        }
    }
    Ok(admin_row(
        actor_id,
        member_user_id,
        entry_type,
        row.kind_enum,
        points,
        event,
        row.at,
        row.public_description.clone(),
        internal_reason,
        rule_id,
    ))
}

#[derive(Serialize)]
struct CanonicalWrite<'a, T: Serialize> {
    row: &'a T,
    internal_reason: &'a str,
    evidence: &'a EvidenceInput,
}

// ---------------------------------------------------------------------------------------------
// Record contribution, add or deduct
// ---------------------------------------------------------------------------------------------

/// `POST /api/v1/admin/contributions/members/{member_id}/entries` (`manage`).
///
/// # Errors
/// See design 5.1-5.3.
pub async fn record_entry(
    ctx: &AppContext,
    w: WriteActor<'_>,
    member_pid: &str,
    body: &EntryBody,
) -> Result<WriteOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let member_pid = parse_pid(member_pid, || AppError::NotFound)?;
    let row = parse_manual_row(body)?;
    let reason = parse_reason(body.internal_reason.as_deref())?;
    let key = idempotency::parse_key(body.idempotency_key.as_deref())?;
    let evidence = parse_evidence(&body.evidence)?;
    let operation_type = if row.is_award() {
        "manual_award"
    } else {
        "adjustment"
    };
    let hash = idempotency::request_hash(
        operation_type,
        &[member_pid],
        &CanonicalWrite {
            row: &row,
            internal_reason: &reason,
            evidence: &evidence,
        },
    )?;

    let member = user_by_pid(&ctx.db, member_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event = match row.event_id {
        Some(pid) => Some(
            event_by_pid(&ctx.db, pid)
                .await?
                .ok_or(AppError::NotFound)?,
        ),
        None => None,
    };
    precheck_evidence(ctx, w.user_id, &evidence).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event_ids: Vec<i64> = event.iter().map(|e| e.id).collect();
    let locks = EventLocks::key_share(&tx, &event_ids).await?;
    let guarded = guard(&tx, &w, &[member.id], Capability::Manage).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, false).await;
    }
    if event.as_ref().is_some_and(|e| !locks.contains(e.id)) {
        tracing::info!("named event deleted while the contribution operation waited");
        return Err(AppError::NotFound);
    }
    require_step_up(&tx, &settings, &guarded.actor, &w).await?;
    self_check(&guarded, [member.id])?;
    let file_rows = lock_evidence(&tx, guarded.actor.id, &evidence).await?;
    ledger_lock(&tx, &locks).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, true).await;
    }

    let event = match &event {
        Some(e) => Some(event_by_id(&tx, e.id).await?.ok_or(AppError::NotFound)?),
        None => None,
    };
    let new_row = plan_manual_row(
        &tx,
        guarded.actor.id,
        member.id,
        &row,
        event.as_ref(),
        &reason,
        0,
    )
    .await?;
    let mut rows = vec![new_row];
    let total = member_total(&tx, member.id).await?;
    let net = net_points(&rows);
    check_not_negative(total, net)?;

    let op_pid = Uuid::new_v4();
    let result = AdminContributionOperationResultView {
        operation_id: op_pid,
        operation_type: operation_type.to_string(),
        member_id: Some(member.pid),
        entries: rows.iter().map(|r| entry_ref(r, member.pid)).collect(),
        tier_changes: Vec::new(),
        total_after: Some(total + net),
        rule_id: None,
        evidence_count: evidence_count(&evidence),
    };
    let result_json = to_json(&result)?;
    let op_id = insert_operation(
        &tx,
        &NewOperation {
            pid: op_pid,
            operation_type,
            actor_user_id: guarded.actor.id,
            key,
            hash: &hash,
            member_user_id: Some(member.id),
            event_id: event.as_ref().map(|e| e.id),
            internal_reason: &reason,
            result: &result_json,
        },
    )
    .await?;
    attach_evidence(&tx, op_id, guarded.actor.id, &file_rows, &evidence.urls).await?;
    let changes = write_rows(&tx, &locks, &mut rows, op_id).await?;
    let written = &rows[0];
    let payload = if row.is_award() {
        AuditPayload::ContributionRecorded {
            operation_pid: op_pid,
            member_pid: member.pid,
            entry_pid: written.pid.unwrap_or_else(Uuid::nil),
            kind: written.kind.as_str().to_string(),
            points: written.points,
            event_pid: written.event_pid,
            internal_reason: reason.clone(),
            evidence_count: evidence.count(),
        }
    } else {
        AuditPayload::ContributionAdjusted {
            operation_pid: op_pid,
            member_pid: member.pid,
            entry_pid: written.pid.unwrap_or_else(Uuid::nil),
            points: written.points,
            event_pid: written.event_pid,
            internal_reason: reason.clone(),
            evidence_count: evidence.count(),
        }
    };
    admin_audit_logs::Model::record_in_tx(&tx, guarded.actor.id, member.pid, payload).await?;
    tx.commit().await?;
    publish(ctx, &changes);
    Ok(WriteOutcome {
        result: result_json,
        replayed: false,
    })
}

// ---------------------------------------------------------------------------------------------
// Reverse
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
struct NoRow {}

/// `POST /api/v1/admin/contributions/entries/{entry_id}/reverse` (`manage`).
///
/// # Errors
/// See design 5.1-5.3.
pub async fn reverse_entry(
    ctx: &AppContext,
    w: WriteActor<'_>,
    entry_pid: &str,
    body: &ReverseBody,
) -> Result<WriteOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let entry_pid = parse_pid(entry_pid, || AppError::NotFound)?;
    let reason = parse_reason(body.internal_reason.as_deref())?;
    let key = idempotency::parse_key(body.idempotency_key.as_deref())?;
    let evidence = parse_evidence(&body.evidence)?;
    let hash = idempotency::request_hash(
        "reversal",
        &[entry_pid],
        &CanonicalWrite {
            row: &NoRow {},
            internal_reason: &reason,
            evidence: &evidence,
        },
    )?;

    let entry = entry_by_pid(&ctx.db, entry_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    precheck_evidence(ctx, w.user_id, &evidence).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let locks = EventLocks::key_share(&tx, &entry.event_id.into_iter().collect::<Vec<_>>()).await?;
    let guarded = guard(&tx, &w, &[entry.member_user_id], Capability::Manage).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, false).await;
    }
    require_step_up(&tx, &settings, &guarded.actor, &w).await?;
    self_check(&guarded, [entry.member_user_id])?;
    let file_rows = lock_evidence(&tx, guarded.actor.id, &evidence).await?;
    ledger_lock(&tx, &locks).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, true).await;
    }

    // Re-read under the lock: a deletion that won the event lock has set `event_id` to NULL.
    let current = entry_by_id(&tx, entry.id).await?;
    ensure_reversible(&tx, &current).await?;
    let reversal = admin_reversal(&current, guarded.actor.id, &reason)?;
    let member_id = current.member_user_id;
    let member_pid = guarded.member_pid(member_id);
    let tiers = match current.event_id {
        Some(event_id)
            if ContributionKind::parse(&current.kind)
                .is_some_and(ContributionKind::is_presence_tier)
                && locks.contains(event_id) =>
        {
            tier_replan(&tx, member_id, event_id, std::slice::from_ref(&reversal)).await?
        }
        _ => Vec::new(),
    };
    let mut rows = vec![reversal];
    rows.extend(tiers);
    let total = member_total(&tx, member_id).await?;
    let net = net_points(&rows);
    check_not_negative(total, net)?;

    let op_pid = Uuid::new_v4();
    let result = AdminContributionOperationResultView {
        operation_id: op_pid,
        operation_type: "reversal".to_string(),
        member_id: Some(member_pid),
        entries: vec![entry_ref(&rows[0], member_pid)],
        tier_changes: rows[1..].iter().map(|r| entry_ref(r, member_pid)).collect(),
        total_after: Some(total + net),
        rule_id: None,
        evidence_count: evidence_count(&evidence),
    };
    let result_json = to_json(&result)?;
    let op_id = insert_operation(
        &tx,
        &NewOperation {
            pid: op_pid,
            operation_type: "reversal",
            actor_user_id: guarded.actor.id,
            key,
            hash: &hash,
            member_user_id: Some(member_id),
            event_id: current.event_id,
            internal_reason: &reason,
            result: &result_json,
        },
    )
    .await?;
    attach_evidence(&tx, op_id, guarded.actor.id, &file_rows, &evidence.urls).await?;
    let changes = write_rows(&tx, &locks, &mut rows, op_id).await?;
    admin_audit_logs::Model::record_in_tx(
        &tx,
        guarded.actor.id,
        member_pid,
        AuditPayload::ContributionReversed {
            operation_pid: op_pid,
            member_pid,
            reversed_entry_pid: current.pid,
            reversal_entry_pid: rows[0].pid.unwrap_or_else(Uuid::nil),
            kind: current.kind.clone(),
            points: rows[0].points,
            internal_reason: reason.clone(),
            evidence_count: evidence.count(),
            tier_changes: rows[1..]
                .iter()
                .map(|r| tier_change(r, member_pid))
                .collect(),
        },
    )
    .await?;
    tx.commit().await?;
    publish(ctx, &changes);
    Ok(WriteOutcome {
        result: result_json,
        replayed: false,
    })
}

// ---------------------------------------------------------------------------------------------
// Replace (R3-11)
// ---------------------------------------------------------------------------------------------

/// `POST /api/v1/admin/contributions/entries/{entry_id}/replace` (`manage`). The body is the
/// record body; the new row takes its event only from the body's `event_id`. A deleted event on
/// the replaced row never blocks the reversal half (R3-11).
///
/// # Errors
/// See design 5.1-5.3.
#[allow(clippy::too_many_lines)]
pub async fn replace_entry(
    ctx: &AppContext,
    w: WriteActor<'_>,
    entry_pid: &str,
    body: &EntryBody,
) -> Result<WriteOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let entry_pid = parse_pid(entry_pid, || AppError::NotFound)?;
    let row = parse_manual_row(body)?;
    let reason = parse_reason(body.internal_reason.as_deref())?;
    let key = idempotency::parse_key(body.idempotency_key.as_deref())?;
    let evidence = parse_evidence(&body.evidence)?;
    let hash = idempotency::request_hash(
        "replacement",
        &[entry_pid],
        &CanonicalWrite {
            row: &row,
            internal_reason: &reason,
            evidence: &evidence,
        },
    )?;

    let entry = entry_by_pid(&ctx.db, entry_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let new_event = match row.event_id {
        Some(pid) => Some(
            event_by_pid(&ctx.db, pid)
                .await?
                .ok_or(AppError::NotFound)?,
        ),
        None => None,
    };
    precheck_evidence(ctx, w.user_id, &evidence).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let mut event_ids: Vec<i64> = entry.event_id.into_iter().collect();
    event_ids.extend(new_event.iter().map(|e| e.id));
    let locks = EventLocks::key_share(&tx, &event_ids).await?;
    let guarded = guard(&tx, &w, &[entry.member_user_id], Capability::Manage).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, false).await;
    }
    if new_event.as_ref().is_some_and(|e| !locks.contains(e.id)) {
        tracing::info!("named event deleted while the contribution replacement waited");
        return Err(AppError::NotFound);
    }
    require_step_up(&tx, &settings, &guarded.actor, &w).await?;
    self_check(&guarded, [entry.member_user_id])?;
    let file_rows = lock_evidence(&tx, guarded.actor.id, &evidence).await?;
    ledger_lock(&tx, &locks).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, true).await;
    }

    let current = entry_by_id(&tx, entry.id).await?;
    ensure_reversible(&tx, &current).await?;
    let member_id = current.member_user_id;
    let member_pid = guarded.member_pid(member_id);
    let new_event = match &new_event {
        Some(e) => Some(event_by_id(&tx, e.id).await?.ok_or(AppError::NotFound)?),
        None => None,
    };
    let reversal = admin_reversal(&current, guarded.actor.id, &reason)?;
    let mut new_row = plan_manual_row(
        &tx,
        guarded.actor.id,
        member_id,
        &row,
        new_event.as_ref(),
        &reason,
        current.id,
    )
    .await?;
    new_row.replaces_entry_id = Some(current.id);
    let tiers = match current.event_id {
        Some(event_id)
            if ContributionKind::parse(&current.kind)
                .is_some_and(ContributionKind::is_presence_tier)
                && locks.contains(event_id) =>
        {
            tier_replan(&tx, member_id, event_id, std::slice::from_ref(&reversal)).await?
        }
        _ => Vec::new(),
    };
    let mut rows = vec![reversal, new_row];
    rows.extend(tiers);
    let total = member_total(&tx, member_id).await?;
    let net = net_points(&rows);
    check_not_negative(total, net)?;

    let op_pid = Uuid::new_v4();
    let result = AdminContributionOperationResultView {
        operation_id: op_pid,
        operation_type: "replacement".to_string(),
        member_id: Some(member_pid),
        entries: rows[..2].iter().map(|r| entry_ref(r, member_pid)).collect(),
        tier_changes: rows[2..].iter().map(|r| entry_ref(r, member_pid)).collect(),
        total_after: Some(total + net),
        rule_id: None,
        evidence_count: evidence_count(&evidence),
    };
    let result_json = to_json(&result)?;
    let op_id = insert_operation(
        &tx,
        &NewOperation {
            pid: op_pid,
            operation_type: "replacement",
            actor_user_id: guarded.actor.id,
            key,
            hash: &hash,
            member_user_id: Some(member_id),
            event_id: new_event.as_ref().map(|e| e.id).or(current.event_id),
            internal_reason: &reason,
            result: &result_json,
        },
    )
    .await?;
    attach_evidence(&tx, op_id, guarded.actor.id, &file_rows, &evidence.urls).await?;
    let changes = write_rows(&tx, &locks, &mut rows, op_id).await?;
    admin_audit_logs::Model::record_in_tx(
        &tx,
        guarded.actor.id,
        member_pid,
        AuditPayload::ContributionReplaced {
            operation_pid: op_pid,
            member_pid,
            replaced_entry_pid: current.pid,
            reversal_entry_pid: rows[0].pid.unwrap_or_else(Uuid::nil),
            new_entry_pid: rows[1].pid.unwrap_or_else(Uuid::nil),
            previous_kind: current.kind.clone(),
            previous_points: current.points,
            kind: rows[1].kind.as_str().to_string(),
            points: rows[1].points,
            internal_reason: reason.clone(),
            evidence_count: evidence.count(),
            tier_changes: rows[2..]
                .iter()
                .map(|r| tier_change(r, member_pid))
                .collect(),
        },
    )
    .await?;
    tx.commit().await?;
    publish(ctx, &changes);
    Ok(WriteOutcome {
        result: result_json,
        replayed: false,
    })
}

// ---------------------------------------------------------------------------------------------
// Credit source
// ---------------------------------------------------------------------------------------------

/// A source row and its owner, read without locks.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SourceRef {
    pub source_type: SourceType,
    pub id: i64,
    pub pid: Uuid,
    pub owner_user_id: i64,
    pub event_id: Option<i64>,
}

pub(crate) fn parse_source_type(raw: Option<&str>) -> Result<SourceType, AppError> {
    raw.map(str::trim)
        .and_then(SourceType::parse)
        .ok_or_else(|| {
            AppError::validation(
                "source_type",
                "invalid",
                "source_type must be event_check_in, event_participation, volunteer_assignment, event_question or topic_request.",
            )
        })
}

fn source_sql(source_type: SourceType) -> &'static str {
    match source_type {
        SourceType::EventCheckIn => {
            "SELECT id, pid, user_id AS owner, event_id FROM event_check_ins WHERE pid = $1"
        }
        SourceType::EventParticipation => {
            "SELECT id, pid, user_id AS owner, event_id FROM event_participations
              WHERE pid = $1 AND participation_type IN ('speaker', 'co_speaker')"
        }
        SourceType::VolunteerAssignment => {
            "SELECT id, pid, user_id AS owner, event_id FROM event_volunteer_assignments WHERE pid = $1"
        }
        SourceType::EventQuestion => {
            "SELECT id, pid, author_user_id AS owner, event_id FROM event_questions WHERE pid = $1"
        }
        SourceType::TopicRequest => {
            "SELECT id, pid, author_user_id AS owner, NULL::bigint AS event_id
               FROM community_topic_requests WHERE pid = $1"
        }
    }
}

pub(crate) async fn find_source<C: ConnectionTrait>(
    db: &C,
    source_type: SourceType,
    pid: Uuid,
) -> Result<Option<SourceRef>, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            source_sql(source_type),
            [pid.into()],
        ))
        .await?;
    row.map(|r| {
        Ok(SourceRef {
            source_type,
            id: r.try_get("", "id")?,
            pid: r.try_get("", "pid")?,
            owner_user_id: r.try_get("", "owner")?,
            event_id: r.try_get("", "event_id")?,
        })
    })
    .transpose()
}

/// What a qualifying source earns.
#[derive(Debug, Clone)]
pub(crate) struct Entitlement {
    pub kind: ContributionKind,
    pub points: i32,
    pub rule_id: Option<i64>,
    pub contributed_at: DateTime<FixedOffset>,
    event: Option<EventRow>,
}

impl Entitlement {
    pub fn event_pid(&self) -> Option<Uuid> {
        self.event.as_ref().map(|e| e.pid)
    }
}

/// Evaluate a source against design 3.1, without the door-evidence (no-show) condition and
/// without an earlier admin reversal (credit source, FR-PTS-13). `Err` carries the first failed
/// condition code.
#[allow(clippy::too_many_lines)]
pub(crate) async fn evaluate_source<C: ConnectionTrait>(
    db: &C,
    source: &SourceRef,
    timeline: &RuleTimeline,
) -> Result<Result<Entitlement, &'static str>, AppError> {
    let event = match source.event_id {
        Some(id) => match event_by_id(db, id).await? {
            Some(event) => Some(event),
            None => return Err(AppError::ContributionSourceNotFound),
        },
        None => None,
    };
    if event.as_ref().is_some_and(|e| e.status != "completed") {
        return Ok(Err("event_not_completed"));
    }
    let one = |sql: &'static str| {
        Statement::from_sql_and_values(DbBackend::Postgres, sql, [source.id.into()])
    };
    let starts_at = event.as_ref().map(|e| e.starts_at);
    let (kind, at) = match source.source_type {
        SourceType::EventCheckIn => {
            let row = db
                .query_one_raw(one(
                    "SELECT checked_in_at FROM event_check_ins WHERE id = $1",
                ))
                .await?
                .ok_or(AppError::ContributionSourceNotFound)?;
            (
                ContributionKind::EventAttendance,
                row.try_get::<DateTime<FixedOffset>>("", "checked_in_at")?,
            )
        }
        SourceType::EventParticipation => {
            let row = db
                .query_one_raw(one(
                    "SELECT participation_type, status FROM event_participations WHERE id = $1",
                ))
                .await?
                .ok_or(AppError::ContributionSourceNotFound)?;
            let status: String = row.try_get("", "status")?;
            if status != "approved" {
                return Ok(Err("participation_not_approved"));
            }
            let kind = if row.try_get::<String>("", "participation_type")? == "speaker" {
                ContributionKind::SpeakerTalk
            } else {
                ContributionKind::CoSpeakerTalk
            };
            (kind, starts_at.ok_or(AppError::ContributionSourceNotFound)?)
        }
        SourceType::VolunteerAssignment => {
            let row = db
                .query_one_raw(one(
                    "SELECT user_id, status, confirmed_by FROM event_volunteer_assignments WHERE id = $1",
                ))
                .await?
                .ok_or(AppError::ContributionSourceNotFound)?;
            let status: String = row.try_get("", "status")?;
            if status != "completed" {
                return Ok(Err("participation_not_approved"));
            }
            let user: i64 = row.try_get("", "user_id")?;
            let confirmed_by: Option<i64> = row.try_get("", "confirmed_by")?;
            if confirmed_by.is_none_or(|by| by == user) {
                return Ok(Err("self_verified"));
            }
            (
                ContributionKind::VolunteerTask,
                starts_at.ok_or(AppError::ContributionSourceNotFound)?,
            )
        }
        SourceType::EventQuestion => {
            let row = db
                .query_one_raw(one(
                    "SELECT author_user_id, status, is_anonymous, answered_by, created_at
                       FROM event_questions WHERE id = $1",
                ))
                .await?
                .ok_or(AppError::ContributionSourceNotFound)?;
            let status: String = row.try_get("", "status")?;
            if status != "answered" {
                return Ok(Err("question_not_answered"));
            }
            if row.try_get::<bool>("", "is_anonymous")? {
                return Ok(Err("anonymous_question"));
            }
            let author: i64 = row.try_get("", "author_user_id")?;
            let answered_by: Option<i64> = row.try_get("", "answered_by")?;
            if answered_by.is_none_or(|by| by == author) {
                return Ok(Err("self_verified"));
            }
            (
                ContributionKind::QaQuestion,
                row.try_get::<DateTime<FixedOffset>>("", "created_at")?,
            )
        }
        SourceType::TopicRequest => {
            let topics = evidence_sources::topic_approval(db, &[source.id]).await?;
            let topic = topics.first().ok_or(AppError::ContributionSourceNotFound)?;
            let approved = matches!(
                topic.status.as_str(),
                "accepted_for_cfp" | "scheduled" | "archived"
            );
            let Some(approval) = topic.approval.as_ref().filter(|_| approved) else {
                return Ok(Err("topic_not_approved"));
            };
            if approval.approver_user_id == topic.author_user_id {
                return Ok(Err("self_verified"));
            }
            (ContributionKind::TopicProposal, approval.approved_at)
        }
    };
    let Some(rule) = timeline.rule_at(kind, at) else {
        return Ok(Err("kind_disabled"));
    };
    let Some(points) = rule.award_points() else {
        return Ok(Err("kind_disabled"));
    };
    Ok(Ok(Entitlement {
        kind,
        points,
        rule_id: rule.id,
        contributed_at: at,
        event,
    }))
}

/// The latest award of a source key: `(id, generation, reversed by)` where `reversed by` is the
/// reversal's origin.
pub(crate) async fn latest_award<C: ConnectionTrait>(
    db: &C,
    source_type: SourceType,
    source_id: i64,
    kind: ContributionKind,
) -> Result<Option<(Uuid, i32, Option<String>)>, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT e.pid, e.source_generation,
                    (SELECT r.origin FROM contribution_entries r WHERE r.reverses_entry_id = e.id) AS reversed_by
               FROM contribution_entries e
              WHERE e.source_type = $1 AND e.source_id = $2 AND e.kind = $3 AND e.entry_type = 'award'
              ORDER BY e.source_generation DESC
              LIMIT 1",
            [
                source_type.as_str().into(),
                source_id.into(),
                kind.as_str().into(),
            ],
        ))
        .await?;
    row.map(|r| {
        Ok((
            r.try_get("", "pid")?,
            r.try_get::<Option<i32>>("", "source_generation")?
                .unwrap_or(0),
            r.try_get("", "reversed_by")?,
        ))
    })
    .transpose()
}

#[derive(Serialize)]
struct CreditInput {
    source_type: &'static str,
    source_id: Uuid,
}

/// `POST /api/v1/admin/contributions/members/{member_id}/credit-source` (`manage`).
///
/// # Errors
/// See design 4.7 credit source rules.
#[allow(clippy::too_many_lines)]
pub async fn credit_source(
    ctx: &AppContext,
    w: WriteActor<'_>,
    member_pid: &str,
    body: &CreditSourceBody,
) -> Result<WriteOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let member_pid = parse_pid(member_pid, || AppError::NotFound)?;
    let source_type = parse_source_type(body.source_type.as_deref())?;
    let source_pid = parse_pid(body.source_id.as_deref().unwrap_or(""), || {
        AppError::ContributionSourceNotFound
    })?;
    let reason = parse_reason(body.internal_reason.as_deref())?;
    let key = idempotency::parse_key(body.idempotency_key.as_deref())?;
    let evidence = parse_evidence(&body.evidence)?;
    let hash = idempotency::request_hash(
        "credit_source",
        &[member_pid],
        &CanonicalWrite {
            row: &CreditInput {
                source_type: source_type.as_str(),
                source_id: source_pid,
            },
            internal_reason: &reason,
            evidence: &evidence,
        },
    )?;

    let member = user_by_pid(&ctx.db, member_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let source = find_source(&ctx.db, source_type, source_pid)
        .await?
        .filter(|s| s.owner_user_id == member.id)
        .ok_or(AppError::ContributionSourceNotFound)?;
    precheck_evidence(ctx, w.user_id, &evidence).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let locks =
        EventLocks::key_share(&tx, &source.event_id.into_iter().collect::<Vec<_>>()).await?;
    let guarded = guard(&tx, &w, &[member.id], Capability::Manage).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, false).await;
    }
    if source.event_id.is_some_and(|id| !locks.contains(id)) {
        return Err(AppError::ContributionSourceNotFound);
    }
    require_step_up(&tx, &settings, &guarded.actor, &w).await?;
    self_check(&guarded, [member.id])?;
    let file_rows = lock_evidence(&tx, guarded.actor.id, &evidence).await?;
    ledger_lock(&tx, &locks).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, true).await;
    }

    let timeline = RuleTimeline::load(&tx).await?;
    let entitlement = match evaluate_source(&tx, &source, &timeline).await? {
        Ok(entitlement) => entitlement,
        Err(condition) => {
            tracing::info!(source = %source.pid, condition, "credit source refused");
            return Err(AppError::ContributionSourceNotEntitled { condition });
        }
    };
    let generation =
        match latest_award(&tx, source.source_type, source.id, entitlement.kind).await? {
            Some((_, _, None)) => return Err(AppError::ContributionAlreadyAwarded),
            Some((_, generation, Some(_))) => generation + 1,
            None => 1,
        };
    let mut award = admin_row(
        guarded.actor.id,
        member.id,
        EntryType::Award,
        entitlement.kind,
        entitlement.points,
        entitlement.event.as_ref(),
        entitlement.contributed_at,
        None,
        &reason,
        entitlement.rule_id,
    );
    award.source_type = Some(source.source_type);
    award.source_id = Some(source.id);
    award.source_generation = Some(generation);
    let tiers = match source.event_id {
        Some(event_id) if entitlement.kind.is_presence_tier() => {
            let credited = (source.source_type, source.id, entitlement.kind);
            tier_replan(&tx, member.id, event_id, std::slice::from_ref(&award))
                .await?
                .into_iter()
                .filter(|r| {
                    (r.source_type, r.source_id, r.kind)
                        != (Some(credited.0), Some(credited.1), credited.2)
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let mut rows = vec![award];
    rows.extend(tiers);
    let total = member_total(&tx, member.id).await?;
    let net = net_points(&rows);
    check_not_negative(total, net)?;

    let op_pid = Uuid::new_v4();
    let result = AdminContributionOperationResultView {
        operation_id: op_pid,
        operation_type: "credit_source".to_string(),
        member_id: Some(member.pid),
        entries: vec![entry_ref(&rows[0], member.pid)],
        tier_changes: rows[1..].iter().map(|r| entry_ref(r, member.pid)).collect(),
        total_after: Some(total + net),
        rule_id: None,
        evidence_count: evidence_count(&evidence),
    };
    let result_json = to_json(&result)?;
    let op_id = insert_operation(
        &tx,
        &NewOperation {
            pid: op_pid,
            operation_type: "credit_source",
            actor_user_id: guarded.actor.id,
            key,
            hash: &hash,
            member_user_id: Some(member.id),
            event_id: source.event_id,
            internal_reason: &reason,
            result: &result_json,
        },
    )
    .await?;
    attach_evidence(&tx, op_id, guarded.actor.id, &file_rows, &evidence.urls).await?;
    let changes = write_rows(&tx, &locks, &mut rows, op_id).await?;
    admin_audit_logs::Model::record_in_tx(
        &tx,
        guarded.actor.id,
        member.pid,
        AuditPayload::ContributionSourceCredited {
            operation_pid: op_pid,
            member_pid: member.pid,
            entry_pid: rows[0].pid.unwrap_or_else(Uuid::nil),
            kind: entitlement.kind.as_str().to_string(),
            points: entitlement.points,
            source_type: source.source_type.as_str().to_string(),
            source_pid: source.pid,
            event_pid: entitlement.event_pid(),
            internal_reason: reason.clone(),
            evidence_count: evidence.count(),
            tier_changes: rows[1..]
                .iter()
                .map(|r| tier_change(r, member.pid))
                .collect(),
        },
    )
    .await?;
    tx.commit().await?;
    publish(ctx, &changes);
    Ok(WriteOutcome {
        result: result_json,
        replayed: false,
    })
}

// ---------------------------------------------------------------------------------------------
// Bulk preview and award
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
struct BulkInput {
    kind: &'static str,
    points: Option<i32>,
    member_ids: Vec<Uuid>,
    public_description: Option<String>,
    #[serde(skip)]
    kind_enum: ContributionKind,
}

fn parse_bulk(body: &BulkBody) -> Result<BulkInput, AppError> {
    let kind = manual_kind(body.kind.as_deref())?;
    let points = if kind == ContributionKind::SpecialContribution {
        Some(parse_points(body.points, 1, 1000)?)
    } else {
        if body.points.is_some() {
            return Err(AppError::validation(
                "points",
                "not_allowed",
                "Organizer duty uses the points of its rule.",
            ));
        }
        None
    };
    let mut ids = Vec::with_capacity(body.member_ids.len());
    for raw in &body.member_ids {
        ids.push(Uuid::parse_str(raw.trim()).map_err(|_| {
            AppError::validation("member_ids", "invalid", "member_ids must be UUIDs.")
        })?);
    }
    let member_ids = idempotency::dedup_sorted(ids);
    if member_ids.is_empty() || member_ids.len() > BULK_MAX_MEMBERS {
        return Err(AppError::validation(
            "member_ids",
            "length",
            "Select 1 to 500 members.",
        ));
    }
    Ok(BulkInput {
        kind: kind.as_str(),
        points,
        member_ids,
        public_description: parse_public_description(body.public_description.as_deref(), false)?,
        kind_enum: kind,
    })
}

/// The bulk preview plus the internal ids the apply needs.
struct BulkPlan {
    view: AdminContributionBulkPreviewView,
    rule_id: Option<i64>,
    /// `(user id, pid)` of every `will_award` member, ascending pid.
    will_award: Vec<(i64, Uuid)>,
}

async fn active_award_members<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    kind: ContributionKind,
    member_ids: &[i64],
) -> Result<BTreeSet<i64>, AppError> {
    if member_ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT DISTINCT e.member_user_id
               FROM contribution_entries e
              WHERE e.event_id = $1 AND e.kind = $2 AND e.entry_type = 'award'
                AND e.member_user_id = ANY($3::bigint[])
                AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id)",
            [
                event_id.into(),
                kind.as_str().into(),
                Value::from(member_ids.to_vec()),
            ],
        ))
        .await?;
    rows.iter()
        .map(|r| Ok(r.try_get::<i64>("", "member_user_id")?))
        .collect()
}

async fn plan_bulk<C: ConnectionTrait>(
    db: &C,
    actor_id: i64,
    event: &EventRow,
    input: &BulkInput,
) -> Result<BulkPlan, AppError> {
    if event.status != "completed" {
        return Err(AppError::ContributionEventNotCompleted);
    }
    let rule = rules::rule_at(db, input.kind_enum, event.starts_at)
        .await?
        .filter(|r| r.enabled)
        .ok_or(AppError::ContributionKindNotAllowed {
            kind: input.kind_enum.as_str(),
        })?;
    let (points_each, rule_id, rule_pid) = if input.kind_enum == ContributionKind::OrganizerDuty {
        (
            rule.points
                .ok_or_else(|| AppError::Internal("organizer_duty rule without points".into()))?,
            rule.id,
            rule.pid,
        )
    } else {
        (input.points.unwrap_or(0), None, None)
    };
    let found = users::Entity::find()
        .filter(users::Column::Pid.is_in(input.member_ids.clone()))
        .all(db)
        .await?;
    let by_pid: HashMap<Uuid, &users::Model> = found.iter().map(|u| (u.pid, u)).collect();
    let ids: Vec<i64> = found.iter().map(|u| u.id).collect();
    let organizers = if input.kind_enum == ContributionKind::OrganizerDuty {
        active_award_members(db, event.id, ContributionKind::OrganizerDuty, &ids).await?
    } else {
        BTreeSet::new()
    };
    let volunteers =
        active_award_members(db, event.id, ContributionKind::VolunteerTask, &ids).await?;
    let mut members = Vec::with_capacity(input.member_ids.len());
    let mut will_award = Vec::new();
    for pid in &input.member_ids {
        let (status, name, has_volunteer_award, account_inactive) = match by_pid.get(pid) {
            None => ("not_found", None, false, false),
            Some(user) => {
                let status = if !policies::can_adjust_contributions(actor_id, user.id) {
                    "excluded_self"
                } else if organizers.contains(&user.id) {
                    "already_awarded"
                } else {
                    will_award.push((user.id, user.pid));
                    "will_award"
                };
                (
                    status,
                    Some(user.name.clone()),
                    volunteers.contains(&user.id),
                    user.status != "active",
                )
            }
        };
        members.push(AdminContributionBulkPreviewMemberView {
            id: *pid,
            name,
            status: status.to_string(),
            has_volunteer_award,
            account_inactive,
        });
    }
    let statuses: Vec<(String, String)> = members
        .iter()
        .map(|m| (m.id.to_string(), m.status.clone()))
        .collect();
    let preview_hash = sha256_hex(&json!([
        event.pid,
        input.kind,
        points_each,
        rule_pid,
        statuses
    ]));
    let count = u32::try_from(will_award.len()).unwrap_or(u32::MAX);
    Ok(BulkPlan {
        view: AdminContributionBulkPreviewView {
            rule_id: rule_pid,
            points_each,
            contributed_at: rfc3339(event.starts_at),
            members,
            totals: AdminContributionBulkTotalsView {
                will_award: count,
                points: i64::from(points_each) * i64::from(count),
            },
            preview_hash,
        },
        rule_id,
        will_award,
    })
}

/// `POST /api/v1/admin/contributions/events/{event_id}/bulk-preview` (`manage`). Writes nothing;
/// one `REPEATABLE READ READ ONLY` transaction, no locks.
///
/// # Errors
/// 404 for an unknown event; 409 `contribution_event_not_completed`; 400 for invalid input.
pub async fn bulk_preview(
    ctx: &AppContext,
    actor_id: i64,
    event_pid: &str,
    body: &BulkBody,
) -> Result<AdminContributionBulkPreviewView, AppError> {
    let event_pid = parse_pid(event_pid, || AppError::NotFound)?;
    let input = parse_bulk(body)?;
    let tx = super::admin_reads::begin_read(ctx).await?;
    access::require_capability(&tx, actor_id, Capability::Manage).await?;
    let event = event_by_pid(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let plan = plan_bulk(&tx, actor_id, &event, &input).await?;
    tx.commit().await?;
    Ok(plan.view)
}

#[derive(Serialize)]
struct BulkAwardInput<'a> {
    bulk: &'a BulkInput,
    preview_hash: &'a str,
}

/// `POST /api/v1/admin/contributions/events/{event_id}/bulk-award` (`manage`).
///
/// # Errors
/// 409 `bulk_preview_stale` with the new preview when the hash differs; see design 4.7.
#[allow(clippy::too_many_lines)]
pub async fn bulk_award(
    ctx: &AppContext,
    w: WriteActor<'_>,
    event_pid: &str,
    body: &BulkBody,
) -> Result<WriteOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let event_pid = parse_pid(event_pid, || AppError::NotFound)?;
    let input = parse_bulk(body)?;
    let preview_hash = parse_preview_hash(body.preview_hash.as_deref())?;
    let reason = parse_reason(body.internal_reason.as_deref())?;
    let key = idempotency::parse_key(body.idempotency_key.as_deref())?;
    let evidence = parse_evidence(&body.evidence)?;
    let hash = idempotency::request_hash(
        "bulk_award",
        &[event_pid],
        &CanonicalWrite {
            row: &BulkAwardInput {
                bulk: &input,
                preview_hash: &preview_hash,
            },
            internal_reason: &reason,
            evidence: &evidence,
        },
    )?;

    let event = event_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let member_ids: Vec<i64> = users::Entity::find()
        .filter(users::Column::Pid.is_in(input.member_ids.clone()))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| u.id)
        .collect();
    precheck_evidence(ctx, w.user_id, &evidence).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let locks = EventLocks::key_share(&tx, &[event.id]).await?;
    let guarded = guard(&tx, &w, &member_ids, Capability::Manage).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, false).await;
    }
    if !locks.contains(event.id) {
        return Err(AppError::NotFound);
    }
    require_step_up(&tx, &settings, &guarded.actor, &w).await?;
    let file_rows = lock_evidence(&tx, guarded.actor.id, &evidence).await?;
    ledger_lock(&tx, &locks).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, true).await;
    }

    let event = event_by_id(&tx, event.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let plan = plan_bulk(&tx, guarded.actor.id, &event, &input).await?;
    if plan.view.preview_hash != preview_hash {
        tracing::info!(event = %event.pid, "bulk award preview is stale");
        return Err(AppError::BulkPreviewStale {
            preview: to_json(&plan.view)?,
        });
    }
    let mut rows: Vec<NewEntry> = plan
        .will_award
        .iter()
        .map(|(user_id, _)| {
            admin_row(
                guarded.actor.id,
                *user_id,
                EntryType::Award,
                input.kind_enum,
                plan.view.points_each,
                Some(&event),
                event.starts_at,
                input.public_description.clone(),
                &reason,
                plan.rule_id,
            )
        })
        .collect();
    let excluded = plan.view.members.len() - plan.will_award.len();

    let op_pid = Uuid::new_v4();
    let result = AdminContributionBulkAwardResultView {
        operation_id: op_pid,
        awarded: plan.view.totals.will_award,
        points: plan.view.totals.points,
        entries: rows.iter().filter_map(|r| r.pid).collect(),
    };
    let result_json = to_json(&result)?;
    let op_id = insert_operation(
        &tx,
        &NewOperation {
            pid: op_pid,
            operation_type: "bulk_award",
            actor_user_id: guarded.actor.id,
            key,
            hash: &hash,
            member_user_id: None,
            event_id: Some(event.id),
            internal_reason: &reason,
            result: &result_json,
        },
    )
    .await?;
    attach_evidence(&tx, op_id, guarded.actor.id, &file_rows, &evidence.urls).await?;
    let changes = write_rows(&tx, &locks, &mut rows, op_id).await?;
    admin_audit_logs::Model::record_in_tx(
        &tx,
        guarded.actor.id,
        event.pid,
        AuditPayload::ContributionBulkAwarded {
            operation_pid: op_pid,
            kind: input.kind.to_string(),
            points_each: plan.view.points_each,
            awarded_count: rows.len(),
            excluded_count: excluded,
            total_points: plan.view.totals.points,
            internal_reason: reason.clone(),
            evidence_count: evidence.count(),
        },
    )
    .await?;
    tx.commit().await?;
    publish(ctx, &changes);
    Ok(WriteOutcome {
        result: result_json,
        replayed: false,
    })
}

// ---------------------------------------------------------------------------------------------
// Rule version
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
struct RuleInput {
    kind: &'static str,
    points: Option<i32>,
    enabled: bool,
    effective_from: String,
    #[serde(skip)]
    kind_enum: ContributionKind,
    #[serde(skip)]
    at: DateTime<FixedOffset>,
}

fn parse_rule(body: &RuleBody) -> Result<RuleInput, AppError> {
    let kind = body
        .kind
        .as_deref()
        .map(str::trim)
        .and_then(ContributionKind::parse)
        .filter(|k| *k != ContributionKind::Adjustment)
        .ok_or_else(|| AppError::validation("kind", "invalid", "Unknown contribution kind."))?;
    let enabled = body
        .enabled
        .ok_or_else(|| AppError::validation("enabled", "required", "enabled is required."))?;
    let points = if kind == ContributionKind::SpecialContribution {
        if body.points.is_some() {
            return Err(AppError::validation(
                "points",
                "not_allowed",
                "Special contributions have no fixed points.",
            ));
        }
        None
    } else if body.points.is_none() && !enabled {
        None
    } else {
        Some(parse_points(body.points, 1, 1000)?)
    };
    let at = parse_time("effective_from", body.effective_from.as_deref())?;
    let current = now();
    if at < current - Duration::seconds(60) || at > current + Duration::days(366) {
        return Err(out_of_range(
            "effective_from",
            "effective_from must be between one minute ago and 366 days from now.",
        ));
    }
    Ok(RuleInput {
        kind: kind.as_str(),
        points,
        enabled,
        effective_from: rfc3339(at),
        kind_enum: kind,
        at,
    })
}

async fn insert_rule(
    tx: &DatabaseTransaction,
    pid: Uuid,
    rule: &RuleVersion,
    actor_id: i64,
    operation_id: i64,
    reason: &str,
) -> Result<i64, AppError> {
    let row = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO contribution_rules (pid, kind, points, enabled, effective_from, created_by,
                 operation_id, reason)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             RETURNING id",
            [
                pid.into(),
                rule.kind.as_str().into(),
                rule.points.into(),
                rule.enabled.into(),
                rule.effective_from.into(),
                actor_id.into(),
                operation_id.into(),
                reason.into(),
            ],
        ))
        .await?
        .ok_or_else(|| AppError::Internal("contribution rule insert returned no row".into()))?;
    Ok(row.try_get("", "id")?)
}

/// The points a disabling version stores: the points in force at `at` (the CHECK requires
/// points for every kind but `special_contribution`).
async fn carried_points<C: ConnectionTrait>(
    db: &C,
    kind: ContributionKind,
    at: DateTime<FixedOffset>,
) -> Result<Option<i32>, AppError> {
    if kind == ContributionKind::SpecialContribution {
        return Ok(None);
    }
    let current = rules::rule_at(db, kind, at).await?.and_then(|r| r.points);
    current.map(Some).ok_or_else(|| {
        AppError::validation("points", "required", "Points are required for this kind.")
    })
}

/// `POST /api/v1/admin/contributions/rules` (`configure`). Takes the ledger lock so that rule
/// changes serialize with planning.
///
/// # Errors
/// 409 `contribution_rule_version_exists` for a duplicate `(kind, effective_from)`.
pub async fn create_rule_version(
    ctx: &AppContext,
    w: WriteActor<'_>,
    body: &RuleBody,
) -> Result<WriteOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let input = parse_rule(body)?;
    let reason = parse_reason(body.internal_reason.as_deref())?;
    let key = idempotency::parse_key(body.idempotency_key.as_deref())?;
    let hash = idempotency::request_hash(
        "rule_version",
        &[],
        &CanonicalWrite {
            row: &input,
            internal_reason: &reason,
            evidence: &EvidenceInput::default(),
        },
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let locks = EventLocks::default();
    let guarded = guard(&tx, &w, &[], Capability::Configure).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, false).await;
    }
    require_step_up(&tx, &settings, &guarded.actor, &w).await?;
    ledger_lock(&tx, &locks).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, true).await;
    }
    let points = match input.points {
        Some(points) => Some(points),
        None => carried_points(&tx, input.kind_enum, input.at).await?,
    };
    let rule = RuleVersion {
        id: None,
        pid: None,
        kind: input.kind_enum,
        points,
        enabled: input.enabled,
        effective_from: input.at,
    };
    let op_pid = Uuid::new_v4();
    let rule_pid = Uuid::new_v4();
    let result = AdminContributionOperationResultView {
        operation_id: op_pid,
        operation_type: "rule_version".to_string(),
        member_id: None,
        entries: Vec::new(),
        tier_changes: Vec::new(),
        total_after: None,
        rule_id: Some(rule_pid),
        evidence_count: 0,
    };
    let result_json = to_json(&result)?;
    let op_id = insert_operation(
        &tx,
        &NewOperation {
            pid: op_pid,
            operation_type: "rule_version",
            actor_user_id: guarded.actor.id,
            key,
            hash: &hash,
            member_user_id: None,
            event_id: None,
            internal_reason: &reason,
            result: &result_json,
        },
    )
    .await?;
    insert_rule(&tx, rule_pid, &rule, guarded.actor.id, op_id, &reason).await?;
    admin_audit_logs::Model::record_in_tx(
        &tx,
        guarded.actor.id,
        rule_pid,
        AuditPayload::ContributionRuleVersioned {
            operation_pid: op_pid,
            rule_pid,
            kind: input.kind.to_string(),
            points,
            enabled: input.enabled,
            effective_from: input.effective_from.clone(),
            internal_reason: reason.clone(),
        },
    )
    .await?;
    tx.commit().await?;
    realtime::notify_audit_logged(ctx);
    Ok(WriteOutcome {
        result: result_json,
        replayed: false,
    })
}

// ---------------------------------------------------------------------------------------------
// Re-score
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
struct RescoreInput {
    kind: &'static str,
    effective_from: String,
    points: Option<i32>,
    enabled: bool,
    #[serde(skip)]
    kind_enum: ContributionKind,
    #[serde(skip)]
    at: DateTime<FixedOffset>,
}

fn parse_rescore(body: &RescoreBody) -> Result<RescoreInput, AppError> {
    let raw = body.kind.as_deref().map(str::trim).unwrap_or("");
    let kind = ContributionKind::parse(raw)
        .ok_or_else(|| AppError::validation("kind", "invalid", "Unknown contribution kind."))?;
    if matches!(
        kind,
        ContributionKind::OrganizerDuty
            | ContributionKind::SpecialContribution
            | ContributionKind::Adjustment
    ) {
        return Err(AppError::ContributionKindNotAllowed {
            kind: kind.as_str(),
        });
    }
    let at = parse_time("effective_from", body.effective_from.as_deref())?;
    if at <= min_contribution_time() || at >= now() {
        return Err(out_of_range(
            "effective_from",
            "effective_from must be after 2000-01-01 and before now.",
        ));
    }
    let (points, enabled) = match (body.points, body.enabled) {
        (Some(_), None | Some(true)) => (Some(parse_points(body.points, 1, 1000)?), true),
        (None, Some(false)) => (None, false),
        _ => {
            return Err(AppError::validation(
                "points",
                "invalid",
                "Give either points (1 to 1000) or enabled: false.",
            ))
        }
    };
    Ok(RescoreInput {
        kind: kind.as_str(),
        effective_from: rfc3339(at),
        points,
        enabled,
        kind_enum: kind,
        at,
    })
}

async fn window_end<C: ConnectionTrait>(
    db: &C,
    kind: ContributionKind,
    from: DateTime<FixedOffset>,
) -> Result<Option<DateTime<FixedOffset>>, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT MIN(effective_from) AS next FROM contribution_rules
              WHERE kind = $1 AND effective_from > $2",
            [kind.as_str().into(), from.into()],
        ))
        .await?;
    Ok(row
        .map(|r| r.try_get::<Option<DateTime<FixedOffset>>>("", "next"))
        .transpose()?
        .flatten())
}

const WINDOW_AWARDS_SQL: &str = "SELECT e.id, e.event_id, e.member_user_id
       FROM contribution_entries e
      WHERE e.kind = $1 AND e.entry_type = 'award'
        AND e.contributed_at >= $2 AND ($3::timestamptz IS NULL OR e.contributed_at < $3)
        AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id)
      ORDER BY e.id";

/// Active awards of the kind in the window: `(entry id, event id, member id)`.
async fn window_awards<C: ConnectionTrait>(
    db: &C,
    kind: ContributionKind,
    from: DateTime<FixedOffset>,
    end: Option<DateTime<FixedOffset>>,
) -> Result<Vec<(i64, Option<i64>, i64)>, AppError> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            WINDOW_AWARDS_SQL,
            [kind.as_str().into(), from.into(), end.into()],
        ))
        .await?;
    rows.iter()
        .map(|r| {
            Ok((
                r.try_get("", "id")?,
                r.try_get("", "event_id")?,
                r.try_get("", "member_user_id")?,
            ))
        })
        .collect()
}

struct RescorePlan {
    view: AdminContributionRescorePreviewView,
    rule: RuleVersion,
    /// Each affected award's reversal, followed by its replacement when the kind stays enabled
    /// (`new_awards` holds the replacements' indices).
    rows: Vec<NewEntry>,
    new_awards: Vec<usize>,
    replaced_count: usize,
    fallback: Vec<NewEntry>,
}

#[allow(clippy::too_many_lines)]
async fn plan_rescore<C: ConnectionTrait>(
    db: &C,
    actor_id: i64,
    input: &RescoreInput,
    limit: u32,
) -> Result<RescorePlan, AppError> {
    let limit_rows = usize::try_from(limit).unwrap_or(usize::MAX);
    let timeline = RuleTimeline::load(db).await?;
    let points = match input.points {
        Some(points) => Some(points),
        None => carried_points(db, input.kind_enum, input.at).await?,
    };
    let rule = RuleVersion {
        id: None,
        pid: None,
        kind: input.kind_enum,
        points,
        enabled: input.enabled,
        effective_from: input.at,
    };
    let backdated = timeline.with_backdated(rule.clone());
    let end = window_end(db, input.kind_enum, input.at).await?;
    let window = window_awards(db, input.kind_enum, input.at, end).await?;
    if window.len() > limit_rows {
        return Err(AppError::RescoreTooLarge { limit: limit_rows });
    }
    let ids: Vec<i64> = window.iter().map(|w| w.0).collect();
    let awards = if ids.is_empty() {
        Vec::new()
    } else {
        contribution_entries::Entity::find()
            .filter(contribution_entries::Column::Id.is_in(ids))
            .order_by_asc(contribution_entries::Column::Id)
            .all(db)
            .await?
    };

    let new_points = if input.enabled { points } else { None };
    let mut rows: Vec<NewEntry> = Vec::new();
    let mut new_awards = Vec::new();
    let mut affected: Vec<&contribution_entries::Model> = Vec::new();
    for award in &awards {
        if new_points == Some(award.points) {
            continue;
        }
        affected.push(award);
        let mut reversal =
            NewEntry::reversal_of(award, Origin::System, Some(SystemReason::Rescore))?;
        reversal.pid = Some(Uuid::new_v4());
        rows.push(reversal);
        if let Some(points) = new_points {
            let admin = award.origin == Origin::Admin.as_str();
            let mut replacement = NewEntry {
                pid: Some(Uuid::new_v4()),
                member_user_id: award.member_user_id,
                entry_type: EntryType::Award,
                kind: input.kind_enum,
                points,
                source_type: award.source_type.as_deref().and_then(SourceType::parse),
                source_id: award.source_id,
                source_generation: award.source_generation.map(|g| g + 1),
                event_id: award.event_id,
                event_pid: award.event_pid,
                event_title_snapshot: award.event_title_snapshot.clone(),
                contributed_at: award.contributed_at,
                public_description: award.public_description.clone(),
                internal_reason: None,
                system_reason: Some(SystemReason::Rescore),
                origin: Origin::System,
                created_by_user_id: None,
                operation_id: None,
                rule_id: None,
                reverses_entry_id: None,
                replaces_entry_id: Some(award.id),
                backfill_run_id: None,
            };
            if admin {
                replacement.origin = Origin::Admin;
                replacement.created_by_user_id = Some(actor_id);
            }
            new_awards.push(rows.len());
            rows.push(replacement);
        }
    }
    let replaced_count = affected.len();

    // Tier fallbacks when a presence kind is disabled for the window.
    let mut fallback = Vec::new();
    if !input.enabled && input.kind_enum.is_presence_tier() {
        let pairs: BTreeSet<(i64, i64)> = affected
            .iter()
            .filter_map(|a| a.event_id.map(|e| (a.member_user_id, e)))
            .collect();
        let event_ids: Vec<i64> = pairs
            .iter()
            .map(|(_, e)| *e)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !event_ids.is_empty() {
            let plan = reconcile::plan_events_with_pending(
                db,
                &event_ids,
                &backdated,
                &pending_models(&rows),
            )
            .await?;
            for mut row in plan.rows {
                let Some(event_id) = row.event_id else {
                    continue;
                };
                if row.kind.is_presence_tier()
                    && row.kind != input.kind_enum
                    && pairs.contains(&(row.member_user_id, event_id))
                {
                    row.pid = Some(Uuid::new_v4());
                    row.origin = Origin::System;
                    row.system_reason = Some(SystemReason::Rescore);
                    row.created_by_user_id = None;
                    row.backfill_run_id = None;
                    fallback.push(row);
                }
            }
        }
    }
    let row_count = rows.len() + fallback.len();
    if row_count > limit_rows {
        return Err(AppError::RescoreTooLarge { limit: limit_rows });
    }

    let mut member_ids: BTreeSet<i64> = rows.iter().map(|r| r.member_user_id).collect();
    member_ids.extend(fallback.iter().map(|r| r.member_user_id));
    let people: HashMap<i64, AdminContributionUserRefView> = if member_ids.is_empty() {
        HashMap::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(member_ids.iter().copied().collect::<Vec<_>>()))
            .all(db)
            .await?
            .into_iter()
            .map(|u| {
                (
                    u.id,
                    AdminContributionUserRefView {
                        id: u.pid,
                        name: u.name,
                    },
                )
            })
            .collect()
    };
    let person = |id: i64| {
        people
            .get(&id)
            .cloned()
            .unwrap_or(AdminContributionUserRefView {
                id: Uuid::nil(),
                name: String::new(),
            })
    };
    let affected_views: Vec<AdminContributionRescoreRowView> = affected
        .iter()
        .map(|a| AdminContributionRescoreRowView {
            entry_id: a.pid,
            member: person(a.member_user_id),
            kind: a.kind.clone(),
            origin: a.origin.clone(),
            event_id: a.event_pid,
            contributed_at: rfc3339(a.contributed_at),
            old_points: a.points,
            new_points,
        })
        .collect();
    let fallback_views: Vec<AdminContributionRescoreFallbackView> = fallback
        .iter()
        .map(|r| AdminContributionRescoreFallbackView {
            member: person(r.member_user_id),
            kind: r.kind.as_str().to_string(),
            entry_type: r.entry_type.as_str().to_string(),
            points: r.points,
            event_id: r.event_pid,
        })
        .collect();
    let mut hashed_affected: Vec<(String, Option<i32>)> = affected_views
        .iter()
        .map(|a| (a.entry_id.to_string(), a.new_points))
        .collect();
    hashed_affected.sort();
    let mut hashed_fallback: Vec<String> = fallback
        .iter()
        .map(|r| {
            json!([
                person(r.member_user_id).id,
                r.kind.as_str(),
                r.entry_type.as_str(),
                r.points,
                r.event_pid,
                r.source_id,
            ])
            .to_string()
        })
        .collect();
    hashed_fallback.sort();
    let points_or_disabled = if input.enabled {
        json!(input.points)
    } else {
        json!("disabled")
    };
    let preview_hash = sha256_hex(&json!([
        input.kind,
        input.effective_from,
        points_or_disabled,
        hashed_affected,
        hashed_fallback
    ]));
    let actor_affected = member_ids.contains(&actor_id);
    let points_delta = net_points(&rows) + net_points(&fallback);
    Ok(RescorePlan {
        view: AdminContributionRescorePreviewView {
            kind: input.kind.to_string(),
            effective_from: input.effective_from.clone(),
            window_end: end.map(rfc3339),
            points: input.points,
            enabled: input.enabled,
            affected: affected_views,
            fallback_rows: fallback_views,
            row_count: u32::try_from(row_count).unwrap_or(u32::MAX),
            points_delta,
            actor_affected,
            preview_hash,
        },
        rule,
        rows,
        new_awards,
        replaced_count,
        fallback,
    })
}

/// `POST /api/v1/admin/contributions/rescore/preview` (`configure`). Writes nothing; one
/// `REPEATABLE READ READ ONLY` transaction, no locks.
///
/// # Errors
/// 400 for invalid input; 409 `rescore_too_large`.
pub async fn rescore_preview(
    ctx: &AppContext,
    actor_id: i64,
    body: &RescoreBody,
) -> Result<AdminContributionRescorePreviewView, AppError> {
    let settings = AppSettings::get(ctx)?;
    let input = parse_rescore(body)?;
    let tx = super::admin_reads::begin_read(ctx).await?;
    access::require_capability(&tx, actor_id, Capability::Configure).await?;
    let plan = plan_rescore(
        &tx,
        actor_id,
        &input,
        settings.contributions.rescore_max_rows,
    )
    .await?;
    tx.commit().await?;
    Ok(plan.view)
}

#[derive(Serialize)]
struct RescoreApplyInput<'a> {
    rescore: &'a RescoreInput,
    preview_hash: &'a str,
}

/// `POST /api/v1/admin/contributions/rescore` (`configure`).
///
/// # Errors
/// 409 `rescore_preview_stale` with the new preview; 403 when the actor's rows are affected;
/// 503 when an event the re-plan adds cannot be locked `NOWAIT`.
#[allow(clippy::too_many_lines)]
pub async fn rescore_apply(
    ctx: &AppContext,
    w: WriteActor<'_>,
    body: &RescoreBody,
) -> Result<WriteOutcome, AppError> {
    let settings = AppSettings::get(ctx)?;
    let input = parse_rescore(body)?;
    let preview_hash = parse_preview_hash(body.preview_hash.as_deref())?;
    let reason = parse_reason(body.internal_reason.as_deref())?;
    let key = idempotency::parse_key(body.idempotency_key.as_deref())?;
    let hash = idempotency::request_hash(
        "rescore",
        &[],
        &CanonicalWrite {
            row: &RescoreApplyInput {
                rescore: &input,
                preview_hash: &preview_hash,
            },
            internal_reason: &reason,
            evidence: &EvidenceInput::default(),
        },
    )?;

    // The window's events and members, read before any lock (design 4.7, R3-4).
    let end = window_end(&ctx.db, input.kind_enum, input.at).await?;
    let window = window_awards(&ctx.db, input.kind_enum, input.at, end).await?;
    let event_ids: Vec<i64> = window.iter().filter_map(|w| w.1).collect();
    let member_ids: Vec<i64> = window
        .iter()
        .map(|w| w.2)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let tx = begin_locking_tx(&ctx.db).await?;
    let mut locks = EventLocks::key_share(&tx, &event_ids).await?;
    let guarded = guard(&tx, &w, &member_ids, Capability::Configure).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, false).await;
    }
    require_step_up(&tx, &settings, &guarded.actor, &w).await?;
    self_check(&guarded, member_ids.iter().copied())?;
    ledger_lock(&tx, &locks).await?;
    if let Some(replay) = idempotency::lookup(&tx, guarded.actor.id, key, &hash).await? {
        return finish_replay(tx, replay, true).await;
    }

    let mut plan = plan_rescore(
        &tx,
        guarded.actor.id,
        &input,
        settings.contributions.rescore_max_rows,
    )
    .await?;
    if plan.view.actor_affected {
        tracing::warn!(actor = %guarded.actor.pid, "re-score touches the actor's own rows");
        return Err(AppError::ContributionSelfAdjustmentForbidden);
    }
    if plan.view.preview_hash != preview_hash {
        tracing::info!(kind = input.kind, "re-score preview is stale");
        return Err(AppError::RescorePreviewStale {
            preview: to_json(&plan.view)?,
        });
    }
    // An award created between the pre-read and the ledger lock names an event this transaction
    // did not lock: lock it NOWAIT so it never waits while holding the ledger lock.
    let extra: BTreeSet<i64> = plan
        .rows
        .iter()
        .chain(plan.fallback.iter())
        .filter_map(|r| r.event_id)
        .filter(|id| !locks.contains(*id))
        .collect();
    for event_id in extra {
        match locks.try_add_nowait(&tx, event_id).await {
            Ok(true) => {}
            Ok(false) => {
                return Err(AppError::ServiceUnavailable(
                    "an event of the re-score was deleted meanwhile".to_string(),
                ))
            }
            Err(err) => {
                tracing::warn!(event_id, "re-score could not lock an added event");
                return Err(err.into());
            }
        }
    }

    let op_pid = Uuid::new_v4();
    let rule_pid = Uuid::new_v4();
    let award_count = plan.new_awards.len();
    let mut rows = std::mem::take(&mut plan.rows);
    rows.extend(std::mem::take(&mut plan.fallback));
    let fallback_rows: Vec<NewEntry> = rows[plan.replaced_count + award_count..].to_vec();
    let result = AdminContributionRescoreResultView {
        operation_id: op_pid,
        rule_id: rule_pid,
        replaced_count: u32::try_from(plan.replaced_count).unwrap_or(u32::MAX),
        award_count: u32::try_from(award_count).unwrap_or(u32::MAX),
        row_count: plan.view.row_count,
        points_delta: plan.view.points_delta,
    };
    let result_json = to_json(&result)?;
    let op_id = insert_operation(
        &tx,
        &NewOperation {
            pid: op_pid,
            operation_type: "rescore",
            actor_user_id: guarded.actor.id,
            key,
            hash: &hash,
            member_user_id: None,
            event_id: None,
            internal_reason: &reason,
            result: &result_json,
        },
    )
    .await?;
    let rule_id = insert_rule(&tx, rule_pid, &plan.rule, guarded.actor.id, op_id, &reason).await?;
    for index in &plan.new_awards {
        rows[*index].rule_id = Some(rule_id);
    }
    let changes = write_rows(&tx, &locks, &mut rows, op_id).await?;
    let pids: HashMap<i64, Uuid> = if fallback_rows.is_empty() {
        HashMap::new()
    } else {
        users::Entity::find()
            .filter(
                users::Column::Id.is_in(
                    fallback_rows
                        .iter()
                        .map(|r| r.member_user_id)
                        .collect::<Vec<_>>(),
                ),
            )
            .all(&tx)
            .await?
            .into_iter()
            .map(|u| (u.id, u.pid))
            .collect()
    };
    admin_audit_logs::Model::record_in_tx(
        &tx,
        guarded.actor.id,
        rule_pid,
        AuditPayload::ContributionRescored {
            operation_pid: op_pid,
            rule_pid,
            kind: input.kind.to_string(),
            points: plan.rule.points,
            enabled: input.enabled,
            effective_from: input.effective_from.clone(),
            window_end: plan.view.window_end.clone(),
            replaced_count: plan.replaced_count,
            award_count,
            points_delta: plan.view.points_delta,
            internal_reason: reason.clone(),
            tier_changes: fallback_rows
                .iter()
                .map(|r| {
                    tier_change(
                        r,
                        pids.get(&r.member_user_id)
                            .copied()
                            .unwrap_or_else(Uuid::nil),
                    )
                })
                .collect(),
        },
    )
    .await?;
    tx.commit().await?;
    publish(ctx, &changes);
    Ok(WriteOutcome {
        result: result_json,
        replayed: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(entry_type: &str, kind: Option<&str>, points: Option<i64>) -> EntryBody {
        EntryBody {
            entry_type: Some(entry_type.to_string()),
            kind: kind.map(str::to_string),
            points,
            contributed_at: Some("2026-01-10T10:00:00+07:00".to_string()),
            public_description: Some("  Helped at the door  ".to_string()),
            ..EntryBody::default()
        }
    }

    #[test]
    fn manual_rows_follow_the_validation_table() {
        let row = parse_manual_row(&body("award", Some("special_contribution"), Some(15))).unwrap();
        assert_eq!(row.points, Some(15));
        assert_eq!(row.contributed_at, "2026-01-10T03:00:00Z");
        assert_eq!(
            row.public_description.as_deref(),
            Some("Helped at the door")
        );
        assert!(parse_manual_row(&body("award", Some("organizer_duty"), Some(40))).is_err());
        assert!(parse_manual_row(&body("award", Some("organizer_duty"), None)).is_ok());
        assert!(matches!(
            parse_manual_row(&body("award", Some("event_attendance"), None)),
            Err(AppError::ContributionKindNotAllowed {
                kind: "event_attendance"
            })
        ));
        assert!(
            parse_manual_row(&body("award", Some("special_contribution"), Some(1001))).is_err()
        );
        assert!(parse_manual_row(&body("adjustment", None, Some(0))).is_err());
        assert!(parse_manual_row(&body("adjustment", None, Some(-1000))).is_ok());
        let mut no_description = body("adjustment", None, Some(-5));
        no_description.public_description = None;
        assert!(parse_manual_row(&no_description).is_err());
        let mut bad_event = body("adjustment", None, Some(5));
        bad_event.event_id = Some("nope".to_string());
        assert!(matches!(
            parse_manual_row(&bad_event),
            Err(AppError::NotFound)
        ));
        let mut early = body("adjustment", None, Some(5));
        early.contributed_at = Some("1999-12-31T00:00:00Z".to_string());
        assert!(parse_manual_row(&early).is_err());
    }

    #[test]
    fn evidence_items_are_validated_and_canonical() {
        let id = Uuid::new_v4();
        let items = vec![
            EvidenceItemBody {
                evidence_id: Some(id.to_string()),
                url: None,
            },
            EvidenceItemBody {
                evidence_id: Some(id.to_string()),
                url: None,
            },
            EvidenceItemBody {
                evidence_id: None,
                url: Some("https://example.com/photo".to_string()),
            },
        ];
        let evidence = parse_evidence(&items).unwrap();
        assert_eq!(evidence.file_ids, vec![id]);
        assert_eq!(evidence.count(), 2);
        assert!(matches!(
            parse_evidence(&[EvidenceItemBody {
                evidence_id: Some("x".into()),
                url: None
            }]),
            Err(AppError::EvidenceNotFound)
        ));
        assert!(parse_evidence(&[EvidenceItemBody::default()]).is_err());
        assert!(parse_evidence(&[EvidenceItemBody {
            evidence_id: None,
            url: Some("http://example.com".into())
        }])
        .is_err());
        let four: Vec<EvidenceItemBody> = (0..4)
            .map(|i| EvidenceItemBody {
                evidence_id: None,
                url: Some(format!("https://example.com/{i}")),
            })
            .collect();
        assert!(parse_evidence(&four).is_err());
    }

    #[test]
    fn negative_totals_are_refused_only_when_the_operation_lowers_them() {
        assert!(check_not_negative(5, -5).is_ok());
        assert!(matches!(
            check_not_negative(5, -6),
            Err(AppError::ContributionTotalNegative { total_after: -1 })
        ));
        assert!(check_not_negative(-20, 5).is_ok());
    }
}
