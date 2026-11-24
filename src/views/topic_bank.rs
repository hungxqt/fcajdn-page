//! Community topic bank DTOs (`Finding 37`).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{services::topic_bank::TopicRequestHydrated, views::common::rfc3339};

#[derive(Debug, Clone, Serialize, TS)]
pub struct TopicRequestAuthorView {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct TopicRequestTargetEventView {
    pub id: Uuid,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct TopicRequestView {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub tags: Vec<String>,
    #[ts(type = "'open' | 'accepted_for_cfp' | 'scheduled' | 'archived'")]
    pub status: String,
    pub vote_count: i32,
    pub viewer_has_voted: bool,
    pub is_author: bool,
    pub author: TopicRequestAuthorView,
    pub target_event: Option<TopicRequestTargetEventView>,
    pub created_at: String,
    pub updated_at: String,
}

impl TopicRequestView {
    #[must_use]
    pub fn from_hydrated(row: &TopicRequestHydrated) -> Self {
        Self {
            id: row.topic.pid,
            title: row.topic.title.clone(),
            description: row.topic.description.clone(),
            tags: row.topic.tags.clone(),
            status: row.topic.status.clone(),
            vote_count: row.topic.vote_count,
            viewer_has_voted: row.viewer_has_voted,
            is_author: row.is_author,
            author: TopicRequestAuthorView {
                id: row.author_pid,
                name: row.author_name.clone(),
            },
            target_event: row.target_event.as_ref().map(|(pid, title)| {
                TopicRequestTargetEventView {
                    id: *pid,
                    title: title.clone(),
                }
            }),
            created_at: rfc3339(row.topic.created_at),
            updated_at: rfc3339(row.topic.updated_at),
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct TopicVoteResponseView {
    pub id: Uuid,
    pub vote_count: i32,
    pub viewer_has_voted: bool,
}
