//! Public Community Impact & Analytics reporting settings (`settings.community_impact`, `P4-F05`).

use chrono_tz::Tz;
use serde::Deserialize;

pub const MIN_COMMUNITY_IMPACT_CACHE_TTL_SECONDS: u64 = 30;
pub const MAX_COMMUNITY_IMPACT_CACHE_TTL_SECONDS: u64 = 3_600;
pub const DEFAULT_COMMUNITY_IMPACT_CACHE_TTL_SECONDS: u64 = 600;
pub const DEFAULT_REPORTING_TIMEZONE: &str = "Asia/Ho_Chi_Minh";
pub const MIN_PUBLIC_FEEDBACK_RESPONSES_MIN: i64 = 1;
pub const MIN_PUBLIC_FEEDBACK_RESPONSES_MAX: i64 = 100;
pub const DEFAULT_MIN_PUBLIC_FEEDBACK_RESPONSES: i64 = 5;

const fn default_cache_ttl_seconds() -> u64 {
    DEFAULT_COMMUNITY_IMPACT_CACHE_TTL_SECONDS
}

fn default_reporting_timezone() -> String {
    DEFAULT_REPORTING_TIMEZONE.to_string()
}

const fn default_min_public_feedback_responses() -> i64 {
    DEFAULT_MIN_PUBLIC_FEEDBACK_RESPONSES
}

/// Configuration for `GET /api/v1/community/impact` caching, reporting timezone, and k-anonymity floor.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct CommunityImpactSettings {
    #[serde(default = "default_cache_ttl_seconds")]
    pub cache_ttl_seconds: u64,
    #[serde(default = "default_reporting_timezone")]
    pub reporting_timezone: String,
    #[serde(default = "default_min_public_feedback_responses")]
    pub min_public_feedback_responses: i64,
}

impl Default for CommunityImpactSettings {
    fn default() -> Self {
        Self {
            cache_ttl_seconds: default_cache_ttl_seconds(),
            reporting_timezone: default_reporting_timezone(),
            min_public_feedback_responses: default_min_public_feedback_responses(),
        }
    }
}

impl CommunityImpactSettings {
    /// Validate `settings.community_impact` bounds and IANA timezone name.
    ///
    /// # Errors
    /// Returns a diagnostic naming `settings.community_impact.<key>` when invalid.
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_COMMUNITY_IMPACT_CACHE_TTL_SECONDS..=MAX_COMMUNITY_IMPACT_CACHE_TTL_SECONDS)
            .contains(&self.cache_ttl_seconds)
        {
            return Err(format!(
                "settings.community_impact.cache_ttl_seconds must be between {MIN_COMMUNITY_IMPACT_CACHE_TTL_SECONDS} and {MAX_COMMUNITY_IMPACT_CACHE_TTL_SECONDS}"
            ));
        }

        let tz = self.reporting_timezone.trim();
        if tz.is_empty()
            || tz != self.reporting_timezone
            || tz.chars().any(char::is_control)
            || tz.parse::<Tz>().is_err()
        {
            return Err(
                "settings.community_impact.reporting_timezone must be a valid IANA timezone name"
                    .to_string(),
            );
        }

        if !(MIN_PUBLIC_FEEDBACK_RESPONSES_MIN..=MIN_PUBLIC_FEEDBACK_RESPONSES_MAX)
            .contains(&self.min_public_feedback_responses)
        {
            return Err(format!(
                "settings.community_impact.min_public_feedback_responses must be between {MIN_PUBLIC_FEEDBACK_RESPONSES_MIN} and {MIN_PUBLIC_FEEDBACK_RESPONSES_MAX}"
            ));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn community_impact_settings_defaults_and_validation() {
        let valid = CommunityImpactSettings::default();
        assert_eq!(valid.cache_ttl_seconds, 600);
        assert_eq!(valid.reporting_timezone, "Asia/Ho_Chi_Minh");
        assert_eq!(valid.min_public_feedback_responses, 5);
        assert!(valid.validate().is_ok());

        for bad_ttl in [0, 29, 3601] {
            let bad = CommunityImpactSettings {
                cache_ttl_seconds: bad_ttl,
                ..valid.clone()
            };
            assert!(bad
                .validate()
                .unwrap_err()
                .contains("settings.community_impact.cache_ttl_seconds"));
        }

        for bad_tz in [
            "",
            "   ",
            "Mars/Olympus_Mons",
            " Asia/Ho_Chi_Minh ",
            "UTC\n",
        ] {
            let bad = CommunityImpactSettings {
                reporting_timezone: bad_tz.to_string(),
                ..valid.clone()
            };
            assert!(bad
                .validate()
                .unwrap_err()
                .contains("settings.community_impact.reporting_timezone"));
        }

        for bad_min in [0, -1, 101] {
            let bad = CommunityImpactSettings {
                min_public_feedback_responses: bad_min,
                ..valid.clone()
            };
            assert!(bad
                .validate()
                .unwrap_err()
                .contains("settings.community_impact.min_public_feedback_responses"));
        }
    }
}
