//! Discovery / Referral Attribution service (`P2-F05`).
//!
//! Handles authoritative registration attribution recording (`ON CONFLICT (event_id, user_id)
//! DO NOTHING`), referral code management (`Admin` global/event, `co_organizer` event-scoped),
//! and event/community funnel reporting.

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    DbBackend, EntityTrait, FromQueryResult, QueryFilter, Statement,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        _entities::users,
        admin_audit_logs::{AuditPayload, Model as AuditModel},
        attribution::{canonicalize_ref_code, resolve_attribution, RawAttributionSignals},
        events::{self, EventStatus},
        referral_codes::{
            self, validate_partner_category, validate_referral_code_slug, validate_referral_label,
        },
    },
    services::{
        begin_locking_tx, event_staff,
        realtime::{self, EventAudience, RealtimeModule},
    },
    views::{
        attribution::{
            AttributionCampaignRowView, AttributionFunnelRowView, AttributionSummaryView,
            EventAttributionOverviewView, ReferralCodeListResponse, ReferralCodeView,
            RegistrationAttributionInput,
        },
        common::rfc3339,
    },
};

/// Query parameters for listing organizer referral codes.
#[derive(Debug, Clone, Default)]
pub struct ReferralCodeListFilter {
    pub event_id: Option<Uuid>,
    pub is_active: Option<bool>,
    pub partner_category: Option<String>,
}

/// Validated input for creating a referral/ambassador code.
#[derive(Debug, Clone)]
pub struct CreateReferralCodeInput {
    pub code: String,
    pub label: String,
    pub partner_category: Option<String>,
    pub event_id: Option<Uuid>,
    pub is_active: Option<bool>,
}

/// Validated partial update for an existing referral code.
#[derive(Debug, Clone, Default)]
pub struct UpdateReferralCodeInput {
    pub label: Option<String>,
    pub partner_category: Option<String>,
    pub is_active: Option<bool>,
}

/// Round percentage `numerator / denominator * 100.0` to 1 decimal place cleanly (`0.0` when `<= 0`).
#[must_use]
pub fn round_rate_pct(numerator: i64, denominator: i64) -> f64 {
    if denominator <= 0 {
        return 0.0;
    }
    let ratio = (numerator as f64 / denominator as f64) * 100.0;
    (ratio * 10.0).round() / 10.0
}

#[derive(Debug, FromQueryResult)]
struct FunnelRowSql {
    source_channel: String,
    source_key: String,
    label: Option<String>,
    partner_category: Option<String>,
    applied_count: i64,
    confirmed_count: i64,
    checked_in_count: i64,
}

#[derive(Debug, FromQueryResult)]
struct CampaignRowSql {
    utm_source: String,
    utm_campaign: String,
    applied_count: i64,
    confirmed_count: i64,
    checked_in_count: i64,
}

#[derive(Debug, FromQueryResult)]
struct ReferralCodeRowSql {
    id: Uuid,
    code: String,
    label: String,
    partner_category: String,
    event_id: Option<Uuid>,
    event_title: Option<String>,
    is_active: bool,
    applied_count: i64,
    confirmed_count: i64,
    checked_in_count: i64,
    created_at: chrono::DateTime<chrono::FixedOffset>,
}

fn to_funnel_view(row: FunnelRowSql) -> AttributionFunnelRowView {
    let confirm_rate_pct = round_rate_pct(row.confirmed_count, row.applied_count);
    let show_up_rate_pct = round_rate_pct(row.checked_in_count, row.confirmed_count);
    AttributionFunnelRowView {
        source_channel: row.source_channel,
        source_key: row.source_key,
        label: row.label,
        partner_category: row.partner_category,
        applied_count: row.applied_count,
        confirmed_count: row.confirmed_count,
        checked_in_count: row.checked_in_count,
        confirm_rate_pct,
        show_up_rate_pct,
    }
}

fn to_referral_code_view(row: ReferralCodeRowSql) -> ReferralCodeView {
    ReferralCodeView {
        id: row.id,
        code: row.code,
        label: row.label,
        partner_category: row.partner_category,
        event_id: row.event_id,
        event_title: row.event_title,
        is_active: row.is_active,
        applied_count: row.applied_count,
        confirmed_count: row.confirmed_count,
        checked_in_count: row.checked_in_count,
        created_at: rfc3339(row.created_at),
    }
}

const SCOPED_ATTRIBUTIONS_CTE: &str = "WITH scoped_attributions AS (
  SELECT ea.id,
         ea.event_id,
         ea.user_id,
         ea.source_channel,
         ea.source_key,
         ea.utm_source,
         ea.utm_campaign,
         rc.label AS referral_label,
         rc.partner_category AS referral_partner_category,
         EXISTS (
           SELECT 1
             FROM event_participations ep
            WHERE ep.event_id = ea.event_id
              AND ep.user_id = ea.user_id
              AND ep.participation_type = 'attendee'
              AND ep.status = 'registered'
         ) AS is_confirmed,
         EXISTS (
           SELECT 1
             FROM event_check_ins ci
             JOIN event_tickets et ON et.id = ci.ticket_id
             JOIN event_participations ep ON ep.id = et.participation_id
            WHERE ep.event_id = ea.event_id
              AND ep.user_id = ea.user_id
              AND ep.participation_type = 'attendee'
              AND ep.status = 'registered'
         ) AS is_checked_in
    FROM event_attributions ea
    JOIN events e ON e.id = ea.event_id
    LEFT JOIN referral_codes rc ON rc.id = ea.referral_code_id
   WHERE ($1::integer IS NULL OR e.starts_at >= now() - ($1::integer * interval '1 month'))
     AND ($2::bigint IS NULL OR e.series_id = $2::bigint)
     AND ($3::bigint IS NULL OR ea.event_id = $3::bigint)
) ";

/// Query scoped channel, top source, and campaign attribution funnels.
///
/// # Errors
/// Propagates database query errors.
pub(crate) async fn load_attribution_summary_scoped<C: ConnectionTrait>(
    db: &C,
    months: Option<i32>,
    series_id: Option<i64>,
    event_id: Option<i64>,
) -> Result<AttributionSummaryView, AppError> {
    let binds = vec![months.into(), series_id.into(), event_id.into()];

    let by_channel_sql = format!(
        "{SCOPED_ATTRIBUTIONS_CTE}
         SELECT source_channel::text AS source_channel,
                source_channel::text AS source_key,
                NULL::text AS label,
                NULL::text AS partner_category,
                COUNT(*) AS applied_count,
                COUNT(*) FILTER (WHERE is_confirmed) AS confirmed_count,
                COUNT(*) FILTER (WHERE is_checked_in) AS checked_in_count
           FROM scoped_attributions
          GROUP BY source_channel
          ORDER BY applied_count DESC,
                   CASE source_channel
                     WHEN 'referral_code' THEN 1
                     WHEN 'utm' THEN 2
                     WHEN 'self_reported' THEN 3
                     ELSE 4
                   END ASC"
    );
    let by_channel: Vec<AttributionFunnelRowView> = FunnelRowSql::find_by_statement(
        Statement::from_sql_and_values(DbBackend::Postgres, by_channel_sql, binds.clone()),
    )
    .all(db)
    .await?
    .into_iter()
    .map(to_funnel_view)
    .collect();

    let top_sources_sql = format!(
        "{SCOPED_ATTRIBUTIONS_CTE}
         SELECT source_channel::text AS source_channel,
                source_key::text AS source_key,
                MAX(referral_label)::text AS label,
                MAX(referral_partner_category)::text AS partner_category,
                COUNT(*) AS applied_count,
                COUNT(*) FILTER (WHERE is_confirmed) AS confirmed_count,
                COUNT(*) FILTER (WHERE is_checked_in) AS checked_in_count
           FROM scoped_attributions
          WHERE source_channel <> 'direct_organic'
          GROUP BY source_channel, source_key
          ORDER BY applied_count DESC, confirmed_count DESC, source_channel ASC, source_key ASC
          LIMIT 25"
    );
    let top_sources: Vec<AttributionFunnelRowView> = FunnelRowSql::find_by_statement(
        Statement::from_sql_and_values(DbBackend::Postgres, top_sources_sql, binds.clone()),
    )
    .all(db)
    .await?
    .into_iter()
    .map(to_funnel_view)
    .collect();

    let top_campaigns_sql = format!(
        "{SCOPED_ATTRIBUTIONS_CTE}
         SELECT utm_source::text AS utm_source,
                utm_campaign::text AS utm_campaign,
                COUNT(*) AS applied_count,
                COUNT(*) FILTER (WHERE is_confirmed) AS confirmed_count,
                COUNT(*) FILTER (WHERE is_checked_in) AS checked_in_count
           FROM scoped_attributions
          WHERE utm_source IS NOT NULL
            AND utm_campaign IS NOT NULL
          GROUP BY utm_source, utm_campaign
          ORDER BY applied_count DESC, confirmed_count DESC, utm_source ASC, utm_campaign ASC
          LIMIT 25"
    );
    let top_campaigns: Vec<AttributionCampaignRowView> = CampaignRowSql::find_by_statement(
        Statement::from_sql_and_values(DbBackend::Postgres, top_campaigns_sql, binds),
    )
    .all(db)
    .await?
    .into_iter()
    .map(|row| AttributionCampaignRowView {
        utm_source: row.utm_source,
        utm_campaign: row.utm_campaign,
        applied_count: row.applied_count,
        confirmed_count: row.confirmed_count,
        checked_in_count: row.checked_in_count,
    })
    .collect();

    let total_attributed_applicants = by_channel.iter().map(|r| r.applied_count).sum();

    Ok(AttributionSummaryView {
        total_attributed_applicants,
        by_channel,
        top_sources,
        top_campaigns,
    })
}

/// Resolve and atomically insert a single-touch `(event_id, user_id)` attribution record inside an
/// attendee registration transaction (`ON CONFLICT (event_id, user_id) DO NOTHING`).
///
/// # Errors
/// Returns `AppError` only on unexpected database errors; invalid/unknown attribution tokens
/// gracefully degrade to lower-precedence channels or `direct_organic` without blocking registration.
pub async fn record_registration_attribution_in_tx(
    tx: &DatabaseTransaction,
    event_id: i64,
    user_id: i64,
    participation_id: i64,
    input: Option<&RegistrationAttributionInput>,
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Result<(), AppError> {
    let canonical_ref = input.and_then(|i| canonicalize_ref_code(i.ref_code.as_deref()));
    let matched_referral_code = match canonical_ref {
        Some(ref code) => {
            referral_codes::Model::find_active_match_for_event(tx, event_id, code).await?
        }
        None => None,
    };

    let resolved = resolve_attribution(RawAttributionSignals {
        matched_referral_code,
        utm_source: input.and_then(|i| i.utm_source.as_deref()),
        utm_medium: input.and_then(|i| i.utm_medium.as_deref()),
        utm_campaign: input.and_then(|i| i.utm_campaign.as_deref()),
        utm_content: input.and_then(|i| i.utm_content.as_deref()),
        self_reported_source: input.and_then(|i| i.self_reported_source.as_deref()),
    });

    tx.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "INSERT INTO event_attributions (
           pid,
           event_id,
           user_id,
           participation_id,
           source_channel,
           source_key,
           referral_code_id,
           utm_source,
           utm_medium,
           utm_campaign,
           utm_content,
           self_reported_source,
           captured_at,
           created_at
         ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $13)
         ON CONFLICT (event_id, user_id) DO NOTHING",
        vec![
            Uuid::new_v4().into(),
            event_id.into(),
            user_id.into(),
            Some(participation_id).into(),
            resolved.source_channel.as_str().into(),
            resolved.source_key.into(),
            resolved.referral_code_id.into(),
            resolved.utm_source.into(),
            resolved.utm_medium.into(),
            resolved.utm_campaign.into(),
            resolved.utm_content.into(),
            resolved
                .self_reported_source
                .map(|s| s.as_str().to_string())
                .into(),
            now.into(),
        ],
    ))
    .await?;

    Ok(())
}

async fn load_referral_code_view_by_id<C: ConnectionTrait>(
    db: &C,
    code_id: i64,
    event_id_scope: Option<i64>,
) -> Result<ReferralCodeView, AppError> {
    let row = ReferralCodeRowSql::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT rc.pid AS id,
                rc.code,
                rc.label,
                rc.partner_category,
                e.pid AS event_id,
                e.title AS event_title,
                rc.is_active,
                COALESCE((
                  SELECT COUNT(*)
                    FROM event_attributions ea
                   WHERE ea.referral_code_id = rc.id
                     AND ($2::bigint IS NULL OR ea.event_id = $2::bigint)
                ), 0) AS applied_count,
                COALESCE((
                  SELECT COUNT(*)
                    FROM event_attributions ea
                   WHERE ea.referral_code_id = rc.id
                     AND ($2::bigint IS NULL OR ea.event_id = $2::bigint)
                     AND EXISTS (
                       SELECT 1
                         FROM event_participations ep
                        WHERE ep.event_id = ea.event_id
                          AND ep.user_id = ea.user_id
                          AND ep.participation_type = 'attendee'
                          AND ep.status = 'registered'
                     )
                ), 0) AS confirmed_count,
                COALESCE((
                  SELECT COUNT(*)
                    FROM event_attributions ea
                   WHERE ea.referral_code_id = rc.id
                     AND ($2::bigint IS NULL OR ea.event_id = $2::bigint)
                     AND EXISTS (
                       SELECT 1
                         FROM event_check_ins ci
                         JOIN event_tickets et ON et.id = ci.ticket_id
                         JOIN event_participations ep ON ep.id = et.participation_id
                        WHERE ep.event_id = ea.event_id
                          AND ep.user_id = ea.user_id
                          AND ep.participation_type = 'attendee'
                          AND ep.status = 'registered'
                     )
                ), 0) AS checked_in_count,
                rc.created_at
           FROM referral_codes rc
           LEFT JOIN events e ON e.id = rc.event_id
          WHERE rc.id = $1",
        vec![code_id.into(), event_id_scope.into()],
    ))
    .one(db)
    .await?
    .ok_or(AppError::ReferralCodeNotFound)?;

    Ok(to_referral_code_view(row))
}

async fn verify_fresh_caller_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    actor_token_version: i32,
) -> Result<(Actor, bool), AppError> {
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
    Ok((fresh_caller, caller_row.email_verified_at.is_some()))
}

/// List referral codes (`Admin` sees global/all or filtered; scoped `co_organizer` sees codes for
/// their assigned `event_id` plus community-wide global codes).
///
/// # Errors
/// Returns `403 Forbidden`, `400 validation_failed`, or `404 NotFound` on scope/filter failures.
pub async fn list_referral_codes(
    ctx: &AppContext,
    actor: &Actor,
    filter: ReferralCodeListFilter,
) -> Result<ReferralCodeListResponse, AppError> {
    let category_filter = filter
        .partner_category
        .as_deref()
        .map(validate_partner_category)
        .transpose()?
        .map(|c| c.as_str().to_string());

    let scope =
        event_staff::resolve_cross_event_list_scope(&ctx.db, actor, filter.event_id).await?;
    if actor.role == Role::Admin && filter.event_id.is_some() && scope.is_none() {
        return Err(AppError::NotFound);
    }

    let event_id_scope = scope.map(|(ev, _)| ev.id);

    let rows = ReferralCodeRowSql::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT rc.pid AS id,
                rc.code,
                rc.label,
                rc.partner_category,
                e.pid AS event_id,
                e.title AS event_title,
                rc.is_active,
                COALESCE((
                  SELECT COUNT(*)
                    FROM event_attributions ea
                   WHERE ea.referral_code_id = rc.id
                     AND ($1::bigint IS NULL OR ea.event_id = $1::bigint)
                ), 0) AS applied_count,
                COALESCE((
                  SELECT COUNT(*)
                    FROM event_attributions ea
                   WHERE ea.referral_code_id = rc.id
                     AND ($1::bigint IS NULL OR ea.event_id = $1::bigint)
                     AND EXISTS (
                       SELECT 1
                         FROM event_participations ep
                        WHERE ep.event_id = ea.event_id
                          AND ep.user_id = ea.user_id
                          AND ep.participation_type = 'attendee'
                          AND ep.status = 'registered'
                     )
                ), 0) AS confirmed_count,
                COALESCE((
                  SELECT COUNT(*)
                    FROM event_attributions ea
                   WHERE ea.referral_code_id = rc.id
                     AND ($1::bigint IS NULL OR ea.event_id = $1::bigint)
                     AND EXISTS (
                       SELECT 1
                         FROM event_check_ins ci
                         JOIN event_tickets et ON et.id = ci.ticket_id
                         JOIN event_participations ep ON ep.id = et.participation_id
                        WHERE ep.event_id = ea.event_id
                          AND ep.user_id = ea.user_id
                          AND ep.participation_type = 'attendee'
                          AND ep.status = 'registered'
                     )
                ), 0) AS checked_in_count,
                rc.created_at
           FROM referral_codes rc
           LEFT JOIN events e ON e.id = rc.event_id
          WHERE ($1::bigint IS NULL OR rc.event_id = $1::bigint OR rc.event_id IS NULL)
            AND ($2::boolean IS NULL OR rc.is_active = $2::boolean)
            AND ($3::text IS NULL OR rc.partner_category = $3::text)
          ORDER BY (rc.event_id IS NULL) ASC, rc.created_at DESC, rc.id DESC",
        vec![
            event_id_scope.into(),
            filter.is_active.into(),
            category_filter.into(),
        ],
    ))
    .all(&ctx.db)
    .await?;

    Ok(ReferralCodeListResponse {
        codes: rows.into_iter().map(to_referral_code_view).collect(),
    })
}

/// Create a community-wide (`Admin` only) or event-scoped (`Admin` or verified `co_organizer`)
/// referral code inside a locking transaction with an append-only audit entry.
///
/// # Errors
/// Returns `400`, `403`, `404`, or `409 referral_code_already_exists`.
pub async fn create_referral_code(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    input: CreateReferralCodeInput,
) -> Result<ReferralCodeView, AppError> {
    if input.event_id.is_none() && actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;

    let code = validate_referral_code_slug(&input.code)?;
    let label = validate_referral_label(&input.label)?;
    let partner_category =
        validate_partner_category(input.partner_category.as_deref().unwrap_or("other"))?;
    let is_active = input.is_active.unwrap_or(true);

    let tx = begin_locking_tx(&ctx.db).await?;

    let target_event = match input.event_id {
        Some(ev_pid) => {
            let event = events::Model::find_by_pid_for_update(&tx, ev_pid)
                .await?
                .ok_or(AppError::NotFound)?;
            let event_status = event.status_enum()?;
            if actor.role != Role::Admin && event_status == EventStatus::Draft {
                return Err(AppError::NotFound);
            }
            let staff_role =
                event_staff::lock_event_staff_role_in_tx(&tx, event.id, event_status, actor)
                    .await?;
            let (fresh_caller, email_verified) =
                verify_fresh_caller_in_tx(&tx, actor, actor_token_version).await?;
            if !policies::can_manage_event_referral_codes(&fresh_caller, email_verified, staff_role)
            {
                return Err(AppError::Forbidden);
            }
            Some(event)
        }
        None => {
            let (fresh_caller, _) =
                verify_fresh_caller_in_tx(&tx, actor, actor_token_version).await?;
            if !policies::can_manage_global_referral_codes(&fresh_caller) {
                return Err(AppError::Forbidden);
            }
            None
        }
    };

    let duplicate = match target_event.as_ref() {
        Some(ev) => referral_codes::Entity::find()
            .filter(referral_codes::Column::EventId.eq(ev.id))
            .filter(referral_codes::Column::Code.eq(&code))
            .one(&tx)
            .await?
            .is_some(),
        None => referral_codes::Entity::find()
            .filter(referral_codes::Column::EventId.is_null())
            .filter(referral_codes::Column::Code.eq(&code))
            .one(&tx)
            .await?
            .is_some(),
    };
    if duplicate {
        return Err(AppError::ReferralCodeAlreadyExists);
    }

    let now = Utc::now().fixed_offset();
    let pid = Uuid::new_v4();
    let event_id_db = target_event.as_ref().map(|e| e.id);
    let event_pid_opt = target_event.as_ref().map(|e| e.pid);
    let event_title_opt = target_event.as_ref().map(|e| e.title.clone());

    let inserted = referral_codes::ActiveModel {
        pid: Set(pid),
        code: Set(code.clone()),
        label: Set(label.clone()),
        partner_category: Set(partner_category.as_str().to_string()),
        event_id: Set(event_id_db),
        is_active: Set(is_active),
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
        AuditPayload::ReferralCodeCreated {
            code_id: inserted.pid,
            code: inserted.code.clone(),
            event_id: event_pid_opt,
            partner_category: inserted.partner_category.clone(),
        },
    )
    .await?;

    tx.commit().await?;

    if let Some(ev_pid) = event_pid_opt {
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::Analytics,
            ev_pid,
            format!("event:{ev_pid}:attribution"),
            EventAudience::EventStaff {
                event_pid: ev_pid,
                min_role: EventStaffRole::CoOrganizer,
            },
        );
    }
    realtime::publish(
        ctx,
        RealtimeModule::Analytics,
        "admin:analytics",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);

    Ok(ReferralCodeView {
        id: inserted.pid,
        code: inserted.code,
        label: inserted.label,
        partner_category: inserted.partner_category,
        event_id: event_pid_opt,
        event_title: event_title_opt,
        is_active: inserted.is_active,
        applied_count: 0,
        confirmed_count: 0,
        checked_in_count: 0,
        created_at: rfc3339(inserted.created_at),
    })
}

/// Update `label`, `partner_category`, or `is_active` on an existing referral code.
///
/// # Errors
/// Returns `400`, `403`, or `404 referral_code_not_found`.
pub async fn update_referral_code(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    code_pid: Uuid,
    input: UpdateReferralCodeInput,
) -> Result<ReferralCodeView, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;

    let next_label = input
        .label
        .as_deref()
        .map(validate_referral_label)
        .transpose()?;
    let next_category = input
        .partner_category
        .as_deref()
        .map(validate_partner_category)
        .transpose()?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let existing = referral_codes::Model::find_by_pid_for_update(&tx, code_pid).await?;

    let event_pid_opt = match existing.event_id {
        Some(ev_id) => {
            let event = events::Entity::find_by_id(ev_id)
                .one(&tx)
                .await?
                .ok_or(AppError::NotFound)?;
            let event_status = event.status_enum()?;
            if actor.role != Role::Admin && event_status == EventStatus::Draft {
                return Err(AppError::NotFound);
            }
            let staff_role =
                event_staff::lock_event_staff_role_in_tx(&tx, event.id, event_status, actor)
                    .await?;
            let (fresh_caller, email_verified) =
                verify_fresh_caller_in_tx(&tx, actor, actor_token_version).await?;
            if !policies::can_manage_event_referral_codes(&fresh_caller, email_verified, staff_role)
            {
                return Err(AppError::Forbidden);
            }
            Some(event.pid)
        }
        None => {
            let (fresh_caller, _) =
                verify_fresh_caller_in_tx(&tx, actor, actor_token_version).await?;
            if !policies::can_manage_global_referral_codes(&fresh_caller) {
                return Err(AppError::Forbidden);
            }
            None
        }
    };

    let was_active = existing.is_active;
    let final_is_active = input.is_active.unwrap_or(existing.is_active);
    let final_label = next_label.unwrap_or_else(|| existing.label.clone());
    let final_category = next_category
        .map(|c| c.as_str().to_string())
        .unwrap_or_else(|| existing.partner_category.clone());
    let now = Utc::now().fixed_offset();
    let code_id = existing.id;
    let event_id_scope = existing.event_id;

    let mut active: referral_codes::ActiveModel = existing.into();
    active.label = Set(final_label);
    active.partner_category = Set(final_category.clone());
    active.is_active = Set(final_is_active);
    active.updated_at = Set(now);
    let updated = active.update(&tx).await?;

    let payload = if was_active && !final_is_active {
        AuditPayload::ReferralCodeDeactivated {
            code_id: updated.pid,
            code: updated.code.clone(),
            event_id: event_pid_opt,
        }
    } else {
        AuditPayload::ReferralCodeUpdated {
            code_id: updated.pid,
            code: updated.code.clone(),
            event_id: event_pid_opt,
            partner_category: final_category,
            is_active: updated.is_active,
        }
    };

    AuditModel::record_in_tx(&tx, actor.id, updated.pid, payload).await?;

    tx.commit().await?;

    if let Some(ev_pid) = event_pid_opt {
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::Analytics,
            ev_pid,
            format!("event:{ev_pid}:attribution"),
            EventAudience::EventStaff {
                event_pid: ev_pid,
                min_role: EventStaffRole::CoOrganizer,
            },
        );
    }
    realtime::publish(
        ctx,
        RealtimeModule::Analytics,
        "admin:analytics",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);

    load_referral_code_view_by_id(&ctx.db, code_id, event_id_scope).await
}

/// Retrieve per-event discovery & referral attribution overview (`Admin` or verified `co_organizer`).
///
/// # Errors
/// Returns `403 Forbidden` or `404 NotFound` when caller lacks event access or event is missing/draft.
pub async fn event_attribution_summary(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
) -> Result<EventAttributionOverviewView, AppError> {
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    let staff_role = event_staff::require_event_access(
        &ctx.db,
        event.id,
        event_status,
        actor,
        crate::authz::EventStaffRole::CoOrganizer,
    )
    .await?;

    let email_verified = if actor.role == Role::Admin {
        true
    } else {
        users::Entity::find_by_id(actor.id)
            .one(&ctx.db)
            .await?
            .is_some_and(|u| u.email_verified_at.is_some())
    };
    if !policies::can_view_event_attribution(actor, email_verified, staff_role) {
        return Err(AppError::Forbidden);
    }

    #[derive(Debug, FromQueryResult)]
    struct ApplicantCountRow {
        total_applicants: i64,
    }
    let count_row = ApplicantCountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT COUNT(DISTINCT ep.user_id) AS total_applicants
           FROM event_participations ep
          WHERE ep.event_id = $1
            AND ep.participation_type = 'attendee'",
        vec![event.id.into()],
    ))
    .one(&ctx.db)
    .await?;

    let total_applicants = count_row.map_or(0, |r| r.total_applicants);
    let summary = load_attribution_summary_scoped(&ctx.db, None, None, Some(event.id)).await?;

    Ok(EventAttributionOverviewView {
        event_id: event.pid,
        event_title: event.title,
        total_applicants,
        total_attributed_applicants: summary.total_attributed_applicants,
        by_channel: summary.by_channel,
        top_sources: summary.top_sources,
        top_campaigns: summary.top_campaigns,
    })
}
