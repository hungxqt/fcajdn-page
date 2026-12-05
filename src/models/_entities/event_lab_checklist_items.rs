//! `SeaORM` Entity for `event_lab_checklist_items`.

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "event_lab_checklist_items")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub event_id: i64,
    pub source_template_id: Option<i64>,
    pub title: String,
    pub description: Option<String>,
    pub category: String,
    pub resource_url: Option<String>,
    pub resource_label: Option<String>,
    pub estimated_minutes: Option<i16>,
    pub is_required: bool,
    pub display_order: i16,
    pub status: String,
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
        belongs_to = "super::lab_checklist_templates::Entity",
        from = "Column::SourceTemplateId",
        to = "super::lab_checklist_templates::Column::Id",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    LabChecklistTemplates,
    #[sea_orm(has_many = "super::event_lab_checklist_progress::Entity")]
    EventLabChecklistProgress,
}

impl Related<super::events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Events.def()
    }
}

impl Related<super::lab_checklist_templates::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::LabChecklistTemplates.def()
    }
}

impl Related<super::event_lab_checklist_progress::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::EventLabChecklistProgress.def()
    }
}
