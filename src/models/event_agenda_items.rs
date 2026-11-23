//! Domain model for `event_agenda_items`: admin-entered agenda slots of one event.

use chrono::{DateTime, Utc};
use sea_orm::{entity::prelude::*, ActiveValue::Set, ConnectionTrait, QueryOrder};
use uuid::Uuid;

pub use super::_entities::event_agenda_items::{ActiveModel, Column, Entity, Model};

pub type EventAgendaItems = Entity;

/// Most agenda items one event can hold.
pub const MAX_ITEMS_PER_EVENT: usize = 50;
pub const TITLE_MAX: usize = 200;
pub const DESCRIPTION_MAX: usize = 2000;
pub const SPEAKER_NAME_MAX: usize = 120;
pub const ROOM_MAX: usize = 120;

/// One validated agenda item, ready to insert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAgendaItem {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub title: String,
    pub description: Option<String>,
    pub speaker_name: Option<String>,
    pub room: Option<String>,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            if this.pid.is_not_set() {
                this.pid = Set(Uuid::new_v4());
            }
        } else if this.updated_at.is_unchanged() {
            this.updated_at = Set(Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Agenda items of one event in display order: start time, then `display_order`, then id.
    ///
    /// # Errors
    /// A database error.
    pub async fn list_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<Vec<Self>, DbErr> {
        Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_asc(Column::StartsAt)
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await
    }

    /// Replace every agenda item of `event_id` with `items`. `display_order` follows the list
    /// order, so items that share a start time keep the order the admin gave them.
    ///
    /// # Errors
    /// A database error.
    pub async fn replace_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        items: Vec<NewAgendaItem>,
    ) -> Result<Vec<Self>, DbErr> {
        Entity::delete_many()
            .filter(Column::EventId.eq(event_id))
            .exec(db)
            .await?;
        let now = Utc::now().fixed_offset();
        for (index, item) in items.into_iter().enumerate() {
            ActiveModel {
                event_id: Set(event_id),
                starts_at: Set(item.starts_at.fixed_offset()),
                ends_at: Set(item.ends_at.fixed_offset()),
                title: Set(item.title),
                description: Set(item.description),
                speaker_name: Set(item.speaker_name),
                room: Set(item.room),
                display_order: Set(i32::try_from(index).unwrap_or(i32::MAX)),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(db)
            .await?;
        }
        Self::list_for_event(db, event_id).await
    }
}
