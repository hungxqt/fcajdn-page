//! Public speaker portfolio DTOs (`API-110`, Wave 3 Finding 18).
//! Never includes PII (`email`, numeric IDs, private review/admin notes, or attendance counts).

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::views::speaker_submissions::SharedSlideProgramView;

#[derive(Debug, Serialize, TS)]
pub struct PublicSpeakerProfileView {
    pub id: Uuid,
    pub name: String,
    pub headline: Option<String>,
    pub bio: Option<String>,
    pub avatar_url: Option<String>,
    pub github_url: Option<String>,
    pub linkedin_url: Option<String>,
    pub website_url: Option<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct SpeakerPortfolioEventView {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
    #[ts(type = "'in_person' | 'online' | 'hybrid'")]
    pub location_type: String,
    pub venue_name: Option<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct SpeakerPortfolioTalkView {
    pub submission_id: Uuid,
    pub event: SpeakerPortfolioEventView,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub session_starts_at: Option<String>,
    pub session_ends_at: Option<String>,
    pub session_room: Option<String>,
    pub shared_slide: Option<SharedSlideProgramView>,
    pub recording_url: Option<String>,
    pub repo_url: Option<String>,
}

#[derive(Debug, Serialize, TS)]
pub struct SpeakerPortfolioView {
    pub speaker: PublicSpeakerProfileView,
    pub talks: Vec<SpeakerPortfolioTalkView>,
    #[ts(type = "number")]
    pub total_talks: usize,
    pub public_member_profile_url: Option<String>,
}
