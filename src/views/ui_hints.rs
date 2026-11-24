//! Context-aware UI hint dismissal DTOs.

use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
pub struct UiHintsResponse {
    pub dismissed_keys: Vec<String>,
}
