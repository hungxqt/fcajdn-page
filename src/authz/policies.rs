//! Authorization policies: pure functions over values the caller read on the locked row
//! (design 7.10). Services call these themselves even when the controller already used
//! `RequireAdmin` / `CurrentUser`.

use super::{Actor, Role};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authz::AccountStatus;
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
}
