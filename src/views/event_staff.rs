//! JSON response DTOs for Scoped Event Staff Roles (`Finding 23`, `API-118..121`).

use loco_rs::controller::views::pagination::PagerMeta;
use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    authz::EventStaffRole,
    models::event_staff_assignments::StaffEventCounts,
    services::event_staff::{AdminEventStaffItem, MyStaffEventItem},
    views::{
        common::{rfc3339, PageMeta},
        events::EventBannerView,
        users::AvatarView,
    },
};

#[derive(Debug, Serialize, TS)]
pub struct AdminEventStaffUserView {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    #[ts(type = "'active' | 'suspended' | 'deactivated'")]
    pub status: String,
    pub email_verified: bool,
    pub avatar: Option<AvatarView>,
}

#[derive(Debug, Serialize, TS)]
pub struct StaffActorBriefView {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, TS)]
pub struct AdminEventStaffView {
    pub id: Uuid,
    pub event_id: Uuid,
    pub staff_role: EventStaffRole,
    #[ts(type = "'active' | 'revoked'")]
    pub status: String,
    pub is_currently_eligible: bool,
    #[ts(
        type = "'user_not_active' | 'email_not_verified' | 'event_is_draft' | 'revoked' | 'event_deleted' | null"
    )]
    pub ineligible_reason: Option<&'static str>,
    pub user: AdminEventStaffUserView,
    pub granted_by: StaffActorBriefView,
    pub revoked_by: Option<StaffActorBriefView>,
    pub revoked_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl AdminEventStaffView {
    #[must_use]
    pub fn from_item(item: AdminEventStaffItem) -> Self {
        let ineligible_reason = if item.assignment.event_id.is_none() {
            Some("event_deleted")
        } else if item.assignment.status != "active" {
            Some("revoked")
        } else if item.user.status != "active" {
            Some("user_not_active")
        } else if item.user.email_verified_at.is_none() {
            Some("email_not_verified")
        } else if item.event.status == "draft" {
            Some("event_is_draft")
        } else {
            None
        };
        let avatar = item
            .avatar
            .as_ref()
            .and_then(|a| AvatarView::from_model(item.user.pid, a));
        Self {
            id: item.assignment.pid,
            event_id: item.assignment.event_pid,
            staff_role: item.role,
            status: item.assignment.status,
            is_currently_eligible: ineligible_reason.is_none(),
            ineligible_reason,
            user: AdminEventStaffUserView {
                id: item.user.pid,
                name: item.user.name,
                email: item.user.email,
                status: item.user.status,
                email_verified: item.user.email_verified_at.is_some(),
                avatar,
            },
            granted_by: StaffActorBriefView {
                id: item.granted_by.pid,
                name: item.granted_by.name,
            },
            revoked_by: item.revoked_by.map(|u| StaffActorBriefView {
                id: u.pid,
                name: u.name,
            }),
            revoked_at: item.assignment.revoked_at.map(rfc3339),
            created_at: rfc3339(item.assignment.created_at),
            updated_at: rfc3339(item.assignment.updated_at),
        }
    }
}

#[derive(Debug, Serialize, TS)]
pub struct AdminEventStaffSummaryView {
    #[ts(type = "number")]
    pub active_check_in_staff: i64,
    #[ts(type = "number")]
    pub active_co_organizers: i64,
    #[ts(type = "number")]
    pub revoked: i64,
}

impl From<StaffEventCounts> for AdminEventStaffSummaryView {
    fn from(value: StaffEventCounts) -> Self {
        Self {
            active_check_in_staff: value.active_check_in_staff,
            active_co_organizers: value.active_co_organizers,
            revoked: value.revoked,
        }
    }
}

/// Paginated staff list response (`API-118`). Deliberately does not derive `Clone` because
/// `PagerMeta` does not implement `Clone`.
#[derive(Debug, Serialize, TS)]
pub struct AdminEventStaffListResponse {
    pub data: Vec<AdminEventStaffView>,
    #[ts(as = "PageMeta")]
    pub meta: PagerMeta,
    pub summary: AdminEventStaffSummaryView,
}

/// Staff portal location summary (`API-121`): `online_url` does not exist on this struct,
/// guaranteeing zero online meeting link leakage to non-participant staff.
#[derive(Debug, Serialize, TS)]
pub struct StaffLocationView {
    #[serde(rename = "type")]
    #[ts(type = "'in_person' | 'online' | 'hybrid'")]
    pub kind: String,
    pub venue_name: Option<String>,
    pub venue_address: Option<String>,
}

/// Compact staff-scoped event summary returned by `GET /api/v1/me/staff-events` (`API-121`).
#[derive(Debug, Serialize, TS)]
pub struct StaffEventSummaryView {
    pub id: Uuid,
    pub title: String,
    #[ts(type = "'published' | 'completed' | 'cancelled'")]
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
    pub timezone: String,
    pub location: StaffLocationView,
    pub capacity: i32,
    pub banner_version: String,
    pub banner: Option<EventBannerView>,
    pub staff_role: EventStaffRole,
    pub assigned_at: String,
    #[ts(type = "number | null")]
    pub pending_application_count: Option<i64>,
    #[ts(type = "number | null")]
    pub waitlisted_count: Option<i64>,
}

impl StaffEventSummaryView {
    #[must_use]
    pub fn from_item(item: MyStaffEventItem) -> Self {
        let banner = item
            .banner
            .as_ref()
            .and_then(|b| EventBannerView::from_model(item.row.event.pid, b));
        Self {
            id: item.row.event.pid,
            title: item.row.event.title,
            status: item.row.event.status,
            starts_at: rfc3339(item.row.event.starts_at),
            ends_at: rfc3339(item.row.event.ends_at),
            timezone: item.row.event.timezone,
            location: StaffLocationView {
                kind: item.row.event.location_type,
                venue_name: item.row.event.venue_name,
                venue_address: item.row.event.venue_address,
            },
            capacity: item.row.event.capacity,
            banner_version: item.row.event.banner_version.to_string(),
            banner,
            staff_role: item.row.staff_role,
            assigned_at: rfc3339(item.row.assigned_at.fixed_offset()),
            pending_application_count: item.row.pending_application_count,
            waitlisted_count: item.row.waitlisted_count,
        }
    }
}
