//! `SeaORM` Entity for `lab_checklist_templates`.

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "lab_checklist_templates")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub status: String,
    pub created_by: i64,
    pub updated_by: Option<i64>,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::lab_checklist_template_items::Entity")]
    LabChecklistTemplateItems,
    #[sea_orm(has_many = "super::event_lab_checklist_items::Entity")]
    EventLabChecklistItems,
}

impl Related<super::lab_checklist_template_items::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::LabChecklistTemplateItems.def()
    }
}

impl Related<super::event_lab_checklist_items::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::EventLabChecklistItems.def()
    }
}
