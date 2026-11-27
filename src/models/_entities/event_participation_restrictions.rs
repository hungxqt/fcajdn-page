//! `SeaORM` Entity for `event_participation_restrictions`.

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "event_participation_restrictions")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub event_id: i64,
    pub user_id: i64,
    pub source_participation_id: i64,
    pub source_participation_type: String,
    pub status: String,
    #[sea_orm(column_type = "Text")]
    pub reason: String,
    pub created_by: Option<i64>,
    pub created_at: DateTimeWithTimeZone,
    pub lifted_by: Option<i64>,
    pub lifted_at: Option<DateTimeWithTimeZone>,
    #[sea_orm(column_type = "Text", nullable)]
    pub lift_reason: Option<String>,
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
        from = "Column::UserId",
        to = "super::users::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    Users,
    #[sea_orm(
        belongs_to = "super::event_participations::Entity",
        from = "Column::SourceParticipationId",
        to = "super::event_participations::Column::Id",
        on_update = "NoAction",
        on_delete = "Restrict"
    )]
    EventParticipations,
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

impl Related<super::event_participations::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::EventParticipations.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
