//! Request and response DTOs for the Event Photo Gallery API (`ts-rs` exported).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

/// Album visibility & editorial metadata returned in public and admin gallery endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EventPhotoAlbumSummaryView {
    pub visibility: String,
    #[ts(type = "string | null")]
    pub cover_photo_id: Option<Uuid>,
    pub album_note: Option<String>,
    pub photographer_credit: Option<String>,
    pub published_at: Option<String>,
}

/// Public or participant-visible photo item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EventPhotoItemView {
    #[ts(type = "string")]
    pub id: Uuid,
    pub caption: Option<String>,
    pub alt_text: Option<String>,
    pub display_order: i32,
    pub is_featured: bool,
    pub is_cover: bool,
    pub thumb_url: String,
    pub full_url: String,
    pub download_url: String,
    pub thumb_width: i32,
    pub thumb_height: i32,
    pub full_width: i32,
    pub full_height: i32,
    pub created_at: String,
}

/// Response of `GET /api/v1/events/{event_id}/photos`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EventPhotoGalleryView {
    #[ts(type = "string")]
    pub event_id: Uuid,
    pub album: EventPhotoAlbumSummaryView,
    pub can_request_takedown: bool,
    pub items: Vec<EventPhotoItemView>,
    #[ts(type = "number")]
    pub page: u64,
    #[ts(type = "number")]
    pub page_size: u64,
    #[ts(type = "number")]
    pub total: u64,
}

/// Response of `POST /api/v1/events/{event_id}/photos/{photo_id}/takedown-requests`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PhotoTakedownRequestView {
    #[ts(type = "string")]
    pub id: Uuid,
    #[ts(type = "string")]
    pub event_id: Uuid,
    #[ts(type = "string")]
    pub photo_id: Uuid,
    pub reason: String,
    pub status: String,
    pub created_at: String,
}

/// Admin/co-organizer curated photo item (`GET/POST/PATCH .../admin/events/{event_id}/photos`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminEventPhotoView {
    #[ts(type = "string")]
    pub id: Uuid,
    #[ts(type = "string")]
    pub upload_attempt_id: Uuid,
    pub caption: Option<String>,
    pub alt_text: Option<String>,
    pub display_order: i32,
    pub is_featured: bool,
    pub is_cover: bool,
    pub thumb_url: String,
    pub full_url: String,
    pub thumb_width: i32,
    pub thumb_height: i32,
    #[ts(type = "number")]
    pub thumb_size_bytes: i64,
    pub full_width: i32,
    pub full_height: i32,
    #[ts(type = "number")]
    pub full_size_bytes: i64,
    #[ts(type = "number")]
    pub pending_takedown_count: u64,
    pub created_at: String,
    pub updated_at: String,
}

/// Response of `PATCH /api/v1/admin/events/{event_id}/photo-album`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminEventPhotoAlbumView {
    #[ts(type = "string")]
    pub event_id: Uuid,
    pub album: EventPhotoAlbumSummaryView,
    #[ts(type = "number")]
    pub active_count: u64,
    #[ts(type = "number")]
    pub max_photos_per_event: usize,
    pub updated_at: String,
}

/// Response of `GET /api/v1/admin/events/{event_id}/photos` and `PUT .../photos/order`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminEventPhotosOverviewView {
    #[ts(type = "string")]
    pub event_id: Uuid,
    pub album: EventPhotoAlbumSummaryView,
    pub items: Vec<AdminEventPhotoView>,
    #[ts(type = "number")]
    pub active_count: u64,
    #[ts(type = "number")]
    pub max_photos_per_event: usize,
    #[ts(type = "number")]
    pub pending_takedown_count: u64,
    pub can_upload: bool,
}

/// Admin/co-organizer view of one photo takedown request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminPhotoTakedownRequestView {
    #[ts(type = "string")]
    pub id: Uuid,
    #[ts(type = "string")]
    pub event_id: Uuid,
    #[ts(type = "string")]
    pub photo_id: Uuid,
    pub photo_thumb_url: String,
    pub photo_caption: Option<String>,
    pub photo_status: String,
    #[ts(type = "string")]
    pub requester_user_id: Uuid,
    pub requester_name: String,
    pub reason: String,
    pub status: String,
    pub resolution_note: Option<String>,
    #[ts(type = "string | null")]
    pub resolved_by_user_id: Option<Uuid>,
    pub resolved_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Response of `GET /api/v1/admin/events/{event_id}/photo-takedown-requests`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminPhotoTakedownListView {
    pub items: Vec<AdminPhotoTakedownRequestView>,
    #[ts(type = "number")]
    pub page: u64,
    #[ts(type = "number")]
    pub page_size: u64,
    #[ts(type = "number")]
    pub total: u64,
    #[ts(type = "number")]
    pub pending_count: u64,
}

/// Request body of `POST /api/v1/events/{event_id}/photos/{photo_id}/takedown-requests`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct CreatePhotoTakedownRequest {
    pub reason: String,
}

/// Request body of `PATCH /api/v1/admin/events/{event_id}/photo-album`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct UpdateEventPhotoAlbumRequest {
    #[ts(optional)]
    #[serde(default)]
    pub visibility: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub cover_photo_id: Option<Option<Uuid>>,
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub album_note: Option<Option<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub photographer_credit: Option<Option<String>>,
}

/// Request body of `PATCH /api/v1/admin/events/{event_id}/photos/{photo_id}`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct UpdateEventPhotoRequest {
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub caption: Option<Option<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default)]
    pub alt_text: Option<Option<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub is_featured: Option<bool>,
}

/// Request body of `PUT /api/v1/admin/events/{event_id}/photos/order`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ReorderEventPhotosRequest {
    #[ts(type = "Array<string>")]
    pub photo_ids: Vec<Uuid>,
}

/// Request body of `POST /api/v1/admin/events/{event_id}/photo-takedown-requests/{request_id}/resolve`.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ResolvePhotoTakedownRequest {
    pub decision: String,
    #[ts(optional)]
    #[serde(default)]
    pub resolution_note: Option<String>,
}
