//! Pure attribution sanitization and deterministic precedence resolution (`P2-F05`).
//!
//! Resolution order (authoritative server-side):
//! 1. `referral_code` — matches an active code for the target event or community-wide (`event_id IS NULL`)
//! 2. `utm` — sanitized non-empty `utm_source`
//! 3. `self_reported` — valid controlled `self_reported_source` enum option
//! 4. `direct_organic` — fallback with `source_key = "direct"`
//!
//! Secondary context (`utm_*` and `self_reported_source`) is preserved on the resolved output even
//! when a higher-precedence channel wins `source_channel` and `source_key`.

use serde::{Deserialize, Serialize};

pub const REF_CODE_MIN_LEN: usize = 2;
pub const REF_CODE_MAX_LEN: usize = 40;
pub const UTM_SOURCE_MAX_LEN: usize = 64;
pub const UTM_MEDIUM_MAX_LEN: usize = 64;
pub const UTM_CAMPAIGN_MAX_LEN: usize = 80;
pub const UTM_CONTENT_MAX_LEN: usize = 80;
pub const LABEL_MIN_LEN: usize = 2;
pub const LABEL_MAX_LEN: usize = 120;
pub const DIRECT_SOURCE_KEY: &str = "direct";

/// Resolved primary acquisition channel (`event_attributions.source_channel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceChannel {
    ReferralCode,
    Utm,
    SelfReported,
    DirectOrganic,
}

impl SourceChannel {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReferralCode => "referral_code",
            Self::Utm => "utm",
            Self::SelfReported => "self_reported",
            Self::DirectOrganic => "direct_organic",
        }
    }

    #[must_use]
    pub fn from_db(raw: &str) -> Option<Self> {
        match raw {
            "referral_code" => Some(Self::ReferralCode),
            "utm" => Some(Self::Utm),
            "self_reported" => Some(Self::SelfReported),
            "direct_organic" => Some(Self::DirectOrganic),
            _ => None,
        }
    }
}

/// Partner / ambassador grouping facet (`referral_codes.partner_category`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartnerCategory {
    Ambassador,
    Speaker,
    University,
    CommunityPartner,
    Sponsor,
    SocialCampaign,
    Other,
}

impl PartnerCategory {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ambassador => "ambassador",
            Self::Speaker => "speaker",
            Self::University => "university",
            Self::CommunityPartner => "community_partner",
            Self::Sponsor => "sponsor",
            Self::SocialCampaign => "social_campaign",
            Self::Other => "other",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ambassador" => Some(Self::Ambassador),
            "speaker" => Some(Self::Speaker),
            "university" => Some(Self::University),
            "community_partner" => Some(Self::CommunityPartner),
            "sponsor" => Some(Self::Sponsor),
            "social_campaign" => Some(Self::SocialCampaign),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Controlled self-reported discovery source (`event_attributions.self_reported_source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfReportedSource {
    FacebookGroup,
    Linkedin,
    FriendColleague,
    UniversityClub,
    CompanyInternal,
    AwsCommunitySite,
    SearchEngine,
    PreviousEvent,
    Other,
}

impl SelfReportedSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FacebookGroup => "facebook_group",
            Self::Linkedin => "linkedin",
            Self::FriendColleague => "friend_colleague",
            Self::UniversityClub => "university_club",
            Self::CompanyInternal => "company_internal",
            Self::AwsCommunitySite => "aws_community_site",
            Self::SearchEngine => "search_engine",
            Self::PreviousEvent => "previous_event",
            Self::Other => "other",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "facebook_group" => Some(Self::FacebookGroup),
            "linkedin" => Some(Self::Linkedin),
            "friend_colleague" => Some(Self::FriendColleague),
            "university_club" => Some(Self::UniversityClub),
            "company_internal" => Some(Self::CompanyInternal),
            "aws_community_site" => Some(Self::AwsCommunitySite),
            "search_engine" => Some(Self::SearchEngine),
            "previous_event" => Some(Self::PreviousEvent),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// Verified active referral code candidate matched for an event (or globally).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveReferralCodeMatch {
    pub id: i64,
    pub code: String,
}

/// Sanitized attribution inputs supplied alongside a registration request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawAttributionSignals<'a> {
    pub matched_referral_code: Option<ActiveReferralCodeMatch>,
    pub utm_source: Option<&'a str>,
    pub utm_medium: Option<&'a str>,
    pub utm_campaign: Option<&'a str>,
    pub utm_content: Option<&'a str>,
    pub self_reported_source: Option<&'a str>,
}

/// Server-resolved attribution row ready for persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAttribution {
    pub source_channel: SourceChannel,
    pub source_key: String,
    pub referral_code_id: Option<i64>,
    pub utm_source: Option<String>,
    pub utm_medium: Option<String>,
    pub utm_campaign: Option<String>,
    pub utm_content: Option<String>,
    pub self_reported_source: Option<SelfReportedSource>,
}

/// Sanitize a free-form campaign token (`utm_*`) by lowercasing ASCII, stripping all characters
/// outside `[a-z0-9._-]`, requiring at least one ASCII alphanumeric character, and truncating to
/// `max_len`.
#[must_use]
pub fn sanitize_token(raw: Option<&str>, max_len: usize) -> Option<String> {
    let raw = raw?.trim();
    if raw.is_empty() || max_len == 0 {
        return None;
    }

    let cleaned: String = raw
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
        .take(max_len)
        .collect();

    if cleaned.is_empty() || !cleaned.chars().any(|c| c.is_ascii_alphanumeric()) {
        return None;
    }

    Some(cleaned)
}

/// Canonicalize a candidate `?ref=` query parameter defensively for lookup without rejecting
/// malformed inputs (`^[a-z0-9][a-z0-9_-]{1,39}$`).
#[must_use]
pub fn canonicalize_ref_code(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }

    let cleaned: String = raw
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
        .take(REF_CODE_MAX_LEN)
        .collect();

    if is_valid_ref_code_slug(&cleaned) {
        Some(cleaned)
    } else {
        None
    }
}

/// Return whether a string strictly obeys the canonical code format `^[a-z0-9][a-z0-9_-]{1,39}$`.
#[must_use]
pub fn is_valid_ref_code_slug(candidate: &str) -> bool {
    let bytes = candidate.as_bytes();
    if !(REF_CODE_MIN_LEN..=REF_CODE_MAX_LEN).contains(&bytes.len()) {
        return false;
    }
    let Some((&first, rest)) = bytes.split_first() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    rest.iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

/// Deterministically resolve an applicant's discovery/referral attribution.
///
/// Precedence: `referral_code > utm > self_reported > direct_organic`.
/// Secondary `utm_*` and `self_reported_source` values are preserved regardless of winner.
#[must_use]
pub fn resolve_attribution(signals: RawAttributionSignals<'_>) -> ResolvedAttribution {
    let utm_source = sanitize_token(signals.utm_source, UTM_SOURCE_MAX_LEN);
    let utm_medium = sanitize_token(signals.utm_medium, UTM_MEDIUM_MAX_LEN);
    let utm_campaign = sanitize_token(signals.utm_campaign, UTM_CAMPAIGN_MAX_LEN);
    let utm_content = sanitize_token(signals.utm_content, UTM_CONTENT_MAX_LEN);
    let self_reported_source = signals
        .self_reported_source
        .and_then(SelfReportedSource::parse);

    if let Some(matched) = signals.matched_referral_code {
        return ResolvedAttribution {
            source_channel: SourceChannel::ReferralCode,
            source_key: matched.code,
            referral_code_id: Some(matched.id),
            utm_source,
            utm_medium,
            utm_campaign,
            utm_content,
            self_reported_source,
        };
    }

    if let Some(ref primary_utm) = utm_source {
        return ResolvedAttribution {
            source_channel: SourceChannel::Utm,
            source_key: primary_utm.clone(),
            referral_code_id: None,
            utm_source,
            utm_medium,
            utm_campaign,
            utm_content,
            self_reported_source,
        };
    }

    if let Some(reported) = self_reported_source {
        return ResolvedAttribution {
            source_channel: SourceChannel::SelfReported,
            source_key: reported.as_str().to_string(),
            referral_code_id: None,
            utm_source: None,
            utm_medium,
            utm_campaign,
            utm_content,
            self_reported_source: Some(reported),
        };
    }

    ResolvedAttribution {
        source_channel: SourceChannel::DirectOrganic,
        source_key: DIRECT_SOURCE_KEY.to_string(),
        referral_code_id: None,
        utm_source: None,
        utm_medium,
        utm_campaign,
        utm_content,
        self_reported_source: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_ref_code_beats_utm_and_self_reported_while_preserving_secondary_context() {
        let resolved = resolve_attribution(RawAttributionSignals {
            matched_referral_code: Some(ActiveReferralCodeMatch {
                id: 42,
                code: "dut-aws-club".to_string(),
            }),
            utm_source: Some("Facebook"),
            utm_medium: Some("Social"),
            utm_campaign: Some("Meetup_14"),
            utm_content: Some("HeroBanner"),
            self_reported_source: Some("university_club"),
        });

        assert_eq!(resolved.source_channel, SourceChannel::ReferralCode);
        assert_eq!(resolved.source_key, "dut-aws-club");
        assert_eq!(resolved.referral_code_id, Some(42));
        assert_eq!(resolved.utm_source.as_deref(), Some("facebook"));
        assert_eq!(resolved.utm_medium.as_deref(), Some("social"));
        assert_eq!(resolved.utm_campaign.as_deref(), Some("meetup_14"));
        assert_eq!(resolved.utm_content.as_deref(), Some("herobanner"));
        assert_eq!(
            resolved.self_reported_source,
            Some(SelfReportedSource::UniversityClub)
        );
    }

    #[test]
    fn unmatched_or_inactive_ref_falls_through_to_utm() {
        let resolved = resolve_attribution(RawAttributionSignals {
            matched_referral_code: None,
            utm_source: Some("LinkedIn"),
            utm_medium: Some("post"),
            utm_campaign: Some("q3-launch"),
            utm_content: None,
            self_reported_source: Some("linkedin"),
        });

        assert_eq!(resolved.source_channel, SourceChannel::Utm);
        assert_eq!(resolved.source_key, "linkedin");
        assert_eq!(resolved.referral_code_id, None);
        assert_eq!(resolved.utm_source.as_deref(), Some("linkedin"));
        assert_eq!(resolved.utm_campaign.as_deref(), Some("q3-launch"));
        assert_eq!(
            resolved.self_reported_source,
            Some(SelfReportedSource::Linkedin)
        );
    }

    #[test]
    fn valid_self_reported_wins_when_no_ref_or_utm_source() {
        let resolved = resolve_attribution(RawAttributionSignals {
            matched_referral_code: None,
            utm_source: None,
            utm_medium: Some("email"),
            utm_campaign: None,
            utm_content: None,
            self_reported_source: Some("FRIEND_COLLEAGUE"),
        });

        assert_eq!(resolved.source_channel, SourceChannel::SelfReported);
        assert_eq!(resolved.source_key, "friend_colleague");
        assert_eq!(resolved.referral_code_id, None);
        assert_eq!(resolved.utm_medium.as_deref(), Some("email"));
        assert_eq!(
            resolved.self_reported_source,
            Some(SelfReportedSource::FriendColleague)
        );
    }

    #[test]
    fn empty_or_invalid_inputs_resolve_to_direct_organic() {
        let resolved = resolve_attribution(RawAttributionSignals {
            matched_referral_code: None,
            utm_source: Some("   !!!   "),
            utm_medium: Some("---"),
            utm_campaign: Some(""),
            utm_content: None,
            self_reported_source: Some("not_a_real_choice"),
        });

        assert_eq!(resolved.source_channel, SourceChannel::DirectOrganic);
        assert_eq!(resolved.source_key, "direct");
        assert_eq!(resolved.referral_code_id, None);
        assert_eq!(resolved.utm_source, None);
        assert_eq!(resolved.utm_medium, None);
        assert_eq!(resolved.self_reported_source, None);
    }

    #[test]
    fn precedence_matrix_exhaustive_over_all_16_presence_combinations() {
        for has_ref in [false, true] {
            for has_utm in [false, true] {
                for has_self in [false, true] {
                    for has_secondary_utm in [false, true] {
                        let resolved = resolve_attribution(RawAttributionSignals {
                            matched_referral_code: has_ref.then(|| ActiveReferralCodeMatch {
                                id: 7,
                                code: "gdg-dn".to_string(),
                            }),
                            utm_source: has_utm.then_some("facebook"),
                            utm_medium: has_secondary_utm.then_some("social"),
                            utm_campaign: has_secondary_utm.then_some("spring"),
                            utm_content: None,
                            self_reported_source: has_self.then_some("facebook_group"),
                        });

                        let expected_channel = if has_ref {
                            SourceChannel::ReferralCode
                        } else if has_utm {
                            SourceChannel::Utm
                        } else if has_self {
                            SourceChannel::SelfReported
                        } else {
                            SourceChannel::DirectOrganic
                        };
                        assert_eq!(resolved.source_channel, expected_channel);
                        assert_eq!(
                            resolved.referral_code_id.is_some(),
                            expected_channel == SourceChannel::ReferralCode
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn sanitizer_strips_formula_xss_and_sql_injection_payloads() {
        let formula = sanitize_token(Some("=CMD|' /C calc'!A0"), UTM_SOURCE_MAX_LEN);
        assert_eq!(formula.as_deref(), Some("cmdccalca0"));
        assert!(!formula
            .as_deref()
            .unwrap_or_default()
            .contains(['=', '|', '\'', '<', '>', ';', ' ']));

        let xss = sanitize_token(Some("<script>alert('xss')</script>"), UTM_CAMPAIGN_MAX_LEN);
        assert_eq!(xss.as_deref(), Some("scriptalertxssscript"));

        let sql = sanitize_token(Some("'; DROP TABLE events;--"), UTM_CONTENT_MAX_LEN);
        assert_eq!(sql.as_deref(), Some("droptableevents--"));

        assert_eq!(
            canonicalize_ref_code(Some("  DUT_Club-2026! ")),
            Some("dut_club-2026".to_string())
        );
        assert_eq!(canonicalize_ref_code(Some("-bad-leading")), None);
        assert_eq!(canonicalize_ref_code(Some("a")), None);
        assert_eq!(
            sanitize_token(Some("a".repeat(100).as_str()), 64).map(|s| s.len()),
            Some(64)
        );
    }
}
