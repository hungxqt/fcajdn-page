//! Community contribution ledger and leaderboard settings (`settings.contributions`, ADR-057).

use serde::Deserialize;

pub const DEFAULT_NOTICE_WATCH_INTERVAL_SECONDS: u64 = 15;
pub const DEFAULT_RECONCILE_RECENT_DAYS: u32 = 30;
pub const DEFAULT_EVIDENCE_MAX_BYTES: u64 = 10_485_760;
pub const DEFAULT_EVIDENCE_PENDING_MINUTES: u32 = 60;
pub const DEFAULT_RESCORE_MAX_ROWS: u32 = 10_000;

const fn default_notice_watch_interval_seconds() -> u64 {
    DEFAULT_NOTICE_WATCH_INTERVAL_SECONDS
}
const fn default_reconcile_recent_days() -> u32 {
    DEFAULT_RECONCILE_RECENT_DAYS
}
const fn default_evidence_max_bytes() -> u64 {
    DEFAULT_EVIDENCE_MAX_BYTES
}
const fn default_evidence_pending_minutes() -> u32 {
    DEFAULT_EVIDENCE_PENDING_MINUTES
}
const fn default_rescore_max_rows() -> u32 {
    DEFAULT_RESCORE_MAX_ROWS
}

/// Ledger, notice watcher, repair window and evidence limits of the contribution system.
///
/// `leaderboard_public_enabled` is only the initial value of the runtime switch
/// `community_leaderboard_enabled` (env `COMMUNITY_LEADERBOARD_ENABLED`): once the switch row
/// exists, the row is the only source of truth.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ContributionsSettings {
    pub leaderboard_public_enabled: bool,
    #[serde(default = "default_notice_watch_interval_seconds")]
    pub notice_watch_interval_seconds: u64,
    #[serde(default = "default_reconcile_recent_days")]
    pub reconcile_recent_days: u32,
    #[serde(default = "default_evidence_max_bytes")]
    pub evidence_max_bytes: u64,
    #[serde(default = "default_evidence_pending_minutes")]
    pub evidence_pending_minutes: u32,
    #[serde(default = "default_rescore_max_rows")]
    pub rescore_max_rows: u32,
}

impl Default for ContributionsSettings {
    fn default() -> Self {
        Self {
            leaderboard_public_enabled: false,
            notice_watch_interval_seconds: default_notice_watch_interval_seconds(),
            reconcile_recent_days: default_reconcile_recent_days(),
            evidence_max_bytes: default_evidence_max_bytes(),
            evidence_pending_minutes: default_evidence_pending_minutes(),
            rescore_max_rows: default_rescore_max_rows(),
        }
    }
}

impl ContributionsSettings {
    /// Validate `settings.contributions` bounds.
    ///
    /// # Errors
    /// Returns a diagnostic naming the invalid `settings.contributions.<key>` field.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=300).contains(&self.notice_watch_interval_seconds) {
            return Err(
                "settings.contributions.notice_watch_interval_seconds must be between 1 and 300"
                    .into(),
            );
        }
        if !(1..=366).contains(&self.reconcile_recent_days) {
            return Err(
                "settings.contributions.reconcile_recent_days must be between 1 and 366".into(),
            );
        }
        if !(1..=DEFAULT_EVIDENCE_MAX_BYTES).contains(&self.evidence_max_bytes) {
            return Err(format!(
                "settings.contributions.evidence_max_bytes must be between 1 and {DEFAULT_EVIDENCE_MAX_BYTES}"
            ));
        }
        if !(1..=1_440).contains(&self.evidence_pending_minutes) {
            return Err(
                "settings.contributions.evidence_pending_minutes must be between 1 and 1440".into(),
            );
        }
        if !(1..=100_000).contains(&self.rescore_max_rows) {
            return Err(
                "settings.contributions.rescore_max_rows must be between 1 and 100000".into(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contributions_settings_defaults_and_bounds() {
        let valid = ContributionsSettings::default();
        assert!(valid.validate().is_ok());
        assert!(!valid.leaderboard_public_enabled);
        assert_eq!(valid.evidence_max_bytes, 10_485_760);

        for interval in [1, 3, 15, 300] {
            assert!(ContributionsSettings {
                notice_watch_interval_seconds: interval,
                ..valid.clone()
            }
            .validate()
            .is_ok());
        }
        for interval in [0, 301] {
            assert!(ContributionsSettings {
                notice_watch_interval_seconds: interval,
                ..valid.clone()
            }
            .validate()
            .is_err());
        }
        assert!(ContributionsSettings {
            evidence_max_bytes: 10_485_761,
            ..valid.clone()
        }
        .validate()
        .is_err());
        assert!(ContributionsSettings {
            rescore_max_rows: 0,
            ..valid
        }
        .validate()
        .is_err());
    }
}
