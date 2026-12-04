//! `SeaORM` Entity for `event_photos`.

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "event_photos")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    #[sea_orm(unique_key = "uq_event_photos_event_attempt")]
    pub event_id: i64,
    pub uploaded_by: i64,
    #[sea_orm(unique_key = "uq_event_photos_event_attempt")]
    pub upload_attempt_id: Uuid,
    pub status: String,
    pub retired_reason: Option<String>,
    pub caption: Option<String>,
    pub alt_text: Option<String>,
    pub display_order: i32,
    pub is_featured: bool,
    #[sea_orm(column_type = "Text")]
    pub thumb_object_key: String,
    #[sea_orm(column_type = "Text")]
    pub full_object_key: String,
    pub thumb_width: Option<i32>,
    pub thumb_height: Option<i32>,
    pub thumb_size_bytes: Option<i64>,
    pub thumb_sha256: Option<String>,
    pub full_width: Option<i32>,
    pub full_height: Option<i32>,
    pub full_size_bytes: Option<i64>,
    pub full_sha256: Option<String>,
    pub upload_expires_at: Option<DateTimeWithTimeZone>,
    pub retired_at: Option<DateTimeWithTimeZone>,
    pub purge_after: Option<DateTimeWithTimeZone>,
    pub purged_at: Option<DateTimeWithTimeZone>,
    pub purge_attempts: i32,
    pub purge_next_attempt_at: Option<DateTimeWithTimeZone>,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::events::Entity",
        from = "Column::EventId",
        to = "super::events::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    Events,
    #[sea_orm(
        belongs_to = "super::users::Entity",
        from = "Column::UploadedBy",
        to = "super::users::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    Users,
    #[sea_orm(has_many = "super::event_photo_takedown_requests::Entity")]
    EventPhotoTakedownRequests,
}

impl Related<super::events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Events.def()
    }
}

impl Related<super::users::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Users.def()
    }
}

impl Related<super::event_photo_takedown_requests::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::EventPhotoTakedownRequests.def()
    }
}
