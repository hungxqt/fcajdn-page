//! Backfill durable tickets for existing eligible upcoming/ongoing participations.
//!
//! Scans candidate participations in ascending `event_participations.id` batches of 200. For each
//! candidate, acquires `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `users FOR SHARE`
//! (global lock order), re-evaluates live eligibility, and issues a ticket if missing. Supports
//! `dry_run:true` and `mode:reconcile`; never emits emails or alters capacity counters.

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, QuerySelect, Statement,
};

use crate::{
    errors::AppError,
    models::{
        _entities::{event_participations, events},
        event_tickets::{Model as TicketModel, TicketEligibility},
        users::Model as UserModel,
    },
    services::begin_locking_tx,
};

/// Batch size per cursor scan in ascending `event_participations.id` order.
pub const BACKFILL_BATCH_SIZE: u64 = 200;

/// Summary counts produced by one backfill run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BackfillReport {
    pub scanned: u64,
    pub issued: u64,
    pub would_issue: u64,
    pub already_issued: u64,
    pub skipped: u64,
    pub missing_after: i64,
}

async fn fetch_candidate_batch(
    db: &DatabaseConnection,
    after_id: i64,
    batch_size: u64,
) -> std::result::Result<Vec<(i64, i64, i64)>, AppError> {
    let limit = i64::try_from(batch_size.max(1)).unwrap_or(200);
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT ep.id, ep.event_id, ep.user_id
              FROM event_participations ep
              JOIN events e ON e.id = ep.event_id
              WHERE ep.id > $1
                AND e.status = 'published'
                AND e.ends_at > now()
                AND (
                  (ep.participation_type = 'attendee' AND ep.status = 'registered')
                  OR (ep.participation_type = 'speaker' AND ep.status = 'approved')
                )
                AND NOT EXISTS (
                  SELECT 1 FROM event_tickets et WHERE et.participation_id = ep.id
                )
              ORDER BY ep.id ASC
              LIMIT $2",
            [after_id.into(), limit.into()],
        ))
        .await?;
    rows.into_iter()
        .map(|r| {
            Ok((
                r.try_get::<i64>("", "id")?,
                r.try_get::<i64>("", "event_id")?,
                r.try_get::<i64>("", "user_id")?,
            ))
        })
        .collect()
}

/// Run the backfill in ascending participation ID batches.
///
/// `max_candidates` is an optional cap (used to rehearse/test interrupted and resumed runs).
///
/// # Errors
/// Database or ticket issuance errors.
pub async fn run_backfill(
    db: &DatabaseConnection,
    dry_run: bool,
    batch_size: u64,
    max_candidates: Option<u64>,
) -> std::result::Result<BackfillReport, AppError> {
    let mut report = BackfillReport::default();
    let mut cursor_id: i64 = 0;

    'batches: loop {
        let remaining_cap = max_candidates.map(|max| max.saturating_sub(report.scanned));
        if remaining_cap == Some(0) {
            break;
        }
        let effective_limit = remaining_cap.map_or(batch_size, |rem| batch_size.min(rem));
        let batch = fetch_candidate_batch(db, cursor_id, effective_limit).await?;
        if batch.is_empty() {
            break;
        }

        for (part_id, event_id, user_id) in batch {
            cursor_id = part_id;
            report.scanned += 1;

            let tx = begin_locking_tx(db).await?;

            // Global lock order: events FOR UPDATE -> event_participations FOR UPDATE -> users FOR SHARE
            let Some(event) = events::Entity::find_by_id(event_id)
                .lock_exclusive()
                .one(&tx)
                .await?
            else {
                report.skipped += 1;
                tx.rollback().await?;
                continue;
            };

            let Some(part) = event_participations::Entity::find_by_id(part_id)
                .lock_exclusive()
                .one(&tx)
                .await?
            else {
                report.skipped += 1;
                tx.rollback().await?;
                continue;
            };

            let Some(user) = UserModel::find_by_id_for_share(&tx, user_id).await? else {
                report.skipped += 1;
                tx.rollback().await?;
                continue;
            };

            if TicketModel::find_by_participation_id(&tx, part.id)
                .await?
                .is_some()
            {
                report.already_issued += 1;
                tx.rollback().await?;
                continue;
            }

            let eligibility =
                TicketModel::evaluate_live_eligibility(&part, &event, &user, Utc::now())?;
            if eligibility != TicketEligibility::Eligible {
                report.skipped += 1;
                tx.rollback().await?;
                continue;
            }

            if dry_run {
                report.would_issue += 1;
                tx.rollback().await?;
            } else {
                TicketModel::issue_in_tx(&tx, &part).await?;
                tx.commit().await?;
                report.issued += 1;
            }

            if max_candidates.is_some_and(|max| report.scanned >= max) {
                break 'batches;
            }
        }
    }

    report.missing_after = TicketModel::count_missing_eligible_tickets(db).await?;
    Ok(report)
}

fn is_truthy(val: &str) -> bool {
    matches!(
        val.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes"
    )
}

pub struct BackfillEventTickets;

#[async_trait]
impl Task for BackfillEventTickets {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "backfill_event_tickets".to_string(),
            detail:
                "Backfill durable admission tickets for eligible upcoming/ongoing participations.
Usage:
  cargo loco task backfill_event_tickets
  cargo loco task backfill_event_tickets dry_run:true
  cargo loco task backfill_event_tickets mode:reconcile"
                    .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let mode = vars
            .cli_arg("mode")
            .ok()
            .map(|s| s.trim().to_ascii_lowercase());
        let dry_run = vars.cli_arg("dry_run").is_ok_and(is_truthy)
            || mode.as_deref() == Some("dry_run")
            || vars.args().iter().any(|a| a == "--dry-run");

        if mode.as_deref() == Some("reconcile") {
            let missing = TicketModel::count_missing_eligible_tickets(&app_context.db)
                .await
                .map_err(Error::from)?;
            if missing > 0 {
                tracing::error!(
                    task = "backfill_event_tickets",
                    mode = "reconcile",
                    missing_eligible_tickets = missing,
                    "eligible ongoing/upcoming participations still lack tickets"
                );
                return Err(Error::string(&format!(
                    "reconciliation failed: {missing} eligible participation(s) missing tickets"
                )));
            }
            tracing::info!(
                task = "backfill_event_tickets",
                mode = "reconcile",
                missing_eligible_tickets = 0,
                "ticket reconciliation passed"
            );
            return Ok(());
        }

        let report = run_backfill(&app_context.db, dry_run, BACKFILL_BATCH_SIZE, None)
            .await
            .map_err(|e| Error::string(&format!("backfill_event_tickets failed: {e}")))?;

        tracing::info!(
            task = "backfill_event_tickets",
            dry_run = dry_run,
            scanned = report.scanned,
            issued = report.issued,
            would_issue = report.would_issue,
            already_issued = report.already_issued,
            skipped = report.skipped,
            missing_after = report.missing_after,
            "backfill_event_tickets finished"
        );

        if !dry_run && report.missing_after > 0 {
            return Err(Error::string(&format!(
                "backfill_event_tickets incomplete: {} eligible participation(s) still missing tickets",
                report.missing_after
            )));
        }

        Ok(())
    }
}
