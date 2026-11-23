//! Response shape of the admin-entered event agenda.

use serde::Serialize;
use uuid::Uuid;

use crate::{models::event_agenda_items::Model, views::common::rfc3339};

#[derive(Debug, Serialize)]
pub struct AgendaItemView {
    pub id: Uuid,
    pub starts_at: String,
    pub ends_at: String,
    pub title: String,
    pub description: Option<String>,
    pub speaker_name: Option<String>,
    pub room: Option<String>,
    pub display_order: i32,
}

impl From<Model> for AgendaItemView {
    fn from(m: Model) -> Self {
        Self {
            id: m.pid,
            starts_at: rfc3339(m.starts_at),
            ends_at: rfc3339(m.ends_at),
            title: m.title,
            description: m.description,
            speaker_name: m.speaker_name,
            room: m.room,
            display_order: m.display_order,
        }
    }
}

/// `{"data": [...]}`: the whole agenda, never paginated (at most 50 items).
#[derive(Debug, Serialize)]
pub struct AgendaListView {
    pub data: Vec<AgendaItemView>,
}

impl AgendaListView {
    #[must_use]
    pub fn from_models(items: Vec<Model>) -> Self {
        Self {
            data: items.into_iter().map(AgendaItemView::from).collect(),
        }
    }
}
