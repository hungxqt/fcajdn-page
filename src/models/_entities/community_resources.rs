//! `SeaORM` Entity for `community_resources` (`P4-F02`).

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "community_resources")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub title: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub description: Option<String>,
    pub resource_kind: String,
    pub url: String,
    pub tags: Vec<String>,
    pub event_id: Option<i64>,
    pub series_id: Option<i64>,
    pub status: String,
    pub health_status: String,
    pub is_featured: bool,
    pub access_count: i64,
    pub created_by: i64,
    pub updated_by: Option<i64>,
    pub published_at: DateTimeWithTimeZone,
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
        on_delete = "SetNull"
    )]
    Events,
    #[sea_orm(
        belongs_to = "super::event_series::Entity",
        from = "Column::SeriesId",
        to = "super::event_series::Column::Id",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    EventSeries,
    #[sea_orm(
        belongs_to = "super::users::Entity",
        from = "Column::CreatedBy",
        to = "super::users::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    UsersCreatedBy,
    #[sea_orm(
        belongs_to = "super::users::Entity",
        from = "Column::UpdatedBy",
        to = "super::users::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    UsersUpdatedBy,
}

impl Related<super::events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Events.def()
    }
}

impl Related<super::event_series::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::EventSeries.def()
    }
}
