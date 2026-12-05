//! `SeaORM` Entity for `lab_checklist_template_items`.

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "lab_checklist_template_items")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    #[sea_orm(unique_key = "uq_lab_checklist_template_items_order")]
    pub template_id: i64,
    pub title: String,
    pub description: Option<String>,
    pub category: String,
    pub resource_url: Option<String>,
    pub resource_label: Option<String>,
    pub estimated_minutes: Option<i16>,
    pub is_required: bool,
    #[sea_orm(unique_key = "uq_lab_checklist_template_items_order")]
    pub display_order: i16,
    pub created_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::lab_checklist_templates::Entity",
        from = "Column::TemplateId",
        to = "super::lab_checklist_templates::Column::Id",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    LabChecklistTemplates,
}

impl Related<super::lab_checklist_templates::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::LabChecklistTemplates.def()
    }
}
