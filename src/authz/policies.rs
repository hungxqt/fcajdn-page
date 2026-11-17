//! Authorization policies: pure functions over values the caller read on the locked row
//! (design 7.10). Services call these themselves even when the controller already used
//! `RequireAdmin` / `CurrentUser`.

use super::{AccountStatus, Actor, Role};
use crate::models::events::EventStatus;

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
        Some(("attendee", "registered")) | Some(("speaker", "approved"))
    )
}

/// Own participation (`/me/registrations/*`, `/me/speaker-submissions/*`): strictly owner-only.
/// Global role never bypasses ownership on `/me/*` endpoints (design 7.10, BL-06 / V43).
#[must_use]
pub const fn can_view_own_participation(actor_id: i64, owner_id: i64) -> bool {
    actor_id == owner_id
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

/// Joining the waiting list directly (API-65) is allowed for active users (design 7.10, v1.7).
#[must_use]
pub fn can_join_waitlist(actor_status: AccountStatus) -> bool {
    actor_status == AccountStatus::Active
}

/// Listing and managing the waiting list (API-66..69, promote-next): active Admin only (v1.7).
#[must_use]
pub fn can_manage_waitlist(role: Role, status: AccountStatus) -> bool {
    role == Role::Admin && status == AccountStatus::Active
}

/// Promoting a waitlisted entry to `pending`: active Admin only, never their own entry (v1.7).
#[must_use]
pub fn can_promote_waitlist_entry(admin: &Actor, applicant_id: i64) -> bool {
    can_manage_waitlist(admin.role, admin.status) && admin.id != applicant_id
}

/// Rejecting a waitlisted entry: active Admin only, never their own entry (v1.7).
#[must_use]
pub fn can_reject_waitlist_entry(admin: &Actor, applicant_id: i64) -> bool {
    can_manage_waitlist(admin.role, admin.status) && admin.id != applicant_id
}

/// Public program entries: non-draft event and approved speaker participation.
#[must_use]
pub fn is_public_program_entry(event_status: EventStatus, participation_status: &str) -> bool {
    event_status != EventStatus::Draft && participation_status == "approved"
}

/// Managing presentation files (init, complete, delete): active owner while submission is
/// `pending` or `approved`, event is `published`, and `now < materials_deadline` (design 11.18.2).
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
        && matches!(participation_status, "pending" | "approved")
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

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    const ROLES: [Role; 2] = [Role::User, Role::Admin];
    const STATUSES: [AccountStatus; 2] = [AccountStatus::Active, AccountStatus::Suspended];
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
    fn waitlist_policies_truth_table() {
        for status in STATUSES {
            assert_eq!(can_join_waitlist(status), status == AccountStatus::Active);
            for role in ROLES {
                assert_eq!(
                    can_manage_waitlist(role, status),
                    role == Role::Admin && status == AccountStatus::Active
                );
            }
        }
        let admin = actor(1, Role::Admin, AccountStatus::Active);
        let suspended_admin = actor(4, Role::Admin, AccountStatus::Suspended);
        let user = actor(2, Role::User, AccountStatus::Active);
        assert!(can_promote_waitlist_entry(&admin, 2));
        assert!(!can_promote_waitlist_entry(&admin, 1));
        assert!(!can_promote_waitlist_entry(&suspended_admin, 2));
        assert!(!can_promote_waitlist_entry(&user, 3));
        assert!(can_reject_waitlist_entry(&admin, 2));
        assert!(!can_reject_waitlist_entry(&admin, 1));
        assert!(!can_reject_waitlist_entry(&suspended_admin, 2));
        assert!(!can_reject_waitlist_entry(&user, 3));
    }

    #[test]
    fn public_program_entry_approved_and_non_draft() {
        for status in EVENT_STATUSES {
            for part_status in ["pending", "approved", "rejected", "withdrawn"] {
                let expected = status != EventStatus::Draft && part_status == "approved";
                assert_eq!(
                    is_public_program_entry(status, part_status),
                    expected,
                    "{status:?} {part_status}"
                );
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
}
