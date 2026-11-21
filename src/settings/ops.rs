use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct OpsSettings {
    /// Hours between deduplicated stalled-pending alerts (`1..=168`).
    pub stalled_alert_cooldown_hours: i64,
}

impl Default for OpsSettings {
    fn default() -> Self {
        Self {
            stalled_alert_cooldown_hours: 24,
        }
    }
}

impl OpsSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=168).contains(&self.stalled_alert_cooldown_hours) {
            return Err(
                "settings.ops.stalled_alert_cooldown_hours must be between 1 and 168".into(),
            );
        }
        Ok(())
    }
}
