//! Append-only verifiable event attendance and speaker certificates (`Finding 27`,
//! `API-130..131`).
//!
//! Global lock order inside [`Model::mint_or_get_for_owner`]:
//! `events FOR SHARE` -> `event_participations FOR UPDATE` -> `users FOR SHARE` ->
//! leaf `event_certificates` `INSERT ... ON CONFLICT DO NOTHING`.

use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
};

use loco_rs::{
    app::AppContext, controller::views::pagination::PagerMeta, model::query::PageResponse,
};
use rand::{rngs::OsRng, TryRngCore};
use sea_orm::{entity::prelude::*, DbBackend, QueryOrder, QuerySelect, Statement};
use uuid::Uuid;

pub use super::_entities::event_certificates::{ActiveModel, Column, Entity, Model};
use super::{
    _entities::{event_participations, events, speaker_submissions, users},
    event_check_ins,
    events::EventStatus,
};
use crate::{
    authz::{policies, AccountStatus},
    errors::AppError,
    services::begin_locking_tx,
};

pub type EventCertificates = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

/// Unambiguous uppercase Crockford Base32 alphabet (`0..9`, `A..Z` minus `I`, `L`, `O`, `U`).
pub const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// Canonical prefix for FCAJ certificate verification codes.
pub const CERT_CODE_PREFIX: &str = "FCAJ";
/// Canonical formatted length (`FCAJ-XXXX-XXXX-XXXX-XXXX`).
pub const CERT_CODE_CANONICAL_LEN: usize = 24;
/// Maximum retry attempts on 80-bit `certificate_code` uniqueness conflict.
pub const MAX_CERT_CODE_ATTEMPTS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertificateRoleKind {
    Attendee,
    Speaker,
}

impl CertificateRoleKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Attendee => "attendee",
            Self::Speaker => "speaker",
        }
    }
}

impl FromStr for CertificateRoleKind {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "attendee" => Ok(Self::Attendee),
            "speaker" => Ok(Self::Speaker),
            other => Err(AppError::Internal(format!(
                "unknown certificate role_kind: {other}"
            ))),
        }
    }
}

/// Generate a fresh 80-bit OS CSPRNG Crockford Base32 certificate code formatted as
/// `FCAJ-XXXX-XXXX-XXXX-XXXX`.
///
/// # Errors
/// Returns `AppError::Internal` if OS CSPRNG entropy fails.
pub fn generate_random_certificate_code() -> Result<String, AppError> {
    let mut random_bytes = [0u8; 10];
    OsRng
        .try_fill_bytes(&mut random_bytes)
        .map_err(|e| AppError::Internal(format!("os csprng failed: {e}")))?;

    let mut padded = [0u8; 16];
    padded[6..16].copy_from_slice(&random_bytes);
    let bits = u128::from_be_bytes(padded);

    let mut chars = [b'0'; 16];
    for (idx, slot) in chars.iter_mut().enumerate() {
        let shift = (15 - idx) * 5;
        let digit = ((bits >> shift) & 0x1F) as usize;
        *slot = CROCKFORD_ALPHABET[digit];
    }

    let payload = std::str::from_utf8(&chars)
        .map_err(|e| AppError::Internal(format!("utf8 crockford encode error: {e}")))?;
    Ok(format!(
        "{CERT_CODE_PREFIX}-{}-{}-{}-{}",
        &payload[0..4],
        &payload[4..8],
        &payload[8..12],
        &payload[12..16],
    ))
}

/// Normalize a user-provided certificate verification code into canonical
/// `FCAJ-XXXX-XXXX-XXXX-XXXX` form. Accepts case differences, optional `FCAJ-` prefix,
/// omitted/misplaced hyphens, spaces, and Crockford aliases (`O`/`o` -> `0`, `I`/`i`/`L`/`l` -> `1`).
///
/// # Errors
/// Returns [`AppError::NotFound`] on malformed or non-Crockford input so verification guesses are
/// indistinguishable from unknown codes (`API-131`).
pub fn normalize_certificate_code(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(AppError::NotFound);
    }

    let mut stripped = String::with_capacity(20);
    for ch in trimmed.chars() {
        if ch == '-' || ch.is_whitespace() {
            continue;
        }
        if !ch.is_ascii_alphanumeric() {
            return Err(AppError::NotFound);
        }
        stripped.push(ch.to_ascii_uppercase());
    }

    let upper_trimmed = trimmed.to_ascii_uppercase();
    let had_fcaj_delimited_prefix =
        upper_trimmed.starts_with("FCAJ-") || upper_trimmed.starts_with("FCAJ ");

    let raw_payload = if stripped.len() == 20 {
        if !stripped.starts_with(CERT_CODE_PREFIX) {
            return Err(AppError::NotFound);
        }
        &stripped[CERT_CODE_PREFIX.len()..]
    } else if stripped.len() == 16 && !had_fcaj_delimited_prefix {
        stripped.as_str()
    } else {
        return Err(AppError::NotFound);
    };

    let mut canonical = [0u8; 16];
    for (idx, b) in raw_payload.bytes().enumerate() {
        let folded = match b {
            b'O' => b'0',
            b'I' | b'L' => b'1',
            other => other,
        };
        if !CROCKFORD_ALPHABET.contains(&folded) {
            return Err(AppError::NotFound);
        }
        canonical[idx] = folded;
    }

    let payload = std::str::from_utf8(&canonical).map_err(|_| AppError::NotFound)?;
    Ok(format!(
        "{CERT_CODE_PREFIX}-{}-{}-{}-{}",
        &payload[0..4],
        &payload[4..8],
        &payload[8..12],
        &payload[12..16],
    ))
}

/// Output of [`Model::mint_or_get_for_owner`] (`API-130`).
#[derive(Debug, Clone)]
pub struct CertificateMintOutcome {
    pub certificate: Model,
    pub participation_pid: Uuid,
    pub event: events::Model,
    pub created: bool,
}

/// Output of [`Model::verify_public_by_code`] (`API-131`).
#[derive(Debug, Clone)]
pub struct PublicCertificateRecord {
    pub certificate: Model,
    pub event: events::Model,
}

/// Output row of [`Model::list_for_owner`] (`P1-F02`).
#[derive(Debug, Clone)]
pub struct CertificateOwnerRecord {
    pub certificate: Model,
    pub participation_pid: Uuid,
    pub event: events::Model,
}

impl Model {
    async fn find_existing_for_owner_tx<C: ConnectionTrait>(
        db: &C,
        participation_id: i64,
        event_id: i64,
        user_id: i64,
        role_kind: CertificateRoleKind,
    ) -> Result<Option<(Model, Option<Uuid>)>, AppError> {
        if let Some(existing) = Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .one(db)
            .await?
        {
            return Ok(Some((existing, None)));
        }
        let Some(existing) = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .filter(Column::RoleKind.eq(role_kind.as_str()))
            .one(db)
            .await?
        else {
            return Ok(None);
        };
        let linked_pid = event_participations::Entity::find_by_id(existing.participation_id)
            .one(db)
            .await?
            .map(|p| p.pid);
        Ok(Some((existing, linked_pid)))
    }

    /// List paginated certificates owned by `actor` (`BL-06`), ordered newest-first
    /// (`issued_at DESC, id DESC`), with optional `role_kind` and `event_pid` filters.
    pub async fn list_for_owner<C: ConnectionTrait>(
        db: &C,
        actor: &crate::authz::Actor,
        role_kind: Option<CertificateRoleKind>,
        event_pid: Option<Uuid>,
        page: crate::extractors::listing::PageParams,
    ) -> Result<PageResponse<CertificateOwnerRecord>, AppError> {
        match actor.status {
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
            AccountStatus::Suspended => return Err(AppError::AccountSuspended),
            AccountStatus::Active => {}
        }

        let resolved_event_id = match event_pid {
            Some(pid) => {
                let Some(event) = events::Entity::find()
                    .filter(events::Column::Pid.eq(pid))
                    .filter(events::Column::Status.ne("draft"))
                    .one(db)
                    .await?
                else {
                    return Ok(PageResponse {
                        page: Vec::new(),
                        meta: PagerMeta {
                            page: page.page,
                            page_size: page.page_size,
                            total_pages: 0,
                            total_items: 0,
                        },
                    });
                };
                Some(event.id)
            }
            None => None,
        };

        let mut select = Entity::find().filter(Column::UserId.eq(actor.id));
        if let Some(rk) = role_kind {
            select = select.filter(Column::RoleKind.eq(rk.as_str()));
        }
        if let Some(eid) = resolved_event_id {
            select = select.filter(Column::EventId.eq(eid));
        }

        let ordered = select
            .order_by_desc(Column::IssuedAt)
            .order_by_desc(Column::Id);
        let fetched = crate::services::fetch_page(db, ordered, &page).await?;
        if fetched.page.is_empty() {
            return Ok(PageResponse {
                page: Vec::new(),
                meta: fetched.meta,
            });
        }

        let event_ids: Vec<i64> = fetched
            .page
            .iter()
            .map(|c| c.event_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let part_ids: Vec<i64> = fetched
            .page
            .iter()
            .map(|c| c.participation_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();

        let events_by_id: HashMap<i64, events::Model> = events::Entity::find()
            .filter(events::Column::Id.is_in(event_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|e| (e.id, e))
            .collect();
        let part_pids_by_id: HashMap<i64, Uuid> = event_participations::Entity::find()
            .filter(event_participations::Column::Id.is_in(part_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|p| (p.id, p.pid))
            .collect();

        let mut records = Vec::with_capacity(fetched.page.len());
        for cert in fetched.page {
            let event = events_by_id
                .get(&cert.event_id)
                .cloned()
                .ok_or_else(|| AppError::Internal("certificate references missing event".into()))?;
            let participation_pid =
                *part_pids_by_id.get(&cert.participation_id).ok_or_else(|| {
                    AppError::Internal("certificate references missing participation".into())
                })?;
            records.push(CertificateOwnerRecord {
                certificate: cert,
                participation_pid,
                event,
            });
        }

        Ok(PageResponse {
            page: records,
            meta: fetched.meta,
        })
    }

    /// Idempotently mint (`201 Created`) or return (`200 OK`) the owner's immutable certificate for
    /// `participation_pid_raw` (`API-130`, `BL-06`).
    pub async fn mint_or_get_for_owner(
        ctx: &AppContext,
        actor: &crate::authz::Actor,
        participation_pid_raw: &str,
    ) -> Result<CertificateMintOutcome, AppError> {
        match actor.status {
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
            AccountStatus::Suspended => return Err(AppError::AccountSuspended),
            AccountStatus::Active => {}
        }

        let participation_pid =
            Uuid::parse_str(participation_pid_raw).map_err(|_| AppError::NotFound)?;

        let pre_part = event_participations::Entity::find()
            .filter(event_participations::Column::Pid.eq(participation_pid))
            .one(&ctx.db)
            .await?
            .ok_or(AppError::NotFound)?;
        if !policies::can_view_own_participation(actor.id, pre_part.user_id) {
            return Err(AppError::NotFound);
        }

        let tx = begin_locking_tx(&ctx.db).await?;

        // 1. events FOR SHARE
        let event = events::Entity::find_by_id(pre_part.event_id)
            .lock_shared()
            .one(&tx)
            .await?
            .ok_or(AppError::NotFound)?;
        let event_status = event.status_enum()?;
        if event_status == EventStatus::Draft {
            return Err(AppError::NotFound);
        }

        // 2. event_participations FOR UPDATE
        let part = event_participations::Entity::find_by_id(pre_part.id)
            .lock_exclusive()
            .one(&tx)
            .await?
            .ok_or(AppError::NotFound)?;
        if !policies::can_view_own_participation(actor.id, part.user_id) {
            return Err(AppError::NotFound);
        }

        // 3. users FOR SHARE
        let owner = users::Model::find_by_ids_for_share(&tx, &[part.user_id])
            .await?
            .into_iter()
            .next()
            .ok_or(AppError::Unauthorized)?;
        match owner.account_status()? {
            AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
            AccountStatus::Suspended => return Err(AppError::AccountSuspended),
            AccountStatus::Active => {}
        }

        // Event must be completed before issuing any credential.
        if event_status != EventStatus::Completed {
            return Err(AppError::EventNotCompleted {
                status: event.status.clone(),
            });
        }

        let (role_kind, topic_title_snapshot, has_check_in) = match part.participation_type.as_str()
        {
            "attendee" => {
                if part.status != "registered" {
                    return Err(AppError::CertificateIneligible {
                        reason: "registration_not_confirmed",
                    });
                }
                let checked_in =
                    event_check_ins::Model::exists_for_event_user(&tx, event.id, part.user_id)
                        .await?;
                if !checked_in {
                    return Err(AppError::AttendanceNotVerified);
                }
                (CertificateRoleKind::Attendee, None, true)
            }
            "speaker" => {
                if part.status != "approved" {
                    return Err(AppError::CertificateIneligible {
                        reason: "submission_not_approved",
                    });
                }
                let sub = speaker_submissions::Entity::find()
                    .filter(speaker_submissions::Column::ParticipationId.eq(part.id))
                    .one(&tx)
                    .await?
                    .ok_or_else(|| {
                        AppError::Internal(format!(
                            "approved speaker participation {} missing speaker_submissions row",
                            part.id
                        ))
                    })?;
                let topic: String = sub.topic_title.trim().chars().take(200).collect();
                if topic.is_empty() {
                    return Err(AppError::Internal(
                        "approved speaker submission has empty topic_title".into(),
                    ));
                }
                (CertificateRoleKind::Speaker, Some(topic), false)
            }
            "co_speaker" => {
                if part.status != "approved" {
                    return Err(AppError::CertificateIneligible {
                        reason: "submission_not_approved",
                    });
                }
                let raw_topic =
                    crate::models::speaker_submission_co_speakers::Model::find_approved_topic_title_for_event_user(
                        &tx,
                        event.id,
                        part.user_id,
                    )
                    .await?
                    .ok_or(AppError::CertificateIneligible {
                        reason: "submission_not_approved",
                    })?;
                let topic: String = raw_topic.trim().chars().take(200).collect();
                if topic.is_empty() {
                    return Err(AppError::Internal(
                        "approved co-speaker submission has empty topic_title".into(),
                    ));
                }
                (CertificateRoleKind::Speaker, Some(topic), false)
            }
            other => {
                return Err(AppError::Internal(format!(
                    "unknown participation_type on certificate issuance: {other}"
                )));
            }
        };

        if !policies::can_issue_certificate(
            &crate::authz::Actor {
                id: owner.id,
                pid: owner.pid,
                role: owner.role()?,
                status: owner.account_status()?,
            },
            part.user_id,
            &part.participation_type,
            &part.status,
            event_status,
            has_check_in,
        ) {
            return Err(AppError::Forbidden);
        }

        // Fast idempotency check while holding part FOR UPDATE. Checks both `participation_id`
        // and dual-role speaker/co_speaker uniqueness on `(event_id, user_id, role_kind)`.
        if let Some((existing, linked_pid)) =
            Self::find_existing_for_owner_tx(&tx, part.id, event.id, part.user_id, role_kind)
                .await?
        {
            tx.commit().await?;
            return Ok(CertificateMintOutcome {
                certificate: existing,
                participation_pid: linked_pid.unwrap_or(part.pid),
                event,
                created: false,
            });
        }

        let recipient_name: String = owner.name.trim().chars().take(120).collect();
        let event_title: String = event.title.trim().chars().take(200).collect();
        if recipient_name.is_empty() || event_title.is_empty() {
            return Err(AppError::Internal(
                "certificate snapshot fields cannot be empty".into(),
            ));
        }

        let mut inserted_opt: Option<Model> = None;
        for _ in 0..MAX_CERT_CODE_ATTEMPTS {
            let code = generate_random_certificate_code()?;
            let pid = Uuid::new_v4();
            let row = Entity::find()
                .from_raw_sql(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "INSERT INTO event_certificates \
                        (pid, certificate_code, event_id, participation_id, user_id, \
                         role_kind, recipient_name_snapshot, event_title_snapshot, topic_title_snapshot) \
                     VALUES ($1::uuid, $2, $3::bigint, $4::bigint, $5::bigint, $6, $7, $8, $9) \
                     ON CONFLICT DO NOTHING \
                     RETURNING *",
                    vec![
                        pid.into(),
                        code.into(),
                        event.id.into(),
                        part.id.into(),
                        part.user_id.into(),
                        role_kind.as_str().into(),
                        recipient_name.clone().into(),
                        event_title.clone().into(),
                        topic_title_snapshot.clone().into(),
                    ],
                ))
                .one(&tx)
                .await?;

            if let Some(model) = row {
                inserted_opt = Some(model);
                break;
            }

            // Concurrent insert race on (participation_id) or (event_id, user_id, role_kind)?
            if let Some((existing, linked_pid)) =
                Self::find_existing_for_owner_tx(&tx, part.id, event.id, part.user_id, role_kind)
                    .await?
            {
                tx.commit().await?;
                return Ok(CertificateMintOutcome {
                    certificate: existing,
                    participation_pid: linked_pid.unwrap_or(part.pid),
                    event,
                    created: false,
                });
            }
        }

        let certificate = inserted_opt.ok_or_else(|| {
            AppError::Internal("exhausted certificate_code generation attempts".into())
        })?;
        tx.commit().await?;

        Ok(CertificateMintOutcome {
            certificate,
            participation_pid: part.pid,
            event,
            created: true,
        })
    }

    /// Publicly verify a certificate by verification code (`API-131`), returning zero PII and
    /// hiding suspended or deactivated recipient accounts (`Q45(b)` -> `404 not_found`).
    pub async fn verify_public_by_code<C: ConnectionTrait>(
        db: &C,
        raw_code: &str,
    ) -> Result<PublicCertificateRecord, AppError> {
        let canonical = normalize_certificate_code(raw_code).map_err(|_| AppError::NotFound)?;

        let cert = Entity::find()
            .filter(Column::CertificateCode.eq(canonical))
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;

        let owner = users::Entity::find_by_id(cert.user_id)
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;
        if owner.account_status()? != AccountStatus::Active {
            return Err(AppError::NotFound);
        }

        let event = events::Entity::find_by_id(cert.event_id)
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;
        if event.status_enum()? == EventStatus::Draft {
            return Err(AppError::NotFound);
        }

        Ok(PublicCertificateRecord {
            certificate: cert,
            event,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_random_certificate_code_format_and_alphabet() {
        for _ in 0..32 {
            let code = generate_random_certificate_code().expect("csprng code");
            assert_eq!(code.len(), CERT_CODE_CANONICAL_LEN);
            assert!(code.starts_with("FCAJ-"));
            let parts: Vec<&str> = code.split('-').collect();
            assert_eq!(parts.len(), 5);
            assert_eq!(parts[0], "FCAJ");
            for chunk in &parts[1..] {
                assert_eq!(chunk.len(), 4);
                for b in chunk.bytes() {
                    assert!(
                        CROCKFORD_ALPHABET.contains(&b),
                        "unexpected char {} in {code}",
                        b as char
                    );
                    assert!(!matches!(b, b'I' | b'L' | b'O' | b'U'));
                }
            }
            assert_eq!(normalize_certificate_code(&code).unwrap(), code);
        }
    }

    #[test]
    fn normalize_certificate_code_accepts_aliases_and_rejects_bad_inputs() {
        let canonical = "FCAJ-7K9M-2P4Q-8R3T-5VWX";
        assert_eq!(normalize_certificate_code(canonical).unwrap(), canonical);
        assert_eq!(
            normalize_certificate_code("  fcaj-7k9m-2p4q-8r3t-5vwx  ").unwrap(),
            canonical
        );
        assert_eq!(
            normalize_certificate_code("fcaj7k9m2p4q8r3t5vwx").unwrap(),
            canonical
        );
        assert_eq!(
            normalize_certificate_code("7k9m 2p4q 8r3t 5vwx").unwrap(),
            canonical
        );
        assert_eq!(
            normalize_certificate_code("fcaj-o1il-0000-1111-abcd").unwrap(),
            "FCAJ-0111-0000-1111-ABCD"
        );

        for bad in [
            "",
            "FCAJ-7K9M-2P4Q-8R3T",
            "FCAJ-7K9M-2P4Q-8R3T-5VWU", // 'U' forbidden in Crockford
            "XXXX-7K9M-2P4Q-8R3T-5VWX",
            "FCAJ-7K9M-2P4Q-8R3T-5VWX-9999",
            "FCAJ-7K9M-2P4Q-8R3T-5VW!",
        ] {
            assert!(
                matches!(normalize_certificate_code(bad), Err(AppError::NotFound)),
                "expected NotFound for {bad:?}"
            );
        }
    }
}
