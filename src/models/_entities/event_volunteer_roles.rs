//! `SeaORM` Entity for `event_volunteer_roles` (`P4-F04`).

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "event_volunteer_roles")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub event_id: i64,
    pub title: String,
    pub description: String,
    pub capacity: i32,
    pub approved_count: i32,
    pub status: String,
    pub display_order: i32,
    pub created_by: i64,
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
    #[sea_orm(has_many = "super::event_volunteer_assignments::Entity")]
    EventVolunteerAssignments,
}

impl Related<super::events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Events.def()
    }
}

impl Related<super::event_volunteer_assignments::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::EventVolunteerAssignments.def()
    }
}
