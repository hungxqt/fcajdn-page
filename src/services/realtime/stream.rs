//! SSE stream construction and once-per-connection principal loading (no DB connection held).

use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    sync::Arc,
    time::Duration,
};

use async_stream::stream;
use axum::response::sse::{Event, KeepAlive, Sse};
use chrono::Utc;
use futures_core::Stream;
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, FromQueryResult, QueryFilter, QuerySelect};
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use uuid::Uuid;

use crate::{
    authz::EventStaffRole,
    errors::AppError,
    extractors::current_user::CurrentUser,
    models::{
        _entities::{event_participations, event_staff_assignments, events},
        email_ownership_policies,
        event_staff_assignments::StaffAssignmentStatus,
    },
    services::realtime::{
        config::RealtimeFeatureConfig,
        hub::{ConnectionGuard, RealtimeHub, ReplayResult},
        types::{BroadcastItem, RealtimeModule, StreamPrincipal},
    },
};

#[derive(Debug, FromQueryResult)]
struct StaffEventRoleRow {
    event_pid: Uuid,
    staff_role: String,
}

#[derive(Debug, FromQueryResult)]
struct ConfirmedEventRow {
    pid: Uuid,
}

/// Load a lightweight authorization snapshot for the connecting user and immediately drop the DB borrow.
pub async fn load_stream_principal(
    ctx: &AppContext,
    viewer: Option<&CurrentUser>,
) -> Result<StreamPrincipal, AppError> {
    let Some(current) = viewer else {
        return Ok(StreamPrincipal::guest());
    };

    let email_verified = current.user.email_verified_at.is_some();
    let is_admin = if current.actor.is_admin() {
        let policy = email_ownership_policies::Model::load_effective(&ctx.db).await?;
        !(policy.require_mfa_for_admins && current.user.mfa_enabled_at.is_none())
    } else {
        false
    };

    let kiosk_locked_event_pid = match current.session.kiosk_locked_event_id {
        Some(event_id) => {
            events::Entity::find_by_id(event_id)
                .select_only()
                .column(events::Column::Pid)
                .into_tuple::<Uuid>()
                .one(&ctx.db)
                .await?
        }
        None => None,
    };

    let mut staff_roles = HashMap::new();
    if email_verified && !is_admin {
        let rows: Vec<StaffEventRoleRow> = event_staff_assignments::Entity::find()
            .filter(event_staff_assignments::Column::UserId.eq(current.actor.id))
            .filter(
                event_staff_assignments::Column::Status.eq(StaffAssignmentStatus::Active.as_str()),
            )
            .filter(event_staff_assignments::Column::RevokedAt.is_null())
            .filter(event_staff_assignments::Column::EventId.is_not_null())
            .select_only()
            .column(event_staff_assignments::Column::EventPid)
            .column(event_staff_assignments::Column::StaffRole)
            .into_model::<StaffEventRoleRow>()
            .all(&ctx.db)
            .await?;

        for row in rows {
            if let Ok(role) = row.staff_role.parse::<EventStaffRole>() {
                staff_roles.insert(row.event_pid, role);
            }
        }
    }

    let mut participant_events = HashSet::new();
    if !is_admin && kiosk_locked_event_pid.is_none() {
        let confirmed_event_ids: Vec<i64> = event_participations::Entity::find()
            .filter(event_participations::Column::UserId.eq(current.actor.id))
            .filter(
                sea_orm::Condition::any()
                    .add(
                        sea_orm::Condition::all()
                            .add(event_participations::Column::ParticipationType.eq("attendee"))
                            .add(event_participations::Column::Status.eq("registered")),
                    )
                    .add(
                        sea_orm::Condition::all()
                            .add(
                                event_participations::Column::ParticipationType
                                    .is_in(["speaker", "co_speaker"]),
                            )
                            .add(event_participations::Column::Status.eq("approved")),
                    ),
            )
            .select_only()
            .column(event_participations::Column::EventId)
            .into_tuple::<i64>()
            .all(&ctx.db)
            .await?;

        if !confirmed_event_ids.is_empty() {
            let rows: Vec<ConfirmedEventRow> = events::Entity::find()
                .filter(events::Column::Id.is_in(confirmed_event_ids))
                .select_only()
                .column(events::Column::Pid)
                .into_model::<ConfirmedEventRow>()
                .all(&ctx.db)
                .await?;
            for r in rows {
                participant_events.insert(r.pid);
            }
        }
    }

    Ok(StreamPrincipal {
        user_id: Some(current.actor.id),
        user_pid: Some(current.actor.pid),
        session_id: Some(current.session.id),
        is_admin,
        email_verified,
        staff_roles,
        participant_events,
        kiosk_locked_event_pid,
        session_expires_at: Some(current.session.expires_at),
    })
}

fn config_changed_json(snap: &crate::services::realtime::config::RealtimeConfigSnapshot) -> String {
    let mut modules = serde_json::Map::new();
    for m in RealtimeModule::ALL {
        modules.insert(
            m.as_key().to_string(),
            serde_json::Value::Bool(snap.is_module_effective(m)),
        );
    }
    json!({
        "enabled": snap.global_enabled,
        "modules": modules,
        "version": snap.version,
    })
    .to_string()
}

/// Construct the Axum SSE stream without spawning detached tasks (`ConnectionGuard` drops with stream).
pub fn build_sse_stream(
    hub: Arc<RealtimeHub>,
    config: Arc<RealtimeFeatureConfig>,
    principal: StreamPrincipal,
    guard: ConnectionGuard,
    last_event_id: Option<u64>,
    heartbeat: Duration,
    max_lifetime: Duration,
) -> Sse<impl Stream<Item = Result<Event, Infallible>> + Send + 'static> {
    let mut rx = hub.subscribe();
    let mut config_rx = config.subscribe();

    // Compute finite stream deadline (min of max_lifetime and session expiration).
    let mut effective_lifetime = max_lifetime;
    if let Some(exp) = principal.session_expires_at {
        let secs = (exp.to_utc() - Utc::now()).num_seconds().max(1);
        let until_exp = Duration::from_secs(u64::try_from(secs).unwrap_or(1));
        if until_exp < effective_lifetime {
            effective_lifetime = until_exp;
        }
    }

    let event_stream = stream! {
        let _conn_guard = guard;

        // Immediately check replay if client reconnected with `Last-Event-ID`.
        if let Some(last_id) = last_event_id {
            let current_cfg = config_rx.borrow().clone();
            match hub.replay_since(last_id) {
                ReplayResult::Events(events_to_replay) => {
                    for notif in events_to_replay {
                        if current_cfg.is_module_effective(notif.module_enum)
                            && principal.can_receive(&notif)
                        {
                            if let Ok(payload) = serde_json::to_string(&notif.wire) {
                                yield Ok(
                                    Event::default()
                                        .id(notif.wire.version.to_string())
                                        .event("invalidate")
                                        .data(payload),
                                );
                            }
                        }
                    }
                }
                ReplayResult::ResyncRequired { latest_version } => {
                    yield Ok(
                        Event::default()
                            .id(latest_version.to_string())
                            .event("resync")
                            .data(json!({ "reason": "replay_gap", "latest_version": latest_version }).to_string()),
                    );
                }
            }
        }

        let deadline = tokio::time::Instant::now() + effective_lifetime;
        let sleep = tokio::time::sleep_until(deadline);
        tokio::pin!(sleep);

        loop {
            tokio::select! {
                _ = &mut sleep => {
                    break;
                }
                changed = config_rx.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    let snap = config_rx.borrow_and_update().clone();
                    yield Ok(
                        Event::default()
                            .event("config_changed")
                            .data(config_changed_json(&snap)),
                    );
                    if !snap.global_enabled {
                        break;
                    }
                }
                recv = rx.recv() => {
                    match recv {
                        Ok(BroadcastItem::Control(sig)) => {
                            if principal.matches_control(sig) {
                                break;
                            }
                        }
                        Ok(BroadcastItem::Notification(notif)) => {
                            let cfg = config_rx.borrow().clone();
                            if cfg.is_module_effective(notif.module_enum)
                                && principal.can_receive(&notif)
                            {
                                if let Ok(payload) = serde_json::to_string(&notif.wire) {
                                    yield Ok(
                                        Event::default()
                                            .id(notif.wire.version.to_string())
                                            .event("invalidate")
                                            .data(payload),
                                    );
                                }
                            }
                        }
                        Err(RecvError::Lagged(skipped)) => {
                            yield Ok(
                                Event::default()
                                    .event("resync")
                                    .data(json!({ "reason": "lagged", "skipped": skipped }).to_string()),
                            );
                        }
                        Err(RecvError::Closed) => {
                            break;
                        }
                    }
                }
            }
        }
    };

    Sse::new(event_stream).keep_alive(KeepAlive::new().interval(heartbeat).text("heartbeat"))
}
