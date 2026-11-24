//! Email deliverability views (`API-122..124`, Wave 4 Finding 24).
//! Strictly excludes numeric database IDs and raw webhook secrets/diagnostics with PII.

use loco_rs::controller::views::pagination::PagerMeta;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::email_suppressions::Model as Suppression,
    views::common::{rfc3339, PageMeta},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct SuppressionActorView {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct EmailSuppressionView {
    pub id: Uuid,
    pub email: String,
    #[ts(type = "'hard_bounce' | 'complaint' | 'manual_admin'")]
    pub reason: String,
    #[ts(type = "'smtp_5xx' | 'webhook' | 'admin'")]
    pub source: String,
    pub diagnostic_code: Option<String>,
    pub active: bool,
    pub suppressed_at: String,
    pub lifted_at: Option<String>,
    pub lifted_by: Option<SuppressionActorView>,
    pub lift_reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl EmailSuppressionView {
    #[must_use]
    pub fn new(row: &Suppression, lifted_by_actor: Option<(Uuid, String)>) -> Self {
        Self {
            id: row.pid,
            email: row.email_normalized.clone(),
            reason: row.reason.clone(),
            source: row.source.clone(),
            diagnostic_code: row.diagnostic_code.clone(),
            active: row.active,
            suppressed_at: rfc3339(row.suppressed_at),
            lifted_at: row.lifted_at.map(rfc3339),
            lifted_by: lifted_by_actor.map(|(id, name)| SuppressionActorView { id, name }),
            lift_reason: row.lift_reason.clone(),
            created_at: rfc3339(row.created_at),
            updated_at: rfc3339(row.updated_at),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct EmailSuppressionSummaryView {
    #[ts(type = "number")]
    pub active_total: u64,
}

#[derive(Debug, Serialize, TS)]
pub struct EmailSuppressionListResponse {
    pub data: Vec<EmailSuppressionView>,
    #[ts(as = "PageMeta")]
    pub meta: PagerMeta,
    pub summary: EmailSuppressionSummaryView,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
pub struct WebhookIngestResultView {
    #[ts(type = "number")]
    pub received: usize,
    #[ts(type = "number")]
    pub recorded: usize,
    #[ts(type = "number")]
    pub duplicates: usize,
    #[ts(type = "number")]
    pub suppressed: usize,
    #[ts(type = "number")]
    pub complaints: usize,
}
