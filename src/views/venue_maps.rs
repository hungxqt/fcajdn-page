//! Structured SVG venue map DTOs (`Finding 43`).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

pub use crate::models::event_venue_maps::VenueMapZone;

#[derive(Debug, Clone, Serialize, TS)]
pub struct EventVenueMapView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub title: String,
    pub width: i32,
    pub height: i32,
    pub zones: Vec<VenueMapZone>,
    pub updated_at: String,
}
