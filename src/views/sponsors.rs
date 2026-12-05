//! Request and response DTOs for Sponsors & Partners Management (`P3-F01`, `ts-rs` exported).

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;
use validator::Validate;

use crate::{
    extractors::valid_json::{
        double_option, single_line_opt, single_line_present, Validatable,
    },
    models::{
        event_sponsors::ResolvedEventSponsorRow,
        sponsor_logos::{public_logo_url, Model as SponsorLogoModel},
        sponsors::{
            CommunityPartnerTier, EventSponsorTier, Model as SponsorModel, SponsorStatus,
        },
    },
    services::sponsors::HydratedSponsor,
    views::common::rfc3339,
};

/// Public sponsor card metadata shared across event sponsor lists and community partner strips.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PublicSponsorView {
    #[ts(type = "string")]
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub website_url: Option<String>,
    pub promo_url: Option<String>,
    pub promo_label: Option<String>,
    pub logo_url: Option<String>,
    pub logo_width: Option<i32>,
    pub logo_height: Option<i32>,
}

impl PublicSponsorView {
    #[must_use]
    pub fn from_models(sponsor: &SponsorModel, active_logo: Option<&SponsorLogoModel>) -> Self {
        Self {
            id: sponsor.pid,
            name: sponsor.name.clone(),
            description: sponsor.description.clone(),
            website_url: sponsor.website_url.clone(),
            promo_url: sponsor.promo_url.clone(),
            promo_label: sponsor.promo_label.clone(),
            logo_url: active_logo.map(|l| public_logo_url(sponsor.pid, l.pid)),
            logo_width: active_logo.map(|l| l.width),
            logo_height: active_logo.map(|l| l.height),
        }
    }
}

/// Active community partner item returned by `GET /api/v1/community-partners`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CommunityPartnerView {
    #[ts(type = "string")]
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub website_url: Option<String>,
    pub promo_url: Option<String>,
    pub promo_label: Option<String>,
    pub logo_url: Option<String>,
    pub logo_width: Option<i32>,
    pub logo_height: Option<i32>,
    pub community_partner_tier: CommunityPartnerTier,
    pub community_display_order: i32,
}

impl CommunityPartnerView {
    #[must_use]
    pub fn from_hydrated(item: &HydratedSponsor) -> Option<Self> {
        let tier = item
            .sponsor
            .community_partner_tier
            .as_deref()
            .and_then(|s| s.parse::<CommunityPartnerTier>().ok())?;
        let base = PublicSponsorView::from_models(&item.sponsor, item.active_logo.as_ref());
        Some(Self {
            id: base.id,
            name: base.name,
            description: base.description,
            website_url: base.website_url,
            promo_url: base.promo_url,
            promo_label: base.promo_label,
            logo_url: base.logo_url,
            logo_width: base.logo_width,
            logo_height: base.logo_height,
            community_partner_tier: tier,
            community_display_order: item.sponsor.community_display_order,
        })
    }
}

/// Response of `GET /api/v1/community-partners`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct CommunityPartnersListResponse {
    pub data: Vec<CommunityPartnerView>,
}

/// Public event sponsor attachment returned by `GET /api/v1/events/{event_id}/sponsors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EventSponsorPublicView {
    #[ts(type = "string")]
    pub id: Uuid,
    pub sponsor: PublicSponsorView,
    pub tier: EventSponsorTier,
    pub display_order: i32,
    pub custom_note: Option<String>,
    pub promo_url: Option<String>,
    pub promo_label: Option<String>,
}

impl EventSponsorPublicView {
    /// Convert a resolved event sponsor row into the public API representation.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if a stored tier fails enum parsing.
    pub fn try_from_resolved(row: &ResolvedEventSponsorRow) -> Result<Self, crate::errors::AppError> {
        let tier: EventSponsorTier = row.attachment.tier.parse()?;
        Ok(Self {
            id: row.attachment.pid,
            sponsor: PublicSponsorView::from_models(&row.sponsor, row.active_logo.as_ref()),
            tier,
            display_order: row.attachment.display_order,
            custom_note: row.attachment.custom_note.clone(),
            promo_url: row.effective_promo_url.clone(),
            promo_label: row.effective_promo_label.clone(),
        })
    }
}

/// Response of `GET /api/v1/events/{event_id}/sponsors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EventSponsorsListResponse {
    pub data: Vec<EventSponsorPublicView>,
}

/// Admin / staff view of a catalog sponsor (`GET /api/v1/admin/sponsors*`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminSponsorView {
    #[ts(type = "string")]
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub website_url: Option<String>,
    pub promo_url: Option<String>,
    pub promo_label: Option<String>,
    pub logo_url: Option<String>,
    pub logo_width: Option<i32>,
    pub logo_height: Option<i32>,
    pub status: SponsorStatus,
    pub is_community_partner: bool,
    pub community_partner_tier: Option<CommunityPartnerTier>,
    pub community_display_order: i32,
    #[ts(type = "number")]
    pub logo_version: i64,
    #[ts(type = "number")]
    pub attached_events_count: i64,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
}

impl AdminSponsorView {
    /// Convert a hydrated catalog sponsor into `AdminSponsorView`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if persisted enums fail parsing.
    pub fn try_from_hydrated(item: &HydratedSponsor) -> Result<Self, crate::errors::AppError> {
        let base = PublicSponsorView::from_models(&item.sponsor, item.active_logo.as_ref());
        let status: SponsorStatus = item.sponsor.status.parse()?;
        let community_partner_tier = item
            .sponsor
            .community_partner_tier
            .as_deref()
            .map(str::parse)
            .transpose()?;
        Ok(Self {
            id: base.id,
            name: base.name,
            description: base.description,
            website_url: base.website_url,
            promo_url: base.promo_url,
            promo_label: base.promo_label,
            logo_url: base.logo_url,
            logo_width: base.logo_width,
            logo_height: base.logo_height,
            status,
            is_community_partner: item.sponsor.is_community_partner,
            community_partner_tier,
            community_display_order: item.sponsor.community_display_order,
            logo_version: item.sponsor.logo_version,
            attached_events_count: item.attached_events_count,
            created_at: rfc3339(item.sponsor.created_at),
            updated_at: rfc3339(item.sponsor.updated_at),
            archived_at: item.sponsor.archived_at.map(rfc3339),
        })
    }
}

/// Admin / assigned co-organizer view of an event sponsor attachment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminEventSponsorView {
    #[ts(type = "string")]
    pub id: Uuid,
    pub sponsor: PublicSponsorView,
    pub tier: EventSponsorTier,
    pub display_order: i32,
    pub is_visible: bool,
    pub custom_note: Option<String>,
    pub promo_url: Option<String>,
    pub promo_label: Option<String>,
    pub override_promo_url: Option<String>,
    pub override_promo_label: Option<String>,
    pub sponsor_status: SponsorStatus,
}

impl AdminEventSponsorView {
    /// Convert a resolved event sponsor row into `AdminEventSponsorView`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if persisted enums fail parsing.
    pub fn try_from_resolved(row: &ResolvedEventSponsorRow) -> Result<Self, crate::errors::AppError> {
        let public = EventSponsorPublicView::try_from_resolved(row)?;
        let sponsor_status: SponsorStatus = row.sponsor.status.parse()?;
        Ok(Self {
            id: public.id,
            sponsor: public.sponsor,
            tier: public.tier,
            display_order: public.display_order,
            is_visible: row.attachment.is_visible,
            custom_note: public.custom_note,
            promo_url: public.promo_url,
            promo_label: public.promo_label,
            override_promo_url: row.attachment.override_promo_url.clone(),
            override_promo_label: row.attachment.override_promo_label.clone(),
            sponsor_status,
        })
    }
}

/// Response of `GET /api/v1/admin/events/{event_id}/sponsors` and `PUT .../sponsors/order`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct AdminEventSponsorsListResponse {
    pub data: Vec<AdminEventSponsorView>,
}

/// Request body of `POST /api/v1/admin/sponsors`.
#[derive(Debug, Clone, Serialize, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct CreateSponsorRequest {
    pub name: String,
    #[ts(optional)]
    #[serde(default)]
    pub description: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub website_url: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub promo_url: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub promo_label: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub is_community_partner: bool,
    #[ts(optional)]
    #[serde(default)]
    pub community_partner_tier: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub community_display_order: Option<i32>,
}

/// Request body of `PATCH /api/v1/admin/sponsors/{sponsor_id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateSponsorRequest {
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_present")]
    pub name: Option<String>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub description: Option<Option<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub website_url: Option<Option<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub promo_url: Option<Option<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub promo_label: Option<Option<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub is_community_partner: Option<bool>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub community_partner_tier: Option<Option<String>>,
    #[ts(optional)]
    #[serde(default)]
    pub community_display_order: Option<i32>,
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_opt")]
    pub status: Option<String>,
}

/// Request body of `POST /api/v1/admin/events/{event_id}/sponsors`.
#[derive(Debug, Clone, Serialize, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct AttachEventSponsorRequest {
    #[ts(type = "string")]
    pub sponsor_id: Uuid,
    pub tier: String,
    #[ts(optional)]
    #[serde(default)]
    pub display_order: Option<i32>,
    #[ts(optional)]
    #[serde(default)]
    pub is_visible: Option<bool>,
    #[ts(optional)]
    #[serde(default)]
    pub custom_note: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub override_promo_url: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub override_promo_label: Option<String>,
}

/// Request body of `PATCH /api/v1/admin/events/{event_id}/sponsors/{attachment_id}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct UpdateEventSponsorRequest {
    #[ts(optional)]
    #[serde(default, deserialize_with = "single_line_present")]
    pub tier: Option<String>,
    #[ts(optional)]
    #[serde(default)]
    pub display_order: Option<i32>,
    #[ts(optional)]
    #[serde(default)]
    pub is_visible: Option<bool>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub custom_note: Option<Option<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub override_promo_url: Option<Option<String>>,
    #[ts(optional, type = "string | null")]
    #[serde(default, deserialize_with = "double_option")]
    pub override_promo_label: Option<Option<String>>,
}

/// Single entry inside `ReorderEventSponsorsRequest`.
#[derive(Debug, Clone, Serialize, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct ReorderEventSponsorItem {
    #[ts(type = "string")]
    pub attachment_id: Uuid,
    pub display_order: i32,
}

/// Request body of `PUT /api/v1/admin/events/{event_id}/sponsors/order`.
#[derive(Debug, Clone, Serialize, Deserialize, Validate, TS)]
#[serde(deny_unknown_fields)]
pub struct ReorderEventSponsorsRequest {
    pub items: Vec<ReorderEventSponsorItem>,
}

impl Validatable for CreateSponsorRequest {}
impl Validatable for UpdateSponsorRequest {}
impl Validatable for AttachEventSponsorRequest {}
impl Validatable for UpdateEventSponsorRequest {}
impl Validatable for ReorderEventSponsorsRequest {}
