//! `SeaORM` Entity for `event_volunteer_assignments` (`P4-F04`).

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "event_volunteer_assignments")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub event_id: i64,
    pub role_id: i64,
    pub user_id: i64,
    pub status: String,
    pub motivation: String,
    pub briefing_note: Option<String>,
    pub reviewed_by: Option<i64>,
    pub reviewed_at: Option<DateTimeWithTimeZone>,
    pub confirmed_by: Option<i64>,
    pub confirmed_at: Option<DateTimeWithTimeZone>,
    pub withdrawn_at: Option<DateTimeWithTimeZone>,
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
        belongs_to = "super::event_volunteer_roles::Entity",
        from = "Column::RoleId",
        to = "super::event_volunteer_roles::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    EventVolunteerRoles,
}

impl Related<super::events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Events.def()
    }
}

impl Related<super::event_volunteer_roles::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::EventVolunteerRoles.def()
    }
}
