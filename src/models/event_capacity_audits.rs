//! Append-only normal event capacity adjustment audit trail (`event_capacity_audits`,
//! design `6.20.2`, `FR-CAP-04`, `API-84`, `API-85`, `API-32`).

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{ActiveValue::Set, DatabaseTransaction, QueryOrder, QuerySelect};
use uuid::Uuid;

pub use super::_entities::event_capacity_audits::{ActiveModel, Column, Entity, Model, Relation};
use crate::{errors::AppError, models::_entities::users};

pub const REASON_MIN_LENGTH: usize = 1;
pub const REASON_MAX_LENGTH: usize = 500;

pub const SOURCE_CAPACITY_PATCH: &str = "capacity_patch";
pub const SOURCE_EVENT_UPDATE: &str = "event_update";
pub const SOURCE_ADMIN_INCREASE_CAPACITY: &str = "admin_increase_capacity";
pub const DEFAULT_EVENT_UPDATE_REASON: &str = "Cập nhật qua chỉnh sửa sự kiện";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapacityAuditSource {
    CapacityPatch,
    EventUpdate,
    AdminIncreaseCapacity,
}

impl CapacityAuditSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CapacityPatch => SOURCE_CAPACITY_PATCH,
            Self::EventUpdate => SOURCE_EVENT_UPDATE,
            Self::AdminIncreaseCapacity => SOURCE_ADMIN_INCREASE_CAPACITY,
        }
    }
}

impl FromStr for CapacityAuditSource {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            SOURCE_CAPACITY_PATCH => Ok(Self::CapacityPatch),
            SOURCE_EVENT_UPDATE => Ok(Self::EventUpdate),
            SOURCE_ADMIN_INCREASE_CAPACITY => Ok(Self::AdminIncreaseCapacity),
            other => Err(AppError::Internal(format!(
                "unknown event_capacity_audits.source_endpoint in database: {other}"
            ))),
        }
    }
}

/// Parameters to append one immutable capacity adjustment audit row inside an open transaction.
#[derive(Debug, Clone)]
pub struct NewCapacityAudit<'a> {
    pub event_id: i64,
    pub event_pid: Uuid,
    pub actor_id: i64,
    pub source_endpoint: CapacityAuditSource,
    pub previous_capacity: i32,
    pub new_capacity: i32,
    pub previous_venue_limit: Option<i32>,
    pub new_venue_limit: Option<i32>,
    pub general_registered_count_snapshot: i32,
    pub extra_registered_count_snapshot: i32,
    pub allocated_extra_count_snapshot: i32,
    pub auto_promoted_count: i32,
    pub reason: &'a str,
}

/// Capacity audit row paired with the acting admin's public `pid` and `name` (`API-85`).
#[derive(Debug, Clone)]
pub struct CapacityAuditWithActor {
    pub audit: Model,
    pub actor_pid: Uuid,
    pub actor_name: String,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert {
            return Err(DbErr::Custom(
                "event_capacity_audits is append-only".to_string(),
            ));
        }
        let mut this = self;
        if !this.pid.is_set() {
            this.pid = Set(Uuid::new_v4());
        }
        Ok(this)
    }
}

impl Model {
    /// Parse `source_endpoint` into [`CapacityAuditSource`].
    ///
    /// # Errors
    /// `AppError::Internal` if the stored string is unknown.
    pub fn source_endpoint_enum(&self) -> Result<CapacityAuditSource, AppError> {
        self.source_endpoint.parse()
    }

    /// Insert one immutable capacity adjustment audit row at the leaf step of a transaction.
    ///
    /// # Errors
    /// A database error (including constraint violations).
    pub async fn record_in_tx(
        tx: &DatabaseTransaction,
        entry: NewCapacityAudit<'_>,
    ) -> ModelResult<Self> {
        Ok(ActiveModel {
            event_id: Set(Some(entry.event_id)),
            event_pid: Set(entry.event_pid),
            actor_id: Set(entry.actor_id),
            source_endpoint: Set(entry.source_endpoint.as_str().to_string()),
            previous_capacity: Set(entry.previous_capacity),
            new_capacity: Set(entry.new_capacity),
            previous_venue_limit: Set(entry.previous_venue_limit),
            new_venue_limit: Set(entry.new_venue_limit),
            general_registered_count_snapshot: Set(entry.general_registered_count_snapshot),
            extra_registered_count_snapshot: Set(entry.extra_registered_count_snapshot),
            allocated_extra_count_snapshot: Set(entry.allocated_extra_count_snapshot),
            auto_promoted_count: Set(entry.auto_promoted_count),
            reason: Set(entry.reason.to_string()),
            ..Default::default()
        }
        .insert(tx)
        .await?)
    }

    /// Fetch the most recent `limit` capacity audit rows for `event_id` (`created_at DESC, id DESC`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_recent_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        limit: u64,
    ) -> ModelResult<Vec<Self>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .limit(limit)
            .all(db)
            .await?)
    }

    /// Fetch the most recent `limit` capacity audit rows for `event_id` resolved with actor
    /// `pid` and `name` in one batch query (`API-85`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_recent_with_actors_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        limit: u64,
    ) -> ModelResult<Vec<CapacityAuditWithActor>> {
        let rows = Self::find_recent_for_event(db, event_id, limit).await?;
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let mut actor_ids: Vec<i64> = rows.iter().map(|r| r.actor_id).collect();
        actor_ids.sort_unstable();
        actor_ids.dedup();

        let actors: HashMap<i64, (Uuid, String)> = users::Entity::find()
            .filter(users::Column::Id.is_in(actor_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|u| (u.id, (u.pid, u.name)))
            .collect();

        Ok(rows
            .into_iter()
            .filter_map(|audit| {
                let (actor_pid, actor_name) = actors.get(&audit.actor_id)?.clone();
                Some(CapacityAuditWithActor {
                    audit,
                    actor_pid,
                    actor_name,
                })
            })
            .collect())
    }

    /// Fetch capacity audit rows by immutable `event_pid` (works even after a `draft` event is
    /// deleted and `event_id` becomes `NULL`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_by_event_pid<C: ConnectionTrait>(
        db: &C,
        event_pid: Uuid,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::EventPid.eq(event_pid))
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .all(db)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_endpoint_round_trips_and_rejects_unknown() {
        for s in [
            CapacityAuditSource::CapacityPatch,
            CapacityAuditSource::EventUpdate,
            CapacityAuditSource::AdminIncreaseCapacity,
        ] {
            assert_eq!(s.as_str().parse::<CapacityAuditSource>().unwrap(), s);
        }
        assert!("cli".parse::<CapacityAuditSource>().is_err());
    }
}
