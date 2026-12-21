use serde::Deserialize;

use crate::models::speaker_submission_files::MAX_DECLARED_SIZE_BYTES;

pub const EVENT_BANNER_MAX_BODY_BYTES_CAP: usize = 5_308_416;
pub const EVENT_BANNER_MAX_SIZE_BYTES_CAP: i64 = 5_242_880;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct EventBannersSettings {
    pub enabled: bool,
    pub max_size_bytes: i64,
    pub max_body_bytes: usize,
    pub min_width: u32,
    pub min_height: u32,
    pub max_dimension: u32,
    pub output_max_width: u32,
    pub output_max_height: u32,
    pub retired_grace_seconds: u64,
    pub cleanup_batch_size: i64,
}

impl Default for EventBannersSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_size_bytes: 5_242_880,
            max_body_bytes: 5_308_416,
            min_width: 320,
            min_height: 180,
            max_dimension: 4096,
            output_max_width: 1280,
            output_max_height: 720,
            retired_grace_seconds: 3600,
            cleanup_batch_size: 100,
        }
    }
}

impl EventBannersSettings {
    /// Validate `settings.event_banners` bounds.
    ///
    /// # Errors
    /// A message containing `settings.event_banners.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=EVENT_BANNER_MAX_SIZE_BYTES_CAP).contains(&self.max_size_bytes) {
            return Err(format!(
                "settings.event_banners.max_size_bytes must be between 1 and {EVENT_BANNER_MAX_SIZE_BYTES_CAP}"
            ));
        }
        let min_body = usize::try_from(self.max_size_bytes).unwrap_or(usize::MAX);
        if self.max_body_bytes < min_body || self.max_body_bytes > EVENT_BANNER_MAX_BODY_BYTES_CAP {
            return Err(format!(
                "settings.event_banners.max_body_bytes must be between {min_body} and {EVENT_BANNER_MAX_BODY_BYTES_CAP}"
            ));
        }
        if self.min_width == 0 {
            return Err("settings.event_banners.min_width must be greater than 0".to_string());
        }
        if self.min_height == 0 {
            return Err("settings.event_banners.min_height must be greater than 0".to_string());
        }
        if self.max_dimension > 8192 || self.max_dimension < self.min_width.max(self.min_height) {
            return Err(
                "settings.event_banners.max_dimension must be between max(min_width, min_height) and 8192"
                    .to_string(),
            );
        }
        if !(self.min_width..=self.max_dimension).contains(&self.output_max_width) {
            return Err(
                "settings.event_banners.output_max_width must be between min_width and max_dimension"
                    .to_string(),
            );
        }
        if !(self.min_height..=self.max_dimension).contains(&self.output_max_height) {
            return Err(
                "settings.event_banners.output_max_height must be between min_height and max_dimension"
                    .to_string(),
            );
        }
        if self.retired_grace_seconds == 0 {
            return Err(
                "settings.event_banners.retired_grace_seconds must be greater than 0".to_string(),
            );
        }
        if !(1..=1000).contains(&self.cleanup_batch_size) {
            return Err(
                "settings.event_banners.cleanup_batch_size must be between 1 and 1000".to_string(),
            );
        }
        Ok(())
    }
}

/// `settings.submission_files` (design 13.4.1).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SubmissionFilesSettings {
    pub max_size_bytes: i64,
    pub allowed_kinds: Vec<String>,
    pub upload_url_ttl_seconds: u64,
    pub download_url_ttl_seconds: u64,
    pub pending_upload_grace_seconds: u64,
    pub max_upload_inits_per_hour: i64,
    pub ended_file_retention_days: i64,
    pub cleanup_batch_size: i64,
    pub missing_object_reported_as_not_found: bool,
    pub storage_public_origin: String,
}

impl Default for SubmissionFilesSettings {
    fn default() -> Self {
        Self {
            max_size_bytes: 26_214_400,
            allowed_kinds: vec!["pdf".to_string(), "pptx".to_string()],
            upload_url_ttl_seconds: 600,
            download_url_ttl_seconds: 300,
            pending_upload_grace_seconds: 3600,
            max_upload_inits_per_hour: 5,
            ended_file_retention_days: 30,
            cleanup_batch_size: 100,
            missing_object_reported_as_not_found: true,
            storage_public_origin: String::new(),
        }
    }
}

/// Parse an origin URL (`scheme://host[:port]`) with no path, query, fragment, or userinfo.
pub(crate) fn split_http_scheme(trimmed: &str) -> Option<(&'static str, &str, u16)> {
    if trimmed
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        Some(("https", &trimmed[8..], 443))
    } else if trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
    {
        Some(("http", &trimmed[7..], 80))
    } else {
        None
    }
}

pub(crate) fn parse_origin(raw: &str) -> Option<(&str, &str, u16)> {
    let trimmed = raw.trim();
    let (scheme, authority, default_port) = split_http_scheme(trimmed)?;
    if authority.is_empty()
        || authority.contains('/')
        || authority.contains('?')
        || authority.contains('#')
        || authority.contains('@')
        || authority.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    parse_authority(authority, default_port).map(|(host, port)| (scheme, host, port))
}

pub(super) fn parse_endpoint_host_port(raw: &str) -> Option<(&str, u16)> {
    let trimmed = raw.trim().trim_end_matches('/');
    let (authority, default_port) = if let Some(rest) = trimmed.strip_prefix("https://") {
        (rest, 443)
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        (rest, 80)
    } else {
        return None;
    };
    let authority = authority.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    parse_authority(authority, default_port)
}

pub(crate) fn parse_authority(authority: &str, default_port: u16) -> Option<(&str, u16)> {
    if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        if after.is_empty() {
            return Some((host, default_port));
        }
        let port = after.strip_prefix(':')?.parse::<u16>().ok()?;
        if port == 0 {
            return None;
        }
        return Some((host, port));
    }
    if let Some((host, port_str)) = authority.split_once(':') {
        if host.is_empty() {
            return None;
        }
        let port = port_str.parse::<u16>().ok()?;
        if port == 0 {
            return None;
        }
        Some((host, port))
    } else {
        Some((authority, default_port))
    }
}

impl SubmissionFilesSettings {
    /// Validate `settings.submission_files` ranges (design 13.4.1).
    ///
    /// # Errors
    /// A message containing `settings.submission_files.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=MAX_DECLARED_SIZE_BYTES).contains(&self.max_size_bytes) {
            return Err(format!(
                "settings.submission_files.max_size_bytes must be between 1 and {MAX_DECLARED_SIZE_BYTES}"
            ));
        }
        if self.allowed_kinds.is_empty() {
            return Err("settings.submission_files.allowed_kinds must not be empty".to_string());
        }
        let mut seen = Vec::with_capacity(self.allowed_kinds.len());
        for kind in &self.allowed_kinds {
            if !matches!(kind.as_str(), "pdf" | "pptx") {
                return Err(
                    "settings.submission_files.allowed_kinds may only contain 'pdf' and 'pptx'"
                        .to_string(),
                );
            }
            if seen.contains(&kind.as_str()) {
                return Err(
                    "settings.submission_files.allowed_kinds must not contain duplicates"
                        .to_string(),
                );
            }
            seen.push(kind.as_str());
        }
        if !(60..=3600).contains(&self.upload_url_ttl_seconds) {
            return Err(
                "settings.submission_files.upload_url_ttl_seconds must be between 60 and 3600"
                    .to_string(),
            );
        }
        if !(30..=900).contains(&self.download_url_ttl_seconds) {
            return Err(
                "settings.submission_files.download_url_ttl_seconds must be between 30 and 900"
                    .to_string(),
            );
        }
        if self.pending_upload_grace_seconds > 86_400 {
            return Err(
                "settings.submission_files.pending_upload_grace_seconds must be between 0 and 86400"
                    .to_string(),
            );
        }
        if !(1..=50).contains(&self.max_upload_inits_per_hour) {
            return Err(
                "settings.submission_files.max_upload_inits_per_hour must be between 1 and 50"
                    .to_string(),
            );
        }
        if !(1..=3650).contains(&self.ended_file_retention_days) {
            return Err(
                "settings.submission_files.ended_file_retention_days must be between 1 and 3650"
                    .to_string(),
            );
        }
        if !(1..=1000).contains(&self.cleanup_batch_size) {
            return Err(
                "settings.submission_files.cleanup_batch_size must be between 1 and 1000"
                    .to_string(),
            );
        }
        if !self.storage_public_origin.trim().is_empty()
            && parse_origin(&self.storage_public_origin).is_none()
        {
            return Err(
                "settings.submission_files.storage_public_origin must be an origin (scheme://host[:port]) without path"
                    .to_string(),
            );
        }
        Ok(())
    }
}

pub const AVATAR_MAX_SIZE_BYTES_CAP: i64 = 2_097_152;
pub const AVATAR_MAX_BODY_BYTES_CAP: usize = 2_162_688;
pub const AVATAR_MIN_DIMENSION_FLOOR: u32 = 32;
pub const AVATAR_MAX_DIMENSION_CAP: u32 = 4096;
pub const AVATAR_MAX_PIXELS_CAP: u64 = 16_777_216;
pub const AVATAR_OUTPUT_MAX_DIMENSION_CAP: u32 = 512;
pub const AVATAR_DECODE_MEMORY_CAP: usize = 134_217_728;
pub const AVATAR_REQUEST_TIMEOUT_MS: u64 = 10_000;
pub const AVATAR_OBJECT_PREFIX: &str = "avatars/";

/// `settings.avatars` (design 13.6, 13.6.1).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct AvatarsSettings {
    pub enabled: bool,
    pub max_size_bytes: i64,
    pub max_body_bytes: usize,
    pub min_dimension: u32,
    pub max_dimension: u32,
    pub max_pixels: u64,
    pub output_max_dimension: u32,
    pub decode_memory_bytes: usize,
    pub decode_concurrency: usize,
    pub storage_timeout_seconds: u64,
    pub pending_ttl_seconds: u64,
    pub purge_grace_seconds: u64,
    pub handler_budget_ms: u64,
    pub max_uploads_per_hour: i64,
    pub cleanup_batch_size: i64,
    pub object_prefix: String,
}

impl Default for AvatarsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            max_size_bytes: AVATAR_MAX_SIZE_BYTES_CAP,
            max_body_bytes: AVATAR_MAX_BODY_BYTES_CAP,
            min_dimension: AVATAR_MIN_DIMENSION_FLOOR,
            max_dimension: AVATAR_MAX_DIMENSION_CAP,
            max_pixels: AVATAR_MAX_PIXELS_CAP,
            output_max_dimension: AVATAR_OUTPUT_MAX_DIMENSION_CAP,
            decode_memory_bytes: AVATAR_DECODE_MEMORY_CAP,
            decode_concurrency: 2,
            storage_timeout_seconds: 3,
            pending_ttl_seconds: 300,
            purge_grace_seconds: 3600,
            handler_budget_ms: 8000,
            max_uploads_per_hour: 10,
            cleanup_batch_size: 100,
            object_prefix: AVATAR_OBJECT_PREFIX.to_string(),
        }
    }
}

impl AvatarsSettings {
    /// Validate `settings.avatars` bounds and timing ordering (design 13.6, 13.6.1).
    ///
    /// # Errors
    /// A message containing `settings.avatars.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=AVATAR_MAX_SIZE_BYTES_CAP).contains(&self.max_size_bytes) {
            return Err(format!(
                "settings.avatars.max_size_bytes must be between 1 and {AVATAR_MAX_SIZE_BYTES_CAP}"
            ));
        }
        let min_body = usize::try_from(self.max_size_bytes).unwrap_or(usize::MAX);
        if self.max_body_bytes < min_body || self.max_body_bytes > AVATAR_MAX_BODY_BYTES_CAP {
            return Err(format!(
                "settings.avatars.max_body_bytes must be between {min_body} and {AVATAR_MAX_BODY_BYTES_CAP}"
            ));
        }
        if self.min_dimension < AVATAR_MIN_DIMENSION_FLOOR {
            return Err(format!(
                "settings.avatars.min_dimension must be at least {AVATAR_MIN_DIMENSION_FLOOR}"
            ));
        }
        if self.max_dimension > AVATAR_MAX_DIMENSION_CAP || self.max_dimension < self.min_dimension
        {
            return Err(format!(
                "settings.avatars.max_dimension must be between min_dimension and {AVATAR_MAX_DIMENSION_CAP}"
            ));
        }
        if !(1..=AVATAR_MAX_PIXELS_CAP).contains(&self.max_pixels) {
            return Err(format!(
                "settings.avatars.max_pixels must be between 1 and {AVATAR_MAX_PIXELS_CAP}"
            ));
        }
        if !(1..=AVATAR_OUTPUT_MAX_DIMENSION_CAP).contains(&self.output_max_dimension) {
            return Err(format!(
                "settings.avatars.output_max_dimension must be between 1 and {AVATAR_OUTPUT_MAX_DIMENSION_CAP}"
            ));
        }
        if !(1..=AVATAR_DECODE_MEMORY_CAP).contains(&self.decode_memory_bytes) {
            return Err(format!(
                "settings.avatars.decode_memory_bytes must be between 1 and {AVATAR_DECODE_MEMORY_CAP}"
            ));
        }
        if !(1..=16).contains(&self.decode_concurrency) {
            return Err("settings.avatars.decode_concurrency must be between 1 and 16".to_string());
        }
        if self.storage_timeout_seconds == 0 {
            return Err(
                "settings.avatars.storage_timeout_seconds must be greater than 0".to_string(),
            );
        }
        let req_timeout_secs = AVATAR_REQUEST_TIMEOUT_MS / 1000;
        if self.pending_ttl_seconds <= req_timeout_secs {
            return Err(format!(
                "settings.avatars.pending_ttl_seconds must be greater than {req_timeout_secs}"
            ));
        }
        if self.purge_grace_seconds <= self.pending_ttl_seconds {
            return Err(
                "settings.avatars.purge_grace_seconds must be greater than pending_ttl_seconds"
                    .to_string(),
            );
        }
        if self.handler_budget_ms == 0
            || self.handler_budget_ms >= AVATAR_REQUEST_TIMEOUT_MS
            || u128::from(self.storage_timeout_seconds) * 1000 >= u128::from(self.handler_budget_ms)
        {
            return Err(format!(
                "settings.avatars.handler_budget_ms must be between storage_timeout_seconds*1000+1 and {}",
                AVATAR_REQUEST_TIMEOUT_MS - 1
            ));
        }
        if !(1..=100).contains(&self.max_uploads_per_hour) {
            return Err(
                "settings.avatars.max_uploads_per_hour must be between 1 and 100".to_string(),
            );
        }
        if !(1..=1000).contains(&self.cleanup_batch_size) {
            return Err(
                "settings.avatars.cleanup_batch_size must be between 1 and 1000".to_string(),
            );
        }
        if self.object_prefix != AVATAR_OBJECT_PREFIX {
            return Err(format!(
                "settings.avatars.object_prefix must be exactly '{AVATAR_OBJECT_PREFIX}'"
            ));
        }
        Ok(())
    }
}

pub const EVENT_PHOTO_MAX_SIZE_BYTES_CAP: usize = 12 * 1024 * 1024;
pub const EVENT_PHOTO_MAX_BODY_BYTES_CAP: usize = 12 * 1024 * 1024 + 64 * 1024;
pub const EVENT_PHOTO_MAX_DIMENSION_CAP: u32 = 12_000;
pub const EVENT_PHOTO_MAX_PIXELS_CAP: u64 = 48_000_000;
pub const EVENT_PHOTO_DECODE_MEMORY_CAP: u64 = 256 * 1024 * 1024;
pub const EVENT_PHOTO_OBJECT_PREFIX: &str = "event-photos/";

/// Event photo gallery pipeline & storage bounds (`settings.event_photos`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct EventPhotosSettings {
    pub enabled: bool,
    pub max_size_bytes: usize,
    pub max_body_bytes: usize,
    pub max_photos_per_event: usize,
    pub min_dimension: u32,
    pub max_dimension: u32,
    pub max_pixels: u64,
    pub thumb_max_dimension: u32,
    pub full_max_dimension: u32,
    pub decode_memory_bytes: u64,
    pub decode_concurrency: usize,
    pub storage_timeout_seconds: u64,
    pub pending_ttl_seconds: u64,
    pub purge_grace_seconds: u64,
    pub handler_budget_ms: u64,
    pub cleanup_batch_size: u64,
    pub object_prefix: String,
}

impl Default for EventPhotosSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_size_bytes: 10_485_760,
            max_body_bytes: 10_551_296,
            max_photos_per_event: 100,
            min_dimension: 200,
            max_dimension: 8_192,
            max_pixels: 33_554_432,
            thumb_max_dimension: 640,
            full_max_dimension: 1_920,
            decode_memory_bytes: 201_326_592,
            decode_concurrency: 2,
            storage_timeout_seconds: 15,
            pending_ttl_seconds: 300,
            purge_grace_seconds: 3_600,
            handler_budget_ms: 14_000,
            cleanup_batch_size: 100,
            object_prefix: EVENT_PHOTO_OBJECT_PREFIX.to_string(),
        }
    }
}

impl EventPhotosSettings {
    /// Validate `settings.event_photos` bounds.
    ///
    /// # Errors
    /// A message containing `settings.event_photos.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=EVENT_PHOTO_MAX_SIZE_BYTES_CAP).contains(&self.max_size_bytes) {
            return Err(format!(
                "settings.event_photos.max_size_bytes must be between 1 and {EVENT_PHOTO_MAX_SIZE_BYTES_CAP}"
            ));
        }
        if self.max_body_bytes <= self.max_size_bytes
            || self.max_body_bytes > EVENT_PHOTO_MAX_BODY_BYTES_CAP
        {
            return Err(format!(
                "settings.event_photos.max_body_bytes must be between {} and {EVENT_PHOTO_MAX_BODY_BYTES_CAP}",
                self.max_size_bytes + 1
            ));
        }
        if !(1..=500).contains(&self.max_photos_per_event) {
            return Err(
                "settings.event_photos.max_photos_per_event must be between 1 and 500".to_string(),
            );
        }
        if self.min_dimension < AVATAR_MIN_DIMENSION_FLOOR {
            return Err(format!(
                "settings.event_photos.min_dimension must be at least {AVATAR_MIN_DIMENSION_FLOOR}"
            ));
        }
        if self.max_dimension < self.min_dimension
            || self.max_dimension > EVENT_PHOTO_MAX_DIMENSION_CAP
        {
            return Err(format!(
                "settings.event_photos.max_dimension must be between min_dimension and {EVENT_PHOTO_MAX_DIMENSION_CAP}"
            ));
        }
        let min_pixels =
            u64::from(self.min_dimension).saturating_mul(u64::from(self.min_dimension));
        if self.max_pixels < min_pixels || self.max_pixels > EVENT_PHOTO_MAX_PIXELS_CAP {
            return Err(format!(
                "settings.event_photos.max_pixels must be between {min_pixels} and {EVENT_PHOTO_MAX_PIXELS_CAP}"
            ));
        }
        if !(self.min_dimension..=1280).contains(&self.thumb_max_dimension) {
            return Err(
                "settings.event_photos.thumb_max_dimension must be between min_dimension and 1280"
                    .to_string(),
            );
        }
        if self.full_max_dimension < self.thumb_max_dimension || self.full_max_dimension > 4096 {
            return Err(
                "settings.event_photos.full_max_dimension must be between thumb_max_dimension and 4096"
                    .to_string(),
            );
        }
        if !(1..=EVENT_PHOTO_DECODE_MEMORY_CAP).contains(&self.decode_memory_bytes) {
            return Err(format!(
                "settings.event_photos.decode_memory_bytes must be between 1 and {EVENT_PHOTO_DECODE_MEMORY_CAP}"
            ));
        }
        if !(1..=8).contains(&self.decode_concurrency) {
            return Err(
                "settings.event_photos.decode_concurrency must be between 1 and 8".to_string(),
            );
        }
        if !(1..=120).contains(&self.storage_timeout_seconds) {
            return Err(
                "settings.event_photos.storage_timeout_seconds must be between 1 and 120"
                    .to_string(),
            );
        }
        if !(30..=86_400).contains(&self.pending_ttl_seconds) {
            return Err(
                "settings.event_photos.pending_ttl_seconds must be between 30 and 86400"
                    .to_string(),
            );
        }
        if self.purge_grace_seconds > 7 * 86_400 {
            return Err(
                "settings.event_photos.purge_grace_seconds must be at most 604800".to_string(),
            );
        }
        if !(1_000..=60_000).contains(&self.handler_budget_ms) {
            return Err(
                "settings.event_photos.handler_budget_ms must be between 1000 and 60000"
                    .to_string(),
            );
        }
        if !(1..=1_000).contains(&self.cleanup_batch_size) {
            return Err(
                "settings.event_photos.cleanup_batch_size must be between 1 and 1000".to_string(),
            );
        }
        if self.object_prefix != EVENT_PHOTO_OBJECT_PREFIX {
            return Err(format!(
                "settings.event_photos.object_prefix must be exactly '{EVENT_PHOTO_OBJECT_PREFIX}'"
            ));
        }
        Ok(())
    }
}

pub const SPONSOR_LOGO_MAX_SIZE_BYTES_CAP: i64 = AVATAR_MAX_SIZE_BYTES_CAP;
pub const SPONSOR_LOGO_MAX_BODY_BYTES_CAP: usize = AVATAR_MAX_BODY_BYTES_CAP;
pub const SPONSOR_LOGO_MIN_DIMENSION_FLOOR: u32 = AVATAR_MIN_DIMENSION_FLOOR;
pub const SPONSOR_LOGO_MAX_DIMENSION_CAP: u32 = AVATAR_MAX_DIMENSION_CAP;
pub const SPONSOR_LOGO_MAX_PIXELS_CAP: u64 = AVATAR_MAX_PIXELS_CAP;
pub const SPONSOR_LOGO_OUTPUT_MAX_DIMENSION_CAP: u32 = AVATAR_OUTPUT_MAX_DIMENSION_CAP;
pub const SPONSOR_LOGO_DECODE_MEMORY_CAP: usize = AVATAR_DECODE_MEMORY_CAP;
pub const SPONSOR_LOGO_OBJECT_PREFIX: &str = "sponsor-logos/";
/// Private storage prefix of contribution evidence files (ADR-056): `contribution-evidence/{pid}`.
pub const CONTRIBUTION_EVIDENCE_OBJECT_PREFIX: &str = "contribution-evidence/";

/// `settings.sponsor_logos` (`P3-F01`: alpha-preserving WebP logos `<= 512x512`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct SponsorLogosSettings {
    pub enabled: bool,
    pub max_size_bytes: i64,
    pub max_body_bytes: usize,
    pub min_dimension: u32,
    pub max_dimension: u32,
    pub max_pixels: u64,
    pub output_max_dimension: u32,
    pub decode_memory_bytes: usize,
    pub decode_concurrency: usize,
    pub storage_timeout_seconds: u64,
    pub pending_ttl_seconds: u64,
    pub purge_grace_seconds: u64,
    pub handler_budget_ms: u64,
    pub cleanup_batch_size: i64,
    pub object_prefix: String,
}

impl Default for SponsorLogosSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_size_bytes: SPONSOR_LOGO_MAX_SIZE_BYTES_CAP,
            max_body_bytes: SPONSOR_LOGO_MAX_BODY_BYTES_CAP,
            min_dimension: SPONSOR_LOGO_MIN_DIMENSION_FLOOR,
            max_dimension: SPONSOR_LOGO_MAX_DIMENSION_CAP,
            max_pixels: SPONSOR_LOGO_MAX_PIXELS_CAP,
            output_max_dimension: SPONSOR_LOGO_OUTPUT_MAX_DIMENSION_CAP,
            decode_memory_bytes: SPONSOR_LOGO_DECODE_MEMORY_CAP,
            decode_concurrency: 2,
            storage_timeout_seconds: 10,
            pending_ttl_seconds: 300,
            purge_grace_seconds: 3600,
            handler_budget_ms: 14_000,
            cleanup_batch_size: 100,
            object_prefix: SPONSOR_LOGO_OBJECT_PREFIX.to_string(),
        }
    }
}

impl SponsorLogosSettings {
    /// Validate `settings.sponsor_logos` bounds and timing invariants.
    ///
    /// # Errors
    /// A message containing `settings.sponsor_logos.<key>` for the offending field.
    pub fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=SPONSOR_LOGO_MAX_SIZE_BYTES_CAP).contains(&self.max_size_bytes) {
            return Err(format!(
                "settings.sponsor_logos.max_size_bytes must be between 1 and {SPONSOR_LOGO_MAX_SIZE_BYTES_CAP}"
            ));
        }
        let min_body = usize::try_from(self.max_size_bytes).unwrap_or(usize::MAX);
        if self.max_body_bytes < min_body || self.max_body_bytes > SPONSOR_LOGO_MAX_BODY_BYTES_CAP {
            return Err(format!(
                "settings.sponsor_logos.max_body_bytes must be between {min_body} and {SPONSOR_LOGO_MAX_BODY_BYTES_CAP}"
            ));
        }
        if self.min_dimension < SPONSOR_LOGO_MIN_DIMENSION_FLOOR {
            return Err(format!(
                "settings.sponsor_logos.min_dimension must be at least {SPONSOR_LOGO_MIN_DIMENSION_FLOOR}"
            ));
        }
        if self.max_dimension > SPONSOR_LOGO_MAX_DIMENSION_CAP
            || self.max_dimension < self.min_dimension
        {
            return Err(format!(
                "settings.sponsor_logos.max_dimension must be between min_dimension and {SPONSOR_LOGO_MAX_DIMENSION_CAP}"
            ));
        }
        if !(1..=SPONSOR_LOGO_MAX_PIXELS_CAP).contains(&self.max_pixels) {
            return Err(format!(
                "settings.sponsor_logos.max_pixels must be between 1 and {SPONSOR_LOGO_MAX_PIXELS_CAP}"
            ));
        }
        if !(1..=SPONSOR_LOGO_OUTPUT_MAX_DIMENSION_CAP).contains(&self.output_max_dimension) {
            return Err(format!(
                "settings.sponsor_logos.output_max_dimension must be between 1 and {SPONSOR_LOGO_OUTPUT_MAX_DIMENSION_CAP}"
            ));
        }
        if !(1..=SPONSOR_LOGO_DECODE_MEMORY_CAP).contains(&self.decode_memory_bytes) {
            return Err(format!(
                "settings.sponsor_logos.decode_memory_bytes must be between 1 and {SPONSOR_LOGO_DECODE_MEMORY_CAP}"
            ));
        }
        if !(1..=8).contains(&self.decode_concurrency) {
            return Err(
                "settings.sponsor_logos.decode_concurrency must be between 1 and 8".to_string(),
            );
        }
        if !(1..=60).contains(&self.storage_timeout_seconds) {
            return Err(
                "settings.sponsor_logos.storage_timeout_seconds must be between 1 and 60"
                    .to_string(),
            );
        }
        if !(30..=86_400).contains(&self.pending_ttl_seconds)
            || self.pending_ttl_seconds <= self.storage_timeout_seconds
        {
            return Err(
                "settings.sponsor_logos.pending_ttl_seconds must exceed storage_timeout_seconds and be at most 86400"
                    .to_string(),
            );
        }
        if self.purge_grace_seconds <= self.pending_ttl_seconds
            || self.purge_grace_seconds > 7 * 86_400
        {
            return Err(
                "settings.sponsor_logos.purge_grace_seconds must exceed pending_ttl_seconds and be at most 604800"
                    .to_string(),
            );
        }
        if self.handler_budget_ms > 60_000
            || u128::from(self.storage_timeout_seconds) * 1000 >= u128::from(self.handler_budget_ms)
        {
            return Err(
                "settings.sponsor_logos.handler_budget_ms must exceed storage_timeout_seconds*1000 and be at most 60000"
                    .to_string(),
            );
        }
        if !(1..=1000).contains(&self.cleanup_batch_size) {
            return Err(
                "settings.sponsor_logos.cleanup_batch_size must be between 1 and 1000".to_string(),
            );
        }
        if self.object_prefix != SPONSOR_LOGO_OBJECT_PREFIX {
            return Err(format!(
                "settings.sponsor_logos.object_prefix must be exactly '{SPONSOR_LOGO_OBJECT_PREFIX}'"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_photos_settings_default_validates() {
        assert!(EventPhotosSettings::default().validate().is_ok());
    }

    #[test]
    fn event_photos_settings_rejects_bad_prefix_and_dimensions() {
        let s = EventPhotosSettings {
            object_prefix: "avatars/".to_string(),
            ..Default::default()
        };
        assert!(s.validate().is_err());

        let mut s2 = EventPhotosSettings::default();
        s2.full_max_dimension = s2.thumb_max_dimension - 1;
        assert!(s2.validate().is_err());
    }

    #[test]
    fn sponsor_logos_settings_default_and_prefix_validation() {
        assert!(SponsorLogosSettings::default().validate().is_ok());
        let bad_prefix = SponsorLogosSettings {
            object_prefix: "avatars/".to_string(),
            ..Default::default()
        };
        assert!(bad_prefix.validate().is_err());

        let bad_budget = SponsorLogosSettings {
            handler_budget_ms: 5_000,
            storage_timeout_seconds: 10,
            ..Default::default()
        };
        assert!(bad_budget.validate().is_err());
    }
}
