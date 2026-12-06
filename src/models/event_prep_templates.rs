//! Organizer Event Prep Checklist templates (`P3-F04`): shared categories, slug generation,
//! relative due-date offset calculation, and validation helpers.

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use ts_rs::TS;
use uuid::Uuid;

use crate::models::_entities::{event_prep_template_items, event_prep_templates};

impl sea_orm::ActiveModelBehavior for event_prep_templates::ActiveModel {}
impl sea_orm::ActiveModelBehavior for event_prep_template_items::ActiveModel {}

pub const MAX_PREP_TEMPLATE_ITEMS: usize = 100;
pub const MIN_DUE_OFFSET_DAYS: i16 = -180;
pub const MAX_DUE_OFFSET_DAYS: i16 = 60;
pub const MAX_PREP_DISPLAY_ORDER: i32 = 10_000;

/// Operational prep checklist categories (`P3-F04`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PrepCategory {
    Venue,
    Speakers,
    AvTech,
    CommsLogistics,
    EventDay,
    PostEvent,
}

impl PrepCategory {
    pub const ALL: [Self; 6] = [
        Self::Venue,
        Self::Speakers,
        Self::AvTech,
        Self::CommsLogistics,
        Self::EventDay,
        Self::PostEvent,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Venue => "venue",
            Self::Speakers => "speakers",
            Self::AvTech => "av_tech",
            Self::CommsLogistics => "comms_logistics",
            Self::EventDay => "event_day",
            Self::PostEvent => "post_event",
        }
    }
}

impl FromStr for PrepCategory {
    type Err = &'static str;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "venue" => Ok(Self::Venue),
            "speakers" => Ok(Self::Speakers),
            "av_tech" => Ok(Self::AvTech),
            "comms_logistics" => Ok(Self::CommsLogistics),
            "event_day" => Ok(Self::EventDay),
            "post_event" => Ok(Self::PostEvent),
            _ => Err("unknown prep category"),
        }
    }
}

/// Computes an event task's concrete `due_at` timestamp from `events.starts_at` and a template
/// item's relative `due_offset_days` (`-180..=60`).
#[must_use]
pub fn compute_due_at(
    starts_at: Option<DateTime<Utc>>,
    due_offset_days: Option<i16>,
) -> Option<DateTime<Utc>> {
    let base = starts_at?;
    let days = due_offset_days?;
    base.checked_add_signed(TimeDelta::days(i64::from(days)))
}

/// Builds a slug matching `ck_event_prep_templates_slug` (`^[a-z0-9][a-z0-9_-]{1,79}$`) from a
/// human template name and its `pid`, folding common Vietnamese/Latin diacritics and preventing
/// collisions even for duplicate names or non-ASCII names.
#[must_use]
pub fn make_template_slug(name: &str, pid: Uuid) -> String {
    let mut base = String::with_capacity(64);
    let mut prev_sep = false;

    for ch in name.chars() {
        let mapped = match ch {
            'á' | 'à' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ấ' | 'ầ'
            | 'ẩ' | 'ẫ' | 'ậ' | 'Á' | 'À' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ắ' | 'Ằ' | 'Ẳ' | 'Ẵ' | 'Ặ'
            | 'Â' | 'Ấ' | 'Ầ' | 'Ẩ' | 'Ẫ' | 'Ậ' => Some('a'),
            'đ' | 'Đ' => Some('d'),
            'é' | 'è' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' | 'É' | 'È' | 'Ẻ'
            | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ế' | 'Ề' | 'Ể' | 'Ễ' | 'Ệ' => Some('e'),
            'í' | 'ì' | 'ỉ' | 'ĩ' | 'ị' | 'Í' | 'Ì' | 'Ỉ' | 'Ĩ' | 'Ị' => Some('i'),
            'ó' | 'ò' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ớ' | 'ờ'
            | 'ở' | 'ỡ' | 'ợ' | 'Ó' | 'Ò' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ố' | 'Ồ' | 'Ổ' | 'Ỗ' | 'Ộ'
            | 'Ơ' | 'Ớ' | 'Ờ' | 'Ở' | 'Ỡ' | 'Ợ' => Some('o'),
            'ú' | 'ù' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' | 'Ú' | 'Ù' | 'Ủ'
            | 'Ũ' | 'Ụ' | 'Ư' | 'Ứ' | 'Ừ' | 'Ử' | 'Ữ' | 'Ự' => Some('u'),
            'ý' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ý' | 'Ỳ' | 'Ỷ' | 'Ỹ' | 'Ỵ' => {
                Some('y')
            }
            c if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
            _ => None,
        };

        if let Some(c) = mapped {
            base.push(c);
            prev_sep = false;
        } else if !base.is_empty() && !prev_sep {
            base.push('-');
            prev_sep = true;
        }
        if base.len() >= 68 {
            break;
        }
    }

    while base.ends_with('-') {
        base.pop();
    }
    if base.is_empty() {
        base.push_str("template");
    }

    let suffix = &pid.simple().to_string()[..8];
    format!("{base}-{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn compute_due_at_supports_negative_zero_and_positive_offsets() {
        let starts = Utc
            .with_ymd_and_hms(2026, 12, 20, 11, 0, 0)
            .single()
            .unwrap();
        assert_eq!(compute_due_at(None, Some(-7)), None);
        assert_eq!(compute_due_at(Some(starts), None), None);
        assert_eq!(
            compute_due_at(Some(starts), Some(-14)),
            Utc.with_ymd_and_hms(2026, 12, 6, 11, 0, 0).single()
        );
        assert_eq!(compute_due_at(Some(starts), Some(0)), Some(starts));
        assert_eq!(
            compute_due_at(Some(starts), Some(2)),
            Utc.with_ymd_and_hms(2026, 12, 22, 11, 0, 0).single()
        );
    }

    #[test]
    fn template_slug_respects_regex_bounds() {
        let pid = Uuid::nil();
        for input in [
            "Standard In-Person AWS Meetup",
            "AWS Đà Nẵng — Workshop Đăk Lăk!!!",
            "!!!",
            &"A".repeat(200),
        ] {
            let slug = make_template_slug(input, pid);
            assert!(slug.len() >= 2 && slug.len() <= 80, "{slug}");
            assert!(slug.chars().next().unwrap().is_ascii_alphanumeric());
            assert!(slug
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'));
        }
    }
}
