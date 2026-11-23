//! Roles, account status and the authenticated actor. Pure types: no DB, no services (design 5.3).

pub mod policies;

use std::str::FromStr;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::errors::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EventStaffRole {
    CheckInStaff,
    CoOrganizer,
}

impl EventStaffRole {
    pub const ALL: [&'static str; 2] = ["check_in_staff", "co_organizer"];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CheckInStaff => "check_in_staff",
            Self::CoOrganizer => "co_organizer",
        }
    }

    /// Parse a client-supplied `staff_role` string, returning `400 validation_failed` on field
    /// `"staff_role"` with code `"invalid_staff_role"` for unrecognized inputs.
    pub fn parse_input(raw: &str) -> Result<Self, AppError> {
        match raw.trim() {
            "check_in_staff" => Ok(Self::CheckInStaff),
            "co_organizer" => Ok(Self::CoOrganizer),
            _ => Err(AppError::validation(
                "staff_role",
                "invalid_staff_role",
                "Vai trò nhân sự sự kiện phải là 'check_in_staff' hoặc 'co_organizer'.",
            )),
        }
    }
}

impl FromStr for EventStaffRole {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "check_in_staff" => Ok(Self::CheckInStaff),
            "co_organizer" => Ok(Self::CoOrganizer),
            other => Err(AppError::Internal(format!(
                "unknown event staff role in database: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Admin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Active,
    Suspended,
    Deactivated,
}

impl Role {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Admin => "admin",
        }
    }
}

impl AccountStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Deactivated => "deactivated",
        }
    }
}

impl FromStr for Role {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "user" => Ok(Self::User),
            "admin" => Ok(Self::Admin),
            other => Err(AppError::Internal(format!(
                "unknown role in database: {other}"
            ))),
        }
    }
}

impl FromStr for AccountStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "active" => Ok(Self::Active),
            "suspended" => Ok(Self::Suspended),
            "deactivated" => Ok(Self::Deactivated),
            other => Err(AppError::Internal(format!(
                "unknown account status in database: {other}"
            ))),
        }
    }
}

/// The authenticated caller, built by the `CurrentUser` extractor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub id: i64,
    pub pid: Uuid,
    pub role: Role,
    pub status: AccountStatus,
}

impl Actor {
    #[must_use]
    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_round_trips_through_strings() {
        for role in [Role::User, Role::Admin] {
            assert_eq!(role.as_str().parse::<Role>().unwrap(), role);
        }
        assert!(matches!("root".parse::<Role>(), Err(AppError::Internal(_))));
        assert!(matches!(
            "speaker".parse::<Role>(),
            Err(AppError::Internal(_))
        ));
    }

    #[test]
    fn status_round_trips_through_strings() {
        for status in [
            AccountStatus::Active,
            AccountStatus::Suspended,
            AccountStatus::Deactivated,
        ] {
            assert_eq!(status.as_str().parse::<AccountStatus>().unwrap(), status);
        }
        assert!(matches!(
            "gone".parse::<AccountStatus>(),
            Err(AppError::Internal(_))
        ));
    }

    #[test]
    fn serde_uses_snake_case() {
        assert_eq!(serde_json::to_string(&Role::Admin).unwrap(), "\"admin\"");
        assert_eq!(
            serde_json::to_string(&AccountStatus::Suspended).unwrap(),
            "\"suspended\""
        );
        assert_eq!(
            serde_json::to_string(&AccountStatus::Deactivated).unwrap(),
            "\"deactivated\""
        );
    }

    #[test]
    fn only_admin_is_admin() {
        let mut actor = Actor {
            id: 1,
            pid: Uuid::nil(),
            role: Role::User,
            status: AccountStatus::Active,
        };
        assert!(!actor.is_admin());
        actor.role = Role::Admin;
        assert!(actor.is_admin());
    }

    #[test]
    fn event_staff_role_round_trips_and_orders() {
        for role in [EventStaffRole::CheckInStaff, EventStaffRole::CoOrganizer] {
            assert_eq!(role.as_str().parse::<EventStaffRole>().unwrap(), role);
            assert_eq!(
                EventStaffRole::parse_input(role.as_str()).unwrap(),
                role
            );
        }
        assert!(EventStaffRole::CoOrganizer >= EventStaffRole::CheckInStaff);
        assert!(EventStaffRole::CheckInStaff < EventStaffRole::CoOrganizer);
        assert_eq!(
            serde_json::to_string(&EventStaffRole::CheckInStaff).unwrap(),
            "\"check_in_staff\""
        );
        assert_eq!(
            serde_json::to_string(&EventStaffRole::CoOrganizer).unwrap(),
            "\"co_organizer\""
        );
        assert!(matches!(
            "organizer".parse::<EventStaffRole>(),
            Err(AppError::Internal(_))
        ));
        assert!(matches!(
            EventStaffRole::parse_input("organizer"),
            Err(AppError::ValidationFailed { .. })
        ));
    }
}
