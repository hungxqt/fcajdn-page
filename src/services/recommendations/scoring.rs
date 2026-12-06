//! Pure, deterministic integer scoring engine for Personalized Event Recommendations (`P4-F06`).
//!
//! Zero floats, zero probabilistic ML, zero I/O: all inputs are passed explicitly so scoring,
//! eligibility filtering, caps, reason deduplication, and tie-breaking are exhaustively unit-tested.

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::{
    models::tags::normalize_topic_tag,
    views::recommendations::{
        RecommendationMode, RecommendationReasonKind, RecommendationReasonView,
    },
};

const MAX_REASONS_PER_ITEM: usize = 3;

const WEIGHT_S1_FOLLOWED_SERIES: i32 = 55;
const WEIGHT_S2_PER_TAG: i32 = 35;
const CAP_S2_FOLLOWED_TOPIC: i32 = 70;
const WEIGHT_S3_PER_TAG: i32 = 30;
const CAP_S3_PROFILE_INTEREST: i32 = 90;
const WEIGHT_S4_SAME_SERIES: i32 = 25;
const WEIGHT_S4_TAG_DISTINCT: i32 = 25;
const WEIGHT_S4_TAG_OVERLAP_S3: i32 = 10;
const CAP_S4_PAST_ATTENDANCE: i32 = 50;
const WEIGHT_S5_DIRECT_TOPIC: i32 = 45;
const WEIGHT_S5_PER_TAG: i32 = 20;
const CAP_S5_TAG_ONLY: i32 = 40;
const WEIGHT_S6_PER_MATCH: i32 = 18;
const CAP_S6_CFP_MATCH: i32 = 36;
const WEIGHT_S7_WITHIN_7D: i32 = 30;
const WEIGHT_S7_WITHIN_14D: i32 = 20;
const WEIGHT_S7_WITHIN_30D: i32 = 10;
const WEIGHT_S8_SCARCE_SEATS: i32 = 12;
const PENALTY_M1_CFP_ONLY_NON_SPEAKER: i32 = -15;
const CAP_M2_SERIES_POPULARITY: i32 = 10;

/// Single upcoming candidate event with pre-normalized metadata for deterministic scoring.
#[derive(Debug, Clone)]
pub struct CandidateEvent {
    pub event_id: i64,
    pub pid: Uuid,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub status: String,
    pub registration_opens_at: Option<DateTime<Utc>>,
    pub registration_closes_at: Option<DateTime<Utc>>,
    pub speaker_applications_enabled: bool,
    pub speaker_application_closes_at: Option<DateTime<Utc>>,
    pub capacity: i32,
    pub registered_count: i32,
    pub series_id: Option<i64>,
    pub series_title: Option<String>,
    pub series_popularity_bonus: i32,
    pub event_topic_tags: Vec<String>,
    pub approved_session_tags: Vec<String>,
    pub linked_topic_request_ids: Vec<i64>,
    pub viewer_is_active_participant: bool,
    pub viewer_is_restricted: bool,
}

/// First-party member preference and history signals loaded only when `personalization_enabled`.
#[derive(Debug, Clone, Default)]
pub struct ViewerSignals {
    pub personalization_enabled: bool,
    pub followed_series_ids: HashSet<i64>,
    pub followed_topic_tags: Vec<String>,
    pub profile_interest_tags: Vec<String>,
    pub past_attended_series_ids: HashSet<i64>,
    pub past_attended_topic_tags: Vec<String>,
    pub voted_or_requested_topic_ids: HashSet<i64>,
    pub voted_or_requested_topic_tags: Vec<String>,
    pub is_speaker_eligible: bool,
    pub speaker_focus_tags: Vec<String>,
}

/// Internal scored event row (the `score` stays internal and is never serialized to HTTP views).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoredEvent {
    pub event_id: i64,
    pub score: i32,
    pub reasons: Vec<RecommendationReasonView>,
}

/// Complete deterministic recommendation result for `GET /api/v1/events/recommendations`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoredRecommendations {
    pub mode: RecommendationMode,
    pub personalization_enabled: bool,
    pub has_profile_interests: bool,
    pub items: Vec<ScoredEvent>,
}

/// Canonicalize a single tag into an empty-filtered slug if valid (`tags.rs`).
#[must_use]
pub fn normalize_tag_key(raw: &str) -> Option<String> {
    normalize_topic_tag(raw).ok().flatten()
}

fn collect_normalized_tag_set<'a, I>(tags: I) -> HashSet<String>
where
    I: IntoIterator<Item = &'a String>,
{
    tags.into_iter()
        .filter_map(|raw| normalize_tag_key(raw))
        .collect()
}

fn ordered_candidate_tags(candidate: &CandidateEvent) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in candidate
        .event_topic_tags
        .iter()
        .chain(candidate.approved_session_tags.iter())
    {
        if let Some(tag) = normalize_tag_key(raw) {
            if seen.insert(tag.clone()) {
                out.push(tag);
            }
        }
    }
    out
}

#[must_use]
pub fn is_registration_open(candidate: &CandidateEvent, now: DateTime<Utc>) -> bool {
    if candidate.status != "published" {
        return false;
    }
    let opens_ok = candidate
        .registration_opens_at
        .is_none_or(|opens| now >= opens);
    let closes_at = candidate
        .registration_closes_at
        .unwrap_or(candidate.starts_at);
    opens_ok && now < closes_at
}

#[must_use]
pub fn is_cfp_open(candidate: &CandidateEvent, now: DateTime<Utc>) -> bool {
    if candidate.status != "published" || !candidate.speaker_applications_enabled {
        return false;
    }
    let closes_at = candidate
        .speaker_application_closes_at
        .unwrap_or(candidate.starts_at);
    now < closes_at
}

#[must_use]
pub fn is_seat_scarce(candidate: &CandidateEvent, now: DateTime<Utc>) -> bool {
    if !is_registration_open(candidate, now) || candidate.capacity <= 0 {
        return false;
    }
    let remaining = candidate
        .capacity
        .saturating_sub(candidate.registered_count);
    if remaining <= 0 {
        return false;
    }
    remaining <= 10 || i64::from(remaining) * 100 <= i64::from(candidate.capacity) * 15
}

/// Candidate eligibility filter (`P4-F06` section 3.1).
#[must_use]
pub fn is_eligible_candidate(
    candidate: &CandidateEvent,
    viewer: Option<&ViewerSignals>,
    now: DateTime<Utc>,
    exclude_full: bool,
) -> bool {
    if candidate.status != "published" || candidate.ends_at <= now {
        return false;
    }
    if candidate.viewer_is_active_participant || candidate.viewer_is_restricted {
        return false;
    }
    let reg_open = is_registration_open(candidate, now);
    let cfp_open = is_cfp_open(candidate, now);
    let is_full = candidate.registered_count >= candidate.capacity;
    let speaker_eligible =
        viewer.is_some_and(|v| v.personalization_enabled && v.is_speaker_eligible);

    let can_attendee_register = reg_open && (!exclude_full || !is_full);
    let can_apply_cfp = cfp_open && (!exclude_full || !is_full || speaker_eligible);

    can_attendee_register || can_apply_cfp
}

const fn reason_priority(kind: RecommendationReasonKind) -> u8 {
    match kind {
        RecommendationReasonKind::FollowedSeries => 0,
        RecommendationReasonKind::TopicVoted => 1,
        RecommendationReasonKind::FollowedTopic => 2,
        RecommendationReasonKind::ProfileInterest => 3,
        RecommendationReasonKind::PastAttendance => 4,
        RecommendationReasonKind::CfpSpeakerMatch => 5,
        RecommendationReasonKind::UpcomingSoon => 6,
        RecommendationReasonKind::SeatsLimited => 7,
        RecommendationReasonKind::PopularFallback => 8,
    }
}

fn select_top_reasons(
    mut raw: Vec<(i32, RecommendationReasonKind, String)>,
) -> Vec<RecommendationReasonView> {
    raw.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| reason_priority(a.1).cmp(&reason_priority(b.1)))
    });
    let mut seen_kinds = HashSet::new();
    let mut out = Vec::with_capacity(MAX_REASONS_PER_ITEM);
    for (_weight, kind, label) in raw {
        if seen_kinds.insert(kind) {
            out.push(RecommendationReasonView { kind, label });
            if out.len() >= MAX_REASONS_PER_ITEM {
                break;
            }
        }
    }
    out
}

fn upcoming_urgency_bonus(candidate: &CandidateEvent, now: DateTime<Utc>) -> i32 {
    let delta = candidate.starts_at - now;
    if delta <= Duration::zero() {
        return 0;
    }
    if delta <= Duration::days(7) {
        WEIGHT_S7_WITHIN_7D
    } else if delta <= Duration::days(14) {
        WEIGHT_S7_WITHIN_14D
    } else if delta <= Duration::days(30) {
        WEIGHT_S7_WITHIN_30D
    } else {
        0
    }
}

struct PreparedSignals {
    followed_series_ids: HashSet<i64>,
    followed_tags: HashSet<String>,
    profile_tags: HashSet<String>,
    past_series_ids: HashSet<i64>,
    past_tags: HashSet<String>,
    voted_topic_ids: HashSet<i64>,
    voted_tags: HashSet<String>,
    is_speaker_eligible: bool,
    speaker_focus_tags: HashSet<String>,
}

impl PreparedSignals {
    fn from_viewer(signals: &ViewerSignals) -> Self {
        Self {
            followed_series_ids: signals.followed_series_ids.clone(),
            followed_tags: collect_normalized_tag_set(&signals.followed_topic_tags),
            profile_tags: collect_normalized_tag_set(&signals.profile_interest_tags),
            past_series_ids: signals.past_attended_series_ids.clone(),
            past_tags: collect_normalized_tag_set(&signals.past_attended_topic_tags),
            voted_topic_ids: signals.voted_or_requested_topic_ids.clone(),
            voted_tags: collect_normalized_tag_set(&signals.voted_or_requested_topic_tags),
            is_speaker_eligible: signals.is_speaker_eligible,
            speaker_focus_tags: collect_normalized_tag_set(&signals.speaker_focus_tags),
        }
    }
}

fn score_personalized_candidate(
    candidate: &CandidateEvent,
    signals: &PreparedSignals,
    now: DateTime<Utc>,
) -> Option<ScoredEvent> {
    let candidate_tags = ordered_candidate_tags(candidate);
    let mut raw_reasons: Vec<(i32, RecommendationReasonKind, String)> = Vec::new();

    // S1: Followed event series (+55)
    let mut s1_score = 0;
    if let Some(sid) = candidate.series_id {
        if signals.followed_series_ids.contains(&sid) {
            s1_score = WEIGHT_S1_FOLLOWED_SERIES;
            let label = match candidate.series_title.as_deref() {
                Some(title) if !title.trim().is_empty() => {
                    format!("Matches series you follow: {}", title.trim())
                }
                _ => "Matches a series you follow".to_string(),
            };
            raw_reasons.push((s1_score, RecommendationReasonKind::FollowedSeries, label));
        }
    }

    // S2: Followed topic tags (+35 per matched tag, cap 70)
    let matched_s2: Vec<&String> = candidate_tags
        .iter()
        .filter(|tag| signals.followed_tags.contains(*tag))
        .collect();
    let s2_count = i32::try_from(matched_s2.len()).unwrap_or(i32::MAX);
    let s2_score = (s2_count.saturating_mul(WEIGHT_S2_PER_TAG)).min(CAP_S2_FOLLOWED_TOPIC);
    if s2_score > 0 {
        raw_reasons.push((
            s2_score,
            RecommendationReasonKind::FollowedTopic,
            format!("Topic you follow: {}", matched_s2[0]),
        ));
    }

    // S3: Explicit profile interests (+30 per matched tag, cap 90)
    let mut s3_matched_keys = HashSet::new();
    let mut first_s3_tag: Option<&String> = None;
    for tag in &candidate_tags {
        if signals.profile_tags.contains(tag) {
            s3_matched_keys.insert(tag.clone());
            if first_s3_tag.is_none() {
                first_s3_tag = Some(tag);
            }
        }
    }
    let s3_count = i32::try_from(s3_matched_keys.len()).unwrap_or(i32::MAX);
    let s3_score = (s3_count.saturating_mul(WEIGHT_S3_PER_TAG)).min(CAP_S3_PROFILE_INTEREST);
    if let Some(first_tag) = first_s3_tag {
        if s3_score > 0 {
            raw_reasons.push((
                s3_score,
                RecommendationReasonKind::ProfileInterest,
                format!("Matches your interest: {first_tag}"),
            ));
        }
    }

    // S4: Past attended/checked-in history (last 24 months, cap 50)
    let s4_series_match = candidate
        .series_id
        .is_some_and(|sid| signals.past_series_ids.contains(&sid));
    let mut s4_tag_points = 0_i32;
    for tag in &candidate_tags {
        if signals.past_tags.contains(tag) {
            let weight = if s3_matched_keys.contains(tag) {
                WEIGHT_S4_TAG_OVERLAP_S3
            } else {
                WEIGHT_S4_TAG_DISTINCT
            };
            s4_tag_points = s4_tag_points.saturating_add(weight);
        }
    }
    let s4_series_points = if s4_series_match {
        WEIGHT_S4_SAME_SERIES
    } else {
        0
    };
    let s4_score = s4_series_points
        .saturating_add(s4_tag_points)
        .min(CAP_S4_PAST_ATTENDANCE);
    if s4_score > 0 {
        let label = if s4_series_match && s1_score == 0 {
            match candidate.series_title.as_deref() {
                Some(title) if !title.trim().is_empty() => {
                    format!("Another session in {}", title.trim())
                }
                _ => "Similar to events you attended".to_string(),
            }
        } else {
            "Similar to events you attended".to_string()
        };
        raw_reasons.push((s4_score, RecommendationReasonKind::PastAttendance, label));
    }

    // S5: Topic Bank vote / request (last 18 months, +45 direct or +20/tag cap 40)
    let s5_direct = candidate
        .linked_topic_request_ids
        .iter()
        .any(|id| signals.voted_topic_ids.contains(id));
    let s5_tag_matches = candidate_tags
        .iter()
        .filter(|tag| signals.voted_tags.contains(*tag))
        .count();
    let s5_tag_points = i32::try_from(s5_tag_matches)
        .unwrap_or(i32::MAX)
        .saturating_mul(WEIGHT_S5_PER_TAG)
        .min(CAP_S5_TAG_ONLY);
    let s5_score = if s5_direct {
        WEIGHT_S5_DIRECT_TOPIC
    } else {
        s5_tag_points
    };
    if s5_score > 0 {
        raw_reasons.push((
            s5_score,
            RecommendationReasonKind::TopicVoted,
            "Includes a topic you voted for".to_string(),
        ));
    }

    // S6: Speaker CFP match (open CFP & speaker-eligible, +18/match cap 36)
    let mut s6_score = 0;
    if is_cfp_open(candidate, now) && signals.is_speaker_eligible {
        let focus_matches = candidate_tags
            .iter()
            .filter(|tag| signals.speaker_focus_tags.contains(*tag))
            .count();
        if focus_matches > 0 {
            let match_count = i32::try_from(focus_matches).unwrap_or(i32::MAX);
            s6_score = match_count
                .saturating_mul(WEIGHT_S6_PER_MATCH)
                .min(CAP_S6_CFP_MATCH);
            raw_reasons.push((
                s6_score,
                RecommendationReasonKind::CfpSpeakerMatch,
                "Call for speakers matches your focus".to_string(),
            ));
        } else if signals.speaker_focus_tags.is_empty() {
            s6_score = WEIGHT_S6_PER_MATCH;
            raw_reasons.push((
                s6_score,
                RecommendationReasonKind::CfpSpeakerMatch,
                "Open call for speakers matches your profile".to_string(),
            ));
        }
    }

    let affinity_score = s1_score
        .saturating_add(s2_score)
        .saturating_add(s3_score)
        .saturating_add(s4_score)
        .saturating_add(s5_score)
        .saturating_add(s6_score);

    // M2 affinity gate: non-affinity events cannot enter personalized mode solely via S7/S8.
    if affinity_score <= 0 {
        return None;
    }

    // S7: Upcoming urgency
    let s7_score = upcoming_urgency_bonus(candidate, now);
    if s7_score > 0 {
        raw_reasons.push((
            s7_score,
            RecommendationReasonKind::UpcomingSoon,
            "Happening soon".to_string(),
        ));
    }

    // S8: Seat scarcity
    let s8_score = if is_seat_scarce(candidate, now) {
        WEIGHT_S8_SCARCE_SEATS
    } else {
        0
    };
    if s8_score > 0 {
        raw_reasons.push((
            s8_score,
            RecommendationReasonKind::SeatsLimited,
            "Limited seats left".to_string(),
        ));
    }

    // M1: Attenuate events where attendee seats are unavailable unless matched for speaker CFP.
    let reg_open = is_registration_open(candidate, now);
    let has_seats = candidate.registered_count < candidate.capacity;
    let m1_penalty = if (!reg_open || !has_seats) && s6_score == 0 {
        PENALTY_M1_CFP_ONLY_NON_SPEAKER
    } else {
        0
    };

    // M2 tie-lift from historical series popularity (0..=10).
    let m2_series_lift = (candidate.series_popularity_bonus / 2).clamp(0, CAP_M2_SERIES_POPULARITY);

    let total_score = affinity_score
        .saturating_add(s7_score)
        .saturating_add(s8_score)
        .saturating_add(m1_penalty)
        .saturating_add(m2_series_lift)
        .max(1);

    Some(ScoredEvent {
        event_id: candidate.event_id,
        score: total_score,
        reasons: select_top_reasons(raw_reasons),
    })
}

fn score_popular_fallback_candidate(candidate: &CandidateEvent, now: DateTime<Utc>) -> ScoredEvent {
    let reg_component = candidate.registered_count.clamp(0, 100).saturating_mul(2);
    let series_component = candidate.series_popularity_bonus.clamp(0, 20);
    let urgency = upcoming_urgency_bonus(candidate, now);
    let urgency_component = match urgency {
        WEIGHT_S7_WITHIN_7D => 20,
        WEIGHT_S7_WITHIN_14D => 12,
        WEIGHT_S7_WITHIN_30D => 6,
        _ => 0,
    };

    let mut raw_reasons = vec![(
        reg_component.saturating_add(series_component).max(1),
        RecommendationReasonKind::PopularFallback,
        "Popular in the community".to_string(),
    )];
    if urgency == WEIGHT_S7_WITHIN_7D {
        raw_reasons.push((
            urgency_component,
            RecommendationReasonKind::UpcomingSoon,
            "Happening soon".to_string(),
        ));
    }
    if is_seat_scarce(candidate, now) {
        raw_reasons.push((
            WEIGHT_S8_SCARCE_SEATS,
            RecommendationReasonKind::SeatsLimited,
            "Limited seats left".to_string(),
        ));
    }

    ScoredEvent {
        event_id: candidate.event_id,
        score: reg_component
            .saturating_add(series_component)
            .saturating_add(urgency_component),
        reasons: select_top_reasons(raw_reasons),
    }
}

fn sort_candidates_by_score(items: &mut [(&CandidateEvent, ScoredEvent)]) {
    items.sort_by(|(ca, sa), (cb, sb)| {
        sb.score
            .cmp(&sa.score)
            .then_with(|| ca.starts_at.cmp(&cb.starts_at))
            .then_with(|| cb.registered_count.cmp(&ca.registered_count))
            .then_with(|| ca.pid.cmp(&cb.pid))
    });
}

/// Filter, deterministically score, tie-break, and select top-`limit` recommendations (`P4-F06`).
#[must_use]
pub fn score_candidates(
    candidates: &[CandidateEvent],
    viewer: Option<&ViewerSignals>,
    now: DateTime<Utc>,
    limit: usize,
    exclude_full: bool,
) -> ScoredRecommendations {
    let eligible: Vec<&CandidateEvent> = candidates
        .iter()
        .filter(|candidate| is_eligible_candidate(candidate, viewer, now, exclude_full))
        .collect();

    if let Some(signals) = viewer {
        if !signals.personalization_enabled {
            let mut chronological = eligible;
            chronological.sort_by(|a, b| {
                a.starts_at
                    .cmp(&b.starts_at)
                    .then_with(|| a.pid.cmp(&b.pid))
            });
            let items = chronological
                .into_iter()
                .take(limit)
                .map(|c| ScoredEvent {
                    event_id: c.event_id,
                    score: 0,
                    reasons: Vec::new(),
                })
                .collect();
            return ScoredRecommendations {
                mode: RecommendationMode::OptedOut,
                personalization_enabled: false,
                has_profile_interests: false,
                items,
            };
        }

        let has_profile_interests = signals
            .profile_interest_tags
            .iter()
            .any(|raw| normalize_tag_key(raw).is_some());
        let prepared = PreparedSignals::from_viewer(signals);

        let mut personalized_hits: Vec<(&CandidateEvent, ScoredEvent)> = Vec::new();
        let mut unpersonalized_pool: Vec<(&CandidateEvent, ScoredEvent)> = Vec::new();

        for candidate in &eligible {
            if let Some(scored) = score_personalized_candidate(candidate, &prepared, now) {
                personalized_hits.push((candidate, scored));
            } else {
                let fallback = score_popular_fallback_candidate(candidate, now);
                unpersonalized_pool.push((candidate, fallback));
            }
        }

        if !personalized_hits.is_empty() {
            sort_candidates_by_score(&mut personalized_hits);
            sort_candidates_by_score(&mut unpersonalized_pool);

            let mut items: Vec<ScoredEvent> = personalized_hits
                .into_iter()
                .take(limit)
                .map(|(_c, scored)| scored)
                .collect();
            if items.len() < limit {
                let remaining = limit - items.len();
                items.extend(
                    unpersonalized_pool
                        .into_iter()
                        .take(remaining)
                        .map(|(_c, scored)| scored),
                );
            }

            return ScoredRecommendations {
                mode: RecommendationMode::Personalized,
                personalization_enabled: true,
                has_profile_interests,
                items,
            };
        }

        sort_candidates_by_score(&mut unpersonalized_pool);
        return ScoredRecommendations {
            mode: RecommendationMode::PopularFallback,
            personalization_enabled: true,
            has_profile_interests,
            items: unpersonalized_pool
                .into_iter()
                .take(limit)
                .map(|(_c, scored)| scored)
                .collect(),
        };
    }

    let mut fallback_items: Vec<(&CandidateEvent, ScoredEvent)> = eligible
        .into_iter()
        .map(|candidate| (candidate, score_popular_fallback_candidate(candidate, now)))
        .collect();
    sort_candidates_by_score(&mut fallback_items);

    ScoredRecommendations {
        mode: RecommendationMode::PopularFallback,
        personalization_enabled: true,
        has_profile_interests: false,
        items: fallback_items
            .into_iter()
            .take(limit)
            .map(|(_c, scored)| scored)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn base_candidate(event_id: i64, pid_suffix: u128, days_ahead: i64) -> CandidateEvent {
        let now = fixed_now();
        let starts_at = now + Duration::days(days_ahead);
        CandidateEvent {
            event_id,
            pid: Uuid::from_u128(pid_suffix),
            title: format!("Event {event_id}"),
            starts_at,
            ends_at: starts_at + Duration::hours(2),
            status: "published".to_string(),
            registration_opens_at: None,
            registration_closes_at: None,
            speaker_applications_enabled: false,
            speaker_application_closes_at: None,
            capacity: 100,
            registered_count: 10,
            series_id: None,
            series_title: None,
            series_popularity_bonus: 0,
            event_topic_tags: Vec::new(),
            approved_session_tags: Vec::new(),
            linked_topic_request_ids: Vec::new(),
            viewer_is_active_participant: false,
            viewer_is_restricted: false,
        }
    }

    fn personalized_viewer() -> ViewerSignals {
        ViewerSignals {
            personalization_enabled: true,
            ..ViewerSignals::default()
        }
    }

    #[test]
    fn eligibility_filters_draft_past_active_restricted_and_full_events() {
        let now = fixed_now();
        let mut draft = base_candidate(1, 1, 5);
        draft.status = "draft".to_string();

        let mut past = base_candidate(2, 2, -2);
        past.ends_at = now - Duration::minutes(1);

        let mut active = base_candidate(3, 3, 5);
        active.viewer_is_active_participant = true;

        let mut restricted = base_candidate(4, 4, 5);
        restricted.viewer_is_restricted = true;

        let mut full = base_candidate(5, 5, 5);
        full.registered_count = 100;

        let valid = base_candidate(6, 6, 5);
        let viewer = personalized_viewer();
        let candidates = vec![draft, past, active, restricted, full.clone(), valid.clone()];

        let out = score_candidates(&candidates, Some(&viewer), now, 6, true);
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0].event_id, valid.event_id);

        let with_full = score_candidates(&candidates, Some(&viewer), now, 6, false);
        assert_eq!(with_full.items.len(), 2);
        assert!(with_full.items.iter().any(|i| i.event_id == full.event_id));
    }

    #[test]
    fn cfp_only_full_event_allowed_only_for_speaker_eligible_viewer() {
        let now = fixed_now();
        let mut cfp_full = base_candidate(10, 10, 10);
        cfp_full.registered_count = cfp_full.capacity;
        cfp_full.speaker_applications_enabled = true;
        cfp_full.event_topic_tags = vec!["serverless".to_string()];

        let non_speaker = personalized_viewer();
        let res_non_speaker =
            score_candidates(&[cfp_full.clone()], Some(&non_speaker), now, 6, true);
        assert!(res_non_speaker.items.is_empty());

        let mut speaker = personalized_viewer();
        speaker.is_speaker_eligible = true;
        speaker.speaker_focus_tags = vec!["serverless".to_string()];
        let res_speaker = score_candidates(&[cfp_full], Some(&speaker), now, 6, true);
        assert_eq!(res_speaker.mode, RecommendationMode::Personalized);
        assert_eq!(res_speaker.items.len(), 1);
        assert_eq!(res_speaker.items[0].score, 38); // S6 (+18) + S7 (+20 within 14d) + M1(0 for S6)
        assert_eq!(
            res_speaker.items[0].reasons[0].kind,
            RecommendationReasonKind::UpcomingSoon
        );
    }

    #[test]
    fn weights_and_caps_enforce_s1_through_s8_and_s3_s4_overlap() {
        let now = fixed_now();
        let mut viewer = personalized_viewer();
        viewer.followed_series_ids.insert(7);
        viewer.followed_topic_tags =
            vec!["serverless".into(), "containers".into(), "databases".into()]; // cap 70
        viewer.profile_interest_tags = vec![
            "serverless".into(),
            "security".into(),
            "devops".into(),
            "observability".into(),
        ]; // cap 90
        viewer.past_attended_series_ids.insert(7);
        viewer.past_attended_topic_tags = vec!["serverless".into(), "networking".into()];
        viewer.voted_or_requested_topic_ids.insert(99);
        viewer.is_speaker_eligible = true;
        viewer.speaker_focus_tags = vec!["serverless".into(), "security".into(), "devops".into()];

        let mut heavy = base_candidate(1, 1, 5); // within 7d -> S7 = +30
        heavy.series_id = Some(7);
        heavy.series_title = Some("Monthly Cloud".to_string());
        heavy.capacity = 50;
        heavy.registered_count = 45; // seats_remaining = 5 -> S8 = +12
        heavy.speaker_applications_enabled = true; // CFP open
        heavy.series_popularity_bonus = 20; // M2 = +10
        heavy.event_topic_tags = vec![
            "serverless".into(),
            "containers".into(),
            "databases".into(),
            "security".into(),
            "devops".into(),
        ];
        heavy.approved_session_tags = vec![
            "observability".into(),
            "networking".into(),
            "serverless".into(), // duplicate with event tag must not double-count
        ];
        heavy.linked_topic_request_ids = vec![99];

        let prepared = PreparedSignals::from_viewer(&viewer);
        let scored = score_personalized_candidate(&heavy, &prepared, now).expect("affinity > 0");
        // S1: 55
        // S2: min(3 * 35, 70) = 70
        // S3: min(4 * 30, 90) = 90
        // S4: series (25) + serverless overlap S3 (10) + networking distinct (25) = 60 -> capped at 50
        // S5: direct (45)
        // S6: min(3 * 18, 36) = 36
        // S7: 30 (5 days <= 7 days)
        // S8: 12 (5 remaining)
        // M2: 20 / 2 = 10
        // Total = 55 + 70 + 90 + 50 + 45 + 36 + 30 + 12 + 10 = 398
        assert_eq!(scored.score, 398);
        assert_eq!(scored.reasons.len(), 3);
        let kinds: HashSet<_> = scored.reasons.iter().map(|r| r.kind).collect();
        assert_eq!(kinds.len(), 3);
        assert_eq!(
            scored.reasons[0].kind,
            RecommendationReasonKind::ProfileInterest
        );
        assert_eq!(
            scored.reasons[1].kind,
            RecommendationReasonKind::FollowedTopic
        );
        assert_eq!(
            scored.reasons[2].kind,
            RecommendationReasonKind::FollowedSeries
        );
    }

    #[test]
    fn tie_breaker_uses_score_then_starts_at_then_registered_then_pid() {
        let now = fixed_now();
        let mut viewer = personalized_viewer();
        viewer.profile_interest_tags = vec!["serverless".to_string()];

        let mut e_later = base_candidate(1, 1, 10);
        e_later.event_topic_tags = vec!["serverless".into()];
        e_later.registered_count = 80;

        let mut e_earlier_low_reg = base_candidate(2, 2, 5);
        e_earlier_low_reg.event_topic_tags = vec!["serverless".into()];
        e_earlier_low_reg.registered_count = 20;

        let mut e_earlier_high_reg = base_candidate(3, 9, 5);
        e_earlier_high_reg.event_topic_tags = vec!["serverless".into()];
        e_earlier_high_reg.registered_count = 50;

        let mut e_pid_tie_winner = base_candidate(4, 1, 5);
        e_pid_tie_winner.event_topic_tags = vec!["serverless".into()];
        e_pid_tie_winner.registered_count = 50;

        // Note: e_later is within 14d (S7=+20, total=50); others within 7d (S7=+30, total=60).
        let out = score_candidates(
            &[
                e_later,
                e_earlier_low_reg,
                e_earlier_high_reg,
                e_pid_tie_winner,
            ],
            Some(&viewer),
            now,
            6,
            true,
        );
        let ordered_ids: Vec<i64> = out.items.iter().map(|i| i.event_id).collect();
        assert_eq!(ordered_ids, vec![4, 3, 2, 1]);
    }

    #[test]
    fn cold_start_and_guest_use_popular_fallback_mode() {
        let now = fixed_now();
        let mut low = base_candidate(1, 1, 20);
        low.registered_count = 5;

        let mut popular = base_candidate(2, 2, 20);
        popular.registered_count = 60;
        popular.series_popularity_bonus = 15;

        let guest_out = score_candidates(&[low.clone(), popular.clone()], None, now, 6, true);
        assert_eq!(guest_out.mode, RecommendationMode::PopularFallback);
        assert!(guest_out.personalization_enabled);
        assert!(!guest_out.has_profile_interests);
        assert_eq!(guest_out.items[0].event_id, 2);
        assert_eq!(
            guest_out.items[0].reasons[0].kind,
            RecommendationReasonKind::PopularFallback
        );

        let cold_viewer = personalized_viewer();
        let cold_out = score_candidates(&[low, popular], Some(&cold_viewer), now, 6, true);
        assert_eq!(cold_out.mode, RecommendationMode::PopularFallback);
        assert!(!cold_out.has_profile_interests);
        assert_eq!(cold_out.items[0].event_id, 2);
    }

    #[test]
    fn partial_personalized_hits_backfill_from_popular_pool() {
        let now = fixed_now();
        let mut viewer = personalized_viewer();
        viewer.profile_interest_tags = vec!["rust".to_string()];

        let mut matched = base_candidate(1, 1, 25);
        matched.event_topic_tags = vec!["rust".into()];

        let mut other = base_candidate(2, 2, 20);
        other.event_topic_tags = vec!["security".into()];
        other.registered_count = 40;

        let out = score_candidates(&[other, matched], Some(&viewer), now, 6, true);
        assert_eq!(out.mode, RecommendationMode::Personalized);
        assert!(out.has_profile_interests);
        assert_eq!(out.items.len(), 2);
        assert_eq!(out.items[0].event_id, 1);
        assert_eq!(
            out.items[0].reasons[0].kind,
            RecommendationReasonKind::ProfileInterest
        );
        assert_eq!(out.items[1].event_id, 2);
        assert_eq!(
            out.items[1].reasons[0].kind,
            RecommendationReasonKind::PopularFallback
        );
    }

    #[test]
    fn opted_out_returns_chronological_with_empty_reasons() {
        let now = fixed_now();
        let mut viewer = ViewerSignals {
            personalization_enabled: false,
            profile_interest_tags: vec!["serverless".to_string()],
            ..ViewerSignals::default()
        };
        viewer.followed_series_ids.insert(1);

        let mut far_popular = base_candidate(1, 1, 30);
        far_popular.series_id = Some(1);
        far_popular.registered_count = 90;

        let mut soon = base_candidate(2, 2, 3);
        soon.registered_count = 2;

        let out = score_candidates(&[far_popular, soon], Some(&viewer), now, 6, true);
        assert_eq!(out.mode, RecommendationMode::OptedOut);
        assert!(!out.personalization_enabled);
        assert!(!out.has_profile_interests);
        assert_eq!(out.items.len(), 2);
        assert_eq!(out.items[0].event_id, 2);
        assert!(out.items[0].reasons.is_empty());
        assert_eq!(out.items[1].event_id, 1);
        assert!(out.items[1].reasons.is_empty());
    }
}
