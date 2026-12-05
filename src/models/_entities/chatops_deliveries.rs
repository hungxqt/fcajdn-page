//! `SeaORM` Entity for `chatops_deliveries` (`P3-F03`).

use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(table_name = "chatops_deliveries")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    #[sea_orm(unique)]
    pub pid: Uuid,
    pub endpoint_id: i64,
    pub event_id: Option<i64>,
    pub trigger_type: String,
    #[sea_orm(unique)]
    pub dedupe_key: String,
    #[sea_orm(column_type = "JsonBinary")]
    pub payload_json: Json,
    pub status: String,
    pub attempt_count: i16,
    pub max_attempts: i16,
    pub next_attempt_at: DateTimeWithTimeZone,
    pub lease_token: Option<Uuid>,
    pub lease_expires_at: Option<DateTimeWithTimeZone>,
    pub last_enqueued_at: Option<DateTimeWithTimeZone>,
    pub http_status: Option<i16>,
    pub error_code: Option<String>,
    pub error_summary: Option<String>,
    pub sent_at: Option<DateTimeWithTimeZone>,
    pub created_at: DateTimeWithTimeZone,
    pub updated_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::chatops_endpoints::Entity",
        from = "Column::EndpointId",
        to = "super::chatops_endpoints::Column::Id",
        on_update = "NoAction",
        on_delete = "Cascade"
    )]
    ChatopsEndpoints,
    #[sea_orm(
        belongs_to = "super::events::Entity",
        from = "Column::EventId",
        to = "super::events::Column::Id",
        on_update = "NoAction",
        on_delete = "SetNull"
    )]
    Events,
}

impl Related<super::chatops_endpoints::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ChatopsEndpoints.def()
    }
}

impl Related<super::events::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Events.def()
    }
}
