//! Append-only security log of account operations (`account_session_audit_logs`),
//! ADR-multi-account 3.3 and 3.11.
//!
//! Rows hold ids, pids, a fixed event type and outcome, a short reason code, a blinded IP hash
//! and sanitized device and request labels. Never a token, password, code or email.
//! `deploy/postgres/harden.sql` revokes UPDATE from the runtime role; DELETE stays for the
//! retention purge.

use chrono::Utc;
use sea_orm::{entity::prelude::*, ActiveValue::Set, DbBackend, Statement};

pub use super::_entities::account_session_audit_logs::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub type AccountSessionAuditLogs = Entity;

const DEVICE_LABEL_MAX_CHARS: usize = 160;
const REQUEST_ID_MAX_CHARS: usize = 64;
const REASON_MAX_CHARS: usize = 48;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

/// `event_type` values allowed by `ck_account_session_audit_logs_event_type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountAuditEvent {
    Login,
    AccountAdded,
    AccountReauthenticated,
    AccountAddDenied,
    AccountSwitched,
    AccountSwitchDenied,
    AccountRemoved,
    AccountRemoveDenied,
    LogoutCurrent,
    LogoutAllAccounts,
    LogoutAllDevices,
    GroupDissolved,
}

impl AccountAuditEvent {
    pub const ALL: [Self; 12] = [
        Self::Login,
        Self::AccountAdded,
        Self::AccountReauthenticated,
        Self::AccountAddDenied,
        Self::AccountSwitched,
        Self::AccountSwitchDenied,
        Self::AccountRemoved,
        Self::AccountRemoveDenied,
        Self::LogoutCurrent,
        Self::LogoutAllAccounts,
        Self::LogoutAllDevices,
        Self::GroupDissolved,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::AccountAdded => "account_added",
            Self::AccountReauthenticated => "account_reauthenticated",
            Self::AccountAddDenied => "account_add_denied",
            Self::AccountSwitched => "account_switched",
            Self::AccountSwitchDenied => "account_switch_denied",
            Self::AccountRemoved => "account_removed",
            Self::AccountRemoveDenied => "account_remove_denied",
            Self::LogoutCurrent => "logout_current",
            Self::LogoutAllAccounts => "logout_all_accounts",
            Self::LogoutAllDevices => "logout_all_devices",
            Self::GroupDissolved => "group_dissolved",
        }
    }
}

/// `outcome` values allowed by `ck_account_session_audit_logs_outcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountAuditOutcome {
    Success,
    Denied,
}

impl AccountAuditOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Denied => "denied",
        }
    }
}

/// `auth_method` values allowed by `ck_account_session_audit_logs_auth_method` (the same
/// values as `user_sessions.auth_method`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountAuthMethod {
    Password,
    PasswordMfa,
    Passkey,
    GoogleOauth,
    GoogleOauthMfa,
}

impl AccountAuthMethod {
    pub const ALL: [Self; 5] = [
        Self::Password,
        Self::PasswordMfa,
        Self::Passkey,
        Self::GoogleOauth,
        Self::GoogleOauthMfa,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::PasswordMfa => "password_mfa",
            Self::Passkey => "passkey",
            Self::GoogleOauth => "google_oauth",
            Self::GoogleOauthMfa => "google_oauth_mfa",
        }
    }
}

/// One audit row to insert. Optional columns default to `NULL` through [`NewAccountAudit::new`].
#[derive(Debug, Clone)]
pub struct NewAccountAudit {
    pub event_type: AccountAuditEvent,
    pub outcome: AccountAuditOutcome,
    /// Short code matching `^[a-z_]{1,48}$`; anything else is rejected before the insert.
    pub reason: Option<String>,
    pub auth_method: Option<AccountAuthMethod>,
    pub actor_user_id: Option<i64>,
    pub target_user_id: Option<i64>,
    pub group_pid: Option<Uuid>,
    pub actor_session_pid: Option<Uuid>,
    pub target_session_pid: Option<Uuid>,
    pub affected_count: Option<i16>,
    /// `http_rate_limit::blind_ip_for_audit` output (32 lowercase hex characters).
    pub ip_hash: Option<String>,
    pub device_label: Option<String>,
    pub request_id: Option<String>,
}

impl NewAccountAudit {
    #[must_use]
    pub const fn new(event_type: AccountAuditEvent, outcome: AccountAuditOutcome) -> Self {
        Self {
            event_type,
            outcome,
            reason: None,
            auth_method: None,
            actor_user_id: None,
            target_user_id: None,
            group_pid: None,
            actor_session_pid: None,
            target_session_pid: None,
            affected_count: None,
            ip_hash: None,
            device_label: None,
            request_id: None,
        }
    }
}

/// Whether `reason` matches `^[a-z_]{1,48}$` (the table CHECK).
#[must_use]
pub fn is_valid_reason(reason: &str) -> bool {
    !reason.is_empty()
        && reason.len() <= REASON_MAX_CHARS
        && reason.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Drop control characters, trim, keep at most `max` characters; empty becomes `None`.
fn sanitize_label(raw: Option<String>, max: usize) -> Option<String> {
    let cleaned: String = raw?
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(max)
        .collect();
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Insert one audit row on `conn` (the operation's transaction for success rows).
///
/// # Errors
/// `AppError::Internal` for a reason outside `^[a-z_]{1,48}$`, or database errors.
pub async fn record_in_tx<C: ConnectionTrait>(
    conn: &C,
    audit: NewAccountAudit,
) -> Result<Model, AppError> {
    if let Some(reason) = audit.reason.as_deref() {
        if !is_valid_reason(reason) {
            return Err(AppError::Internal(
                "account audit reason must match ^[a-z_]{1,48}$".to_string(),
            ));
        }
    }
    Ok(ActiveModel {
        event_type: Set(audit.event_type.as_str().to_string()),
        outcome: Set(audit.outcome.as_str().to_string()),
        reason: Set(audit.reason),
        auth_method: Set(audit.auth_method.map(|m| m.as_str().to_string())),
        actor_user_id: Set(audit.actor_user_id),
        target_user_id: Set(audit.target_user_id),
        group_pid: Set(audit.group_pid),
        actor_session_pid: Set(audit.actor_session_pid),
        target_session_pid: Set(audit.target_session_pid),
        affected_count: Set(audit.affected_count),
        ip_hash: Set(audit.ip_hash),
        device_label: Set(sanitize_label(audit.device_label, DEVICE_LABEL_MAX_CHARS)),
        request_id: Set(sanitize_label(audit.request_id, REQUEST_ID_MAX_CHARS)),
        created_at: Set(Utc::now().fixed_offset()),
        ..Default::default()
    }
    .insert(conn)
    .await?)
}

/// Batch-delete rows older than `retention_days` (`auth_session.account_audit_retention_days`).
///
/// # Errors
/// Database errors.
pub async fn purge_older_than_batches<C: ConnectionTrait>(
    db: &C,
    retention_days: i64,
    batch_size: i64,
) -> Result<u64, DbErr> {
    let days = i32::try_from(retention_days)
        .map_err(|_| DbErr::Custom("account_audit_retention_days out of range".to_string()))?;
    let mut total = 0;
    loop {
        let deleted = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "DELETE FROM account_session_audit_logs \
                 WHERE id IN ( \
                   SELECT id FROM account_session_audit_logs \
                   WHERE created_at < now() - make_interval(days => $1::integer) \
                   ORDER BY id LIMIT $2::bigint FOR UPDATE SKIP LOCKED \
                 )",
                [days.into(), batch_size.into()],
            ))
            .await?
            .rows_affected();
        total += deleted;
        if deleted == 0 || i64::try_from(deleted).unwrap_or(i64::MAX) < batch_size {
            return Ok(total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reason_validation_matches_the_table_check() {
        assert!(is_valid_reason("invalid_credentials"));
        assert!(is_valid_reason("a"));
        assert!(is_valid_reason(&"x".repeat(48)));
        assert!(!is_valid_reason(""));
        assert!(!is_valid_reason(&"x".repeat(49)));
        assert!(!is_valid_reason("Invalid"));
        assert!(!is_valid_reason("reason-1"));
        assert!(!is_valid_reason("two words"));
        assert!(!is_valid_reason("caf\u{e9}"));
    }

    #[test]
    fn labels_are_sanitized_and_truncated() {
        assert_eq!(sanitize_label(None, 160), None);
        assert_eq!(sanitize_label(Some("  \u{7}  ".to_string()), 160), None);
        assert_eq!(
            sanitize_label(Some(" Chrome\non\tWindows ".to_string()), 160).as_deref(),
            Some("ChromeonWindows")
        );
        let long = "\u{e9}".repeat(200);
        assert_eq!(
            sanitize_label(Some(long), DEVICE_LABEL_MAX_CHARS)
                .unwrap()
                .chars()
                .count(),
            160
        );
        assert_eq!(
            sanitize_label(Some("r".repeat(100)), REQUEST_ID_MAX_CHARS)
                .unwrap()
                .len(),
            64
        );
    }

    #[test]
    fn enum_values_match_the_table_checks() {
        let events: Vec<_> = AccountAuditEvent::ALL.iter().map(|e| e.as_str()).collect();
        assert_eq!(
            events,
            [
                "login",
                "account_added",
                "account_reauthenticated",
                "account_add_denied",
                "account_switched",
                "account_switch_denied",
                "account_removed",
                "account_remove_denied",
                "logout_current",
                "logout_all_accounts",
                "logout_all_devices",
                "group_dissolved",
            ]
        );
        let methods: Vec<_> = AccountAuthMethod::ALL.iter().map(|m| m.as_str()).collect();
        assert_eq!(
            methods,
            [
                "password",
                "password_mfa",
                "passkey",
                "google_oauth",
                "google_oauth_mfa"
            ]
        );
        assert_eq!(AccountAuditOutcome::Success.as_str(), "success");
        assert_eq!(AccountAuditOutcome::Denied.as_str(), "denied");
        for event in AccountAuditEvent::ALL {
            assert!(is_valid_reason(event.as_str()));
        }
    }
}
