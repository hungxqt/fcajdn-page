//! Request and response contracts for Admin ChatOps Webhooks (`P3-F03`, `ts-rs`).
//!
//! Security note: `CreateChatopsEndpointRequest` and `UpdateChatopsEndpointRequest` intentionally
//! omit `Debug` so raw webhook URLs and Telegram bot tokens can never reach logs via `{:?}`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    extractors::valid_json::{
        double_option, single_line, single_line_nonempty_opt, single_line_present,
    },
    models::{
        chatops_deliveries::ChatopsDeliveryStatus,
        chatops_endpoints::{ChatopsProvider, ChatopsThresholdConfig, ChatopsTriggerType},
    },
    views::common::PageMeta,
};

/// Request body for `POST /api/v1/admin/chatops/endpoints`.
#[derive(Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateChatopsEndpointRequest {
    #[serde(deserialize_with = "single_line")]
    pub name: String,
    pub provider: ChatopsProvider,
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub event_id: Option<Uuid>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub webhook_url: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub telegram_bot_token: Option<String>,
    #[ts(optional, type = "number | null")]
    #[serde(default)]
    pub telegram_chat_id: Option<i64>,
    #[ts(optional, type = "number | null")]
    #[serde(default)]
    pub telegram_thread_id: Option<i32>,
    pub enabled_triggers: Vec<ChatopsTriggerType>,
    #[ts(optional)]
    #[serde(default)]
    pub threshold_config: Option<ChatopsThresholdConfig>,
    #[ts(optional)]
    #[serde(default)]
    pub is_enabled: Option<bool>,
}

/// Partial update / secret rotation request for `PATCH /api/v1/admin/chatops/endpoints/{endpoint_id}`.
#[derive(Default, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateChatopsEndpointRequest {
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_present")]
    pub name: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub webhook_url: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub telegram_bot_token: Option<String>,
    #[ts(optional, type = "number | null")]
    #[serde(default)]
    pub telegram_chat_id: Option<i64>,
    #[ts(optional, type = "number | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub telegram_thread_id: Option<Option<i32>>,
    #[ts(optional)]
    #[serde(default)]
    pub enabled_triggers: Option<Vec<ChatopsTriggerType>>,
    #[ts(optional)]
    #[serde(default)]
    pub threshold_config: Option<ChatopsThresholdConfig>,
    #[ts(optional)]
    #[serde(default)]
    pub is_enabled: Option<bool>,
}

/// Non-sensitive endpoint configuration view (exposes `secret_hint` only, never plaintext credentials).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatopsEndpointView {
    pub id: Uuid,
    pub name: String,
    pub provider: ChatopsProvider,
    pub event_id: Option<Uuid>,
    pub event_title: Option<String>,
    pub secret_hint: String,
    #[ts(type = "number | null")]
    pub telegram_chat_id: Option<i64>,
    pub telegram_thread_id: Option<i32>,
    pub enabled_triggers: Vec<ChatopsTriggerType>,
    pub threshold_config: ChatopsThresholdConfig,
    pub is_enabled: bool,
    pub consecutive_failures: i16,
    pub auto_disabled_reason: Option<String>,
    pub last_delivery_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// `GET /api/v1/admin/chatops/endpoints` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatopsEndpointListResponse {
    pub endpoints: Vec<ChatopsEndpointView>,
    #[ts(type = "number")]
    pub max_endpoints: usize,
    pub chatops_enabled: bool,
}

/// Inspectable outbound ChatOps delivery log row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatopsDeliveryView {
    pub id: Uuid,
    pub endpoint_id: Uuid,
    pub endpoint_name: String,
    pub provider: ChatopsProvider,
    pub event_id: Option<Uuid>,
    pub event_title: Option<String>,
    pub trigger_type: ChatopsTriggerType,
    pub status: ChatopsDeliveryStatus,
    pub attempt_count: i16,
    pub max_attempts: i16,
    pub http_status: Option<i16>,
    pub error_code: Option<String>,
    pub error_summary: Option<String>,
    pub next_attempt_at: String,
    pub sent_at: Option<String>,
    pub created_at: String,
}

/// `GET /api/v1/admin/chatops/deliveries` paginated response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatopsDeliveryListResponse {
    pub data: Vec<ChatopsDeliveryView>,
    pub meta: PageMeta,
}

/// `POST /api/v1/admin/chatops/endpoints/{endpoint_id}/test` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ChatopsTestPingResponse {
    pub delivery: ChatopsDeliveryView,
}
