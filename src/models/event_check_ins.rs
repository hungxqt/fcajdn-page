//! Event attendance check-ins (`event_check_ins`, plan §2).
//!
//! Global lock order inside [`Model::admit`]:
//! `events FOR UPDATE` -> `event_participations FOR UPDATE` -> detail row (`attendee_applications`
//! or `speaker_submissions` `FOR UPDATE`) -> `users FOR SHARE` (participant + admin, sorted by
//! ascending `id` and deduplicated when identical) -> leaf `event_check_ins` insert.

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, Utc};
use loco_rs::{controller::views::pagination::PagerMeta, model::query::PageResponse};
use sea_orm::{
    entity::prelude::*, DatabaseTransaction, DbBackend, JoinType, PaginatorTrait, QueryOrder,
    QuerySelect, Statement,
};

pub use super::_entities::event_check_ins::{self, ActiveModel, Column, Entity, Model};
use super::{
    _entities::{event_participations, speaker_submissions},
    attendee_applications::Model as AttendeeAppModel,
    event_participations::ParticipationType,
    event_tickets::{
        self, check_in_window_bounds, Model as TicketModel, TicketBlockedReason, TicketEligibility,
        TICKET_CODE_LEN,
    },
    events, users,
};
use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    services::{begin_locking_tx, participation::sorted_unique_pair},
};

pub type EventCheckIns = Entity;

/// Default page size for `GET /api/v1/admin/events/{event_id}/check-ins` (API-72).
pub const CHECK_IN_DEFAULT_PAGE_SIZE: u64 = 20;

/// Provenance recorded on an attendance row (`qr` or `manual`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckInMethod {
    Qr,
    Manual,
}

impl CheckInMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Qr => "qr",
            Self::Manual => "manual",
        }
    }
}

impl FromStr for CheckInMethod {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "qr" => Ok(Self::Qr),
            "manual" => Ok(Self::Manual),
            other => Err(AppError::Internal(format!(
                "unknown check_in method in database: {other}"
            ))),
        }
    }
}

/// Transactional outcome of [`Model::admit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckInOutcome {
    CheckedIn(Model),
    AlreadyCheckedIn(Model),
}

impl CheckInOutcome {
    #[must_use]
    pub const fn model(&self) -> &Model {
        match self {
            Self::CheckedIn(m) | Self::AlreadyCheckedIn(m) => m,
        }
    }

    #[must_use]
    pub const fn is_new(&self) -> bool {
        matches!(self, Self::CheckedIn(_))
    }

    #[must_use]
    pub const fn result_str(&self) -> &'static str {
        match self {
            Self::CheckedIn(_) => "checked_in",
            Self::AlreadyCheckedIn(_) => "already_checked_in",
        }
    }
}

/// Enriched receipt returned by [`Model::admit_for_view`] for API-71 DTO rendering.
#[derive(Debug, Clone)]
pub struct AdmitReceipt {
    pub outcome: CheckInOutcome,
    pub presented_ticket: event_tickets::Model,
    pub presented_participation: event_participations::Model,
    pub participant: users::Model,
    pub checked_in_by_user: users::Model,
}

/// One joined attendance history item for API-72 (`GET /api/v1/admin/events/{event_id}/check-ins`).
#[derive(Debug, Clone)]
pub struct CheckInHistoryRow {
    pub check_in: Model,
    pub ticket_code: String,
    pub participant_name: String,
    pub participant_type: String,
    pub checked_in_by_pid: Uuid,
    pub checked_in_by_name: String,
}

/// Whole-event attendance counts independent of pagination or `type` filter (API-72 `summary`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckInSummary {
    pub checked_in_total: i64,
    pub checked_in_attendees: i64,
    pub checked_in_speakers: i64,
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

fn ensure_canonical_ticket_code(ticket_code: &str) -> Result<(), AppError> {
    if ticket_code.len() != TICKET_CODE_LEN
        || !ticket_code
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F'))
    {
        return Err(AppError::validation(
            "ticket_id",
            "invalid_ticket_id",
            "Mã vé không hợp lệ.",
        ));
    }
    Ok(())
}

async fn load_checked_in_by(
    tx: &DatabaseTransaction,
    checked_in_by_id: i64,
    current_admin: &users::Model,
) -> Result<users::Model, AppError> {
    if checked_in_by_id == current_admin.id {
        return Ok(current_admin.clone());
    }
    users::Entity::find_by_id(checked_in_by_id)
        .one(tx)
        .await?
        .ok_or_else(|| AppError::Internal("checked_in_by user missing".into()))
}

impl Model {
    /// Admit a participant into the selected event using a normalized `ticket_code` (plan §2).
    ///
    /// # Errors
    /// Returns `Unauthorized`, `AccountSuspended`, `Forbidden`, `NotFound`, `TicketNotFound`,
    /// `ParticipantSuspended`, `ParticipationIneligible`, `CheckInUnavailable`, or DB errors.
    pub async fn admit(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
        method: CheckInMethod,
    ) -> Result<CheckInOutcome, AppError> {
        Self::admit_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            ticket_code,
            method,
            Utc::now(),
        )
        .await
    }

    /// Deterministic clock variant of [`Self::admit`] for window boundary tests.
    ///
    /// # Errors
    /// Same as [`Self::admit`].
    pub async fn admit_at(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
        method: CheckInMethod,
        now: DateTime<Utc>,
    ) -> Result<CheckInOutcome, AppError> {
        Self::admit_with_receipt_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            ticket_code,
            method,
            now,
        )
        .await
        .map(|r| r.outcome)
    }

    /// Transactional admission returning all locked models needed to assemble API-71's response.
    ///
    /// # Errors
    /// Same as [`Self::admit`].
    pub async fn admit_for_view(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
        method: CheckInMethod,
    ) -> Result<AdmitReceipt, AppError> {
        Self::admit_with_receipt_at(
            db,
            actor,
            actor_token_version,
            event_pid,
            ticket_code,
            method,
            Utc::now(),
        )
        .await
    }

    async fn admit_with_receipt_at(
        db: &DatabaseConnection,
        actor: &Actor,
        actor_token_version: i32,
        event_pid: Uuid,
        ticket_code: &str,
        method: CheckInMethod,
        now: DateTime<Utc>,
    ) -> Result<AdmitReceipt, AppError> {
        // 1. Pre-check caller state so direct model/task callers cannot bypass HTTP authorization.
        if actor.status == AccountStatus::Suspended {
            return Err(AppError::AccountSuspended);
        }
        if actor.role != Role::Admin {
            return Err(AppError::Forbidden);
        }
        ensure_canonical_ticket_code(ticket_code)?;

        // 2. Begin locking transaction (`SET LOCAL lock_timeout = '3s'`).
        let tx = begin_locking_tx(db).await?;

        // 3. Lock selected event FOR UPDATE; scoped ticket lookup discovers IDs without exposing another event.
        let event = events::Model::find_by_pid_for_update(&tx, event_pid)
            .await?
            .ok_or(AppError::NotFound)?;

        let (ticket, part_pre) = event_tickets::Entity::find()
            .filter(event_tickets::Column::TicketCode.eq(ticket_code))
            .find_also_related(event_participations::Entity)
            .one(&tx)
            .await?
            .and_then(|(t, p)| {
                p.filter(|part| part.event_id == event.id)
                    .map(|part| (t, part))
            })
            .ok_or(AppError::TicketNotFound)?;

        // 4. Lock participation FOR UPDATE -> detail row FOR UPDATE -> users FOR SHARE (id ASC deduplicated).
        let part = event_participations::Entity::find_by_id(part_pre.id)
            .lock_exclusive()
            .one(&tx)
            .await?
            .filter(|p| p.event_id == event.id)
            .ok_or(AppError::TicketNotFound)?;

        match part.participation_type.as_str() {
            "attendee" => {
                let _ = AttendeeAppModel::find_by_participation_id_for_update(&tx, part.id).await?;
            }
            "speaker" => {
                let _ = speaker_submissions::Entity::find()
                    .filter(speaker_submissions::Column::ParticipationId.eq(part.id))
                    .lock_exclusive()
                    .one(&tx)
                    .await?;
            }
            _ => {}
        }

        let user_ids = sorted_unique_pair(actor.id, part.user_id);
        let locked_users = users::Model::find_by_ids_for_share(&tx, &user_ids).await?;
        let admin_row = locked_users
            .iter()
            .find(|u| u.id == actor.id)
            .cloned()
            .ok_or(AppError::Unauthorized)?;
        let participant = locked_users
            .iter()
            .find(|u| u.id == part.user_id)
            .cloned()
            .ok_or(AppError::TicketNotFound)?;

        // Recheck admin token_version, status, and role AFTER locking.
        if admin_row.token_version != actor_token_version {
            return Err(AppError::Unauthorized);
        }
        if admin_row.account_status()? == AccountStatus::Suspended {
            return Err(AppError::AccountSuspended);
        }
        if admin_row.role()? != Role::Admin {
            return Err(AppError::Forbidden);
        }

        // 5. Validate live participant/participation/event eligibility and `[starts_at - 2h, ends_at)` window.
        match TicketModel::evaluate_live_eligibility(&part, &event, &participant, now)? {
            TicketEligibility::Eligible => {}
            TicketEligibility::Ineligible(TicketBlockedReason::ParticipantSuspended) => {
                return Err(AppError::ParticipantSuspended);
            }
            TicketEligibility::Ineligible(TicketBlockedReason::ParticipationIneligible) => {
                return Err(AppError::ParticipationIneligible);
            }
            TicketEligibility::Ineligible(TicketBlockedReason::EventCancelled) => {
                return Err(AppError::CheckInUnavailable {
                    reason: "cancelled",
                });
            }
            TicketEligibility::Ineligible(TicketBlockedReason::EventCompleted) => {
                return Err(AppError::CheckInUnavailable {
                    reason: "completed",
                });
            }
            TicketEligibility::Ineligible(TicketBlockedReason::EventNotPublished) => {
                return Err(AppError::CheckInUnavailable {
                    reason: "not_published",
                });
            }
            TicketEligibility::Ineligible(TicketBlockedReason::EventEnded) => {
                return Err(AppError::CheckInUnavailable { reason: "ended" });
            }
        }

        let (opens_at, closes_at) = check_in_window_bounds(&event);
        if now >= closes_at {
            return Err(AppError::CheckInUnavailable { reason: "ended" });
        }
        if now < opens_at {
            return Err(AppError::CheckInUnavailable { reason: "not_open" });
        }

        // 6. Deduplicate `(event_id, user_id)` attendance across roles and application history.
        if let Some(existing) = Entity::find()
            .filter(Column::EventId.eq(event.id))
            .filter(Column::UserId.eq(part.user_id))
            .one(&tx)
            .await?
        {
            let checked_in_by_user =
                load_checked_in_by(&tx, existing.checked_in_by, &admin_row).await?;
            tx.commit().await?;
            return Ok(AdmitReceipt {
                outcome: CheckInOutcome::AlreadyCheckedIn(existing),
                presented_ticket: ticket,
                presented_participation: part,
                participant,
                checked_in_by_user,
            });
        }

        // 7. Insert one attendance row (`ON CONFLICT DO NOTHING` keeps `tx` un-aborted on race).
        let pid = Uuid::new_v4();
        let checked_in_at = now.fixed_offset();
        let inserted = tx
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"INSERT INTO event_check_ins
                  (pid, ticket_id, event_id, user_id, checked_in_by, checked_in_at, method, created_at, updated_at)
                  VALUES ($1, $2, $3, $4, $5, $6, $7, $6, $6)
                  ON CONFLICT DO NOTHING
                  RETURNING id",
                [
                    pid.into(),
                    ticket.id.into(),
                    event.id.into(),
                    part.user_id.into(),
                    admin_row.id.into(),
                    checked_in_at.into(),
                    method.as_str().into(),
                ],
            ))
            .await?;

        if let Some(row) = inserted {
            let id: i64 = row.try_get("", "id")?;
            let created = Entity::find_by_id(id)
                .one(&tx)
                .await?
                .ok_or_else(|| AppError::Internal("inserted event_check_ins row missing".into()))?;
            tx.commit().await?;
            return Ok(AdmitReceipt {
                outcome: CheckInOutcome::CheckedIn(created),
                presented_ticket: ticket,
                presented_participation: part,
                participant,
                checked_in_by_user: admin_row,
            });
        }

        // Conflict observed: safely reread the winning `(event_id, user_id)` row and commit.
        let winning = Entity::find()
            .filter(Column::EventId.eq(event.id))
            .filter(Column::UserId.eq(part.user_id))
            .one(&tx)
            .await?
            .ok_or_else(|| AppError::Internal("conflicting event_check_ins row missing".into()))?;
        let checked_in_by_user = load_checked_in_by(&tx, winning.checked_in_by, &admin_row).await?;
        tx.commit().await?;
        Ok(AdmitReceipt {
            outcome: CheckInOutcome::AlreadyCheckedIn(winning),
            presented_ticket: ticket,
            presented_participation: part,
            participant,
            checked_in_by_user,
        })
    }

    /// Paginated attendance history + global event summary for API-72.
    ///
    /// Orders by `(checked_in_at DESC, id DESC)`, derives admission role from the original ticket's
    /// participation (`event_check_ins.ticket_id -> event_tickets.participation_id -> event_participations`),
    /// and computes `summary` across the entire event independent of pagination or `type` filter.
    ///
    /// # Errors
    /// `NotFound` when `event_pid` does not exist, or database errors.
    pub async fn list_for_event<C: ConnectionTrait>(
        db: &C,
        event_pid: Uuid,
        role_filter: Option<ParticipationType>,
        page: u64,
        page_size: u64,
    ) -> Result<(PageResponse<CheckInHistoryRow>, CheckInSummary), AppError> {
        let event = events::Entity::find()
            .filter(events::Column::Pid.eq(event_pid))
            .one(db)
            .await?
            .ok_or(AppError::NotFound)?;

        let sum_row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                r"SELECT
                    COUNT(*)::bigint AS checked_in_total,
                    COUNT(*) FILTER (WHERE ep.participation_type = 'attendee')::bigint AS checked_in_attendees,
                    COUNT(*) FILTER (WHERE ep.participation_type = 'speaker')::bigint AS checked_in_speakers
                  FROM event_check_ins ci
                  JOIN event_tickets et ON et.id = ci.ticket_id
                  JOIN event_participations ep ON ep.id = et.participation_id
                  WHERE ci.event_id = $1",
                [event.id.into()],
            ))
            .await?
            .ok_or_else(|| AppError::Internal("check-in summary query returned no row".into()))?;

        let summary = CheckInSummary {
            checked_in_total: sum_row.try_get("", "checked_in_total")?,
            checked_in_attendees: sum_row.try_get("", "checked_in_attendees")?,
            checked_in_speakers: sum_row.try_get("", "checked_in_speakers")?,
        };

        let mut select = Entity::find()
            .join(
                JoinType::InnerJoin,
                super::_entities::event_check_ins::Relation::EventTickets.def(),
            )
            .join(
                JoinType::InnerJoin,
                super::_entities::event_tickets::Relation::EventParticipations.def(),
            )
            .filter(Column::EventId.eq(event.id));

        if let Some(kind) = role_filter {
            select =
                select.filter(event_participations::Column::ParticipationType.eq(kind.as_str()));
        }

        let ordered = select
            .order_by_desc(Column::CheckedInAt)
            .order_by_desc(Column::Id);

        let paginator = ordered.paginate(db, page_size);
        let counts = paginator.num_items_and_pages().await?;
        let check_ins = paginator.fetch_page(page.saturating_sub(1)).await?;

        if check_ins.is_empty() {
            return Ok((
                PageResponse {
                    page: Vec::new(),
                    meta: PagerMeta {
                        page,
                        page_size,
                        total_pages: counts.number_of_pages,
                        total_items: counts.number_of_items,
                    },
                },
                summary,
            ));
        }

        let ticket_ids: Vec<i64> = check_ins.iter().map(|c| c.ticket_id).collect();
        let tickets_with_parts = event_tickets::Entity::find()
            .filter(event_tickets::Column::Id.is_in(ticket_ids))
            .find_also_related(event_participations::Entity)
            .all(db)
            .await?;

        let mut ticket_map: HashMap<i64, (event_tickets::Model, event_participations::Model)> =
            HashMap::with_capacity(tickets_with_parts.len());
        for (t, p_opt) in tickets_with_parts {
            let p = p_opt.ok_or_else(|| {
                AppError::Internal("event_tickets row missing event_participations".into())
            })?;
            ticket_map.insert(t.id, (t, p));
        }

        let mut user_ids: Vec<i64> = Vec::with_capacity(check_ins.len() * 2);
        for c in &check_ins {
            user_ids.push(c.user_id);
            user_ids.push(c.checked_in_by);
        }
        user_ids.sort_unstable();
        user_ids.dedup();

        let user_map: HashMap<i64, users::Model> = users::Entity::find()
            .filter(super::_entities::users::Column::Id.is_in(user_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect();

        let mut rows = Vec::with_capacity(check_ins.len());
        for ci in check_ins {
            let (t, p) = ticket_map
                .get(&ci.ticket_id)
                .ok_or_else(|| AppError::Internal("check_in ticket missing".into()))?;
            let person = user_map
                .get(&ci.user_id)
                .ok_or_else(|| AppError::Internal("check_in user missing".into()))?;
            let admin_user = user_map
                .get(&ci.checked_in_by)
                .ok_or_else(|| AppError::Internal("check_in admin user missing".into()))?;

            // Validate stored participation_type enum so corrupt data fails closed.
            let role: ParticipationType = p.participation_type.parse()?;
            rows.push(CheckInHistoryRow {
                ticket_code: t.ticket_code.clone(),
                participant_name: person.name.clone(),
                participant_type: role.as_str().to_string(),
                checked_in_by_pid: admin_user.pid,
                checked_in_by_name: admin_user.name.clone(),
                check_in: ci,
            });
        }

        Ok((
            PageResponse {
                page: rows,
                meta: PagerMeta {
                    page,
                    page_size,
                    total_pages: counts.number_of_pages,
                    total_items: counts.number_of_items,
                },
            },
            summary,
        ))
    }
}

impl Entity {}
