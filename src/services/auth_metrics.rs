//! Lock-free in-process Prometheus authentication observability metrics exported on `GET /_metrics`.
//!
//! All label dimensions use small closed enumerations so cardinality is strictly bounded and no PII
//! or authentication secrets can ever be exposed.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use axum::http::HeaderMap;

use crate::http_metrics::DURATION_BOUNDS_SECS;

const HISTOGRAM_BUCKETS: usize = DURATION_BOUNDS_SECS.len() + 1; // 11 finite bounds + +Inf

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootstrapMetricOutcome {
    Authenticated = 0,
    Guest = 1,
    Error = 2,
}

impl BootstrapMetricOutcome {
    pub const ALL: [(&'static str, usize); 3] = [
        ("authenticated", Self::Authenticated as usize),
        ("guest", Self::Guest as usize),
        ("error", Self::Error as usize),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginMetricOutcome {
    Authenticated = 0,
    MfaRequired = 1,
    InvalidCredentials = 2,
    Locked = 3,
    RateLimited = 4,
    Error = 5,
}

impl LoginMetricOutcome {
    pub const ALL: [(&'static str, usize); 6] = [
        ("authenticated", Self::Authenticated as usize),
        ("mfa_required", Self::MfaRequired as usize),
        ("invalid_credentials", Self::InvalidCredentials as usize),
        ("locked", Self::Locked as usize),
        ("rate_limited", Self::RateLimited as usize),
        ("error", Self::Error as usize),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsrfFailureReason {
    Origin = 0,
    MissingHeader = 1,
    MissingCookie = 2,
    Malformed = 3,
    Expired = 4,
    InvalidMac = 5,
    Mismatch = 6,
    SessionBinding = 7,
}

impl CsrfFailureReason {
    pub const ALL: [(&'static str, usize); 8] = [
        ("origin", Self::Origin as usize),
        ("missing_header", Self::MissingHeader as usize),
        ("missing_cookie", Self::MissingCookie as usize),
        ("malformed", Self::Malformed as usize),
        ("expired", Self::Expired as usize),
        ("invalid_mac", Self::InvalidMac as usize),
        ("mismatch", Self::Mismatch as usize),
        ("session_binding", Self::SessionBinding as usize),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryEndpointMetric {
    Bootstrap = 0,
    Csrf = 1,
    Me = 2,
}

impl RetryEndpointMetric {
    pub const ALL: [(&'static str, usize); 3] = [
        ("bootstrap", Self::Bootstrap as usize),
        ("csrf", Self::Csrf as usize),
        ("me", Self::Me as usize),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRecoveryOutcome {
    Matched = 0,
    Unmatched = 1,
    Unauthenticated = 2,
    Error = 3,
}

impl SessionRecoveryOutcome {
    pub const ALL: [(&'static str, usize); 4] = [
        ("matched", Self::Matched as usize),
        ("unmatched", Self::Unmatched as usize),
        ("unauthenticated", Self::Unauthenticated as usize),
        ("error", Self::Error as usize),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthRateLimitScopeMetric {
    AuthInitIp = 0,
    AuthIp = 1,
    AuthRegisterIp = 2,
    AuthForgotPasswordIp = 3,
    AuthTokenIp = 4,
    AuthLoginEmail = 5,
    AuthRegisterEmail = 6,
    AuthResendVerificationEmail = 7,
    AuthForgotPasswordEmail = 8,
    SensitiveAccount = 9,
    OauthStartIp = 10,
    OauthCallbackIp = 11,
    StepUpIp = 12,
    Other = 13,
}

impl AuthRateLimitScopeMetric {
    pub const ALL: [(&'static str, usize); 14] = [
        ("auth_init_ip", Self::AuthInitIp as usize),
        ("auth_ip", Self::AuthIp as usize),
        ("auth_register_ip", Self::AuthRegisterIp as usize),
        (
            "auth_forgot_password_ip",
            Self::AuthForgotPasswordIp as usize,
        ),
        ("auth_token_ip", Self::AuthTokenIp as usize),
        ("auth_login_email", Self::AuthLoginEmail as usize),
        ("auth_register_email", Self::AuthRegisterEmail as usize),
        (
            "auth_resend_verification_email",
            Self::AuthResendVerificationEmail as usize,
        ),
        (
            "auth_forgot_password_email",
            Self::AuthForgotPasswordEmail as usize,
        ),
        ("sensitive_account", Self::SensitiveAccount as usize),
        ("oauth_start_ip", Self::OauthStartIp as usize),
        ("oauth_callback_ip", Self::OauthCallbackIp as usize),
        ("step_up_ip", Self::StepUpIp as usize),
        ("other", Self::Other as usize),
    ];

    #[must_use]
    pub fn from_scope_label(label: &str) -> Self {
        match label {
            "auth_init_ip" => Self::AuthInitIp,
            "auth_ip" => Self::AuthIp,
            "auth_register_ip" => Self::AuthRegisterIp,
            "auth_forgot_password_ip" => Self::AuthForgotPasswordIp,
            "auth_token_ip" => Self::AuthTokenIp,
            "auth_login_email" => Self::AuthLoginEmail,
            "auth_register_email" => Self::AuthRegisterEmail,
            "auth_resend_verification_email" => Self::AuthResendVerificationEmail,
            "auth_forgot_password_email" => Self::AuthForgotPasswordEmail,
            "sensitive_account" => Self::SensitiveAccount,
            "oauth_start_ip" => Self::OauthStartIp,
            "oauth_callback_ip" => Self::OauthCallbackIp,
            "step_up_ip" => Self::StepUpIp,
            _ => Self::Other,
        }
    }
}

static BOOTSTRAP_OUTCOMES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static BOOTSTRAP_BUCKETS: [AtomicU64; HISTOGRAM_BUCKETS] =
    [const { AtomicU64::new(0) }; HISTOGRAM_BUCKETS];
static BOOTSTRAP_MICROS_SUM: AtomicU64 = AtomicU64::new(0);

static LOGIN_OUTCOMES: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
static LOGIN_BUCKETS: [AtomicU64; HISTOGRAM_BUCKETS] =
    [const { AtomicU64::new(0) }; HISTOGRAM_BUCKETS];
static LOGIN_MICROS_SUM: AtomicU64 = AtomicU64::new(0);

static CSRF_INIT_FAILURES: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static AUTH_RETRIES: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static SESSION_RECOVERIES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static AUTH_RATE_LIMITED: [AtomicU64; 14] = [const { AtomicU64::new(0) }; 14];

fn record_histogram(
    buckets: &[AtomicU64; HISTOGRAM_BUCKETS],
    micros_sum: &AtomicU64,
    elapsed: Duration,
) {
    let secs = elapsed.as_secs_f64();
    let idx = DURATION_BOUNDS_SECS
        .iter()
        .position(|&bound| secs <= bound)
        .unwrap_or(DURATION_BOUNDS_SECS.len());
    buckets[idx].fetch_add(1, Ordering::Relaxed);
    let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
    micros_sum.fetch_add(micros, Ordering::Relaxed);
}

#[allow(clippy::cast_precision_loss)]
fn histogram_snapshot(
    buckets: &[AtomicU64; HISTOGRAM_BUCKETS],
    micros_sum: &AtomicU64,
) -> HistogramSnapshot {
    let mut cumulative_buckets = [0u64; 11];
    let mut running = 0u64;
    for (idx, dst) in cumulative_buckets.iter_mut().enumerate() {
        running = running.saturating_add(buckets[idx].load(Ordering::Relaxed));
        *dst = running;
    }
    let inf = buckets[11].load(Ordering::Relaxed);
    let total_count = running.saturating_add(inf);
    let duration_sum_seconds = micros_sum.load(Ordering::Relaxed) as f64 / 1_000_000.0;
    HistogramSnapshot {
        cumulative_buckets,
        total_count,
        duration_sum_seconds,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistogramSnapshot {
    pub cumulative_buckets: [u64; 11],
    pub total_count: u64,
    pub duration_sum_seconds: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuthMetricsSnapshot {
    pub bootstrap_outcomes: [u64; 3],
    pub bootstrap_duration: HistogramSnapshot,
    pub login_outcomes: [u64; 6],
    pub login_duration: HistogramSnapshot,
    pub csrf_failures: [u64; 8],
    pub retry_counts: [u64; 3],
    pub session_recoveries: [u64; 4],
    pub rate_limited: [u64; 14],
}

pub fn record_bootstrap(elapsed: Duration, outcome: BootstrapMetricOutcome) {
    BOOTSTRAP_OUTCOMES[outcome as usize].fetch_add(1, Ordering::Relaxed);
    record_histogram(&BOOTSTRAP_BUCKETS, &BOOTSTRAP_MICROS_SUM, elapsed);
}

pub fn record_login(elapsed: Duration, outcome: LoginMetricOutcome) {
    LOGIN_OUTCOMES[outcome as usize].fetch_add(1, Ordering::Relaxed);
    record_histogram(&LOGIN_BUCKETS, &LOGIN_MICROS_SUM, elapsed);
}

pub fn record_csrf_failure(reason: CsrfFailureReason) {
    CSRF_INIT_FAILURES[reason as usize].fetch_add(1, Ordering::Relaxed);
}

pub fn record_retry(endpoint: RetryEndpointMetric) {
    AUTH_RETRIES[endpoint as usize].fetch_add(1, Ordering::Relaxed);
}

pub fn record_session_recovery(outcome: SessionRecoveryOutcome) {
    SESSION_RECOVERIES[outcome as usize].fetch_add(1, Ordering::Relaxed);
}

pub fn record_rate_limited_scope(scope_label: &str) {
    let idx = AuthRateLimitScopeMetric::from_scope_label(scope_label) as usize;
    AUTH_RATE_LIMITED[idx].fetch_add(1, Ordering::Relaxed);
}

/// Inspect `X-Auth-Attempt` header (`>= 2`) without logging header contents or accepting unbounded values.
#[must_use]
pub fn is_retry_attempt_header(headers: &HeaderMap) -> bool {
    headers
        .get("x-auth-attempt")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u8>().ok())
        .is_some_and(|n| (2..=10).contains(&n))
}

#[must_use]
pub fn snapshot() -> AuthMetricsSnapshot {
    AuthMetricsSnapshot {
        bootstrap_outcomes: std::array::from_fn(|i| BOOTSTRAP_OUTCOMES[i].load(Ordering::Relaxed)),
        bootstrap_duration: histogram_snapshot(&BOOTSTRAP_BUCKETS, &BOOTSTRAP_MICROS_SUM),
        login_outcomes: std::array::from_fn(|i| LOGIN_OUTCOMES[i].load(Ordering::Relaxed)),
        login_duration: histogram_snapshot(&LOGIN_BUCKETS, &LOGIN_MICROS_SUM),
        csrf_failures: std::array::from_fn(|i| CSRF_INIT_FAILURES[i].load(Ordering::Relaxed)),
        retry_counts: std::array::from_fn(|i| AUTH_RETRIES[i].load(Ordering::Relaxed)),
        session_recoveries: std::array::from_fn(|i| SESSION_RECOVERIES[i].load(Ordering::Relaxed)),
        rate_limited: std::array::from_fn(|i| AUTH_RATE_LIMITED[i].load(Ordering::Relaxed)),
    }
}
