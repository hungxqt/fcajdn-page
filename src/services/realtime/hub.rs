//! In-process Tokio broadcast hub, replay buffer, throttle map, and RAII connection guard.
//!
//! Transport is abstracted behind [`RealtimeTransport`] so single-process `tokio::sync::broadcast`
//! can later be swapped for a multi-instance backend (e.g. Postgres `LISTEN/NOTIFY` or Redis
//! Pub/Sub) without changing business publishers or SSE handlers.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use chrono::{SecondsFormat, Utc};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::{
    services::realtime::types::{
        BroadcastItem, ControlSignal, EventAudience, RealtimeModule, RealtimeNotification,
        RealtimeWireEvent,
    },
    settings::RealtimeSettings,
};

/// Result of attempting to catch up missed notifications from `Last-Event-ID`.
#[derive(Debug, Clone)]
pub enum ReplayResult {
    Events(Vec<Arc<RealtimeNotification>>),
    ResyncRequired { latest_version: u64 },
}

/// Replaceable distribution transport for realtime invalidations and control signals.
pub trait RealtimeTransport: Send + Sync {
    fn next_version(&self) -> u64;
    fn publish_notification(&self, notif: Arc<RealtimeNotification>);
    fn publish_control(&self, signal: ControlSignal);
    fn subscribe(&self) -> broadcast::Receiver<BroadcastItem>;
    fn replay_since(&self, last_version: u64) -> ReplayResult;
}

/// Single-instance transport backed by `tokio::sync::broadcast` and a bounded ring buffer.
pub struct InMemoryBroadcastTransport {
    tx: broadcast::Sender<BroadcastItem>,
    next_seq: AtomicU64,
    replay_capacity: usize,
    ring: Mutex<VecDeque<Arc<RealtimeNotification>>>,
}

impl InMemoryBroadcastTransport {
    #[must_use]
    pub fn new(channel_capacity: usize, replay_capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(channel_capacity.max(64));
        Self {
            tx,
            next_seq: AtomicU64::new(0),
            replay_capacity,
            ring: Mutex::new(VecDeque::with_capacity(replay_capacity)),
        }
    }
}

impl RealtimeTransport for InMemoryBroadcastTransport {
    fn next_version(&self) -> u64 {
        self.next_seq.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn publish_notification(&self, notif: Arc<RealtimeNotification>) {
        if self.replay_capacity > 0 {
            if let Ok(mut guard) = self.ring.lock() {
                if guard.len() >= self.replay_capacity {
                    guard.pop_front();
                }
                guard.push_back(Arc::clone(&notif));
            }
        }
        // Ignore SendError (0 active subscribers is normal).
        let _ = self.tx.send(BroadcastItem::Notification(notif));
    }

    fn publish_control(&self, signal: ControlSignal) {
        let _ = self.tx.send(BroadcastItem::Control(signal));
    }

    fn subscribe(&self) -> broadcast::Receiver<BroadcastItem> {
        self.tx.subscribe()
    }

    fn replay_since(&self, last_version: u64) -> ReplayResult {
        let latest_version = self.next_seq.load(Ordering::Acquire);
        if latest_version == 0 {
            return ReplayResult::Events(Vec::new());
        }
        if last_version == latest_version {
            return ReplayResult::Events(Vec::new());
        }
        // Server restarted (sequence reset) or client supplied future version.
        if last_version > latest_version {
            return ReplayResult::ResyncRequired { latest_version };
        }
        let Ok(guard) = self.ring.lock() else {
            return ReplayResult::ResyncRequired { latest_version };
        };
        let Some(oldest) = guard.front() else {
            return ReplayResult::ResyncRequired { latest_version };
        };
        if last_version + 1 < oldest.wire.version {
            return ReplayResult::ResyncRequired { latest_version };
        }
        let missed = guard
            .iter()
            .filter(|n| n.wire.version > last_version)
            .cloned()
            .collect();
        ReplayResult::Events(missed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionLimitError {
    TotalLimitReached,
    UserLimitReached,
    IpLimitReached,
}

#[derive(Default)]
struct ConnectionMap {
    per_user: HashMap<i64, usize>,
    per_ip: HashMap<String, usize>,
}

struct ConnectionTracker {
    active_total: AtomicUsize,
    maps: Mutex<ConnectionMap>,
    max_total: usize,
    max_per_user: usize,
    max_per_ip: usize,
}

/// RAII guard decrementing connection counters deterministically on SSE disconnect/drop.
pub struct ConnectionGuard {
    tracker: Arc<ConnectionTracker>,
    user_id: Option<i64>,
    ip_key: String,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.tracker.active_total.fetch_sub(1, Ordering::AcqRel);
        if let Ok(mut guard) = self.tracker.maps.lock() {
            if let Some(uid) = self.user_id {
                if let Some(count) = guard.per_user.get_mut(&uid) {
                    if *count <= 1 {
                        guard.per_user.remove(&uid);
                    } else {
                        *count -= 1;
                    }
                }
            }
            if let Some(count) = guard.per_ip.get_mut(&self.ip_key) {
                if *count <= 1 {
                    guard.per_ip.remove(&self.ip_key);
                } else {
                    *count -= 1;
                }
            }
        }
    }
}

/// Process-wide realtime event hub stored inside `ctx.shared_store`.
pub struct RealtimeHub {
    transport: Arc<dyn RealtimeTransport>,
    tracker: Arc<ConnectionTracker>,
    throttle_last_sent: Mutex<HashMap<String, Instant>>,
}

impl RealtimeHub {
    #[must_use]
    pub fn new(settings: &RealtimeSettings) -> Self {
        let transport = Arc::new(InMemoryBroadcastTransport::new(
            settings.channel_capacity,
            settings.replay_buffer_size,
        ));
        Self::with_transport(transport, settings)
    }

    #[must_use]
    pub fn with_transport(
        transport: Arc<dyn RealtimeTransport>,
        settings: &RealtimeSettings,
    ) -> Self {
        Self {
            transport,
            tracker: Arc::new(ConnectionTracker {
                active_total: AtomicUsize::new(0),
                maps: Mutex::new(ConnectionMap::default()),
                max_total: settings.max_total_connections,
                max_per_user: settings.max_connections_per_user,
                max_per_ip: settings.max_connections_per_ip,
            }),
            throttle_last_sent: Mutex::new(HashMap::new()),
        }
    }

    pub fn publish_notification(
        &self,
        module: RealtimeModule,
        topic: String,
        audience: EventAudience,
        scoped_event_pid: Option<Uuid>,
    ) {
        let version = self.transport.next_version();
        let notif = Arc::new(RealtimeNotification {
            wire: RealtimeWireEvent {
                event_id: Uuid::new_v4(),
                topic,
                module: module.as_key().to_string(),
                version,
                timestamp: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            },
            module_enum: module,
            audience,
            scoped_event_pid,
        });
        self.transport.publish_notification(notif);
    }

    pub fn publish_throttled(
        &self,
        module: RealtimeModule,
        topic: String,
        audience: EventAudience,
        scoped_event_pid: Option<Uuid>,
        min_interval: Duration,
    ) -> bool {
        let now = Instant::now();
        if let Ok(mut guard) = self.throttle_last_sent.lock() {
            if let Some(prev) = guard.get(&topic) {
                if now.saturating_duration_since(*prev) < min_interval {
                    return false;
                }
            }
            if guard.len() > 2048 {
                let cutoff = now.checked_sub(Duration::from_secs(600)).unwrap_or(now);
                guard.retain(|_, ts| *ts >= cutoff);
            }
            guard.insert(topic.clone(), now);
        }
        self.publish_notification(module, topic, audience, scoped_event_pid);
        true
    }

    pub fn publish_control(&self, signal: ControlSignal) {
        self.transport.publish_control(signal);
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<BroadcastItem> {
        self.transport.subscribe()
    }

    #[must_use]
    pub fn replay_since(&self, last_version: u64) -> ReplayResult {
        self.transport.replay_since(last_version)
    }

    #[must_use]
    pub fn active_connections(&self) -> usize {
        self.tracker.active_total.load(Ordering::Acquire)
    }

    /// Acquire a bounded SSE connection slot; decremented automatically when the returned guard drops.
    pub fn try_acquire_connection(
        &self,
        user_id: Option<i64>,
        ip_key: String,
    ) -> Result<ConnectionGuard, ConnectionLimitError> {
        let mut guard = self
            .tracker
            .maps
            .lock()
            .map_err(|_| ConnectionLimitError::TotalLimitReached)?;

        let current_total = self.tracker.active_total.load(Ordering::Acquire);
        if current_total >= self.tracker.max_total {
            return Err(ConnectionLimitError::TotalLimitReached);
        }
        if let Some(uid) = user_id {
            let user_count = guard.per_user.get(&uid).copied().unwrap_or(0);
            if user_count >= self.tracker.max_per_user {
                return Err(ConnectionLimitError::UserLimitReached);
            }
        }
        let ip_count = guard.per_ip.get(&ip_key).copied().unwrap_or(0);
        if ip_count >= self.tracker.max_per_ip {
            return Err(ConnectionLimitError::IpLimitReached);
        }

        if let Some(uid) = user_id {
            *guard.per_user.entry(uid).or_insert(0) += 1;
        }
        *guard.per_ip.entry(ip_key.clone()).or_insert(0) += 1;
        self.tracker.active_total.fetch_add(1, Ordering::AcqRel);

        Ok(ConnectionGuard {
            tracker: Arc::clone(&self.tracker),
            user_id,
            ip_key,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_replays_and_triggers_resync_on_overflow() {
        let settings = RealtimeSettings {
            channel_capacity: 64,
            replay_buffer_size: 3,
            ..Default::default()
        };
        let hub = RealtimeHub::new(&settings);
        for i in 1..=5 {
            hub.publish_notification(
                RealtimeModule::PublicEvents,
                format!("public:events:{i}"),
                EventAudience::Public,
                None,
            );
        }

        match hub.replay_since(3) {
            ReplayResult::Events(ev) => {
                assert_eq!(ev.len(), 2);
                assert_eq!(ev[0].wire.version, 4);
                assert_eq!(ev[1].wire.version, 5);
            }
            ReplayResult::ResyncRequired { .. } => panic!("expected replay"),
        }

        match hub.replay_since(1) {
            ReplayResult::ResyncRequired { latest_version } => assert_eq!(latest_version, 5),
            ReplayResult::Events(_) => panic!("expected resync on overflow"),
        }
    }

    #[test]
    fn connection_guard_cleans_up_on_drop() {
        let settings = RealtimeSettings {
            max_total_connections: 3,
            max_connections_per_user: 2,
            max_connections_per_ip: 2,
            ..Default::default()
        };
        let hub = RealtimeHub::new(&settings);
        {
            let g1 = hub
                .try_acquire_connection(Some(1), "ip:a".into())
                .expect("first");
            let g2 = hub
                .try_acquire_connection(Some(1), "ip:a".into())
                .expect("second");
            assert_eq!(hub.active_connections(), 2);
            assert_eq!(
                hub.try_acquire_connection(Some(1), "ip:a".into()).err(),
                Some(ConnectionLimitError::UserLimitReached)
            );
            drop(g1);
            drop(g2);
        }
        assert_eq!(hub.active_connections(), 0);
        assert!(hub.try_acquire_connection(Some(1), "ip:a".into()).is_ok());
    }
}
