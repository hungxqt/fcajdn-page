//! Infallible post-commit realtime notification publishers for business operations.

use std::{sync::Arc, time::Duration};

use loco_rs::app::AppContext;
use uuid::Uuid;

use crate::{
    authz::EventStaffRole,
    services::realtime::{
        config::RealtimeFeatureConfig,
        hub::RealtimeHub,
        types::{ControlSignal, EventAudience, RealtimeModule},
    },
};

fn can_emit(ctx: &AppContext, module: RealtimeModule) -> bool {
    ctx.shared_store
        .get::<Arc<RealtimeFeatureConfig>>()
        .is_none_or(|cfg| cfg.is_module_effective(module))
}

/// Publish an invalidation notification if `module` is effectively enabled.
/// Never fails or propagates errors (must be called strictly after `tx.commit()`).
pub fn publish(
    ctx: &AppContext,
    module: RealtimeModule,
    topic: impl Into<String>,
    audience: EventAudience,
) {
    if !can_emit(ctx, module) {
        return;
    }
    if let Some(hub) = ctx.shared_store.get::<Arc<RealtimeHub>>() {
        hub.publish_notification(module, topic.into(), audience, None);
    }
}

/// Publish an event-scoped notification carrying `scoped_event_pid` (supports kiosk isolation).
pub fn publish_event_scoped(
    ctx: &AppContext,
    module: RealtimeModule,
    event_pid: Uuid,
    topic: impl Into<String>,
    audience: EventAudience,
) {
    if !can_emit(ctx, module) {
        return;
    }
    if let Some(hub) = ctx.shared_store.get::<Arc<RealtimeHub>>() {
        hub.publish_notification(module, topic.into(), audience, Some(event_pid));
    }
}

/// Publish at most once per `min_interval` for a given `topic` (prevents reaction/presence storms).
pub fn publish_throttled(
    ctx: &AppContext,
    module: RealtimeModule,
    topic: impl Into<String>,
    audience: EventAudience,
    min_interval: Duration,
) {
    if !can_emit(ctx, module) {
        return;
    }
    if let Some(hub) = ctx.shared_store.get::<Arc<RealtimeHub>>() {
        let _ = hub.publish_throttled(module, topic.into(), audience, None, min_interval);
    }
}

/// Publish an event-scoped throttled notification.
pub fn publish_event_throttled(
    ctx: &AppContext,
    module: RealtimeModule,
    event_pid: Uuid,
    topic: impl Into<String>,
    audience: EventAudience,
    min_interval: Duration,
) {
    if !can_emit(ctx, module) {
        return;
    }
    if let Some(hub) = ctx.shared_store.get::<Arc<RealtimeHub>>() {
        let _ = hub.publish_throttled(
            module,
            topic.into(),
            audience,
            Some(event_pid),
            min_interval,
        );
    }
}

/// Publish an unconditional lifecycle/security control signal (logout, suspend, role change, etc.).
pub fn publish_control(ctx: &AppContext, signal: ControlSignal) {
    if let Some(hub) = ctx.shared_store.get::<Arc<RealtimeHub>>() {
        hub.publish_control(signal);
    }
}

/// Notify admin audit log subscribers after a transaction commits an audit log row.
pub fn notify_audit_logged(ctx: &AppContext) {
    publish(
        ctx,
        RealtimeModule::AuditLogs,
        "admin:audit_logs",
        EventAudience::AdminOnly,
    );
}

/// Notify subscribers after an event registration changes state (apply, approve, reject, revoke, cancel, reconfirm, release).
pub fn notify_registration_changed(
    ctx: &AppContext,
    event_pid: Uuid,
    affected_user_ids: &[i64],
    capacity_or_public_changed: bool,
    refresh_principal: bool,
) {
    if !affected_user_ids.is_empty() {
        let users_vec = affected_user_ids.to_vec();
        publish(
            ctx,
            RealtimeModule::AttendeeRegistration,
            "me:registrations",
            EventAudience::Users(users_vec.clone()),
        );
        publish(
            ctx,
            RealtimeModule::AttendeeRegistration,
            "me:tickets",
            EventAudience::Users(users_vec),
        );
    }

    publish_event_scoped(
        ctx,
        RealtimeModule::ReviewQueue,
        event_pid,
        format!("event:{event_pid}:registrations"),
        EventAudience::EventStaff {
            event_pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    publish(
        ctx,
        RealtimeModule::ReviewQueue,
        "admin:registrations",
        EventAudience::AdminOnly,
    );

    if capacity_or_public_changed {
        publish_event_scoped(
            ctx,
            RealtimeModule::EventDetails,
            event_pid,
            format!("event:{event_pid}:detail"),
            EventAudience::Public,
        );
        publish(
            ctx,
            RealtimeModule::PublicEvents,
            "public:events",
            EventAudience::Public,
        );
    }

    publish_throttled(
        ctx,
        RealtimeModule::Analytics,
        "admin:analytics",
        EventAudience::AdminOnly,
        Duration::from_secs(3),
    );
    publish_throttled(
        ctx,
        RealtimeModule::Community,
        "community:impact",
        EventAudience::Public,
        Duration::from_secs(5),
    );

    if refresh_principal {
        for &uid in affected_user_ids {
            publish_control(ctx, ControlSignal::RefreshPrincipal(uid));
        }
    }
}

/// Notify subscribers after a speaker proposal, co-speaker, file, or schedule/slide-sharing change.
pub fn notify_submission_changed(
    ctx: &AppContext,
    event_pid: Uuid,
    speaker_user_ids: &[i64],
    affects_public_program: bool,
    affects_public_resources: bool,
) {
    if !speaker_user_ids.is_empty() {
        let users_vec = speaker_user_ids.to_vec();
        publish(
            ctx,
            RealtimeModule::SpeakerProposals,
            "me:submissions",
            EventAudience::Users(users_vec.clone()),
        );
        publish(
            ctx,
            RealtimeModule::AttendeeRegistration,
            "me:tickets",
            EventAudience::Users(users_vec),
        );
    }

    publish_event_scoped(
        ctx,
        RealtimeModule::ReviewQueue,
        event_pid,
        format!("event:{event_pid}:submissions"),
        EventAudience::EventStaff {
            event_pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    publish(
        ctx,
        RealtimeModule::ReviewQueue,
        "admin:submissions",
        EventAudience::AdminOnly,
    );

    if affects_public_program {
        publish_event_scoped(
            ctx,
            RealtimeModule::EventDetails,
            event_pid,
            format!("event:{event_pid}:schedule"),
            EventAudience::Public,
        );
        publish_event_scoped(
            ctx,
            RealtimeModule::EventDetails,
            event_pid,
            format!("event:{event_pid}:detail"),
            EventAudience::Public,
        );
        publish(
            ctx,
            RealtimeModule::PublicEvents,
            "public:events",
            EventAudience::Public,
        );
    }

    if affects_public_resources {
        publish(
            ctx,
            RealtimeModule::EventResources,
            "public:resources",
            EventAudience::Public,
        );
    }
}

/// Notify subscribers after door check-in(s) commit.
pub fn notify_check_in_recorded(ctx: &AppContext, event_pid: Uuid, checked_in_user_ids: &[i64]) {
    publish_event_scoped(
        ctx,
        RealtimeModule::CheckIn,
        event_pid,
        format!("event:{event_pid}:checkins"),
        EventAudience::EventStaff {
            event_pid,
            min_role: EventStaffRole::CheckInStaff,
        },
    );
    if !checked_in_user_ids.is_empty() {
        publish(
            ctx,
            RealtimeModule::AttendeeRegistration,
            "me:tickets",
            EventAudience::Users(checked_in_user_ids.to_vec()),
        );
    }
    publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event_pid,
        format!("event:{event_pid}:lucky_draw"),
        EventAudience::EventStaff {
            event_pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    publish_throttled(
        ctx,
        RealtimeModule::Analytics,
        "admin:analytics",
        EventAudience::AdminOnly,
        Duration::from_secs(3),
    );
    publish_throttled(
        ctx,
        RealtimeModule::Community,
        "community:impact",
        EventAudience::Public,
        Duration::from_secs(5),
    );
    notify_audit_logged(ctx);
}

/// Notify target users that new in-app `user_notifications` rows are available.
pub fn notify_user_notifications_created(ctx: &AppContext, user_ids: &[i64]) {
    if user_ids.is_empty() {
        return;
    }
    publish(
        ctx,
        RealtimeModule::Announcements,
        "me:notifications",
        EventAudience::Users(user_ids.to_vec()),
    );
}
