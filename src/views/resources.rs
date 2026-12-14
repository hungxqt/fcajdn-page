//! Request and response DTOs for Community Resource Library (`P4-F02`, `ts-rs` exported).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    extractors::valid_json::{
        double_option, multi_line_opt, single_line, single_line_nonempty_opt, single_line_present,
    },
    models::{
        community_resource_reports::{ResourceReportReason, ResourceReportStatus},
        community_resources::{
            CuratedResourceKind, ResourceHealthStatus, ResourceKind, ResourceSourceKind,
            ResourceStatus, SlideAccessTier,
        },
    },
    services::resources::{
        AdminCuratedResourceItem, AdminResourceReportItem, ResourceCatalogItem, ResourceEventFacet,
        ResourceEventRef, ResourceFacets, ResourceKindFacet, ResourceSeriesFacet,
        ResourceSeriesRef, ResourceSpeakerRef, ResourceTagFacet,
    },
    views::common::rfc3339,
};

/// Event reference embedded on public and admin resource views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceEventRefView {
    pub id: Uuid,
    pub title: String,
    pub starts_at: String,
}

impl From<ResourceEventRef> for ResourceEventRefView {
    fn from(value: ResourceEventRef) -> Self {
        Self {
            id: value.id,
            title: value.title,
            starts_at: rfc3339(value.starts_at),
        }
    }
}

/// Series reference embedded on public and admin resource views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceSeriesRefView {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
}

impl From<ResourceSeriesRef> for ResourceSeriesRefView {
    fn from(value: ResourceSeriesRef) -> Self {
        Self {
            id: value.id,
            slug: value.slug,
            title: value.title,
        }
    }
}

/// Speaker attribution embedded on speaker-derived resource items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceSpeakerRefView {
    pub id: Uuid,
    pub name: String,
    pub public_profile_url: Option<String>,
}

impl From<ResourceSpeakerRef> for ResourceSpeakerRefView {
    fn from(value: ResourceSpeakerRef) -> Self {
        Self {
            id: value.id,
            name: value.name,
            public_profile_url: value.public_profile_url,
        }
    }
}

/// Federated public item returned by `GET /api/v1/resources`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceLibraryItemView {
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
    pub event: Option<ResourceEventRefView>,
    pub series: Option<ResourceSeriesRefView>,
    pub speaker: Option<ResourceSpeakerRefView>,
    pub is_featured: bool,
    pub health_status: ResourceHealthStatus,
    #[ts(type = "number")]
    pub access_count: i64,
    pub published_at: String,
}

impl From<ResourceCatalogItem> for ResourceLibraryItemView {
    fn from(value: ResourceCatalogItem) -> Self {
        Self {
            id: value.id,
            source_kind: value.source_kind,
            resource_kind: value.resource_kind,
            title: value.title,
            description: value.description,
            url: value.url,
            slide_download_path: value.slide_download_path,
            slide_access_tier: value.slide_access_tier,
            can_download: value.can_download,
            tags: value.tags,
            event: value.event.map(Into::into),
            series: value.series.map(Into::into),
            speaker: value.speaker.map(Into::into),
            is_featured: value.is_featured,
            health_status: value.health_status,
            access_count: value.access_count,
            published_at: rfc3339(value.published_at),
        }
    }
}

/// Kind filter count for `GET /api/v1/resources/facets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceKindFacetView {
    pub kind: ResourceKind,
    #[ts(type = "number")]
    pub count: i64,
}

impl From<ResourceKindFacet> for ResourceKindFacetView {
    fn from(value: ResourceKindFacet) -> Self {
        Self {
            kind: value.kind,
            count: value.count,
        }
    }
}

/// Tag filter count for `GET /api/v1/resources/facets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceTagFacetView {
    pub tag: String,
    pub label: String,
    #[ts(type = "number")]
    pub count: i64,
}

impl From<ResourceTagFacet> for ResourceTagFacetView {
    fn from(value: ResourceTagFacet) -> Self {
        Self {
            tag: value.tag,
            label: value.label,
            count: value.count,
        }
    }
}

/// Series filter count for `GET /api/v1/resources/facets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceSeriesFacetView {
    pub id: Uuid,
    pub slug: String,
    pub title: String,
    #[ts(type = "number")]
    pub count: i64,
}

impl From<ResourceSeriesFacet> for ResourceSeriesFacetView {
    fn from(value: ResourceSeriesFacet) -> Self {
        Self {
            id: value.id,
            slug: value.slug,
            title: value.title,
            count: value.count,
        }
    }
}

/// Event filter count for `GET /api/v1/resources/facets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceEventFacetView {
    pub id: Uuid,
    pub title: String,
    pub starts_at: String,
    #[ts(type = "number")]
    pub count: i64,
}

impl From<ResourceEventFacet> for ResourceEventFacetView {
    fn from(value: ResourceEventFacet) -> Self {
        Self {
            id: value.id,
            title: value.title,
            starts_at: rfc3339(value.starts_at),
            count: value.count,
        }
    }
}

/// Response of `GET /api/v1/resources/facets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceFacetsView {
    pub kinds: Vec<ResourceKindFacetView>,
    pub tags: Vec<ResourceTagFacetView>,
    pub series: Vec<ResourceSeriesFacetView>,
    pub events: Vec<ResourceEventFacetView>,
}

impl From<&ResourceFacets> for ResourceFacetsView {
    fn from(value: &ResourceFacets) -> Self {
        Self {
            kinds: value.kinds.iter().cloned().map(Into::into).collect(),
            tags: value.tags.iter().cloned().map(Into::into).collect(),
            series: value.series.iter().cloned().map(Into::into).collect(),
            events: value.events.iter().cloned().map(Into::into).collect(),
        }
    }
}

/// Response of `POST /api/v1/resources/{source_kind}/{target_pid}/track`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceTrackResponseView {
    pub source_kind: ResourceSourceKind,
    pub id: Uuid,
    #[ts(type = "number")]
    pub access_count: i64,
}

/// Request body of `POST /api/v1/resources/reports`.
#[derive(Debug, Clone, Deserialize, Serialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateResourceReportRequest {
    pub source_kind: ResourceSourceKind,
    pub target_pid: Uuid,
    pub reason: ResourceReportReason,
    #[ts(optional)]
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub details: Option<String>,
}

/// Response of `POST /api/v1/resources/reports`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ResourceReportReceiptView {
    pub id: Uuid,
    pub source_kind: ResourceSourceKind,
    pub target_pid: Uuid,
    pub reason: ResourceReportReason,
    pub status: ResourceReportStatus,
    pub created_at: String,
}

impl ResourceReportReceiptView {
    /// Convert a report row into a receipt view.
    ///
    /// # Errors
    /// Propagates enum parsing failures as `AppError`.
    pub fn try_from_model(
        model: &crate::models::community_resource_reports::Model,
    ) -> Result<Self, crate::errors::AppError> {
        Ok(Self {
            id: model.pid,
            source_kind: model.source_kind.parse()?,
            target_pid: model.target_pid,
            reason: model.reason.parse()?,
            status: model.status.parse()?,
            created_at: rfc3339(model.created_at),
        })
    }
}

/// Request body of `POST /api/v1/admin/resources`.
#[derive(Debug, Clone, Deserialize, Serialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateCuratedResourceRequest {
    #[serde(deserialize_with = "single_line")]
    pub title: String,
    #[ts(optional)]
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub description: Option<String>,
    pub resource_kind: CuratedResourceKind,
    #[serde(deserialize_with = "single_line")]
    pub url: String,
    #[ts(optional, as = "Option<Vec<String>>")]
    #[serde(default)]
    pub tags: Vec<String>,
    #[ts(optional)]
    #[serde(default)]
    pub event_id: Option<Uuid>,
    #[ts(optional)]
    #[serde(default)]
    pub series_id: Option<Uuid>,
    #[ts(optional)]
    #[serde(default)]
    pub is_featured: Option<bool>,
}

/// Request body of `PATCH /api/v1/admin/resources/{id}`.
#[derive(Debug, Clone, Default, Deserialize, Serialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateCuratedResourceRequest {
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_present")]
    pub title: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub description: Option<Option<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub resource_kind: Option<CuratedResourceKind>,
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_present")]
    pub url: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub event_id: Option<Option<Uuid>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub series_id: Option<Option<Uuid>>,
    #[ts(optional)]
    #[serde(default)]
    pub status: Option<ResourceStatus>,
    #[ts(optional)]
    #[serde(default)]
    pub health_status: Option<ResourceHealthStatus>,
    #[ts(optional)]
    #[serde(default)]
    pub is_featured: Option<bool>,
}

impl UpdateCuratedResourceRequest {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.description.is_none()
            && self.resource_kind.is_none()
            && self.url.is_none()
            && self.tags.is_none()
            && self.event_id.is_none()
            && self.series_id.is_none()
            && self.status.is_none()
            && self.health_status.is_none()
            && self.is_featured.is_none()
    }
}

/// Organizer/Admin view of a curated `community_resources` entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminCuratedResourceView {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub resource_kind: CuratedResourceKind,
    pub url: String,
    pub tags: Vec<String>,
    pub event: Option<ResourceEventRefView>,
    pub series: Option<ResourceSeriesRefView>,
    pub status: ResourceStatus,
    pub health_status: ResourceHealthStatus,
    pub is_featured: bool,
    #[ts(type = "number")]
    pub access_count: i64,
    pub published_at: String,
    pub created_at: String,
    pub updated_at: String,
}

impl AdminCuratedResourceView {
    /// Convert a hydrated curated resource row into `AdminCuratedResourceView`.
    ///
    /// # Errors
    /// Propagates enum parsing failures as `AppError`.
    pub fn try_from_item(item: AdminCuratedResourceItem) -> Result<Self, crate::errors::AppError> {
        Ok(Self {
            id: item.model.pid,
            title: item.model.title,
            description: item.model.description,
            resource_kind: item.model.resource_kind.parse()?,
            url: item.model.url,
            tags: item.model.tags,
            event: item.event.map(Into::into),
            series: item.series.map(Into::into),
            status: item.model.status.parse()?,
            health_status: item.model.health_status.parse()?,
            is_featured: item.model.is_featured,
            access_count: item.model.access_count,
            published_at: rfc3339(item.model.published_at),
            created_at: rfc3339(item.model.created_at),
            updated_at: rfc3339(item.model.updated_at),
        })
    }
}

/// Admin report queue entry (`GET /api/v1/admin/resources/reports`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminResourceReportView {
    pub id: Uuid,
    pub source_kind: ResourceSourceKind,
    pub target_pid: Uuid,
    pub target_title: Option<String>,
    pub target_url: Option<String>,
    pub target_health_status: Option<ResourceHealthStatus>,
    pub reason: ResourceReportReason,
    pub details: Option<String>,
    pub status: ResourceReportStatus,
    pub reporter_id: Uuid,
    pub reporter_name: String,
    pub resolved_by_id: Option<Uuid>,
    pub resolved_by_name: Option<String>,
    pub resolved_at: Option<String>,
    pub resolution_note: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl AdminResourceReportView {
    /// Convert a hydrated report row into `AdminResourceReportView`.
    ///
    /// # Errors
    /// Propagates enum parsing failures as `AppError`.
    pub fn try_from_item(item: AdminResourceReportItem) -> Result<Self, crate::errors::AppError> {
        Ok(Self {
            id: item.report.pid,
            source_kind: item.report.source_kind.parse()?,
            target_pid: item.report.target_pid,
            target_title: item.target_title,
            target_url: item.target_url,
            target_health_status: item.target_health_status,
            reason: item.report.reason.parse()?,
            details: item.report.details,
            status: item.report.status.parse()?,
            reporter_id: item.reporter_pid,
            reporter_name: item.reporter_name,
            resolved_by_id: item.resolver_pid,
            resolved_by_name: item.resolver_name,
            resolved_at: item.report.resolved_at.map(rfc3339),
            resolution_note: item.report.resolution_note,
            created_at: rfc3339(item.report.created_at),
            updated_at: rfc3339(item.report.updated_at),
        })
    }
}

/// Request body of `PATCH /api/v1/admin/resources/reports/{id}`.
#[derive(Debug, Clone, Deserialize, Serialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct ResolveResourceReportRequest {
    pub status: ResourceReportStatus,
    #[ts(optional)]
    #[serde(default, deserialize_with = "multi_line_opt")]
    pub resolution_note: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub health_status: Option<ResourceHealthStatus>,
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_nonempty_opt")]
    pub updated_url: Option<String>,
}
