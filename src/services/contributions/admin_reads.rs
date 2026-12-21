//! Admin contribution read endpoints (design 4.7 "Read endpoints"). Every read runs in one
//! `REPEATABLE READ READ ONLY` transaction and requires `contributions.view` (or a capability
//! that includes it), except `GET /access`, which any admin may call.

use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{app::AppContext, controller::views::pagination::PagerMeta};
use sea_orm::{
    AccessMode, ConnectionTrait, DatabaseTransaction, DbBackend, IsolationLevel, QueryResult,
    Statement, TransactionTrait, Value,
};
use uuid::Uuid;

use super::{
    access::{self, Capability},
    admin::{evaluate_source, latest_award, SourceRef},
    rules::RuleTimeline,
    ContributionKind, SourceType, PUBLIC_ELIGIBILITY_SQL,
};
use crate::{
    errors::AppError,
    extractors::listing::{ilike_pattern, PageParams},
    views::{
        common::{rfc3339, ListResponse},
        contributions::{
            AdminContributionAccessView, AdminContributionBulkCandidateView,
            AdminContributionEntryView, AdminContributionEventRefView,
            AdminContributionEvidenceView, AdminContributionHolderView,
            AdminContributionKindTotalView, AdminContributionMemberRowView,
            AdminContributionMemberSummaryView, AdminContributionMemberView,
            AdminContributionNegativeBalanceView, AdminContributionOperationRefView,
            AdminContributionOperationView, AdminContributionQueueItemView,
            AdminContributionQueueView, AdminContributionRuleView, AdminContributionRunView,
            AdminContributionSourceView, AdminContributionUserRefView,
        },
    },
};

/// Sources listed per member request.
const SOURCES_LIMIT: i64 = 500;
/// Queue rows shown by `GET /queue`.
const QUEUE_ITEMS: i64 = 50;

/// Open the `REPEATABLE READ READ ONLY` transaction of an admin read or preview.
///
/// # Errors
/// A database error.
pub async fn begin_read(ctx: &AppContext) -> Result<DatabaseTransaction, AppError> {
    Ok(ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?)
}

async fn begin_view(ctx: &AppContext, actor_id: i64) -> Result<DatabaseTransaction, AppError> {
    let tx = begin_read(ctx).await?;
    access::require_capability(&tx, actor_id, Capability::View).await?;
    Ok(tx)
}

fn limit_offset(page: &PageParams) -> (i64, i64) {
    let limit = i64::try_from(page.page_size).unwrap_or(100);
    let offset = i64::try_from(page.page.saturating_sub(1).saturating_mul(page.page_size))
        .unwrap_or(i64::MAX);
    (limit, offset)
}

fn pager(page: &PageParams, total_items: i64) -> PagerMeta {
    let total_items = u64::try_from(total_items).unwrap_or(0);
    PagerMeta {
        page: page.page,
        page_size: page.page_size,
        total_pages: total_items.div_ceil(page.page_size.max(1)),
        total_items,
    }
}

async fn count<C: ConnectionTrait>(
    db: &C,
    sql: String,
    values: Vec<Value>,
) -> Result<i64, AppError> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            values,
        ))
        .await?;
    Ok(row
        .map(|r| r.try_get::<i64>("", "n"))
        .transpose()?
        .unwrap_or(0))
}

async fn all<C: ConnectionTrait>(
    db: &C,
    sql: impl Into<String>,
    values: Vec<Value>,
) -> Result<Vec<QueryResult>, AppError> {
    Ok(db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql.into(),
            values,
        ))
        .await?)
}

fn user_ref(
    row: &QueryResult,
    pid: &str,
    name: &str,
) -> Result<Option<AdminContributionUserRefView>, AppError> {
    let id: Option<Uuid> = row.try_get("", pid)?;
    let name: Option<String> = row.try_get("", name)?;
    Ok(id.map(|id| AdminContributionUserRefView {
        id,
        name: name.unwrap_or_default(),
    }))
}

async fn member_id_by_pid<C: ConnectionTrait>(db: &C, raw: &str) -> Result<i64, AppError> {
    let pid = Uuid::parse_str(raw.trim()).map_err(|_| AppError::NotFound)?;
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM users WHERE pid = $1",
            [pid.into()],
        ))
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(row.try_get("", "id")?)
}

/// `GET /access`: the caller's capabilities (any admin).
///
/// # Errors
/// A database error.
pub async fn access_view(
    ctx: &AppContext,
    actor_id: i64,
) -> Result<AdminContributionAccessView, AppError> {
    let held = access::held(&ctx.db, actor_id).await?;
    Ok(AdminContributionAccessView {
        capabilities: held
            .as_slice()
            .iter()
            .map(|c| c.as_str().to_string())
            .collect(),
        can_view: held.allows(Capability::View),
        can_manage: held.allows(Capability::Manage),
        can_configure: held.allows(Capability::Configure),
    })
}

/// `GET /holders`.
///
/// # Errors
/// 403 without `contributions.view`; a database error.
pub async fn holders(
    ctx: &AppContext,
    actor_id: i64,
) -> Result<Vec<AdminContributionHolderView>, AppError> {
    let tx = begin_view(ctx, actor_id).await?;
    let rows = access::list(&tx).await?;
    tx.commit().await?;
    Ok(rows
        .into_iter()
        .map(|g| AdminContributionHolderView {
            grant_id: g.grant_pid,
            user: AdminContributionUserRefView {
                id: g.user_pid,
                name: g.user_name,
            },
            email: g.user_email,
            capability: g.capability,
            grant_reason: g.grant_reason,
            granted_at: rfc3339(g.granted_at),
        })
        .collect())
}

/// `GET /members?q=&page=&page_size=`: name or e-mail search with totals, highest total first.
///
/// # Errors
/// 400 for a `q` over 100 characters; 403 without `contributions.view`.
pub async fn members(
    ctx: &AppContext,
    actor_id: i64,
    q: Option<&str>,
    page: &PageParams,
) -> Result<ListResponse<AdminContributionMemberRowView>, AppError> {
    let q = q.map(str::trim).filter(|s| !s.is_empty());
    if q.is_some_and(|q| q.chars().count() > 100) {
        return Err(AppError::validation(
            "q",
            "length",
            "The search may be at most 100 characters.",
        ));
    }
    let pattern: Option<String> = q.map(ilike_pattern);
    let tx = begin_view(ctx, actor_id).await?;
    let filter =
        "($1::text IS NULL OR u.name ILIKE $1 ESCAPE '\\' OR u.email ILIKE $1 ESCAPE '\\')";
    let total = count(
        &tx,
        format!("SELECT COUNT(*)::bigint AS n FROM users u WHERE {filter}"),
        vec![pattern.clone().into()],
    )
    .await?;
    let (limit, offset) = limit_offset(page);
    let rows = all(
        &tx,
        format!(
            "SELECT u.pid, u.name, u.email, u.status,
                    COALESCE(t.total, 0)::bigint AS total, COALESCE(t.n, 0)::bigint AS n
               FROM users u
               LEFT JOIN (SELECT member_user_id, SUM(points)::bigint AS total, COUNT(*)::bigint AS n
                            FROM contribution_entries GROUP BY member_user_id) t
                 ON t.member_user_id = u.id
              WHERE {filter}
              ORDER BY COALESCE(t.total, 0) DESC, u.name, u.id
              LIMIT $2 OFFSET $3"
        ),
        vec![pattern.into(), limit.into(), offset.into()],
    )
    .await?;
    tx.commit().await?;
    let data = rows
        .iter()
        .map(|r| {
            Ok(AdminContributionMemberRowView {
                id: r.try_get("", "pid")?,
                name: r.try_get("", "name")?,
                email: r.try_get("", "email")?,
                status: r.try_get("", "status")?,
                total: r.try_get("", "total")?,
                entry_count: r.try_get("", "n")?,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(ListResponse {
        data,
        meta: pager(page, total),
    })
}

/// `GET /members/{member_id}`: total, breakdown and the negative flag.
///
/// # Errors
/// 404 for an unknown member; 403 without `contributions.view`.
pub async fn member_summary(
    ctx: &AppContext,
    actor_id: i64,
    member_pid: &str,
) -> Result<AdminContributionMemberSummaryView, AppError> {
    let tx = begin_view(ctx, actor_id).await?;
    let member_id = member_id_by_pid(&tx, member_pid).await?;
    let row = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            format!(
                "SELECT u.pid, u.name, u.email, u.status, u.public_profile_enabled,
                        COALESCE(s.opted_in, FALSE) AS opted_in,
                        ({PUBLIC_ELIGIBILITY_SQL}) AS eligible,
                        (SELECT COALESCE(SUM(points), 0)::bigint FROM contribution_entries
                          WHERE member_user_id = u.id) AS total,
                        (SELECT COUNT(*)::bigint FROM contribution_entries
                          WHERE member_user_id = u.id) AS n
                   FROM users u
                   LEFT JOIN member_leaderboard_settings s ON s.user_id = u.id
                  WHERE u.id = $1"
            ),
            [member_id.into()],
        ))
        .await?
        .ok_or(AppError::NotFound)?;
    let breakdown = all(
        &tx,
        "SELECT kind, SUM(points)::bigint AS points FROM contribution_entries
          WHERE member_user_id = $1 GROUP BY kind HAVING SUM(points) <> 0 ORDER BY kind",
        vec![member_id.into()],
    )
    .await?;
    tx.commit().await?;
    let total: i64 = row.try_get("", "total")?;
    Ok(AdminContributionMemberSummaryView {
        member: AdminContributionMemberView {
            id: row.try_get("", "pid")?,
            name: row.try_get("", "name")?,
            email: row.try_get("", "email")?,
            status: row.try_get("", "status")?,
            public_profile_enabled: row.try_get("", "public_profile_enabled")?,
            leaderboard_opted_in: row.try_get("", "opted_in")?,
            publicly_eligible: row.try_get("", "eligible")?,
        },
        total,
        negative: total < 0,
        entry_count: row.try_get("", "n")?,
        breakdown: breakdown
            .iter()
            .map(|r| {
                Ok(AdminContributionKindTotalView {
                    kind: r.try_get("", "kind")?,
                    points: r.try_get("", "points")?,
                })
            })
            .collect::<Result<_, AppError>>()?,
    })
}

async fn evidence_by_operation<C: ConnectionTrait>(
    db: &C,
    operation_ids: &[i64],
) -> Result<HashMap<i64, Vec<AdminContributionEvidenceView>>, AppError> {
    let mut out: HashMap<i64, Vec<AdminContributionEvidenceView>> = HashMap::new();
    if operation_ids.is_empty() {
        return Ok(out);
    }
    for r in all(
        db,
        "SELECT operation_id, pid, evidence_type, url, original_filename, content_type,
                size_bytes, status, created_at
           FROM contribution_evidence WHERE operation_id = ANY($1::bigint[]) ORDER BY id",
        vec![Value::from(operation_ids.to_vec())],
    )
    .await?
    {
        let op: i64 = r.try_get("", "operation_id")?;
        out.entry(op)
            .or_default()
            .push(AdminContributionEvidenceView {
                id: r.try_get("", "pid")?,
                evidence_type: r.try_get("", "evidence_type")?,
                url: r.try_get("", "url")?,
                original_filename: r.try_get("", "original_filename")?,
                content_type: r.try_get("", "content_type")?,
                size_bytes: r.try_get("", "size_bytes")?,
                status: r.try_get("", "status")?,
                created_at: rfc3339(r.try_get("", "created_at")?),
            });
    }
    Ok(out)
}

/// `GET /members/{member_id}/entries`: every row, reversals included, newest first, with the
/// internal fields, actor, operation and evidence.
///
/// # Errors
/// 404 for an unknown member; 403 without `contributions.view`.
pub async fn member_entries(
    ctx: &AppContext,
    actor_id: i64,
    member_pid: &str,
    page: &PageParams,
) -> Result<ListResponse<AdminContributionEntryView>, AppError> {
    let tx = begin_view(ctx, actor_id).await?;
    let member_id = member_id_by_pid(&tx, member_pid).await?;
    let total = count(
        &tx,
        "SELECT COUNT(*)::bigint AS n FROM contribution_entries WHERE member_user_id = $1".into(),
        vec![member_id.into()],
    )
    .await?;
    let (limit, offset) = limit_offset(page);
    let rows = all(
        &tx,
        "SELECT e.pid, e.entry_type, e.kind, e.points, e.source_type, e.source_generation,
                e.event_pid, e.event_title_snapshot, (ev.id IS NOT NULL) AS event_exists,
                e.contributed_at, e.recorded_at, e.public_description, e.internal_reason,
                e.system_reason, e.origin, e.operation_id, e.revision,
                cu.pid AS cb_pid, cu.name AS cb_name, o.pid AS op_pid, o.operation_type,
                r.pid AS rule_pid, rv.pid AS reverses_pid, rp.pid AS replaces_pid,
                rb.pid AS reversed_by_pid
           FROM contribution_entries e
           LEFT JOIN users cu ON cu.id = e.created_by_user_id
           LEFT JOIN contribution_operations o ON o.id = e.operation_id
           LEFT JOIN contribution_rules r ON r.id = e.rule_id
           LEFT JOIN contribution_entries rv ON rv.id = e.reverses_entry_id
           LEFT JOIN contribution_entries rp ON rp.id = e.replaces_entry_id
           LEFT JOIN contribution_entries rb ON rb.reverses_entry_id = e.id
           LEFT JOIN events ev ON ev.pid = e.event_pid
          WHERE e.member_user_id = $1
          ORDER BY e.recorded_at DESC, e.id DESC
          LIMIT $2 OFFSET $3",
        vec![member_id.into(), limit.into(), offset.into()],
    )
    .await?;
    let operation_ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| r.try_get::<Option<i64>>("", "operation_id").ok().flatten())
        .collect();
    let evidence = evidence_by_operation(&tx, &operation_ids).await?;
    tx.commit().await?;
    let data = rows
        .iter()
        .map(|r| {
            let operation_id: Option<i64> = r.try_get("", "operation_id")?;
            let op_pid: Option<Uuid> = r.try_get("", "op_pid")?;
            let op_type: Option<String> = r.try_get("", "operation_type")?;
            Ok(AdminContributionEntryView {
                id: r.try_get("", "pid")?,
                entry_type: r.try_get("", "entry_type")?,
                kind: r.try_get("", "kind")?,
                points: r.try_get("", "points")?,
                source_type: r.try_get("", "source_type")?,
                source_generation: r.try_get("", "source_generation")?,
                event_id: r.try_get("", "event_pid")?,
                event_title: r.try_get("", "event_title_snapshot")?,
                event_exists: r.try_get("", "event_exists")?,
                contributed_at: rfc3339(r.try_get("", "contributed_at")?),
                recorded_at: rfc3339(r.try_get("", "recorded_at")?),
                public_description: r.try_get("", "public_description")?,
                internal_reason: r.try_get("", "internal_reason")?,
                system_reason: r.try_get("", "system_reason")?,
                origin: r.try_get("", "origin")?,
                created_by: user_ref(r, "cb_pid", "cb_name")?,
                operation: op_pid.zip(op_type).map(|(id, operation_type)| {
                    AdminContributionOperationRefView { id, operation_type }
                }),
                rule_id: r.try_get("", "rule_pid")?,
                reverses_entry_id: r.try_get("", "reverses_pid")?,
                replaces_entry_id: r.try_get("", "replaces_pid")?,
                reversed_by_entry_id: r.try_get("", "reversed_by_pid")?,
                revision: r.try_get("", "revision")?,
                evidence: operation_id
                    .and_then(|id| evidence.get(&id).cloned())
                    .unwrap_or_default(),
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(ListResponse {
        data,
        meta: pager(page, total),
    })
}

/// `GET /members/{member_id}/sources?event_id=`: each source of the member with its automatic
/// evaluation (the first failed condition, including `speaker_no_show` and `admin_sticky`), its
/// active award and its sticky state. At most 500 sources.
///
/// # Errors
/// 404 for an unknown member or event; 403 without `contributions.view`.
#[allow(clippy::too_many_lines)]
pub async fn member_sources(
    ctx: &AppContext,
    actor_id: i64,
    member_pid: &str,
    event_pid: Option<&str>,
) -> Result<Vec<AdminContributionSourceView>, AppError> {
    let tx = begin_view(ctx, actor_id).await?;
    let member_id = member_id_by_pid(&tx, member_pid).await?;
    let event_id: Option<i64> = match event_pid.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(raw) => {
            let pid = Uuid::parse_str(raw).map_err(|_| AppError::NotFound)?;
            let row = tx
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT id FROM events WHERE pid = $1",
                    [pid.into()],
                ))
                .await?
                .ok_or(AppError::NotFound)?;
            Some(row.try_get("", "id")?)
        }
    };
    let rows = all(
        &tx,
        "SELECT * FROM (
           SELECT 'event_check_in' AS st, c.id, c.pid, c.event_id, 'event_attendance' AS kind
             FROM event_check_ins c WHERE c.user_id = $1 AND ($2::bigint IS NULL OR c.event_id = $2)
           UNION ALL
           SELECT 'event_participation', p.id, p.pid, p.event_id,
                  CASE p.participation_type WHEN 'speaker' THEN 'speaker_talk' ELSE 'co_speaker_talk' END
             FROM event_participations p
            WHERE p.user_id = $1 AND p.participation_type IN ('speaker', 'co_speaker')
              AND ($2::bigint IS NULL OR p.event_id = $2)
           UNION ALL
           SELECT 'volunteer_assignment', v.id, v.pid, v.event_id, 'volunteer_task'
             FROM event_volunteer_assignments v
            WHERE v.user_id = $1 AND ($2::bigint IS NULL OR v.event_id = $2)
           UNION ALL
           SELECT 'event_question', q.id, q.pid, q.event_id, 'qa_question'
             FROM event_questions q
            WHERE q.author_user_id = $1 AND ($2::bigint IS NULL OR q.event_id = $2)
           UNION ALL
           SELECT 'topic_request', t.id, t.pid, NULL::bigint, 'topic_proposal'
             FROM community_topic_requests t
            WHERE t.author_user_id = $1 AND $2::bigint IS NULL
         ) s
         ORDER BY s.st, s.id
         LIMIT $3",
        vec![member_id.into(), event_id.into(), SOURCES_LIMIT.into()],
    )
    .await?;
    let timeline = RuleTimeline::load(&tx).await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let st: String = r.try_get("", "st")?;
        let Some(source_type) = SourceType::parse(&st) else {
            continue;
        };
        let kind_raw: String = r.try_get("", "kind")?;
        let Some(kind) = ContributionKind::parse(&kind_raw) else {
            continue;
        };
        let source = SourceRef {
            source_type,
            id: r.try_get("", "id")?,
            pid: r.try_get("", "pid")?,
            owner_user_id: member_id,
            event_id: r.try_get("", "event_id")?,
        };
        let evaluation = evaluate_source(&tx, &source, &timeline).await?;
        let latest = latest_award(&tx, source_type, source.id, kind).await?;
        let active_award_id = latest
            .as_ref()
            .filter(|(_, _, reversed_by)| reversed_by.is_none())
            .map(|(pid, _, _)| *pid);
        let sticky = latest
            .as_ref()
            .is_some_and(|(_, _, reversed_by)| reversed_by.as_deref() == Some("admin"));
        let no_show = if source_type == SourceType::EventParticipation {
            talk_no_show(&tx, source.id, member_id, source.event_id).await?
        } else {
            false
        };
        let (event_pid, event_title) = match source.event_id {
            Some(id) => {
                let ev = tx
                    .query_one_raw(Statement::from_sql_and_values(
                        DbBackend::Postgres,
                        "SELECT pid, title FROM events WHERE id = $1",
                        [id.into()],
                    ))
                    .await?;
                match ev {
                    Some(ev) => (Some(ev.try_get("", "pid")?), Some(ev.try_get("", "title")?)),
                    None => (None, None),
                }
            }
            None => (None, None),
        };
        let (entitled, condition, contributed_at, points) = match &evaluation {
            Err(condition) => (false, Some((*condition).to_string()), None, None),
            Ok(e) => {
                let condition = if no_show {
                    Some("speaker_no_show".to_string())
                } else if sticky {
                    Some("admin_sticky".to_string())
                } else {
                    None
                };
                (
                    condition.is_none(),
                    condition,
                    Some(rfc3339(e.contributed_at)),
                    Some(e.points),
                )
            }
        };
        out.push(AdminContributionSourceView {
            source_type: st,
            source_id: source.pid,
            kind: Some(kind.as_str().to_string()),
            event_id: event_pid,
            event_title,
            contributed_at,
            points,
            entitled,
            condition,
            active_award_id,
            sticky,
        });
    }
    tx.commit().await?;
    Ok(out)
}

/// The no-show test of `services/participation_tracking.rs` for one talk: the event used door
/// check-in, the participation has a ticket, and the member has no check-in.
async fn talk_no_show<C: ConnectionTrait>(
    db: &C,
    participation_id: i64,
    member_id: i64,
    event_id: Option<i64>,
) -> Result<bool, AppError> {
    let Some(event_id) = event_id else {
        return Ok(false);
    };
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT EXISTS (SELECT 1 FROM event_check_ins WHERE event_id = $1)
                AND EXISTS (SELECT 1 FROM event_tickets WHERE participation_id = $2)
                AND NOT EXISTS (SELECT 1 FROM event_check_ins WHERE event_id = $1 AND user_id = $3)
                AS no_show",
            [event_id.into(), participation_id.into(), member_id.into()],
        ))
        .await?;
    Ok(row
        .map(|r| r.try_get::<bool>("", "no_show"))
        .transpose()?
        .unwrap_or(false))
}

/// `GET /negative-balances?page=`: members whose all-time total is below zero.
///
/// # Errors
/// 403 without `contributions.view`.
pub async fn negative_balances(
    ctx: &AppContext,
    actor_id: i64,
    page: &PageParams,
) -> Result<ListResponse<AdminContributionNegativeBalanceView>, AppError> {
    let tx = begin_view(ctx, actor_id).await?;
    let base = "SELECT member_user_id, SUM(points)::bigint AS total FROM contribution_entries
                 GROUP BY member_user_id HAVING SUM(points) < 0";
    let total = count(
        &tx,
        format!("SELECT COUNT(*)::bigint AS n FROM ({base}) b"),
        Vec::new(),
    )
    .await?;
    let (limit, offset) = limit_offset(page);
    let rows = all(
        &tx,
        format!(
            "SELECT u.pid, u.name, u.email, u.status, b.total
               FROM ({base}) b JOIN users u ON u.id = b.member_user_id
              ORDER BY b.total ASC, u.id
              LIMIT $1 OFFSET $2"
        ),
        vec![limit.into(), offset.into()],
    )
    .await?;
    tx.commit().await?;
    let data = rows
        .iter()
        .map(|r| {
            Ok(AdminContributionNegativeBalanceView {
                member: AdminContributionUserRefView {
                    id: r.try_get("", "pid")?,
                    name: r.try_get("", "name")?,
                },
                email: r.try_get("", "email")?,
                status: r.try_get("", "status")?,
                total: r.try_get("", "total")?,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(ListResponse {
        data,
        meta: pager(page, total),
    })
}

/// Filters of `GET /operations`.
#[derive(Debug, Clone, Default)]
pub struct OperationFilter<'a> {
    pub operation_type: Option<&'a str>,
    pub member_pid: Option<&'a str>,
    pub actor_pid: Option<&'a str>,
}

const OPERATION_TYPES: [&str; 8] = [
    "manual_award",
    "adjustment",
    "reversal",
    "replacement",
    "credit_source",
    "bulk_award",
    "rule_version",
    "rescore",
];

fn optional_uuid(field: &'static str, raw: Option<&str>) -> Result<Option<Uuid>, AppError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(raw) => Uuid::parse_str(raw)
            .map(Some)
            .map_err(|_| AppError::validation(field, "invalid_uuid", "The id must be a UUID.")),
    }
}

/// `GET /operations?page=&type=&member_id=&actor_id=`, newest first.
///
/// # Errors
/// 400 for an unknown type or a malformed id; 403 without `contributions.view`.
pub async fn operations(
    ctx: &AppContext,
    actor_id: i64,
    filter: &OperationFilter<'_>,
    page: &PageParams,
) -> Result<ListResponse<AdminContributionOperationView>, AppError> {
    let operation_type = match filter
        .operation_type
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => None,
        Some(t) if OPERATION_TYPES.contains(&t) => Some(t.to_string()),
        Some(_) => {
            return Err(AppError::validation(
                "type",
                "invalid",
                "Unknown operation type.",
            ))
        }
    };
    let member = optional_uuid("member_id", filter.member_pid)?;
    let actor = optional_uuid("actor_id", filter.actor_pid)?;
    let tx = begin_view(ctx, actor_id).await?;
    let filter_sql = "($1::text IS NULL OR o.operation_type = $1)
          AND ($2::uuid IS NULL OR m.pid = $2)
          AND ($3::uuid IS NULL OR a.pid = $3)";
    let joins = "FROM contribution_operations o
          JOIN users a ON a.id = o.actor_user_id
          LEFT JOIN users m ON m.id = o.member_user_id
          LEFT JOIN events ev ON ev.id = o.event_id";
    let values =
        || -> Vec<Value> { vec![operation_type.clone().into(), member.into(), actor.into()] };
    let total = count(
        &tx,
        format!("SELECT COUNT(*)::bigint AS n {joins} WHERE {filter_sql}"),
        values(),
    )
    .await?;
    let (limit, offset) = limit_offset(page);
    let mut params = values();
    params.push(limit.into());
    params.push(offset.into());
    let rows = all(
        &tx,
        format!(
            "SELECT o.pid, o.operation_type, o.internal_reason, o.created_at,
                    a.pid AS a_pid, a.name AS a_name, m.pid AS m_pid, m.name AS m_name,
                    ev.pid AS ev_pid, ev.title AS ev_title,
                    (SELECT COUNT(*)::bigint FROM contribution_entries e WHERE e.operation_id = o.id) AS entry_count,
                    (SELECT COUNT(*)::bigint FROM contribution_evidence x WHERE x.operation_id = o.id) AS evidence_count
               {joins}
              WHERE {filter_sql}
              ORDER BY o.created_at DESC, o.id DESC
              LIMIT $4 OFFSET $5"
        ),
        params,
    )
    .await?;
    tx.commit().await?;
    let data = rows
        .iter()
        .map(|r| {
            let ev_pid: Option<Uuid> = r.try_get("", "ev_pid")?;
            let ev_title: Option<String> = r.try_get("", "ev_title")?;
            Ok(AdminContributionOperationView {
                id: r.try_get("", "pid")?,
                operation_type: r.try_get("", "operation_type")?,
                actor: user_ref(r, "a_pid", "a_name")?.unwrap_or(AdminContributionUserRefView {
                    id: Uuid::nil(),
                    name: String::new(),
                }),
                member: user_ref(r, "m_pid", "m_name")?,
                event: ev_pid
                    .zip(ev_title)
                    .map(|(id, title)| AdminContributionEventRefView { id, title }),
                internal_reason: r.try_get("", "internal_reason")?,
                created_at: rfc3339(r.try_get("", "created_at")?),
                entry_count: r.try_get("", "entry_count")?,
                evidence_count: r.try_get("", "evidence_count")?,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(ListResponse {
        data,
        meta: pager(page, total),
    })
}

/// `GET /runs?page=`: backfill and reconcile runs, newest first.
///
/// # Errors
/// 403 without `contributions.view`.
pub async fn runs(
    ctx: &AppContext,
    actor_id: i64,
    page: &PageParams,
) -> Result<ListResponse<AdminContributionRunView>, AppError> {
    let tx = begin_view(ctx, actor_id).await?;
    let total = count(
        &tx,
        "SELECT COUNT(*)::bigint AS n FROM contribution_backfill_runs".into(),
        Vec::new(),
    )
    .await?;
    let (limit, offset) = limit_offset(page);
    let rows = all(
        &tx,
        "SELECT pid, mode, scope, status, triggered_by, stats, error, started_at, heartbeat_at,
                finished_at
           FROM contribution_backfill_runs
          ORDER BY started_at DESC, id DESC
          LIMIT $1 OFFSET $2",
        vec![limit.into(), offset.into()],
    )
    .await?;
    tx.commit().await?;
    let data = rows
        .iter()
        .map(|r| {
            let finished: Option<DateTime<FixedOffset>> = r.try_get("", "finished_at")?;
            Ok(AdminContributionRunView {
                id: r.try_get("", "pid")?,
                mode: r.try_get("", "mode")?,
                scope: r.try_get("", "scope")?,
                status: r.try_get("", "status")?,
                triggered_by: r.try_get("", "triggered_by")?,
                stats: r.try_get("", "stats")?,
                error: r.try_get("", "error")?,
                started_at: rfc3339(r.try_get("", "started_at")?),
                heartbeat_at: rfc3339(r.try_get("", "heartbeat_at")?),
                finished_at: finished.map(rfc3339),
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(ListResponse {
        data,
        meta: pager(page, total),
    })
}

/// `GET /queue`: the repair queue backlog and its oldest rows.
///
/// # Errors
/// 403 without `contributions.view`.
pub async fn queue(
    ctx: &AppContext,
    actor_id: i64,
) -> Result<AdminContributionQueueView, AppError> {
    let tx = begin_view(ctx, actor_id).await?;
    let backlog = super::queue::backlog(&tx).await?;
    let rows = all(
        &tx,
        "SELECT scope_type, hook, error_code, enqueued_at FROM contribution_reconcile_queue
          ORDER BY enqueued_at, id LIMIT $1",
        vec![QUEUE_ITEMS.into()],
    )
    .await?;
    tx.commit().await?;
    let items = rows
        .iter()
        .map(|r| {
            Ok(AdminContributionQueueItemView {
                scope_type: r.try_get("", "scope_type")?,
                hook: r.try_get("", "hook")?,
                error_code: r.try_get("", "error_code")?,
                enqueued_at: rfc3339(r.try_get("", "enqueued_at")?),
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(AdminContributionQueueView {
        backlog,
        oldest_enqueued_at: items.first().map(|i| i.enqueued_at.clone()),
        items,
    })
}

/// `GET /rules`: every rule version, by kind and newest first.
///
/// # Errors
/// 403 without `contributions.view`.
pub async fn rules(
    ctx: &AppContext,
    actor_id: i64,
) -> Result<Vec<AdminContributionRuleView>, AppError> {
    let tx = begin_view(ctx, actor_id).await?;
    let timeline = RuleTimeline::load(&tx).await?;
    let rows = all(
        &tx,
        "SELECT r.id, r.pid, r.kind, r.points, r.enabled, r.effective_from, r.reason, r.created_at,
                u.pid AS u_pid, u.name AS u_name
           FROM contribution_rules r LEFT JOIN users u ON u.id = r.created_by
          ORDER BY r.kind, r.effective_from DESC, r.id DESC",
        Vec::new(),
    )
    .await?;
    tx.commit().await?;
    let now = Utc::now().fixed_offset();
    rows.iter()
        .map(|r| {
            let id: i64 = r.try_get("", "id")?;
            let kind: String = r.try_get("", "kind")?;
            let in_force = ContributionKind::parse(&kind)
                .and_then(|k| timeline.rule_at(k, now))
                .is_some_and(|v| v.id == Some(id));
            Ok(AdminContributionRuleView {
                id: r.try_get("", "pid")?,
                kind,
                points: r.try_get("", "points")?,
                enabled: r.try_get("", "enabled")?,
                effective_from: rfc3339(r.try_get("", "effective_from")?),
                created_by: user_ref(r, "u_pid", "u_name")?,
                reason: r.try_get("", "reason")?,
                created_at: rfc3339(r.try_get("", "created_at")?),
                in_force,
            })
        })
        .collect()
}

/// `GET /events/{event_id}/bulk-candidates?role=&q=&page=&page_size=` (`manage`): people linked
/// to the completed event, with role flags.
///
/// # Errors
/// 404 for an unknown event; 409 `contribution_event_not_completed`; 400 for a bad `role` or `q`.
pub async fn bulk_candidates(
    ctx: &AppContext,
    actor_id: i64,
    event_pid: &str,
    role: Option<&str>,
    q: Option<&str>,
    page: &PageParams,
) -> Result<ListResponse<AdminContributionBulkCandidateView>, AppError> {
    let role = match role.map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(r @ ("staff" | "volunteer" | "speaker" | "attendee")) => Some(r.to_string()),
        Some(_) => {
            return Err(AppError::validation(
                "role",
                "invalid",
                "role must be staff, volunteer, speaker or attendee.",
            ))
        }
    };
    let q = q.map(str::trim).filter(|s| !s.is_empty());
    if q.is_some_and(|q| q.chars().count() > 100) {
        return Err(AppError::validation(
            "q",
            "length",
            "The search may be at most 100 characters.",
        ));
    }
    let pattern: Option<String> = q.map(ilike_pattern);
    let event_pid = Uuid::parse_str(event_pid.trim()).map_err(|_| AppError::NotFound)?;
    let tx = begin_read(ctx).await?;
    access::require_capability(&tx, actor_id, Capability::Manage).await?;
    let event = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id, status FROM events WHERE pid = $1",
            [event_pid.into()],
        ))
        .await?
        .ok_or(AppError::NotFound)?;
    let event_id: i64 = event.try_get("", "id")?;
    if event.try_get::<String>("", "status")? != "completed" {
        return Err(AppError::ContributionEventNotCompleted);
    }
    let people = "WITH people AS (
           SELECT user_id, 'staff' AS role FROM event_staff_assignments
            WHERE event_id = $1 AND revoked_at IS NULL
           UNION ALL
           SELECT user_id, 'volunteer' FROM event_volunteer_assignments
            WHERE event_id = $1 AND status = 'completed'
           UNION ALL
           SELECT user_id, 'speaker' FROM event_participations
            WHERE event_id = $1 AND participation_type IN ('speaker', 'co_speaker') AND status = 'approved'
           UNION ALL
           SELECT user_id, 'attendee' FROM event_check_ins WHERE event_id = $1
         ), grouped AS (
           SELECT user_id, array_agg(DISTINCT role ORDER BY role) AS roles FROM people GROUP BY user_id
         )";
    let filter = "($2::text IS NULL OR $2 = ANY(g.roles))
          AND ($3::text IS NULL OR u.name ILIKE $3 ESCAPE '\\' OR u.email ILIKE $3 ESCAPE '\\')";
    let total = count(
        &tx,
        format!(
            "{people} SELECT COUNT(*)::bigint AS n FROM grouped g JOIN users u ON u.id = g.user_id
              WHERE {filter}"
        ),
        vec![event_id.into(), role.clone().into(), pattern.clone().into()],
    )
    .await?;
    let (limit, offset) = limit_offset(page);
    let active = |kind: &str| {
        format!(
            "EXISTS (SELECT 1 FROM contribution_entries e
                      WHERE e.member_user_id = u.id AND e.event_id = $1 AND e.kind = '{kind}'
                        AND e.entry_type = 'award'
                        AND NOT EXISTS (SELECT 1 FROM contribution_entries r WHERE r.reverses_entry_id = e.id))"
        )
    };
    let rows = all(
        &tx,
        format!(
            "{people}
             SELECT u.pid, u.name, u.email, u.status, g.roles,
                    {} AS has_volunteer_award, {} AS has_organizer_award
               FROM grouped g JOIN users u ON u.id = g.user_id
              WHERE {filter}
              ORDER BY u.name, u.id
              LIMIT $4 OFFSET $5",
            active("volunteer_task"),
            active("organizer_duty"),
        ),
        vec![
            event_id.into(),
            role.into(),
            pattern.into(),
            limit.into(),
            offset.into(),
        ],
    )
    .await?;
    tx.commit().await?;
    let data = rows
        .iter()
        .map(|r| {
            let status: String = r.try_get("", "status")?;
            Ok(AdminContributionBulkCandidateView {
                id: r.try_get("", "pid")?,
                name: r.try_get("", "name")?,
                email: r.try_get("", "email")?,
                roles: r.try_get("", "roles")?,
                has_volunteer_award: r.try_get("", "has_volunteer_award")?,
                has_organizer_award: r.try_get("", "has_organizer_award")?,
                account_inactive: status != "active",
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(ListResponse {
        data,
        meta: pager(page, total),
    })
}
