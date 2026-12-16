//! Community Resource Library (`P4-F02`) federated catalog, search, facets cache,
//! access counters, broken-link reporting, and organizer curation services.
//!
//! Global lock order (§4 & §5.5):
//! - Curated create: `events FOR SHARE` -> `event_series FOR SHARE` -> `users FOR SHARE`
//!   -> `INSERT community_resources` -> `admin_audit_logs` insert
//! - Curated update: `community_resources FOR UPDATE` -> `events FOR SHARE` (sorted `id ASC`)
//!   -> `event_series FOR SHARE` -> `users FOR SHARE` -> `UPDATE community_resources`
//!   -> `admin_audit_logs` insert
//! - Report submit: `community_resources FOR UPDATE` (if `community_resource`) -> `users FOR SHARE`
//!   -> `INSERT community_resource_reports` -> `UPDATE community_resources.health_status`
//! - Report triage: `community_resource_reports FOR UPDATE` -> `community_resources FOR UPDATE`
//!   -> `users FOR SHARE` -> `UPDATE community_resource_reports` -> `UPDATE community_resources`
//!   -> `admin_audit_logs` insert

use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    str::FromStr,
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, FromQueryResult, IntoActiveModel,
    JsonValue, QueryFilter, QuerySelect, Statement, Value,
};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    extractors::listing::parse_vn_search_patterns,
    models::{
        _entities::{event_series, events, users},
        admin_audit_logs::{AuditPayload, Model as AuditModel},
        community_resource_reports::{
            self, normalize_optional_report_text, ResourceReportReason, ResourceReportStatus,
        },
        community_resources::{
            self, normalize_description, normalize_description_patch, normalize_resource_tags,
            normalize_resource_url, normalize_title, CuratedResourceKind, NewCuratedResourceParams,
            ResourceHealthStatus, ResourceKind, ResourceSourceKind, ResourceStatus,
            SlideAccessTier, UpdateCuratedResourceParams,
        },
        events::EventStatus,
        resource_access_counters, tags,
    },
    services::{
        begin_locking_tx, event_staff,
        realtime::{self, EventAudience, RealtimeModule},
    },
};

pub const MAX_PUBLIC_RESOURCE_PAGE_SIZE: u64 = 50;
pub const DEFAULT_PUBLIC_RESOURCE_PAGE_SIZE: u64 = 24;
pub const FACETS_CACHE_TTL: Duration = Duration::from_secs(300);

const FEDERATED_CATALOG_CTE: &str = r"
WITH catalog AS (
  -- 1. Organizer-curated guides & external links
  SELECT
    cr.pid AS pid,
    'community_resource'::text AS source_kind,
    cr.resource_kind::text AS resource_kind,
    cr.title::text AS title,
    cr.description::text AS description,
    cr.url::text AS url,
    cr.tags AS tags,
    CASE WHEN e.status IN ('published', 'completed') THEN e.id ELSE NULL END AS event_internal_id,
    CASE WHEN e.status IN ('published', 'completed') THEN e.pid ELSE NULL END AS event_pid,
    CASE WHEN e.status IN ('published', 'completed') THEN e.title::text ELSE NULL::text END AS event_title,
    CASE WHEN e.status IN ('published', 'completed') THEN e.starts_at ELSE NULL END AS event_starts_at,
    CASE WHEN e.status IN ('published', 'completed') THEN e.status::text ELSE NULL::text END AS event_status,
    es.pid AS series_pid,
    es.slug::text AS series_slug,
    es.title::text AS series_title,
    NULL::uuid AS speaker_pid,
    NULL::text AS speaker_name,
    false AS speaker_share_slides,
    false AS admin_share_slides_approved,
    false AS speaker_allow_public_slides,
    false AS admin_public_slides_approved,
    cr.is_featured AS is_featured,
    cr.health_status::text AS health_status,
    cr.access_count AS access_count,
    cr.published_at AS published_at
  FROM public.community_resources cr
  LEFT JOIN public.events e ON e.id = cr.event_id
  LEFT JOIN public.event_series es ON es.id = COALESCE(cr.series_id, e.series_id)
  WHERE cr.status = 'published'
    AND cr.health_status <> 'broken'
    AND (cr.event_id IS NULL OR e.status IN ('published', 'completed'))

  UNION ALL

  -- 2. Approved presentation slides (two-party consent mandatory; public download requires 4 flags + completed)
  SELECT
    ss.pid AS pid,
    'speaker_slide'::text AS source_kind,
    'slide'::text AS resource_kind,
    ss.topic_title::text AS title,
    ss.topic_description::text AS description,
    NULL::text AS url,
    ss.tags AS tags,
    e.id AS event_internal_id,
    e.pid AS event_pid,
    e.title::text AS event_title,
    e.starts_at AS event_starts_at,
    e.status::text AS event_status,
    es.pid AS series_pid,
    es.slug::text AS series_slug,
    es.title::text AS series_title,
    u.pid AS speaker_pid,
    u.name::text AS speaker_name,
    ss.speaker_share_slides AS speaker_share_slides,
    ss.admin_share_slides_approved AS admin_share_slides_approved,
    ss.speaker_allow_public_slides AS speaker_allow_public_slides,
    ss.admin_public_slides_approved AS admin_public_slides_approved,
    false AS is_featured,
    'healthy'::text AS health_status,
    COALESCE(rac.access_count, 0)::bigint AS access_count,
    COALESCE(ss.session_ends_at, e.ends_at, ss.updated_at) AS published_at
  FROM public.speaker_submission_files f
  JOIN public.speaker_submissions ss ON ss.id = f.submission_id
  JOIN public.event_participations ep ON ep.id = ss.participation_id
  JOIN public.events e ON e.id = ep.event_id
  LEFT JOIN public.event_series es ON es.id = e.series_id
  JOIN public.users u ON u.id = ep.user_id
  LEFT JOIN public.resource_access_counters rac
    ON rac.source_kind = 'speaker_slide' AND rac.target_pid = ss.pid
  WHERE f.status = 'active'
    AND ep.participation_type = 'speaker'
    AND ep.status = 'approved'
    AND u.status = 'active'
    AND e.status IN ('published', 'completed')
    AND e.starts_at <= now()
    AND ss.speaker_share_slides = true
    AND ss.admin_share_slides_approved = true

  UNION ALL

  -- 3. Speaker talk recordings
  SELECT
    ss.pid AS pid,
    'speaker_recording'::text AS source_kind,
    'recording'::text AS resource_kind,
    ss.topic_title::text AS title,
    ss.topic_description::text AS description,
    ss.recording_url::text AS url,
    ss.tags AS tags,
    e.id AS event_internal_id,
    e.pid AS event_pid,
    e.title::text AS event_title,
    e.starts_at AS event_starts_at,
    e.status::text AS event_status,
    es.pid AS series_pid,
    es.slug::text AS series_slug,
    es.title::text AS series_title,
    u.pid AS speaker_pid,
    u.name::text AS speaker_name,
    false AS speaker_share_slides,
    false AS admin_share_slides_approved,
    false AS speaker_allow_public_slides,
    false AS admin_public_slides_approved,
    false AS is_featured,
    'healthy'::text AS health_status,
    COALESCE(rac.access_count, 0)::bigint AS access_count,
    COALESCE(ss.session_ends_at, e.ends_at, ss.updated_at) AS published_at
  FROM public.speaker_submissions ss
  JOIN public.event_participations ep ON ep.id = ss.participation_id
  JOIN public.events e ON e.id = ep.event_id
  LEFT JOIN public.event_series es ON es.id = e.series_id
  JOIN public.users u ON u.id = ep.user_id
  LEFT JOIN public.resource_access_counters rac
    ON rac.source_kind = 'speaker_recording' AND rac.target_pid = ss.pid
  WHERE ss.recording_url IS NOT NULL
    AND btrim(ss.recording_url) <> ''
    AND ep.participation_type = 'speaker'
    AND ep.status = 'approved'
    AND u.status = 'active'
    AND e.status IN ('published', 'completed')

  UNION ALL

  -- 4. Speaker companion code repositories
  SELECT
    ss.pid AS pid,
    'speaker_repo'::text AS source_kind,
    'repo'::text AS resource_kind,
    ss.topic_title::text AS title,
    ss.topic_description::text AS description,
    ss.repo_url::text AS url,
    ss.tags AS tags,
    e.id AS event_internal_id,
    e.pid AS event_pid,
    e.title::text AS event_title,
    e.starts_at AS event_starts_at,
    e.status::text AS event_status,
    es.pid AS series_pid,
    es.slug::text AS series_slug,
    es.title::text AS series_title,
    u.pid AS speaker_pid,
    u.name::text AS speaker_name,
    false AS speaker_share_slides,
    false AS admin_share_slides_approved,
    false AS speaker_allow_public_slides,
    false AS admin_public_slides_approved,
    false AS is_featured,
    'healthy'::text AS health_status,
    COALESCE(rac.access_count, 0)::bigint AS access_count,
    COALESCE(ss.session_ends_at, e.ends_at, ss.submitted_at) AS published_at
  FROM public.speaker_submissions ss
  JOIN public.event_participations ep ON ep.id = ss.participation_id
  JOIN public.events e ON e.id = ep.event_id
  LEFT JOIN public.event_series es ON es.id = e.series_id
  JOIN public.users u ON u.id = ep.user_id
  LEFT JOIN public.resource_access_counters rac
    ON rac.source_kind = 'speaker_repo' AND rac.target_pid = ss.pid
  WHERE ss.repo_url IS NOT NULL
    AND btrim(ss.repo_url) <> ''
    AND ep.participation_type = 'speaker'
    AND ep.status = 'approved'
    AND u.status = 'active'
    AND e.status IN ('published', 'completed')

  UNION ALL

  -- 5. Event-level recordings (completed events)
  SELECT
    e.pid AS pid,
    'event_recording'::text AS source_kind,
    'recording'::text AS resource_kind,
    e.title::text AS title,
    e.description::text AS description,
    e.recording_url::text AS url,
    e.topic_tags AS tags,
    e.id AS event_internal_id,
    e.pid AS event_pid,
    e.title::text AS event_title,
    e.starts_at AS event_starts_at,
    e.status::text AS event_status,
    es.pid AS series_pid,
    es.slug::text AS series_slug,
    es.title::text AS series_title,
    NULL::uuid AS speaker_pid,
    NULL::text AS speaker_name,
    false AS speaker_share_slides,
    false AS admin_share_slides_approved,
    false AS speaker_allow_public_slides,
    false AS admin_public_slides_approved,
    false AS is_featured,
    'healthy'::text AS health_status,
    COALESCE(rac.access_count, 0)::bigint AS access_count,
    COALESCE(e.ends_at, e.updated_at) AS published_at
  FROM public.events e
  LEFT JOIN public.event_series es ON es.id = e.series_id
  LEFT JOIN public.resource_access_counters rac
    ON rac.source_kind = 'event_recording' AND rac.target_pid = e.pid
  WHERE e.status = 'completed'
    AND e.recording_url IS NOT NULL
    AND btrim(e.recording_url) <> ''

  UNION ALL

  -- 6. Event-level written recaps (completed events)
  SELECT
    e.pid AS pid,
    'event_recap'::text AS source_kind,
    'recap'::text AS resource_kind,
    e.title::text AS title,
    e.recap_markdown::text AS description,
    ('/events/' || e.pid::text || '#materials')::text AS url,
    e.topic_tags AS tags,
    e.id AS event_internal_id,
    e.pid AS event_pid,
    e.title::text AS event_title,
    e.starts_at AS event_starts_at,
    e.status::text AS event_status,
    es.pid AS series_pid,
    es.slug::text AS series_slug,
    es.title::text AS series_title,
    NULL::uuid AS speaker_pid,
    NULL::text AS speaker_name,
    false AS speaker_share_slides,
    false AS admin_share_slides_approved,
    false AS speaker_allow_public_slides,
    false AS admin_public_slides_approved,
    false AS is_featured,
    'healthy'::text AS health_status,
    COALESCE(rac.access_count, 0)::bigint AS access_count,
    COALESCE(e.ends_at, e.updated_at) AS published_at
  FROM public.events e
  LEFT JOIN public.event_series es ON es.id = e.series_id
  LEFT JOIN public.resource_access_counters rac
    ON rac.source_kind = 'event_recap' AND rac.target_pid = e.pid
  WHERE e.status = 'completed'
    AND e.recap_markdown IS NOT NULL
    AND btrim(e.recap_markdown) <> ''

  UNION ALL

  -- 7. P1-F01 Public event photo albums (non-empty active photos on published/completed events)
  SELECT
    e.pid AS pid,
    'photo_album'::text AS source_kind,
    'photo_album'::text AS resource_kind,
    e.title::text AS title,
    epa.album_note::text AS description,
    ('/events/' || e.pid::text || '#photos')::text AS url,
    e.topic_tags AS tags,
    e.id AS event_internal_id,
    e.pid AS event_pid,
    e.title::text AS event_title,
    e.starts_at AS event_starts_at,
    e.status::text AS event_status,
    es.pid AS series_pid,
    es.slug::text AS series_slug,
    es.title::text AS series_title,
    NULL::uuid AS speaker_pid,
    NULL::text AS speaker_name,
    false AS speaker_share_slides,
    false AS admin_share_slides_approved,
    false AS speaker_allow_public_slides,
    false AS admin_public_slides_approved,
    false AS is_featured,
    'healthy'::text AS health_status,
    COALESCE(rac.access_count, 0)::bigint AS access_count,
    COALESCE(epa.published_at, e.ends_at, epa.created_at) AS published_at
  FROM public.event_photo_albums epa
  JOIN public.events e ON e.id = epa.event_id
  LEFT JOIN public.event_series es ON es.id = e.series_id
  LEFT JOIN public.resource_access_counters rac
    ON rac.source_kind = 'photo_album' AND rac.target_pid = e.pid
  WHERE epa.visibility = 'public'
    AND e.status IN ('published', 'completed')
    AND EXISTS (
      SELECT 1
      FROM public.event_photos ep
      WHERE ep.event_id = e.id
        AND ep.status = 'active'
    )
)
";

#[derive(Debug, Clone)]
struct CachedFacets {
    fetched_at: Instant,
    facets: Arc<ResourceFacets>,
}

/// Shared 5-minute TTL cache for `GET /api/v1/resources/facets`, invalidated on catalog mutations.
#[derive(Debug, Default)]
pub struct ResourceFacetsCache {
    inner: RwLock<Option<CachedFacets>>,
}

impl ResourceFacetsCache {
    pub async fn get_or_collect(
        &self,
        ctx: &AppContext,
        ttl: Duration,
    ) -> Result<Arc<ResourceFacets>, AppError> {
        {
            let guard = self.inner.read().await;
            if let Some(entry) = guard.as_ref() {
                if entry.fetched_at.elapsed() < ttl {
                    return Ok(Arc::clone(&entry.facets));
                }
            }
        }
        let collected = Arc::new(collect_facets_uncached(&ctx.db).await?);
        let mut guard = self.inner.write().await;
        *guard = Some(CachedFacets {
            fetched_at: Instant::now(),
            facets: Arc::clone(&collected),
        });
        Ok(collected)
    }

    pub async fn invalidate(&self) {
        let mut guard = self.inner.write().await;
        *guard = None;
    }
}

pub async fn invalidate_facets_cache(ctx: &AppContext) {
    if let Some(cache) = ctx.shared_store.get::<Arc<ResourceFacetsCache>>() {
        cache.invalidate().await;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceSort {
    Featured,
    Recent,
    Popular,
}

impl FromStr for ResourceSort {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "" | "featured" => Ok(Self::Featured),
            "recent" => Ok(Self::Recent),
            "popular" => Ok(Self::Popular),
            _ => Err(AppError::validation(
                "sort",
                "invalid_sort",
                "Sort must be featured, recent, or popular.",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceKindFilter {
    Kind(ResourceKind),
    Source(ResourceSourceKind),
}

impl FromStr for ResourceKindFilter {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        let trimmed = raw.trim();
        if let Ok(kind) = ResourceKind::from_str(trimmed) {
            return Ok(Self::Kind(kind));
        }
        if let Ok(source) = ResourceSourceKind::from_str(trimmed) {
            return Ok(Self::Source(source));
        }
        Err(AppError::validation(
            "kind",
            "invalid_value",
            "Unsupported resource kind filter.",
        ))
    }
}

#[derive(Debug, Clone)]
pub struct PublicResourceFilter {
    pub q: Option<String>,
    pub kind: Option<ResourceKindFilter>,
    pub tag: Option<String>,
    pub event_id: Option<Uuid>,
    pub series_id: Option<Uuid>,
    pub featured: Option<bool>,
    pub sort: ResourceSort,
    pub page: u64,
    pub per_page: u64,
}

#[derive(Debug, Clone)]
pub struct ResourceEventRef {
    pub id: Uuid,
    pub title: String,
    pub starts_at: DateTime<FixedOffset>,
}

#[derive(Debug, Clone)]
pub struct ResourceSeriesRef {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct ResourceSpeakerRef {
    pub id: Uuid,
    pub name: String,
    pub public_profile_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResourceCatalogItem {
    pub id: Uuid,
    pub source_kind: ResourceSourceKind,
    pub resource_kind: ResourceKind,
    pub title: String,
    pub description: Option<String>,
    pub url: Option<String>,
    pub slide_download_path: Option<String>,
    pub slide_access_tier: Option<SlideAccessTier>,
    pub can_download: bool,
    pub tags: Vec<String>,
    pub event: Option<ResourceEventRef>,
    pub series: Option<ResourceSeriesRef>,
    pub speaker: Option<ResourceSpeakerRef>,
    pub is_featured: bool,
    pub health_status: ResourceHealthStatus,
    pub access_count: i64,
    pub published_at: DateTime<FixedOffset>,
}

#[derive(Debug, Clone)]
pub struct ResourceCatalogPage {
    pub items: Vec<ResourceCatalogItem>,
    pub total_items: u64,
}

#[derive(Debug, Clone)]
pub struct ResourceKindFacet {
    pub kind: ResourceKind,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct ResourceTagFacet {
    pub tag: String,
    pub label: String,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct ResourceSeriesFacet {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct ResourceEventFacet {
    pub id: Uuid,
    pub title: String,
    pub starts_at: DateTime<FixedOffset>,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct ResourceFacets {
    pub kinds: Vec<ResourceKindFacet>,
    pub tags: Vec<ResourceTagFacet>,
    pub series: Vec<ResourceSeriesFacet>,
    pub events: Vec<ResourceEventFacet>,
}

#[derive(Debug, Clone)]
pub struct AdminCuratedResourceItem {
    pub model: community_resources::Model,
    pub event: Option<ResourceEventRef>,
    pub series: Option<ResourceSeriesRef>,
}

#[derive(Debug, Clone)]
pub struct AdminCuratedResourcePage {
    pub items: Vec<AdminCuratedResourceItem>,
    pub total_items: u64,
}

#[derive(Debug, Clone)]
pub struct AdminResourceReportItem {
    pub report: community_resource_reports::Model,
    pub reporter_pid: Uuid,
    pub reporter_name: String,
    pub resolver_pid: Option<Uuid>,
    pub resolver_name: Option<String>,
    pub target_title: Option<String>,
    pub target_url: Option<String>,
    pub target_health_status: Option<ResourceHealthStatus>,
}

#[derive(Debug, Clone)]
pub struct AdminResourceReportPage {
    pub items: Vec<AdminResourceReportItem>,
    pub total_items: u64,
}

#[derive(Debug, Clone)]
pub struct CreateCuratedResourceInput {
    pub title: String,
    pub description: Option<String>,
    pub resource_kind: CuratedResourceKind,
    pub url: String,
    pub tags: Vec<String>,
    pub event_id: Option<Uuid>,
    pub series_id: Option<Uuid>,
    pub is_featured: bool,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateCuratedResourceInput {
    pub title: Option<String>,
    pub description: Option<Option<String>>,
    pub resource_kind: Option<CuratedResourceKind>,
    pub url: Option<String>,
    pub tags: Option<Vec<String>>,
    pub event_id: Option<Option<Uuid>>,
    pub series_id: Option<Option<Uuid>>,
    pub status: Option<ResourceStatus>,
    pub health_status: Option<ResourceHealthStatus>,
    pub is_featured: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct SubmitReportInput {
    pub source_kind: ResourceSourceKind,
    pub target_pid: Uuid,
    pub reason: ResourceReportReason,
    pub details: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResolveReportInput {
    pub status: ResourceReportStatus,
    pub resolution_note: Option<String>,
    pub health_status: Option<ResourceHealthStatus>,
    pub updated_url: Option<String>,
}

#[derive(Debug, FromQueryResult)]
struct CountRow {
    total: i64,
}

#[derive(Debug, FromQueryResult)]
struct ExistsRow {
    found: bool,
}

#[derive(Debug, FromQueryResult)]
struct CatalogSqlRow {
    pid: Uuid,
    source_kind: String,
    resource_kind: String,
    title: String,
    description: Option<String>,
    url: Option<String>,
    tags_json: JsonValue,
    event_internal_id: Option<i64>,
    event_pid: Option<Uuid>,
    event_title: Option<String>,
    event_starts_at: Option<DateTime<FixedOffset>>,
    event_status: Option<String>,
    series_pid: Option<Uuid>,
    series_slug: Option<String>,
    series_title: Option<String>,
    speaker_pid: Option<Uuid>,
    speaker_name: Option<String>,
    speaker_share_slides: bool,
    admin_share_slides_approved: bool,
    speaker_allow_public_slides: bool,
    admin_public_slides_approved: bool,
    is_featured: bool,
    health_status: String,
    access_count: i64,
    published_at: DateTime<FixedOffset>,
}

#[derive(Debug, FromQueryResult)]
struct AdmittedEventIdRow {
    event_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct KindCountRow {
    resource_kind: String,
    count: i64,
}

#[derive(Debug, FromQueryResult)]
struct TagCountRow {
    tag: String,
    count: i64,
}

#[derive(Debug, FromQueryResult)]
struct SeriesFacetRow {
    pid: Uuid,
    slug: String,
    title: String,
    count: i64,
}

#[derive(Debug, FromQueryResult)]
struct EventFacetRow {
    pid: Uuid,
    title: String,
    starts_at: DateTime<FixedOffset>,
    count: i64,
}

#[derive(Debug, FromQueryResult)]
struct AdminReportSqlRow {
    id: i64,
    pid: Uuid,
    source_kind: String,
    target_pid: Uuid,
    reporter_user_id: i64,
    reason: String,
    details: Option<String>,
    status: String,
    resolved_by: Option<i64>,
    resolved_at: Option<DateTime<FixedOffset>>,
    resolution_note: Option<String>,
    created_at: DateTime<FixedOffset>,
    updated_at: DateTime<FixedOffset>,
    reporter_pid: Uuid,
    reporter_name: String,
    resolver_pid: Option<Uuid>,
    resolver_name: Option<String>,
    target_title: Option<String>,
    target_url: Option<String>,
    target_health_status: Option<String>,
}

#[derive(Debug, FromQueryResult)]
struct StaffEventIdRow {
    event_id: i64,
}

fn summarize_description(source_kind: ResourceSourceKind, raw: Option<String>) -> Option<String> {
    let raw = raw?;
    let collapsed = if source_kind == ResourceSourceKind::EventRecap {
        raw.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| l.trim_start_matches(['#', '-', '*', '>', ' ']))
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        raw.trim().to_string()
    };
    let clean = collapsed.trim();
    if clean.is_empty() {
        return None;
    }
    let char_count = clean.chars().count();
    if char_count <= 280 {
        return Some(clean.to_string());
    }
    let truncated: String = clean.chars().take(277).collect();
    Some(format!("{}...", truncated.trim_end()))
}

fn canonical_tag_label(slug: &str) -> String {
    if let Some((_, label)) = tags::CANONICAL_AWS_FOCUS_TAGS
        .iter()
        .find(|(s, _)| *s == slug)
    {
        return (*label).to_string();
    }
    slug.to_string()
}

/// Paginated federated search & filter across curated guides, links, slides, recordings,
/// companion repos, event recaps, and public `P1-F01` photo albums.
///
/// # Errors
/// Returns validation errors for malformed query filters or database errors.
pub async fn list_public_resources(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    filter: PublicResourceFilter,
) -> Result<ResourceCatalogPage, AppError> {
    let mut conditions: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(raw_q) = filter.q.as_deref() {
        if !raw_q.trim().is_empty() {
            let (folded_pattern, _) = parse_vn_search_patterns(raw_q)?;
            let idx = values.len() + 1;
            values.push(folded_pattern.into());
            conditions.push(format!(
                "(\
                   public.f_vn_fold(c.title) LIKE ${idx} ESCAPE chr(92) \
                   OR public.f_vn_fold(COALESCE(c.description, '')) LIKE ${idx} ESCAPE chr(92) \
                   OR public.f_vn_fold(COALESCE(c.event_title, '')) LIKE ${idx} ESCAPE chr(92) \
                   OR public.f_vn_fold(COALESCE(c.speaker_name, '')) LIKE ${idx} ESCAPE chr(92) \
                   OR EXISTS (\
                     SELECT 1 FROM unnest(c.tags) AS t(tag) \
                     WHERE public.f_vn_fold(t.tag) LIKE ${idx} ESCAPE chr(92)\
                   )\
                 )"
            ));
        }
    }

    if let Some(kind_filter) = filter.kind {
        let idx = values.len() + 1;
        match kind_filter {
            ResourceKindFilter::Kind(kind) => {
                values.push(kind.as_str().into());
                conditions.push(format!("c.resource_kind = ${idx}"));
            }
            ResourceKindFilter::Source(source) => {
                values.push(source.as_str().into());
                conditions.push(format!("c.source_kind = ${idx}"));
            }
        }
    }

    if let Some(raw_tag) = filter.tag.as_deref() {
        if let Some(norm_tag) = tags::normalize_topic_tag_for_field(raw_tag, "tag")? {
            let idx = values.len() + 1;
            values.push(norm_tag.into());
            conditions.push(format!(
                "(c.tags @> ARRAY[${idx}]::text[] \
                  OR EXISTS (\
                    SELECT 1 FROM unnest(c.tags) AS t(tag) \
                    WHERE lower(regexp_replace(btrim(t.tag), '[[:space:]_]+', '-', 'g')) = ${idx}\
                  ))"
            ));
        }
    }

    if let Some(ev_pid) = filter.event_id {
        let idx = values.len() + 1;
        values.push(ev_pid.into());
        conditions.push(format!("c.event_pid = ${idx}"));
    }

    if let Some(series_pid) = filter.series_id {
        let idx = values.len() + 1;
        values.push(series_pid.into());
        conditions.push(format!("c.series_pid = ${idx}"));
    }

    if let Some(featured) = filter.featured {
        let idx = values.len() + 1;
        values.push(featured.into());
        conditions.push(format!("c.is_featured = ${idx}"));
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };

    let count_sql = format!(
        "{FEDERATED_CATALOG_CTE} SELECT COUNT(*)::bigint AS total FROM catalog c{where_clause}"
    );
    let total_items = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        count_sql,
        values.clone(),
    ))
    .one(&ctx.db)
    .await?
    .map_or(0_u64, |r| u64::try_from(r.total.max(0)).unwrap_or(0));

    let order_by = match filter.sort {
        ResourceSort::Featured => "c.is_featured DESC, c.published_at DESC, c.pid DESC",
        ResourceSort::Recent => "c.published_at DESC, c.is_featured DESC, c.pid DESC",
        ResourceSort::Popular => "c.access_count DESC, c.published_at DESC, c.pid DESC",
    };

    let limit_idx = values.len() + 1;
    let offset_idx = values.len() + 2;
    let limit_i64 = i64::try_from(filter.per_page).unwrap_or(24);
    let offset_i64 = i64::try_from(
        filter
            .page
            .saturating_sub(1)
            .saturating_mul(filter.per_page),
    )
    .unwrap_or(i64::MAX);
    values.push(limit_i64.into());
    values.push(offset_i64.into());

    let data_sql = format!(
        "{FEDERATED_CATALOG_CTE} \
         SELECT \
           c.pid, c.source_kind, c.resource_kind, c.title, c.description, c.url, \
           COALESCE(to_jsonb(c.tags), '[]'::jsonb) AS tags_json, \
           c.event_internal_id, c.event_pid, c.event_title, c.event_starts_at, c.event_status, \
           c.series_pid, c.series_slug, c.series_title, \
           c.speaker_pid, c.speaker_name, \
           c.speaker_share_slides, c.admin_share_slides_approved, \
           c.speaker_allow_public_slides, c.admin_public_slides_approved, \
           c.is_featured, c.health_status, c.access_count, c.published_at \
         FROM catalog c{where_clause} \
         ORDER BY {order_by} \
         LIMIT ${limit_idx} OFFSET ${offset_idx}"
    );

    let rows = CatalogSqlRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        data_sql,
        values,
    ))
    .all(&ctx.db)
    .await?;

    // Batch-resolve viewer event admission for any participant-gated slides on this page.
    let active_actor = viewer.filter(|a| a.status == AccountStatus::Active);
    let viewer_is_admin = active_actor.is_some_and(|a| a.role == Role::Admin);
    let mut admitted_events: HashSet<i64> = HashSet::new();
    if let Some(actor) = active_actor.filter(|_| !viewer_is_admin) {
        let mut slide_event_ids: Vec<i64> = rows
            .iter()
            .filter(|r| r.source_kind == ResourceSourceKind::SpeakerSlide.as_str())
            .filter_map(|r| r.event_internal_id)
            .collect();
        slide_event_ids.sort_unstable();
        slide_event_ids.dedup();
        if !slide_event_ids.is_empty() {
            let admitted_rows = AdmittedEventIdRow::find_by_statement(
                Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT DISTINCT ep.event_id AS event_id \
                     FROM public.event_participations ep \
                     WHERE ep.user_id = $1 \
                       AND ep.event_id = ANY($2::bigint[]) \
                       AND ((ep.participation_type = 'attendee' AND ep.status = 'registered') \
                         OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved'))",
                    [actor.id.into(), slide_event_ids.into()],
                ),
            )
            .all(&ctx.db)
            .await?;
            for r in admitted_rows {
                admitted_events.insert(r.event_id);
            }
        }
    }

    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let source_kind = ResourceSourceKind::from_str(&row.source_kind)?;
        let resource_kind = ResourceKind::from_str(&row.resource_kind)?;
        let health_status = ResourceHealthStatus::from_str(&row.health_status)?;
        let raw_tags: Vec<String> = serde_json::from_value(row.tags_json).unwrap_or_default();

        let (slide_access_tier, can_download, slide_download_path) = if source_kind
            == ResourceSourceKind::SpeakerSlide
        {
            let ev_status = row
                .event_status
                .as_deref()
                .and_then(|s| s.parse::<EventStatus>().ok())
                .unwrap_or(EventStatus::Published);
            let is_public = policies::can_download_public_library_slide(
                ev_status,
                "approved",
                row.speaker_share_slides,
                row.admin_share_slides_approved,
                row.speaker_allow_public_slides,
                row.admin_public_slides_approved,
                Some("active"),
            );
            let tier = if is_public {
                SlideAccessTier::PublicAfterEvent
            } else {
                SlideAccessTier::ParticipantOnly
            };
            let allowed = is_public
                || viewer_is_admin
                || row
                    .event_internal_id
                    .is_some_and(|eid| admitted_events.contains(&eid));
            let path = allowed.then(|| format!("/api/v1/resources/slides/{}/download", row.pid));
            (Some(tier), allowed, path)
        } else {
            (None, false, None)
        };

        let event = match (row.event_pid, row.event_title, row.event_starts_at) {
            (Some(id), Some(title), Some(starts_at)) => Some(ResourceEventRef {
                id,
                title,
                starts_at,
            }),
            _ => None,
        };

        let series = match (row.series_pid, row.series_slug, row.series_title) {
            (Some(id), Some(slug), Some(title)) => Some(ResourceSeriesRef { id, slug, title }),
            _ => None,
        };

        let speaker = match (row.speaker_pid, row.speaker_name) {
            (Some(id), Some(name)) => Some(ResourceSpeakerRef {
                id,
                name,
                public_profile_url: Some(format!("/speakers/{id}")),
            }),
            _ => None,
        };

        items.push(ResourceCatalogItem {
            id: row.pid,
            source_kind,
            resource_kind,
            title: row.title,
            description: summarize_description(source_kind, row.description),
            url: row.url,
            slide_download_path,
            slide_access_tier,
            can_download,
            tags: raw_tags,
            event,
            series,
            speaker,
            is_featured: row.is_featured,
            health_status,
            access_count: row.access_count,
            published_at: row.published_at,
        });
    }

    Ok(ResourceCatalogPage { items, total_items })
}

/// Fetch resource library facets (via 5-minute TTL cache when available).
pub async fn get_public_facets(ctx: &AppContext) -> Result<Arc<ResourceFacets>, AppError> {
    if let Some(cache) = ctx.shared_store.get::<Arc<ResourceFacetsCache>>() {
        return cache.get_or_collect(ctx, FACETS_CACHE_TTL).await;
    }
    Ok(Arc::new(collect_facets_uncached(&ctx.db).await?))
}

async fn collect_facets_uncached<C: ConnectionTrait>(db: &C) -> Result<ResourceFacets, AppError> {
    let kind_rows = KindCountRow::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        format!(
            "{FEDERATED_CATALOG_CTE} \
             SELECT c.resource_kind, COUNT(*)::bigint AS count \
             FROM catalog c \
             GROUP BY c.resource_kind \
             ORDER BY count DESC, c.resource_kind ASC"
        ),
    ))
    .all(db)
    .await?;

    let mut kinds = Vec::with_capacity(kind_rows.len());
    for r in kind_rows {
        if let Ok(kind) = ResourceKind::from_str(&r.resource_kind) {
            kinds.push(ResourceKindFacet {
                kind,
                count: r.count,
            });
        }
    }

    let tag_rows = TagCountRow::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        format!(
            "{FEDERATED_CATALOG_CTE} \
             SELECT lower(regexp_replace(btrim(t.tag), '[[:space:]_]+', '-', 'g')) AS tag, \
                    COUNT(*)::bigint AS count \
             FROM catalog c, unnest(c.tags) AS t(tag) \
             WHERE btrim(t.tag) <> '' \
             GROUP BY 1 \
             ORDER BY count DESC, tag ASC \
             LIMIT 32"
        ),
    ))
    .all(db)
    .await?;

    let tags_out = tag_rows
        .into_iter()
        .map(|r| ResourceTagFacet {
            label: canonical_tag_label(&r.tag),
            tag: r.tag,
            count: r.count,
        })
        .collect();

    let series_rows = SeriesFacetRow::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        format!(
            "{FEDERATED_CATALOG_CTE} \
             SELECT c.series_pid AS pid, c.series_slug AS slug, c.series_title AS title, \
                    COUNT(*)::bigint AS count \
             FROM catalog c \
             WHERE c.series_pid IS NOT NULL \
             GROUP BY c.series_pid, c.series_slug, c.series_title \
             ORDER BY count DESC, c.series_title ASC"
        ),
    ))
    .all(db)
    .await?;

    let series_out = series_rows
        .into_iter()
        .map(|r| ResourceSeriesFacet {
            id: r.pid,
            slug: r.slug,
            title: r.title,
            count: r.count,
        })
        .collect();

    let event_rows = EventFacetRow::find_by_statement(Statement::from_string(
        DbBackend::Postgres,
        format!(
            "{FEDERATED_CATALOG_CTE} \
             SELECT c.event_pid AS pid, c.event_title AS title, c.event_starts_at AS starts_at, \
                    COUNT(*)::bigint AS count \
             FROM catalog c \
             WHERE c.event_pid IS NOT NULL \
             GROUP BY c.event_pid, c.event_title, c.event_starts_at \
             ORDER BY c.event_starts_at DESC, count DESC \
             LIMIT 25"
        ),
    ))
    .all(db)
    .await?;

    let events_out = event_rows
        .into_iter()
        .map(|r| ResourceEventFacet {
            id: r.pid,
            title: r.title,
            starts_at: r.starts_at,
            count: r.count,
        })
        .collect();

    Ok(ResourceFacets {
        kinds,
        tags: tags_out,
        series: series_out,
        events: events_out,
    })
}

async fn federated_target_exists_publicly<C: ConnectionTrait>(
    db: &C,
    source_kind: ResourceSourceKind,
    target_pid: Uuid,
) -> Result<bool, AppError> {
    let sql = format!(
        "{FEDERATED_CATALOG_CTE} \
         SELECT EXISTS (SELECT 1 FROM catalog c WHERE c.source_kind = $1 AND c.pid = $2) AS found"
    );
    let row = ExistsRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        [source_kind.as_str().into(), target_pid.into()],
    ))
    .one(db)
    .await?;
    Ok(row.is_some_and(|r| r.found))
}

/// Atomically increment click/access counter for a publicly visible resource (`POST /track`).
///
/// # Errors
/// Returns `404 resource_not_found` if target is missing or not publicly visible.
pub async fn track_resource_access(
    ctx: &AppContext,
    source_kind: ResourceSourceKind,
    target_pid: Uuid,
) -> Result<i64, AppError> {
    if !federated_target_exists_publicly(&ctx.db, source_kind, target_pid).await? {
        return Err(AppError::ResourceNotFound);
    }
    if source_kind.uses_counter_table() {
        resource_access_counters::Model::increment(&ctx.db, source_kind, target_pid).await
    } else {
        community_resources::Model::increment_published_access_count(&ctx.db, target_pid)
            .await?
            .ok_or(AppError::ResourceNotFound)
    }
}

/// Submit a broken/outdated/metadata/inappropriate report on a visible library item.
///
/// Enforces active + verified user account and one open report per `(user, source_kind, target_pid)`.
pub async fn submit_resource_report(
    ctx: &AppContext,
    actor: &Actor,
    user: &users::Model,
    input: SubmitReportInput,
) -> Result<community_resource_reports::Model, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    let clean_details = normalize_optional_report_text("details", input.details)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    if !federated_target_exists_publicly(&tx, input.source_kind, input.target_pid).await? {
        return Err(AppError::ResourceNotFound);
    }

    let mut locked_curated: Option<community_resources::Model> = None;
    if input.source_kind == ResourceSourceKind::CommunityResource {
        locked_curated =
            Some(community_resources::Model::lock_by_pid(&tx, input.target_pid).await?);
    }

    let now = Utc::now().fixed_offset();
    let report = community_resource_reports::Model::insert_open(
        &tx,
        input.source_kind,
        input.target_pid,
        actor.id,
        input.reason,
        clean_details,
        now,
    )
    .await?;

    if input.reason == ResourceReportReason::BrokenLink {
        if let Some(curated) = locked_curated {
            if curated.health_status == ResourceHealthStatus::Healthy.as_str() {
                community_resources::Model::flag_needs_review_if_healthy(&tx, curated.pid, now)
                    .await?;
            }
        }
    }

    tx.commit().await?;
    invalidate_facets_cache(ctx).await;
    realtime::publish(
        ctx,
        RealtimeModule::EventResources,
        "public:resources",
        EventAudience::Public,
    );

    tracing::info!(
        report_pid = %report.pid,
        source_kind = input.source_kind.as_str(),
        target_pid = %input.target_pid,
        reporter_pid = %actor.pid,
        "community resource report submitted"
    );

    Ok(report)
}

async fn hydrate_curated_items<C: ConnectionTrait>(
    db: &C,
    rows: Vec<community_resources::Model>,
) -> Result<Vec<AdminCuratedResourceItem>, AppError> {
    let mut ev_ids: Vec<i64> = rows.iter().filter_map(|r| r.event_id).collect();
    ev_ids.sort_unstable();
    ev_ids.dedup();

    let events_map: HashMap<i64, events::Model> = if ev_ids.is_empty() {
        HashMap::new()
    } else {
        events::Entity::find()
            .filter(events::Column::Id.is_in(ev_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|e| (e.id, e))
            .collect()
    };

    let mut series_ids: Vec<i64> = rows
        .iter()
        .filter_map(|r| {
            r.series_id.or_else(|| {
                r.event_id
                    .and_then(|eid| events_map.get(&eid).and_then(|e| e.series_id))
            })
        })
        .collect();
    series_ids.sort_unstable();
    series_ids.dedup();

    let series_map: HashMap<i64, event_series::Model> = if series_ids.is_empty() {
        HashMap::new()
    } else {
        event_series::Entity::find()
            .filter(event_series::Column::Id.is_in(series_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|s| (s.id, s))
            .collect()
    };

    Ok(rows
        .into_iter()
        .map(|model| {
            let ev_ref = model.event_id.and_then(|eid| events_map.get(&eid));
            let event = ev_ref.map(|e| ResourceEventRef {
                id: e.pid,
                title: e.title.clone(),
                starts_at: e.starts_at,
            });
            let sid = model.series_id.or_else(|| ev_ref.and_then(|e| e.series_id));
            let series = sid
                .and_then(|id| series_map.get(&id))
                .map(|s| ResourceSeriesRef {
                    id: s.pid,
                    slug: s.slug.clone(),
                    title: s.title.clone(),
                });
            AdminCuratedResourceItem {
                model,
                event,
                series,
            }
        })
        .collect())
}

/// Organizer/Admin listing of curated `community_resources` (includes archived & broken items).
#[allow(clippy::too_many_arguments)]
pub async fn list_admin_curated_resources(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Option<Uuid>,
    status: Option<ResourceStatus>,
    health_status: Option<ResourceHealthStatus>,
    q: Option<String>,
    page: u64,
    page_size: u64,
) -> Result<AdminCuratedResourcePage, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let mut scoped_event_ids: Option<Vec<i64>> = None;
    if let Some(ev_pid) = event_pid {
        let ev = events::Model::find_by_pid(&ctx.db, ev_pid)
            .await?
            .ok_or(AppError::NotFound)?;
        let ev_status = ev.status_enum()?;
        if actor.role != Role::Admin {
            event_staff::require_event_access(
                &ctx.db,
                ev.id,
                ev_status,
                actor,
                EventStaffRole::CoOrganizer,
            )
            .await?;
        }
        scoped_event_ids = Some(vec![ev.id]);
    } else if actor.role != Role::Admin {
        let assigned = StaffEventIdRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT esa.event_id AS event_id \
             FROM public.event_staff_assignments esa \
             WHERE esa.user_id = $1 \
               AND esa.status = 'active' \
               AND esa.staff_role = 'co_organizer' \
               AND esa.event_id IS NOT NULL \
             ORDER BY esa.event_id ASC",
            [actor.id.into()],
        ))
        .all(&ctx.db)
        .await?;
        let ids: Vec<i64> = assigned.into_iter().map(|r| r.event_id).collect();
        if ids.is_empty() {
            return Ok(AdminCuratedResourcePage {
                items: Vec::new(),
                total_items: 0,
            });
        }
        scoped_event_ids = Some(ids);
    }

    let mut conditions: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(eids) = scoped_event_ids {
        let idx = values.len() + 1;
        values.push(eids.into());
        conditions.push(format!("cr.event_id = ANY(${idx}::bigint[])"));
    }

    if let Some(st) = status {
        let idx = values.len() + 1;
        values.push(st.as_str().into());
        conditions.push(format!("cr.status = ${idx}"));
    }

    if let Some(hs) = health_status {
        let idx = values.len() + 1;
        values.push(hs.as_str().into());
        conditions.push(format!("cr.health_status = ${idx}"));
    }

    if let Some(raw_q) = q.as_deref() {
        if !raw_q.trim().is_empty() {
            let (folded, _) = parse_vn_search_patterns(raw_q)?;
            let idx = values.len() + 1;
            values.push(folded.into());
            conditions.push(format!(
                "(public.f_vn_fold(cr.title || ' ' || COALESCE(cr.description, '')) LIKE ${idx} ESCAPE chr(92) \
                  OR EXISTS (SELECT 1 FROM unnest(cr.tags) AS t(tag) WHERE public.f_vn_fold(t.tag) LIKE ${idx} ESCAPE chr(92)))"
            ));
        }
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };

    let count_sql = format!(
        "SELECT COUNT(*)::bigint AS total FROM public.community_resources cr{where_clause}"
    );
    let total_items = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        count_sql,
        values.clone(),
    ))
    .one(&ctx.db)
    .await?
    .map_or(0_u64, |r| u64::try_from(r.total.max(0)).unwrap_or(0));

    let limit_idx = values.len() + 1;
    let offset_idx = values.len() + 2;
    let limit_i64 = i64::try_from(page_size).unwrap_or(25);
    let offset_i64 =
        i64::try_from(page.saturating_sub(1).saturating_mul(page_size)).unwrap_or(i64::MAX);
    values.push(limit_i64.into());
    values.push(offset_i64.into());

    let mut select_sql = String::from("SELECT cr.* FROM public.community_resources cr");
    let _ = write!(
        select_sql,
        "{where_clause} ORDER BY cr.is_featured DESC, cr.updated_at DESC, cr.id DESC LIMIT ${limit_idx} OFFSET ${offset_idx}"
    );
    let models = community_resources::Entity::find()
        .from_raw_sql(Statement::from_sql_and_values(
            DbBackend::Postgres,
            select_sql,
            values,
        ))
        .all(&ctx.db)
        .await?;

    let items = hydrate_curated_items(&ctx.db, models).await?;
    Ok(AdminCuratedResourcePage { items, total_items })
}

/// Create a curated resource (`Admin` globally or per-event; `CoOrganizer` scoped to assigned event).
pub async fn create_curated_resource(
    ctx: &AppContext,
    actor: &Actor,
    input: CreateCuratedResourceInput,
) -> Result<AdminCuratedResourceItem, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let title = normalize_title(&input.title)?;
    let description = normalize_description(input.description)?;
    let url = normalize_resource_url(&input.url)?;
    let cleaned_tags = normalize_resource_tags(input.tags)?;

    let tx = begin_locking_tx(&ctx.db).await?;

    let resolved_event_id = match input.event_id {
        Some(ev_pid) => {
            let ev = events::Entity::find()
                .filter(events::Column::Pid.eq(ev_pid))
                .lock_shared()
                .one(&tx)
                .await?
                .ok_or(AppError::NotFound)?;
            if actor.role != Role::Admin {
                let role =
                    event_staff::lock_event_staff_role_in_tx(&tx, ev.id, ev.status_enum()?, actor)
                        .await?;
                if !policies::can_manage_community_resource(actor, Some(ev.id), role) {
                    return Err(AppError::Forbidden);
                }
            }
            Some(ev.id)
        }
        None => {
            if !policies::can_manage_community_resource(actor, None, None) {
                return Err(AppError::Forbidden);
            }
            None
        }
    };

    let resolved_series_id = match input.series_id {
        Some(spid) => {
            let s = event_series::Entity::find()
                .filter(event_series::Column::Pid.eq(spid))
                .lock_shared()
                .one(&tx)
                .await?
                .ok_or(AppError::EventSeriesNotFound)?;
            Some(s.id)
        }
        None => None,
    };

    let now = Utc::now().fixed_offset();
    let created = community_resources::Model::insert_curated(
        &tx,
        NewCuratedResourceParams {
            title,
            description,
            resource_kind: input.resource_kind,
            url,
            tags: cleaned_tags,
            event_id: resolved_event_id,
            series_id: resolved_series_id,
            is_featured: input.is_featured,
            created_by: actor.id,
            now,
        },
    )
    .await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        created.pid,
        AuditPayload::CommunityResourceCreated {
            resource_pid: created.pid,
            resource_kind: created.resource_kind.clone(),
            event_id: input.event_id,
            series_id: input.series_id,
            is_featured: created.is_featured,
        },
    )
    .await?;

    tx.commit().await?;
    invalidate_facets_cache(ctx).await;
    realtime::publish(
        ctx,
        RealtimeModule::EventResources,
        "public:resources",
        EventAudience::Public,
    );
    if let Some(ev_pid) = input.event_id {
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::EventResources,
            ev_pid,
            format!("event:{ev_pid}:resources"),
            EventAudience::Public,
        );
    }
    realtime::notify_audit_logged(ctx);

    let mut hydrated = hydrate_curated_items(&ctx.db, vec![created]).await?;
    hydrated
        .pop()
        .ok_or_else(|| AppError::Internal("created resource missing".into()))
}

/// Update curated resource metadata, featured flag, health status, or archive status.
pub async fn update_curated_resource(
    ctx: &AppContext,
    actor: &Actor,
    resource_pid: Uuid,
    input: UpdateCuratedResourceInput,
) -> Result<AdminCuratedResourceItem, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let title = input.title.as_deref().map(normalize_title).transpose()?;
    let description = normalize_description_patch(input.description)?;
    let url = input
        .url
        .as_deref()
        .map(normalize_resource_url)
        .transpose()?;
    let cleaned_tags = input.tags.map(normalize_resource_tags).transpose()?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let existing = community_resources::Model::lock_by_pid(&tx, resource_pid).await?;

    // Check caller authorization on the existing resource.
    if actor.role != Role::Admin {
        let Some(existing_eid) = existing.event_id else {
            return Err(AppError::Forbidden);
        };
        let existing_ev = events::Entity::find_by_id(existing_eid)
            .lock_shared()
            .one(&tx)
            .await?
            .ok_or(AppError::NotFound)?;
        let role = event_staff::lock_event_staff_role_in_tx(
            &tx,
            existing_ev.id,
            existing_ev.status_enum()?,
            actor,
        )
        .await?;
        if !policies::can_manage_community_resource(actor, Some(existing_ev.id), role) {
            return Err(AppError::Forbidden);
        }
    }

    let resolved_event_patch: Option<Option<i64>> = match input.event_id {
        None => None,
        Some(None) => {
            if !policies::can_manage_community_resource(actor, None, None) {
                return Err(AppError::Forbidden);
            }
            Some(None)
        }
        Some(Some(new_ev_pid)) => {
            let ev = events::Entity::find()
                .filter(events::Column::Pid.eq(new_ev_pid))
                .lock_shared()
                .one(&tx)
                .await?
                .ok_or(AppError::NotFound)?;
            if actor.role != Role::Admin {
                let role =
                    event_staff::lock_event_staff_role_in_tx(&tx, ev.id, ev.status_enum()?, actor)
                        .await?;
                if !policies::can_manage_community_resource(actor, Some(ev.id), role) {
                    return Err(AppError::Forbidden);
                }
            }
            Some(Some(ev.id))
        }
    };

    let resolved_series_patch: Option<Option<i64>> = match input.series_id {
        None => None,
        Some(None) => Some(None),
        Some(Some(spid)) => {
            let s = event_series::Entity::find()
                .filter(event_series::Column::Pid.eq(spid))
                .lock_shared()
                .one(&tx)
                .await?
                .ok_or(AppError::EventSeriesNotFound)?;
            Some(Some(s.id))
        }
    };

    let prev_status = existing.status_enum()?;
    let now = Utc::now().fixed_offset();
    let updated = existing
        .into_active_model()
        .apply_patch(
            &tx,
            UpdateCuratedResourceParams {
                title,
                description,
                resource_kind: input.resource_kind,
                url,
                tags: cleaned_tags,
                event_id: resolved_event_patch,
                series_id: resolved_series_patch,
                status: input.status,
                health_status: input.health_status,
                is_featured: input.is_featured,
                updated_by: actor.id,
            },
            now,
        )
        .await?;

    let audit_event_pid = match updated.event_id {
        Some(eid) => events::Entity::find_by_id(eid)
            .one(&tx)
            .await?
            .map(|e| e.pid),
        None => None,
    };

    let payload = if updated.status_enum()? == ResourceStatus::Archived
        && prev_status != ResourceStatus::Archived
    {
        AuditPayload::CommunityResourceArchived {
            resource_pid: updated.pid,
            event_id: audit_event_pid,
        }
    } else {
        AuditPayload::CommunityResourceUpdated {
            resource_pid: updated.pid,
            status: updated.status.clone(),
            health_status: updated.health_status.clone(),
            is_featured: updated.is_featured,
            event_id: audit_event_pid,
        }
    };

    AuditModel::record_in_tx(&tx, actor.id, updated.pid, payload).await?;
    tx.commit().await?;
    invalidate_facets_cache(ctx).await;
    realtime::publish(
        ctx,
        RealtimeModule::EventResources,
        "public:resources",
        EventAudience::Public,
    );
    if let Some(ev_pid) = audit_event_pid {
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::EventResources,
            ev_pid,
            format!("event:{ev_pid}:resources"),
            EventAudience::Public,
        );
    }
    realtime::notify_audit_logged(ctx);

    let mut hydrated = hydrate_curated_items(&ctx.db, vec![updated]).await?;
    hydrated
        .pop()
        .ok_or_else(|| AppError::Internal("updated resource missing".into()))
}

/// Admin queue of reported broken/outdated/inappropriate resources.
pub async fn list_admin_resource_reports(
    ctx: &AppContext,
    status_filter: Option<ResourceReportStatus>,
    source_kind_filter: Option<ResourceSourceKind>,
    page: u64,
    page_size: u64,
) -> Result<AdminResourceReportPage, AppError> {
    let mut conditions: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(st) = status_filter {
        let idx = values.len() + 1;
        values.push(st.as_str().into());
        conditions.push(format!("r.status = ${idx}"));
    }

    if let Some(sk) = source_kind_filter {
        let idx = values.len() + 1;
        values.push(sk.as_str().into());
        conditions.push(format!("r.source_kind = ${idx}"));
    }

    let where_clause = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };

    let count_sql = format!(
        "SELECT COUNT(*)::bigint AS total FROM public.community_resource_reports r{where_clause}"
    );
    let total_items = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        count_sql,
        values.clone(),
    ))
    .one(&ctx.db)
    .await?
    .map_or(0_u64, |r| u64::try_from(r.total.max(0)).unwrap_or(0));

    let limit_idx = values.len() + 1;
    let offset_idx = values.len() + 2;
    let limit_i64 = i64::try_from(page_size).unwrap_or(25);
    let offset_i64 =
        i64::try_from(page.saturating_sub(1).saturating_mul(page_size)).unwrap_or(i64::MAX);
    values.push(limit_i64.into());
    values.push(offset_i64.into());

    let items = query_hydrated_reports(
        &ctx.db,
        &format!(
            "{where_clause} \
             ORDER BY CASE WHEN r.status = 'open' THEN 0 ELSE 1 END ASC, r.created_at DESC, r.id DESC \
             LIMIT ${limit_idx} OFFSET ${offset_idx}"
        ),
        values,
    )
    .await?;

    Ok(AdminResourceReportPage { items, total_items })
}

async fn query_hydrated_reports<C: ConnectionTrait>(
    db: &C,
    tail_sql: &str,
    values: Vec<Value>,
) -> Result<Vec<AdminResourceReportItem>, AppError> {
    let data_sql = format!(
        "SELECT \
           r.id, r.pid, r.source_kind, r.target_pid, r.reporter_user_id, r.reason, r.details, \
           r.status, r.resolved_by, r.resolved_at, r.resolution_note, r.created_at, r.updated_at, \
           rep.pid AS reporter_pid, rep.name::text AS reporter_name, \
           res.pid AS resolver_pid, res.name::text AS resolver_name, \
           COALESCE(cr.title::text, ss.topic_title::text, ev.title::text) AS target_title, \
           CASE \
             WHEN r.source_kind = 'community_resource' THEN cr.url::text \
             WHEN r.source_kind = 'speaker_recording' THEN ss.recording_url::text \
             WHEN r.source_kind = 'speaker_repo' THEN ss.repo_url::text \
             WHEN r.source_kind = 'event_recording' THEN ev.recording_url::text \
             WHEN r.source_kind = 'event_recap' THEN ('/events/' || ev.pid::text || '#materials')::text \
             WHEN r.source_kind = 'photo_album' THEN ('/events/' || ev.pid::text || '#photos')::text \
             ELSE NULL::text \
           END AS target_url, \
           cr.health_status::text AS target_health_status \
         FROM public.community_resource_reports r \
         JOIN public.users rep ON rep.id = r.reporter_user_id \
         LEFT JOIN public.users res ON res.id = r.resolved_by \
         LEFT JOIN public.community_resources cr \
           ON r.source_kind = 'community_resource' AND cr.pid = r.target_pid \
         LEFT JOIN public.speaker_submissions ss \
           ON r.source_kind IN ('speaker_slide', 'speaker_recording', 'speaker_repo') AND ss.pid = r.target_pid \
         LEFT JOIN public.events ev \
           ON r.source_kind IN ('event_recording', 'event_recap', 'photo_album') AND ev.pid = r.target_pid\
         {tail_sql}"
    );

    let rows = AdminReportSqlRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        data_sql,
        values,
    ))
    .all(db)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| {
            let target_health_status = row
                .target_health_status
                .as_deref()
                .and_then(|s| ResourceHealthStatus::from_str(s).ok());
            AdminResourceReportItem {
                report: community_resource_reports::Model {
                    id: row.id,
                    pid: row.pid,
                    source_kind: row.source_kind,
                    target_pid: row.target_pid,
                    reporter_user_id: row.reporter_user_id,
                    reason: row.reason,
                    details: row.details,
                    status: row.status,
                    resolved_by: row.resolved_by,
                    resolved_at: row.resolved_at,
                    resolution_note: row.resolution_note,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                },
                reporter_pid: row.reporter_pid,
                reporter_name: row.reporter_name,
                resolver_pid: row.resolver_pid,
                resolver_name: row.resolver_name,
                target_title: row.target_title,
                target_url: row.target_url,
                target_health_status,
            }
        })
        .collect())
}

/// Resolve or dismiss an open resource report, optionally updating the linked curated resource URL
/// and health status in the same atomic transaction (`Admin` only).
pub async fn resolve_resource_report(
    ctx: &AppContext,
    admin: &Actor,
    report_pid: Uuid,
    input: ResolveReportInput,
) -> Result<AdminResourceReportItem, AppError> {
    if admin.role != Role::Admin || admin.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if input.status == ResourceReportStatus::Open {
        return Err(AppError::validation(
            "status",
            "invalid_value",
            "Resolution status must be resolved or dismissed.",
        ));
    }
    let resolution_note = normalize_optional_report_text("resolution_note", input.resolution_note)?;
    let validated_updated_url = input
        .updated_url
        .as_deref()
        .map(normalize_resource_url)
        .transpose()?;

    // Pre-read report target to preserve global lock order (`community_resources` -> `community_resource_reports`).
    let pre_report = community_resource_reports::Entity::find()
        .filter(community_resource_reports::Column::Pid.eq(report_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::ResourceNotFound)?;
    let pre_source_kind = ResourceSourceKind::from_str(&pre_report.source_kind)?;
    if pre_source_kind != ResourceSourceKind::CommunityResource
        && (validated_updated_url.is_some() || input.health_status.is_some())
    {
        return Err(AppError::validation(
            "health_status",
            "unsupported_target",
            "URL and health_status updates apply only to curated community resources.",
        ));
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let locked_curated = if pre_source_kind == ResourceSourceKind::CommunityResource {
        community_resources::Model::find_by_pid(&tx, pre_report.target_pid)
            .await?
            .map(|m| m.pid)
    } else {
        None
    };
    let locked_curated_model = match locked_curated {
        Some(pid) => Some(community_resources::Model::lock_by_pid(&tx, pid).await?),
        None => None,
    };

    let report = community_resource_reports::Model::lock_by_pid(&tx, report_pid).await?;
    if report.status != ResourceReportStatus::Open.as_str() {
        return Err(AppError::InvalidStateTransition {
            from: report.status,
            to: input.status.as_str().to_string(),
        });
    }

    let source_kind = ResourceSourceKind::from_str(&report.source_kind)?;
    let now = Utc::now().fixed_offset();
    let updated_report = report
        .into_active_model()
        .resolve(&tx, input.status, admin.id, resolution_note.clone(), now)
        .await?;

    if let Some(curated) = locked_curated_model {
        let next_health = if let Some(explicit) = input.health_status {
            Some(explicit)
        } else if curated.health_status == ResourceHealthStatus::NeedsReview.as_str()
            && !community_resource_reports::Model::has_open_broken_link_for_target(
                &tx,
                source_kind,
                curated.pid,
            )
            .await?
        {
            Some(ResourceHealthStatus::Healthy)
        } else {
            None
        };

        if next_health.is_some() || validated_updated_url.is_some() {
            curated
                .into_active_model()
                .apply_patch(
                    &tx,
                    UpdateCuratedResourceParams {
                        url: validated_updated_url,
                        health_status: next_health,
                        updated_by: admin.id,
                        ..Default::default()
                    },
                    now,
                )
                .await?;
        }
    }

    AuditModel::record_in_tx(
        &tx,
        admin.id,
        updated_report.pid,
        AuditPayload::CommunityResourceReportResolved {
            report_pid: updated_report.pid,
            source_kind: updated_report.source_kind.clone(),
            target_pid: updated_report.target_pid,
            outcome_status: updated_report.status.clone(),
            resolution_note,
        },
    )
    .await?;

    tx.commit().await?;
    invalidate_facets_cache(ctx).await;
    realtime::publish(
        ctx,
        RealtimeModule::EventResources,
        "public:resources",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);

    query_hydrated_reports(
        &ctx.db,
        " WHERE r.pid = $1 LIMIT 1",
        vec![updated_report.pid.into()],
    )
    .await?
    .into_iter()
    .next()
    .ok_or(AppError::ResourceNotFound)
}
