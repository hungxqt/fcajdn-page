//! Authorization policies: pure functions over values the caller read on the locked row
//! (design 7.10). Services call these themselves even when the controller already used
//! `RequireAdmin` / `CurrentUser`.

use super::{AccountStatus, Actor, EventStaffRole, Role};
use crate::models::{
    event_announcements::AnnouncementAudience, event_photo_albums::AlbumVisibility,
    event_photos::PhotoStatus, events::EventStatus,
};

/// Suspend/reactivate: an admin acting on someone else, never on an admin or on themselves.
#[must_use]
pub fn can_change_user_status(actor: &Actor, target_id: i64, target_role: Role) -> bool {
    actor.role == Role::Admin && target_id != actor.id && target_role != Role::Admin
}

/// Change global role: an active admin acting on someone else (never self-change).
/// Active-admin count enforcement (`last_admin_protected`) is also checked via
/// `can_demote_active_admin` inside the role-change transaction.
#[must_use]
pub fn can_change_user_role(actor: &Actor, target_id: i64) -> bool {
    actor.role == Role::Admin && actor.status == AccountStatus::Active && target_id != actor.id
}

/// Last-active-admin protection: demoting an active `Admin` to `User` requires at least one
/// other active `Admin` (`active_admin_count > 1`). Promoting a user, no-op transitions, or
/// demoting a suspended `Admin` does not reduce the active admin count (design 7.9.1 / API-49).
#[must_use]
pub fn can_demote_active_admin(
    target_role: Role,
    target_status: AccountStatus,
    new_role: Role,
    active_admin_count: usize,
) -> bool {
    !(target_role == Role::Admin
        && target_status == AccountStatus::Active
        && new_role == Role::User
        && active_admin_count <= 1)
}

/// Last-active-MFA-admin protection (`V52`, `API-49`):
/// when `require_mfa_for_admins` is active, demoting an active MFA-enabled `Admin` to `User`
/// requires at least one other active MFA-enabled `Admin` (`active_mfa_admin_count > 1`).
#[must_use]
pub fn can_demote_active_mfa_admin(
    require_mfa_for_admins: bool,
    target_role: Role,
    target_status: AccountStatus,
    target_has_mfa: bool,
    new_role: Role,
    active_mfa_admin_count: usize,
) -> bool {
    !(require_mfa_for_admins
        && target_role == Role::Admin
        && target_status == AccountStatus::Active
        && target_has_mfa
        && new_role == Role::User
        && active_mfa_admin_count <= 1)
}

/// Last-active-admin protection for self-service deactivation (`API-95`, `V52`):
/// an active `Admin` may close their own account only when at least one other active
/// `Admin` exists (`active_admin_count > 1`). Inactive admins and ordinary users are not blocked.
#[must_use]
pub fn can_deactivate_self(role: Role, status: AccountStatus, active_admin_count: usize) -> bool {
    !(role == Role::Admin && status == AccountStatus::Active && active_admin_count <= 1)
}

/// Event management (create, update, delete draft, publish, cancel): active admin only (design 7.10).
#[must_use]
pub fn can_manage_events(role: Role, status: AccountStatus) -> bool {
    role == Role::Admin && status == AccountStatus::Active
}

/// Non-draft events are public; draft events are visible only to active admins (design 7.10).
#[must_use]
pub fn can_view_event(event_status: EventStatus, is_admin: bool) -> bool {
    event_status != EventStatus::Draft || is_admin
}

/// Attendee list (with emails) is strictly admin-only (design 7.10).
#[must_use]
pub fn can_view_attendees(role: Role) -> bool {
    role == Role::Admin
}

/// Online URL is visible to active admins, `attendee` + `registered` users, or
/// `speaker` + `approved` users (design 7.10.1, I9 / R16). Pending, rejected, and
/// cancelled attendee applications never reveal `online_url`.
#[must_use]
pub fn can_view_online_url(is_admin: bool, viewer_participation: Option<(&str, &str)>) -> bool {
    if is_admin {
        return true;
    }
    matches!(
        viewer_participation,
        Some(("attendee", "registered"))
            | Some(("speaker", "approved"))
            | Some(("co_speaker", "approved"))
    )
}

/// [`can_view_online_url`] for a viewer who may hold an attendee and a speaker participation at
/// once: any admission-granting row is enough (`(type, applicant-visible status)` pairs).
#[must_use]
pub fn can_view_online_url_any(is_admin: bool, viewer_participations: &[(&str, &str)]) -> bool {
    is_admin
        || viewer_participations
            .iter()
            .any(|p| can_view_online_url(false, Some(*p)))
}

/// Own participation (`/me/registrations/*`, `/me/speaker-submissions/*`): strictly owner-only.
/// Global role never bypasses ownership on `/me/*` endpoints (design 7.10, BL-06 / V43).
#[must_use]
pub const fn can_view_own_participation(actor_id: i64, owner_id: i64) -> bool {
    actor_id == owner_id
}

/// Own in-app notification inbox (`/me/notifications/*`): strictly owner-only.
#[must_use]
pub const fn can_access_own_notification(actor_id: i64, owner_user_id: i64) -> bool {
    actor_id == owner_user_id
}

/// Cancelling own participation is allowed for the record owner.
#[must_use]
pub fn can_cancel_own_participation(actor_id: i64, owner_id: i64) -> bool {
    actor_id == owner_id
}

/// Registering as an attendee is allowed for active users.
#[must_use]
pub fn can_register_as_attendee(actor_status: AccountStatus) -> bool {
    actor_status == AccountStatus::Active
}

/// Applying as a speaker is allowed for active users.
#[must_use]
pub fn can_apply_as_speaker(actor_status: AccountStatus) -> bool {
    actor_status == AccountStatus::Active
}

/// Reviewing speaker proposals is strictly for admins.
#[must_use]
pub fn can_review_submissions(role: Role) -> bool {
    role == Role::Admin
}

/// Admin review: Admin only, and cannot review own submission (design 7.10, Q41).
#[must_use]
pub fn can_review_submission(actor: &Actor, applicant_id: i64) -> bool {
    actor.role == Role::Admin && actor.id != applicant_id
}

/// Listing or inspecting the admin attendee-application review queue is strictly for admins (design 7.10).
#[must_use]
pub fn can_review_attendee_applications(role: Role) -> bool {
    role == Role::Admin
}

/// Admin review of an attendee application: active Admin only, and cannot review own application
/// (design 7.10, Q59 / I10).
#[must_use]
pub fn can_review_attendee_application(actor: &Actor, applicant_id: i64) -> bool {
    actor.role == Role::Admin && actor.status == AccountStatus::Active && actor.id != applicant_id
}

/// Adjusting normal event capacity (`API-84`, `API-32`, design `7.16.1`): active Admin only.
#[must_use]
pub fn can_adjust_event_capacity(admin: &Actor) -> bool {
    can_manage_events(admin.role, admin.status)
}

/// Public program entries: non-draft event and approved speaker participation (`Q45(b)`).
#[must_use]
pub fn is_public_program_entry(
    event_status: EventStatus,
    participation_status: &str,
    speaker_status: AccountStatus,
) -> bool {
    event_status != EventStatus::Draft
        && participation_status == "approved"
        && speaker_status == AccountStatus::Active
}

/// Public speaker portfolio (`API-110`): active account with at least one approved talk on a
/// `published` or `completed` event.
#[must_use]
pub fn can_view_public_speaker_portfolio(
    user_status: AccountStatus,
    has_approved_public_talk: bool,
) -> bool {
    user_status == AccountStatus::Active && has_approved_public_talk
}

/// Public speaker avatar (`API-111`): active account, active avatar row, and at least one approved
/// talk on a non-draft event (`published`, `completed`, or `cancelled`).
#[must_use]
pub fn can_view_public_speaker_avatar(
    user_status: AccountStatus,
    avatar_status: &str,
    has_approved_non_draft_talk: bool,
) -> bool {
    user_status == AccountStatus::Active && avatar_status == "active" && has_approved_non_draft_talk
}

/// Public member community profile (`P4-F01`): active account with opt-in
/// `public_profile_enabled`, or authenticated owner preview. Suspended/deactivated accounts
/// and non-owner callers when opted out are always denied (`404 not_found` at HTTP boundary).
#[must_use]
pub fn can_view_public_member_profile(
    target_status: AccountStatus,
    public_profile_enabled: bool,
    is_owner: bool,
) -> bool {
    target_status == AccountStatus::Active && (public_profile_enabled || is_owner)
}

/// Public member avatar (`P4-F01`): active account, active avatar row, and opt-in
/// `public_profile_enabled` (or authenticated owner preview).
#[must_use]
pub fn can_fetch_public_member_avatar(
    target_status: AccountStatus,
    avatar_status: &str,
    public_profile_enabled: bool,
    is_owner: bool,
) -> bool {
    can_view_public_member_profile(target_status, public_profile_enabled, is_owner)
        && avatar_status == "active"
}

/// Managing presentation files (init, complete, delete): active owner while submission is
/// `pending`, `revision_requested`, or `approved`, event is `published`, and `now < materials_deadline` (design 11.18.2).
#[must_use]
pub fn can_manage_own_submission_files(
    actor: &Actor,
    owner_id: i64,
    participation_status: &str,
    event_status: EventStatus,
    now: chrono::DateTime<chrono::Utc>,
    materials_deadline: chrono::DateTime<chrono::Utc>,
) -> bool {
    actor.status == AccountStatus::Active
        && actor.id == owner_id
        && matches!(
            participation_status,
            "pending" | "revision_requested" | "approved"
        )
        && event_status == EventStatus::Published
        && now < materials_deadline
}

/// Downloading a presentation file: active owner or active admin, file belongs to the submission,
/// and file is currently `active` (design 11.18.2).
#[must_use]
pub fn can_download_submission_file(
    actor: &Actor,
    owner_id: i64,
    submission_id: i64,
    file_submission_id: i64,
    file_status: &str,
) -> bool {
    actor.status == AccountStatus::Active
        && (actor.role == Role::Admin || actor.id == owner_id)
        && file_submission_id == submission_id
        && file_status == "active"
}

/// Managing own avatar (API-54, API-55, API-60, API-61): active owner whose account is verified
/// (`email_verified_at` is present). Global role never grants access to manage another user's
/// avatar (design 7.13.1, 8.13, 8.18).
#[must_use]
pub fn can_manage_own_avatar(actor: &Actor, owner_id: i64, email_verified: bool) -> bool {
    actor.status == AccountStatus::Active && actor.id == owner_id && email_verified
}

/// Viewing avatar bytes (API-56): active, account-verified caller who is either an Admin or the
/// avatar's owner, and the avatar row belongs to `owner_id` with status `active` (design 7.13.1,
/// 8.13).
#[must_use]
pub fn can_view_avatar(
    actor: &Actor,
    actor_email_verified: bool,
    owner_id: i64,
    avatar_user_id: i64,
    avatar_status: &str,
) -> bool {
    actor.status == AccountStatus::Active
        && actor_email_verified
        && (actor.role == Role::Admin || actor.id == owner_id)
        && avatar_user_id == owner_id
        && avatar_status == "active"
}

/// Manual account verification (API-57): active Admin acting on another user (never self).
/// Independent of target status (suspended targets can be verified without reactivating them)
/// and independent of event participations (design 7.13.1, 7.14).
#[must_use]
pub fn can_verify_account(actor: &Actor, target_id: i64) -> bool {
    actor.role == Role::Admin && actor.status == AccountStatus::Active && actor.id != target_id
}

/// Managing global email ownership policies (API-62, API-63): active, account-verified Admin
/// only (design v1.6, 7.15).
#[must_use]
pub fn can_manage_email_ownership_policies(actor: &Actor, actor_email_verified: bool) -> bool {
    actor.role == Role::Admin && actor.status == AccountStatus::Active && actor_email_verified
}

/// Approving attendee slide sharing (`admin_share_slides_approved = true` on API-73): active
/// Admin only, and never on their own speaker submission (two-party `ADR-022` + `Q41` self-review
/// prevention).
#[must_use]
pub fn can_approve_slide_sharing(admin: &Actor, speaker_user_id: i64) -> bool {
    admin.role == Role::Admin
        && admin.status == AccountStatus::Active
        && admin.id != speaker_user_id
}

/// Whether a talk's slide metadata is eligible to appear on the public program (`API-16`) and
/// unlock for confirmed participants (`API-75`).
#[must_use]
pub fn is_slide_shared_on_program(
    event_status: EventStatus,
    now: chrono::DateTime<chrono::Utc>,
    event_starts_at: chrono::DateTime<chrono::Utc>,
    submission_status: &str,
    speaker_share_slides: bool,
    admin_share_slides_approved: bool,
    file_status: Option<&str>,
) -> bool {
    matches!(
        event_status,
        EventStatus::Published | EventStatus::Completed
    ) && now >= event_starts_at
        && submission_status == "approved"
        && speaker_share_slides
        && admin_share_slides_approved
        && file_status == Some("active")
}

/// Downloading a shared program presentation file (`API-75` and `shared_slide.can_download` on
/// `API-16`): requires an `active` user, unlocked two-party shared active slides on a
/// `published`/`completed` event (`now >= event.starts_at`), and the viewer is an `Admin` or
/// holds `attendee/registered` or `speaker/approved` on the same event.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn can_download_shared_program_slide(
    actor: &Actor,
    event_status: EventStatus,
    now: chrono::DateTime<chrono::Utc>,
    event_starts_at: chrono::DateTime<chrono::Utc>,
    viewer_participation: Option<(&str, &str)>,
    submission_status: &str,
    speaker_share_slides: bool,
    admin_share_slides_approved: bool,
    file_status: Option<&str>,
) -> bool {
    actor.status == AccountStatus::Active
        && is_slide_shared_on_program(
            event_status,
            now,
            event_starts_at,
            submission_status,
            speaker_share_slides,
            admin_share_slides_approved,
            file_status,
        )
        && (actor.role == Role::Admin
            || matches!(
                viewer_participation,
                Some(("attendee", "registered"))
                    | Some(("speaker", "approved"))
                    | Some(("co_speaker", "approved"))
            ))
}

/// Public post-event library slide download gate (`P4-F02`): requires a `completed` event, an
/// `approved` submission with an `active` slide file, two-party participant slide sharing
/// (`speaker_share_slides` AND `admin_share_slides_approved`), AND explicit four-flag public
/// library consent (`speaker_allow_public_slides` AND `admin_public_slides_approved`).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn can_download_public_library_slide(
    event_status: EventStatus,
    submission_status: &str,
    speaker_share_slides: bool,
    admin_share_slides_approved: bool,
    speaker_allow_public_slides: bool,
    admin_public_slides_approved: bool,
    file_status: Option<&str>,
) -> bool {
    event_status == EventStatus::Completed
        && submission_status == "approved"
        && speaker_share_slides
        && admin_share_slides_approved
        && speaker_allow_public_slides
        && admin_public_slides_approved
        && file_status == Some("active")
}

/// Curating community resources or moderating event-scoped resources (`P4-F02`): active `Admin`
/// manages global and event-linked resources; active `CoOrganizer` (`event_staff`) manages only
/// resources linked to their assigned event (`resource_has_event_id && staff_role == CoOrganizer`).
#[must_use]
pub fn can_manage_community_resource(
    actor: &Actor,
    resource_event_id: Option<i64>,
    staff_role: Option<EventStaffRole>,
) -> bool {
    if actor.status != AccountStatus::Active {
        return false;
    }
    if actor.role == Role::Admin {
        return true;
    }
    resource_event_id.is_some() && matches!(staff_role, Some(EventStaffRole::CoOrganizer))
}

/// Submitting or editing overall event feedback (`API-79`, `API-78` `can_submit`): requires an
/// `active` user holding `attendee/registered` on a `published` or `completed` event within the
/// open window `[event_ends_at, feedback_closes_at)`.
#[must_use]
pub fn can_submit_event_feedback(
    actor: &Actor,
    event_status: EventStatus,
    now: chrono::DateTime<chrono::Utc>,
    event_ends_at: chrono::DateTime<chrono::Utc>,
    feedback_closes_at: chrono::DateTime<chrono::Utc>,
    viewer_participation: Option<(&str, &str)>,
) -> bool {
    actor.status == AccountStatus::Active
        && matches!(
            event_status,
            EventStatus::Published | EventStatus::Completed
        )
        && now >= event_ends_at
        && now < feedback_closes_at
        && matches!(viewer_participation, Some(("attendee", "registered")))
}

/// Submitting or editing speaker session feedback (`API-80`): requires all overall event feedback
/// preconditions, an `approved` speaker submission belonging to the same event, and the caller is
/// not the speaker owner (`actor.id != speaker_user_id`).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn can_submit_session_feedback(
    actor: &Actor,
    event_id: i64,
    event_status: EventStatus,
    now: chrono::DateTime<chrono::Utc>,
    event_ends_at: chrono::DateTime<chrono::Utc>,
    feedback_closes_at: chrono::DateTime<chrono::Utc>,
    viewer_participation: Option<(&str, &str)>,
    submission_event_id: i64,
    submission_status: &str,
    speaker_user_id: i64,
) -> bool {
    can_submit_event_feedback(
        actor,
        event_status,
        now,
        event_ends_at,
        feedback_closes_at,
        viewer_participation,
    ) && submission_event_id == event_id
        && submission_status == "approved"
        && actor.id != speaker_user_id
}

const ALL_ANNOUNCEMENT_AUDIENCES: &[AnnouncementAudience] = &[
    AnnouncementAudience::AllConfirmed,
    AnnouncementAudience::ConfirmedAttendees,
    AnnouncementAudience::ApprovedSpeakers,
];
const ATTENDEE_ANNOUNCEMENT_AUDIENCES: &[AnnouncementAudience] = &[
    AnnouncementAudience::AllConfirmed,
    AnnouncementAudience::ConfirmedAttendees,
];
const SPEAKER_ANNOUNCEMENT_AUDIENCES: &[AnnouncementAudience] = &[
    AnnouncementAudience::AllConfirmed,
    AnnouncementAudience::ApprovedSpeakers,
];

/// Announcement audience segments visible to a caller on `API-109`
/// (`GET /api/v1/events/{event_id}/announcements`). Returns `None` (`403 announcement_ineligible`)
/// when the user is inactive, the event is a draft (for non-admins), or the user holds neither
/// confirmed attendee (`registered`) nor approved speaker (`approved`) status.
#[must_use]
pub fn viewer_announcement_audiences(
    actor: &Actor,
    event_status: EventStatus,
    viewer_participation: Option<(&str, &str)>,
) -> Option<&'static [AnnouncementAudience]> {
    if actor.status != AccountStatus::Active {
        return None;
    }
    if actor.role == Role::Admin {
        return Some(ALL_ANNOUNCEMENT_AUDIENCES);
    }
    if event_status == EventStatus::Draft {
        return None;
    }
    match viewer_participation {
        Some(("attendee", "registered")) => Some(ATTENDEE_ANNOUNCEMENT_AUDIENCES),
        Some(("speaker", "approved")) => Some(SPEAKER_ANNOUNCEMENT_AUDIENCES),
        _ => None,
    }
}

/// Managing scoped per-event staff assignments (`API-118..120`): active global Admin only.
#[must_use]
pub fn can_manage_event_staff(role: Role, status: AccountStatus) -> bool {
    role == Role::Admin && status == AccountStatus::Active
}

/// Whether caller has at least `required` privilege on an event (`Admin` bypasses per-event table;
/// non-Admin staff require `Active` + verified email + active `staff_role >= required`).
#[must_use]
pub fn can_access_event_as_staff(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    required: EventStaffRole,
) -> bool {
    if actor.status != AccountStatus::Active {
        return false;
    }
    if actor.role == Role::Admin {
        return true;
    }
    actor_email_verified && staff_role.is_some_and(|r| r >= required)
}

/// Check-in admission (`API-71`, `API-135`): active global Admin may admit any valid ticket;
/// active email-verified `check_in_staff`/`co_organizer` may admit others' tickets, never self.
#[must_use]
pub fn can_admit_check_in(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    ticket_owner_id: i64,
) -> bool {
    if actor.status != AccountStatus::Active {
        return false;
    }
    if actor.role == Role::Admin {
        return true;
    }
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CheckInStaff,
    ) && actor.id != ticket_owner_id
}

/// Viewing attendee roster & application details (`API-36`, `API-52`, `API-53`):
/// active Admin or active email-verified `co_organizer`.
#[must_use]
pub fn can_view_event_attendees(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Approving/rejecting attendee applications (`API-50`, `API-51`): active Admin or active
/// email-verified `co_organizer`, never on self (`actor.id != applicant_id`).
#[must_use]
pub fn can_review_attendee_application_for_event(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    applicant_id: i64,
) -> bool {
    actor.id != applicant_id
        && can_access_event_as_staff(
            actor,
            actor_email_verified,
            staff_role,
            EventStaffRole::CoOrganizer,
        )
}

/// Revoking an attendee registration (`POST /api/v1/admin/registrations/{id}/revoke`):
/// active global `Admin`, never on self (`actor.id != applicant_id`).
#[must_use]
pub fn can_revoke_attendee_for_event(actor: &Actor, applicant_id: i64) -> bool {
    actor.id != applicant_id && can_manage_events(actor.role, actor.status)
}

/// Lifting a per-event self-service revocation restriction (`RequireAdmin`): active global `Admin`.
#[must_use]
pub fn can_lift_participation_restriction(role: Role, status: AccountStatus) -> bool {
    can_manage_events(role, status)
}

/// Viewing per-event intake question builder metadata (`API-132`): active global `Admin` or
/// active email-verified event-scoped `co_organizer` (denies `check_in_staff`).
#[must_use]
pub fn can_view_event_intake_questions(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Reviewing speaker submissions (`API-38..41`, `API-73`, `API-98`, `API-99`): active Admin or
/// active email-verified `co_organizer`, never self.
#[must_use]
pub fn can_review_submission_for_event(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    applicant_id: i64,
) -> bool {
    actor.id != applicant_id
        && can_access_event_as_staff(
            actor,
            actor_email_verified,
            staff_role,
            EventStaffRole::CoOrganizer,
        )
}

/// Two-party slide sharing approval (`API-73`): active Admin or `co_organizer`, never self.
#[must_use]
pub fn can_approve_slide_sharing_for_event(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    speaker_user_id: i64,
) -> bool {
    actor.id != speaker_user_id
        && can_access_event_as_staff(
            actor,
            actor_email_verified,
            staff_role,
            EventStaffRole::CoOrganizer,
        )
}

/// Downloading a submission presentation file (`API-29`, `API-42`): active owner, global Admin,
/// or active email-verified `co_organizer` on the parent event.
#[must_use]
pub fn can_download_submission_file_for_event(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    owner_id: i64,
    submission_id: i64,
    file_submission_id: i64,
    file_status: &str,
) -> bool {
    actor.status == AccountStatus::Active
        && file_submission_id == submission_id
        && file_status == "active"
        && (actor.role == Role::Admin
            || actor.id == owner_id
            || can_access_event_as_staff(
                actor,
                actor_email_verified,
                staff_role,
                EventStaffRole::CoOrganizer,
            ))
}

/// Managing post-event recap and recording links (`API-128`): active global Admin or active
/// email-verified `co_organizer` assigned to the event (`check_in_staff` is denied).
#[must_use]
pub fn can_manage_event_recap(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Managing Lucky Draw / Swag Picker (`P1-F03`): active global Admin or active email-verified
/// `co_organizer` assigned to the event (`check_in_staff` and regular members are denied).
#[must_use]
pub fn can_manage_lucky_draw(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Managing pre-event lab checklists (`P2-F03`): active global `Admin` on any event, or
/// active email-verified `co_organizer` assigned to the event (`check_in_staff` and members
/// are denied).
#[must_use]
pub fn can_manage_lab_checklists(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Managing Live Polls & Mini-Quizzes (`P2-F01`): active global Admin or active email-verified
/// `co_organizer` assigned to the event (`check_in_staff` and regular members are denied).
#[must_use]
pub fn can_manage_event_polls(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Tracking personal pre-event lab checklist progress (`P2-F03`): active confirmed participant
/// (`attendee/registered`, `speaker/approved`, or `co_speaker/approved`) on a `published` event.
#[must_use]
pub fn can_track_lab_checklist(
    viewer: &Actor,
    is_confirmed_participant: bool,
    event_status: EventStatus,
) -> bool {
    viewer.status == AccountStatus::Active
        && is_confirmed_participant
        && event_status == EventStatus::Published
}

/// Managing community-wide (global) referral codes (`P2-F05`): active global Admin only.
#[must_use]
pub fn can_manage_global_referral_codes(actor: &Actor) -> bool {
    can_manage_events(actor.role, actor.status)
}

/// Managing event-scoped referral codes or viewing event-level attribution (`P2-F05`):
/// active global Admin or active email-verified `co_organizer` assigned to the event
/// (`check_in_staff` and regular members are denied).
#[must_use]
pub fn can_manage_event_referral_codes(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Viewing event-level discovery/referral attribution breakdown (`P2-F05`).
#[must_use]
pub fn can_view_event_attribution(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}
/// Editing own speaker session `recording_url` / `repo_url` (`API-129`): strictly active owner
/// (`BL-06`), `speaker/approved`, non-draft non-cancelled event (`published | completed`), and
/// not locked by Admin moderation (`!resources_locked_by_admin`).
#[must_use]
pub fn can_edit_speaker_session_resources(
    actor: &Actor,
    owner_id: i64,
    participation_type: &str,
    participation_status: &str,
    event_status: EventStatus,
    resources_locked_by_admin: bool,
) -> bool {
    actor.status == AccountStatus::Active
        && actor.id == owner_id
        && participation_type == "speaker"
        && participation_status == "approved"
        && matches!(
            event_status,
            EventStatus::Published | EventStatus::Completed
        )
        && !resources_locked_by_admin
}

/// Minting or retrieving an attendance or speaker certificate (`API-130`): active owner (`BL-06`),
/// `completed` event, AND either `attendee/registered` with verified `event_check_ins` OR
/// `speaker/approved` (no door scan required for remote speakers).
#[must_use]
pub fn can_issue_certificate(
    actor: &Actor,
    owner_id: i64,
    participation_type: &str,
    participation_status: &str,
    event_status: EventStatus,
    has_check_in: bool,
) -> bool {
    if actor.status != AccountStatus::Active
        || actor.id != owner_id
        || event_status != EventStatus::Completed
    {
        return false;
    }
    match (participation_type, participation_status) {
        ("attendee", "registered") => has_check_in,
        ("speaker" | "co_speaker", "approved") => true,
        _ => false,
    }
}

/// Managing an event's photo gallery (upload, curate metadata, reorder, retire, album visibility,
/// and resolve takedowns): active global `Admin` on any event, or active email-verified
/// `co_organizer` on a non-draft event. `check_in_staff` and unverified users are denied.
#[must_use]
pub fn can_manage_event_photos(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    event_status: EventStatus,
) -> bool {
    if actor.status != AccountStatus::Active {
        return false;
    }
    if actor.role == Role::Admin {
        return true;
    }
    if event_status == EventStatus::Draft {
        return false;
    }
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Viewing an event's photo album and streaming active photo variants (`GET /photos`,
/// `GET /photos/{photo_id}/{variant}`):
/// - Draft events: active global `Admin` only (`404` otherwise).
/// - `hidden` album (non-draft): organizers (`Admin` or verified `co_organizer`).
/// - `participants_only` album (non-draft): eligible event participant, assigned staff
///   (`check_in_staff` / `co_organizer`), or `Admin`.
/// - `public` album (non-draft): any viewer.
#[must_use]
pub fn can_view_event_photo_album(
    viewer: Option<&Actor>,
    viewer_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    event_status: EventStatus,
    visibility: AlbumVisibility,
    is_eligible_participant: bool,
) -> bool {
    let is_active_admin =
        viewer.is_some_and(|v| v.status == AccountStatus::Active && v.role == Role::Admin);
    if is_active_admin {
        return true;
    }
    if event_status == EventStatus::Draft {
        return false;
    }
    match visibility {
        AlbumVisibility::Public => true,
        AlbumVisibility::ParticipantsOnly => {
            let Some(v) = viewer else {
                return false;
            };
            if v.status != AccountStatus::Active {
                return false;
            }
            is_eligible_participant
                || can_access_event_as_staff(
                    v,
                    viewer_email_verified,
                    staff_role,
                    EventStaffRole::CheckInStaff,
                )
        }
        AlbumVisibility::Hidden => viewer.is_some_and(|v| {
            can_manage_event_photos(v, viewer_email_verified, staff_role, event_status)
        }),
    }
}

/// Submitting a photo removal (takedown) request (`POST .../takedown-requests`):
/// active verified participant (or assigned staff/admin) on an active photo inside a visible
/// album. Non-participants on a `public` album cannot submit takedown requests.
#[must_use]
pub fn can_request_photo_takedown(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    event_status: EventStatus,
    visibility: AlbumVisibility,
    photo_status: PhotoStatus,
    is_eligible_participant: bool,
) -> bool {
    if actor.status != AccountStatus::Active || photo_status != PhotoStatus::Active {
        return false;
    }
    if !can_view_event_photo_album(
        Some(actor),
        actor_email_verified,
        staff_role,
        event_status,
        visibility,
        is_eligible_participant,
    ) {
        return false;
    }
    if actor.role == Role::Admin {
        return true;
    }
    actor_email_verified && (is_eligible_participant || staff_role.is_some())
}

/// Viewing a speaker submission's own feedback summary & digest
/// (`GET /api/v1/me/speaker-submissions/{id}/feedback-*`).
///
/// Strictly preserves BL-06: only the primary speaker or an accepted (non-revoked) co-speaker
/// may access the submission's feedback; unrelated users, including global Admins, receive `false`
/// (mapped by the service to `404 NotFound`).
#[must_use]
pub const fn can_view_speaker_submission_feedback(
    actor_id: i64,
    primary_speaker_user_id: i64,
    is_accepted_co_speaker: bool,
) -> bool {
    actor_id == primary_speaker_user_id || is_accepted_co_speaker
}

/// Accessing an event's Attendee Networking Directory (browse, view member details, scoped avatars):
/// caller must be `Active`, the event must be published/completed (never `Draft` or `Cancelled`) with
/// `directory_enabled == true`, and the caller must be a confirmed participant (`attendee/registered`,
/// `speaker/approved`, or `co_speaker/approved`), active global `Admin`, or active verified event staff
/// (`check_in_staff` / `co_organizer`).
#[must_use]
pub fn can_access_event_directory(
    actor: &Actor,
    actor_email_verified: bool,
    event_status: EventStatus,
    directory_enabled: bool,
    is_confirmed_participant: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    if actor.status != AccountStatus::Active
        || matches!(event_status, EventStatus::Draft | EventStatus::Cancelled)
        || !directory_enabled
    {
        return false;
    }
    if actor.role == Role::Admin {
        return true;
    }
    is_confirmed_participant
        || can_access_event_as_staff(
            actor,
            actor_email_verified,
            staff_role,
            EventStaffRole::CheckInStaff,
        )
}

/// Opting into or appearing inside an event's Attendee Networking Directory requires an `Active`
/// account and confirmed participant status on the event.
#[must_use]
pub fn can_participate_in_event_directory(actor: &Actor, is_confirmed_participant: bool) -> bool {
    actor.status == AccountStatus::Active && is_confirmed_participant
}

/// Creating, updating, duplicating, archiving, or restoring global reusable event prep checklist
/// templates (`P3-F04`): active global `Admin` only.
#[must_use]
pub fn can_manage_prep_templates(actor: &Actor) -> bool {
    actor.status == AccountStatus::Active && actor.role == Role::Admin
}

/// Viewing reusable event prep checklist templates (`GET /api/v1/admin/prep-templates*`):
/// active global `Admin` (all templates) or active email-verified user with an active
/// `co_organizer` assignment (active templates only). Rejects `check_in_staff` and regular users.
#[must_use]
pub fn can_view_prep_templates(
    actor: &Actor,
    actor_email_verified: bool,
    has_co_organizer_assignment: bool,
) -> bool {
    if actor.status != AccountStatus::Active {
        return false;
    }
    if actor.role == Role::Admin {
        return true;
    }
    actor_email_verified && has_co_organizer_assignment
}

/// Global sponsor & community partner catalog management (`P3-F01`): active admin only.
#[must_use]
pub fn can_manage_sponsor_catalog(actor: &Actor) -> bool {
    actor.role == Role::Admin && actor.status == AccountStatus::Active
}

/// Reading the admin sponsor catalog picker (`GET /api/v1/admin/sponsors`): active admin or
/// active email-verified staff user holding `co_organizer` on at least one event.
#[must_use]
pub fn can_read_sponsor_catalog(
    actor: &Actor,
    actor_email_verified: bool,
    has_co_organizer_assignment: bool,
) -> bool {
    if actor.status != AccountStatus::Active {
        return false;
    }
    if actor.role == Role::Admin {
        return true;
    }
    actor_email_verified && has_co_organizer_assignment
}

/// Viewing and mutating an event's internal prep checklist (`P3-F04`):
/// strictly internal to active global `Admin` or active email-verified `co_organizer` assigned to
/// the event. Explicitly rejects `check_in_staff` and regular users.
#[must_use]
pub fn can_manage_event_prep_tasks(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Attaching, editing, reordering, or detaching `event_sponsors` (`P3-F01`): active admin or
/// active email-verified `co_organizer` assigned to the event (`check_in_staff` denied).
#[must_use]
pub fn can_manage_event_sponsors(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Applying or withdrawing as an event volunteer (`P4-F04`): active account with verified email.
/// Intentionally independent of `event_participations` (attendees/speakers may volunteer).
#[must_use]
pub fn can_apply_as_volunteer(actor: &Actor, actor_email_verified: bool) -> bool {
    actor.status == AccountStatus::Active && actor_email_verified
}

/// Managing volunteer roles, reviewing applications, and confirming volunteer completion (`P4-F04`):
/// active global `Admin` or active email-verified `co_organizer` assigned to the event
/// (`check_in_staff` and regular members denied).
#[must_use]
pub fn can_manage_event_volunteers(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Reviewing or confirming completion of a specific volunteer assignment (`P4-F04`):
/// requires volunteer management authorization AND prohibits self-review (`actor.id != applicant_user_id`).
#[must_use]
pub fn can_review_volunteer_application(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    applicant_user_id: i64,
) -> bool {
    can_manage_event_volunteers(actor, actor_email_verified, staff_role)
        && actor.id != applicant_user_id
}

/// Configuring Kiosk settings or exit PIN for an event (`P3-F02-T02`): active global `Admin`
/// or active email-verified `co_organizer`.
#[must_use]
pub fn can_configure_kiosk(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CoOrganizer,
    )
}

/// Operating the check-in kiosk for an event (`P3-F02-T02`): active global `Admin` or active
/// email-verified `check_in_staff` / `co_organizer`.
#[must_use]
pub fn can_use_kiosk(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
) -> bool {
    can_access_event_as_staff(
        actor,
        actor_email_verified,
        staff_role,
        EventStaffRole::CheckInStaff,
    )
}

/// Exporting or printing name badges for an event (`P3-F02-T02`):
/// - Batch roster (`is_single_badge_query == false`) requires an unlocked session and
///   `Admin` or email-verified `co_organizer`.
/// - Single badge (`is_single_badge_query == true`) is allowed for `check_in_staff`+ when
///   unlocked, or when kiosk-locked only if `allow_kiosk_single_badge` is enabled.
#[must_use]
pub fn can_export_badges(
    actor: &Actor,
    actor_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    is_kiosk_locked: bool,
    allow_kiosk_single_badge: bool,
    is_single_badge_query: bool,
) -> bool {
    if !can_use_kiosk(actor, actor_email_verified, staff_role) {
        return false;
    }
    if is_kiosk_locked {
        return is_single_badge_query && allow_kiosk_single_badge;
    }
    if is_single_badge_query {
        return true;
    }
    can_configure_kiosk(actor, actor_email_verified, staff_role)
}

/// No admin creates, reverses, replaces or credits contribution rows for themselves, and a
/// re-score touching the actor's rows is refused for that actor (FR-PTS-23, design 5.4). Used by
/// every admin write path, the bulk preview and the re-score preview.
#[must_use]
pub const fn can_adjust_contributions(actor_id: i64, member_id: i64) -> bool {
    actor_id != member_id
}

/// Publicly eligible for the community leaderboard (FR-LB-01, design 4.11): an active account
/// with a public profile that opted in. The Rust mirror of
/// `services::contributions::PUBLIC_ELIGIBILITY_SQL`, for non-SQL paths and the viewer reason.
#[must_use]
pub fn is_publicly_listed(
    status: AccountStatus,
    public_profile_enabled: bool,
    opted_in: bool,
) -> bool {
    status == AccountStatus::Active && public_profile_enabled && opted_in
}

#[cfg(test)]
mod leaderboard_listing_tests {
    use super::*;

    #[test]
    fn only_active_public_opted_in_members_are_listed() {
        assert!(is_publicly_listed(AccountStatus::Active, true, true));
        assert!(!is_publicly_listed(AccountStatus::Active, false, true));
        assert!(!is_publicly_listed(AccountStatus::Active, true, false));
        assert!(!is_publicly_listed(AccountStatus::Suspended, true, true));
        assert!(!is_publicly_listed(AccountStatus::Deactivated, true, true));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    const ROLES: [Role; 2] = [Role::User, Role::Admin];
    const STATUSES: [AccountStatus; 3] = [
        AccountStatus::Active,
        AccountStatus::Suspended,
        AccountStatus::Deactivated,
    ];
    const EVENT_STATUSES: [EventStatus; 4] = [
        EventStatus::Draft,
        EventStatus::Published,
        EventStatus::Cancelled,
        EventStatus::Completed,
    ];

    fn actor(id: i64, role: Role, status: AccountStatus) -> Actor {
        Actor {
            id,
            pid: Uuid::nil(),
            role,
            status,
        }
    }

    #[test]
    fn change_status_every_combination() {
        for actor_role in ROLES {
            for target_role in ROLES {
                for same_id in [false, true] {
                    let a = actor(7, actor_role, AccountStatus::Active);
                    let target_id = if same_id { 7 } else { 8 };
                    let expected =
                        actor_role == Role::Admin && !same_id && target_role != Role::Admin;
                    assert_eq!(
                        can_change_user_status(&a, target_id, target_role),
                        expected,
                        "actor {actor_role:?} target {target_role:?} same_id {same_id}"
                    );
                }
            }
        }
    }

    #[test]
    fn change_role_every_combination() {
        for actor_role in ROLES {
            for actor_status in STATUSES {
                for same_id in [false, true] {
                    let a = actor(7, actor_role, actor_status);
                    let target_id = if same_id { 7 } else { 8 };
                    let expected = actor_role == Role::Admin
                        && actor_status == AccountStatus::Active
                        && !same_id;
                    assert_eq!(
                        can_change_user_role(&a, target_id),
                        expected,
                        "actor {actor_role:?} status {actor_status:?} same_id {same_id}"
                    );
                }
            }
        }
    }

    #[test]
    fn demote_active_admin_every_combination() {
        for target_role in ROLES {
            for target_status in STATUSES {
                for new_role in ROLES {
                    for count in 0..=3 {
                        let is_demoting_last_active_admin = target_role == Role::Admin
                            && target_status == AccountStatus::Active
                            && new_role == Role::User
                            && count <= 1;
                        assert_eq!(
                            can_demote_active_admin(target_role, target_status, new_role, count),
                            !is_demoting_last_active_admin,
                            "target_role={target_role:?} status={target_status:?} new_role={new_role:?} count={count}"
                        );
                        for require_mfa in [false, true] {
                            for target_has_mfa in [false, true] {
                                let is_last_mfa_blocked = require_mfa
                                    && target_role == Role::Admin
                                    && target_status == AccountStatus::Active
                                    && target_has_mfa
                                    && new_role == Role::User
                                    && count <= 1;
                                assert_eq!(
                                    can_demote_active_mfa_admin(
                                        require_mfa,
                                        target_role,
                                        target_status,
                                        target_has_mfa,
                                        new_role,
                                        count
                                    ),
                                    !is_last_mfa_blocked
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn manage_events_only_for_active_admin() {
        for role in ROLES {
            for status in STATUSES {
                let expected = role == Role::Admin && status == AccountStatus::Active;
                assert_eq!(can_manage_events(role, status), expected);
            }
        }
    }

    #[test]
    fn view_event_every_combination() {
        for status in EVENT_STATUSES {
            for is_admin in [false, true] {
                let expected = status != EventStatus::Draft || is_admin;
                assert_eq!(
                    can_view_event(status, is_admin),
                    expected,
                    "{status:?} {is_admin}"
                );
            }
        }
    }

    #[test]
    fn view_attendees_only_for_admin() {
        for role in ROLES {
            assert_eq!(can_view_attendees(role), role == Role::Admin);
        }
    }

    #[test]
    fn online_url_every_combination() {
        let combinations: &[Option<(&str, &str)>] = &[
            None,
            Some(("attendee", "waitlisted")),
            Some(("attendee", "pending")),
            Some(("attendee", "registered")),
            Some(("attendee", "rejected")),
            Some(("attendee", "cancelled")),
            Some(("speaker", "pending")),
            Some(("speaker", "approved")),
            Some(("speaker", "rejected")),
            Some(("speaker", "withdrawn")),
        ];
        for is_admin in [false, true] {
            for part in combinations {
                let expected = is_admin
                    || matches!(
                        *part,
                        Some(("attendee", "registered")) | Some(("speaker", "approved"))
                    );
                assert_eq!(
                    can_view_online_url(is_admin, *part),
                    expected,
                    "is_admin={is_admin} part={part:?}"
                );
            }
        }
    }

    #[test]
    fn view_own_participation_truth_table() {
        for role in ROLES {
            for status in STATUSES {
                for own in [false, true] {
                    let a = actor(7, role, status);
                    let owner_id = if own { 7 } else { 8 };
                    assert_eq!(
                        can_view_own_participation(a.id, owner_id),
                        own,
                        "role={role:?} status={status:?} own={own}"
                    );
                }
            }
        }
        // Explicitly assert admin calling on non-owner -> false, owner -> true.
        assert!(!can_view_own_participation(1, 2));
        assert!(can_view_own_participation(1, 1));
    }

    #[test]
    fn cancel_own_participation_only_owner() {
        assert!(can_cancel_own_participation(7, 7));
        assert!(!can_cancel_own_participation(7, 8));
    }

    #[test]
    fn registration_and_speaker_application_active_only() {
        for status in STATUSES {
            let expected = status == AccountStatus::Active;
            assert_eq!(can_register_as_attendee(status), expected);
            assert_eq!(can_apply_as_speaker(status), expected);
        }
    }

    #[test]
    fn review_submissions_only_for_admin() {
        for role in ROLES {
            assert_eq!(can_review_submissions(role), role == Role::Admin);
        }
    }

    #[test]
    fn review_submission_self_review_prevention() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let user = actor(2, Role::User, AccountStatus::Active);

        // Admin reviewing someone else
        assert!(can_review_submission(&admin, 2));
        // Admin reviewing themselves -> FALSE
        assert!(!can_review_submission(&admin, 1));
        // Non-admin reviewing anyone -> FALSE
        assert!(!can_review_submission(&user, 3));
        assert!(!can_review_submission(&user, 2));
    }

    #[test]
    fn review_attendee_applications_truth_table() {
        for role in ROLES {
            assert_eq!(can_review_attendee_applications(role), role == Role::Admin);
        }
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let suspended_admin = actor(4, Role::Admin, AccountStatus::Suspended);
        let user = actor(2, Role::User, AccountStatus::Active);
        assert!(can_review_attendee_application(&admin, 2));
        assert!(!can_review_attendee_application(&admin, 1));
        assert!(!can_review_attendee_application(&suspended_admin, 2));
        assert!(!can_review_attendee_application(&suspended_admin, 4));
        assert!(!can_review_attendee_application(&user, 3));
        assert!(!can_review_attendee_application(&user, 2));
    }

    #[test]
    fn public_program_entry_approved_and_non_draft() {
        for status in EVENT_STATUSES {
            for part_status in ["pending", "approved", "rejected", "withdrawn"] {
                for speaker_status in STATUSES {
                    let expected = status != EventStatus::Draft
                        && part_status == "approved"
                        && speaker_status == AccountStatus::Active;
                    assert_eq!(
                        is_public_program_entry(status, part_status, speaker_status),
                        expected,
                        "{status:?} {part_status} {speaker_status:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn public_speaker_portfolio_and_avatar_truth_tables() {
        for user_status in STATUSES {
            for has_public_talk in [false, true] {
                let expected = user_status == AccountStatus::Active && has_public_talk;
                assert_eq!(
                    can_view_public_speaker_portfolio(user_status, has_public_talk),
                    expected,
                    "portfolio {user_status:?} {has_public_talk}"
                );
            }
            for avatar_status in ["pending", "active", "retired"] {
                for has_non_draft_talk in [false, true] {
                    let expected = user_status == AccountStatus::Active
                        && avatar_status == "active"
                        && has_non_draft_talk;
                    assert_eq!(
                        can_view_public_speaker_avatar(
                            user_status,
                            avatar_status,
                            has_non_draft_talk
                        ),
                        expected,
                        "avatar {user_status:?} {avatar_status} {has_non_draft_talk}"
                    );
                }
            }
        }
    }

    #[test]
    fn public_member_profile_visibility_truth_tables() {
        for user_status in STATUSES {
            for public_profile_enabled in [false, true] {
                for is_owner in [false, true] {
                    let expected_profile = user_status == AccountStatus::Active
                        && (public_profile_enabled || is_owner);
                    assert_eq!(
                        can_view_public_member_profile(
                            user_status,
                            public_profile_enabled,
                            is_owner
                        ),
                        expected_profile,
                        "member profile {user_status:?} enabled={public_profile_enabled} owner={is_owner}"
                    );

                    for avatar_status in ["pending", "active", "retired"] {
                        let expected_avatar = expected_profile && avatar_status == "active";
                        assert_eq!(
                            can_fetch_public_member_avatar(
                                user_status,
                                avatar_status,
                                public_profile_enabled,
                                is_owner
                            ),
                            expected_avatar,
                            "member avatar {user_status:?} {avatar_status} enabled={public_profile_enabled} owner={is_owner}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn manage_own_submission_files_truth_table() {
        let now = chrono::Utc::now();
        let future = now + chrono::Duration::hours(1);
        let past = now - chrono::Duration::seconds(1);

        for role in ROLES {
            for acc_status in STATUSES {
                for own in [false, true] {
                    for part_status in ["pending", "approved", "rejected", "withdrawn"] {
                        for ev_status in EVENT_STATUSES {
                            for before_deadline in [false, true] {
                                let a = actor(7, role, acc_status);
                                let owner_id = if own { 7 } else { 8 };
                                let deadline = if before_deadline { future } else { past };
                                let expected = acc_status == AccountStatus::Active
                                    && own
                                    && matches!(part_status, "pending" | "approved")
                                    && ev_status == EventStatus::Published
                                    && before_deadline;
                                assert_eq!(
                                    can_manage_own_submission_files(
                                        &a,
                                        owner_id,
                                        part_status,
                                        ev_status,
                                        now,
                                        deadline,
                                    ),
                                    expected,
                                    "{role:?} {acc_status:?} own={own} {part_status} {ev_status:?} before={before_deadline}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn download_submission_file_truth_table() {
        for role in ROLES {
            for acc_status in STATUSES {
                for own in [false, true] {
                    for same_sub in [false, true] {
                        for file_status in [
                            "pending",
                            "active",
                            "superseded",
                            "rejected",
                            "expired",
                            "deleted",
                        ] {
                            let a = actor(7, role, acc_status);
                            let owner_id = if own { 7 } else { 8 };
                            let file_sub_id = if same_sub { 10 } else { 11 };
                            let expected = acc_status == AccountStatus::Active
                                && (role == Role::Admin || own)
                                && same_sub
                                && file_status == "active";
                            assert_eq!(
                                can_download_submission_file(
                                    &a,
                                    owner_id,
                                    10,
                                    file_sub_id,
                                    file_status
                                ),
                                expected,
                                "{role:?} {acc_status:?} own={own} same_sub={same_sub} {file_status}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn manage_own_avatar_truth_table() {
        for role in ROLES {
            for acc_status in STATUSES {
                for own in [false, true] {
                    for email_verified in [false, true] {
                        let a = actor(7, role, acc_status);
                        let owner_id = if own { 7 } else { 8 };
                        let expected = acc_status == AccountStatus::Active && own && email_verified;
                        assert_eq!(
                            can_manage_own_avatar(&a, owner_id, email_verified),
                            expected,
                            "role={role:?} status={acc_status:?} own={own} verified={email_verified}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn view_avatar_truth_table() {
        for role in ROLES {
            for acc_status in STATUSES {
                for actor_verified in [false, true] {
                    for own in [false, true] {
                        for same_owner in [false, true] {
                            for avatar_status in ["pending", "active", "retired"] {
                                let a = actor(7, role, acc_status);
                                let owner_id = if own { 7 } else { 8 };
                                let avatar_user_id = if same_owner { owner_id } else { 9 };
                                let expected = acc_status == AccountStatus::Active
                                    && actor_verified
                                    && (role == Role::Admin || own)
                                    && same_owner
                                    && avatar_status == "active";
                                assert_eq!(
                                    can_view_avatar(
                                        &a,
                                        actor_verified,
                                        owner_id,
                                        avatar_user_id,
                                        avatar_status,
                                    ),
                                    expected,
                                    "role={role:?} status={acc_status:?} verified={actor_verified} own={own} same_owner={same_owner} {avatar_status}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn verify_account_truth_table() {
        for role in ROLES {
            for acc_status in STATUSES {
                for same_id in [false, true] {
                    let a = actor(7, role, acc_status);
                    let target_id = if same_id { 7 } else { 8 };
                    let expected =
                        role == Role::Admin && acc_status == AccountStatus::Active && !same_id;
                    assert_eq!(
                        can_verify_account(&a, target_id),
                        expected,
                        "role={role:?} status={acc_status:?} same_id={same_id}"
                    );
                }
            }
        }
    }

    #[test]
    fn manage_email_ownership_policies_truth_table() {
        for role in ROLES {
            for acc_status in STATUSES {
                for verified in [false, true] {
                    let a = actor(7, role, acc_status);
                    let expected =
                        role == Role::Admin && acc_status == AccountStatus::Active && verified;
                    assert_eq!(
                        can_manage_email_ownership_policies(&a, verified),
                        expected,
                        "role={role:?} status={acc_status:?} verified={verified}"
                    );
                }
            }
        }
    }

    #[test]
    fn approve_slide_sharing_truth_table() {
        for role in ROLES {
            for acc_status in STATUSES {
                for same_id in [false, true] {
                    let a = actor(7, role, acc_status);
                    let speaker_id = if same_id { 7 } else { 8 };
                    let expected =
                        role == Role::Admin && acc_status == AccountStatus::Active && !same_id;
                    assert_eq!(
                        can_approve_slide_sharing(&a, speaker_id),
                        expected,
                        "role={role:?} status={acc_status:?} same_id={same_id}"
                    );
                }
            }
        }
    }

    #[test]
    fn download_shared_program_slide_truth_table() {
        let now = chrono::Utc::now();
        let started = now - chrono::Duration::seconds(1);
        let future = now + chrono::Duration::minutes(10);
        let participations: &[Option<(&str, &str)>] = &[
            None,
            Some(("attendee", "pending")),
            Some(("attendee", "waitlisted")),
            Some(("attendee", "registered")),
            Some(("attendee", "rejected")),
            Some(("attendee", "cancelled")),
            Some(("speaker", "pending")),
            Some(("speaker", "approved")),
            Some(("speaker", "rejected")),
            Some(("speaker", "withdrawn")),
        ];

        for role in ROLES {
            for acc_status in STATUSES {
                let a = actor(7, role, acc_status);
                for ev_status in EVENT_STATUSES {
                    for has_started in [false, true] {
                        let starts_at = if has_started { started } else { future };
                        for viewer_part in participations {
                            for sub_status in ["pending", "approved", "rejected", "withdrawn"] {
                                for speaker_opt_in in [false, true] {
                                    for admin_opt_in in [false, true] {
                                        for file_status in [
                                            None,
                                            Some("pending"),
                                            Some("active"),
                                            Some("superseded"),
                                            Some("deleted"),
                                        ] {
                                            let expected = acc_status == AccountStatus::Active
                                                && matches!(
                                                    ev_status,
                                                    EventStatus::Published | EventStatus::Completed
                                                )
                                                && has_started
                                                && sub_status == "approved"
                                                && speaker_opt_in
                                                && admin_opt_in
                                                && file_status == Some("active")
                                                && (role == Role::Admin
                                                    || matches!(
                                                        *viewer_part,
                                                        Some(("attendee", "registered"))
                                                            | Some(("speaker", "approved"))
                                                    ));
                                            assert_eq!(
                                                can_download_shared_program_slide(
                                                    &a,
                                                    ev_status,
                                                    now,
                                                    starts_at,
                                                    *viewer_part,
                                                    sub_status,
                                                    speaker_opt_in,
                                                    admin_opt_in,
                                                    file_status,
                                                ),
                                                expected,
                                                "role={role:?} acc={acc_status:?} ev={ev_status:?} started={has_started} part={viewer_part:?} sub={sub_status} spk={speaker_opt_in} adm={admin_opt_in} file={file_status:?}"
                                            );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn feedback_submission_truth_tables() {
        let ends_at = chrono::Utc::now();
        let closes_at = ends_at + chrono::Duration::days(30);
        let times = [
            (ends_at - chrono::Duration::seconds(1), false), // before ends_at
            (ends_at, true),                                 // exact ends_at
            (ends_at + chrono::Duration::days(5), true),     // inside window
            (closes_at, false),                              // exact close boundary
            (closes_at + chrono::Duration::seconds(1), false), // past close
        ];
        let participations: &[Option<(&str, &str)>] = &[
            None,
            Some(("attendee", "pending")),
            Some(("attendee", "waitlisted")),
            Some(("attendee", "registered")),
            Some(("attendee", "rejected")),
            Some(("attendee", "cancelled")),
            Some(("speaker", "pending")),
            Some(("speaker", "approved")),
            Some(("speaker", "rejected")),
            Some(("speaker", "withdrawn")),
        ];

        for role in ROLES {
            for acc_status in STATUSES {
                let a = actor(7, role, acc_status);
                for ev_status in EVENT_STATUSES {
                    for (now, in_window) in times {
                        for part in participations {
                            let expected_event = acc_status == AccountStatus::Active
                                && matches!(
                                    ev_status,
                                    EventStatus::Published | EventStatus::Completed
                                )
                                && in_window
                                && matches!(*part, Some(("attendee", "registered")));
                            assert_eq!(
                                can_submit_event_feedback(
                                    &a, ev_status, now, ends_at, closes_at, *part
                                ),
                                expected_event,
                                "event feedback: role={role:?} acc={acc_status:?} ev={ev_status:?} in_win={in_window} part={part:?}"
                            );

                            for same_event in [false, true] {
                                let sub_ev = if same_event { 100 } else { 101 };
                                for sub_status in ["pending", "approved", "rejected", "withdrawn"] {
                                    for same_speaker in [false, true] {
                                        let spk_id = if same_speaker { 7 } else { 8 };
                                        let expected_session = expected_event
                                            && same_event
                                            && sub_status == "approved"
                                            && !same_speaker;
                                        assert_eq!(
                                            can_submit_session_feedback(
                                                &a, 100, ev_status, now, ends_at, closes_at, *part,
                                                sub_ev, sub_status, spk_id,
                                            ),
                                            expected_session,
                                            "session feedback: expected={expected_session}"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn curated_capacity_adjustment_policy_truth_table() {
        for role in ROLES {
            for acc_status in STATUSES {
                let a = actor(7, role, acc_status);
                let is_active_admin = role == Role::Admin && acc_status == AccountStatus::Active;
                assert_eq!(can_adjust_event_capacity(&a), is_active_admin);
            }
        }
    }

    #[test]
    fn deactivate_self_truth_table() {
        for role in ROLES {
            for status in STATUSES {
                for count in 0..=3 {
                    let is_last_active_admin =
                        role == Role::Admin && status == AccountStatus::Active && count <= 1;
                    assert_eq!(
                        can_deactivate_self(role, status, count),
                        !is_last_active_admin,
                        "role={role:?} status={status:?} count={count}"
                    );
                }
            }
        }
    }

    #[test]
    fn viewer_announcement_audiences_truth_table() {
        let statuses = [
            ("attendee", "pending"),
            ("attendee", "waitlisted"),
            ("attendee", "registered"),
            ("attendee", "rejected"),
            ("attendee", "cancelled"),
            ("speaker", "pending"),
            ("speaker", "revision_requested"),
            ("speaker", "approved"),
            ("speaker", "rejected"),
            ("speaker", "cancelled"),
            ("speaker", "revoked"),
        ];

        for role in ROLES {
            for account_status in STATUSES {
                let a = actor(7, role, account_status);
                for ev_status in EVENT_STATUSES {
                    for part in [None].into_iter().chain(statuses.iter().copied().map(Some)) {
                        let got = viewer_announcement_audiences(&a, ev_status, part);
                        let expected = if account_status != AccountStatus::Active {
                            None
                        } else if role == Role::Admin {
                            Some(ALL_ANNOUNCEMENT_AUDIENCES)
                        } else if ev_status == EventStatus::Draft {
                            None
                        } else {
                            match part {
                                Some(("attendee", "registered")) => {
                                    Some(ATTENDEE_ANNOUNCEMENT_AUDIENCES)
                                }
                                Some(("speaker", "approved")) => {
                                    Some(SPEAKER_ANNOUNCEMENT_AUDIENCES)
                                }
                                _ => None,
                            }
                        };
                        assert_eq!(
                            got, expected,
                            "role={role:?} account_status={account_status:?} ev_status={ev_status:?} part={part:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn own_notification_access_is_strictly_owner_only() {
        assert!(can_access_own_notification(42, 42));
        assert!(!can_access_own_notification(42, 43));
    }

    #[test]
    fn scoped_event_staff_policies_truth_table() {
        let admin = Actor {
            id: 1,
            pid: Uuid::new_v4(),
            role: Role::Admin,
            status: AccountStatus::Active,
        };
        let suspended_admin = Actor {
            id: 2,
            pid: Uuid::new_v4(),
            role: Role::Admin,
            status: AccountStatus::Suspended,
        };
        let member = Actor {
            id: 10,
            pid: Uuid::new_v4(),
            role: Role::User,
            status: AccountStatus::Active,
        };
        let suspended_member = Actor {
            id: 11,
            pid: Uuid::new_v4(),
            role: Role::User,
            status: AccountStatus::Suspended,
        };

        assert!(can_manage_event_staff(Role::Admin, AccountStatus::Active));
        assert!(!can_manage_event_staff(
            Role::Admin,
            AccountStatus::Suspended
        ));
        assert!(!can_manage_event_staff(Role::User, AccountStatus::Active));

        // Unverified email blocks ALL non-Admin staff privileges, even with an assigned role.
        assert!(!can_access_event_as_staff(
            &member,
            false,
            Some(EventStaffRole::CoOrganizer),
            EventStaffRole::CheckInStaff
        ));
        assert!(can_access_event_as_staff(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            EventStaffRole::CheckInStaff
        ));
        assert!(!can_access_event_as_staff(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff),
            EventStaffRole::CoOrganizer
        ));
        assert!(can_access_event_as_staff(
            &admin,
            false,
            None,
            EventStaffRole::CoOrganizer
        ));
        assert!(!can_access_event_as_staff(
            &suspended_admin,
            true,
            None,
            EventStaffRole::CheckInStaff
        ));
        assert!(!can_access_event_as_staff(
            &suspended_member,
            true,
            Some(EventStaffRole::CoOrganizer),
            EventStaffRole::CheckInStaff
        ));

        // Check-in door privilege: Admin OR verified active staff; never self for non-Admin staff.
        assert!(can_admit_check_in(&admin, true, None, admin.id));
        assert!(!can_admit_check_in(&suspended_admin, true, None, 999));
        assert!(!can_admit_check_in(&member, true, None, 999));
        assert!(!can_admit_check_in(
            &member,
            false,
            Some(EventStaffRole::CheckInStaff),
            999
        ));
        assert!(can_admit_check_in(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff),
            999
        ));
        assert!(can_admit_check_in(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            999
        ));
        assert!(!can_admit_check_in(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff),
            member.id
        ));
        assert!(!can_admit_check_in(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            member.id
        ));

        // Co-organizer moderation privileges: CheckInStaff and unverified email are excluded; self blocked.
        assert!(can_view_event_attendees(&admin, false, None));
        assert!(!can_view_event_attendees(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(can_view_event_attendees(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));

        assert!(can_review_attendee_application_for_event(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            999
        ));
        assert!(!can_review_attendee_application_for_event(
            &member,
            false,
            Some(EventStaffRole::CoOrganizer),
            999
        ));
        assert!(!can_review_attendee_application_for_event(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            member.id
        ));
        assert!(!can_review_attendee_application_for_event(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff),
            999
        ));

        assert!(can_review_submission_for_event(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            999
        ));
        assert!(!can_review_submission_for_event(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            member.id
        ));
        assert!(can_approve_slide_sharing_for_event(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            999
        ));
        assert!(!can_approve_slide_sharing_for_event(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            member.id
        ));
        assert!(!can_approve_slide_sharing_for_event(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff),
            999
        ));

        assert!(can_download_submission_file_for_event(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            999,
            10,
            10,
            "active"
        ));
        assert!(!can_download_submission_file_for_event(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff),
            999,
            10,
            10,
            "active"
        ));
        assert!(!can_download_submission_file_for_event(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer),
            999,
            10,
            10,
            "retired"
        ));
    }

    #[test]
    fn recap_resources_and_certificate_policies_truth_table() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let member = actor(7, Role::User, AccountStatus::Active);
        let suspended = actor(7, Role::User, AccountStatus::Suspended);

        // Recap policy (API-128)
        assert!(can_manage_event_recap(&admin, false, None));
        assert!(can_manage_event_recap(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_recap(
            &member,
            false,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_recap(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_manage_event_recap(&member, true, None));
        assert!(!can_manage_event_recap(
            &suspended,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));

        // Speaker session resources (API-129): BL-06 owner-only, published|completed, unlocked
        for ev_st in [EventStatus::Published, EventStatus::Completed] {
            assert!(can_edit_speaker_session_resources(
                &member, 7, "speaker", "approved", ev_st, false
            ));
            assert!(!can_edit_speaker_session_resources(
                &member, 7, "speaker", "approved", ev_st, true
            ));
        }
        assert!(!can_edit_speaker_session_resources(
            &admin,
            7,
            "speaker",
            "approved",
            EventStatus::Completed,
            false
        ));
        for st in [EventStatus::Draft, EventStatus::Cancelled] {
            assert!(!can_edit_speaker_session_resources(
                &member, 7, "speaker", "approved", st, false
            ));
        }
        for p_st in ["pending", "revision_requested", "rejected", "withdrawn"] {
            assert!(!can_edit_speaker_session_resources(
                &member,
                7,
                "speaker",
                p_st,
                EventStatus::Completed,
                false
            ));
        }

        // Certificates (API-130): completed + BL-06 owner-only + no-show gate for attendees
        assert!(can_issue_certificate(
            &member,
            7,
            "attendee",
            "registered",
            EventStatus::Completed,
            true
        ));
        assert!(!can_issue_certificate(
            &member,
            7,
            "attendee",
            "registered",
            EventStatus::Completed,
            false
        ));
        assert!(!can_issue_certificate(
            &member,
            7,
            "attendee",
            "pending",
            EventStatus::Completed,
            true
        ));
        assert!(can_issue_certificate(
            &member,
            7,
            "speaker",
            "approved",
            EventStatus::Completed,
            false
        ));
        assert!(!can_issue_certificate(
            &admin,
            7,
            "speaker",
            "approved",
            EventStatus::Completed,
            false
        ));
        assert!(!can_issue_certificate(
            &member,
            7,
            "speaker",
            "approved",
            EventStatus::Published,
            true
        ));
    }

    #[test]
    fn intake_questions_view_policy_truth_table() {
        let admin = Actor {
            id: 1,
            pid: Uuid::new_v4(),
            role: Role::Admin,
            status: AccountStatus::Active,
        };
        let staff = Actor {
            id: 2,
            pid: Uuid::new_v4(),
            role: Role::User,
            status: AccountStatus::Active,
        };
        let suspended_staff = Actor {
            status: AccountStatus::Suspended,
            ..staff.clone()
        };
        assert!(can_view_event_intake_questions(&admin, false, None));
        assert!(can_view_event_intake_questions(
            &staff,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_view_event_intake_questions(
            &staff,
            false,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_view_event_intake_questions(
            &staff,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_view_event_intake_questions(&staff, true, None));
        assert!(!can_view_event_intake_questions(
            &suspended_staff,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
    }

    #[test]
    fn lucky_draw_policy_allows_admin_and_verified_co_organizer_only() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let suspended_admin = actor(1, Role::Admin, AccountStatus::Suspended);
        let member = actor(2, Role::User, AccountStatus::Active);
        let suspended_member = actor(2, Role::User, AccountStatus::Suspended);

        assert!(can_manage_lucky_draw(&admin, false, None));
        assert!(!can_manage_lucky_draw(&suspended_admin, true, None));
        assert!(can_manage_lucky_draw(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_lucky_draw(
            &member,
            false,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_lucky_draw(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_manage_lucky_draw(&member, true, None));
        assert!(!can_manage_lucky_draw(
            &suspended_member,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
    }

    #[test]
    fn event_poll_manage_matrix() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let suspended_admin = actor(1, Role::Admin, AccountStatus::Suspended);
        let member = actor(2, Role::User, AccountStatus::Active);
        let suspended_member = actor(2, Role::User, AccountStatus::Suspended);

        assert!(can_manage_event_polls(&admin, false, None));
        assert!(!can_manage_event_polls(&suspended_admin, true, None));
        assert!(can_manage_event_polls(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_polls(
            &member,
            false,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_polls(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_manage_event_polls(&member, true, None));
        assert!(!can_manage_event_polls(
            &suspended_member,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
    }

    #[test]
    fn event_photo_manage_and_view_matrix() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let user = actor(2, Role::User, AccountStatus::Active);
        let suspended = actor(3, Role::User, AccountStatus::Suspended);

        for status in EVENT_STATUSES {
            assert!(can_manage_event_photos(&admin, false, None, status));
            assert!(!can_manage_event_photos(
                &suspended,
                true,
                Some(EventStaffRole::CoOrganizer),
                status
            ));
            assert!(!can_manage_event_photos(
                &user,
                true,
                Some(EventStaffRole::CheckInStaff),
                status
            ));
            assert!(!can_manage_event_photos(
                &user,
                false,
                Some(EventStaffRole::CoOrganizer),
                status
            ));
            assert_eq!(
                can_manage_event_photos(&user, true, Some(EventStaffRole::CoOrganizer), status),
                status != EventStatus::Draft
            );
        }

        for status in EVENT_STATUSES {
            for vis in [
                AlbumVisibility::Hidden,
                AlbumVisibility::ParticipantsOnly,
                AlbumVisibility::Public,
            ] {
                assert!(can_view_event_photo_album(
                    Some(&admin),
                    false,
                    None,
                    status,
                    vis,
                    false
                ));
                let non_draft = status != EventStatus::Draft;
                assert_eq!(
                    can_view_event_photo_album(None, false, None, status, vis, false),
                    non_draft && vis == AlbumVisibility::Public
                );
                assert_eq!(
                    can_view_event_photo_album(Some(&user), true, None, status, vis, false),
                    non_draft && vis == AlbumVisibility::Public
                );
                assert_eq!(
                    can_view_event_photo_album(Some(&user), true, None, status, vis, true),
                    non_draft
                        && matches!(
                            vis,
                            AlbumVisibility::Public | AlbumVisibility::ParticipantsOnly
                        )
                );
                assert_eq!(
                    can_view_event_photo_album(
                        Some(&user),
                        true,
                        Some(EventStaffRole::CheckInStaff),
                        status,
                        vis,
                        false
                    ),
                    non_draft
                        && matches!(
                            vis,
                            AlbumVisibility::Public | AlbumVisibility::ParticipantsOnly
                        )
                );
                assert_eq!(
                    can_view_event_photo_album(
                        Some(&user),
                        true,
                        Some(EventStaffRole::CoOrganizer),
                        status,
                        vis,
                        false
                    ),
                    non_draft
                );
            }
        }
    }

    #[test]
    fn event_photo_takedown_permission_matrix() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let user = actor(2, Role::User, AccountStatus::Active);

        assert!(can_request_photo_takedown(
            &user,
            true,
            None,
            EventStatus::Completed,
            AlbumVisibility::Public,
            PhotoStatus::Active,
            true
        ));
        // Authenticated non-participant cannot request takedown even on a public album.
        assert!(!can_request_photo_takedown(
            &user,
            true,
            None,
            EventStatus::Completed,
            AlbumVisibility::Public,
            PhotoStatus::Active,
            false
        ));
        // Unverified email participant cannot submit takedown.
        assert!(!can_request_photo_takedown(
            &user,
            false,
            None,
            EventStatus::Completed,
            AlbumVisibility::Public,
            PhotoStatus::Active,
            true
        ));
        // Retired photo cannot accept takedown.
        assert!(!can_request_photo_takedown(
            &user,
            true,
            None,
            EventStatus::Completed,
            AlbumVisibility::Public,
            PhotoStatus::Retired,
            true
        ));
        // Hidden album blocks non-organizer participant takedown.
        assert!(!can_request_photo_takedown(
            &user,
            true,
            None,
            EventStatus::Completed,
            AlbumVisibility::Hidden,
            PhotoStatus::Active,
            true
        ));
        // Assigned staff (check_in_staff / co_organizer) and Admin can request on visible active photos.
        assert!(can_request_photo_takedown(
            &user,
            true,
            Some(EventStaffRole::CheckInStaff),
            EventStatus::Completed,
            AlbumVisibility::ParticipantsOnly,
            PhotoStatus::Active,
            false
        ));
        assert!(can_request_photo_takedown(
            &admin,
            false,
            None,
            EventStatus::Completed,
            AlbumVisibility::Hidden,
            PhotoStatus::Active,
            false
        ));
    }

    #[test]
    fn speaker_submission_feedback_allows_primary_and_accepted_co_speaker_only() {
        assert!(can_view_speaker_submission_feedback(10, 10, false));
        assert!(can_view_speaker_submission_feedback(10, 10, true));
        assert!(can_view_speaker_submission_feedback(20, 10, true));
        assert!(!can_view_speaker_submission_feedback(20, 10, false));
    }

    #[test]
    fn directory_access_truth_table() {
        let user = actor(10, Role::User, AccountStatus::Active);
        let suspended = actor(11, Role::User, AccountStatus::Suspended);
        let deactivated = actor(12, Role::User, AccountStatus::Deactivated);
        let admin = actor(1, Role::Admin, AccountStatus::Active);

        for status in [EventStatus::Published, EventStatus::Completed] {
            assert!(can_access_event_directory(
                &user, false, status, true, true, None
            ));
            assert!(!can_access_event_directory(
                &user, true, status, true, false, None
            ));
            assert!(can_access_event_directory(
                &user,
                true,
                status,
                true,
                false,
                Some(EventStaffRole::CheckInStaff)
            ));
            assert!(!can_access_event_directory(
                &user,
                false,
                status,
                true,
                false,
                Some(EventStaffRole::CoOrganizer)
            ));
            assert!(can_access_event_directory(
                &admin, false, status, true, false, None
            ));
            assert!(!can_access_event_directory(
                &user, true, status, false, true, None
            ));
            assert!(!can_access_event_directory(
                &admin, true, status, false, true, None
            ));
        }

        for blocked_status in [EventStatus::Draft, EventStatus::Cancelled] {
            assert!(!can_access_event_directory(
                &user,
                true,
                blocked_status,
                true,
                true,
                None
            ));
            assert!(!can_access_event_directory(
                &admin,
                true,
                blocked_status,
                true,
                true,
                None
            ));
        }

        assert!(!can_access_event_directory(
            &suspended,
            true,
            EventStatus::Published,
            true,
            true,
            None
        ));
        assert!(!can_access_event_directory(
            &deactivated,
            true,
            EventStatus::Published,
            true,
            true,
            None
        ));
        assert!(can_participate_in_event_directory(&user, true));
        assert!(!can_participate_in_event_directory(&user, false));
        assert!(!can_participate_in_event_directory(&suspended, true));
    }

    #[test]
    fn event_prep_checklist_policies_isolate_admin_and_co_organizer() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let co_org = actor(2, Role::User, AccountStatus::Active);
        let checkin = actor(3, Role::User, AccountStatus::Active);
        let suspended_admin = actor(4, Role::Admin, AccountStatus::Suspended);

        assert!(can_manage_prep_templates(&admin));
        assert!(!can_manage_prep_templates(&co_org));
        assert!(!can_manage_prep_templates(&suspended_admin));

        assert!(can_view_prep_templates(&admin, false, false));
        assert!(can_view_prep_templates(&co_org, true, true));
        assert!(!can_view_prep_templates(&co_org, false, true));
        assert!(!can_view_prep_templates(&checkin, true, false));
        assert!(!can_view_prep_templates(&suspended_admin, true, true));

        assert!(can_manage_event_prep_tasks(&admin, false, None));
        assert!(can_manage_event_prep_tasks(
            &co_org,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_prep_tasks(
            &co_org,
            false,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_prep_tasks(
            &checkin,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_manage_event_prep_tasks(&checkin, true, None));
        assert!(!can_manage_event_prep_tasks(
            &suspended_admin,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
    }

    #[test]
    fn sponsor_catalog_and_event_sponsor_policies() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let susp_admin = actor(2, Role::Admin, AccountStatus::Suspended);
        let member = actor(3, Role::User, AccountStatus::Active);

        assert!(can_manage_sponsor_catalog(&admin));
        assert!(!can_manage_sponsor_catalog(&susp_admin));
        assert!(!can_manage_sponsor_catalog(&member));

        assert!(can_read_sponsor_catalog(&admin, false, false));
        assert!(can_read_sponsor_catalog(&member, true, true));
        assert!(!can_read_sponsor_catalog(&member, false, true));
        assert!(!can_read_sponsor_catalog(&member, true, false));

        assert!(can_manage_event_sponsors(&admin, false, None));
        assert!(can_manage_event_sponsors(
            &member,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_sponsors(
            &member,
            false,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_sponsors(
            &member,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_manage_event_sponsors(&member, true, None));
    }

    #[test]
    fn kiosk_and_badge_policies_enforce_roles_and_lock_state() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let staff_user = actor(2, Role::User, AccountStatus::Active);
        let suspended = actor(3, Role::User, AccountStatus::Suspended);

        assert!(can_configure_kiosk(&admin, false, None));
        assert!(can_configure_kiosk(
            &staff_user,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_configure_kiosk(
            &staff_user,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_configure_kiosk(
            &staff_user,
            false,
            Some(EventStaffRole::CoOrganizer)
        ));

        assert!(can_use_kiosk(
            &staff_user,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_use_kiosk(&staff_user, true, None));
        assert!(!can_use_kiosk(
            &suspended,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));

        // Unlocked batch export requires CoOrganizer or Admin; single badge works for CheckInStaff+.
        assert!(can_export_badges(&admin, false, None, false, false, false));
        assert!(can_export_badges(
            &staff_user,
            true,
            Some(EventStaffRole::CoOrganizer),
            false,
            false,
            false
        ));
        assert!(!can_export_badges(
            &staff_user,
            true,
            Some(EventStaffRole::CheckInStaff),
            false,
            false,
            false
        ));
        assert!(can_export_badges(
            &staff_user,
            true,
            Some(EventStaffRole::CheckInStaff),
            false,
            false,
            true
        ));

        // Kiosk-locked blocks ALL batch exports (even for Admin) and respects allow_badge_print for single badges.
        assert!(!can_export_badges(&admin, false, None, true, true, false));
        assert!(!can_export_badges(&admin, false, None, true, false, true));
        assert!(can_export_badges(&admin, false, None, true, true, true));
        assert!(can_export_badges(
            &staff_user,
            true,
            Some(EventStaffRole::CheckInStaff),
            true,
            true,
            true
        ));
    }

    #[test]
    fn volunteer_policies_isolate_co_organizers_and_forbid_self_review() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let co_org = actor(2, Role::User, AccountStatus::Active);
        let checkin = actor(3, Role::User, AccountStatus::Active);
        let member = actor(4, Role::User, AccountStatus::Active);
        let suspended = actor(5, Role::Admin, AccountStatus::Suspended);

        assert!(can_apply_as_volunteer(&member, true));
        assert!(!can_apply_as_volunteer(&member, false));
        assert!(!can_apply_as_volunteer(&suspended, true));

        assert!(can_manage_event_volunteers(&admin, false, None));
        assert!(can_manage_event_volunteers(
            &co_org,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_volunteers(
            &co_org,
            false,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_event_volunteers(
            &checkin,
            true,
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_manage_event_volunteers(&member, true, None));
        assert!(!can_manage_event_volunteers(
            &suspended,
            true,
            Some(EventStaffRole::CoOrganizer)
        ));

        // Self-review blocked even for active Admin or CoOrganizer.
        assert!(!can_review_volunteer_application(
            &admin, true, None, admin.id
        ));
        assert!(can_review_volunteer_application(
            &admin, true, None, member.id
        ));
        assert!(!can_review_volunteer_application(
            &co_org,
            true,
            Some(EventStaffRole::CoOrganizer),
            co_org.id
        ));
        assert!(can_review_volunteer_application(
            &co_org,
            true,
            Some(EventStaffRole::CoOrganizer),
            member.id
        ));
    }

    #[test]
    fn public_library_slide_gate_checks_all_16_flag_combinations_and_event_status() {
        let all_statuses = [
            EventStatus::Draft,
            EventStatus::Published,
            EventStatus::Completed,
            EventStatus::Cancelled,
        ];
        for event_status in all_statuses {
            for mask in 0_u8..16 {
                let speaker_share = (mask & 1) != 0;
                let admin_share = (mask & 2) != 0;
                let speaker_public = (mask & 4) != 0;
                let admin_public = (mask & 8) != 0;
                let expected = event_status == EventStatus::Completed && mask == 15;
                assert_eq!(
                    can_download_public_library_slide(
                        event_status,
                        "approved",
                        speaker_share,
                        admin_share,
                        speaker_public,
                        admin_public,
                        Some("active"),
                    ),
                    expected,
                    "status={event_status:?}, mask={mask:04b}"
                );
            }
        }

        // Reject non-approved submissions or non-active files even with all 4 flags enabled.
        assert!(!can_download_public_library_slide(
            EventStatus::Completed,
            "revoked",
            true,
            true,
            true,
            true,
            Some("active"),
        ));
        assert!(!can_download_public_library_slide(
            EventStatus::Completed,
            "approved",
            true,
            true,
            true,
            true,
            Some("deleted"),
        ));
        assert!(!can_download_public_library_slide(
            EventStatus::Completed,
            "approved",
            true,
            true,
            true,
            true,
            None,
        ));
    }

    #[test]
    fn manage_community_resource_scopes_co_organizers_and_blocks_inactive_users() {
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let co_org = actor(2, Role::User, AccountStatus::Active);
        let suspended_admin = actor(3, Role::Admin, AccountStatus::Suspended);

        assert!(can_manage_community_resource(&admin, None, None));
        assert!(can_manage_community_resource(&admin, Some(42), None));

        // CoOrganizer requires a concrete assigned event_id (`Some(...)` + CoOrganizer role).
        assert!(!can_manage_community_resource(
            &co_org,
            None,
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(can_manage_community_resource(
            &co_org,
            Some(42),
            Some(EventStaffRole::CoOrganizer)
        ));
        assert!(!can_manage_community_resource(
            &co_org,
            Some(42),
            Some(EventStaffRole::CheckInStaff)
        ));
        assert!(!can_manage_community_resource(&co_org, Some(42), None));

        assert!(!can_manage_community_resource(&suspended_admin, None, None));
    }
}
