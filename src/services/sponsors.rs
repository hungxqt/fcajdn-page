//! Sponsors catalog and per-event sponsor attachment services (`P3-F01`).
//!
//! Global lock order (§4 & F23):
//! - Catalog mutations: `sponsors FOR UPDATE` -> `users FOR SHARE` -> `admin_audit_logs` insert
//! - Event sponsor mutations: `events FOR UPDATE` -> `event_staff_assignments FOR SHARE` (if non-admin)
//!   -> `users FOR SHARE` -> `sponsors FOR SHARE` (sorted `id ASC`) -> `event_sponsors FOR UPDATE`
//!   -> `admin_audit_logs` insert

use std::{collections::HashSet, str::FromStr};

use chrono::Utc;
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::Expr, AccessMode, ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition,
    DatabaseTransaction, EntityTrait, IntoActiveModel, IsolationLevel, QueryFilter, QueryOrder,
    TransactionTrait,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::{db_constraint, AppError},
    extractors::listing::{parse_vn_search_patterns, PageParams},
    models::{
        admin_audit_logs::{AuditPayload, Model as AdminAuditLog},
        event_sponsors::{self, ResolvedEventSponsorRow},
        events::{self, EventStatus},
        sponsor_logos,
        sponsors::{
            self, fold_sponsor_name, normalize_custom_note, normalize_custom_note_patch,
            normalize_description, normalize_description_patch, normalize_promo_label,
            normalize_promo_label_patch, normalize_public_https_url,
            normalize_public_https_url_patch, normalize_sponsor_name, validate_display_order,
            validate_promo_pair, CommunityPartnerTier, EventSponsorTier, SponsorStatus,
        },
        users,
    },
    services::{
        begin_locking_tx, event_staff, fetch_page,
        realtime::{self, EventAudience, RealtimeModule},
    },
};

pub const MAX_EVENT_SPONSORS_PER_EVENT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogStatusFilter {
    All,
    Active,
    Archived,
}

impl CatalogStatusFilter {
    /// Parse `status` query param (`active` | `archived` | `all`, default `all`).
    ///
    /// # Errors
    /// Returns `400 validation_failed` on field `"status"`.
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("all") => Ok(Self::All),
            Some("active") => Ok(Self::Active),
            Some("archived") => Ok(Self::Archived),
            Some(_) => Err(AppError::validation(
                "status",
                "invalid_status",
                "Status must be active, archived, or all.",
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct CatalogFilter {
    pub status: CatalogStatusFilter,
    pub community_partner: Option<bool>,
    pub q: Option<String>,
    pub page: PageParams,
}

#[derive(Debug, Clone)]
pub struct HydratedSponsor {
    pub sponsor: sponsors::Model,
    pub active_logo: Option<sponsor_logos::Model>,
    pub attached_events_count: i64,
}

#[derive(Debug, Clone)]
pub struct CreateSponsorInput {
    pub name: String,
    pub description: Option<String>,
    pub website_url: Option<String>,
    pub promo_url: Option<String>,
    pub promo_label: Option<String>,
    pub is_community_partner: bool,
    pub community_partner_tier: Option<String>,
    pub community_display_order: Option<i32>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateSponsorInput {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub website_url: Option<Option<String>>,
    pub promo_url: Option<Option<String>>,
    pub promo_label: Option<Option<String>>,
    pub is_community_partner: Option<bool>,
    pub community_partner_tier: Option<Option<String>>,
    pub community_display_order: Option<i32>,
    pub status: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AttachEventSponsorInput {
    pub sponsor_id: Uuid,
    pub tier: String,
    pub display_order: Option<i32>,
    pub is_visible: Option<bool>,
    pub custom_note: Option<String>,
    pub override_promo_url: Option<String>,
    pub override_promo_label: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateEventSponsorInput {
    pub tier: Option<String>,
    pub display_order: Option<i32>,
    pub is_visible: Option<bool>,
    pub custom_note: Option<Option<String>>,
    pub override_promo_url: Option<Option<String>>,
    pub override_promo_label: Option<Option<String>>,
}

#[derive(Debug, Clone, Copy)]
pub struct ReorderSponsorItem {
    pub attachment_id: Uuid,
    pub display_order: i32,
}

async fn verify_admin_user_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    expected_tv: i32,
) -> Result<(), AppError> {
    if !policies::can_manage_sponsor_catalog(actor) {
        return Err(AppError::Forbidden);
    }
    let user = users::Model::find_by_ids_for_share(tx, &[actor.id])
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::Unauthorized)?;
    if user.token_version != expected_tv {
        return Err(AppError::Unauthorized);
    }
    match user.account_status()? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if user.role()? != Role::Admin {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

async fn verify_event_actor_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    expected_tv: i32,
    staff_role: Option<EventStaffRole>,
) -> Result<(), AppError> {
    let user = users::Model::find_by_ids_for_share(tx, &[actor.id])
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::Unauthorized)?;
    if user.token_version != expected_tv {
        return Err(AppError::Unauthorized);
    }
    match user.account_status()? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    let verified = user.email_verified_at.is_some();
    let live_actor = Actor {
        id: user.id,
        pid: user.pid,
        role: user.role()?,
        status: user.account_status()?,
    };
    if !policies::can_manage_event_sponsors(&live_actor, verified, staff_role) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

fn ensure_event_allows_sponsor_mutation(event: &events::Model) -> Result<(), AppError> {
    let status = event.status_enum()?;
    if status == EventStatus::Cancelled {
        return Err(AppError::InvalidStateTransition {
            from: status.as_str().to_string(),
            to: "event_sponsors_updated".to_string(),
        });
    }
    Ok(())
}

fn parse_optional_community_tier(
    is_partner: bool,
    raw_tier: Option<&str>,
) -> Result<Option<String>, AppError> {
    let parsed_tier = raw_tier
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(CommunityPartnerTier::from_str)
        .transpose()?;

    match (is_partner, parsed_tier) {
        (true, Some(t)) => Ok(Some(t.as_str().to_string())),
        (true, None) => Err(AppError::validation(
            "community_partner_tier",
            "required",
            "Select a community partner tier when enabling community partner display.",
        )),
        (false, Some(_)) => Err(AppError::validation(
            "community_partner_tier",
            "unexpected",
            "Community partner tier must be omitted when community partner display is disabled.",
        )),
        (false, None) => Ok(None),
    }
}

/// Public list of active community partners (`GET /api/v1/community-partners`).
///
/// # Errors
/// Returns a database error if querying fails.
pub async fn list_public_community_partners(
    ctx: &AppContext,
) -> Result<Vec<HydratedSponsor>, AppError> {
    let partners = sponsors::list_active_community_partners(&ctx.db).await?;
    let ids: Vec<i64> = partners.iter().map(|s| s.id).collect();
    let logos = sponsor_logos::find_active_map_for_sponsors(&ctx.db, &ids).await?;
    Ok(partners
        .into_iter()
        .map(|s| {
            let logo = logos.get(&s.id).cloned();
            HydratedSponsor {
                sponsor: s,
                active_logo: logo,
                attached_events_count: 0,
            }
        })
        .collect())
}

/// Public list of visible sponsors attached to an event (`GET /api/v1/events/{event_id}/sponsors`).
///
/// Draft events stay hidden (`404 NotFound`) unless the caller is an active admin.
///
/// # Errors
/// Returns `404` when event does not exist or draft is hidden, or DB errors.
pub async fn list_public_event_sponsors(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: &str,
) -> Result<Vec<ResolvedEventSponsorRow>, AppError> {
    let pid = Uuid::parse_str(event_pid.trim()).map_err(|_| AppError::NotFound)?;
    let Some(event) = events::Entity::find()
        .filter(events::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await?
    else {
        return Err(AppError::NotFound);
    };

    let is_active_admin = viewer.is_some_and(|a| a.is_admin() && a.status == AccountStatus::Active);
    let status = event.status_enum()?;
    if !policies::can_view_event(status, is_active_admin) {
        return Err(AppError::NotFound);
    }

    event_sponsors::load_for_event(&ctx.db, event.id, true).await
}

/// Admin & assigned `co_organizer` catalog listing (`GET /api/v1/admin/sponsors`).
///
/// `Admin` sees `active`/`archived`; `co_organizer` sees `active` only; `check_in_staff` gets `403`.
///
/// # Errors
/// Returns `400`, `403`, or database errors.
pub async fn list_catalog(
    ctx: &AppContext,
    actor: &Actor,
    filter: CatalogFilter,
) -> Result<PageResponse<HydratedSponsor>, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let is_admin = actor.role == Role::Admin;
    let effective_status = if is_admin {
        filter.status
    } else {
        event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
        let user_row = users::Entity::find_by_id(actor.id)
            .one(&ctx.db)
            .await?
            .ok_or(AppError::Unauthorized)?;
        if !policies::can_read_sponsor_catalog(actor, user_row.email_verified_at.is_some(), true) {
            return Err(AppError::Forbidden);
        }
        if filter.status == CatalogStatusFilter::Archived {
            return Err(AppError::Forbidden);
        }
        CatalogStatusFilter::Active
    };

    let mut select = sponsors::Entity::find();
    match effective_status {
        CatalogStatusFilter::All => {}
        CatalogStatusFilter::Active => {
            select = select.filter(sponsors::Column::Status.eq(SponsorStatus::Active.as_str()));
        }
        CatalogStatusFilter::Archived => {
            select = select.filter(sponsors::Column::Status.eq(SponsorStatus::Archived.as_str()));
        }
    }

    if let Some(is_cp) = filter.community_partner {
        select = select.filter(sponsors::Column::IsCommunityPartner.eq(is_cp));
    }

    if let Some(q) = filter.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let (folded_pattern, raw_pattern) = parse_vn_search_patterns(q)?;
        select = select.filter(
            Condition::any()
                .add(Expr::cust_with_values(
                    r#""sponsors"."name_folded" LIKE $1 ESCAPE chr(92)"#,
                    [folded_pattern],
                ))
                .add(Expr::cust_with_values(
                    r#"lower("sponsors"."name") LIKE $1 ESCAPE chr(92)"#,
                    [raw_pattern],
                )),
        );
    }

    let select = select
        .order_by_asc(sponsors::Column::Status)
        .order_by_asc(sponsors::Column::Name)
        .order_by_asc(sponsors::Column::Id);

    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    let page_res = fetch_page(&tx, select, &filter.page).await?;
    let sponsor_ids: Vec<i64> = page_res.page.iter().map(|s| s.id).collect();
    let logos = sponsor_logos::find_active_map_for_sponsors(&tx, &sponsor_ids).await?;
    let counts = event_sponsors::count_events_by_sponsor(&tx, &sponsor_ids).await?;
    tx.commit().await?;

    let page = page_res
        .page
        .into_iter()
        .map(|s| {
            let active_logo = logos.get(&s.id).cloned();
            let attached_events_count = counts.get(&s.id).copied().unwrap_or(0);
            HydratedSponsor {
                sponsor: s,
                active_logo,
                attached_events_count,
            }
        })
        .collect();

    Ok(PageResponse {
        page,
        meta: page_res.meta,
    })
}

/// Admin detail for a single catalog sponsor (`GET /api/v1/admin/sponsors/{sponsor_id}`).
///
/// # Errors
/// Returns `403`, `404`, or DB errors.
pub async fn get_admin_detail(
    ctx: &AppContext,
    actor: &Actor,
    sponsor_pid: Uuid,
) -> Result<HydratedSponsor, AppError> {
    if !policies::can_manage_sponsor_catalog(actor) {
        return Err(AppError::Forbidden);
    }
    let tx = ctx
        .db
        .begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?;
    let sponsor = sponsors::find_by_pid(&tx, sponsor_pid)
        .await?
        .ok_or(AppError::SponsorNotFound)?;
    let active_logo = sponsor_logos::find_active_for_sponsor(&tx, sponsor.id).await?;
    let counts = event_sponsors::count_events_by_sponsor(&tx, &[sponsor.id]).await?;
    let attached_events_count = counts.get(&sponsor.id).copied().unwrap_or(0);
    tx.commit().await?;

    Ok(HydratedSponsor {
        sponsor,
        active_logo,
        attached_events_count,
    })
}

/// Create a new catalog sponsor (`POST /api/v1/admin/sponsors`).
///
/// # Errors
/// Returns `400`, `401`, `403`, `409 sponsor_name_taken`, or DB errors.
pub async fn create_sponsor(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    input: CreateSponsorInput,
) -> Result<HydratedSponsor, AppError> {
    if !policies::can_manage_sponsor_catalog(actor) {
        return Err(AppError::Forbidden);
    }

    let name = normalize_sponsor_name(&input.name)?;
    let name_folded = fold_sponsor_name(&name);
    let description = normalize_description(input.description)?;
    let website_url = normalize_public_https_url("website_url", input.website_url)?;
    let promo_url = normalize_public_https_url("promo_url", input.promo_url)?;
    let promo_label = normalize_promo_label("promo_label", input.promo_label)?;
    validate_promo_pair(promo_url.as_deref(), promo_label.as_deref(), "promo_label")?;

    let community_partner_tier = parse_optional_community_tier(
        input.is_community_partner,
        input.community_partner_tier.as_deref(),
    )?;
    let community_display_order = validate_display_order(
        "community_display_order",
        input.community_display_order.unwrap_or(100),
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    verify_admin_user_in_tx(&tx, actor, expected_tv).await?;

    let now = Utc::now();
    let sponsor_pid = Uuid::new_v4();
    let model = sponsors::ActiveModel {
        pid: Set(sponsor_pid),
        name: Set(name),
        name_folded: Set(name_folded),
        description: Set(description),
        website_url: Set(website_url),
        promo_url: Set(promo_url),
        promo_label: Set(promo_label),
        is_community_partner: Set(input.is_community_partner),
        community_partner_tier: Set(community_partner_tier),
        community_display_order: Set(community_display_order),
        status: Set(SponsorStatus::Active.as_str().to_string()),
        logo_version: Set(0),
        created_by: Set(actor.id),
        updated_by: Set(None),
        archived_at: Set(None),
        created_at: Set(now.into()),
        updated_at: Set(now.into()),
        ..Default::default()
    }
    .insert(&tx)
    .await
    .map_err(|err| {
        if db_constraint(&err).as_deref() == Some("uq_sponsors_name_active") {
            return AppError::SponsorNameTaken;
        }
        AppError::from(err)
    })?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        model.pid,
        AuditPayload::SponsorCreated {
            sponsor_id: model.pid,
            name: model.name.clone(),
            is_community_partner: model.is_community_partner,
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:sponsors",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);
    Ok(HydratedSponsor {
        sponsor: model,
        active_logo: None,
        attached_events_count: 0,
    })
}

/// Update catalog sponsor metadata, archive, or restore (`PATCH /api/v1/admin/sponsors/{sponsor_id}`).
///
/// # Errors
/// Returns `400`, `401`, `403`, `404`, `409`, or DB errors.
pub async fn update_sponsor(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    sponsor_pid: Uuid,
    input: UpdateSponsorInput,
) -> Result<HydratedSponsor, AppError> {
    if !policies::can_manage_sponsor_catalog(actor) {
        return Err(AppError::Forbidden);
    }

    let parsed_target_status = input
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| match s {
            "active" => Ok(SponsorStatus::Active),
            "archived" => Ok(SponsorStatus::Archived),
            _ => Err(AppError::validation(
                "status",
                "invalid_status",
                "Status must be active or archived.",
            )),
        })
        .transpose()?;

    let next_name = input
        .name
        .as_deref()
        .map(normalize_sponsor_name)
        .transpose()?;
    let next_description = normalize_description_patch(input.description)?;
    let next_website_url = normalize_public_https_url_patch("website_url", input.website_url)?;
    let next_promo_url = normalize_public_https_url_patch("promo_url", input.promo_url)?;
    let next_promo_label = normalize_promo_label_patch("promo_label", input.promo_label)?;
    let next_cp_order = input
        .community_display_order
        .map(|o| validate_display_order("community_display_order", o))
        .transpose()?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let current = sponsors::lock_by_pid(&tx, sponsor_pid).await?;
    verify_admin_user_in_tx(&tx, actor, expected_tv).await?;

    let current_status = SponsorStatus::from_str(&current.status)?;
    let target_status = parsed_target_status.unwrap_or(current_status);

    let has_metadata_edits = next_name.is_some()
        || next_description.is_some()
        || next_website_url.is_some()
        || next_promo_url.is_some()
        || next_promo_label.is_some()
        || input.is_community_partner.is_some()
        || input.community_partner_tier.is_some()
        || next_cp_order.is_some();

    if current_status == SponsorStatus::Archived
        && target_status == SponsorStatus::Archived
        && has_metadata_edits
    {
        return Err(AppError::SponsorArchived);
    }

    let final_name = next_name.unwrap_or_else(|| current.name.clone());
    let final_folded = fold_sponsor_name(&final_name);
    let final_description = match next_description {
        Some(v) => v,
        None => current.description.clone(),
    };
    let final_website_url = match next_website_url {
        Some(v) => v,
        None => current.website_url.clone(),
    };
    let final_promo_url = match next_promo_url {
        Some(v) => v,
        None => current.promo_url.clone(),
    };
    let final_promo_label = match next_promo_label {
        Some(v) => v,
        None => current.promo_label.clone(),
    };
    validate_promo_pair(
        final_promo_url.as_deref(),
        final_promo_label.as_deref(),
        "promo_label",
    )?;

    let final_is_cp = input
        .is_community_partner
        .unwrap_or(current.is_community_partner);
    let final_cp_tier = match (final_is_cp, &input.community_partner_tier) {
        (false, Some(Some(_))) => {
            return Err(AppError::validation(
                "community_partner_tier",
                "unexpected",
                "Community partner tier must be cleared when disabling community partner display.",
            ));
        }
        (false, _) => None,
        (true, Some(None)) => {
            return Err(AppError::validation(
                "community_partner_tier",
                "required",
                "Community partner tier is required when community partner display is enabled.",
            ));
        }
        (true, Some(Some(t))) => parse_optional_community_tier(true, Some(t))?,
        (true, None) => {
            parse_optional_community_tier(true, current.community_partner_tier.as_deref())?
        }
    };
    let final_cp_order = next_cp_order.unwrap_or(current.community_display_order);

    let now = Utc::now();
    let final_archived_at = match (current_status, target_status) {
        (_, SponsorStatus::Active) => None,
        (SponsorStatus::Archived, SponsorStatus::Archived) => current.archived_at,
        (SponsorStatus::Active, SponsorStatus::Archived) => Some(now.into()),
    };

    let mut am = current.into_active_model();
    am.name = Set(final_name);
    am.name_folded = Set(final_folded);
    am.description = Set(final_description);
    am.website_url = Set(final_website_url);
    am.promo_url = Set(final_promo_url);
    am.promo_label = Set(final_promo_label);
    am.is_community_partner = Set(final_is_cp);
    am.community_partner_tier = Set(final_cp_tier);
    am.community_display_order = Set(final_cp_order);
    am.status = Set(target_status.as_str().to_string());
    am.archived_at = Set(final_archived_at);
    am.updated_by = Set(Some(actor.id));
    am.updated_at = Set(now.into());

    let updated = am.update(&tx).await.map_err(|err| {
        if db_constraint(&err).as_deref() == Some("uq_sponsors_name_active") {
            return AppError::SponsorNameTaken;
        }
        AppError::from(err)
    })?;

    let payload =
        if current_status == SponsorStatus::Active && target_status == SponsorStatus::Archived {
            AuditPayload::SponsorArchived {
                sponsor_id: updated.pid,
                name: updated.name.clone(),
            }
        } else {
            AuditPayload::SponsorUpdated {
                sponsor_id: updated.pid,
                name: updated.name.clone(),
                status: updated.status.clone(),
                is_community_partner: updated.is_community_partner,
            }
        };

    AdminAuditLog::record_in_tx(&tx, actor.id, updated.pid, payload).await?;

    let active_logo = sponsor_logos::find_active_for_sponsor(&tx, updated.id).await?;
    let counts = event_sponsors::count_events_by_sponsor(&tx, &[updated.id]).await?;
    let attached_events_count = counts.get(&updated.id).copied().unwrap_or(0);
    tx.commit().await?;

    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:sponsors",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);

    Ok(HydratedSponsor {
        sponsor: updated,
        active_logo,
        attached_events_count,
    })
}

/// Admin or assigned `co_organizer` list of all attachments (visible & hidden) for an event
/// (`GET /api/v1/admin/events/{event_id}/sponsors`).
///
/// # Errors
/// Returns `403` or `404` or DB errors.
pub async fn list_admin_event_sponsors(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<Vec<ResolvedEventSponsorRow>, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let pid = Uuid::parse_str(event_pid.trim()).map_err(|_| AppError::NotFound)?;
    let Some(event) = events::Entity::find()
        .filter(events::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await?
    else {
        return Err(AppError::NotFound);
    };
    let status = event.status_enum()?;
    let _ = event_staff::require_event_access(
        &ctx.db,
        event.id,
        status,
        actor,
        EventStaffRole::CoOrganizer,
    )
    .await?;

    event_sponsors::load_for_event(&ctx.db, event.id, false).await
}

/// Attach an active catalog sponsor to an event (`POST /api/v1/admin/events/{event_id}/sponsors`).
///
/// # Errors
/// Returns `400`, `403`, `404`, `409`, or DB errors.
pub async fn attach_event_sponsor(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    event_pid: &str,
    input: AttachEventSponsorInput,
) -> Result<ResolvedEventSponsorRow, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let ev_uuid = Uuid::parse_str(event_pid.trim()).map_err(|_| AppError::NotFound)?;

    let tier = EventSponsorTier::from_str(input.tier.trim())?;
    let display_order =
        validate_display_order("display_order", input.display_order.unwrap_or(100))?;
    let is_visible = input.is_visible.unwrap_or(true);
    let custom_note = normalize_custom_note(input.custom_note)?;
    let override_promo_url =
        normalize_public_https_url("override_promo_url", input.override_promo_url)?;
    let override_promo_label =
        normalize_promo_label("override_promo_label", input.override_promo_label)?;
    validate_promo_pair(
        override_promo_url.as_deref(),
        override_promo_label.as_deref(),
        "override_promo_label",
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, ev_uuid)
        .await?
        .ok_or(AppError::NotFound)?;
    let ev_status = event.status_enum()?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, ev_status, actor).await?;
    verify_event_actor_in_tx(&tx, actor, expected_tv, staff_role).await?;
    ensure_event_allows_sponsor_mutation(&event)?;

    let sponsor_lookup = sponsors::find_by_pid(&tx, input.sponsor_id)
        .await?
        .ok_or(AppError::SponsorNotFound)?;
    let sponsor = sponsors::lock_many_shared_by_ids(&tx, vec![sponsor_lookup.id])
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::SponsorNotFound)?;

    if sponsor.status != SponsorStatus::Active.as_str() {
        return Err(AppError::SponsorArchived);
    }

    let existing = event_sponsors::lock_for_event(&tx, event.id).await?;
    if existing.iter().any(|a| a.sponsor_id == sponsor.id) {
        return Err(AppError::SponsorAlreadyAttached);
    }
    if existing.len() >= MAX_EVENT_SPONSORS_PER_EVENT {
        return Err(AppError::validation(
            "sponsor_id",
            "limit_reached",
            "An event can have at most 50 attached sponsors.",
        ));
    }

    let now = Utc::now();
    let attachment_pid = Uuid::new_v4();
    let inserted = event_sponsors::ActiveModel {
        pid: Set(attachment_pid),
        event_id: Set(event.id),
        sponsor_id: Set(sponsor.id),
        tier: Set(tier.as_str().to_string()),
        display_order: Set(display_order),
        is_visible: Set(is_visible),
        custom_note: Set(custom_note),
        override_promo_url: Set(override_promo_url),
        override_promo_label: Set(override_promo_label),
        created_by: Set(actor.id),
        updated_by: Set(None),
        created_at: Set(now.into()),
        updated_at: Set(now.into()),
        ..Default::default()
    }
    .insert(&tx)
    .await
    .map_err(|err| {
        if db_constraint(&err).as_deref() == Some("uq_event_sponsors_event_sponsor") {
            return AppError::SponsorAlreadyAttached;
        }
        AppError::from(err)
    })?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventSponsorsUpdated {
            event_pid: event.pid,
            operation: "attached",
            sponsor_id: Some(sponsor.pid),
            attachment_id: Some(inserted.pid),
            tier: Some(inserted.tier.clone()),
            count: None,
        },
    )
    .await?;

    let active_logo = sponsor_logos::find_active_for_sponsor(&tx, sponsor.id).await?;
    tx.commit().await?;

    let audience = if ev_status == EventStatus::Draft {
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
        format!("event:{}:sponsors", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    let effective_promo_url = inserted
        .override_promo_url
        .clone()
        .or_else(|| sponsor.promo_url.clone());
    let effective_promo_label = inserted
        .override_promo_label
        .clone()
        .or_else(|| sponsor.promo_label.clone());

    Ok(ResolvedEventSponsorRow {
        attachment: inserted,
        sponsor,
        active_logo,
        effective_promo_url,
        effective_promo_label,
    })
}

/// Update an existing event sponsor attachment (`PATCH /api/v1/admin/events/{event_id}/sponsors/{attachment_id}`).
///
/// # Errors
/// Returns `400`, `403`, `404`, `409`, or DB errors.
pub async fn update_event_sponsor(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    event_pid: &str,
    attachment_pid: Uuid,
    input: UpdateEventSponsorInput,
) -> Result<ResolvedEventSponsorRow, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let ev_uuid = Uuid::parse_str(event_pid.trim()).map_err(|_| AppError::NotFound)?;

    let next_tier = input
        .tier
        .as_deref()
        .map(str::trim)
        .map(EventSponsorTier::from_str)
        .transpose()?;
    let next_order = input
        .display_order
        .map(|o| validate_display_order("display_order", o))
        .transpose()?;
    let next_note = normalize_custom_note_patch(input.custom_note)?;
    let next_promo_url =
        normalize_public_https_url_patch("override_promo_url", input.override_promo_url)?;
    let next_promo_label =
        normalize_promo_label_patch("override_promo_label", input.override_promo_label)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, ev_uuid)
        .await?
        .ok_or(AppError::NotFound)?;
    let ev_status = event.status_enum()?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, ev_status, actor).await?;
    verify_event_actor_in_tx(&tx, actor, expected_tv, staff_role).await?;
    ensure_event_allows_sponsor_mutation(&event)?;

    let current = event_sponsors::lock_by_pid_for_event(&tx, event.id, attachment_pid).await?;
    let sponsor = sponsors::lock_many_shared_by_ids(&tx, vec![current.sponsor_id])
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::SponsorNotFound)?;

    let final_tier = next_tier.map_or_else(|| current.tier.clone(), |t| t.as_str().to_string());
    let final_order = next_order.unwrap_or(current.display_order);
    let final_visible = input.is_visible.unwrap_or(current.is_visible);
    let final_note = match next_note {
        Some(v) => v,
        None => current.custom_note.clone(),
    };
    let final_promo_url = match next_promo_url {
        Some(v) => v,
        None => current.override_promo_url.clone(),
    };
    let final_promo_label = match next_promo_label {
        Some(v) => v,
        None => current.override_promo_label.clone(),
    };
    validate_promo_pair(
        final_promo_url.as_deref(),
        final_promo_label.as_deref(),
        "override_promo_label",
    )?;

    let now = Utc::now();
    let mut am = current.into_active_model();
    am.tier = Set(final_tier);
    am.display_order = Set(final_order);
    am.is_visible = Set(final_visible);
    am.custom_note = Set(final_note);
    am.override_promo_url = Set(final_promo_url);
    am.override_promo_label = Set(final_promo_label);
    am.updated_by = Set(Some(actor.id));
    am.updated_at = Set(now.into());
    let updated = am.update(&tx).await?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventSponsorsUpdated {
            event_pid: event.pid,
            operation: "updated",
            sponsor_id: Some(sponsor.pid),
            attachment_id: Some(updated.pid),
            tier: Some(updated.tier.clone()),
            count: None,
        },
    )
    .await?;

    let active_logo = sponsor_logos::find_active_for_sponsor(&tx, sponsor.id).await?;
    tx.commit().await?;

    let audience = if ev_status == EventStatus::Draft {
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
        format!("event:{}:sponsors", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    let effective_promo_url = updated
        .override_promo_url
        .clone()
        .or_else(|| sponsor.promo_url.clone());
    let effective_promo_label = updated
        .override_promo_label
        .clone()
        .or_else(|| sponsor.promo_label.clone());

    Ok(ResolvedEventSponsorRow {
        attachment: updated,
        sponsor,
        active_logo,
        effective_promo_url,
        effective_promo_label,
    })
}

/// Batch reorder event sponsor attachments (`PUT /api/v1/admin/events/{event_id}/sponsors/order`).
///
/// # Errors
/// Returns `400`, `403`, `404`, `409`, or DB errors.
pub async fn reorder_event_sponsors(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    event_pid: &str,
    items: Vec<ReorderSponsorItem>,
) -> Result<Vec<ResolvedEventSponsorRow>, AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let ev_uuid = Uuid::parse_str(event_pid.trim()).map_err(|_| AppError::NotFound)?;

    if items.len() > MAX_EVENT_SPONSORS_PER_EVENT {
        return Err(AppError::validation(
            "items",
            "too_many",
            "Cannot reorder more than 50 sponsor attachments at once.",
        ));
    }

    let mut seen_pids = HashSet::with_capacity(items.len());
    for item in &items {
        validate_display_order("display_order", item.display_order)?;
        if !seen_pids.insert(item.attachment_id) {
            return Err(AppError::validation(
                "items",
                "duplicate",
                "Duplicate attachment_id in reorder payload.",
            ));
        }
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, ev_uuid)
        .await?
        .ok_or(AppError::NotFound)?;
    let ev_status = event.status_enum()?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, ev_status, actor).await?;
    verify_event_actor_in_tx(&tx, actor, expected_tv, staff_role).await?;
    ensure_event_allows_sponsor_mutation(&event)?;

    let existing = event_sponsors::lock_for_event(&tx, event.id).await?;
    let now = Utc::now();

    for item in &items {
        let Some(row) = existing
            .iter()
            .find(|r| r.pid == item.attachment_id)
            .cloned()
        else {
            return Err(AppError::EventSponsorNotFound);
        };
        if row.display_order != item.display_order {
            let mut am = row.into_active_model();
            am.display_order = Set(item.display_order);
            am.updated_by = Set(Some(actor.id));
            am.updated_at = Set(now.into());
            am.update(&tx).await?;
        }
    }

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventSponsorsUpdated {
            event_pid: event.pid,
            operation: "reordered",
            sponsor_id: None,
            attachment_id: None,
            tier: None,
            count: Some(items.len()),
        },
    )
    .await?;

    let reloaded = event_sponsors::load_for_event(&tx, event.id, false).await?;
    tx.commit().await?;
    let audience = if ev_status == EventStatus::Draft {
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
        format!("event:{}:sponsors", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(reloaded)
}

/// Detach a sponsor from an event (`DELETE /api/v1/admin/events/{event_id}/sponsors/{attachment_id}`).
///
/// # Errors
/// Returns `403`, `404`, `409`, or DB errors.
pub async fn detach_event_sponsor(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    event_pid: &str,
    attachment_pid: Uuid,
) -> Result<(), AppError> {
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let ev_uuid = Uuid::parse_str(event_pid.trim()).map_err(|_| AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, ev_uuid)
        .await?
        .ok_or(AppError::NotFound)?;
    let ev_status = event.status_enum()?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, ev_status, actor).await?;
    verify_event_actor_in_tx(&tx, actor, expected_tv, staff_role).await?;
    ensure_event_allows_sponsor_mutation(&event)?;

    let target = event_sponsors::lock_by_pid_for_event(&tx, event.id, attachment_pid).await?;
    let sponsor_pid = sponsors::Entity::find_by_id(target.sponsor_id)
        .one(&tx)
        .await?
        .map(|s| s.pid);
    let target_id = target.id;

    event_sponsors::Entity::delete_by_id(target_id)
        .exec(&tx)
        .await?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventSponsorsUpdated {
            event_pid: event.pid,
            operation: "detached",
            sponsor_id: sponsor_pid,
            attachment_id: Some(attachment_pid),
            tier: None,
            count: None,
        },
    )
    .await?;

    tx.commit().await?;
    let audience = if ev_status == EventStatus::Draft {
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
        format!("event:{}:sponsors", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(())
}

/// Clone active catalog sponsor attachments from `source_event_id` into `target_event_id`.
/// Invoked inside `events::lifecycle::clone_event` when `include_sponsors = true`.
///
/// # Errors
/// Returns a database error if querying or inserting fails.
pub async fn clone_active_event_sponsors_in_tx(
    tx: &DatabaseTransaction,
    source_event_id: i64,
    target_event_id: i64,
    target_event_pid: Uuid,
    actor_id: i64,
) -> Result<usize, AppError> {
    let source_rows = event_sponsors::Entity::find()
        .filter(event_sponsors::Column::EventId.eq(source_event_id))
        .order_by_asc(event_sponsors::Column::Id)
        .all(tx)
        .await?;
    if source_rows.is_empty() {
        return Ok(0);
    }

    let sponsor_ids: Vec<i64> = source_rows.iter().map(|r| r.sponsor_id).collect();
    let locked_sponsors = sponsors::lock_many_shared_by_ids(tx, sponsor_ids).await?;
    let active_sponsor_ids: HashSet<i64> = locked_sponsors
        .into_iter()
        .filter(|s| s.status == SponsorStatus::Active.as_str())
        .map(|s| s.id)
        .collect();

    let now = Utc::now();
    let mut copied = 0_usize;
    for src in source_rows {
        if !active_sponsor_ids.contains(&src.sponsor_id) {
            continue;
        }
        event_sponsors::ActiveModel {
            pid: Set(Uuid::new_v4()),
            event_id: Set(target_event_id),
            sponsor_id: Set(src.sponsor_id),
            tier: Set(src.tier),
            display_order: Set(src.display_order),
            is_visible: Set(src.is_visible),
            custom_note: Set(src.custom_note),
            override_promo_url: Set(src.override_promo_url),
            override_promo_label: Set(src.override_promo_label),
            created_by: Set(actor_id),
            updated_by: Set(None),
            created_at: Set(now.into()),
            updated_at: Set(now.into()),
            ..Default::default()
        }
        .insert(tx)
        .await?;
        copied += 1;
    }

    if copied > 0 {
        AdminAuditLog::record_in_tx(
            tx,
            actor_id,
            target_event_pid,
            AuditPayload::EventSponsorsUpdated {
                event_pid: target_event_pid,
                operation: "cloned",
                sponsor_id: None,
                attachment_id: None,
                tier: None,
                count: Some(copied),
            },
        )
        .await?;
    }

    Ok(copied)
}
