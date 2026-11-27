//! Event admission tickets (`event_tickets`, plan §2).

use chrono::{DateTime, Duration, Utc};
use rand::{rngs::OsRng, TryRngCore};
use sea_orm::{entity::prelude::*, DatabaseTransaction, DbBackend, QuerySelect, Statement};

pub use super::_entities::event_tickets::{self, ActiveModel, Column, Entity, Model};
use super::{
    _entities::event_check_ins,
    event_participations,
    events::{self, EventStatus},
    users,
};
use crate::{authz::AccountStatus, errors::AppError, services::begin_locking_tx};

pub type EventTickets = Entity;

/// Prefix of version 1 QR payloads (`EH1:<20 uppercase hex chars>`).
pub const QR_PREFIX: &str = "EH1:";
/// Exact byte length of canonical `ticket_code` (`[0-9A-F]{20}`).
pub const TICKET_CODE_LEN: usize = 20;
/// Exact byte length of a valid v1 QR payload (`EH1:` + 20 hex chars).
pub const QR_PAYLOAD_LEN: usize = QR_PREFIX.len() + TICKET_CODE_LEN;
/// Maximum raw input byte length accepted by manual ticket normalization.
pub const MAX_RAW_TICKET_INPUT_BYTES: usize = 64;
/// Maximum attempts to generate a non-colliding 80-bit `ticket_code`.
pub const MAX_TICKET_CODE_ATTEMPTS: usize = 5;
/// Check-in opens 2 hours before `event.starts_at`.
pub const CHECK_IN_EARLY_HOURS: i64 = 2;

/// Live reason a previously issued ticket cannot currently grant admission (API-70 `blocked_reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketBlockedReason {
    ParticipationIneligible,
    ParticipantSuspended,
    EventCancelled,
    EventCompleted,
    EventNotPublished,
    EventEnded,
}

impl TicketBlockedReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ParticipationIneligible => "participation_ineligible",
            Self::ParticipantSuspended => "participant_suspended",
            Self::EventCancelled => "event_cancelled",
            Self::EventCompleted => "event_completed",
            Self::EventNotPublished => "event_not_published",
            Self::EventEnded => "event_ended",
        }
    }
}

/// Live admission state of an issued ticket (independent of whether the 2h check-in window has opened).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketEligibility {
    Eligible,
    Ineligible(TicketBlockedReason),
}

impl TicketEligibility {
    #[must_use]
    pub const fn admission_status_str(self) -> &'static str {
        match self {
            Self::Eligible => "eligible",
            Self::Ineligible(_) => "ineligible",
        }
    }

    #[must_use]
    pub const fn blocked_reason(self) -> Option<TicketBlockedReason> {
        match self {
            Self::Eligible => None,
            Self::Ineligible(reason) => Some(reason),
        }
    }
}

/// Loaded owner ticket bundle for `GET /api/v1/me/participations/{participation_id}/ticket` (API-70).
#[derive(Debug, Clone)]
pub struct OwnTicketBundle {
    pub ticket: Model,
    pub participation: event_participations::Model,
    pub event: events::Model,
    pub checked_in_at: Option<DateTimeWithTimeZone>,
}

fn invalid_ticket_id() -> AppError {
    AppError::validation(
        "ticket_id",
        "invalid_ticket_id",
        "The ticket ID is invalid.",
    )
}

fn invalid_qr_payload() -> AppError {
    AppError::validation(
        "qr_payload",
        "invalid_qr_payload",
        "The QR payload is invalid.",
    )
}

fn is_upper_hex(s: &str) -> bool {
    s.len() == TICKET_CODE_LEN && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'))
}

/// Generate 20 uppercase hexadecimal characters from 10 OS CSPRNG bytes.
///
/// # Errors
/// Returns `AppError::Internal` if operating-system entropy cannot be acquired; never falls back.
pub fn generate_random_ticket_code() -> Result<String, AppError> {
    let mut bytes = [0u8; 10];
    OsRng.try_fill_bytes(&mut bytes).map_err(|_| {
        AppError::Internal("operating system random number generator is unavailable".into())
    })?;
    Ok(hex::encode_upper(bytes))
}

/// Normalize a manual ticket ID input into canonical 20-char uppercase hex.
///
/// Bounds input to 64 bytes, rejects non-ASCII, trims surrounding ASCII whitespace, strips ASCII
/// spaces (`' '`) and hyphens (`'-'`), uppercases ASCII letters, and requires `[0-9A-F]{20}`.
///
/// # Errors
/// Returns `400 validation_failed` on field `ticket_id` when malformed or out of bounds.
pub fn normalize_ticket_id(raw: &str) -> Result<String, AppError> {
    if raw.len() > MAX_RAW_TICKET_INPUT_BYTES || !raw.is_ascii() {
        return Err(invalid_ticket_id());
    }
    let trimmed = raw.trim_ascii();
    let mut out = String::with_capacity(TICKET_CODE_LEN);
    for b in trimmed.bytes() {
        match b {
            b' ' | b'-' => {}
            b'0'..=b'9' | b'A'..=b'F' => out.push(char::from(b)),
            b'a'..=b'f' => out.push(char::from(b.to_ascii_uppercase())),
            _ => return Err(invalid_ticket_id()),
        }
    }
    if !is_upper_hex(&out) {
        return Err(invalid_ticket_id());
    }
    Ok(out)
}

/// Strictly parse an `EH1:<20 uppercase hex>` QR payload into canonical 20-char uppercase hex.
///
/// # Errors
/// Returns `400 validation_failed` on field `qr_payload` when malformed or unsupported.
pub fn parse_ticket_qr(raw: &str) -> Result<String, AppError> {
    if raw.len() != QR_PAYLOAD_LEN || !raw.is_ascii() {
        return Err(invalid_qr_payload());
    }
    let Some(code) = raw.strip_prefix(QR_PREFIX) else {
        return Err(invalid_qr_payload());
    };
    if !is_upper_hex(code) {
        return Err(invalid_qr_payload());
    }
    Ok(code.to_string())
}

/// Format the versioned QR payload for a canonical `ticket_code`.
#[must_use]
pub fn format_qr_payload(ticket_code: &str) -> String {
    format!("{QR_PREFIX}{ticket_code}")
}

/// Compute `[starts_at - 2 hours, ends_at)` check-in window bounds in UTC.
#[must_use]
pub fn check_in_window_bounds(event: &events::Model) -> (DateTime<Utc>, DateTime<Utc>) {
    let opens_at = event.starts_at.to_utc() - Duration::hours(CHECK_IN_EARLY_HOURS);
    let closes_at = event.ends_at.to_utc();
    (opens_at, closes_at)
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            if this.pid.is_not_set() {
                this.pid = sea_orm::ActiveValue::Set(Uuid::new_v4());
            }
        } else if this.updated_at.is_unchanged() {
            this.updated_at = sea_orm::ActiveValue::Set(Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// True only when this ticket row is still active (`status == 'active'` and not invalidated).
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.status == "active" && self.invalidated_at.is_none()
    }

    /// True only when the participation row currently grants an admission slot
    /// (`attendee/registered` or `speaker/approved`). Unknown/future statuses fail closed.
    #[must_use]
    pub fn is_admissible_participation(participation: &event_participations::Model) -> bool {
        matches!(
            (
                participation.participation_type.as_str(),
                participation.status.as_str()
            ),
            ("attendee", "registered") | ("speaker", "approved") | ("co_speaker", "approved")
        )
    }

    /// Evaluate live admission eligibility from primitive field values at `now`.
    ///
    /// Shared by [`Self::evaluate_live_eligibility`] and email notification recheck so
    /// ticket eligibility rules stay identical across API checks and async email delivery.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if stored `users.status` or `events.status` holds a corrupt value.
    pub fn evaluate_live_eligibility_parts(
        participation_type: &str,
        participation_status: &str,
        event_status: &str,
        event_ends_at: DateTimeWithTimeZone,
        account_status: &str,
        now: DateTime<Utc>,
    ) -> Result<TicketEligibility, AppError> {
        let parsed_account: AccountStatus = account_status.parse()?;
        if parsed_account != AccountStatus::Active {
            return Ok(TicketEligibility::Ineligible(
                TicketBlockedReason::ParticipantSuspended,
            ));
        }
        let admissible = matches!(
            (participation_type, participation_status),
            ("attendee", "registered") | ("speaker", "approved") | ("co_speaker", "approved")
        );
        if !admissible {
            return Ok(TicketEligibility::Ineligible(
                TicketBlockedReason::ParticipationIneligible,
            ));
        }
        let parsed_event: EventStatus = event_status.parse()?;
        match parsed_event {
            EventStatus::Cancelled => Ok(TicketEligibility::Ineligible(
                TicketBlockedReason::EventCancelled,
            )),
            EventStatus::Completed => Ok(TicketEligibility::Ineligible(
                TicketBlockedReason::EventCompleted,
            )),
            EventStatus::Draft => Ok(TicketEligibility::Ineligible(
                TicketBlockedReason::EventNotPublished,
            )),
            EventStatus::Published => {
                if now >= event_ends_at.to_utc() {
                    Ok(TicketEligibility::Ineligible(
                        TicketBlockedReason::EventEnded,
                    ))
                } else {
                    Ok(TicketEligibility::Eligible)
                }
            }
        }
    }

    /// Evaluate live eligibility of a participation/event/user triple at `now`.
    ///
    /// Shared by owner ticket display (`API-70`) and transactional check-in admission (`API-71`).
    ///
    /// # Errors
    /// Returns `AppError::Internal` if stored `users.status` or `events.status` holds a corrupt value.
    pub fn evaluate_live_eligibility(
        participation: &event_participations::Model,
        event: &events::Model,
        participant: &users::Model,
        now: DateTime<Utc>,
    ) -> Result<TicketEligibility, AppError> {
        Self::evaluate_live_eligibility_parts(
            &participation.participation_type,
            &participation.status,
            &event.status,
            event.ends_at,
            &participant.status,
            now,
        )
    }

    /// Evaluate live eligibility including the ticket row's durable `status`/`invalidated_at` state.
    ///
    /// Invalidated tickets NEVER become eligible again, even if checked independently.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if stored `users.status` or `events.status` holds a corrupt value.
    pub fn evaluate_live_eligibility_with_ticket(
        ticket: &Self,
        participation: &event_participations::Model,
        event: &events::Model,
        participant: &users::Model,
        now: DateTime<Utc>,
    ) -> Result<TicketEligibility, AppError> {
        if !ticket.is_active() {
            let parsed_account: AccountStatus = participant.status.parse()?;
            if parsed_account != AccountStatus::Active {
                return Ok(TicketEligibility::Ineligible(
                    TicketBlockedReason::ParticipantSuspended,
                ));
            }
            return Ok(TicketEligibility::Ineligible(
                TicketBlockedReason::ParticipationIneligible,
            ));
        }
        Self::evaluate_live_eligibility(participation, event, participant, now)
    }

    /// Permanently invalidate any `active` ticket(s) bound to `participation_ids` inside `tx`
    /// while preserving ticket issuance history (`ticket_code`, `issued_at`).
    ///
    /// Never overwrites an already-invalidated ticket and never deletes ticket rows.
    ///
    /// # Errors
    /// Returns a database error if updating fails.
    pub async fn invalidate_for_participations_in_tx(
        tx: &DatabaseTransaction,
        participation_ids: &[i64],
        invalidated_by: Option<i64>,
        invalidation_reason: Option<&str>,
        now: DateTimeWithTimeZone,
    ) -> Result<u64, AppError> {
        if participation_ids.is_empty() {
            return Ok(0);
        }
        let cleaned_reason = invalidation_reason
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let res = tx
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"UPDATE event_tickets
                     SET status = 'invalidated',
                         invalidated_at = $1,
                         invalidated_by = $2,
                         invalidation_reason = $3,
                         updated_at = $1
                   WHERE participation_id = ANY($4::bigint[])
                     AND status = 'active'",
                [
                    now.into(),
                    invalidated_by.into(),
                    cleaned_reason.into(),
                    participation_ids.to_vec().into(),
                ],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Issue or return the existing durable ticket for an eligible participation inside `tx`.
    ///
    /// # Errors
    /// Returns `ParticipationIneligible` if the participation is not `attendee/registered` or
    /// `speaker/approved`, or `Internal`/`ServiceUnavailable` on entropy/collision/DB failure.
    pub async fn issue_in_tx(
        tx: &DatabaseTransaction,
        participation: &event_participations::Model,
    ) -> Result<Self, AppError> {
        Self::issue_with_generator_in_tx(tx, participation, generate_random_ticket_code).await
    }

    /// Testable variant of [`Self::issue_in_tx`] using a caller-supplied code generator.
    ///
    /// Uses PostgreSQL `ON CONFLICT DO NOTHING RETURNING id` so a `ticket_code` uniqueness
    /// collision never aborts the outer transaction, while non-unique DB errors (FK, CHECK, lock
    /// timeout, I/O) propagate immediately without retry. After any conflict (`None`), re-queries
    /// `participation_id` so existing participation reuse is cleanly distinguished from a code
    /// collision on another participation.
    ///
    /// # Errors
    /// Same as [`Self::issue_in_tx`].
    pub async fn issue_with_generator_in_tx<F>(
        tx: &DatabaseTransaction,
        participation: &event_participations::Model,
        mut generate_code: F,
    ) -> Result<Self, AppError>
    where
        F: FnMut() -> Result<String, AppError>,
    {
        if !Self::is_admissible_participation(participation) {
            return Err(AppError::ParticipationIneligible);
        }

        if let Some(existing) = Self::find_by_participation_id(tx, participation.id).await? {
            if !existing.is_active() {
                return Err(AppError::ParticipationIneligible);
            }
            return Ok(existing);
        }

        for _ in 0..MAX_TICKET_CODE_ATTEMPTS {
            let code = generate_code()?;
            if !is_upper_hex(&code) {
                return Err(AppError::Internal(
                    "generated ticket_code violated canonical 20-char uppercase hex invariant"
                        .into(),
                ));
            }
            let pid = Uuid::new_v4();
            let inserted = tx
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    r"INSERT INTO event_tickets (pid, participation_id, ticket_code, issued_at, created_at, updated_at)
                      VALUES ($1, $2, $3, now(), now(), now())
                      ON CONFLICT DO NOTHING
                      RETURNING id",
                    [pid.into(), participation.id.into(), code.into()],
                ))
                .await?;

            if let Some(row) = inserted {
                let id: i64 = row.try_get("", "id").map_err(AppError::from)?;
                return Entity::find_by_id(id).one(tx).await?.ok_or_else(|| {
                    AppError::Internal("inserted event_tickets row missing".into())
                });
            }

            // A unique constraint prevented the insert: check whether THIS participation now has a
            // ticket (concurrent reuse) vs a `ticket_code` collision with a different participation.
            if let Some(existing) = Self::find_by_participation_id(tx, participation.id).await? {
                return Ok(existing);
            }
        }

        Err(AppError::Internal(format!(
            "failed to allocate unique ticket_code after {MAX_TICKET_CODE_ATTEMPTS} attempts"
        )))
    }

    /// Find ticket by `participation_id`.
    ///
    /// # Errors
    /// Database error.
    pub async fn find_by_participation_id<C: ConnectionTrait>(
        db: &C,
        participation_id: i64,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .one(db)
            .await?)
    }

    /// Owner ticket bundle lookup for `GET /api/v1/me/participations/{participation_id}/ticket` (API-70).
    ///
    /// Enforces participation ownership (`user_id == owner_user_id`), returning `404 not_found`
    /// when nonexistent or owned by someone else, and `409 ticket_not_issued` when owned by the
    /// caller without an issued ticket and not currently admissible (`attendee/registered` or
    /// `speaker/approved`). If an admissible participation (`attendee/registered` or
    /// `speaker/approved`) lacks a ticket row (e.g. approved before `v1.8` or skipped by batch
    /// backfill), lazily backfills the durable ticket inside `begin_locking_tx` following strict
    /// global lock order (`events FOR UPDATE` -> `event_participations FOR UPDATE` ->
    /// `users FOR SHARE`). Also loads the caller's event attendance (`checked_in_at`), including
    /// attendance recorded on an earlier ticket for the same event.
    ///
    /// # Errors
    /// `NotFound`, `TicketNotIssued`, or database errors.
    pub async fn find_own_ticket_bundle(
        db: &DatabaseConnection,
        participation_pid: Uuid,
        owner_user_id: i64,
    ) -> Result<OwnTicketBundle, AppError> {
        let mut participation = event_participations::Entity::find()
            .filter(event_participations::Column::Pid.eq(participation_pid))
            .filter(event_participations::Column::UserId.eq(owner_user_id))
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;

        let (ticket, event) = if let Some(existing) =
            Self::find_by_participation_id(db, participation.id).await?
        {
            let event = events::Entity::find_by_id(participation.event_id)
                .one(db)
                .await?
                .ok_or(AppError::NotFound)?;
            (existing, event)
        } else {
            if !Self::is_admissible_participation(&participation) {
                return Err(AppError::TicketNotIssued);
            }

            let tx = begin_locking_tx(db).await?;
            // Global lock order: events FOR UPDATE -> event_participations FOR UPDATE -> users FOR SHARE
            let locked_event = events::Entity::find_by_id(participation.event_id)
                .lock_exclusive()
                .one(&tx)
                .await?
                .ok_or(AppError::NotFound)?;

            let locked_part = event_participations::Entity::find_by_id(participation.id)
                .filter(event_participations::Column::UserId.eq(owner_user_id))
                .lock_exclusive()
                .one(&tx)
                .await?
                .ok_or(AppError::NotFound)?;

            let _locked_user = users::Model::find_by_id_for_share(&tx, owner_user_id)
                .await?
                .ok_or(AppError::NotFound)?;

            if !Self::is_admissible_participation(&locked_part) {
                let maybe_existing = Self::find_by_participation_id(&tx, locked_part.id).await?;
                tx.rollback().await?;
                let Some(existing) = maybe_existing else {
                    return Err(AppError::TicketNotIssued);
                };
                participation = locked_part;
                (existing, locked_event)
            } else {
                let issued = Self::issue_in_tx(&tx, &locked_part).await?;
                tx.commit().await?;
                participation = locked_part;
                (issued, locked_event)
            }
        };

        let checked_in_at = event_check_ins::Entity::find()
            .filter(event_check_ins::Column::EventId.eq(event.id))
            .filter(event_check_ins::Column::UserId.eq(owner_user_id))
            .one(db)
            .await?
            .map(|ci| ci.checked_in_at);

        Ok(OwnTicketBundle {
            ticket,
            participation,
            event,
            checked_in_at,
        })
    }

    /// Reconciliation count: eligible ongoing/upcoming participations (`published`, `ends_at > now()`,
    /// active user, `attendee/registered` or `speaker/approved`) without a ticket row.
    ///
    /// # Errors
    /// Database error.
    pub async fn count_missing_eligible_tickets<C: ConnectionTrait>(
        db: &C,
    ) -> Result<i64, AppError> {
        let row = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                r"SELECT COUNT(*)::bigint AS cnt
                  FROM event_participations ep
                  JOIN events e ON e.id = ep.event_id
                  JOIN users u ON u.id = ep.user_id
                  WHERE e.status = 'published'
                    AND e.ends_at > now()
                    AND u.status = 'active'
                    AND (
                      (ep.participation_type = 'attendee' AND ep.status = 'registered')
                      OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
                    )
                    AND NOT EXISTS (
                      SELECT 1 FROM event_tickets et WHERE et.participation_id = ep.id
                    )"
                .to_string(),
            ))
            .await?
            .ok_or_else(|| AppError::Internal("reconciliation query returned no row".into()))?;
        Ok(row.try_get("", "cnt")?)
    }
}

pub const CHECK_IN_SYNC_GRACE_HOURS: i64 = 24;
pub const MAX_CHECK_IN_SYNC_BATCH: usize = 500;

/// Lowercase hex SHA-256 of a canonical uppercase 20-char `ticket_code` for PII-free offline packs.
#[must_use]
pub fn hash_ticket_code(ticket_code: &str) -> String {
    use sha2::{Digest, Sha256};

    hex::encode(Sha256::digest(ticket_code.as_bytes()))
}

/// Offline check-in window & post-end sync grace bounds:
/// `(check_in_opens_at = starts_at - 2h, check_in_closes_at = ends_at, sync_closes_at = ends_at + 24h)`.
#[must_use]
pub fn check_in_pack_window_bounds(
    event: &events::Model,
) -> (
    chrono::DateTime<chrono::Utc>,
    chrono::DateTime<chrono::Utc>,
    chrono::DateTime<chrono::Utc>,
) {
    let (opens_at, closes_at) = check_in_window_bounds(event);
    let sync_closes_at = closes_at + chrono::Duration::hours(CHECK_IN_SYNC_GRACE_HOURS);
    (opens_at, closes_at, sync_closes_at)
}

impl Entity {}
