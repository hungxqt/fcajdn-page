//! Modularized community impact & organizer analytics services (`P4-F05`).

pub mod cohorts;
pub mod csv_export;
pub mod domains;
pub mod event_overlap;
pub mod organizer;
pub mod public_impact;

use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use chrono::{DateTime, Datelike, Utc};
use chrono_tz::Tz;
use loco_rs::app::AppContext;
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::{
    errors::AppError, settings::AppSettings, views::community_impact::PublicCommunityImpactView,
};

static COMMUNITY_IMPACT_CACHE_HITS: AtomicU64 = AtomicU64::new(0);
static COMMUNITY_IMPACT_CACHE_MISSES: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportingGranularity {
    Monthly,
    Quarterly,
    Yearly,
}

impl ReportingGranularity {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monthly => "monthly",
            Self::Quarterly => "quarterly",
            Self::Yearly => "yearly",
        }
    }

    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Self::Monthly);
        };
        match value.to_ascii_lowercase().as_str() {
            "monthly" | "month" => Ok(Self::Monthly),
            "quarterly" | "quarter" => Ok(Self::Quarterly),
            "yearly" | "annual" | "year" => Ok(Self::Yearly),
            _ => Err(AppError::validation(
                "granularity",
                "invalid_granularity",
                "granularity must be one of: monthly, quarterly, yearly",
            )),
        }
    }

    #[must_use]
    pub const fn slot_offset(self) -> usize {
        match self {
            Self::Monthly => 0,
            Self::Quarterly => 1,
            Self::Yearly => 2,
        }
    }

    #[must_use]
    pub fn sql_bucket_expr(self, ts_expr: &str, tz_param: &str) -> String {
        match self {
            Self::Monthly => {
                format!("to_char(({ts_expr} AT TIME ZONE {tz_param}::text), 'YYYY-MM')")
            }
            Self::Quarterly => format!(
                "(to_char(({ts_expr} AT TIME ZONE {tz_param}::text), 'YYYY') || '-Q' || to_char(({ts_expr} AT TIME ZONE {tz_param}::text), 'Q'))"
            ),
            Self::Yearly => {
                format!("to_char(({ts_expr} AT TIME ZONE {tz_param}::text), 'YYYY')")
            }
        }
    }

    #[must_use]
    pub fn format_bucket(self, ts: DateTime<Utc>, tz: Tz) -> String {
        let local = ts.with_timezone(&tz);
        match self {
            Self::Monthly => format!("{:04}-{:02}", local.year(), local.month()),
            Self::Quarterly => {
                let quarter = ((local.month() - 1) / 3) + 1;
                format!("{:04}-Q{quarter}", local.year())
            }
            Self::Yearly => format!("{:04}", local.year()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImpactWindow {
    Months6,
    Months12,
    AllTime,
}

impl ImpactWindow {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Months6 => "6m",
            Self::Months12 => "12m",
            Self::AllTime => "all",
        }
    }

    #[must_use]
    pub const fn months_back(self) -> Option<i32> {
        match self {
            Self::Months6 => Some(6),
            Self::Months12 => Some(12),
            Self::AllTime => None,
        }
    }

    #[must_use]
    pub const fn slot_base(self) -> usize {
        match self {
            Self::Months6 => 0,
            Self::Months12 => 3,
            Self::AllTime => 6,
        }
    }

    #[must_use]
    pub const fn cache_slot(self, granularity: ReportingGranularity) -> usize {
        self.slot_base() + granularity.slot_offset()
    }

    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Self::Months12);
        };
        match value.to_ascii_lowercase().as_str() {
            "6m" => Ok(Self::Months6),
            "12m" => Ok(Self::Months12),
            "all" | "all_time" | "all-time" => Ok(Self::AllTime),
            _ => Err(AppError::validation(
                "window",
                "invalid_window",
                "window must be one of: 6m, 12m, all",
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AdminAnalyticsQueryOptions {
    pub months: Option<i32>,
    pub all_time: bool,
    pub granularity: ReportingGranularity,
    pub series_id: Option<Uuid>,
}

impl Default for AdminAnalyticsQueryOptions {
    fn default() -> Self {
        Self {
            months: Some(12),
            all_time: false,
            granularity: ReportingGranularity::Monthly,
            series_id: None,
        }
    }
}

impl AdminAnalyticsQueryOptions {
    #[must_use]
    pub fn effective_months(&self) -> Option<i32> {
        if self.all_time {
            None
        } else {
            Some(self.months.unwrap_or(12).clamp(1, 60))
        }
    }
}

#[must_use]
pub fn round_pct(numerator: i64, denominator: i64) -> f64 {
    if denominator <= 0 {
        0.0
    } else {
        round_1((numerator as f64 * 100.0) / denominator as f64)
    }
}

#[must_use]
pub fn round_1(value: f64) -> f64 {
    if value.is_finite() {
        (value * 10.0).round() / 10.0
    } else {
        0.0
    }
}

#[must_use]
pub fn round_2(value: f64) -> f64 {
    if value.is_finite() {
        (value * 100.0).round() / 100.0
    } else {
        0.0
    }
}

pub async fn resolve_series_db_id(
    ctx: &AppContext,
    series_pid: Option<Uuid>,
) -> Result<Option<i64>, AppError> {
    let Some(spid) = series_pid else {
        return Ok(None);
    };
    let series = crate::models::event_series::Model::find_by_pid(&ctx.db, spid)
        .await?
        .ok_or(AppError::EventSeriesNotFound)?;
    Ok(Some(series.id))
}

#[must_use]
pub fn compute_impact_etag(view: &PublicCommunityImpactView) -> String {
    let mut canonical = serde_json::to_value(view).unwrap_or(serde_json::Value::Null);
    if let Some(obj) = canonical.as_object_mut() {
        obj.remove("generated_at");
    }
    let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
    let digest = Sha256::digest(&bytes);
    let hex_digest = hex::encode(digest);
    format!("\"{}\"", &hex_digest[..32])
}

#[derive(Debug, Clone)]
pub struct CachedPublicImpact {
    pub payload: Arc<PublicCommunityImpactView>,
    pub etag: String,
    pub ttl_seconds: u64,
    pub timezone: String,
    pub min_feedback_responses: i64,
    pub expires_at: Instant,
}

/// Bounded 9-slot (`3 windows x 3 granularities`) singleflight TTL cache for public impact data.
pub struct CommunityImpactCache {
    slots: [Mutex<Option<CachedPublicImpact>>; 9],
}

impl Default for CommunityImpactCache {
    fn default() -> Self {
        Self {
            slots: std::array::from_fn(|_| Mutex::new(None)),
        }
    }
}

impl CommunityImpactCache {
    pub async fn get_or_load(
        &self,
        ctx: &AppContext,
        window: ImpactWindow,
        granularity: ReportingGranularity,
    ) -> Result<CachedPublicImpact, AppError> {
        let settings = AppSettings::get(ctx)?;
        let ttl_seconds = settings.community_impact.cache_ttl_seconds;
        let timezone = settings.community_impact.reporting_timezone.clone();
        let min_feedback_responses = settings.community_impact.min_public_feedback_responses;
        let slot_idx = window.cache_slot(granularity);
        let mut guard = self.slots[slot_idx].lock().await;
        let now = Instant::now();
        if let Some(entry) = guard.as_ref() {
            if entry.expires_at > now
                && entry.ttl_seconds == ttl_seconds
                && entry.timezone == timezone
                && entry.min_feedback_responses == min_feedback_responses
            {
                COMMUNITY_IMPACT_CACHE_HITS.fetch_add(1, Ordering::Relaxed);
                return Ok(entry.clone());
            }
        }
        COMMUNITY_IMPACT_CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
        let view = public_impact::build_public_community_impact(
            ctx,
            window,
            granularity,
            &timezone,
            min_feedback_responses,
        )
        .await?;
        let etag = compute_impact_etag(&view);
        let fresh = CachedPublicImpact {
            payload: Arc::new(view),
            etag,
            ttl_seconds,
            timezone,
            min_feedback_responses,
            expires_at: Instant::now() + Duration::from_secs(ttl_seconds),
        };
        *guard = Some(fresh.clone());
        Ok(fresh)
    }

    pub async fn invalidate(&self) {
        for slot in &self.slots {
            *slot.lock().await = None;
        }
    }
}

#[must_use]
pub fn cache_hit_and_miss_totals() -> (u64, u64) {
    (
        COMMUNITY_IMPACT_CACHE_HITS.load(Ordering::Relaxed),
        COMMUNITY_IMPACT_CACHE_MISSES.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn reporting_timezone_boundary_changes_bucket_in_ho_chi_minh() {
        let utc_ts = Utc.with_ymd_and_hms(2026, 1, 31, 18, 30, 0).unwrap();
        let tz_hcm: Tz = "Asia/Ho_Chi_Minh".parse().unwrap();
        let tz_utc: Tz = "UTC".parse().unwrap();

        assert_eq!(
            ReportingGranularity::Monthly.format_bucket(utc_ts, tz_utc),
            "2026-01"
        );
        assert_eq!(
            ReportingGranularity::Monthly.format_bucket(utc_ts, tz_hcm),
            "2026-02"
        );
        assert_eq!(
            ReportingGranularity::Quarterly.format_bucket(utc_ts, tz_hcm),
            "2026-Q1"
        );
        assert_eq!(
            ReportingGranularity::Yearly.format_bucket(utc_ts, tz_hcm),
            "2026"
        );
    }

    #[test]
    fn window_and_granularity_parsing_and_clamping() {
        assert_eq!(ImpactWindow::parse(None).unwrap(), ImpactWindow::Months12);
        assert_eq!(
            ImpactWindow::parse(Some("6m")).unwrap(),
            ImpactWindow::Months6
        );
        assert_eq!(
            ImpactWindow::parse(Some("all")).unwrap(),
            ImpactWindow::AllTime
        );
        assert!(ImpactWindow::parse(Some("invalid")).is_err());

        assert_eq!(
            ReportingGranularity::parse(Some("quarterly")).unwrap(),
            ReportingGranularity::Quarterly
        );
        assert!(ReportingGranularity::parse(Some("weekly")).is_err());

        let opts = AdminAnalyticsQueryOptions {
            months: Some(999),
            all_time: false,
            granularity: ReportingGranularity::Monthly,
            series_id: None,
        };
        assert_eq!(opts.effective_months(), Some(60));

        let opts_all = AdminAnalyticsQueryOptions {
            all_time: true,
            ..opts
        };
        assert_eq!(opts_all.effective_months(), None);
    }

    #[test]
    fn cache_slots_span_zero_to_eight_uniquely() {
        let mut seen = [false; 9];
        for w in [
            ImpactWindow::Months6,
            ImpactWindow::Months12,
            ImpactWindow::AllTime,
        ] {
            for g in [
                ReportingGranularity::Monthly,
                ReportingGranularity::Quarterly,
                ReportingGranularity::Yearly,
            ] {
                let slot = w.cache_slot(g);
                assert!(!seen[slot], "duplicate cache slot {slot}");
                seen[slot] = true;
            }
        }
        assert!(seen.into_iter().all(|v| v));
    }
}
