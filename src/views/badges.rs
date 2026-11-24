//! Gamified achievement badge DTOs.

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{models::user_badges::CatalogBadgeStatusRow, views::common::rfc3339};

#[derive(Debug, Clone, Serialize, TS)]
pub struct UserBadgeView {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub icon_key: String,
    pub criteria_kind: String,
    pub threshold: i32,
    pub earned: bool,
    pub awarded_at: Option<String>,
    pub event_id: Option<Uuid>,
}

impl UserBadgeView {
    #[must_use]
    pub fn from_row(row: &CatalogBadgeStatusRow) -> Self {
        Self {
            id: row.badge_pid,
            slug: row.slug.clone(),
            name: row.name.clone(),
            description: row.description.clone(),
            icon_key: row.icon_key.clone(),
            criteria_kind: row.criteria_kind.clone(),
            threshold: row.threshold,
            earned: row.awarded_at.is_some(),
            awarded_at: row.awarded_at.map(rfc3339),
            event_id: row.event_pid,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct MyBadgesResponse {
    pub data: Vec<UserBadgeView>,
    pub earned_count: i32,
    pub total_count: i32,
}
