//! OpenMetrics `/_metrics` & backup RPO freshness settings (`settings.metrics`, Finding 26).

use serde::Deserialize;

use super::Secret;

pub const MIN_PRODUCTION_METRICS_SCRAPE_TOKEN_LEN: usize = 32;
pub const MAX_METRICS_CACHE_TTL_SECONDS: u64 = 60;
pub const MIN_BACKUP_MAX_AGE_HOURS: i64 = 1;
pub const MAX_BACKUP_MAX_AGE_HOURS: i64 = 720;

const fn default_enabled() -> bool {
    true
}

const fn default_cache_ttl_seconds() -> u64 {
    5
}

const fn default_backup_max_age_hours() -> i64 {
    36
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct MetricsSettings {
    pub enabled: bool,
    pub scrape_token: Secret,
    pub cache_ttl_seconds: u64,
    pub backup_max_age_hours: i64,
    pub backup_freshness_required: bool,
}

impl Default for MetricsSettings {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            scrape_token: Secret::default(),
            cache_ttl_seconds: default_cache_ttl_seconds(),
            backup_max_age_hours: default_backup_max_age_hours(),
            backup_freshness_required: false,
        }
    }
}

impl MetricsSettings {
    /// Validate `settings.metrics` bounds.
    ///
    /// # Errors
    /// Returns a human-readable error naming `settings.metrics.<key>` when out of range.
    pub fn validate(&self) -> Result<(), String> {
        if self.cache_ttl_seconds > MAX_METRICS_CACHE_TTL_SECONDS {
            return Err(format!(
                "settings.metrics.cache_ttl_seconds must be between 0 and {MAX_METRICS_CACHE_TTL_SECONDS}"
            ));
        }
        if !(MIN_BACKUP_MAX_AGE_HOURS..=MAX_BACKUP_MAX_AGE_HOURS)
            .contains(&self.backup_max_age_hours)
        {
            return Err(format!(
                "settings.metrics.backup_max_age_hours must be between {MIN_BACKUP_MAX_AGE_HOURS} and {MAX_BACKUP_MAX_AGE_HOURS}"
            ));
        }
        Ok(())
    }

    #[must_use]
    pub const fn backup_max_age_seconds(&self) -> i64 {
        self.backup_max_age_hours * 3600
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metrics_settings_defaults_and_bounds() {
        let mut s = MetricsSettings::default();
        assert!(s.enabled);
        assert_eq!(s.cache_ttl_seconds, 5);
        assert_eq!(s.backup_max_age_hours, 36);
        assert!(!s.backup_freshness_required);
        assert!(s.validate().is_ok());

        s.cache_ttl_seconds = 61;
        assert!(s
            .validate()
            .unwrap_err()
            .contains("settings.metrics.cache_ttl_seconds"));
        s.cache_ttl_seconds = 5;

        s.backup_max_age_hours = 0;
        assert!(s
            .validate()
            .unwrap_err()
            .contains("settings.metrics.backup_max_age_hours"));

        s.backup_max_age_hours = 721;
        assert!(s
            .validate()
            .unwrap_err()
            .contains("settings.metrics.backup_max_age_hours"));
    }
}
