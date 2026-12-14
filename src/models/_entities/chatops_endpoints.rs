//! `SeaORM` Entity for `chatops_endpoints` (`P3-F03`).

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "chatops_endpoints")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub name: String,
    pub provider: String,
    pub event_id: Option<i64>,
    #[sea_orm(column_type = "VarBinary(StringLen::None)")]
    pub secret_ciphertext: Vec<u8>,
    #[sea_orm(column_type = "VarBinary(StringLen::None)")]
    pub secret_nonce: Vec<u8>,
    pub secret_hint: String,
    pub telegram_chat_id: Option<i64>,
    pub telegram_thread_id: Option<i32>,
    pub enabled_triggers: Vec<String>,
    #[sea_orm(column_type = "JsonBinary")]
    pub threshold_config: Json,
    pub is_enabled: bool,
    pub consecutive_failures: i16,
    pub auto_disabled_reason: Option<String>,
    pub last_delivery_at: Option<DateTimeWithTimeZone>,
    pub created_by: i64,
    pub updated_by: Option<i64>,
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
    #[sea_orm(has_many = "super::chatops_deliveries::Entity")]
    ChatopsDeliveries,
}

impl Related<super::events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Events.def()
    }
}

impl Related<super::chatops_deliveries::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ChatopsDeliveries.def()
    }
}
