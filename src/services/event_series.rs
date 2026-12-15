//! Event series & chapter management (`Finding 34`).

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, QueryOrder,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        _entities::events,
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        event_series::{
            self as series_model, normalize_and_validate_slug, validate_series_fields,
            SeriesWithCountsRow,
        },
        events::{EventStatus, PUBLIC_STATUSES},
    },
    services::{
        begin_locking_tx,
        realtime::{self, EventAudience, RealtimeModule},
    },
};

#[derive(Debug, Clone)]
pub struct CreateSeriesInput {
    pub slug: String,
    pub title: String,
    pub description: Option<String>,
    pub region: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateSeriesInput {
    pub title: Option<String>,
    pub description: Option<Option<String>>,
    pub region: Option<Option<String>>,
    pub is_archived: Option<bool>,
}

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::EventSeriesNotFound)
}

/// Public list of event series with published/upcoming event counts.
pub async fn list_public(
    ctx: &AppContext,
    include_archived: bool,
) -> Result<Vec<SeriesWithCountsRow>, AppError> {
    Ok(series_model::Model::list_with_counts(&ctx.db, include_archived).await?)
}

/// Public detail view of one series (by UUID or slug) along with its public events.
pub async fn get_public_by_id_or_slug(
    ctx: &AppContext,
    id_or_slug: &str,
) -> Result<(SeriesWithCountsRow, Vec<events::Model>), AppError> {
    let series = series_model::Model::find_by_pid_or_slug(&ctx.db, id_or_slug)
        .await?
        .ok_or(AppError::EventSeriesNotFound)?;

    let series_events = events::Entity::find()
        .filter(events::Column::SeriesId.eq(series.id))
        .filter(events::Column::Status.is_in(PUBLIC_STATUSES))
        .order_by_desc(events::Column::StartsAt)
        .order_by_desc(events::Column::Id)
        .all(&ctx.db)
        .await?;

    let now = Utc::now();
    let mut public_count: i64 = 0;
    let mut upcoming_count: i64 = 0;
    for ev in &series_events {
        if matches!(
            ev.status_enum().ok(),
            Some(EventStatus::Published | EventStatus::Completed)
        ) {
            public_count += 1;
        }
        if ev.status_enum().ok() == Some(EventStatus::Published) && ev.ends_at.to_utc() > now {
            upcoming_count += 1;
        }
    }

    let summary = SeriesWithCountsRow {
        id: series.id,
        pid: series.pid,
        slug: series.slug,
        title: series.title,
        description: series.description,
        region: series.region,
        is_archived: series.is_archived,
        created_at: series.created_at,
        updated_at: series.updated_at,
        public_event_count: public_count,
        upcoming_event_count: upcoming_count,
    };
    Ok((summary, series_events))
}

/// Admin list of all event series including archived ones.
pub async fn list_admin(
    ctx: &AppContext,
    actor: &Actor,
) -> Result<Vec<SeriesWithCountsRow>, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    Ok(series_model::Model::list_with_counts(&ctx.db, true).await?)
}

/// Create a new event series (`Admin` only, audited).
pub async fn create_admin(
    ctx: &AppContext,
    actor: &Actor,
    input: CreateSeriesInput,
) -> Result<SeriesWithCountsRow, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let slug = normalize_and_validate_slug(&input.slug)?;
    let (title, description, region) = validate_series_fields(
        &input.title,
        input.description.as_deref(),
        input.region.as_deref(),
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let existing = series_model::Entity::find()
        .filter(series_model::Column::Slug.eq(&slug))
        .one(&tx)
        .await?;
    if existing.is_some() {
        return Err(AppError::SeriesSlugAlreadyExists);
    }

    let now = Utc::now().fixed_offset();
    let pid = Uuid::new_v4();
    let model = series_model::ActiveModel {
        pid: Set(pid),
        slug: Set(slug.clone()),
        title: Set(title.clone()),
        description: Set(description),
        region: Set(region),
        is_archived: Set(false),
        created_by: Set(actor.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    let created = sea_orm::ActiveModelTrait::insert(model, &tx).await?;
    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        created.pid,
        AuditPayload::EventSeriesCreated {
            slug: created.slug.clone(),
            title: created.title.clone(),
        },
    )
    .await?;
    tx.commit().await?;

    realtime::publish(
        ctx,
        RealtimeModule::PublicEvents,
        "public:series",
        EventAudience::Public,
    );
    realtime::publish(
        ctx,
        RealtimeModule::PublicEvents,
        "public:events",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);

    Ok(SeriesWithCountsRow {
        id: created.id,
        pid: created.pid,
        slug: created.slug,
        title: created.title,
        description: created.description,
        region: created.region,
        is_archived: created.is_archived,
        created_at: created.created_at,
        updated_at: created.updated_at,
        public_event_count: 0,
        upcoming_event_count: 0,
    })
}

/// Update an existing event series (`Admin` only, audited).
pub async fn update_admin(
    ctx: &AppContext,
    actor: &Actor,
    id_raw: &str,
    input: UpdateSeriesInput,
) -> Result<SeriesWithCountsRow, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let pid = parse_pid(id_raw)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let series = series_model::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::EventSeriesNotFound)?;

    let next_title = input.title.unwrap_or_else(|| series.title.clone());
    let next_desc = input
        .description
        .unwrap_or_else(|| series.description.clone());
    let next_region = input.region.unwrap_or_else(|| series.region.clone());
    let next_archived = input.is_archived.unwrap_or(series.is_archived);

    let (title, description, region) =
        validate_series_fields(&next_title, next_desc.as_deref(), next_region.as_deref())?;

    let now = Utc::now().fixed_offset();
    let mut am = series.into_active_model();
    am.title = Set(title);
    am.description = Set(description);
    am.region = Set(region);
    am.is_archived = Set(next_archived);
    am.updated_at = Set(now);
    let updated = sea_orm::ActiveModelTrait::update(am, &tx).await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::EventSeriesUpdated {
            slug: updated.slug.clone(),
            title: updated.title.clone(),
            is_archived: updated.is_archived,
        },
    )
    .await?;
    tx.commit().await?;

    realtime::publish(
        ctx,
        RealtimeModule::PublicEvents,
        "public:series",
        EventAudience::Public,
    );
    realtime::publish(
        ctx,
        RealtimeModule::PublicEvents,
        "public:events",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);

    let counts = series_model::Model::list_with_counts(&ctx.db, true).await?;
    counts
        .into_iter()
        .find(|row| row.pid == updated.pid)
        .ok_or(AppError::EventSeriesNotFound)
}
