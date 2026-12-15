//! Public and Admin realtime configuration DTOs (`ts-rs` exported).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    services::realtime::{
        config::{AdminRealtimeSettingsSnapshot, RealtimeConfigSnapshot},
        types::RealtimeModule,
    },
    views::common::rfc3339,
};

/// Non-sensitive public feature flag state returned by `GET /api/v1/config/realtime`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PublicRealtimeConfigView {
    pub enabled: bool,
    pub modules: BTreeMap<String, bool>,
    #[ts(type = "number")]
    pub version: u64,
}

impl PublicRealtimeConfigView {
    #[must_use]
    pub fn from_snapshot(snap: &RealtimeConfigSnapshot) -> Self {
        let mut modules = BTreeMap::new();
        for module in RealtimeModule::ALL {
            modules.insert(
                module.as_key().to_string(),
                snap.is_module_effective(module),
            );
        }
        Self {
            enabled: snap.global_enabled,
            modules,
            version: snap.version,
        }
    }
}

/// Per-module feature flag status rendered in Admin Realtime Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AdminRealtimeModuleFlagView {
    pub key: String,
    pub label: String,
    pub description: String,
    pub enabled: bool,
    pub effective_enabled: bool,
    pub updated_at: Option<String>,
    pub updated_by_user_id: Option<Uuid>,
}

/// Single key transition recorded inside `AdminRealtimeAuditEntryView`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RealtimeFlagAuditChangeView {
    pub key: String,
    pub old_value: bool,
    pub new_value: bool,
}

/// Audit log entry displayed inside the Admin Realtime Settings history panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AdminRealtimeAuditEntryView {
    pub id: Uuid,
    pub actor_user_id: Uuid,
    pub actor_name: Option<String>,
    pub actor_email: Option<String>,
    pub changes: Vec<RealtimeFlagAuditChangeView>,
    pub created_at: String,
}

/// Full Admin realtime settings snapshot returned by `GET/PATCH /api/v1/admin/settings/realtime`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AdminRealtimeSettingsView {
    pub enabled: bool,
    pub enabled_module_count: u32,
    pub disabled_module_count: u32,
    pub active_connections: u32,
    #[ts(type = "number")]
    pub version: u64,
    pub updated_at: Option<String>,
    pub updated_by_user_id: Option<Uuid>,
    pub modules: Vec<AdminRealtimeModuleFlagView>,
    pub recent_audits: Vec<AdminRealtimeAuditEntryView>,
}

impl AdminRealtimeSettingsView {
    #[must_use]
    pub fn from_snapshot(snap: &AdminRealtimeSettingsSnapshot) -> Self {
        let mut modules = Vec::with_capacity(RealtimeModule::ALL.len());
        let mut enabled_module_count = 0u32;
        let mut disabled_module_count = 0u32;

        for module in RealtimeModule::ALL {
            let key = module.as_key();
            let raw_enabled = snap.config.modules.get(&module).copied().unwrap_or(true);
            let effective_enabled = snap.config.global_enabled && raw_enabled;
            if effective_enabled {
                enabled_module_count += 1;
            } else {
                disabled_module_count += 1;
            }
            let meta = snap.config.rows.get(key);
            modules.push(AdminRealtimeModuleFlagView {
                key: key.to_string(),
                label: module.label().to_string(),
                description: module.description().to_string(),
                enabled: raw_enabled,
                effective_enabled,
                updated_at: meta.and_then(|m| m.updated_at).map(rfc3339),
                updated_by_user_id: meta.and_then(|m| m.updated_by_user_id),
            });
        }

        let recent_audits = snap
            .recent_audits
            .iter()
            .map(|entry| AdminRealtimeAuditEntryView {
                id: entry.id,
                actor_user_id: entry.actor_user_id,
                actor_name: entry.actor_name.clone(),
                actor_email: entry.actor_email.clone(),
                changes: entry
                    .changes
                    .iter()
                    .map(|c| RealtimeFlagAuditChangeView {
                        key: c.key.clone(),
                        old_value: c.old_value,
                        new_value: c.new_value,
                    })
                    .collect(),
                created_at: rfc3339(entry.created_at),
            })
            .collect();

        Self {
            enabled: snap.config.global_enabled,
            enabled_module_count,
            disabled_module_count,
            active_connections: u32::try_from(snap.active_connections).unwrap_or(u32::MAX),
            version: snap.config.version,
            updated_at: snap.config.updated_at.map(rfc3339),
            updated_by_user_id: snap.config.updated_by_user_id,
            modules,
            recent_audits,
        }
    }
}
