//! Discovery / Referral Attribution request/response DTOs (`P2-F05`).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::extractors::valid_json::single_line_opt;

/// Optional discovery & referral attribution context sent on attendee registration (`POST /registrations`).
#[derive(Debug, Clone, Default, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct RegistrationAttributionInput {
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(max = 512))]
    pub ref_code: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(max = 512))]
    pub utm_source: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(max = 512))]
    pub utm_medium: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(max = 512))]
    pub utm_campaign: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(max = 512))]
    pub utm_content: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    #[validate(length(max = 64))]
    pub self_reported_source: Option<String>,
}

/// Acquisition funnel breakdown row (per channel or top source key).
#[derive(Debug, Clone, Serialize, TS)]
pub struct AttributionFunnelRowView {
    pub source_channel: String,
    pub source_key: String,
    pub label: Option<String>,
    pub partner_category: Option<String>,
    #[ts(type = "number")]
    pub applied_count: i64,
    #[ts(type = "number")]
    pub confirmed_count: i64,
    #[ts(type = "number")]
    pub checked_in_count: i64,
    pub confirm_rate_pct: f64,
    pub show_up_rate_pct: f64,
}

/// Campaign-level attribution row (`utm_source` + `utm_campaign`).
#[derive(Debug, Clone, Serialize, TS)]
pub struct AttributionCampaignRowView {
    pub utm_source: String,
    pub utm_campaign: String,
    #[ts(type = "number")]
    pub applied_count: i64,
    #[ts(type = "number")]
    pub confirmed_count: i64,
    #[ts(type = "number")]
    pub checked_in_count: i64,
}

/// Community-level attribution breakdown embedded in `AdminAnalyticsOverviewView`.
#[derive(Debug, Clone, Default, Serialize, TS)]
pub struct AttributionSummaryView {
    #[ts(type = "number")]
    pub total_attributed_applicants: i64,
    pub by_channel: Vec<AttributionFunnelRowView>,
    pub top_sources: Vec<AttributionFunnelRowView>,
    pub top_campaigns: Vec<AttributionCampaignRowView>,
}

/// Per-event attribution summary for `GET /api/v1/admin/events/{event_id}/attribution`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct EventAttributionOverviewView {
    pub event_id: Uuid,
    pub event_title: String,
    #[ts(type = "number")]
    pub total_applicants: i64,
    #[ts(type = "number")]
    pub total_attributed_applicants: i64,
    pub by_channel: Vec<AttributionFunnelRowView>,
    pub top_sources: Vec<AttributionFunnelRowView>,
    pub top_campaigns: Vec<AttributionCampaignRowView>,
}

/// Referral / ambassador code record with attributed conversion counts.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ReferralCodeView {
    pub id: Uuid,
    pub code: String,
    pub label: String,
    pub partner_category: String,
    pub event_id: Option<Uuid>,
    pub event_title: Option<String>,
    pub is_active: bool,
    #[ts(type = "number")]
    pub applied_count: i64,
    #[ts(type = "number")]
    pub confirmed_count: i64,
    #[ts(type = "number")]
    pub checked_in_count: i64,
    pub created_at: String,
}

/// List wrapper for `GET /api/v1/admin/referral-codes`.
#[derive(Debug, Clone, Serialize, TS)]
pub struct ReferralCodeListResponse {
    pub codes: Vec<ReferralCodeView>,
}
