//! Lucky Draw / Swag Picker domain service (`P1-F03`).
//!
//! Strict global lock order inside mutating transactions:
//! `events FOR UPDATE` -> `event_lucky_draw_prizes FOR UPDATE` ->
//! `event_lucky_draw_winners FOR UPDATE` (on claim/forfeit) ->
//! `event_staff_assignments FOR SHARE` (actor authorization) ->
//! `users FOR SHARE` (actor token/status verification) ->
//! leaf `INSERT` / `UPDATE` on `event_lucky_draw_*` + `admin_audit_logs`.

use std::collections::HashMap;

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::app::AppContext;
use rand::seq::SliceRandom;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    DbBackend, EntityTrait, FromQueryResult, QueryFilter, QuerySelect, Statement,
};
use uuid::Uuid;

use crate::{
    authz::{AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        admin_audit_logs::{AuditPayload, Model as AuditModel},
        event_lucky_draw_prizes::{
            self, validate_prize_description, validate_prize_display_order,
            validate_prize_quantity, validate_prize_title, Model as PrizeModel,
        },
        event_lucky_draw_winners::{
            self, validate_forfeit_reason, LuckyDrawWinnerStatus, Model as WinnerModel,
            MAX_DRAW_BATCH_SIZE,
        },
        events::{self, EventStatus},
        users,
    },
    services::{
        begin_locking_tx, event_staff,
        realtime::{self, EventAudience, RealtimeModule},
    },
    views::{
        common::rfc3339,
        lucky_draw::{
            ForfeitAndRedrawResultView, LuckyDrawOverviewView, LuckyDrawPrizeView,
            LuckyDrawRoundResultView, LuckyDrawWinnerView,
        },
    },
};

#[derive(Debug, Clone)]
pub struct CreatePrizeInput {
    pub title: String,
    pub description: Option<String>,
    pub quantity: i32,
    pub display_order: i32,
    pub exclude_staff: bool,
    pub exclude_speakers: bool,
    pub exclude_prior_event_winners: bool,
}

#[derive(Debug, Clone, Default)]
pub struct UpdatePrizeInput {
    pub title: Option<String>,
    pub description: Option<Option<String>>,
    pub quantity: Option<i32>,
    pub display_order: Option<i32>,
    pub exclude_staff: Option<bool>,
    pub exclude_speakers: Option<bool>,
    pub exclude_prior_event_winners: Option<bool>,
}

#[derive(Debug, Clone, Copy)]
pub struct ExecuteDrawInput {
    pub draw_request_id: Uuid,
    pub count: u32,
}

#[derive(Debug, Clone, Default)]
pub struct ForfeitWinnerInput {
    pub reason: Option<String>,
    pub redraw_immediately: bool,
    pub redraw_request_id: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, FromQueryResult)]
pub struct EligibleCandidate {
    pub user_id: i64,
    pub check_in_id: i64,
    pub name: String,
    pub ticket_code: String,
}

#[derive(Debug, Clone, FromQueryResult)]
struct CheckInReadinessRow {
    checked_in_count: i64,
    last_check_in_at: Option<DateTime<FixedOffset>>,
    active_staff_count: i64,
}

#[derive(Debug, Clone, FromQueryResult)]
struct PrizeStatsRow {
    prize_id: i64,
    active_winner_count: i64,
    total_winner_count: i64,
    latest_round_number: i32,
}

#[derive(Debug, Clone, FromQueryResult)]
struct HydratedWinnerRow {
    winner_pid: Uuid,
    prize_pid: Uuid,
    prize_title: String,
    display_name: String,
    ticket_code: String,
    round_number: i32,
    slot_index: i32,
    eligible_pool_size: i32,
    status: String,
    drawn_at: DateTime<FixedOffset>,
    claimed_at: Option<DateTime<FixedOffset>>,
    forfeited_at: Option<DateTime<FixedOffset>>,
    forfeit_reason: Option<String>,
}

/// Last 4 characters of a verified ticket code used for projector disambiguation without exposing emails.
#[must_use]
pub fn ticket_suffix(ticket_code: &str) -> String {
    let chars: Vec<char> = ticket_code.trim().chars().collect();
    let start = chars.len().saturating_sub(4);
    chars[start..].iter().collect()
}

/// Cryptographically unbiased uniform selection without replacement using OS-seeded CSPRNG (`rand::rng()`).
pub fn pick_csprng_winners<'a, R: rand::Rng + ?Sized, T>(
    pool: &'a mut [T],
    count: usize,
    rng: &mut R,
) -> &'a [T] {
    if count == 0 || pool.is_empty() {
        return &[];
    }
    let k = count.min(pool.len());
    let (chosen, _) = pool.partial_shuffle(rng, k);
    chosen
}

fn winner_from_row(row: HydratedWinnerRow) -> Result<LuckyDrawWinnerView, AppError> {
    let status: LuckyDrawWinnerStatus = row.status.parse()?;
    Ok(LuckyDrawWinnerView {
        winner_pid: row.winner_pid,
        prize_id: row.prize_pid,
        prize_title: row.prize_title,
        display_name: row.display_name,
        ticket_suffix: ticket_suffix(&row.ticket_code),
        round_number: row.round_number,
        slot_index: row.slot_index,
        eligible_pool_size: row.eligible_pool_size,
        status,
        drawn_at: rfc3339(row.drawn_at),
        claimed_at: row.claimed_at.map(rfc3339),
        forfeited_at: row.forfeited_at.map(rfc3339),
        forfeit_reason: row.forfeit_reason,
    })
}

async fn authorize_event_lucky_draw_in_tx(
    tx: &DatabaseTransaction,
    event_pid: Uuid,
    actor: &Actor,
    actor_token_version: i32,
) -> Result<events::Model, AppError> {
    let event = events::Model::find_by_pid_for_update(tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if actor.role != Role::Admin && event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event_status, actor).await?;
    let locked_users = users::Model::find_by_ids_for_share(tx, &[actor.id]).await?;
    let caller_row = locked_users
        .into_iter()
        .find(|u| u.id == actor.id)
        .ok_or(AppError::Unauthorized)?;
    if caller_row.token_version != actor_token_version {
        return Err(AppError::Unauthorized);
    }
    match caller_row.account_status()? {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
    }
    let fresh_caller = Actor {
        id: caller_row.id,
        pid: caller_row.pid,
        role: caller_row.role()?,
        status: caller_row.account_status()?,
    };
    if !crate::authz::policies::can_manage_lucky_draw(
        &fresh_caller,
        caller_row.email_verified_at.is_some(),
        staff_role,
    ) {
        return Err(AppError::Forbidden);
    }
    Ok(event)
}

async fn query_readiness<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<CheckInReadinessRow, AppError> {
    let row = CheckInReadinessRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           COUNT(*)::bigint AS checked_in_count,
           MAX(checked_in_at) AS last_check_in_at,
           (
             SELECT COUNT(*)::bigint
             FROM event_staff_assignments esa
             WHERE esa.event_id = $1 AND esa.status = 'active'
           ) AS active_staff_count
         FROM event_check_ins
         WHERE event_id = $1",
        [event_id.into()],
    ))
    .one(db)
    .await?;

    Ok(row.unwrap_or(CheckInReadinessRow {
        checked_in_count: 0,
        last_check_in_at: None,
        active_staff_count: 0,
    }))
}

async fn query_prize_stats<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<HashMap<i64, PrizeStatsRow>, AppError> {
    let rows = PrizeStatsRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           prize_id,
           COUNT(*) FILTER (WHERE status IN ('won', 'claimed'))::bigint AS active_winner_count,
           COUNT(*)::bigint AS total_winner_count,
           COALESCE(MAX(round_number), 0)::integer AS latest_round_number
         FROM event_lucky_draw_winners
         WHERE event_id = $1
         GROUP BY prize_id",
        [event_id.into()],
    ))
    .all(db)
    .await?;

    Ok(rows.into_iter().map(|r| (r.prize_id, r)).collect())
}

async fn query_single_prize_stats<C: ConnectionTrait>(
    db: &C,
    prize_id: i64,
) -> Result<PrizeStatsRow, AppError> {
    let row = PrizeStatsRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           $1::bigint AS prize_id,
           COUNT(*) FILTER (WHERE status IN ('won', 'claimed'))::bigint AS active_winner_count,
           COUNT(*)::bigint AS total_winner_count,
           COALESCE(MAX(round_number), 0)::integer AS latest_round_number
         FROM event_lucky_draw_winners
         WHERE prize_id = $1",
        [prize_id.into()],
    ))
    .one(db)
    .await?;

    Ok(row.unwrap_or(PrizeStatsRow {
        prize_id,
        active_winner_count: 0,
        total_winner_count: 0,
        latest_round_number: 0,
    }))
}

async fn query_eligible_candidates<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    prize_id: i64,
    exclude_staff: bool,
    exclude_speakers: bool,
    exclude_prior_event_winners: bool,
) -> Result<Vec<EligibleCandidate>, AppError> {
    Ok(
        EligibleCandidate::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT eci.user_id, eci.id AS check_in_id, u.name, et.ticket_code
             FROM event_check_ins eci
             JOIN users u ON u.id = eci.user_id
             JOIN event_tickets et ON et.id = eci.ticket_id
             WHERE eci.event_id = $1
               AND u.status = 'active'
               AND (
                 $3 = FALSE OR (
                   u.role <> 'admin'
                   AND NOT EXISTS (
                     SELECT 1
                     FROM event_staff_assignments esa
                     WHERE esa.event_id = $1
                       AND esa.user_id = eci.user_id
                       AND esa.status = 'active'
                   )
                 )
               )
               AND (
                 $4 = FALSE OR NOT EXISTS (
                   SELECT 1
                   FROM event_participations ep
                   WHERE ep.event_id = $1
                     AND ep.user_id = eci.user_id
                     AND ep.participation_type IN ('speaker', 'co_speaker')
                     AND ep.status = 'approved'
                 )
               )
               AND NOT EXISTS (
                 SELECT 1
                 FROM event_lucky_draw_winners same_prize
                 WHERE same_prize.prize_id = $2
                   AND same_prize.user_id = eci.user_id
               )
               AND (
                 $5 = FALSE OR NOT EXISTS (
                   SELECT 1
                   FROM event_lucky_draw_winners prior_win
                   WHERE prior_win.event_id = $1
                     AND prior_win.user_id = eci.user_id
                     AND prior_win.status IN ('won', 'claimed')
                 )
               )
             ORDER BY u.id ASC",
            [
                event_id.into(),
                prize_id.into(),
                exclude_staff.into(),
                exclude_speakers.into(),
                exclude_prior_event_winners.into(),
            ],
        ))
        .all(db)
        .await?,
    )
}

async fn query_hydrated_winners_for_event<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<Vec<LuckyDrawWinnerView>, AppError> {
    let rows = HydratedWinnerRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           w.pid AS winner_pid,
           p.pid AS prize_pid,
           p.title AS prize_title,
           u.name AS display_name,
           et.ticket_code AS ticket_code,
           w.round_number,
           w.slot_index,
           w.eligible_pool_size,
           w.status,
           w.drawn_at,
           w.claimed_at,
           w.forfeited_at,
           w.forfeit_reason
         FROM event_lucky_draw_winners w
         JOIN event_lucky_draw_prizes p ON p.id = w.prize_id
         JOIN users u ON u.id = w.user_id
         JOIN event_check_ins eci ON eci.id = w.check_in_id
         JOIN event_tickets et ON et.id = eci.ticket_id
         WHERE w.event_id = $1
         ORDER BY w.drawn_at DESC, w.round_number DESC, w.slot_index ASC, w.id DESC",
        [event_id.into()],
    ))
    .all(db)
    .await?;

    rows.into_iter().map(winner_from_row).collect()
}

async fn query_hydrated_winner_by_pid<C: ConnectionTrait>(
    db: &C,
    winner_pid: Uuid,
) -> Result<LuckyDrawWinnerView, AppError> {
    let row = HydratedWinnerRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           w.pid AS winner_pid,
           p.pid AS prize_pid,
           p.title AS prize_title,
           u.name AS display_name,
           et.ticket_code AS ticket_code,
           w.round_number,
           w.slot_index,
           w.eligible_pool_size,
           w.status,
           w.drawn_at,
           w.claimed_at,
           w.forfeited_at,
           w.forfeit_reason
         FROM event_lucky_draw_winners w
         JOIN event_lucky_draw_prizes p ON p.id = w.prize_id
         JOIN users u ON u.id = w.user_id
         JOIN event_check_ins eci ON eci.id = w.check_in_id
         JOIN event_tickets et ON et.id = eci.ticket_id
         WHERE w.pid = $1",
        [winner_pid.into()],
    ))
    .one(db)
    .await?
    .ok_or(AppError::NotFound)?;

    winner_from_row(row)
}

async fn query_hydrated_winners_by_request<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    draw_request_id: Uuid,
) -> Result<Vec<LuckyDrawWinnerView>, AppError> {
    let rows = HydratedWinnerRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           w.pid AS winner_pid,
           p.pid AS prize_pid,
           p.title AS prize_title,
           u.name AS display_name,
           et.ticket_code AS ticket_code,
           w.round_number,
           w.slot_index,
           w.eligible_pool_size,
           w.status,
           w.drawn_at,
           w.claimed_at,
           w.forfeited_at,
           w.forfeit_reason
         FROM event_lucky_draw_winners w
         JOIN event_lucky_draw_prizes p ON p.id = w.prize_id
         JOIN users u ON u.id = w.user_id
         JOIN event_check_ins eci ON eci.id = w.check_in_id
         JOIN event_tickets et ON et.id = eci.ticket_id
         WHERE w.event_id = $1 AND w.draw_request_id = $2
         ORDER BY w.slot_index ASC, w.id ASC",
        [event_id.into(), draw_request_id.into()],
    ))
    .all(db)
    .await?;

    rows.into_iter().map(winner_from_row).collect()
}

fn build_prize_view(
    prize: &PrizeModel,
    active_winner_count: usize,
    eligible_count: usize,
    latest_round_number: i32,
) -> LuckyDrawPrizeView {
    let qty = usize::try_from(prize.quantity).unwrap_or(0);
    let remaining_slots = qty.saturating_sub(active_winner_count);
    LuckyDrawPrizeView {
        id: prize.pid,
        title: prize.title.clone(),
        description: prize.description.clone(),
        quantity: prize.quantity,
        display_order: prize.display_order,
        exclude_staff: prize.exclude_staff,
        exclude_speakers: prize.exclude_speakers,
        exclude_prior_event_winners: prize.exclude_prior_event_winners,
        active_winner_count,
        remaining_slots,
        eligible_count,
        latest_round_number,
        archived_at: prize.archived_at.map(rfc3339),
        created_at: rfc3339(prize.created_at),
        updated_at: rfc3339(prize.updated_at),
    }
}

/// Load full organizer / presentation overview state for an event.
///
/// # Errors
/// Returns `404` if event not found or draft for non-Admin, `403` for `check_in_staff`/non-assigned users.
pub async fn get_event_draw_state(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
) -> Result<LuckyDrawOverviewView, AppError> {
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    event_staff::require_event_access(
        &ctx.db,
        event.id,
        event_status,
        actor,
        EventStaffRole::CoOrganizer,
    )
    .await?;

    let readiness = query_readiness(&ctx.db, event.id).await?;
    let prizes = PrizeModel::list_active_for_event(&ctx.db, event.id).await?;
    let stats_by_prize = query_prize_stats(&ctx.db, event.id).await?;
    let winners = query_hydrated_winners_for_event(&ctx.db, event.id).await?;

    let mut prize_views = Vec::with_capacity(prizes.len());
    for prize in &prizes {
        let stats = stats_by_prize.get(&prize.id);
        let active_winner_count = stats
            .and_then(|s| usize::try_from(s.active_winner_count).ok())
            .unwrap_or(0);
        let latest_round_number = stats.map_or(0, |s| s.latest_round_number);
        let eligible_count = query_eligible_candidates(
            &ctx.db,
            event.id,
            prize.id,
            prize.exclude_staff,
            prize.exclude_speakers,
            prize.exclude_prior_event_winners,
        )
        .await?
        .len();
        prize_views.push(build_prize_view(
            prize,
            active_winner_count,
            eligible_count,
            latest_round_number,
        ));
    }

    Ok(LuckyDrawOverviewView {
        event_id: event.pid,
        event_title: event.title,
        event_status: event_status.as_str().to_string(),
        checked_in_count: readiness.checked_in_count,
        last_check_in_at: readiness.last_check_in_at.map(rfc3339),
        active_staff_count: readiness.active_staff_count,
        prizes: prize_views,
        winners,
    })
}

/// Create a prize category for an event (`201 Created`).
///
/// # Errors
/// Returns `400` on validation errors, `403`/`404` on authorization failures.
pub async fn create_prize(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    input: CreatePrizeInput,
) -> Result<LuckyDrawPrizeView, AppError> {
    let title = validate_prize_title(&input.title)?;
    let description = validate_prize_description(input.description.as_deref())?;
    let quantity = validate_prize_quantity(input.quantity)?;
    let display_order = validate_prize_display_order(input.display_order)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event =
        authorize_event_lucky_draw_in_tx(&tx, event_pid, actor, actor_token_version).await?;

    let now = Utc::now().fixed_offset();
    let pid = Uuid::new_v4();
    let inserted = event_lucky_draw_prizes::ActiveModel {
        pid: Set(pid),
        event_id: Set(event.id),
        title: Set(title.clone()),
        description: Set(description),
        quantity: Set(quantity),
        display_order: Set(display_order),
        exclude_staff: Set(input.exclude_staff),
        exclude_speakers: Set(input.exclude_speakers),
        exclude_prior_event_winners: Set(input.exclude_prior_event_winners),
        archived_at: Set(None),
        created_by: Set(actor.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        inserted.pid,
        AuditPayload::LuckyDrawPrizeCreated {
            event_pid: event.pid,
            prize_pid: inserted.pid,
            prize_title: title,
            quantity,
        },
    )
    .await?;

    let eligible_count = query_eligible_candidates(
        &tx,
        event.id,
        inserted.id,
        inserted.exclude_staff,
        inserted.exclude_speakers,
        inserted.exclude_prior_event_winners,
    )
    .await?
    .len();

    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:lucky_draw", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(build_prize_view(&inserted, 0, eligible_count, 0))
}

/// Update prize category configuration or quantity (`200 OK`).
///
/// # Errors
/// Returns `409 quantity_below_won_count` if lowering quantity below active (`won` + `claimed`) winners.
pub async fn update_prize(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    prize_pid: Uuid,
    input: UpdatePrizeInput,
) -> Result<LuckyDrawPrizeView, AppError> {
    let next_title = input
        .title
        .as_deref()
        .map(validate_prize_title)
        .transpose()?;
    let next_description = match input.description {
        None => None,
        Some(inner) => Some(validate_prize_description(inner.as_deref())?),
    };
    let next_quantity = input.quantity.map(validate_prize_quantity).transpose()?;
    let next_order = input
        .display_order
        .map(validate_prize_display_order)
        .transpose()?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event =
        authorize_event_lucky_draw_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let prize = PrizeModel::find_active_by_event_and_pid_for_update(&tx, event.id, prize_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let stats = query_single_prize_stats(&tx, prize.id).await?;
    let active_winner_count = usize::try_from(stats.active_winner_count).unwrap_or(0);
    if let Some(q) = next_quantity {
        let q_usize = usize::try_from(q).unwrap_or(0);
        if q_usize < active_winner_count {
            return Err(AppError::QuantityBelowWonCount {
                active_winner_count,
            });
        }
    }

    let final_title = next_title.unwrap_or_else(|| prize.title.clone());
    let final_description = next_description.unwrap_or_else(|| prize.description.clone());
    let final_quantity = next_quantity.unwrap_or(prize.quantity);
    let final_order = next_order.unwrap_or(prize.display_order);
    let final_exclude_staff = input.exclude_staff.unwrap_or(prize.exclude_staff);
    let final_exclude_speakers = input.exclude_speakers.unwrap_or(prize.exclude_speakers);
    let final_exclude_prior = input
        .exclude_prior_event_winners
        .unwrap_or(prize.exclude_prior_event_winners);

    let now = Utc::now().fixed_offset();
    let mut active: event_lucky_draw_prizes::ActiveModel = prize.into();
    active.title = Set(final_title.clone());
    active.description = Set(final_description);
    active.quantity = Set(final_quantity);
    active.display_order = Set(final_order);
    active.exclude_staff = Set(final_exclude_staff);
    active.exclude_speakers = Set(final_exclude_speakers);
    active.exclude_prior_event_winners = Set(final_exclude_prior);
    active.updated_at = Set(now);
    let updated = active.update(&tx).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::LuckyDrawPrizeUpdated {
            event_pid: event.pid,
            prize_pid: updated.pid,
            prize_title: final_title,
            quantity: final_quantity,
        },
    )
    .await?;

    let eligible_count = query_eligible_candidates(
        &tx,
        event.id,
        updated.id,
        updated.exclude_staff,
        updated.exclude_speakers,
        updated.exclude_prior_event_winners,
    )
    .await?
    .len();

    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:lucky_draw", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(build_prize_view(
        &updated,
        active_winner_count,
        eligible_count,
        stats.latest_round_number,
    ))
}

/// Soft-archive a prize category when it has zero winners (`204 No Content`).
///
/// # Errors
/// Returns `409 prize_has_winners` if any winner record references this prize.
pub async fn archive_prize(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    prize_pid: Uuid,
) -> Result<(), AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event =
        authorize_event_lucky_draw_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let prize = PrizeModel::find_active_by_event_and_pid_for_update(&tx, event.id, prize_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let stats = query_single_prize_stats(&tx, prize.id).await?;
    if stats.total_winner_count > 0 {
        return Err(AppError::PrizeHasWinners);
    }

    let prize_pid_val = prize.pid;
    let prize_title = prize.title.clone();
    let now = Utc::now().fixed_offset();
    let mut active: event_lucky_draw_prizes::ActiveModel = prize.into();
    active.archived_at = Set(Some(now));
    active.updated_at = Set(now);
    active.update(&tx).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        prize_pid_val,
        AuditPayload::LuckyDrawPrizeArchived {
            event_pid: event.pid,
            prize_pid: prize_pid_val,
            prize_title,
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:lucky_draw", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(())
}

/// Execute a CSPRNG lucky draw round for a prize (`201 Created` or `200 OK` on idempotent replay).
///
/// # Errors
/// Returns `409` on `event_not_eligible_for_draw`, `prize_quantity_filled`, `no_eligible_participants`,
/// or `insufficient_eligible_participants`.
pub async fn execute_draw(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    prize_pid: Uuid,
    input: ExecuteDrawInput,
) -> Result<LuckyDrawRoundResultView, AppError> {
    if !(1..=MAX_DRAW_BATCH_SIZE).contains(&input.count) {
        return Err(AppError::validation(
            "count",
            "range",
            "Draw count must be between 1 and 10.",
        ));
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let event =
        authorize_event_lucky_draw_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let prize = PrizeModel::find_active_by_event_and_pid_for_update(&tx, event.id, prize_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    // Idempotent retry check before status/slot gates so safe network retries replay cleanly.
    let existing_for_request = event_lucky_draw_winners::Entity::find()
        .filter(event_lucky_draw_winners::Column::EventId.eq(event.id))
        .filter(event_lucky_draw_winners::Column::DrawRequestId.eq(input.draw_request_id))
        .all(&tx)
        .await?;
    if !existing_for_request.is_empty() {
        if existing_for_request.iter().any(|w| w.prize_id != prize.id) {
            return Err(AppError::validation(
                "draw_request_id",
                "conflict",
                "This draw_request_id was already used for another prize.",
            ));
        }
        let stats = query_single_prize_stats(&tx, prize.id).await?;
        let active_winner_count = usize::try_from(stats.active_winner_count).unwrap_or(0);
        let eligible_count_after = query_eligible_candidates(
            &tx,
            event.id,
            prize.id,
            prize.exclude_staff,
            prize.exclude_speakers,
            prize.exclude_prior_event_winners,
        )
        .await?
        .len();
        let prize_view = build_prize_view(
            &prize,
            active_winner_count,
            eligible_count_after,
            stats.latest_round_number,
        );
        let remaining_slots = prize_view.remaining_slots;
        let winners =
            query_hydrated_winners_by_request(&tx, event.id, input.draw_request_id).await?;
        tx.commit().await?;
        return Ok(LuckyDrawRoundResultView {
            prize: prize_view,
            winners,
            remaining_slots,
            eligible_count_after,
            draw_request_id: input.draw_request_id,
            idempotent_replay: true,
        });
    }

    let event_status = event.status_enum()?;
    if !matches!(
        event_status,
        EventStatus::Published | EventStatus::Completed
    ) {
        return Err(AppError::EventNotEligibleForDraw);
    }
    let readiness = query_readiness(&tx, event.id).await?;
    if readiness.checked_in_count <= 0 {
        return Err(AppError::EventNotEligibleForDraw);
    }

    let stats = query_single_prize_stats(&tx, prize.id).await?;
    let active_winner_count = usize::try_from(stats.active_winner_count).unwrap_or(0);
    let prize_qty = usize::try_from(prize.quantity).unwrap_or(0);
    let remaining_before = prize_qty.saturating_sub(active_winner_count);
    let requested_usize = usize::try_from(input.count).unwrap_or(usize::MAX);
    if remaining_before == 0 || requested_usize > remaining_before {
        return Err(AppError::PrizeQuantityFilled);
    }

    let mut eligible_pool = query_eligible_candidates(
        &tx,
        event.id,
        prize.id,
        prize.exclude_staff,
        prize.exclude_speakers,
        prize.exclude_prior_event_winners,
    )
    .await?;
    if eligible_pool.is_empty() {
        return Err(AppError::NoEligibleParticipants);
    }
    if requested_usize > eligible_pool.len() {
        return Err(AppError::InsufficientEligibleParticipants {
            requested: input.count,
            available: eligible_pool.len(),
        });
    }

    let pool_size_i32 = i32::try_from(eligible_pool.len())
        .map_err(|_| AppError::Internal("eligible_pool_size overflow".into()))?;
    let next_round = stats.latest_round_number.saturating_add(1).max(1);
    let now = Utc::now().fixed_offset();

    let chosen: Vec<EligibleCandidate> = {
        let mut rng = rand::rng();
        pick_csprng_winners(&mut eligible_pool, requested_usize, &mut rng).to_vec()
    };

    for (slot_idx, candidate) in chosen.iter().enumerate() {
        let slot_i32 = i32::try_from(slot_idx)
            .map_err(|_| AppError::Internal("slot_index overflow".into()))?;
        event_lucky_draw_winners::ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(event.id),
            prize_id: Set(prize.id),
            user_id: Set(candidate.user_id),
            check_in_id: Set(candidate.check_in_id),
            round_number: Set(next_round),
            slot_index: Set(slot_i32),
            draw_request_id: Set(input.draw_request_id),
            eligible_pool_size: Set(pool_size_i32),
            status: Set(LuckyDrawWinnerStatus::Won.as_str().to_string()),
            drawn_by: Set(actor.id),
            drawn_at: Set(now),
            claimed_at: Set(None),
            claimed_by: Set(None),
            forfeited_at: Set(None),
            forfeited_by: Set(None),
            forfeit_reason: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(&tx)
        .await?;
    }

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        prize.pid,
        AuditPayload::LuckyDrawExecuted {
            event_pid: event.pid,
            prize_pid: prize.pid,
            prize_title: prize.title.clone(),
            round_number: next_round,
            eligible_pool_size: pool_size_i32,
            winner_count: chosen.len(),
            draw_request_id: input.draw_request_id,
        },
    )
    .await?;

    let eligible_count_after = query_eligible_candidates(
        &tx,
        event.id,
        prize.id,
        prize.exclude_staff,
        prize.exclude_speakers,
        prize.exclude_prior_event_winners,
    )
    .await?
    .len();
    let new_active_count = active_winner_count.saturating_add(chosen.len());
    let prize_view = build_prize_view(&prize, new_active_count, eligible_count_after, next_round);
    let remaining_after = prize_view.remaining_slots;
    let winners = query_hydrated_winners_by_request(&tx, event.id, input.draw_request_id).await?;

    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:lucky_draw", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(LuckyDrawRoundResultView {
        prize: prize_view,
        winners,
        remaining_slots: remaining_after,
        eligible_count_after,
        draw_request_id: input.draw_request_id,
        idempotent_replay: false,
    })
}

/// Mark a drawn winner as `claimed` (`200 OK`).
///
/// # Errors
/// Returns `409 winner_already_forfeited` if already forfeited.
pub async fn mark_winner_claimed(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    winner_pid: Uuid,
) -> Result<LuckyDrawWinnerView, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event =
        authorize_event_lucky_draw_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let winner = WinnerModel::find_by_event_and_pid_for_update(&tx, event.id, winner_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    match winner.status_enum()? {
        LuckyDrawWinnerStatus::ForfeitedAbsent => {
            return Err(AppError::WinnerAlreadyForfeited);
        }
        LuckyDrawWinnerStatus::Claimed => {
            let view = query_hydrated_winner_by_pid(&tx, winner_pid).await?;
            tx.commit().await?;
            return Ok(view);
        }
        LuckyDrawWinnerStatus::Won => {}
    }

    let prize = event_lucky_draw_prizes::Entity::find_by_id(winner.prize_id)
        .one(&tx)
        .await?
        .ok_or_else(|| AppError::Internal("winner references missing prize".into()))?;

    let now = Utc::now().fixed_offset();
    let round_number = winner.round_number;
    let mut active: event_lucky_draw_winners::ActiveModel = winner.into();
    active.status = Set(LuckyDrawWinnerStatus::Claimed.as_str().to_string());
    active.claimed_at = Set(Some(now));
    active.claimed_by = Set(Some(actor.id));
    active.updated_at = Set(now);
    active.update(&tx).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        winner_pid,
        AuditPayload::LuckyDrawWinnerClaimed {
            event_pid: event.pid,
            prize_pid: prize.pid,
            prize_title: prize.title,
            winner_pid,
            round_number,
        },
    )
    .await?;

    let view = query_hydrated_winner_by_pid(&tx, winner_pid).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:lucky_draw", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// Mark a drawn winner absent (`forfeited_absent`) and optionally draw one replacement atomically.
///
/// # Errors
/// Returns `409 winner_already_forfeited` or `409 no_eligible_participants` when `redraw_immediately`
/// finds zero remaining eligible participants.
pub async fn forfeit_winner(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    winner_pid: Uuid,
    input: ForfeitWinnerInput,
) -> Result<ForfeitAndRedrawResultView, AppError> {
    let clean_reason = validate_forfeit_reason(input.reason.as_deref())?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event =
        authorize_event_lucky_draw_in_tx(&tx, event_pid, actor, actor_token_version).await?;

    // Lock prize before winner when prize is active to uphold global lock order:
    // `events FOR UPDATE` -> `event_lucky_draw_prizes FOR UPDATE` -> `event_lucky_draw_winners FOR UPDATE`.
    let pre_winner = event_lucky_draw_winners::Entity::find()
        .filter(event_lucky_draw_winners::Column::EventId.eq(event.id))
        .filter(event_lucky_draw_winners::Column::Pid.eq(winner_pid))
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    let prize = event_lucky_draw_prizes::Entity::find_by_id(pre_winner.prize_id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or_else(|| AppError::Internal("winner references missing prize".into()))?;

    let winner = WinnerModel::find_by_event_and_pid_for_update(&tx, event.id, winner_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    match winner.status_enum()? {
        LuckyDrawWinnerStatus::ForfeitedAbsent => {
            return Err(AppError::WinnerAlreadyForfeited);
        }
        LuckyDrawWinnerStatus::Claimed => {
            return Err(AppError::InvalidStateTransition {
                from: LuckyDrawWinnerStatus::Claimed.as_str().to_string(),
                to: LuckyDrawWinnerStatus::ForfeitedAbsent.as_str().to_string(),
            });
        }
        LuckyDrawWinnerStatus::Won => {}
    }

    let now = Utc::now().fixed_offset();
    let original_round = winner.round_number;
    let mut active: event_lucky_draw_winners::ActiveModel = winner.into();
    active.status = Set(LuckyDrawWinnerStatus::ForfeitedAbsent.as_str().to_string());
    active.forfeited_at = Set(Some(now));
    active.forfeited_by = Set(Some(actor.id));
    active.forfeit_reason = Set(clean_reason.clone());
    active.updated_at = Set(now);
    active.update(&tx).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        winner_pid,
        AuditPayload::LuckyDrawWinnerForfeited {
            event_pid: event.pid,
            prize_pid: prize.pid,
            prize_title: prize.title.clone(),
            winner_pid,
            round_number: original_round,
            reason: clean_reason,
            redraw_triggered: input.redraw_immediately,
        },
    )
    .await?;

    let mut replacement_winner: Option<LuckyDrawWinnerView> = None;
    let mut stats = query_single_prize_stats(&tx, prize.id).await?;

    if input.redraw_immediately {
        let event_status = event.status_enum()?;
        if !matches!(
            event_status,
            EventStatus::Published | EventStatus::Completed
        ) {
            return Err(AppError::EventNotEligibleForDraw);
        }
        let active_count = usize::try_from(stats.active_winner_count).unwrap_or(0);
        let qty = usize::try_from(prize.quantity).unwrap_or(0);
        if active_count >= qty {
            return Err(AppError::PrizeQuantityFilled);
        }

        let mut eligible_pool = query_eligible_candidates(
            &tx,
            event.id,
            prize.id,
            prize.exclude_staff,
            prize.exclude_speakers,
            prize.exclude_prior_event_winners,
        )
        .await?;
        if eligible_pool.is_empty() {
            return Err(AppError::NoEligibleParticipants);
        }

        let redraw_request_id = input.redraw_request_id.unwrap_or_else(Uuid::new_v4);
        let pool_size_i32 = i32::try_from(eligible_pool.len())
            .map_err(|_| AppError::Internal("eligible_pool_size overflow".into()))?;
        let next_round = stats.latest_round_number.saturating_add(1).max(1);

        let chosen = {
            let mut rng = rand::rng();
            pick_csprng_winners(&mut eligible_pool, 1, &mut rng)
                .first()
                .cloned()
                .ok_or(AppError::NoEligibleParticipants)?
        };

        let replacement_pid = Uuid::new_v4();
        event_lucky_draw_winners::ActiveModel {
            pid: Set(replacement_pid),
            event_id: Set(event.id),
            prize_id: Set(prize.id),
            user_id: Set(chosen.user_id),
            check_in_id: Set(chosen.check_in_id),
            round_number: Set(next_round),
            slot_index: Set(0),
            draw_request_id: Set(redraw_request_id),
            eligible_pool_size: Set(pool_size_i32),
            status: Set(LuckyDrawWinnerStatus::Won.as_str().to_string()),
            drawn_by: Set(actor.id),
            drawn_at: Set(now),
            claimed_at: Set(None),
            claimed_by: Set(None),
            forfeited_at: Set(None),
            forfeited_by: Set(None),
            forfeit_reason: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(&tx)
        .await?;

        AuditModel::record_in_tx(
            &tx,
            actor.id,
            prize.pid,
            AuditPayload::LuckyDrawExecuted {
                event_pid: event.pid,
                prize_pid: prize.pid,
                prize_title: prize.title.clone(),
                round_number: next_round,
                eligible_pool_size: pool_size_i32,
                winner_count: 1,
                draw_request_id: redraw_request_id,
            },
        )
        .await?;

        replacement_winner = Some(query_hydrated_winner_by_pid(&tx, replacement_pid).await?);
        stats = query_single_prize_stats(&tx, prize.id).await?;
    }

    let forfeited_winner = query_hydrated_winner_by_pid(&tx, winner_pid).await?;
    let eligible_count_after = query_eligible_candidates(
        &tx,
        event.id,
        prize.id,
        prize.exclude_staff,
        prize.exclude_speakers,
        prize.exclude_prior_event_winners,
    )
    .await?
    .len();
    let prize_view = build_prize_view(
        &prize,
        usize::try_from(stats.active_winner_count).unwrap_or(0),
        eligible_count_after,
        stats.latest_round_number,
    );

    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:lucky_draw", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(ForfeitAndRedrawResultView {
        forfeited_winner,
        replacement_winner,
        prize: prize_view,
        eligible_count_after,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn ticket_suffix_keeps_last_four_chars_without_leaking_full_code() {
        assert_eq!(ticket_suffix("A1B2C3D4"), "C3D4");
        assert_eq!(ticket_suffix(" 9f "), "9f");
        assert_eq!(ticket_suffix("W9F2A"), "9F2A");
    }

    #[test]
    fn csprng_pick_selects_distinct_winners_without_panic() {
        let mut candidates: Vec<i64> = (1..=25).collect();
        let mut rng = rand::rng();
        let chosen = pick_csprng_winners(&mut candidates, 5, &mut rng);
        assert_eq!(chosen.len(), 5);
        let unique: HashSet<i64> = chosen.iter().copied().collect();
        assert_eq!(unique.len(), 5);
        assert!(unique.iter().all(|id| (1..=25).contains(id)));
    }
}
