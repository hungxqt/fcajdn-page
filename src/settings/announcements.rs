use loco_rs::{app::AppContext, Result};
use serde::{Deserialize, Serialize};

use super::AppSettings;

/// Runtime configuration for organizer event announcements (Wave 3 Finding 15).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct AnnouncementSettings {
    /// Master switch allowing Admins to publish event announcements (`API-107`).
    pub enabled: bool,
    /// Rolling 24-hour cap on announcements per event (`API-107`).
    pub max_per_event_24h: u32,
    /// Minimum cooldown interval between consecutive announcements on the same event (seconds).
    pub min_interval_seconds: u64,
}

impl Default for AnnouncementSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_per_event_24h: 3,
            min_interval_seconds: 300,
        }
    }
}

impl AnnouncementSettings {
    /// Fetch announcement settings from `AppContext` or fall back to defaults in isolated tests.
    #[must_use]
    pub fn from_ctx(ctx: &AppContext) -> Self {
        AppSettings::get(ctx)
            .map(|s| s.announcements.clone())
            .unwrap_or_default()
    }

    /// Validate configured announcement rate-limit bounds at boot.
    pub fn validate(&self) -> Result<()> {
        if self.max_per_event_24h == 0 || self.max_per_event_24h > 100 {
            return Err(loco_rs::Error::string(
                "settings.announcements.max_per_event_24h must be within 1..=100",
            ));
        }
        if self.min_interval_seconds > 86_400 {
            return Err(loco_rs::Error::string(
                "settings.announcements.min_interval_seconds must be within 0..=86400",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        let s = AnnouncementSettings::default();
        assert!(s.enabled);
        assert_eq!(s.max_per_event_24h, 3);
        assert_eq!(s.min_interval_seconds, 300);
        assert!(s.validate().is_ok());
    }

    #[test]
    fn rejects_out_of_range_values() {
        let zero_max = AnnouncementSettings {
            max_per_event_24h: 0,
            ..Default::default()
        };
        assert!(zero_max.validate().is_err());

        let huge_max = AnnouncementSettings {
            max_per_event_24h: 101,
            ..Default::default()
        };
        assert!(huge_max.validate().is_err());

        let huge_interval = AnnouncementSettings {
            min_interval_seconds: 86_401,
            ..Default::default()
        };
        assert!(huge_interval.validate().is_err());
    }
}
