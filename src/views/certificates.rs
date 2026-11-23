//! Verifiable certificate DTOs (`Finding 27`, `API-130..131`).
//!
//! [`CertificatePublicView`] deliberately omits `id`, `participation_id`, `user_id`, `email`,
//! `ticket_code`, and `online_url`.

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    models::{_entities::events, event_certificates::Model as CertificateModel},
    views::common::rfc3339,
};

/// Authenticated owner certificate view returned by `POST /api/v1/me/participations/{participation_id}/certificate` (`API-130`).
#[derive(Debug, Serialize, TS)]
pub struct CertificateOwnerView {
    pub id: Uuid,
    pub participation_id: Uuid,
    pub certificate_code: String,
    #[ts(type = "'attendee' | 'speaker'")]
    pub role_kind: String,
    pub recipient_name: String,
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: String,
    pub event_ends_at: String,
    pub event_timezone: String,
    pub topic_title: Option<String>,
    pub issued_at: String,
}

impl CertificateOwnerView {
    #[must_use]
    pub fn from_models(
        cert: &CertificateModel,
        participation_pid: Uuid,
        event: &events::Model,
    ) -> Self {
        Self {
            id: cert.pid,
            participation_id: participation_pid,
            certificate_code: cert.certificate_code.clone(),
            role_kind: cert.role_kind.clone(),
            recipient_name: cert.recipient_name_snapshot.clone(),
            event_id: event.pid,
            event_title: cert.event_title_snapshot.clone(),
            event_starts_at: rfc3339(event.starts_at),
            event_ends_at: rfc3339(event.ends_at),
            event_timezone: event.timezone.clone(),
            topic_title: cert.topic_title_snapshot.clone(),
            issued_at: rfc3339(cert.issued_at),
        }
    }
}

/// Public PII-free certificate verification view returned by `GET /api/v1/certificates/{certificate_code}` (`API-131`).
#[derive(Debug, Serialize, TS)]
pub struct CertificatePublicView {
    pub certificate_code: String,
    #[ts(type = "'attendee' | 'speaker'")]
    pub role_kind: String,
    pub recipient_name: String,
    pub event_id: Uuid,
    pub event_title: String,
    pub event_starts_at: String,
    pub event_ends_at: String,
    pub event_timezone: String,
    pub topic_title: Option<String>,
    pub issued_at: String,
}

impl CertificatePublicView {
    #[must_use]
    pub fn from_models(cert: &CertificateModel, event: &events::Model) -> Self {
        Self {
            certificate_code: cert.certificate_code.clone(),
            role_kind: cert.role_kind.clone(),
            recipient_name: cert.recipient_name_snapshot.clone(),
            event_id: event.pid,
            event_title: cert.event_title_snapshot.clone(),
            event_starts_at: rfc3339(event.starts_at),
            event_ends_at: rfc3339(event.ends_at),
            event_timezone: event.timezone.clone(),
            topic_title: cert.topic_title_snapshot.clone(),
            issued_at: rfc3339(cert.issued_at),
        }
    }
}
