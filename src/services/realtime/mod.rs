//! System-wide real-time SSE infrastructure & centralized feature flags.

pub mod config;
pub mod hub;
pub mod publisher;
pub mod stream;
pub mod types;

pub use config::{RealtimeConfigSnapshot, RealtimeFeatureConfig, RealtimeFlagsPatch};
pub use hub::{ConnectionGuard, ConnectionLimitError, RealtimeHub, RealtimeTransport};
pub use publisher::{
    notify_audit_logged, notify_check_in_recorded, notify_registration_changed,
    notify_submission_changed, notify_user_notifications_created, publish, publish_control,
    publish_event_scoped, publish_event_throttled, publish_throttled,
};
pub use types::{
    ControlSignal, EventAudience, RealtimeModule, RealtimeWireEvent, StreamPrincipal,
    GLOBAL_REALTIME_FLAG_KEY,
};
