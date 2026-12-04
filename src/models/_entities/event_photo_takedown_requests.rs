//! `SeaORM` Entity for `event_photo_takedown_requests`.

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "event_photo_takedown_requests")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub event_id: i64,
    pub photo_id: i64,
    pub requester_user_id: i64,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    pub status: String,
    pub resolved_by: Option<i64>,
    #[sea_orm(column_type = "Text", nullable)]
    pub resolution_note: Option<String>,
    pub resolved_at: Option<DateTimeWithTimeZone>,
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
        belongs_to = "super::event_photos::Entity",
        from = "Column::PhotoId",
        to = "super::event_photos::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    EventPhotos,
    #[sea_orm(
        belongs_to = "super::users::Entity",
        from = "Column::RequesterUserId",
        to = "super::users::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    RequesterUser,
    #[sea_orm(
        belongs_to = "super::users::Entity",
        from = "Column::ResolvedBy",
        to = "super::users::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    ResolvedByUser,
}

impl Related<super::events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Events.def()
    }
}

impl Related<super::event_photos::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::EventPhotos.def()
    }
}
