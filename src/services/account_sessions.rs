//! Browser account groups for Multi-account Switch level B (ADR-multi-account 3.5, 3.8, 3.11).
//!
//! Every transaction and lock helper of the feature lives here; controllers parse, call one
//! function and render. Global lock order (ADR 3.8): `users` rows, the `multi_account_enabled`
//! flag row, the group row, its member rows (ascending id), then `user_sessions` rows. Every
//! update of a member's session uses the validity predicate (`revoked_at IS NULL AND
//! expires_at > now()`, INV-13).
//!
//! Audit (ADR 3.11): success rows are written inside the operation's transaction, so a failed
//! insert fails the operation. Denial rows are written afterwards in their own short
//! transaction, only when the request has a valid context (a valid session or group status
//! `valid`); benign races, missing context and rate limits are counted in metrics only. With the
//! flag off, denial rows are written only for Add Account, Switch and Remove (A8).

use axum::{
    http::{header, HeaderMap},
    response::Response,
};
use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::{app::AppContext, controller::middleware::remote_ip::RemoteIP};
use sea_orm::{
    sea_query::LockType, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Statement,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    models::{
        _entities::{
            system_feature_flags as flag_entity, user_sessions as session_entity,
            users as user_entity,
        },
        account_session_audit_logs::{
            self as audit_logs, AccountAuditEvent, AccountAuditOutcome, AccountAuthMethod,
            NewAccountAudit,
        },
        account_session_group_members::{self as members, MAX_ACCOUNTS_PER_GROUP},
        account_session_groups::{self as groups, DeletedGroup, GroupToken},
        admin_audit_logs::{AuditPayload, Model as AdminAuditLog, MULTI_ACCOUNT_POLICY_TARGET_PID},
        event_staff_assignments, system_feature_flags as flags, user_avatars, user_sessions,
        users::Model as User,
    },
    services::{
        auth_metrics::{self, AccountOpMetric, AccountOpOutcomeMetric, AccountOpReasonMetric},
        begin_locking_tx,
        cookies::{self, PresentedGroupCookie},
        csrf,
        http_rate_limit::{self, RateLimitScope},
        identity::{self, LoginResult},
        realtime::{self, ControlSignal, EventAudience, RealtimeModule},
        step_up::{self, StepUpAction},
        tokens::{self, RawToken},
        webauthn,
    },
    settings::{AppSettings, AuthSessionSettings},
    views::accounts::MultiAccountBootstrapView,
};

type Session = session_entity::Model;

const FLAG_KEY: &str = flags::MULTI_ACCOUNT_FLAG_KEY;
const FLAG_DESCRIPTION: &str =
    "Allow up to 5 signed-in accounts per browser with instant switching (Multi-account Switch).";
const REASON_READOPTED: &str = "readopted";
const REASON_ACTIVE_REMOVED: &str = "active_removed";
const REASON_GROUP_UNVERIFIED: &str = "group_unverified";
const REASON_REGROUP: &str = "regroup";

// ---------------------------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------------------------

/// Group status of a request (ADR 3.1).
#[derive(Clone)]
pub enum GroupStatus {
    /// The presented group token matches a live group.
    Valid(groups::Model),
    /// The token is missing, unknown, expired or duplicate, and the request's valid session is a
    /// member of a live group.
    Stale {
        group: groups::Model,
        member: members::Model,
    },
    /// Neither.
    None,
}

impl GroupStatus {
    /// The group of status `valid`.
    #[must_use]
    pub fn valid_group(&self) -> Option<&groups::Model> {
        match self {
            Self::Valid(group) => Some(group),
            Self::Stale { .. } | Self::None => None,
        }
    }
}

/// `intent` of a sign-in request (ADR 3.5.1). Not a security boundary: placement only uses the
/// request's own cookies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthIntent {
    Login,
    AddAccount,
}

impl AuthIntent {
    /// `None` or `login` is a plain sign-in; `add_account` adds an account to this browser.
    ///
    /// # Errors
    /// `400 validation_failed` with field code `invalid_auth_intent` on `intent` (A14).
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw {
            None | Some("login") => Ok(Self::Login),
            Some("add_account") => Ok(Self::AddAccount),
            Some(_) => Err(AppError::validation(
                "intent",
                "invalid_auth_intent",
                "The sign-in intent must be login or add_account.",
            )),
        }
    }
}

/// Strength of the authentication that created a session (A4, D3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthStrength {
    Password,
    PasswordMfa,
    GoogleMfa,
    PasskeyUv,
    PasskeyNoUv,
    GoogleFresh,
    GoogleLogin,
}

impl AuthStrength {
    /// Whether the method may re-enter an existing privileged member: everything except a passkey
    /// assertion without user verification and a Google sign-in without a fresh `auth_time`.
    #[must_use]
    pub const fn is_step_up_strength(self) -> bool {
        !matches!(self, Self::PasskeyNoUv | Self::GoogleLogin)
    }
}

/// Request-derived audit fields (ADR 3.11): blinded IP, sanitized device label, request id.
#[derive(Debug, Clone, Default)]
pub struct AuditContext {
    pub ip_hash: Option<String>,
    pub device_label: Option<String>,
    pub request_id: Option<String>,
}

impl AuditContext {
    #[must_use]
    pub fn from_request(
        settings: &AppSettings,
        headers: &HeaderMap,
        ip: RemoteIP,
        request_id: Option<String>,
    ) -> Self {
        Self {
            ip_hash: http_rate_limit::blind_ip_for_audit(settings, ip),
            device_label: identity::parse_device_label(
                headers
                    .get(header::USER_AGENT)
                    .and_then(|v| v.to_str().ok()),
            ),
            request_id,
        }
    }

    fn row(&self, event: AccountAuditEvent, outcome: AccountAuditOutcome) -> NewAccountAudit {
        let mut row = NewAccountAudit::new(event, outcome);
        row.ip_hash.clone_from(&self.ip_hash);
        row.device_label.clone_from(&self.device_label);
        row.request_id.clone_from(&self.request_id);
        row
    }
}

/// The request's valid session as seen before credentials were checked.
#[derive(Debug, Clone, Copy)]
pub struct PresentedSession {
    pub id: i64,
    pub pid: Uuid,
    pub user_id: i64,
}

impl PresentedSession {
    fn of(session: &Session) -> Self {
        Self {
            id: session.id,
            pid: session.pid,
            user_id: session.user_id,
        }
    }
}

/// The member named by `reauth_account_id`, resolved inside the presented group (INV-7).
#[derive(Debug, Clone, Copy)]
pub struct ReauthTarget {
    pub member_id: i64,
    pub member_pid: Uuid,
    pub user_id: i64,
}

/// Snapshot taken by [`resolve_placement`] before credentials are checked (cheap pre-checks).
/// [`place_new_session_in_tx`] re-verifies everything it relies on under the ADR 3.8 locks.
#[derive(Clone)]
pub struct SessionPlacement {
    intent: AuthIntent,
    reauth_requested: bool,
    /// SHA-256 of the presented session cookie, valid or not (today's `login_replaced`).
    replaced_hash: Option<String>,
    session: Option<PresentedSession>,
    group_hash: Option<String>,
    group: GroupStatus,
    /// `None` when the flag was not read (plain sign-in without a group cookie, legacy callers).
    flag: Option<bool>,
    reauth: Option<ReauthTarget>,
    audit: AuditContext,
}

impl SessionPlacement {
    /// Today's behavior without a group and without reading the flag: the presented session is
    /// revoked as `login_replaced` (PLAN D5).
    #[must_use]
    pub fn legacy(replaced_session_hash: Option<&str>) -> Self {
        Self {
            intent: AuthIntent::Login,
            reauth_requested: false,
            replaced_hash: replaced_session_hash.map(ToString::to_string),
            session: None,
            group_hash: None,
            group: GroupStatus::None,
            flag: None,
            reauth: None,
            audit: AuditContext::default(),
        }
    }

    #[must_use]
    pub const fn intent(&self) -> AuthIntent {
        self.intent
    }

    #[must_use]
    pub const fn reauth_target(&self) -> Option<ReauthTarget> {
        self.reauth
    }

    /// A valid session or group status `valid`: denial rows may be written (ADR 3.11).
    fn has_valid_context(&self) -> bool {
        self.session.is_some() || matches!(self.group, GroupStatus::Valid(_))
    }

    fn valid_group_pid(&self) -> Option<Uuid> {
        self.group.valid_group().map(|g| g.pid)
    }

    const fn op(&self) -> AccountOpMetric {
        match self.intent {
            AuthIntent::Login => AccountOpMetric::Login,
            AuthIntent::AddAccount if self.reauth_requested => AccountOpMetric::Reauth,
            AuthIntent::AddAccount => AccountOpMetric::Add,
        }
    }
}

/// Group cookie change a response must apply (PLAN D1). Clearing needs the [`DeletedGroup`] of a
/// verified deletion (INV-12).
#[derive(Debug, Default)]
pub enum GroupCookieChange {
    #[default]
    None,
    Set(GroupToken),
    Clear(DeletedGroup),
}

/// A rate-limited request answers with the limiter's response.
pub enum Gate<T> {
    Done(T),
    Limited(Response),
}

/// Member state (ADR 3.5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberState {
    Active,
    Ready,
    ReauthRequired,
    Unavailable,
}

impl MemberState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Ready => "ready",
            Self::ReauthRequired => "reauth_required",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Fresh facts about one member, read on every list and every switch.
#[derive(Debug, Clone, Copy)]
pub struct MemberFacts {
    /// The member's session is the request's session.
    pub is_request_session: bool,
    pub account_status: AccountStatus,
    /// Session present, not revoked, `expires_at > now()` and `max_expires_at > now()`.
    pub session_valid: bool,
    /// `users.locked_until > now()`.
    pub locked: bool,
    /// ADR 5.1 predicate.
    pub privileged: bool,
}

/// State and reason of a member; the first matching row of the ADR 3.5.4 table wins.
#[must_use]
pub const fn member_state(facts: &MemberFacts) -> (MemberState, Option<&'static str>) {
    if facts.is_request_session {
        return (MemberState::Active, None);
    }
    match facts.account_status {
        AccountStatus::Suspended => return (MemberState::Unavailable, Some("suspended")),
        AccountStatus::Deactivated => return (MemberState::Unavailable, Some("deactivated")),
        AccountStatus::Active => {}
    }
    if !facts.session_valid {
        return (MemberState::ReauthRequired, Some("session_ended"));
    }
    if facts.locked {
        return (MemberState::ReauthRequired, Some("locked"));
    }
    if facts.privileged {
        return (MemberState::ReauthRequired, Some("privileged"));
    }
    (MemberState::Ready, None)
}

/// One row of the account list (ADR 3.5.4). Never carries session ids, tokens, IPs or devices.
#[derive(Debug, Clone)]
pub struct AccountEntry {
    /// `None` for an active session that is not a member (`"id": null`).
    pub member_pid: Option<Uuid>,
    pub user: User,
    pub active: bool,
    pub state: MemberState,
    pub reason: Option<&'static str>,
    pub privileged: bool,
    pub added_at: Option<DateTime<FixedOffset>>,
    pub last_active_at: Option<DateTime<FixedOffset>>,
}

// ---------------------------------------------------------------------------------------------
// Resolution
// ---------------------------------------------------------------------------------------------

fn now() -> DateTime<FixedOffset> {
    Utc::now().fixed_offset()
}

fn session_fully_valid(session: &Session, at: DateTime<FixedOffset>) -> bool {
    session.revoked_at.is_none() && session.expires_at > at && session.max_expires_at > at
}

fn remaining_seconds(expires_at: DateTime<FixedOffset>, at: DateTime<FixedOffset>) -> u64 {
    u64::try_from((expires_at - at).num_seconds().max(1)).unwrap_or(1)
}

fn presented_hash(presented: &PresentedGroupCookie) -> Option<&str> {
    match presented {
        PresentedGroupCookie::Token { token_hash } => Some(token_hash.as_str()),
        PresentedGroupCookie::Absent | PresentedGroupCookie::Invalid => None,
    }
}

fn denied(op: AccountOpMetric, reason: &str) {
    auth_metrics::record_account_op(
        op,
        AccountOpOutcomeMetric::Denied,
        AccountOpReasonMetric::from_label(reason),
    );
}

fn succeeded(op: AccountOpMetric) {
    auth_metrics::record_account_op(
        op,
        AccountOpOutcomeMetric::Success,
        AccountOpReasonMetric::None,
    );
}

/// The request's valid session cookie (not revoked, not expired) with its user.
///
/// # Errors
/// Settings or database errors.
pub async fn find_valid_request_session(
    ctx: &AppContext,
    headers: &HeaderMap,
) -> Result<Option<(Session, User)>, AppError> {
    let settings = AppSettings::get(ctx)?;
    match cookies::read_cookie(headers, &settings.auth_session.cookie_name) {
        Ok(Some(raw)) if !raw.is_empty() => {
            user_sessions::find_active_with_user_by_token_hash(&ctx.db, &tokens::hash(&raw)).await
        }
        Ok(_) | Err(_) => Ok(None),
    }
}

async fn resolve_presented_group<C: ConnectionTrait>(
    db: &C,
    presented: &PresentedGroupCookie,
    valid_session_id: Option<i64>,
) -> Result<GroupStatus, AppError> {
    if let Some(hash) = presented_hash(presented) {
        if let Some(group) = groups::find_live_by_token_hash(db, hash).await? {
            return Ok(GroupStatus::Valid(group));
        }
    }
    if let Some(session_id) = valid_session_id {
        if let Some((member, group)) =
            members::find_live_membership_of_session(db, session_id).await?
        {
            return Ok(GroupStatus::Stale { group, member });
        }
    }
    Ok(GroupStatus::None)
}

/// Group status of a request (ADR 3.5.1): the hashed group cookie names a live group (`valid`);
/// otherwise, when a valid session is presented, its live membership makes the status `stale`.
/// A duplicate or unknown token is invalid; nothing here touches cookies.
///
/// # Errors
/// Database errors.
pub async fn resolve_group<C: ConnectionTrait>(
    db: &C,
    settings: &AuthSessionSettings,
    headers: &HeaderMap,
    valid_request_session: Option<&Session>,
) -> Result<GroupStatus, AppError> {
    let presented = cookies::read_group_cookie(headers, settings);
    resolve_presented_group(db, &presented, valid_request_session.map(|s| s.id)).await
}

/// Privileged account (ADR 5.1): global `admin`, or at least one active staff assignment.
/// Evaluated fresh at every switch and join, never cached.
///
/// # Errors
/// Database errors or an unknown stored role.
pub async fn is_privileged<C: ConnectionTrait>(db: &C, user: &User) -> Result<bool, AppError> {
    if user.role()? == Role::Admin {
        return Ok(true);
    }
    event_staff_assignments::Model::has_any_active_assignment(db, user.id).await
}

// ---------------------------------------------------------------------------------------------
// Lock helpers
// ---------------------------------------------------------------------------------------------

/// Lock `FOR KEY SHARE`, ascending id, the `users` rows that rows this transaction inserts will
/// reference: audit actor and target, member user. Their foreign key checks would otherwise take
/// these locks last, after the group lock, and deadlock with a self-rotating flow or Logout All
/// Devices of the same user, which holds its row `FOR UPDATE` and then waits for the group. ADR
/// 3.8 puts `users` rows first.
///
/// # Errors
/// Database errors.
pub async fn lock_referenced_users_in_tx(
    tx: &DatabaseTransaction,
    user_ids: &[i64],
) -> Result<(), AppError> {
    let mut ids = user_ids.to_vec();
    ids.sort_unstable();
    ids.dedup();
    if ids.is_empty() {
        return Ok(());
    }
    user_entity::Entity::find()
        .filter(user_entity::Column::Id.is_in(ids))
        .order_by_asc(user_entity::Column::Id)
        .lock(LockType::KeyShare)
        .all(tx)
        .await?;
    Ok(())
}

/// Lock a group `FOR UPDATE` and return it only while it is live and the presented token still
/// matches (INV-6 re-check).
async fn lock_verified_group(
    tx: &DatabaseTransaction,
    group_id: i64,
    presented_hash: Option<&str>,
) -> Result<Option<groups::Model>, AppError> {
    let Some(hash) = presented_hash else {
        return Ok(None);
    };
    Ok(groups::find_by_id_for_update_in_tx(tx, group_id)
        .await?
        .filter(|g| g.expires_at > now() && g.token_matches(hash)))
}

/// A session's membership locked in ADR 3.8 order.
pub struct LockedMembership {
    pub group: groups::Model,
    pub member: members::Model,
    /// Every member row of the group (ascending id) when the presented token verified;
    /// otherwise only `member`.
    pub members: Vec<members::Model>,
    pub token_verified: bool,
}

/// Lock the group `FOR UPDATE`, then the member row of `session_id` `FOR UPDATE`. When
/// `lock_all_with_token` verifies for that live group (flag off, Logout Current) every member
/// row is locked in ascending id instead. `None` when the session is not a member.
///
/// # Errors
/// Database errors.
pub async fn lock_membership_of_session_in_tx(
    tx: &DatabaseTransaction,
    session_id: i64,
    lock_all_with_token: Option<&str>,
) -> Result<Option<LockedMembership>, AppError> {
    let Some(found) = members::Entity::find()
        .filter(members::Column::SessionId.eq(session_id))
        .one(tx)
        .await?
    else {
        return Ok(None);
    };
    let Some(group) = groups::find_by_id_for_update_in_tx(tx, found.group_id).await? else {
        return Ok(None);
    };
    let token_verified =
        lock_all_with_token.is_some_and(|h| group.expires_at > now() && group.token_matches(h));
    if token_verified {
        let all = members::list_for_group_for_update_in_tx(tx, group.id).await?;
        let Some(member) = all
            .iter()
            .find(|m| m.session_id == Some(session_id))
            .cloned()
        else {
            return Ok(None);
        };
        return Ok(Some(LockedMembership {
            group,
            member,
            members: all,
            token_verified,
        }));
    }
    let Some(member) = members::Entity::find_by_id(found.id)
        .lock_exclusive()
        .one(tx)
        .await?
        .filter(|m| m.session_id == Some(session_id) && m.group_id == group.id)
    else {
        return Ok(None);
    };
    Ok(Some(LockedMembership {
        group,
        members: vec![member.clone()],
        member,
        token_verified,
    }))
}

/// The calling session of a self-rotating flow or Logout All Devices, locked (INV-14).
pub struct LockedCallingSession {
    pub session: Session,
    /// The session's group and member row, both locked `FOR UPDATE`.
    pub membership: Option<(groups::Model, members::Model)>,
}

/// Lock the calling session's membership (group, then member row, re-checking that the row
/// still points at the session), then the session `FOR UPDATE`; `401` when the session is no
/// longer valid (INV-14). When no membership existed before the session lock, it is read again
/// after the lock: an addition that adopted the session in between answers `503` with
/// `Retry-After` (A2).
///
/// # Errors
/// `Unauthorized`, `ServiceUnavailable`, or database errors.
pub async fn lock_calling_session_in_tx(
    tx: &DatabaseTransaction,
    session_id: i64,
) -> Result<LockedCallingSession, AppError> {
    let found = members::Entity::find()
        .filter(members::Column::SessionId.eq(session_id))
        .one(tx)
        .await?;
    let mut membership = None;
    if let Some(found) = found {
        if let Some(group) = groups::find_by_id_for_update_in_tx(tx, found.group_id).await? {
            membership = members::Entity::find_by_id(found.id)
                .lock_exclusive()
                .one(tx)
                .await?
                .filter(|m| m.session_id == Some(session_id) && m.group_id == group.id)
                .map(|m| (group, m));
        }
    }
    let at = now();
    let session = user_sessions::find_by_id_for_update_in_tx(tx, session_id)
        .await?
        .filter(|s| s.revoked_at.is_none() && s.expires_at > at)
        .ok_or(AppError::Unauthorized)?;
    if membership.is_none()
        && members::Entity::find()
            .filter(members::Column::SessionId.eq(session_id))
            .one(tx)
            .await?
            .is_some()
    {
        return Err(AppError::ServiceUnavailable(
            "account group membership changed during the request".to_string(),
        ));
    }
    Ok(LockedCallingSession {
        session,
        membership,
    })
}

/// Point the locked member row at the replacement session (same slot).
///
/// # Errors
/// Database errors.
pub async fn repoint_member_in_tx(
    tx: &DatabaseTransaction,
    locked: &LockedCallingSession,
    new_session_id: i64,
) -> Result<(), AppError> {
    if let Some((_, member)) = &locked.membership {
        member
            .clone()
            .repoint_session_in_tx(tx, new_session_id)
            .await?;
    }
    Ok(())
}

/// Delete a member row (the caller holds the group lock) and the group when it is now empty.
/// The deletion is verified (clears the cookie) only when `presented_hash` matches the live group.
async fn delete_member_and_empty_group(
    tx: &DatabaseTransaction,
    group: groups::Model,
    member: members::Model,
    presented_hash: Option<&str>,
) -> Result<Option<DeletedGroup>, AppError> {
    member.delete_in_tx(tx).await?;
    let left = members::Entity::find()
        .filter(members::Column::GroupId.eq(group.id))
        .count(tx)
        .await?;
    if left > 0 {
        return Ok(None);
    }
    if presented_hash.is_some_and(|h| group.expires_at > now() && group.token_matches(h)) {
        return Ok(Some(group.delete_verified_in_tx(tx).await?));
    }
    group.delete_unverified_in_tx(tx).await?;
    Ok(None)
}

/// Delete the locked member row of the calling session (Logout All Devices), and its group when
/// that was the last member. A [`DeletedGroup`] is returned only when `presented_hash` verified.
///
/// # Errors
/// Database errors.
pub async fn delete_locked_member_in_tx(
    tx: &DatabaseTransaction,
    locked: &LockedCallingSession,
    presented_hash: Option<&str>,
) -> Result<Option<DeletedGroup>, AppError> {
    let Some((group, member)) = &locked.membership else {
        return Ok(None);
    };
    delete_member_and_empty_group(tx, group.clone(), member.clone(), presented_hash).await
}

/// Lock a session to keep (rows 7, 9, 11 and switch adoption) `FOR SHARE`: it must still be
/// valid, and a kiosk-locked session is never grouped (INV-8).
async fn lock_kept_session(tx: &DatabaseTransaction, session_id: i64) -> Result<Session, AppError> {
    let at = now();
    let session = user_sessions::find_by_id_for_share_in_tx(tx, session_id)
        .await?
        .filter(|s| s.revoked_at.is_none() && s.expires_at > at)
        .ok_or(AppError::AccountGroupChanged)?;
    if session.kiosk_locked_event_id.is_some() {
        return Err(AppError::KioskSessionLocked);
    }
    Ok(session)
}

/// Before adopting `session_id` (into `group_id` when the group already exists): a membership in
/// a live group answers `409`; a member row in an expired group is deleted under that group's
/// lock, so `uq_account_session_group_members_session` never blocks the adoption.
async fn clear_stale_membership_for_adoption(
    tx: &DatabaseTransaction,
    session_id: i64,
    group_id: Option<i64>,
) -> Result<(), AppError> {
    let Some(found) = members::Entity::find()
        .filter(members::Column::SessionId.eq(session_id))
        .one(tx)
        .await?
    else {
        return Ok(());
    };
    if Some(found.group_id) == group_id {
        return Err(AppError::AccountGroupChanged);
    }
    let Some(other) = groups::find_by_id_for_update_in_tx(tx, found.group_id).await? else {
        return Ok(());
    };
    if other.expires_at > now() {
        return Err(AppError::AccountGroupChanged);
    }
    if let Some(member) = members::Entity::find_by_id(found.id)
        .lock_exclusive()
        .one(tx)
        .await?
    {
        member.delete_in_tx(tx).await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Audit and invalidation
// ---------------------------------------------------------------------------------------------

async fn audit_in_tx(tx: &DatabaseTransaction, row: NewAccountAudit) -> Result<(), AppError> {
    audit_logs::record_in_tx(tx, row).await?;
    Ok(())
}

/// Write a denial row in its own short transaction; a failure is logged and never changes the
/// response.
pub async fn record_denial(ctx: &AppContext, row: NewAccountAudit) {
    let event_type = row.event_type.as_str();
    if let Err(err) = audit_logs::record_in_tx(&ctx.db, row).await {
        tracing::warn!(event_type, error = %err, "failed to record account audit denial");
    }
}

/// Close the realtime streams of sessions revoked by a committed operation.
pub fn publish_invalidations(ctx: &AppContext, session_ids: &[i64]) {
    for id in session_ids {
        realtime::publish_control(ctx, ControlSignal::InvalidateSession(*id));
    }
}

fn affected(count: usize) -> i16 {
    i16::try_from(count).unwrap_or(i16::MAX)
}

fn auth_method_label(method: &str) -> Option<AccountAuthMethod> {
    match method {
        user_sessions::AUTH_METHOD_PASSWORD => Some(AccountAuthMethod::Password),
        user_sessions::AUTH_METHOD_PASSWORD_MFA => Some(AccountAuthMethod::PasswordMfa),
        user_sessions::AUTH_METHOD_PASSKEY => Some(AccountAuthMethod::Passkey),
        user_sessions::AUTH_METHOD_GOOGLE_OAUTH => Some(AccountAuthMethod::GoogleOauth),
        user_sessions::AUTH_METHOD_GOOGLE_OAUTH_MFA => Some(AccountAuthMethod::GoogleOauthMfa),
        _ => None,
    }
}

/// Denial row of a group operation (switch, remove), written only with a valid context.
#[allow(clippy::too_many_arguments)]
async fn deny_group_op(
    ctx: &AppContext,
    op: AccountOpMetric,
    event: AccountAuditEvent,
    reason: &str,
    valid_context: bool,
    audit: &AuditContext,
    departing: Option<&Session>,
    group_pid: Option<Uuid>,
    target_user_id: Option<i64>,
) {
    denied(op, reason);
    tracing::info!(
        event_type = event.as_str(),
        reason,
        "account operation denied"
    );
    if !valid_context {
        return;
    }
    let mut row = audit.row(event, AccountAuditOutcome::Denied);
    row.reason = Some(reason.to_string());
    row.actor_user_id = departing.map(|s| s.user_id);
    row.actor_session_pid = departing.map(|s| s.pid);
    row.target_user_id = target_user_id;
    row.group_pid = group_pid;
    record_denial(ctx, row).await;
}

// ---------------------------------------------------------------------------------------------
// Placement (ADR 3.5.1)
// ---------------------------------------------------------------------------------------------

/// Pre-checks of a sign-in, before credentials are checked. The flag is read only for
/// `add_account` or when a group cookie is present; a plain sign-in without a group cookie runs
/// today's code. Rows 1 (`403`), 4 and 13 (`409`) answer here; a re-auth target must be a member
/// of the valid group (`404`); `add_account` without `reauth_account_id` checks free slots (A11).
///
/// # Errors
/// `validation_failed`, `MultiAccountDisabled`, `AccountGroupChanged`, `AccountNotFound`,
/// `AccountLimitReached`, or settings and database errors.
pub async fn resolve_placement(
    ctx: &AppContext,
    headers: &HeaderMap,
    audit: AuditContext,
    intent: AuthIntent,
    reauth_account_id: Option<Uuid>,
) -> Result<SessionPlacement, AppError> {
    resolve_placement_by(
        ctx,
        headers,
        audit,
        intent,
        reauth_account_id.map(ReauthKey::MemberPid),
    )
    .await
}

/// [`resolve_placement`] at a Google callback: the expected account of a re-authentication is
/// the transaction's `target_user_id`, which must still be a member of the browser's valid group.
///
/// # Errors
/// As [`resolve_placement`].
pub async fn resolve_placement_for_target_user(
    ctx: &AppContext,
    headers: &HeaderMap,
    audit: AuditContext,
    intent: AuthIntent,
    target_user_id: Option<i64>,
) -> Result<SessionPlacement, AppError> {
    resolve_placement_by(
        ctx,
        headers,
        audit,
        intent,
        target_user_id.map(ReauthKey::UserId),
    )
    .await
}

/// How a re-authentication names its member.
#[derive(Debug, Clone, Copy)]
enum ReauthKey {
    /// `reauth_account_id` of a request (the member pid).
    MemberPid(Uuid),
    /// `target_user_id` of a Google `add_account` transaction.
    UserId(i64),
}

impl ReauthKey {
    fn matches(self, member: &members::Model) -> bool {
        match self {
            Self::MemberPid(pid) => member.pid == pid,
            Self::UserId(user_id) => member.user_id == user_id,
        }
    }
}

async fn resolve_placement_by(
    ctx: &AppContext,
    headers: &HeaderMap,
    audit: AuditContext,
    intent: AuthIntent,
    reauth_account_id: Option<ReauthKey>,
) -> Result<SessionPlacement, AppError> {
    if reauth_account_id.is_some() && intent != AuthIntent::AddAccount {
        return Err(AppError::validation(
            "reauth_account_id",
            "invalid_auth_intent",
            "reauth_account_id requires the add_account intent.",
        ));
    }
    let settings = AppSettings::get(ctx)?;
    let replaced_hash = cookies::read_cookie(headers, &settings.auth_session.cookie_name)
        .ok()
        .flatten()
        .filter(|v| !v.is_empty())
        .map(|raw| tokens::hash(&raw));
    let session = match replaced_hash.as_deref() {
        Some(hash) => user_sessions::find_active_with_user_by_token_hash(&ctx.db, hash)
            .await?
            .map(|(s, _)| PresentedSession::of(&s)),
        None => None,
    };
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    let mut placement = SessionPlacement {
        intent,
        reauth_requested: reauth_account_id.is_some(),
        replaced_hash,
        session,
        group_hash: presented_hash(&presented).map(ToString::to_string),
        group: GroupStatus::None,
        flag: None,
        reauth: None,
        audit,
    };
    if intent == AuthIntent::Login && presented == PresentedGroupCookie::Absent {
        return Ok(placement);
    }

    let enabled = flags::is_enabled(&ctx.db, FLAG_KEY).await?;
    placement.flag = Some(enabled);
    placement.group =
        resolve_presented_group(&ctx.db, &presented, placement.session.map(|s| s.id)).await?;
    if !enabled {
        if intent == AuthIntent::AddAccount {
            deny_placement(ctx, &placement, "multi_account_disabled", None).await;
            return Err(AppError::MultiAccountDisabled);
        }
        return Ok(placement);
    }
    let group = match &placement.group {
        GroupStatus::Stale { .. } => {
            denied(placement.op(), "account_group_changed");
            tracing::debug!("sign-in with a stale account group token");
            return Err(AppError::AccountGroupChanged);
        }
        GroupStatus::None => {
            if reauth_account_id.is_some() {
                deny_placement(ctx, &placement, "account_not_found", None).await;
                return Err(AppError::AccountNotFound);
            }
            return Ok(placement);
        }
        GroupStatus::Valid(group) => group.clone(),
    };
    let group_members = members::Entity::find()
        .filter(members::Column::GroupId.eq(group.id))
        .all(&ctx.db)
        .await?;
    if let Some(s) = placement.session {
        if !group_members.iter().any(|m| m.session_id == Some(s.id)) {
            if let Some((_, other)) =
                members::find_live_membership_of_session(&ctx.db, s.id).await?
            {
                if other.id != group.id {
                    denied(placement.op(), "account_group_changed");
                    tracing::debug!("sign-in from a session of another account group");
                    return Err(AppError::AccountGroupChanged);
                }
            }
        }
    }
    if let Some(key) = reauth_account_id {
        let Some(member) = group_members.iter().find(|m| key.matches(m)) else {
            deny_placement(ctx, &placement, "account_not_found", None).await;
            return Err(AppError::AccountNotFound);
        };
        placement.reauth = Some(ReauthTarget {
            member_id: member.id,
            member_pid: member.pid,
            user_id: member.user_id,
        });
    } else if intent == AuthIntent::AddAccount {
        let adopts = placement.session.is_some_and(|s| {
            !group_members
                .iter()
                .any(|m| m.session_id == Some(s.id) || m.user_id == s.user_id)
        });
        let needed = 1 + usize::from(adopts);
        let limit = usize::try_from(MAX_ACCOUNTS_PER_GROUP).unwrap_or(5);
        if group_members.len() + needed > limit {
            deny_placement(ctx, &placement, "account_limit_reached", None).await;
            return Err(AppError::AccountLimitReached);
        }
    }
    Ok(placement)
}

/// Count a refused sign-in; in add mode with a valid context also write `account_add_denied`
/// (ADR 3.11). The password path calls this after the real or dummy Argon2 verification.
pub async fn deny_placement(
    ctx: &AppContext,
    placement: &SessionPlacement,
    reason: &str,
    target_user_id: Option<i64>,
) {
    denied(placement.op(), reason);
    if placement.intent != AuthIntent::AddAccount {
        return;
    }
    tracing::info!(
        event_type = AccountAuditEvent::AccountAddDenied.as_str(),
        reason,
        "account add denied"
    );
    if !placement.has_valid_context() {
        return;
    }
    let mut row = placement.audit.row(
        AccountAuditEvent::AccountAddDenied,
        AccountAuditOutcome::Denied,
    );
    row.reason = Some(reason.to_string());
    row.actor_user_id = placement.session.map(|s| s.user_id);
    row.actor_session_pid = placement.session.map(|s| s.pid);
    row.target_user_id = target_user_id;
    row.group_pid = placement.valid_group_pid();
    record_denial(ctx, row).await;
}

/// Record a placement that failed inside the login transaction (after its rollback).
/// `user_id` is the authenticated user.
pub async fn record_placement_failure(
    ctx: &AppContext,
    placement: &SessionPlacement,
    err: &AppError,
    user_id: i64,
) {
    let (reason, target) = match err {
        AppError::AccountLimitReached => ("account_limit_reached", None),
        AppError::ReauthAccountMismatch => (
            "reauth_account_mismatch",
            placement.reauth.map(|t| t.user_id),
        ),
        AppError::AccountJoinReauthRequired { .. } => ("account_reauth_required", Some(user_id)),
        AppError::MultiAccountDisabled => ("multi_account_disabled", None),
        AppError::KioskSessionLocked => ("kiosk_session_locked", None),
        AppError::AccountGroupChanged => {
            denied(placement.op(), "account_group_changed");
            tracing::info!("sign-in placement raced an account group change");
            return;
        }
        _ => return,
    };
    deny_placement(ctx, placement, reason, target).await;
}

/// Whether the request has a valid session or a valid group token: a refused Google
/// `add_account` callback redirects to `/accounts/add`, or to `/login` when no context remains
/// (ADR 3.12).
///
/// # Errors
/// Settings or database errors.
pub async fn has_sign_in_context(ctx: &AppContext, headers: &HeaderMap) -> Result<bool, AppError> {
    if find_valid_request_session(ctx, headers).await?.is_some() {
        return Ok(true);
    }
    let settings = AppSettings::get(ctx)?;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    match presented_hash(&presented) {
        Some(hash) => Ok(groups::find_live_by_token_hash(&ctx.db, hash)
            .await?
            .is_some()),
        None => Ok(false),
    }
}

/// The user id of the placement's re-authentication target when that member is privileged now
/// (ADR 5.1, evaluated fresh): a passkey re-authentication then needs a challenge bound to that
/// user with user verification required, and a Google one a fresh `auth_time` (ADR 3.7).
///
/// # Errors
/// Database errors.
pub async fn privileged_reauth_user<C: ConnectionTrait>(
    db: &C,
    placement: &SessionPlacement,
) -> Result<Option<i64>, AppError> {
    let Some(target) = placement.reauth else {
        return Ok(None);
    };
    let Some(user) = user_entity::Entity::find_by_id(target.user_id)
        .one(db)
        .await?
    else {
        return Ok(None);
    };
    Ok(is_privileged(db, &user).await?.then_some(user.id))
}

/// A4 at the Google callback: the pid of `user`'s member row when the sign-in would join the
/// placement's valid group (flag on) as an existing member that is privileged now. The callback
/// then refuses before any MFA challenge or session exists, unless the transaction targeted that
/// member and passed the fresh `auth_time` check.
///
/// # Errors
/// Database errors.
pub async fn privileged_member_of<C: ConnectionTrait>(
    db: &C,
    placement: &SessionPlacement,
    user: &User,
) -> Result<Option<Uuid>, AppError> {
    if placement.flag != Some(true) {
        return Ok(None);
    }
    let Some(group) = placement.group.valid_group() else {
        return Ok(None);
    };
    let Some(member) = members::Entity::find()
        .filter(members::Column::GroupId.eq(group.id))
        .filter(members::Column::UserId.eq(user.id))
        .one(db)
        .await?
    else {
        return Ok(None);
    };
    Ok(is_privileged(db, user).await?.then_some(member.pid))
}

/// Passkey options for a re-authentication (`reauth_account_id`, ADR 3.7). The member is
/// resolved in the browser's valid group (`stale` answers 409, `none` 401, as Switch). A member
/// privileged now gets a challenge bound to its user with user verification required and its
/// passkeys in `allowCredentials`; any other member gets today's discoverable challenge.
///
/// # Errors
/// `MultiAccountDisabled`, `AccountGroupChanged`, `AccountGroupInvalid`, `AccountNotFound`,
/// `PasskeyNotFound`, or database errors.
pub async fn begin_passkey_reauth(
    ctx: &AppContext,
    headers: &HeaderMap,
    audit: AuditContext,
    account_id: Uuid,
) -> Result<webauthn::AuthenticationChallengeResult, AppError> {
    const OP: AccountOpMetric = AccountOpMetric::Reauth;
    let settings = AppSettings::get(ctx)?;
    let session = find_valid_request_session(ctx, headers).await?;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    let group =
        resolve_presented_group(&ctx.db, &presented, session.as_ref().map(|(s, _)| s.id)).await?;
    let enabled = flags::is_enabled(&ctx.db, FLAG_KEY).await?;
    let placement = SessionPlacement {
        intent: AuthIntent::AddAccount,
        reauth_requested: true,
        replaced_hash: None,
        session: session.as_ref().map(|(s, _)| PresentedSession::of(s)),
        group_hash: presented_hash(&presented).map(ToString::to_string),
        group,
        flag: Some(enabled),
        reauth: None,
        audit,
    };
    if !enabled {
        deny_placement(ctx, &placement, "multi_account_disabled", None).await;
        return Err(AppError::MultiAccountDisabled);
    }
    let group = match &placement.group {
        GroupStatus::Valid(group) => group.clone(),
        GroupStatus::Stale { .. } => {
            denied(OP, "account_group_changed");
            tracing::debug!("passkey re-authentication with a stale account group token");
            return Err(AppError::AccountGroupChanged);
        }
        GroupStatus::None => {
            denied(OP, "account_group_invalid");
            return Err(AppError::AccountGroupInvalid);
        }
    };
    let Some(member) = members::find_in_group_by_pid(&ctx.db, group.id, account_id).await? else {
        deny_placement(ctx, &placement, "account_not_found", None).await;
        return Err(AppError::AccountNotFound);
    };
    let Some(user) = user_entity::Entity::find_by_id(member.user_id)
        .one(&ctx.db)
        .await?
    else {
        return Err(AppError::AccountNotFound);
    };
    if is_privileged(&ctx.db, &user).await? {
        webauthn::begin_reauth_authentication(ctx, &user).await
    } else {
        webauthn::begin_authentication(ctx).await
    }
}

/// Kiosk lock, before the session row is locked (INV-8, ADR 3.7): lock the session's group and
/// member row, and refuse while the group has any other member, in any state. Returns whether the
/// session was a member.
///
/// # Errors
/// `KioskRequiresSingleAccount`, or database errors.
pub async fn refuse_grouped_kiosk_lock_in_tx(
    tx: &DatabaseTransaction,
    session_id: i64,
) -> Result<bool, AppError> {
    let Some(locked) = lock_membership_of_session_in_tx(tx, session_id, None).await? else {
        return Ok(false);
    };
    let others = members::Entity::find()
        .filter(members::Column::GroupId.eq(locked.group.id))
        .filter(members::Column::Id.ne(locked.member.id))
        .count(tx)
        .await?;
    if others > 0 {
        tracing::info!(
            group_pid = %locked.group.pid,
            "kiosk lock refused: the session's account group has other members"
        );
        return Err(AppError::KioskRequiresSingleAccount);
    }
    Ok(true)
}

/// Kiosk lock, after the session row is locked, when the session was not a member at the first
/// read: an addition that adopted it in between held a key-share lock on the session through the
/// member FK until it committed, so a membership found now refuses the lock (INV-8).
///
/// # Errors
/// `KioskRequiresSingleAccount`, or database errors.
pub async fn refuse_adopted_kiosk_lock_in_tx(
    tx: &DatabaseTransaction,
    session_id: i64,
) -> Result<(), AppError> {
    let adopted = members::Entity::find()
        .filter(members::Column::SessionId.eq(session_id))
        .one(tx)
        .await?
        .is_some();
    if adopted {
        tracing::info!("kiosk lock refused: the session joined an account group meanwhile");
        return Err(AppError::KioskRequiresSingleAccount);
    }
    Ok(())
}

/// A placed session; [`PlacedSession::finish`] runs after the login transaction committed.
pub struct PlacedSession {
    result: LoginResult,
    revoked_session_ids: Vec<i64>,
    event: AccountAuditEvent,
    group_pid: Option<Uuid>,
}

impl PlacedSession {
    /// Close the streams of revoked sessions, count and log the operation, and return the
    /// login result (with its group cookie change).
    #[must_use]
    pub fn finish(self, ctx: &AppContext) -> LoginResult {
        publish_invalidations(ctx, &self.revoked_session_ids);
        succeeded(match self.event {
            AccountAuditEvent::AccountAdded => AccountOpMetric::Add,
            AccountAuditEvent::AccountReauthenticated => AccountOpMetric::Reauth,
            _ => AccountOpMetric::Login,
        });
        tracing::info!(
            event_type = self.event.as_str(),
            group_pid = ?self.group_pid,
            user_pid = %self.result.user.pid,
            outcome = "success",
            "account session placed"
        );
        self.result
    }
}

struct NewSession<'a> {
    auth_method: &'a str,
    device_label: Option<&'a str>,
    attempt_hash: Option<&'a str>,
}

async fn issue_new(
    tx: &DatabaseTransaction,
    ctx: &AppContext,
    user: User,
    issue: &NewSession<'_>,
) -> Result<(LoginResult, Uuid), AppError> {
    identity::issue_session_with_pid_in_conn(
        tx,
        ctx,
        user,
        issue.auth_method,
        issue.device_label,
        issue.attempt_hash,
    )
    .await
}

fn success_row(
    placement: &SessionPlacement,
    event: AccountAuditEvent,
    issue: &NewSession<'_>,
    target_user_id: i64,
    target_session_pid: Uuid,
    group_pid: Option<Uuid>,
) -> NewAccountAudit {
    let mut row = placement.audit.row(event, AccountAuditOutcome::Success);
    row.auth_method = auth_method_label(issue.auth_method);
    row.actor_user_id = placement.session.map(|s| s.user_id);
    row.actor_session_pid = placement.session.map(|s| s.pid);
    row.target_user_id = Some(target_user_id);
    row.target_session_pid = Some(target_session_pid);
    row.group_pid = group_pid;
    row
}

async fn revoke_presented(
    tx: &DatabaseTransaction,
    placement: &SessionPlacement,
    revoked: &mut Vec<i64>,
) -> Result<(), AppError> {
    if let Some(hash) = placement.replaced_hash.as_deref() {
        if let Some(id) = user_sessions::revoke_by_token_hash_returning_id(
            tx,
            hash,
            user_sessions::REASON_LOGIN_REPLACED,
        )
        .await?
        {
            revoked.push(id);
        }
    }
    Ok(())
}

/// Place the session of a user who passed authentication, inside the login transaction. The
/// caller already locked the user's row `FOR UPDATE` and updated it. Lock order: flag `FOR
/// SHARE` (row 1 re-check), group `FOR UPDATE` and token re-check, member rows `FOR UPDATE`
/// ascending id, sessions. Every error rolls back the whole login transaction.
///
/// # Errors
/// `MultiAccountDisabled`, `AccountGroupChanged`, `AccountLimitReached`,
/// `ReauthAccountMismatch`, `AccountJoinReauthRequired`, `KioskSessionLocked`, or database
/// errors.
#[allow(clippy::too_many_arguments)]
pub async fn place_new_session_in_tx(
    tx: &DatabaseTransaction,
    ctx: &AppContext,
    placement: &SessionPlacement,
    user: User,
    auth_method: &str,
    strength: AuthStrength,
    device_label: Option<&str>,
    attempt_hash: Option<&str>,
) -> Result<PlacedSession, AppError> {
    let issue = NewSession {
        auth_method,
        device_label,
        attempt_hash,
    };
    // The audit rows (actor) and an adopted member row reference the presented session's user.
    if let Some(s) = placement.session.filter(|s| s.user_id != user.id) {
        lock_referenced_users_in_tx(tx, &[s.user_id]).await?;
    }
    if placement.flag.is_none() {
        return place_plain(tx, ctx, placement, user, &issue).await;
    }
    let enabled = flags::is_enabled_for_share_in_tx(tx, FLAG_KEY).await?;
    if !enabled {
        if placement.intent == AuthIntent::AddAccount {
            return Err(AppError::MultiAccountDisabled);
        }
        return place_flag_off(tx, ctx, placement, user, &issue).await;
    }
    match &placement.group {
        GroupStatus::Stale { .. } => Err(AppError::AccountGroupChanged),
        GroupStatus::None => place_without_group(tx, ctx, placement, user, &issue, strength).await,
        GroupStatus::Valid(group) => {
            place_into_group(tx, ctx, placement, group.id, user, &issue, strength).await
        }
    }
}

/// Rows 5 and 6 and the legacy path: today's sign-in (revoke the presented session), ungrouped.
async fn place_plain(
    tx: &DatabaseTransaction,
    ctx: &AppContext,
    placement: &SessionPlacement,
    user: User,
    issue: &NewSession<'_>,
) -> Result<PlacedSession, AppError> {
    let mut revoked = Vec::new();
    revoke_presented(tx, placement, &mut revoked).await?;
    let (result, session_pid) = issue_new(tx, ctx, user, issue).await?;
    audit_in_tx(
        tx,
        success_row(
            placement,
            AccountAuditEvent::Login,
            issue,
            result.user.id,
            session_pid,
            None,
        ),
    )
    .await?;
    Ok(PlacedSession {
        result,
        revoked_session_ids: revoked,
        event: AccountAuditEvent::Login,
        group_pid: None,
    })
}

/// Rows 2 and 3 (flag off, 4.3): today's sign-in; a group whose presented token verifies is
/// dissolved (other members revoked `multi_account_disabled`, cookie cleared); otherwise only the
/// presented session's member row is deleted under its group lock.
async fn place_flag_off(
    tx: &DatabaseTransaction,
    ctx: &AppContext,
    placement: &SessionPlacement,
    user: User,
    issue: &NewSession<'_>,
) -> Result<PlacedSession, AppError> {
    let mut revoked = Vec::new();
    let mut cookie = GroupCookieChange::None;
    let mut dissolved = None;
    let verified = match &placement.group {
        GroupStatus::Valid(group) => {
            lock_verified_group(tx, group.id, placement.group_hash.as_deref()).await?
        }
        GroupStatus::Stale { .. } | GroupStatus::None => None,
    };
    if let Some(group) = verified {
        let all = members::list_for_group_for_update_in_tx(tx, group.id).await?;
        revoke_presented(tx, placement, &mut revoked).await?;
        for sid in all.iter().filter_map(|m| m.session_id) {
            if user_sessions::revoke_if_valid_in_tx(
                tx,
                sid,
                user_sessions::REASON_MULTI_ACCOUNT_DISABLED,
            )
            .await?
            {
                revoked.push(sid);
            }
        }
        let pid = group.pid;
        cookie = GroupCookieChange::Clear(group.delete_verified_in_tx(tx).await?);
        dissolved = Some((pid, affected(all.len())));
    } else {
        if let Some(s) = placement.session {
            if let Some(locked) = lock_membership_of_session_in_tx(tx, s.id, None).await? {
                delete_member_and_empty_group(tx, locked.group, locked.member, None).await?;
            }
        }
        revoke_presented(tx, placement, &mut revoked).await?;
    }
    let (mut result, session_pid) = issue_new(tx, ctx, user, issue).await?;
    audit_in_tx(
        tx,
        success_row(
            placement,
            AccountAuditEvent::Login,
            issue,
            result.user.id,
            session_pid,
            None,
        ),
    )
    .await?;
    if let Some((pid, count)) = dissolved {
        let mut row = placement.audit.row(
            AccountAuditEvent::GroupDissolved,
            AccountAuditOutcome::Success,
        );
        row.reason = Some(user_sessions::REASON_MULTI_ACCOUNT_DISABLED.to_string());
        row.actor_user_id = placement.session.map(|s| s.user_id);
        row.actor_session_pid = placement.session.map(|s| s.pid);
        row.group_pid = Some(pid);
        row.affected_count = Some(count);
        audit_in_tx(tx, row).await?;
    }
    result.group_cookie = cookie;
    Ok(PlacedSession {
        result,
        revoked_session_ids: revoked,
        event: AccountAuditEvent::Login,
        group_pid: dissolved.map(|(pid, _)| pid),
    })
}

/// State of a join while the placement walks rows 7 to 12.
struct JoinState {
    group: groups::Model,
    /// The group's member rows, locked (or created) in this transaction, kept current.
    members: Vec<members::Model>,
    /// The authenticated user had a member row before this transaction (A4).
    user_was_member: bool,
    revoked: Vec<i64>,
    /// Rows written before the join's own row (`account_added` with `reason = readopted`).
    audits: Vec<NewAccountAudit>,
    /// Set when the group was created in this transaction (its token is already fresh).
    token: Option<GroupToken>,
}

/// Row 7: create a group, adopt the presented session, join. Rows 5 and 6 are plain sign-ins.
async fn place_without_group(
    tx: &DatabaseTransaction,
    ctx: &AppContext,
    placement: &SessionPlacement,
    user: User,
    issue: &NewSession<'_>,
    strength: AuthStrength,
) -> Result<PlacedSession, AppError> {
    let s = match (placement.intent, placement.session) {
        (AuthIntent::AddAccount, Some(s)) => s,
        _ => return place_plain(tx, ctx, placement, user, issue).await,
    };
    let settings = AppSettings::get(ctx)?;
    clear_stale_membership_for_adoption(tx, s.id, None).await?;
    let kept = lock_kept_session(tx, s.id).await?;
    let (group, token) =
        groups::create_in_tx(tx, settings.auth_session.max_lifetime_seconds).await?;
    let adopted = members::insert_in_tx(tx, group.id, kept.user_id, kept.id, 1).await?;
    let state = JoinState {
        group,
        members: vec![adopted],
        user_was_member: false,
        revoked: Vec::new(),
        audits: Vec::new(),
        token: Some(token),
    };
    finish_join(tx, ctx, placement, state, user, issue, strength).await
}

/// Rows 8 to 12 inside the valid group (13 answered at the pre-check).
async fn place_into_group(
    tx: &DatabaseTransaction,
    ctx: &AppContext,
    placement: &SessionPlacement,
    group_id: i64,
    user: User,
    issue: &NewSession<'_>,
    strength: AuthStrength,
) -> Result<PlacedSession, AppError> {
    let group = lock_verified_group(tx, group_id, placement.group_hash.as_deref())
        .await?
        .ok_or(AppError::AccountGroupChanged)?;
    let mut all = members::list_for_group_for_update_in_tx(tx, group.id).await?;
    let mut state = JoinState {
        user_was_member: all.iter().any(|m| m.user_id == user.id),
        group,
        members: Vec::new(),
        revoked: Vec::new(),
        audits: Vec::new(),
        token: None,
    };
    if let Some(s) = placement.session {
        match all.iter().position(|m| m.session_id == Some(s.id)) {
            Some(_) if placement.intent == AuthIntent::AddAccount => {
                // Row 9: join and keep S.
                lock_kept_session(tx, s.id).await?;
            }
            Some(idx) => {
                // Row 10: S is replaced; its member row goes unless it is the signing-in user's.
                if user_sessions::revoke_if_valid_in_tx(
                    tx,
                    s.id,
                    user_sessions::REASON_LOGIN_REPLACED,
                )
                .await?
                {
                    state.revoked.push(s.id);
                }
                if all[idx].user_id != user.id {
                    all.remove(idx).delete_in_tx(tx).await?;
                }
            }
            None if placement.intent == AuthIntent::AddAccount => {
                // Row 11: adopt S (readopt when its user is already a member), then join.
                clear_stale_membership_for_adoption(tx, s.id, Some(state.group.id)).await?;
                let kept = lock_kept_session(tx, s.id).await?;
                adopt_session(tx, placement, &mut state, &mut all, &kept).await?;
            }
            None => {
                // Row 12: S is replaced, then join.
                revoke_presented(tx, placement, &mut state.revoked).await?;
            }
        }
    }
    state.members = all;
    finish_join(tx, ctx, placement, state, user, issue, strength).await
}

/// Adopt a valid, kept, non-member session into the group. When its user already has member row
/// M (a session created by the previous binary after a rollback), M is readopted: M's old
/// session is revoked `login_replaced`, M points at the session and keeps its slot (A2).
async fn adopt_session(
    tx: &DatabaseTransaction,
    placement: &SessionPlacement,
    state: &mut JoinState,
    all: &mut Vec<members::Model>,
    kept: &Session,
) -> Result<(), AppError> {
    if let Some(idx) = all.iter().position(|m| m.user_id == kept.user_id) {
        let member = all[idx].clone();
        if let Some(old) = member.session_id.filter(|old| *old != kept.id) {
            if user_sessions::revoke_if_valid_in_tx(tx, old, user_sessions::REASON_LOGIN_REPLACED)
                .await?
            {
                state.revoked.push(old);
            }
        }
        all[idx] = member.repoint_session_in_tx(tx, kept.id).await?;
        let mut row = placement.audit.row(
            AccountAuditEvent::AccountAdded,
            AccountAuditOutcome::Success,
        );
        row.reason = Some(REASON_READOPTED.to_string());
        row.actor_user_id = placement.session.map(|s| s.user_id);
        row.actor_session_pid = placement.session.map(|s| s.pid);
        row.target_user_id = Some(kept.user_id);
        row.target_session_pid = Some(kept.pid);
        row.group_pid = Some(state.group.pid);
        state.audits.push(row);
        return Ok(());
    }
    let slot = members::lowest_free_slot(all).ok_or(AppError::AccountLimitReached)?;
    all.push(members::insert_in_tx(tx, state.group.id, kept.user_id, kept.id, slot).await?);
    Ok(())
}

/// The join of ADR 3.5.1: an existing member is repointed in its slot (its old session revoked
/// `login_replaced`), a new member takes the lowest free slot; then the token rotates (INV-6),
/// the audit row is written and the new token goes to the response.
async fn finish_join(
    tx: &DatabaseTransaction,
    ctx: &AppContext,
    placement: &SessionPlacement,
    mut state: JoinState,
    user: User,
    issue: &NewSession<'_>,
    strength: AuthStrength,
) -> Result<PlacedSession, AppError> {
    if let Some(target) = placement.reauth {
        let member = state
            .members
            .iter()
            .find(|m| m.id == target.member_id)
            .ok_or(AppError::AccountGroupChanged)?;
        if member.user_id != user.id {
            return Err(AppError::ReauthAccountMismatch);
        }
    }
    let existing = state.members.iter().position(|m| m.user_id == user.id);
    match existing {
        Some(idx) => {
            if state.user_was_member
                && !strength.is_step_up_strength()
                && is_privileged(tx, &user).await?
            {
                return Err(AppError::AccountJoinReauthRequired {
                    account_id: state.members[idx].pid,
                });
            }
        }
        None => {
            if members::lowest_free_slot(&state.members).is_none() {
                return Err(AppError::AccountLimitReached);
            }
        }
    }
    let settings = AppSettings::get(ctx)?;
    let (event, (mut result, session_pid)) = match existing {
        Some(idx) => {
            let member = state.members[idx].clone();
            if let Some(old) = member.session_id {
                if user_sessions::revoke_if_valid_in_tx(
                    tx,
                    old,
                    user_sessions::REASON_LOGIN_REPLACED,
                )
                .await?
                {
                    state.revoked.push(old);
                }
            }
            let issued = issue_new(tx, ctx, user, issue).await?;
            member
                .repoint_session_in_tx(tx, issued.0.session_id)
                .await?;
            (AccountAuditEvent::AccountReauthenticated, issued)
        }
        None => {
            let slot =
                members::lowest_free_slot(&state.members).ok_or(AppError::AccountLimitReached)?;
            let issued = issue_new(tx, ctx, user, issue).await?;
            members::insert_in_tx(
                tx,
                state.group.id,
                issued.0.user.id,
                issued.0.session_id,
                slot,
            )
            .await?;
            (AccountAuditEvent::AccountAdded, issued)
        }
    };
    let group_pid = state.group.pid;
    let token = match state.token.take() {
        Some(token) => token,
        None => {
            state
                .group
                .clone()
                .rotate_token_in_tx(tx, settings.auth_session.max_lifetime_seconds)
                .await?
                .1
        }
    };
    for row in std::mem::take(&mut state.audits) {
        audit_in_tx(tx, row).await?;
    }
    audit_in_tx(
        tx,
        success_row(
            placement,
            event,
            issue,
            result.user.id,
            session_pid,
            Some(group_pid),
        ),
    )
    .await?;
    result.group_cookie = GroupCookieChange::Set(token);
    Ok(PlacedSession {
        result,
        revoked_session_ids: state.revoked,
        event,
        group_pid: Some(group_pid),
    })
}

// ---------------------------------------------------------------------------------------------
// Switch (ADR 3.5.2)
// ---------------------------------------------------------------------------------------------

/// Result of a switch (ADR 3.5.2 step 13).
pub struct SwitchOutcome {
    pub user: User,
    pub avatar: Option<user_avatars::Model>,
    pub csrf_token: String,
    /// Remaining lifetime of the target session, in seconds (session cookie `Max-Age`).
    pub expires_in: u64,
    pub account: AccountEntry,
    /// New raw token of the target session; `None` when the target was already active.
    pub session_token: Option<RawToken>,
    /// Rotated group token, only after adopting the departing session.
    pub group_token: Option<GroupToken>,
}

struct SwitchDone {
    outcome: SwitchOutcome,
    revoked: Vec<i64>,
    group_pid: Uuid,
}

async fn reauth_required(
    ctx: &AppContext,
    user: &User,
    account_id: Uuid,
    reason: &'static str,
) -> Result<AppError, AppError> {
    let (_, _, _, allowed_methods) =
        step_up::user_allowed_methods(ctx, user, StepUpAction::AccountDeactivate).await?;
    Ok(AppError::AccountReauthRequired {
        reason,
        account_id,
        allowed_methods,
    })
}

/// Reason recorded in `account_switch_denied` / metrics for errors of steps 6 to 10.
fn switch_denial_reason(err: &AppError) -> Option<&'static str> {
    match err {
        AppError::MultiAccountDisabled => Some("multi_account_disabled"),
        AppError::AccountNotFound => Some("account_not_found"),
        AppError::AccountUnavailable { reason }
        | AppError::AccountReauthRequired { reason, .. } => Some(*reason),
        AppError::AccountLimitReached => Some("account_limit_reached"),
        _ => None,
    }
}

/// Switch the browser's active account to member `account_id` (ADR 3.5.2 steps 2 to 12).
///
/// # Errors
/// `MultiAccountDisabled`, `AccountGroupChanged`, `AccountGroupInvalid`, `AccountNotFound`,
/// `AccountUnavailable`, `AccountReauthRequired`, `AccountLimitReached`, or database errors.
pub async fn switch(
    ctx: &AppContext,
    headers: &HeaderMap,
    ip: RemoteIP,
    audit: &AuditContext,
    request_session: Option<(Session, User)>,
    account_id: Uuid,
) -> Result<Gate<SwitchOutcome>, AppError> {
    const OP: AccountOpMetric = AccountOpMetric::Switch;
    if let Some(resp) = http_rate_limit::check_ip_scope(ctx, ip, RateLimitScope::AuthIp).await? {
        denied(OP, "rate_limited");
        return Ok(Gate::Limited(resp));
    }
    let settings = AppSettings::get(ctx)?;
    let departing = request_session;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    let status =
        resolve_presented_group(&ctx.db, &presented, departing.as_ref().map(|(s, _)| s.id)).await?;
    let valid_context = departing.is_some() || status.valid_group().is_some();
    let departing_session = departing.as_ref().map(|(s, _)| s);
    if !flags::is_enabled(&ctx.db, FLAG_KEY).await? {
        deny_group_op(
            ctx,
            OP,
            AccountAuditEvent::AccountSwitchDenied,
            "multi_account_disabled",
            valid_context,
            audit,
            departing_session,
            status.valid_group().map(|g| g.pid),
            None,
        )
        .await;
        return Err(AppError::MultiAccountDisabled);
    }
    let group = match status {
        GroupStatus::Valid(group) => group,
        GroupStatus::Stale { .. } => {
            denied(OP, "account_group_changed");
            tracing::debug!("switch with a stale account group token");
            return Err(AppError::AccountGroupChanged);
        }
        GroupStatus::None => {
            denied(OP, "account_group_invalid");
            return Err(AppError::AccountGroupInvalid);
        }
    };
    if let Some(resp) =
        http_rate_limit::check_group_scope(ctx, group.pid, RateLimitScope::AccountSwitch).await?
    {
        denied(OP, "rate_limited");
        return Ok(Gate::Limited(resp));
    }
    let Some(target) = members::find_in_group_by_pid(&ctx.db, group.id, account_id).await? else {
        deny_group_op(
            ctx,
            OP,
            AccountAuditEvent::AccountSwitchDenied,
            "account_not_found",
            true,
            audit,
            departing_session,
            Some(group.pid),
            None,
        )
        .await;
        return Err(AppError::AccountNotFound);
    };

    let tx = begin_locking_tx(&ctx.db).await?;
    let done = match switch_in_tx(
        &tx,
        ctx,
        &settings,
        &group,
        presented_hash(&presented),
        &target,
        departing.as_ref(),
        audit,
    )
    .await
    {
        Ok(done) => done,
        Err(err) => {
            drop(tx);
            match switch_denial_reason(&err) {
                Some(reason) => {
                    deny_group_op(
                        ctx,
                        OP,
                        AccountAuditEvent::AccountSwitchDenied,
                        reason,
                        true,
                        audit,
                        departing_session,
                        Some(group.pid),
                        Some(target.user_id),
                    )
                    .await;
                }
                None => denied(OP, err.code()),
            }
            return Err(err);
        }
    };
    tx.commit().await?;
    let mut invalidate = done.revoked;
    if let Some((d, _)) = &departing {
        if !invalidate.contains(&d.id) && done.outcome.session_token.is_some() {
            invalidate.push(d.id);
        }
    }
    publish_invalidations(ctx, &invalidate);
    succeeded(OP);
    tracing::info!(
        event_type = AccountAuditEvent::AccountSwitched.as_str(),
        group_pid = %done.group_pid,
        actor_user_pid = ?departing.as_ref().map(|(_, u)| u.pid),
        target_user_pid = %done.outcome.user.pid,
        outcome = "success",
        "account switched"
    );
    Ok(Gate::Done(done.outcome))
}

#[allow(clippy::too_many_arguments)]
async fn switch_in_tx(
    tx: &DatabaseTransaction,
    ctx: &AppContext,
    settings: &AppSettings,
    presented: &groups::Model,
    presented_hash: Option<&str>,
    target: &members::Model,
    departing: Option<&(Session, User)>,
    audit: &AuditContext,
) -> Result<SwitchDone, AppError> {
    // Step 7: users(target) FOR SHARE and the departing user (audit actor, adopted member)
    // FOR KEY SHARE in ascending id, flag FOR SHARE, group FOR UPDATE, member rows.
    let departing_user = departing
        .map(|(d, _)| d.user_id)
        .filter(|id| *id != target.user_id);
    if let Some(id) = departing_user.filter(|id| *id < target.user_id) {
        lock_referenced_users_in_tx(tx, &[id]).await?;
    }
    let target_user = user_entity::Entity::find_by_id(target.user_id)
        .lock_shared()
        .one(tx)
        .await?
        .ok_or(AppError::AccountGroupChanged)?;
    if let Some(id) = departing_user.filter(|id| *id > target.user_id) {
        lock_referenced_users_in_tx(tx, &[id]).await?;
    }
    if !flags::is_enabled_for_share_in_tx(tx, FLAG_KEY).await? {
        return Err(AppError::MultiAccountDisabled);
    }
    let group = lock_verified_group(tx, presented.id, presented_hash)
        .await?
        .ok_or(AppError::AccountGroupChanged)?;
    let mut all = members::list_for_group_for_update_in_tx(tx, group.id).await?;
    let mut target = all
        .iter()
        .find(|m| m.id == target.id && m.user_id == target.user_id)
        .cloned()
        .ok_or(AppError::AccountGroupChanged)?;
    let mut state = JoinState {
        user_was_member: false,
        group: group.clone(),
        members: Vec::new(),
        revoked: Vec::new(),
        audits: Vec::new(),
        token: None,
    };
    let at = now();

    // Step 8: the departing session D.
    let mut group_token = None;
    if let Some((d, _)) = departing {
        if target.session_id != Some(d.id) && !all.iter().any(|m| m.session_id == Some(d.id)) {
            let placement = SessionPlacement {
                intent: AuthIntent::AddAccount,
                reauth_requested: false,
                replaced_hash: None,
                session: Some(PresentedSession::of(d)),
                group_hash: None,
                group: GroupStatus::Valid(group.clone()),
                flag: Some(true),
                reauth: None,
                audit: audit.clone(),
            };
            clear_stale_membership_for_adoption(tx, d.id, Some(group.id)).await?;
            let kept = lock_kept_session(tx, d.id).await?;
            adopt_session(tx, &placement, &mut state, &mut all, &kept).await?;
            group_token = Some(
                group
                    .clone()
                    .rotate_token_in_tx(tx, settings.auth_session.max_lifetime_seconds)
                    .await?
                    .1,
            );
            if let Some(updated) = all.iter().find(|m| m.id == target.id) {
                target = updated.clone();
            }
        }
        if target.session_id == Some(d.id) {
            // Already the active member: 200 without rotation.
            for row in std::mem::take(&mut state.audits) {
                audit_in_tx(tx, row).await?;
            }
            let avatar = user_avatars::Model::find_active_for_user(tx, target_user.id).await?;
            let csrf_token =
                csrf::issue_session_token(settings.auth_session.csrf_secret.expose(), d.pid);
            let privileged = is_privileged(tx, &target_user).await?;
            return Ok(SwitchDone {
                outcome: SwitchOutcome {
                    account: AccountEntry {
                        member_pid: Some(target.pid),
                        user: target_user.clone(),
                        active: true,
                        state: MemberState::Active,
                        reason: None,
                        privileged,
                        added_at: Some(target.added_at),
                        last_active_at: Some(target.last_active_at),
                    },
                    user: target_user,
                    avatar,
                    csrf_token,
                    expires_in: remaining_seconds(d.expires_at, at),
                    session_token: None,
                    group_token,
                },
                revoked: state.revoked,
                group_pid: group.pid,
            });
        }
    }

    // Step 9: evaluate the target fresh (ADR 3.5.4).
    let target_session = match target.session_id {
        Some(sid) => session_entity::Entity::find_by_id(sid).one(tx).await?,
        None => None,
    };
    let facts = MemberFacts {
        is_request_session: false,
        account_status: target_user.account_status()?,
        session_valid: target_session
            .as_ref()
            .is_some_and(|s| session_fully_valid(s, at)),
        locked: target_user.locked_until.is_some_and(|until| until > at),
        privileged: is_privileged(tx, &target_user).await?,
    };
    match member_state(&facts) {
        (MemberState::Unavailable, reason) => {
            return Err(AppError::AccountUnavailable {
                reason: reason.unwrap_or("suspended"),
            });
        }
        (MemberState::ReauthRequired, reason) => {
            return Err(reauth_required(
                ctx,
                &target_user,
                target.pid,
                reason.unwrap_or("session_ended"),
            )
            .await?);
        }
        (MemberState::Active | MemberState::Ready, _) => {}
    }

    // Step 10: rotate atomically (INV-9).
    let rotated = match target.session_id {
        Some(sid) => {
            user_sessions::rotate_token_for_switch_in_tx(
                tx,
                sid,
                target.user_id,
                settings.auth_session.ttl_seconds,
            )
            .await?
        }
        None => None,
    };
    let Some(created) = rotated else {
        return Err(reauth_required(ctx, &target_user, target.pid, "session_ended").await?);
    };

    // Step 11: a privileged departing session is revoked.
    let mut switched_away = false;
    if let Some((d, d_user)) = departing {
        if is_privileged(tx, d_user).await?
            && user_sessions::revoke_if_valid_in_tx(
                tx,
                d.id,
                user_sessions::REASON_PRIVILEGED_SWITCHED_AWAY,
            )
            .await?
        {
            switched_away = true;
            state.revoked.push(d.id);
        }
    }

    // Step 12.
    let target = target.touch_last_active_in_tx(tx).await?;
    for row in std::mem::take(&mut state.audits) {
        audit_in_tx(tx, row).await?;
    }
    let mut row = audit.row(
        AccountAuditEvent::AccountSwitched,
        AccountAuditOutcome::Success,
    );
    row.reason = switched_away.then(|| user_sessions::REASON_PRIVILEGED_SWITCHED_AWAY.to_string());
    row.actor_user_id = departing.map(|(d, _)| d.user_id);
    row.actor_session_pid = departing.map(|(d, _)| d.pid);
    row.target_user_id = Some(target.user_id);
    row.target_session_pid = Some(created.session.pid);
    row.group_pid = Some(group.pid);
    audit_in_tx(tx, row).await?;

    let avatar = user_avatars::Model::find_active_for_user(tx, target_user.id).await?;
    let csrf_token = csrf::issue_session_token(
        settings.auth_session.csrf_secret.expose(),
        created.session.pid,
    );
    Ok(SwitchDone {
        outcome: SwitchOutcome {
            account: AccountEntry {
                member_pid: Some(target.pid),
                user: target_user.clone(),
                active: true,
                state: MemberState::Active,
                reason: None,
                privileged: false,
                added_at: Some(target.added_at),
                last_active_at: Some(target.last_active_at),
            },
            user: target_user,
            avatar,
            csrf_token,
            expires_in: remaining_seconds(created.session.expires_at, at),
            session_token: Some(created.raw_token),
            group_token,
        },
        revoked: state.revoked,
        group_pid: group.pid,
    })
}

// ---------------------------------------------------------------------------------------------
// Remove, Logout Current, Logout All Accounts, Logout All Devices, Regroup (ADR 3.5.3)
// ---------------------------------------------------------------------------------------------

/// Result of a Remove.
pub struct RemoveOutcome {
    /// The removed member held the request's session.
    pub signed_out: bool,
    pub remaining: u8,
    pub deleted_group: Option<DeletedGroup>,
}

/// Remove member `account_id` from the browser's group: its session is revoked
/// `account_removed`, the member deleted, and the group deleted when empty.
///
/// # Errors
/// `MultiAccountDisabled`, `AccountGroupChanged`, `AccountGroupInvalid`, `AccountNotFound`, or
/// database errors.
pub async fn remove(
    ctx: &AppContext,
    headers: &HeaderMap,
    ip: RemoteIP,
    audit: &AuditContext,
    request_session: Option<(Session, User)>,
    account_id: Uuid,
) -> Result<Gate<RemoveOutcome>, AppError> {
    const OP: AccountOpMetric = AccountOpMetric::Remove;
    if let Some(resp) = http_rate_limit::check_ip_scope(ctx, ip, RateLimitScope::AuthIp).await? {
        denied(OP, "rate_limited");
        return Ok(Gate::Limited(resp));
    }
    let settings = AppSettings::get(ctx)?;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    let session = request_session.as_ref().map(|(s, _)| s);
    let status = resolve_presented_group(&ctx.db, &presented, session.map(|s| s.id)).await?;
    let valid_context = session.is_some() || status.valid_group().is_some();
    if !flags::is_enabled(&ctx.db, FLAG_KEY).await? {
        deny_group_op(
            ctx,
            OP,
            AccountAuditEvent::AccountRemoveDenied,
            "multi_account_disabled",
            valid_context,
            audit,
            session,
            status.valid_group().map(|g| g.pid),
            None,
        )
        .await;
        return Err(AppError::MultiAccountDisabled);
    }
    let group = match status {
        GroupStatus::Valid(group) => group,
        GroupStatus::Stale { .. } => {
            denied(OP, "account_group_changed");
            tracing::debug!("remove with a stale account group token");
            return Err(AppError::AccountGroupChanged);
        }
        GroupStatus::None => {
            denied(OP, "account_group_invalid");
            return Err(AppError::AccountGroupInvalid);
        }
    };
    if let Some(resp) =
        http_rate_limit::check_group_scope(ctx, group.pid, RateLimitScope::AccountGroupMutation)
            .await?
    {
        denied(OP, "rate_limited");
        return Ok(Gate::Limited(resp));
    }
    let Some(target) = members::find_in_group_by_pid(&ctx.db, group.id, account_id).await? else {
        deny_group_op(
            ctx,
            OP,
            AccountAuditEvent::AccountRemoveDenied,
            "account_not_found",
            true,
            audit,
            session,
            Some(group.pid),
            None,
        )
        .await;
        return Err(AppError::AccountNotFound);
    };

    let tx = begin_locking_tx(&ctx.db).await?;
    let result = async {
        let referenced: Vec<i64> = session
            .map(|s| s.user_id)
            .into_iter()
            .chain([target.user_id])
            .collect();
        lock_referenced_users_in_tx(&tx, &referenced).await?;
        if !flags::is_enabled_for_share_in_tx(&tx, FLAG_KEY).await? {
            return Err(AppError::MultiAccountDisabled);
        }
        let locked = lock_verified_group(&tx, group.id, presented_hash(&presented))
            .await?
            .ok_or(AppError::AccountGroupChanged)?;
        let all = members::list_for_group_for_update_in_tx(&tx, locked.id).await?;
        let member = all
            .iter()
            .find(|m| m.id == target.id)
            .cloned()
            .ok_or(AppError::AccountGroupChanged)?;
        let signed_out = session.is_some_and(|s| member.session_id == Some(s.id));
        let mut revoked = Vec::new();
        if let Some(sid) = member.session_id {
            if user_sessions::revoke_if_valid_in_tx(&tx, sid, user_sessions::REASON_ACCOUNT_REMOVED)
                .await?
            {
                revoked.push(sid);
            }
        }
        let removed_user_id = member.user_id;
        member.delete_in_tx(&tx).await?;
        let remaining = all.len().saturating_sub(1);
        let deleted_group = if remaining == 0 {
            Some(locked.delete_verified_in_tx(&tx).await?)
        } else {
            None
        };
        let mut row = audit.row(
            AccountAuditEvent::AccountRemoved,
            AccountAuditOutcome::Success,
        );
        row.reason = signed_out.then(|| REASON_ACTIVE_REMOVED.to_string());
        row.actor_user_id = session.map(|s| s.user_id);
        row.actor_session_pid = session.map(|s| s.pid);
        row.target_user_id = Some(removed_user_id);
        row.group_pid = Some(group.pid);
        audit_in_tx(&tx, row).await?;
        Ok::<_, AppError>((
            RemoveOutcome {
                signed_out,
                remaining: u8::try_from(remaining).unwrap_or(u8::MAX),
                deleted_group,
            },
            revoked,
        ))
    }
    .await;
    let (outcome, revoked) = match result {
        Ok(done) => done,
        Err(err) => {
            drop(tx);
            if matches!(err, AppError::MultiAccountDisabled) {
                deny_group_op(
                    ctx,
                    OP,
                    AccountAuditEvent::AccountRemoveDenied,
                    "multi_account_disabled",
                    true,
                    audit,
                    session,
                    Some(group.pid),
                    Some(target.user_id),
                )
                .await;
            } else {
                denied(OP, err.code());
            }
            return Err(err);
        }
    };
    tx.commit().await?;
    publish_invalidations(ctx, &revoked);
    succeeded(OP);
    tracing::info!(
        event_type = AccountAuditEvent::AccountRemoved.as_str(),
        group_pid = %group.pid,
        signed_out = outcome.signed_out,
        remaining = outcome.remaining,
        outcome = "success",
        "account removed"
    );
    Ok(Gate::Done(outcome))
}

/// Logout Current (`POST /auth/logout`, ADR 3.5.3): one transaction; the session is revoked
/// `logout` and its member row deleted (the group too when empty). With the flag off and a
/// presented token that verifies, the whole group is dissolved (4.3). The returned
/// [`DeletedGroup`] exists only when the deleted group is the one the token verified.
///
/// # Errors
/// Database errors.
pub async fn logout_current(
    ctx: &AppContext,
    headers: &HeaderMap,
    raw_session: Option<&str>,
    audit: &AuditContext,
) -> Result<Option<DeletedGroup>, AppError> {
    let Some(raw) = raw_session.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let token_hash = tokens::hash(raw);
    let Some(session) = user_sessions::find_by_token_hash(&ctx.db, &token_hash).await? else {
        return Ok(None);
    };
    let settings = AppSettings::get(ctx)?;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    let group_hash = presented_hash(&presented);

    let tx = begin_locking_tx(&ctx.db).await?;
    lock_referenced_users_in_tx(&tx, &[session.user_id]).await?;
    let enabled = flags::is_enabled_for_share_in_tx(&tx, FLAG_KEY).await?;
    let membership =
        lock_membership_of_session_in_tx(&tx, session.id, if enabled { None } else { group_hash })
            .await?;
    let mut revoked = Vec::new();
    if let Some(id) = user_sessions::revoke_by_token_hash_returning_id(
        &tx,
        &token_hash,
        user_sessions::REASON_LOGOUT,
    )
    .await?
    {
        revoked.push(id);
    }
    let mut deleted = None;
    let mut group_pid = None;
    let mut dissolved = None;
    if let Some(locked) = membership {
        group_pid = Some(locked.group.pid);
        if !enabled && locked.token_verified {
            for sid in locked
                .members
                .iter()
                .filter_map(|m| m.session_id)
                .filter(|sid| *sid != session.id)
            {
                if user_sessions::revoke_if_valid_in_tx(
                    &tx,
                    sid,
                    user_sessions::REASON_MULTI_ACCOUNT_DISABLED,
                )
                .await?
                {
                    revoked.push(sid);
                }
            }
            dissolved = Some(affected(locked.members.len()));
            deleted = Some(locked.group.delete_verified_in_tx(&tx).await?);
        } else {
            deleted =
                delete_member_and_empty_group(&tx, locked.group, locked.member, group_hash).await?;
        }
    }
    if revoked.contains(&session.id) {
        let mut row = audit.row(
            AccountAuditEvent::LogoutCurrent,
            AccountAuditOutcome::Success,
        );
        row.actor_user_id = Some(session.user_id);
        row.actor_session_pid = Some(session.pid);
        row.target_user_id = Some(session.user_id);
        row.group_pid = group_pid;
        audit_in_tx(&tx, row).await?;
    }
    if let Some(count) = dissolved {
        let mut row = audit.row(
            AccountAuditEvent::GroupDissolved,
            AccountAuditOutcome::Success,
        );
        row.reason = Some(user_sessions::REASON_MULTI_ACCOUNT_DISABLED.to_string());
        row.actor_user_id = Some(session.user_id);
        row.actor_session_pid = Some(session.pid);
        row.group_pid = group_pid;
        row.affected_count = Some(count);
        audit_in_tx(&tx, row).await?;
    }
    tx.commit().await?;
    publish_invalidations(ctx, &revoked);
    if !revoked.is_empty() {
        succeeded(AccountOpMetric::LogoutCurrent);
        tracing::info!(
            event_type = AccountAuditEvent::LogoutCurrent.as_str(),
            group_pid = ?group_pid,
            group_deleted = deleted.is_some(),
            outcome = "success",
            "signed out of the current account"
        );
    }
    Ok(deleted)
}

/// Result of Logout All Accounts.
pub struct LogoutAllOutcome {
    /// `Some(0)` after the verified group was deleted; `None` when the group could not be
    /// verified (the SPA bootstraps and repeats the call once).
    pub remaining: Option<u8>,
    pub deleted_group: Option<DeletedGroup>,
}

/// Logout All Accounts on this browser (`POST /auth/accounts/logout-all`), with the flag on or
/// off. A verified group: every member session and the request's session are revoked
/// `logout_all_accounts` and the group deleted. Otherwise only the request's session is revoked
/// (its member row deleted) and `remaining` is `None`.
///
/// # Errors
/// Database errors.
pub async fn logout_all_accounts(
    ctx: &AppContext,
    headers: &HeaderMap,
    ip: RemoteIP,
    audit: &AuditContext,
    request_session: Option<(Session, User)>,
) -> Result<Gate<LogoutAllOutcome>, AppError> {
    const OP: AccountOpMetric = AccountOpMetric::LogoutAllAccounts;
    if let Some(resp) = http_rate_limit::check_ip_scope(ctx, ip, RateLimitScope::AuthIp).await? {
        denied(OP, "rate_limited");
        return Ok(Gate::Limited(resp));
    }
    let settings = AppSettings::get(ctx)?;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    let session = request_session.as_ref().map(|(s, _)| s);
    let status = resolve_presented_group(&ctx.db, &presented, session.map(|s| s.id)).await?;
    if let Some(group) = status.valid_group() {
        if let Some(resp) =
            http_rate_limit::check_group_scope(ctx, group.pid, RateLimitScope::AccountGroupMutation)
                .await?
        {
            denied(OP, "rate_limited");
            return Ok(Gate::Limited(resp));
        }
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    if let Some(s) = session {
        lock_referenced_users_in_tx(&tx, &[s.user_id]).await?;
    }
    let verified = match status.valid_group() {
        Some(group) => lock_verified_group(&tx, group.id, presented_hash(&presented)).await?,
        None => None,
    };
    let mut revoked = Vec::new();
    let mut remaining = None;
    let mut deleted = None;
    let mut group_pid = None;
    let mut reason = None;
    if let Some(group) = verified {
        let all = members::list_for_group_for_update_in_tx(&tx, group.id).await?;
        let mut sessions: Vec<i64> = all.iter().filter_map(|m| m.session_id).collect();
        if let Some(s) = session {
            if !sessions.contains(&s.id) {
                sessions.push(s.id);
            }
        }
        sessions.sort_unstable();
        for sid in sessions {
            if user_sessions::revoke_if_valid_in_tx(
                &tx,
                sid,
                user_sessions::REASON_LOGOUT_ALL_ACCOUNTS,
            )
            .await?
            {
                revoked.push(sid);
            }
        }
        group_pid = Some(group.pid);
        deleted = Some(group.delete_verified_in_tx(&tx).await?);
        remaining = Some(0);
    } else if let Some(s) = session {
        let membership = lock_membership_of_session_in_tx(&tx, s.id, None).await?;
        if user_sessions::revoke_if_valid_in_tx(
            &tx,
            s.id,
            user_sessions::REASON_LOGOUT_ALL_ACCOUNTS,
        )
        .await?
        {
            revoked.push(s.id);
        }
        if let Some(locked) = membership {
            group_pid = Some(locked.group.pid);
            delete_member_and_empty_group(&tx, locked.group, locked.member, None).await?;
        }
        reason = Some(REASON_GROUP_UNVERIFIED);
    }
    if session.is_some() || remaining.is_some() {
        let mut row = audit.row(
            AccountAuditEvent::LogoutAllAccounts,
            AccountAuditOutcome::Success,
        );
        row.reason = reason.map(ToString::to_string);
        row.actor_user_id = session.map(|s| s.user_id);
        row.actor_session_pid = session.map(|s| s.pid);
        row.group_pid = group_pid;
        row.affected_count = Some(affected(revoked.len()));
        audit_in_tx(&tx, row).await?;
    }
    tx.commit().await?;
    publish_invalidations(ctx, &revoked);
    succeeded(OP);
    tracing::info!(
        event_type = AccountAuditEvent::LogoutAllAccounts.as_str(),
        group_pid = ?group_pid,
        revoked = revoked.len(),
        verified = remaining.is_some(),
        outcome = "success",
        "signed out of all accounts on this browser"
    );
    Ok(Gate::Done(LogoutAllOutcome {
        remaining,
        deleted_group: deleted,
    }))
}

/// Logout All Devices (`POST /auth/logout-all`) for the calling session: reads the presented
/// group token so that deleting the last member clears the cookie only after verification.
///
/// # Errors
/// `Unauthorized` (calling session revoked concurrently, INV-14), or database errors.
pub async fn logout_all_devices(
    ctx: &AppContext,
    headers: &HeaderMap,
    actor: &Actor,
    session_id: i64,
    audit: &AuditContext,
) -> Result<Option<DeletedGroup>, AppError> {
    let settings = AppSettings::get(ctx)?;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    identity::logout_all_in_browser(ctx, actor, session_id, presented_hash(&presented), audit).await
}

/// Success row of Logout All Devices, written in its transaction by `identity`.
///
/// # Errors
/// Database errors.
pub async fn audit_logout_all_devices_in_tx(
    tx: &DatabaseTransaction,
    audit: &AuditContext,
    locked: &LockedCallingSession,
    revoked_count: u64,
) -> Result<(), AppError> {
    let mut row = audit.row(
        AccountAuditEvent::LogoutAllDevices,
        AccountAuditOutcome::Success,
    );
    row.actor_user_id = Some(locked.session.user_id);
    row.actor_session_pid = Some(locked.session.pid);
    row.target_user_id = Some(locked.session.user_id);
    row.group_pid = locked.membership.as_ref().map(|(g, _)| g.pid);
    row.affected_count = Some(i16::try_from(revoked_count).unwrap_or(i16::MAX));
    audit_in_tx(tx, row).await
}

/// Count and log a committed Logout All Devices.
pub fn note_logout_all_devices(group_pid: Option<Uuid>, user_pid: Uuid) {
    succeeded(AccountOpMetric::LogoutAllDevices);
    tracing::info!(
        event_type = AccountAuditEvent::LogoutAllDevices.as_str(),
        group_pid = ?group_pid,
        user_pid = %user_pid,
        outcome = "success",
        "signed out of all devices"
    );
}

/// Regroup (`POST /auth/accounts/regroup`): when the browser lost its group token, the request's
/// session leaves its group and the other members, unreachable without the token, are revoked
/// `account_group_abandoned`. `false` when the session is not a member of a live group.
///
/// # Errors
/// `MultiAccountDisabled`, `AccountGroupInSync`, or database errors.
pub async fn regroup(
    ctx: &AppContext,
    headers: &HeaderMap,
    audit: &AuditContext,
    session: &Session,
) -> Result<Gate<bool>, AppError> {
    const OP: AccountOpMetric = AccountOpMetric::Regroup;
    if !flags::is_enabled(&ctx.db, FLAG_KEY).await? {
        denied(OP, "multi_account_disabled");
        return Err(AppError::MultiAccountDisabled);
    }
    let Some((_, group)) = members::find_live_membership_of_session(&ctx.db, session.id).await?
    else {
        return Ok(Gate::Done(false));
    };
    if let Some(resp) =
        http_rate_limit::check_group_scope(ctx, group.pid, RateLimitScope::AccountGroupMutation)
            .await?
    {
        denied(OP, "rate_limited");
        return Ok(Gate::Limited(resp));
    }
    let settings = AppSettings::get(ctx)?;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);

    let tx = begin_locking_tx(&ctx.db).await?;
    lock_referenced_users_in_tx(&tx, &[session.user_id]).await?;
    if !flags::is_enabled_for_share_in_tx(&tx, FLAG_KEY).await? {
        denied(OP, "multi_account_disabled");
        return Err(AppError::MultiAccountDisabled);
    }
    let Some(locked) = groups::find_by_id_for_update_in_tx(&tx, group.id)
        .await?
        .filter(|g| g.expires_at > now())
    else {
        return Ok(Gate::Done(false));
    };
    if presented_hash(&presented).is_some_and(|h| locked.token_matches(h)) {
        denied(OP, "account_group_in_sync");
        tracing::info!("regroup with a valid account group token");
        return Err(AppError::AccountGroupInSync);
    }
    let all = members::list_for_group_for_update_in_tx(&tx, locked.id).await?;
    if !all.iter().any(|m| m.session_id == Some(session.id)) {
        return Ok(Gate::Done(false));
    }
    let mut revoked = Vec::new();
    for sid in all
        .iter()
        .filter_map(|m| m.session_id)
        .filter(|sid| *sid != session.id)
    {
        if user_sessions::revoke_if_valid_in_tx(
            &tx,
            sid,
            user_sessions::REASON_ACCOUNT_GROUP_ABANDONED,
        )
        .await?
        {
            revoked.push(sid);
        }
    }
    let group_pid = locked.pid;
    locked.delete_unverified_in_tx(&tx).await?;
    let mut row = audit.row(
        AccountAuditEvent::GroupDissolved,
        AccountAuditOutcome::Success,
    );
    row.reason = Some(REASON_REGROUP.to_string());
    row.actor_user_id = Some(session.user_id);
    row.actor_session_pid = Some(session.pid);
    row.group_pid = Some(group_pid);
    row.affected_count = Some(affected(all.len().saturating_sub(1)));
    audit_in_tx(&tx, row).await?;
    tx.commit().await?;
    publish_invalidations(ctx, &revoked);
    succeeded(OP);
    tracing::info!(
        event_type = AccountAuditEvent::GroupDissolved.as_str(),
        reason = REASON_REGROUP,
        group_pid = %group_pid,
        revoked = revoked.len(),
        outcome = "success",
        "account group regrouped"
    );
    Ok(Gate::Done(true))
}

// ---------------------------------------------------------------------------------------------
// List and bootstrap (ADR 3.5.4, 3.7)
// ---------------------------------------------------------------------------------------------

async fn active_entry<C: ConnectionTrait>(db: &C, user: User) -> Result<AccountEntry, AppError> {
    let privileged = is_privileged(db, &user).await?;
    Ok(AccountEntry {
        member_pid: None,
        user,
        active: true,
        state: MemberState::Active,
        reason: None,
        privileged,
        added_at: None,
        last_active_at: None,
    })
}

/// The accounts of this browser (`GET /auth/accounts`): active first, then `last_active_at`
/// descending. Read only: never adopts, mutates or clears cookies.
///
/// # Errors
/// `MultiAccountDisabled`, `AccountGroupChanged`, `Unauthorized`, or database errors.
pub async fn list(
    ctx: &AppContext,
    headers: &HeaderMap,
    ip: RemoteIP,
    request_session: Option<(Session, User)>,
) -> Result<Gate<Vec<AccountEntry>>, AppError> {
    const OP: AccountOpMetric = AccountOpMetric::List;
    if let Some(resp) = http_rate_limit::check_ip_scope(ctx, ip, RateLimitScope::AuthInitIp).await?
    {
        denied(OP, "rate_limited");
        return Ok(Gate::Limited(resp));
    }
    if !flags::is_enabled(&ctx.db, FLAG_KEY).await? {
        denied(OP, "multi_account_disabled");
        return Err(AppError::MultiAccountDisabled);
    }
    let settings = AppSettings::get(ctx)?;
    let status = resolve_group(
        &ctx.db,
        &settings.auth_session,
        headers,
        request_session.as_ref().map(|(s, _)| s),
    )
    .await?;
    let group = match status {
        GroupStatus::Valid(group) => group,
        GroupStatus::Stale { .. } => {
            denied(OP, "account_group_changed");
            tracing::debug!("account list with a stale account group token");
            return Err(AppError::AccountGroupChanged);
        }
        GroupStatus::None => {
            return match request_session {
                Some((_, user)) => Ok(Gate::Done(vec![active_entry(&ctx.db, user).await?])),
                None => {
                    denied(OP, "unauthorized");
                    Err(AppError::Unauthorized)
                }
            };
        }
    };
    let rows = members::Entity::find()
        .filter(members::Column::GroupId.eq(group.id))
        .all(&ctx.db)
        .await?;
    let user_ids: Vec<i64> = rows.iter().map(|m| m.user_id).collect();
    let session_ids: Vec<i64> = rows.iter().filter_map(|m| m.session_id).collect();
    let users_by_id: std::collections::HashMap<i64, User> = user_entity::Entity::find()
        .filter(user_entity::Column::Id.is_in(user_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let sessions_by_id: std::collections::HashMap<i64, Session> = session_entity::Entity::find()
        .filter(session_entity::Column::Id.is_in(session_ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    let request_ids = request_session.as_ref().map(|(s, u)| (s.id, u.id));
    let request_is_member =
        request_ids.is_some_and(|(sid, _)| rows.iter().any(|m| m.session_id == Some(sid)));
    let at = now();
    let mut entries = Vec::with_capacity(rows.len() + 1);
    for member in rows {
        let Some(user) = users_by_id.get(&member.user_id).cloned() else {
            continue;
        };
        // A2: a non-member active session of a member's user is shown once, as that member.
        let active = request_ids.is_some_and(|(sid, uid)| {
            member.session_id == Some(sid) || (!request_is_member && member.user_id == uid)
        });
        let privileged = is_privileged(&ctx.db, &user).await?;
        let facts = MemberFacts {
            is_request_session: active,
            account_status: user.account_status()?,
            session_valid: member
                .session_id
                .and_then(|sid| sessions_by_id.get(&sid))
                .is_some_and(|s| session_fully_valid(s, at)),
            locked: user.locked_until.is_some_and(|until| until > at),
            privileged,
        };
        let (state, reason) = member_state(&facts);
        entries.push(AccountEntry {
            member_pid: Some(member.pid),
            user,
            active,
            state,
            reason,
            privileged,
            added_at: Some(member.added_at),
            last_active_at: Some(member.last_active_at),
        });
    }
    if let Some((_, user)) = request_session {
        if !entries.iter().any(|e| e.active) {
            entries.push(active_entry(&ctx.db, user).await?);
        }
    }
    entries.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then_with(|| b.last_active_at.cmp(&a.last_active_at))
    });
    succeeded(OP);
    Ok(Gate::Done(entries))
}

/// `multi_account` block of `GET /auth/bootstrap` (ADR 3.7). `account_count` only with group
/// status `valid`; `out_of_sync` only when a group cookie is present but invalid and the session
/// is a member of a live group (the member lookup runs only in that case).
///
/// # Errors
/// Database errors.
pub async fn bootstrap_view(
    ctx: &AppContext,
    headers: &HeaderMap,
    session: Option<&Session>,
) -> Result<MultiAccountBootstrapView, AppError> {
    if !flags::is_enabled(&ctx.db, FLAG_KEY).await? {
        return Ok(MultiAccountBootstrapView::default());
    }
    let mut view = MultiAccountBootstrapView {
        enabled: true,
        ..Default::default()
    };
    let settings = AppSettings::get(ctx)?;
    let presented = cookies::read_group_cookie(headers, &settings.auth_session);
    if presented == PresentedGroupCookie::Absent {
        return Ok(view);
    }
    if let Some(hash) = presented_hash(&presented) {
        if let Some(group) = groups::find_live_by_token_hash(&ctx.db, hash).await? {
            let count = members::Entity::find()
                .filter(members::Column::GroupId.eq(group.id))
                .count(&ctx.db)
                .await?;
            view.account_count = Some(u8::try_from(count).unwrap_or(u8::MAX));
            return Ok(view);
        }
    }
    if let Some(session) = session {
        if members::find_live_membership_of_session(&ctx.db, session.id)
            .await?
            .is_some()
        {
            view.out_of_sync = Some(true);
        }
    }
    Ok(view)
}

// ---------------------------------------------------------------------------------------------
// Admin flag toggle (ADR 4.1)
// ---------------------------------------------------------------------------------------------

/// The `multi_account_enabled` flag as shown to admins.
#[derive(Debug, Clone, Copy)]
pub struct MultiAccountFlagSnapshot {
    pub enabled: bool,
    pub updated_at: Option<DateTime<FixedOffset>>,
}

impl MultiAccountFlagSnapshot {
    fn of(row: Option<&flag_entity::Model>) -> Self {
        Self {
            enabled: row.is_some_and(|r| r.enabled),
            updated_at: row.map(|r| r.updated_at),
        }
    }
}

fn require_verified_active_admin(actor: &Actor, email_verified: bool) -> Result<(), AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }
    if !email_verified {
        return Err(AppError::EmailNotVerified);
    }
    if !policies::can_manage_email_ownership_policies(actor, email_verified) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

/// Current flag value for the admin settings page.
///
/// # Errors
/// `Forbidden` and account status errors, or database errors.
pub async fn get_flag_settings(
    ctx: &AppContext,
    actor: &Actor,
    user: &User,
) -> Result<MultiAccountFlagSnapshot, AppError> {
    require_verified_active_admin(actor, user.email_verified_at.is_some())?;
    let row = flag_entity::Entity::find()
        .filter(flag_entity::Column::Key.eq(FLAG_KEY))
        .one(&ctx.db)
        .await?;
    Ok(MultiAccountFlagSnapshot::of(row.as_ref()))
}

/// Toggle `multi_account_enabled`: admin `users` row `FOR UPDATE` (token version re-checked),
/// then the flag row `FOR UPDATE` (inserted when missing). A change writes
/// `policy.multi_account_updated`; a no-op writes nothing.
///
/// # Errors
/// `Unauthorized`, `Forbidden` and account status errors, or database errors.
pub async fn update_flag(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    enabled: bool,
) -> Result<MultiAccountFlagSnapshot, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }
    let tx = begin_locking_tx(&ctx.db).await?;
    let actor_row = user_entity::Entity::find_by_id(actor.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if actor_row.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    let fresh_actor = actor_row.to_actor()?;
    require_verified_active_admin(&fresh_actor, actor_row.email_verified_at.is_some())?;

    let row = match flags::find_by_key_for_update_in_tx(&tx, FLAG_KEY).await? {
        Some(row) => row,
        None => {
            tx.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO system_feature_flags (key, enabled, description) \
                 VALUES ($1, FALSE, $2) ON CONFLICT (key) DO NOTHING",
                [FLAG_KEY.into(), FLAG_DESCRIPTION.into()],
            ))
            .await?;
            flags::find_by_key_for_update_in_tx(&tx, FLAG_KEY)
                .await?
                .ok_or_else(|| AppError::Internal("multi_account flag row missing".to_string()))?
        }
    };
    let old_value = row.enabled;
    let changed = old_value != enabled;
    let row = if changed {
        let at = identity::db_now(&tx).await?;
        let updated = row
            .set_enabled_in_tx(&tx, enabled, fresh_actor.id, at)
            .await?;
        AdminAuditLog::record_in_tx(
            &tx,
            fresh_actor.id,
            MULTI_ACCOUNT_POLICY_TARGET_PID,
            AuditPayload::PolicyMultiAccountUpdated {
                old_value,
                new_value: enabled,
            },
        )
        .await?;
        updated
    } else {
        row
    };
    tx.commit().await?;
    if changed {
        tracing::info!(
            actor_pid = %actor.pid,
            old_value,
            new_value = enabled,
            "multi_account_flag_updated"
        );
        realtime::publish(
            ctx,
            RealtimeModule::AuditLogs,
            "admin:settings",
            EventAudience::AdminOnly,
        );
        realtime::notify_audit_logged(ctx);
    }
    Ok(MultiAccountFlagSnapshot::of(Some(&row)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn facts() -> MemberFacts {
        MemberFacts {
            is_request_session: false,
            account_status: AccountStatus::Active,
            session_valid: true,
            locked: false,
            privileged: false,
        }
    }

    #[test]
    fn member_state_active_wins_over_everything() {
        let f = MemberFacts {
            is_request_session: true,
            account_status: AccountStatus::Suspended,
            session_valid: false,
            locked: true,
            privileged: true,
        };
        assert_eq!(member_state(&f), (MemberState::Active, None));
    }

    #[test]
    fn member_state_unavailable_for_suspended_and_deactivated() {
        let mut f = facts();
        f.account_status = AccountStatus::Suspended;
        f.session_valid = false;
        assert_eq!(
            member_state(&f),
            (MemberState::Unavailable, Some("suspended"))
        );
        f.account_status = AccountStatus::Deactivated;
        assert_eq!(
            member_state(&f),
            (MemberState::Unavailable, Some("deactivated"))
        );
    }

    #[test]
    fn member_state_session_ended_before_locked_and_privileged() {
        let mut f = facts();
        f.session_valid = false;
        f.locked = true;
        f.privileged = true;
        assert_eq!(
            member_state(&f),
            (MemberState::ReauthRequired, Some("session_ended"))
        );
    }

    #[test]
    fn member_state_locked_before_privileged() {
        let mut f = facts();
        f.locked = true;
        f.privileged = true;
        assert_eq!(
            member_state(&f),
            (MemberState::ReauthRequired, Some("locked"))
        );
    }

    #[test]
    fn member_state_privileged_requires_reauth() {
        let mut f = facts();
        f.privileged = true;
        assert_eq!(
            member_state(&f),
            (MemberState::ReauthRequired, Some("privileged"))
        );
    }

    #[test]
    fn member_state_ready_otherwise() {
        assert_eq!(member_state(&facts()), (MemberState::Ready, None));
        assert_eq!(MemberState::Ready.as_str(), "ready");
        assert_eq!(MemberState::ReauthRequired.as_str(), "reauth_required");
        assert_eq!(MemberState::Unavailable.as_str(), "unavailable");
        assert_eq!(MemberState::Active.as_str(), "active");
    }

    /// A4, D3: only a passkey without user verification and a Google sign-in without a fresh
    /// `auth_time` are below step-up strength.
    #[test]
    fn auth_strength_step_up_rule() {
        for strength in [
            AuthStrength::Password,
            AuthStrength::PasswordMfa,
            AuthStrength::GoogleMfa,
            AuthStrength::PasskeyUv,
            AuthStrength::GoogleFresh,
        ] {
            assert!(strength.is_step_up_strength(), "{strength:?}");
        }
        assert!(!AuthStrength::PasskeyNoUv.is_step_up_strength());
        assert!(!AuthStrength::GoogleLogin.is_step_up_strength());
    }

    /// MA-T15-05 (unit part): unknown intents are a field error on `intent`.
    #[test]
    fn auth_intent_parse() {
        assert_eq!(AuthIntent::parse(None).unwrap(), AuthIntent::Login);
        assert_eq!(AuthIntent::parse(Some("login")).unwrap(), AuthIntent::Login);
        assert_eq!(
            AuthIntent::parse(Some("add_account")).unwrap(),
            AuthIntent::AddAccount
        );
        let err = AuthIntent::parse(Some("switch")).unwrap_err();
        assert_eq!(err.code(), "validation_failed");
        match err {
            AppError::ValidationFailed(value) => {
                assert_eq!(value["intent"][0]["code"], "invalid_auth_intent");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn legacy_placement_reads_no_flag_and_no_group() {
        let p = SessionPlacement::legacy(Some("abc"));
        assert_eq!(p.intent(), AuthIntent::Login);
        assert!(p.flag.is_none());
        assert!(p.reauth_target().is_none());
        assert!(!p.has_valid_context());
        assert_eq!(p.replaced_hash.as_deref(), Some("abc"));
    }

    #[test]
    fn remaining_seconds_is_at_least_one() {
        let at = now();
        assert_eq!(remaining_seconds(at, at), 1);
        assert_eq!(
            remaining_seconds(at + chrono::Duration::seconds(90), at),
            90
        );
        assert_eq!(remaining_seconds(at - chrono::Duration::seconds(90), at), 1);
    }
}
