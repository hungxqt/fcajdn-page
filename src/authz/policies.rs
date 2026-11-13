//! Authorization policies: pure functions over values the caller read on the locked row
//! (design 7.10). Services call these themselves even when the controller already used
//! `RequireAdmin` / `CurrentUser`.

use super::{AccountStatus, Actor, Role};
use crate::models::events::EventStatus;

/// Only a plain `user` can apply to become a speaker.
#[must_use]
pub fn can_apply_speaker(role: Role) -> bool {
    role == Role::User
}

/// Approving/rejecting applications and revoking speakers is admin-only.
#[must_use]
pub fn can_review_application(actor: &Actor) -> bool {
    actor.role == Role::Admin
}

/// Only a current speaker can edit a speaker profile.
#[must_use]
pub fn can_edit_own_speaker_profile(role: Role) -> bool {
    role == Role::Speaker
}

/// Suspend/reactivate: an admin acting on someone else, never on an admin or on themselves.
#[must_use]
pub fn can_change_user_status(actor: &Actor, target_id: i64, target_role: Role) -> bool {
    actor.role == Role::Admin && target_id != actor.id && target_role != Role::Admin
}

/// Creating an event: an active speaker or admin (design 7.10).
#[must_use]
pub fn can_create_event(role: Role, status: AccountStatus) -> bool {
    status == AccountStatus::Active && matches!(role, Role::Speaker | Role::Admin)
}

/// Managing an event: an active admin, or the active speaker the event is assigned to
/// (`created_by` is audit only).
#[must_use]
pub fn can_manage_event(
    actor_id: i64,
    actor_role: Role,
    actor_status: AccountStatus,
    event_speaker_id: Option<i64>,
) -> bool {
    actor_status == AccountStatus::Active
        && (actor_role == Role::Admin
            || (actor_role == Role::Speaker && event_speaker_id == Some(actor_id)))
}

/// Everyone sees a non-draft event; a draft is visible to whoever manages it.
#[must_use]
pub fn can_view_event(event_status: EventStatus, can_manage: bool) -> bool {
    event_status != EventStatus::Draft || can_manage
}

/// The online URL is shown to whoever manages the event and to a viewer whose registration for
/// it is `registered` (design 7.10).
#[must_use]
pub const fn can_view_online_url(can_manage: bool, has_registered_registration: bool) -> bool {
    can_manage || has_registered_registration
}

/// A registration is visible to its owner and to an admin.
#[must_use]
pub fn can_view_registration(actor_id: i64, actor_role: Role, reg_user_id: i64) -> bool {
    actor_role == Role::Admin || actor_id == reg_user_id
}

/// The attendee list is visible to whoever manages the event.
#[must_use]
pub const fn can_view_attendees(can_manage: bool) -> bool {
    can_manage
}

/// Attendee emails are visible to an admin only (an owner speaker sees `email: null`).
#[must_use]
pub fn can_view_attendee_email(role: Role) -> bool {
    role == Role::Admin
}

/// Only an admin picks the speaker of an event.
#[must_use]
pub fn can_assign_speaker(role: Role) -> bool {
    role == Role::Admin
}

/// Who may be an event's speaker: a currently active speaker.
#[must_use]
pub fn is_eligible_speaker(role: Role, status: AccountStatus) -> bool {
    role == Role::Speaker && status == AccountStatus::Active
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    const ROLES: [Role; 3] = [Role::User, Role::Speaker, Role::Admin];

    fn actor(id: i64, role: Role) -> Actor {
        Actor {
            id,
            pid: Uuid::nil(),
            role,
            status: AccountStatus::Active,
        }
    }

    #[test]
    fn apply_speaker_only_for_user() {
        assert!(can_apply_speaker(Role::User));
        assert!(!can_apply_speaker(Role::Speaker));
        assert!(!can_apply_speaker(Role::Admin));
    }

    #[test]
    fn review_only_for_admin() {
        for role in ROLES {
            assert_eq!(can_review_application(&actor(1, role)), role == Role::Admin);
        }
    }

    #[test]
    fn edit_profile_only_for_speaker() {
        for role in ROLES {
            assert_eq!(can_edit_own_speaker_profile(role), role == Role::Speaker);
        }
    }

    #[test]
    fn change_status_every_combination() {
        for actor_role in ROLES {
            for target_role in ROLES {
                for same_id in [false, true] {
                    let a = actor(7, actor_role);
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

    const STATUSES: [AccountStatus; 2] = [AccountStatus::Active, AccountStatus::Suspended];
    const EVENT_STATUSES: [EventStatus; 4] = [
        EventStatus::Draft,
        EventStatus::Published,
        EventStatus::Cancelled,
        EventStatus::Completed,
    ];

    #[test]
    fn create_event_every_combination() {
        for role in ROLES {
            for status in STATUSES {
                let expected = status == AccountStatus::Active && role != Role::User;
                assert_eq!(
                    can_create_event(role, status),
                    expected,
                    "{role:?} {status:?}"
                );
            }
        }
    }

    #[test]
    fn manage_event_every_combination() {
        // speaker ids: the event's speaker is the actor, somebody else, or nobody.
        for role in ROLES {
            for status in STATUSES {
                for speaker in [Some(7), Some(8), None] {
                    let expected = status == AccountStatus::Active
                        && (role == Role::Admin || (role == Role::Speaker && speaker == Some(7)));
                    assert_eq!(
                        can_manage_event(7, role, status, speaker),
                        expected,
                        "{role:?} {status:?} {speaker:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn view_event_every_combination() {
        for status in EVENT_STATUSES {
            for manage in [false, true] {
                let expected = status != EventStatus::Draft || manage;
                assert_eq!(
                    can_view_event(status, manage),
                    expected,
                    "{status:?} {manage}"
                );
            }
        }
    }

    #[test]
    fn online_url_every_combination() {
        for manage in [false, true] {
            for registered in [false, true] {
                assert_eq!(
                    can_view_online_url(manage, registered),
                    manage || registered,
                    "{manage} {registered}"
                );
            }
        }
    }

    #[test]
    fn view_registration_every_combination() {
        for role in ROLES {
            for own in [false, true] {
                let reg_user = if own { 7 } else { 8 };
                assert_eq!(
                    can_view_registration(7, role, reg_user),
                    own || role == Role::Admin,
                    "{role:?} own {own}"
                );
            }
        }
    }

    #[test]
    fn attendees_follow_manage() {
        assert!(can_view_attendees(true));
        assert!(!can_view_attendees(false));
    }

    #[test]
    fn attendee_email_only_for_admin() {
        for role in ROLES {
            assert_eq!(can_view_attendee_email(role), role == Role::Admin);
        }
    }

    #[test]
    fn assign_speaker_only_for_admin() {
        for role in ROLES {
            assert_eq!(can_assign_speaker(role), role == Role::Admin);
        }
    }

    #[test]
    fn eligible_speaker_every_combination() {
        for role in ROLES {
            for status in STATUSES {
                let expected = role == Role::Speaker && status == AccountStatus::Active;
                assert_eq!(
                    is_eligible_speaker(role, status),
                    expected,
                    "{role:?} {status:?}"
                );
            }
        }
    }
}
