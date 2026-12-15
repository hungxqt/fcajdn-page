//! Structured interactive SVG venue maps service (`Finding 43`).

use std::collections::HashSet;

use loco_rs::app::AppContext;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        event_venue_maps::{
            self as map_model, VenueMapZone, MAX_DIMENSION, MIN_DIMENSION, TITLE_MAX_LEN,
            TITLE_MIN_LEN, VALID_COLOR_TOKENS, VALID_ZONE_KINDS,
        },
        events::{self, EventStatus},
    },
    services::{
        begin_locking_tx,
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
    views::{common::rfc3339, venue_maps::EventVenueMapView},
};

#[derive(Debug, Clone)]
pub struct UpsertVenueMapInput {
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub zones: Vec<VenueMapZone>,
}

fn validate_map_input(
    input: UpsertVenueMapInput,
    max_zones: usize,
) -> Result<(String, i32, i32, Vec<VenueMapZone>), AppError> {
    let title = input.title.trim().to_string();
    let title_len = title.chars().count();
    if !(TITLE_MIN_LEN..=TITLE_MAX_LEN).contains(&title_len) {
        return Err(AppError::validation(
            "title",
            "length",
            "Venue map title must be between 2 and 160 characters.",
        ));
    }
    if !(MIN_DIMENSION..=MAX_DIMENSION).contains(&input.width)
        || !(MIN_DIMENSION..=MAX_DIMENSION).contains(&input.height)
    {
        return Err(AppError::validation(
            "dimensions",
            "out_of_range",
            "Venue map width and height must be between 200 and 2400.",
        ));
    }
    if input.zones.len() > max_zones {
        return Err(AppError::validation(
            "zones",
            "too_many_zones",
            "Too many venue map zones.",
        ));
    }

    let mut seen_ids = HashSet::with_capacity(input.zones.len());
    let mut cleaned = Vec::with_capacity(input.zones.len());
    for z in input.zones {
        let zid = z.id.trim().to_ascii_lowercase();
        if zid.is_empty()
            || zid.len() > 48
            || !zid
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
        {
            return Err(AppError::validation(
                "zones",
                "invalid_zone_id",
                "Each zone id must be 1 to 48 lowercase letters, numbers, hyphens, or underscores.",
            ));
        }
        if !seen_ids.insert(zid.clone()) {
            return Err(AppError::validation(
                "zones",
                "duplicate_zone_id",
                "Zone IDs must be unique.",
            ));
        }
        let label = z.label.trim().to_string();
        if label.is_empty() || label.chars().count() > 80 {
            return Err(AppError::validation(
                "zones",
                "invalid_zone_label",
                "Zone label must be between 1 and 80 characters.",
            ));
        }
        let kind = z.kind.trim().to_ascii_lowercase();
        if !VALID_ZONE_KINDS.contains(&kind.as_str()) {
            return Err(AppError::validation(
                "zones",
                "invalid_zone_kind",
                "Unsupported venue zone kind.",
            ));
        }
        let color_token = z.color_token.trim().to_ascii_lowercase();
        if !VALID_COLOR_TOKENS.contains(&color_token.as_str()) {
            return Err(AppError::validation(
                "zones",
                "invalid_color_token",
                "Unsupported venue zone color token.",
            ));
        }
        if z.x < 0
            || z.y < 0
            || z.width < 10
            || z.height < 10
            || z.x + z.width > input.width
            || z.y + z.height > input.height
        {
            return Err(AppError::validation(
                "zones",
                "zone_out_of_bounds",
                "Zone coordinates must fit within the venue map dimensions.",
            ));
        }
        if z.capacity.is_some_and(|c| c < 1) {
            return Err(AppError::validation(
                "zones",
                "invalid_capacity",
                "Zone capacity must be at least 1 when specified.",
            ));
        }
        let desc = z
            .description
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(400).collect());

        cleaned.push(VenueMapZone {
            id: zid,
            label,
            kind,
            x: z.x,
            y: z.y,
            width: z.width,
            height: z.height,
            capacity: z.capacity,
            description: desc,
            color_token,
        });
    }

    Ok((title, input.width, input.height, cleaned))
}

fn model_to_view(event_pid: Uuid, m: map_model::Model) -> Result<EventVenueMapView, AppError> {
    let zones: Vec<VenueMapZone> =
        serde_json::from_value(m.zones_json).map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(EventVenueMapView {
        id: m.pid,
        event_id: event_pid,
        title: m.title,
        width: m.width,
        height: m.height,
        zones,
        updated_at: rfc3339(m.updated_at),
    })
}

pub async fn get_for_event(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid_raw: &str,
) -> Result<EventVenueMapView, AppError> {
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if event.status_enum()? == EventStatus::Draft
        && viewer.is_none_or(|a| a.role != Role::Admin || a.status != AccountStatus::Active)
    {
        return Err(AppError::NotFound);
    }
    let map = map_model::Model::find_by_event_id(&ctx.db, event.id)
        .await?
        .ok_or(AppError::VenueMapNotFound)?;
    model_to_view(event.pid, map)
}

pub async fn upsert_admin(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    input: UpsertVenueMapInput,
) -> Result<EventVenueMapView, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let settings = AppSettings::get(ctx)?;
    let (title, width, height, zones) =
        validate_map_input(input, settings.live_interaction.venue_map_max_zones)?;
    let zone_count = zones.len();
    let zones_json = serde_json::to_value(&zones).map_err(|e| AppError::Internal(e.to_string()))?;
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let saved =
        map_model::Model::upsert_in_tx(&tx, event.id, &title, width, height, zones_json, actor.id)
            .await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::VenueMapUpdated { title, zone_count },
    )
    .await?;
    tx.commit().await?;

    let audience = if event.status_enum().ok() == Some(EventStatus::Draft) {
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
        format!("event:{}:detail", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    model_to_view(event.pid, saved)
}

pub async fn delete_admin(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
) -> Result<(), AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let deleted = map_model::Model::delete_by_event_id_in_tx(&tx, event.id).await?;
    if deleted == 0 {
        return Err(AppError::VenueMapNotFound);
    }
    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::VenueMapUpdated {
            title: "(removed)".to_string(),
            zone_count: 0,
        },
    )
    .await?;
    tx.commit().await?;

    let audience = if event.status_enum().ok() == Some(EventStatus::Draft) {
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
        format!("event:{}:detail", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    Ok(())
}
