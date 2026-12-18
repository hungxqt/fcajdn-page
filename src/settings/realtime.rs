//! Real-time SSE & broadcast settings (`settings.realtime`).

use serde::Deserialize;

pub const DEFAULT_CHANNEL_CAPACITY: usize = 2048;
pub const DEFAULT_REPLAY_BUFFER_SIZE: usize = 512;
pub const DEFAULT_HEARTBEAT_SECONDS: u64 = 20;
pub const DEFAULT_MAX_STREAM_LIFETIME_SECONDS: u64 = 600;
pub const DEFAULT_MAX_TOTAL_CONNECTIONS: usize = 1000;
pub const DEFAULT_MAX_CONNECTIONS_PER_USER: usize = 6;
pub const DEFAULT_MAX_CONNECTIONS_PER_IP: usize = 12;

const fn default_channel_capacity() -> usize {
    DEFAULT_CHANNEL_CAPACITY
}
const fn default_replay_buffer_size() -> usize {
    DEFAULT_REPLAY_BUFFER_SIZE
}
const fn default_heartbeat_seconds() -> u64 {
    DEFAULT_HEARTBEAT_SECONDS
}
const fn default_max_stream_lifetime_seconds() -> u64 {
    DEFAULT_MAX_STREAM_LIFETIME_SECONDS
}
const fn default_max_total_connections() -> usize {
    DEFAULT_MAX_TOTAL_CONNECTIONS
}
const fn default_max_connections_per_user() -> usize {
    DEFAULT_MAX_CONNECTIONS_PER_USER
}
const fn default_max_connections_per_ip() -> usize {
    DEFAULT_MAX_CONNECTIONS_PER_IP
}

/// Configuration for the SSE broadcast hub, heartbeats, replay ring buffer, and connection limits.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RealtimeSettings {
    #[serde(default = "default_channel_capacity")]
    pub channel_capacity: usize,
    #[serde(default = "default_replay_buffer_size")]
    pub replay_buffer_size: usize,
    #[serde(default = "default_heartbeat_seconds")]
    pub heartbeat_seconds: u64,
    #[serde(default = "default_max_stream_lifetime_seconds")]
    pub max_stream_lifetime_seconds: u64,
    #[serde(default = "default_max_total_connections")]
    pub max_total_connections: usize,
    #[serde(default = "default_max_connections_per_user")]
    pub max_connections_per_user: usize,
    #[serde(default = "default_max_connections_per_ip")]
    pub max_connections_per_ip: usize,
}

impl Default for RealtimeSettings {
    fn default() -> Self {
        Self {
            channel_capacity: default_channel_capacity(),
            replay_buffer_size: default_replay_buffer_size(),
            heartbeat_seconds: default_heartbeat_seconds(),
            max_stream_lifetime_seconds: default_max_stream_lifetime_seconds(),
            max_total_connections: default_max_total_connections(),
            max_connections_per_user: default_max_connections_per_user(),
            max_connections_per_ip: default_max_connections_per_ip(),
        }
    }
}

impl RealtimeSettings {
    /// Validate `settings.realtime` bounds.
    ///
    /// # Errors
    /// Returns a diagnostic naming the invalid `settings.realtime.<key>` field.
    pub fn validate(&self) -> Result<(), String> {
        if !(64..=65_536).contains(&self.channel_capacity) {
            return Err("settings.realtime.channel_capacity must be between 64 and 65536".into());
        }
        if self.replay_buffer_size > 16_384 {
            return Err("settings.realtime.replay_buffer_size must be at most 16384".into());
        }
        if !(1..=30).contains(&self.heartbeat_seconds) {
            return Err("settings.realtime.heartbeat_seconds must be between 1 and 30".into());
        }
        if !(5..=3_600).contains(&self.max_stream_lifetime_seconds) {
            return Err(
                "settings.realtime.max_stream_lifetime_seconds must be between 5 and 3600".into(),
            );
        }
        if !(1..=100_000).contains(&self.max_total_connections) {
            return Err(
                "settings.realtime.max_total_connections must be between 1 and 100000".into(),
            );
        }
        if !(1..=100).contains(&self.max_connections_per_user) {
            return Err(
                "settings.realtime.max_connections_per_user must be between 1 and 100".into(),
            );
        }
        if !(1..=500).contains(&self.max_connections_per_ip) {
            return Err(
                "settings.realtime.max_connections_per_ip must be between 1 and 500".into(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realtime_settings_defaults_and_bounds() {
        let valid = RealtimeSettings::default();
        assert!(valid.validate().is_ok());

        assert!(RealtimeSettings {
            channel_capacity: 16,
            ..valid.clone()
        }
        .validate()
        .is_err());

        assert!(RealtimeSettings {
            heartbeat_seconds: 31,
            ..valid.clone()
        }
        .validate()
        .is_err());

        assert!(RealtimeSettings {
            max_connections_per_user: 0,
            ..valid
        }
        .validate()
        .is_err());
    }
}
