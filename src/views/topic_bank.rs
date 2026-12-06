//! Community topic bank DTOs (`Finding 37`, extended `P4-F03`).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::community_topic_speaker_interests::AdminSpeakerInterestRow,
    services::topic_bank::{MergeTopicResult, SimilarTopicHydrated, TopicRequestHydrated},
    views::common::rfc3339,
};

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
pub struct TopicRequestMergedTargetView {
    pub id: Uuid,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct TopicRequestView {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub tags: Vec<String>,
    #[ts(type = "'open' | 'accepted_for_cfp' | 'scheduled' | 'archived' | 'withdrawn'")]
    pub status: String,
    pub vote_count: i32,
    pub speaker_interest_count: i32,
    pub viewer_has_voted: bool,
    pub viewer_has_speaker_interest: bool,
    pub viewer_speaker_interest_note: Option<String>,
    pub can_withdraw: bool,
    pub is_author: bool,
    pub author: TopicRequestAuthorView,
    pub target_event: Option<TopicRequestTargetEventView>,
    pub moderation_note: Option<String>,
    pub merged_into_topic: Option<TopicRequestMergedTargetView>,
    pub merged_at: Option<String>,
    pub withdrawn_at: Option<String>,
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
            speaker_interest_count: row.topic.speaker_interest_count,
            viewer_has_voted: row.viewer_has_voted,
            viewer_has_speaker_interest: row.viewer_has_speaker_interest,
            viewer_speaker_interest_note: row.viewer_speaker_interest_note.clone(),
            can_withdraw: row.can_withdraw,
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
            moderation_note: row.topic.moderation_note.clone(),
            merged_into_topic: row.merged_into_topic.as_ref().map(|(pid, title)| {
                TopicRequestMergedTargetView {
                    id: *pid,
                    title: title.clone(),
                }
            }),
            merged_at: row.topic.merged_at.map(rfc3339),
            withdrawn_at: row.topic.withdrawn_at.map(rfc3339),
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

#[derive(Debug, Clone, Serialize, TS)]
pub struct SimilarTopicView {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'open' | 'accepted_for_cfp' | 'scheduled' | 'archived' | 'withdrawn'")]
    pub status: String,
    pub vote_count: i32,
    pub speaker_interest_count: i32,
}

impl From<SimilarTopicHydrated> for SimilarTopicView {
    fn from(value: SimilarTopicHydrated) -> Self {
        Self {
            id: value.id,
            title: value.title,
            status: value.status,
            vote_count: value.vote_count,
            speaker_interest_count: value.speaker_interest_count,
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct SimilarTopicsResponse {
    pub items: Vec<SimilarTopicView>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct TopicSpeakerInterestMutationView {
    pub id: Uuid,
    pub speaker_interest_count: i32,
    pub viewer_has_speaker_interest: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminTopicSpeakerInterestView {
    pub user_id: Uuid,
    pub name: String,
    pub note: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<AdminSpeakerInterestRow> for AdminTopicSpeakerInterestView {
    fn from(row: AdminSpeakerInterestRow) -> Self {
        Self {
            user_id: row.user_pid,
            name: row.user_name,
            note: row.note,
            created_at: rfc3339(row.created_at),
            updated_at: rfc3339(row.updated_at),
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct AdminTopicSpeakerInterestsResponse {
    pub items: Vec<AdminTopicSpeakerInterestView>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct MergeTopicResponseView {
    pub source: TopicRequestView,
    pub target: TopicRequestView,
    #[ts(type = "number")]
    pub merged_votes: i64,
    #[ts(type = "number")]
    pub merged_speaker_interests: i64,
    #[ts(type = "number")]
    pub repointed_submissions: i64,
}

impl MergeTopicResponseView {
    #[must_use]
    pub fn from_result(res: &MergeTopicResult) -> Self {
        Self {
            source: TopicRequestView::from_hydrated(&res.source),
            target: TopicRequestView::from_hydrated(&res.target),
            merged_votes: res.merged_votes,
            merged_speaker_interests: res.merged_speaker_interests,
            repointed_submissions: res.repointed_submissions,
        }
    }
}
