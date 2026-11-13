//! `RegistrationView` (design 8.7.1). Ids are `pid` UUIDs, times RFC 3339 UTC, nulls present.

use serde::Serialize;
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        _entities::{event_registrations, events, users},
        event_registrations::{effective_status, RegistrationStatus},
        events::EventStatus,
    },
    views::common::rfc3339,
};

#[derive(Debug, Serialize)]
pub struct RegistrationEventBrief {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub starts_at: String,
    pub ends_at: String,
}

#[derive(Debug, Serialize)]
pub struct RegistrationView {
    pub id: Uuid,
    pub status: String,
    pub registered_at: String,
    pub cancelled_at: Option<String>,
    pub can_cancel_until: String,
    pub event: RegistrationEventBrief,
    pub effective_status: String,
}

impl RegistrationView {
    /// # Errors
    /// `Internal` when a stored status is unknown.
    pub fn new(
        registration: &event_registrations::Model,
        event: &events::Model,
    ) -> Result<Self, AppError> {
        let reg_status: RegistrationStatus = registration.status.parse()?;
        let event_status: EventStatus = event.status.parse()?;
        Ok(Self {
            id: registration.pid,
            status: registration.status.clone(),
            registered_at: rfc3339(registration.registered_at),
            cancelled_at: registration.cancelled_at.map(rfc3339),
            can_cancel_until: rfc3339(event.cancellation_deadline.unwrap_or(event.starts_at)),
            event: RegistrationEventBrief {
                id: event.pid,
                title: event.title.clone(),
                status: event.status.clone(),
                starts_at: rfc3339(event.starts_at),
                ends_at: rfc3339(event.ends_at),
            },
            effective_status: effective_status(reg_status, event_status).to_string(),
        })
    }
}

/// `attendee {id, name, email}` of #31; `email` is `null` unless the viewer may see it.
#[derive(Debug, Serialize)]
pub struct AttendeeBrief {
    pub id: Uuid,
    pub name: String,
    pub email: Option<String>,
}

/// An item of `GET /events/{id}/registrations` (design 8.6.8).
#[derive(Debug, Serialize)]
pub struct AttendeeView {
    pub id: Uuid,
    pub status: String,
    pub registered_at: String,
    pub attendee: AttendeeBrief,
}

impl AttendeeView {
    #[must_use]
    pub fn new(
        registration: &event_registrations::Model,
        user: &users::Model,
        show_email: bool,
    ) -> Self {
        Self {
            id: registration.pid,
            status: registration.status.clone(),
            registered_at: rfc3339(registration.registered_at),
            attendee: AttendeeBrief {
                id: user.pid,
                name: user.name.clone(),
                email: show_email.then(|| user.email.clone()),
            },
        }
    }
}
