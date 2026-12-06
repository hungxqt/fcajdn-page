//! Decoupled Name Badge Roster & Role-Precedence Export Service (`P3-F02-T04`).
//!
//! Combines confirmed attendees (`attendee/registered`), approved speakers (`speaker/approved`),
//! accepted co-speakers (`co_speaker/approved`), active event staff (`event_staff_assignments`),
//! and a decoupled [`VolunteerBadgeProvider`] hook for Phase 4 (`P4-F04`) into one deduplicated
//! primary badge per person (`Speaker > CoSpeaker > Staff > Volunteer > Attendee`).

use std::{collections::BTreeMap, str::FromStr};

use chrono::{DateTime, FixedOffset};
use sea_orm::{DbBackend, FromQueryResult, Statement};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::{
    authz::{policies::can_export_badges, Actor},
    errors::AppError,
    models::{
        admin_audit_logs::{AuditPayload, Model as AdminAuditLog},
        event_check_ins::format_affiliation,
        event_kiosk_configs::{BadgeLayout, Model as KioskConfigModel},
        event_tickets::format_qr_payload,
    },
    services::{begin_locking_tx, check_in_kiosk::authorize_kiosk_caller},
};

pub const MAX_BADGE_PAGE_SIZE: u64 = 500;
pub const DEFAULT_BADGE_PAGE_SIZE: u64 = 100;

/// Role shown on a printed name badge, ordered by display precedence (`P3-F02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BadgeRoleKind {
    Speaker,
    CoSpeaker,
    Staff,
    /// Hook reserved for Phase 4 (`P4-F04`) Volunteer Coordinator assignments.
    Volunteer,
    Attendee,
}

impl BadgeRoleKind {
    /// Precedence rank (`0` is highest: `Speaker > CoSpeaker > Staff > Volunteer > Attendee`).
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Speaker => 0,
            Self::CoSpeaker => 1,
            Self::Staff => 2,
            Self::Volunteer => 3,
            Self::Attendee => 4,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Speaker => "speaker",
            Self::CoSpeaker => "co_speaker",
            Self::Staff => "staff",
            Self::Volunteer => "volunteer",
            Self::Attendee => "attendee",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Speaker => "Speaker",
            Self::CoSpeaker => "Co-Speaker",
            Self::Staff => "Staff",
            Self::Volunteer => "Volunteer",
            Self::Attendee => "Attendee",
        }
    }
}

impl FromStr for BadgeRoleKind {
    type Err = AppError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim() {
            "speaker" => Ok(Self::Speaker),
            "co_speaker" => Ok(Self::CoSpeaker),
            "staff" => Ok(Self::Staff),
            "volunteer" => Ok(Self::Volunteer),
            "attendee" => Ok(Self::Attendee),
            _ => Err(AppError::validation(
                "role",
                "invalid_badge_role",
                "Role filter must be speaker, co_speaker, staff, volunteer, or attendee.",
            )),
        }
    }
}

/// Optional volunteer entry injected by a [`VolunteerBadgeProvider`] implementation.
#[derive(Debug, Clone)]
pub struct VolunteerBadgeInput {
    pub user_id: i64,
    pub user_pid: Uuid,
    pub display_name: String,
    pub company_name: Option<String>,
    pub job_title: Option<String>,
}

/// Extension trait for future Phase 4 (`P4-F04`) volunteer coordinator data sources.
#[async_trait::async_trait]
pub trait VolunteerBadgeProvider: Send + Sync {
    /// Return confirmed volunteer assignments eligible for name badges on `event_id`.
    ///
    /// # Errors
    /// Propagates database/query errors when implemented by a persistence provider.
    async fn list_for_event(
        &self,
        db: &sea_orm::DatabaseConnection,
        event_id: i64,
    ) -> Result<Vec<VolunteerBadgeInput>, AppError>;
}

/// Default Phase 3 provider returning no volunteer rows (kept for isolated tests).
pub struct NoopVolunteerProvider;

#[async_trait::async_trait]
impl VolunteerBadgeProvider for NoopVolunteerProvider {
    async fn list_for_event(
        &self,
        _db: &sea_orm::DatabaseConnection,
        _event_id: i64,
    ) -> Result<Vec<VolunteerBadgeInput>, AppError> {
        Ok(Vec::new())
    }
}

/// Database-backed Phase 4 (`P4-F04`) provider loading active users holding `approved` or
/// `completed` volunteer assignments for the target event.
#[derive(Debug, Clone, Default)]
pub struct DbVolunteerBadgeProvider;

#[async_trait::async_trait]
impl VolunteerBadgeProvider for DbVolunteerBadgeProvider {
    async fn list_for_event(
        &self,
        db: &sea_orm::DatabaseConnection,
        event_id: i64,
    ) -> Result<Vec<VolunteerBadgeInput>, AppError> {
        crate::services::volunteers::list_approved_for_name_badges(db, event_id).await
    }
}

/// Raw badge source candidate prior to person-level deduplication.
/// Intentionally omits `Debug` because it can carry a raw `ticket_code`.
#[derive(Clone)]
pub struct BadgeCandidate {
    pub user_id: i64,
    pub user_pid: Uuid,
    pub display_name: String,
    pub role: BadgeRoleKind,
    pub company_name: Option<String>,
    pub job_title: Option<String>,
    pub participation_pid: Option<Uuid>,
    pub ticket_code: Option<String>,
    pub checked_in_at: Option<DateTime<FixedOffset>>,
}

/// Deduplicated single badge record produced for one event participant or staff member.
/// Intentionally omits `Debug` because it carries `ticket_id` and `qr_payload`.
#[derive(Clone)]
pub struct BadgeRecord {
    pub user_pid: Uuid,
    pub participation_id: Option<Uuid>,
    pub all_participation_pids: Vec<Uuid>,
    pub display_name: String,
    pub role: BadgeRoleKind,
    pub secondary_role: Option<BadgeRoleKind>,
    pub company_name: Option<String>,
    pub job_title: Option<String>,
    pub affiliation: Option<String>,
    pub ticket_id: Option<String>,
    pub qr_payload: Option<String>,
    pub checked_in: bool,
    pub checked_in_at: Option<DateTime<FixedOffset>>,
}

/// Query filters & pagination options for `GET /api/v1/admin/events/{event_id}/badges`.
#[derive(Debug, Clone)]
pub struct BadgeExportFilter {
    pub role: Option<BadgeRoleKind>,
    pub checked_in: Option<bool>,
    pub participation_id: Option<Uuid>,
    pub check_in_id: Option<Uuid>,
    pub include_secondary: bool,
    pub layout: Option<BadgeLayout>,
    pub page: u64,
    pub page_size: u64,
}

/// Paginated or single-badge export payload ready for controller rendering.
pub struct BadgeExportOutcome {
    pub event_id: Uuid,
    pub event_title: String,
    pub default_layout: BadgeLayout,
    pub total_items: u64,
    pub page: u64,
    pub page_size: u64,
    pub total_pages: u64,
    pub items: Vec<BadgeRecord>,
}

#[derive(FromQueryResult)]
struct RawParticipationBadgeRow {
    user_id: i64,
    user_pid: Uuid,
    display_name: String,
    company_name: Option<String>,
    job_title: Option<String>,
    participation_pid: Uuid,
    participation_type: String,
    ticket_code: Option<String>,
    checked_in_at: Option<DateTime<FixedOffset>>,
}

#[derive(FromQueryResult)]
struct RawStaffBadgeRow {
    user_id: i64,
    user_pid: Uuid,
    display_name: String,
    company_name: Option<String>,
    job_title: Option<String>,
    checked_in_at: Option<DateTime<FixedOffset>>,
}

/// Merge and deduplicate raw per-source badge candidates into one primary badge per user
/// according to `Speaker > CoSpeaker > Staff > Volunteer > Attendee`.
#[must_use]
pub fn merge_badge_candidates(
    candidates: Vec<BadgeCandidate>,
    include_secondary: bool,
) -> Vec<BadgeRecord> {
    let mut grouped: BTreeMap<i64, Vec<BadgeCandidate>> = BTreeMap::new();
    for item in candidates {
        grouped.entry(item.user_id).or_default().push(item);
    }

    let mut records = Vec::with_capacity(grouped.len());
    for (_user_id, mut list) in grouped {
        list.sort_by(|a, b| {
            a.role
                .rank()
                .cmp(&b.role.rank())
                .then_with(|| b.ticket_code.is_some().cmp(&a.ticket_code.is_some()))
                .then_with(|| a.participation_pid.cmp(&b.participation_pid))
        });

        let primary = &list[0];
        let secondary_role = if include_secondary {
            list.iter().map(|c| c.role).find(|r| *r != primary.role)
        } else {
            None
        };

        let company_name = list.iter().find_map(|c| {
            c.company_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        });
        let job_title = list.iter().find_map(|c| {
            c.job_title
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        });
        let affiliation = format_affiliation(job_title.as_deref(), company_name.as_deref());

        let mut all_participation_pids = Vec::new();
        for cand in &list {
            if let Some(pid) = cand.participation_pid {
                if !all_participation_pids.contains(&pid) {
                    all_participation_pids.push(pid);
                }
            }
        }

        let ticket_cand = list.iter().find(|c| c.ticket_code.is_some());
        let chosen_ticket = ticket_cand.and_then(|c| c.ticket_code.clone());
        let chosen_participation = ticket_cand
            .and_then(|c| c.participation_pid)
            .or(primary.participation_pid);
        let checked_in_at = list.iter().filter_map(|c| c.checked_in_at).min();
        let qr_payload = chosen_ticket.as_deref().map(format_qr_payload);

        records.push(BadgeRecord {
            user_pid: primary.user_pid,
            participation_id: chosen_participation,
            all_participation_pids,
            display_name: primary.display_name.clone(),
            role: primary.role,
            secondary_role,
            company_name,
            job_title,
            affiliation,
            ticket_id: chosen_ticket,
            qr_payload,
            checked_in: checked_in_at.is_some(),
            checked_in_at,
        });
    }

    records.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
            .then_with(|| a.display_name.cmp(&b.display_name))
            .then_with(|| a.user_pid.cmp(&b.user_pid))
    });
    records
}

async fn load_event_badge_candidates(
    db: &sea_orm::DatabaseConnection,
    event_id: i64,
    volunteer_provider: &dyn VolunteerBadgeProvider,
) -> Result<Vec<BadgeCandidate>, AppError> {
    let part_rows = RawParticipationBadgeRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r"SELECT u.id AS user_id,
                 u.pid AS user_pid,
                 u.name AS display_name,
                 u.company_name,
                 u.job_title,
                 ep.pid AS participation_pid,
                 ep.participation_type,
                 CASE WHEN t.status = 'active' AND t.invalidated_at IS NULL
                      THEN t.ticket_code ELSE NULL END AS ticket_code,
                 ci.checked_in_at
            FROM event_participations ep
            JOIN users u ON u.id = ep.user_id
            LEFT JOIN event_tickets t ON t.participation_id = ep.id
            LEFT JOIN event_check_ins ci
                   ON ci.event_id = ep.event_id AND ci.user_id = ep.user_id
           WHERE ep.event_id = $1
             AND u.status = 'active'
             AND (
               (ep.participation_type = 'attendee' AND ep.status = 'registered')
               OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
             )",
        [event_id.into()],
    ))
    .all(db)
    .await?;

    let staff_rows = RawStaffBadgeRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        r"SELECT DISTINCT u.id AS user_id,
                 u.pid AS user_pid,
                 u.name AS display_name,
                 u.company_name,
                 u.job_title,
                 ci.checked_in_at
            FROM event_staff_assignments esa
            JOIN users u ON u.id = esa.user_id
            LEFT JOIN event_check_ins ci
                   ON ci.event_id = esa.event_id AND ci.user_id = esa.user_id
           WHERE esa.event_id = $1
             AND esa.status = 'active'
             AND esa.revoked_at IS NULL
             AND esa.staff_role IN ('check_in_staff', 'co_organizer')
             AND u.status = 'active'",
        [event_id.into()],
    ))
    .all(db)
    .await?;

    let volunteer_rows = volunteer_provider.list_for_event(db, event_id).await?;

    let mut candidates =
        Vec::with_capacity(part_rows.len() + staff_rows.len() + volunteer_rows.len());
    for row in part_rows {
        let role = match row.participation_type.as_str() {
            "speaker" => BadgeRoleKind::Speaker,
            "co_speaker" => BadgeRoleKind::CoSpeaker,
            _ => BadgeRoleKind::Attendee,
        };
        candidates.push(BadgeCandidate {
            user_id: row.user_id,
            user_pid: row.user_pid,
            display_name: row.display_name,
            role,
            company_name: row.company_name,
            job_title: row.job_title,
            participation_pid: Some(row.participation_pid),
            ticket_code: row.ticket_code,
            checked_in_at: row.checked_in_at,
        });
    }
    for row in staff_rows {
        candidates.push(BadgeCandidate {
            user_id: row.user_id,
            user_pid: row.user_pid,
            display_name: row.display_name,
            role: BadgeRoleKind::Staff,
            company_name: row.company_name,
            job_title: row.job_title,
            participation_pid: None,
            ticket_code: None,
            checked_in_at: row.checked_in_at,
        });
    }
    for row in volunteer_rows {
        candidates.push(BadgeCandidate {
            user_id: row.user_id,
            user_pid: row.user_pid,
            display_name: row.display_name,
            role: BadgeRoleKind::Volunteer,
            company_name: row.company_name,
            job_title: row.job_title,
            participation_pid: None,
            ticket_code: None,
            checked_in_at: None,
        });
    }

    Ok(candidates)
}

/// Fetch filtered name-badge roster (or single kiosk badge) and audit batch exports (`P3-F02-T04`).
///
/// # Errors
/// Returns `KioskBadgePrintDisabled`, `KioskSessionLocked`, `Forbidden`, `NotFound`,
/// `ValidationFailed`, or DB errors.
pub async fn export_badges(
    db: &sea_orm::DatabaseConnection,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    session_locked_event_id: Option<i64>,
    filter: &BadgeExportFilter,
) -> Result<BadgeExportOutcome, AppError> {
    export_badges_with_provider(
        db,
        actor,
        actor_token_version,
        event_pid,
        session_locked_event_id,
        filter,
        &DbVolunteerBadgeProvider,
    )
    .await
}

/// Variant accepting a custom [`VolunteerBadgeProvider`] (used in unit/integration tests and P4-F04).
///
/// # Errors
/// Same as [`export_badges`].
pub async fn export_badges_with_provider(
    db: &sea_orm::DatabaseConnection,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    session_locked_event_id: Option<i64>,
    filter: &BadgeExportFilter,
    volunteer_provider: &dyn VolunteerBadgeProvider,
) -> Result<BadgeExportOutcome, AppError> {
    let ctx = authorize_kiosk_caller(db, actor, actor_token_version, event_pid, false).await?;

    let is_kiosk_locked = session_locked_event_id.is_some();
    if let Some(locked_id) = session_locked_event_id {
        if locked_id != ctx.event.id {
            return Err(AppError::KioskSessionLocked);
        }
    }

    let cfg = KioskConfigModel::find_by_event_id(db, ctx.event.id).await?;
    let allow_kiosk_single_badge = cfg.as_ref().is_none_or(|c| c.allow_badge_print);
    let default_layout = cfg
        .as_ref()
        .map_or(BadgeLayout::A48up, KioskConfigModel::badge_layout);
    let is_single_badge_query = filter.participation_id.is_some() || filter.check_in_id.is_some();

    if !can_export_badges(
        &ctx.actor,
        ctx.caller_row.email_verified_at.is_some(),
        ctx.staff_role,
        is_kiosk_locked,
        allow_kiosk_single_badge,
        is_single_badge_query,
    ) {
        if is_kiosk_locked && is_single_badge_query && !allow_kiosk_single_badge {
            return Err(AppError::KioskBadgePrintDisabled);
        }
        return Err(if is_kiosk_locked && !is_single_badge_query {
            AppError::KioskSessionLocked
        } else {
            AppError::Forbidden
        });
    }

    if filter.page == 0 || filter.page > 1_000_000 {
        return Err(AppError::validation(
            "page",
            "range",
            "page must be between 1 and 1000000.",
        ));
    }
    if filter.page_size == 0 || filter.page_size > MAX_BADGE_PAGE_SIZE {
        return Err(AppError::validation(
            "page_size",
            "range",
            "page_size must be between 1 and 500.",
        ));
    }

    let check_in_user_pid = if let Some(check_in_pid) = filter.check_in_id {
        #[derive(FromQueryResult)]
        struct CheckInUserPid {
            user_pid: Uuid,
        }
        let row = CheckInUserPid::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            r"SELECT u.pid AS user_pid
                FROM event_check_ins ci
                JOIN users u ON u.id = ci.user_id
               WHERE ci.event_id = $1
                 AND ci.pid = $2
                 AND u.status = 'active'",
            [ctx.event.id.into(), check_in_pid.into()],
        ))
        .one(db)
        .await?;
        let Some(row) = row else {
            return Err(AppError::NotFound);
        };
        Some(row.user_pid)
    } else {
        None
    };

    let candidates = load_event_badge_candidates(db, ctx.event.id, volunteer_provider).await?;
    let mut records = merge_badge_candidates(candidates, filter.include_secondary);

    if is_single_badge_query {
        if let Some(target_part_pid) = filter.participation_id {
            records.retain(|r| r.all_participation_pids.contains(&target_part_pid));
        }
        if let Some(target_user_pid) = check_in_user_pid {
            records.retain(|r| r.user_pid == target_user_pid);
        }
        if records.is_empty() {
            return Err(AppError::NotFound);
        }
    } else {
        if let Some(role) = filter.role {
            records.retain(|r| r.role == role);
        }
        if let Some(checked_in) = filter.checked_in {
            records.retain(|r| r.checked_in == checked_in);
        }
    }

    let total_items = u64::try_from(records.len()).unwrap_or(u64::MAX);
    let page_size = filter.page_size;
    let total_pages = if total_items == 0 {
        1
    } else {
        total_items.div_ceil(page_size)
    };
    let offset = usize::try_from((filter.page - 1).saturating_mul(page_size)).unwrap_or(usize::MAX);
    let limit = usize::try_from(page_size).unwrap_or(usize::MAX);
    let items: Vec<BadgeRecord> = records.into_iter().skip(offset).take(limit).collect();

    if !is_single_badge_query {
        let tx = begin_locking_tx(db).await?;
        let layout_str = filter.layout.unwrap_or(default_layout).as_str().to_string();
        AdminAuditLog::record_in_tx(
            &tx,
            ctx.actor.id,
            ctx.event.pid,
            AuditPayload::BadgeRosterExported {
                event_pid: ctx.event.pid,
                count: items.len(),
                layout: layout_str,
                role_filter: filter.role.map(|r| r.as_str().to_string()),
            },
        )
        .await?;
        tx.commit().await?;
    }

    Ok(BadgeExportOutcome {
        event_id: ctx.event.pid,
        event_title: ctx.event.title,
        default_layout,
        total_items,
        page: filter.page,
        page_size,
        total_pages,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precedence_merges_dual_role_and_supports_volunteer_hook() {
        let u_speaker_att = Uuid::new_v4();
        let u_staff_vol = Uuid::new_v4();
        let u_vol_att = Uuid::new_v4();
        let u_staff_only = Uuid::new_v4();
        let att_pid = Uuid::new_v4();
        let spk_pid = Uuid::new_v4();

        let candidates = vec![
            BadgeCandidate {
                user_id: 1,
                user_pid: u_speaker_att,
                display_name: "Alice Speaker".to_string(),
                role: BadgeRoleKind::Attendee,
                company_name: Some("AWS".to_string()),
                job_title: None,
                participation_pid: Some(att_pid),
                ticket_code: Some("11112222333344445555".to_string()),
                checked_in_at: None,
            },
            BadgeCandidate {
                user_id: 1,
                user_pid: u_speaker_att,
                display_name: "Alice Speaker".to_string(),
                role: BadgeRoleKind::Speaker,
                company_name: None,
                job_title: Some("Solutions Architect".to_string()),
                participation_pid: Some(spk_pid),
                ticket_code: Some("AAAABBBBCCCCDDDDEEEE".to_string()),
                checked_in_at: None,
            },
            BadgeCandidate {
                user_id: 2,
                user_pid: u_staff_vol,
                display_name: "Bob Staff".to_string(),
                role: BadgeRoleKind::Volunteer,
                company_name: None,
                job_title: None,
                participation_pid: None,
                ticket_code: None,
                checked_in_at: None,
            },
            BadgeCandidate {
                user_id: 2,
                user_pid: u_staff_vol,
                display_name: "Bob Staff".to_string(),
                role: BadgeRoleKind::Staff,
                company_name: Some("Community".to_string()),
                job_title: None,
                participation_pid: None,
                ticket_code: None,
                checked_in_at: None,
            },
            BadgeCandidate {
                user_id: 3,
                user_pid: u_vol_att,
                display_name: "Chi Volunteer".to_string(),
                role: BadgeRoleKind::Attendee,
                company_name: None,
                job_title: None,
                participation_pid: Some(Uuid::new_v4()),
                ticket_code: Some("99998888777766665555".to_string()),
                checked_in_at: None,
            },
            BadgeCandidate {
                user_id: 3,
                user_pid: u_vol_att,
                display_name: "Chi Volunteer".to_string(),
                role: BadgeRoleKind::Volunteer,
                company_name: None,
                job_title: None,
                participation_pid: None,
                ticket_code: None,
                checked_in_at: None,
            },
            BadgeCandidate {
                user_id: 4,
                user_pid: u_staff_only,
                display_name: "Dan Ops".to_string(),
                role: BadgeRoleKind::Staff,
                company_name: None,
                job_title: Some("Check-in Lead".to_string()),
                participation_pid: None,
                ticket_code: None,
                checked_in_at: None,
            },
        ];

        let merged = merge_badge_candidates(candidates, true);
        assert_eq!(merged.len(), 4);

        let alice = &merged[0];
        assert_eq!(alice.role, BadgeRoleKind::Speaker);
        assert_eq!(alice.secondary_role, Some(BadgeRoleKind::Attendee));
        assert_eq!(alice.participation_id, Some(spk_pid));
        assert_eq!(alice.all_participation_pids, vec![spk_pid, att_pid]);
        assert_eq!(
            alice.affiliation.as_deref(),
            Some("Solutions Architect · AWS")
        );
        assert_eq!(
            alice.qr_payload.as_deref(),
            Some("EH1:AAAABBBBCCCCDDDDEEEE")
        );

        let bob = &merged[1];
        assert_eq!(bob.role, BadgeRoleKind::Staff);
        assert_eq!(bob.secondary_role, Some(BadgeRoleKind::Volunteer));
        assert!(bob.ticket_id.is_none());

        let chi = &merged[2];
        assert_eq!(chi.role, BadgeRoleKind::Volunteer);
        assert_eq!(chi.secondary_role, Some(BadgeRoleKind::Attendee));
        assert!(chi.ticket_id.is_some());

        let dan = &merged[3];
        assert_eq!(dan.role, BadgeRoleKind::Staff);
        assert!(dan.secondary_role.is_none());
        assert!(dan.participation_id.is_none());
    }
}
