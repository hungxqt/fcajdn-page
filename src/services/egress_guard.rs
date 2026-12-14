//! Strict outbound SSRF egress guard (`P3-F03`).
//!
//! Enforces HTTPS port-443 allowlisting (`discord.com`, `discordapp.com`, `hooks.slack.com`,
//! `api.telegram.org`), path regex equivalence, async pre-connect DNS resolution, private/IMDS/
//! loopback/ULA IP rejection (including IPv4-mapped IPv6), DNS-pinned `reqwest` clients
//! (`resolve_to_addrs`), disabled redirects (`Policy::none()`), bounded `4 KiB` response reads,
//! and secret/URL redaction before logging or persistence.

use std::{
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use reqwest::{redirect::Policy, Client, Response, Url};
use tokio::net::lookup_host;

/// Hard cap on provider response bytes read into memory (`4 KiB`).
pub const MAX_RESPONSE_BODY_BYTES: usize = 4 * 1024;

/// Maximum sanitized error summary length stored in `chatops_deliveries.error_summary`.
pub const MAX_ERROR_SUMMARY_CHARS: usize = 240;

const REDACTED_MARKER: &str = "[REDACTED]";

/// Supported ChatOps egress providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EgressProvider {
    Discord,
    Slack,
    Telegram,
}

impl EgressProvider {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discord => "discord",
            Self::Slack => "slack",
            Self::Telegram => "telegram",
        }
    }
}

/// Safe, secret-free error returned when validating or executing outbound ChatOps egress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgressGuardError {
    pub code: &'static str,
    pub message: &'static str,
}

impl EgressGuardError {
    #[must_use]
    pub const fn blocked(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }
}

impl fmt::Display for EgressGuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EgressGuardError {}

/// Process-local HTTP target override stored solely in `ctx.shared_store` by integration tests.
/// Production code and HTTP/YAML inputs never construct or set this type.
#[doc(hidden)]
#[derive(Clone)]
pub struct ChatopsTestEndpointOverride {
    pub base_url: Url,
}

/// Outcome of a bounded outbound HTTP POST to a ChatOps provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EgressDispatchOutcome {
    pub http_status: u16,
    pub retry_after_seconds: Option<u64>,
    pub body_snippet: String,
}

/// Returns `true` iff `ip` is globally routable on the public internet and safe for outbound
/// organizer webhook delivery (rejects loopback, RFC1918/Docker bridges, CGNAT, link-local / IMDS
/// `169.254.169.254`, multicast, reserved, ULA, documentation, NAT64, and IPv4-mapped non-global).
#[must_use]
pub fn is_globally_routable_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_globally_routable_ipv4(v4),
        IpAddr::V6(v6) => is_globally_routable_ipv6(v6),
    }
}

#[must_use]
fn is_globally_routable_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    // 0.0.0.0/8 ("this network")
    if o[0] == 0 {
        return false;
    }
    // 10.0.0.0/8 (RFC1918)
    if o[0] == 10 {
        return false;
    }
    // 100.64.0.0/10 (CGNAT / shared address space)
    if o[0] == 100 && (o[1] >= 64 && o[1] <= 127) {
        return false;
    }
    // 127.0.0.0/8 (loopback)
    if o[0] == 127 {
        return false;
    }
    // 169.254.0.0/16 (link-local & cloud IMDS 169.254.169.254)
    if o[0] == 169 && o[1] == 254 {
        return false;
    }
    // 172.16.0.0/12 (RFC1918 & default Docker bridge subnets 172.17.0.0/16 etc.)
    if o[0] == 172 && (o[1] >= 16 && o[1] <= 31) {
        return false;
    }
    // 192.0.0.0/24 (IETF protocol assignments)
    if o[0] == 192 && o[1] == 0 && o[2] == 0 {
        return false;
    }
    // 192.0.2.0/24 (TEST-NET-1)
    if o[0] == 192 && o[1] == 0 && o[2] == 2 {
        return false;
    }
    // 192.88.99.0/24 (deprecated 6to4 relay anycast)
    if o[0] == 192 && o[1] == 88 && o[2] == 99 {
        return false;
    }
    // 192.168.0.0/16 (RFC1918)
    if o[0] == 192 && o[1] == 168 {
        return false;
    }
    // 198.18.0.0/15 (network interconnect benchmarking)
    if o[0] == 198 && (o[1] == 18 || o[1] == 19) {
        return false;
    }
    // 198.51.100.0/24 (TEST-NET-2)
    if o[0] == 198 && o[1] == 51 && o[2] == 100 {
        return false;
    }
    // 203.0.113.0/24 (TEST-NET-3)
    if o[0] == 203 && o[1] == 0 && o[2] == 113 {
        return false;
    }
    // 224.0.0.0/4 (multicast) and 240.0.0.0/4 (reserved + 255.255.255.255 broadcast)
    if o[0] >= 224 {
        return false;
    }
    true
}

#[must_use]
fn is_globally_routable_ipv6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    // Handle ::ffff:0:0/96 (IPv4-mapped IPv6) by checking the embedded IPv4 address.
    if s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0xffff {
        let embedded = Ipv4Addr::new(
            (s[6] >> 8) as u8,
            (s[6] & 0xff) as u8,
            (s[7] >> 8) as u8,
            (s[7] & 0xff) as u8,
        );
        return is_globally_routable_ipv4(embedded);
    }
    // Deprecated ::/96 IPv4-compatible space (includes ::/128 unspecified and ::1/128 loopback).
    if s[0] == 0 && s[1] == 0 && s[2] == 0 && s[3] == 0 && s[4] == 0 && s[5] == 0 {
        return false;
    }
    // ff00::/8 multicast
    if (s[0] & 0xff00) == 0xff00 {
        return false;
    }
    // fc00::/7 unique local addresses (ULA)
    if (s[0] & 0xfe00) == 0xfc00 {
        return false;
    }
    // fe80::/10 link-local
    if (s[0] & 0xffc0) == 0xfe80 {
        return false;
    }
    // fec0::/10 deprecated site-local
    if (s[0] & 0xffc0) == 0xfec0 {
        return false;
    }
    // 2001:db8::/32 documentation
    if s[0] == 0x2001 && s[1] == 0x0db8 {
        return false;
    }
    // 64:ff9b::/32 NAT64 IPv4-translation prefixes (can embed internal IPv4 endpoints)
    if s[0] == 0x0064 && s[1] == 0xff9b {
        return false;
    }
    // Teredo 2001::/32 and 6to4 2002::/16 tunneling prefixes could encapsulate private IPv4.
    if (s[0] == 0x2001 && s[1] == 0x0000) || s[0] == 0x2002 {
        return false;
    }
    // 100::/64 discard-only block
    if s[0] == 0x0100 && s[1] == 0 && s[2] == 0 && s[3] == 0 {
        return false;
    }
    true
}

/// Validate that resolved socket addresses exist and every address is globally routable.
///
/// # Errors
/// Returns [`EgressGuardError`] when DNS returned no addresses or any address is non-routable.
pub fn validate_resolved_addrs(addrs: &[SocketAddr]) -> Result<Vec<SocketAddr>, EgressGuardError> {
    if addrs.is_empty() {
        return Err(EgressGuardError::blocked(
            "dns_error",
            "Provider hostname resolved to zero addresses",
        ));
    }
    for addr in addrs {
        if !is_globally_routable_ip(addr.ip()) {
            return Err(EgressGuardError::blocked(
                "egress_blocked",
                "Provider hostname resolved to a disallowed private, loopback, or metadata IP",
            ));
        }
    }
    Ok(addrs.to_vec())
}

/// Validate a Telegram Bot API token (`^[0-9]{6,15}:[A-Za-z0-9_-]{25,64}$`) without echoing it.
///
/// # Errors
/// Returns [`EgressGuardError`] if the token format is invalid.
pub fn validate_telegram_bot_token(raw_token: &str) -> Result<String, EgressGuardError> {
    let token = raw_token.trim();
    if token.is_empty()
        || token
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Telegram bot token contains invalid whitespace",
        ));
    }
    if !is_valid_telegram_token_part(token) {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Telegram bot token must match <6..15 digits>:<25..64 base64url chars>",
        ));
    }
    Ok(token.to_string())
}

/// Construct the canonical Telegram `sendMessage` HTTPS endpoint from a validated bot token.
///
/// # Errors
/// Returns [`EgressGuardError`] if the token fails strict syntax validation.
pub fn build_telegram_send_url(raw_token: &str) -> Result<Url, EgressGuardError> {
    let token = validate_telegram_bot_token(raw_token)?;
    let url_str = format!("https://api.telegram.org/bot{token}/sendMessage");
    validate_provider_url(EgressProvider::Telegram, &url_str)
}

/// Strictly validate a webhook/API URL for `provider` (HTTPS, port 443, no userinfo, no IP
/// literals, strict host + path allowlist, no queries or traversal). Returns the normalized `Url`.
///
/// # Errors
/// Returns [`EgressGuardError`] without revealing secret path components.
pub fn validate_provider_url(
    provider: EgressProvider,
    raw_url: &str,
) -> Result<Url, EgressGuardError> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b.is_ascii_control() || b == b'\\' || b == b' ')
    {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Webhook URL is empty or contains disallowed characters",
        ));
    }

    let url = Url::parse(trimmed).map_err(|_| {
        EgressGuardError::blocked("egress_blocked", "Webhook URL could not be parsed")
    })?;

    if url.scheme() != "https" {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Only HTTPS provider URLs are permitted",
        ));
    }

    if url.port_or_known_default() != Some(443) || matches!(url.port(), Some(port) if port != 443) {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Only HTTPS port 443 is permitted",
        ));
    }

    // Check both parsed userinfo and raw authority `@` so `https://@discord.com/...` is blocked.
    let authority = trimmed
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""))
        .unwrap_or("");
    if !url.username().is_empty() || url.password().is_some() || authority.contains('@') {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "URLs containing userinfo credentials are not permitted",
        ));
    }

    if url.query().is_some() || url.fragment().is_some() {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Query strings and URL fragments are not permitted",
        ));
    }

    let Some(raw_host) = url.host_str() else {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Webhook URL must contain a valid hostname",
        ));
    };
    if raw_host.starts_with('[')
        || raw_host.parse::<Ipv4Addr>().is_ok()
        || raw_host.parse::<Ipv6Addr>().is_ok()
    {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Raw IP literals are not permitted in provider URLs",
        ));
    }
    let domain = raw_host;
    if domain.ends_with('.') {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Provider hostname must not use a trailing dot",
        ));
    }
    let host_lower = domain.to_ascii_lowercase();
    let path = url.path();
    if path.contains("..") || path.contains('%') || path.contains("//") {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Webhook path contains disallowed traversal or encoded characters",
        ));
    }

    let valid_target = match provider {
        EgressProvider::Discord => {
            matches!(host_lower.as_str(), "discord.com" | "discordapp.com")
                && is_valid_discord_path(path)
        }
        EgressProvider::Slack => host_lower == "hooks.slack.com" && is_valid_slack_path(path),
        EgressProvider::Telegram => {
            host_lower == "api.telegram.org" && is_valid_telegram_path(path)
        }
    };
    if !valid_target {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Destination host or path does not match the allowed provider format",
        ));
    }

    let canonical = format!("https://{host_lower}{path}");
    Url::parse(&canonical).map_err(|_| {
        EgressGuardError::blocked("egress_blocked", "Normalized provider URL failed parsing")
    })
}

fn is_valid_discord_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/api/webhooks/") else {
        return false;
    };
    let Some((webhook_id, token)) = rest.split_once('/') else {
        return false;
    };
    if token.contains('/') {
        return false;
    }
    (17..=22).contains(&webhook_id.len())
        && webhook_id.bytes().all(|b| b.is_ascii_digit())
        && (30..=128).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn is_valid_slack_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/services/") else {
        return false;
    };
    let mut parts = rest.split('/');
    let (Some(t), Some(b), Some(secret), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    (8..=20).contains(&t.len())
        && t.bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && (8..=20).contains(&b.len())
        && b.bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && (20..=64).contains(&secret.len())
        && secret.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn is_valid_telegram_token_part(token: &str) -> bool {
    let Some((bot_id, secret)) = token.split_once(':') else {
        return false;
    };
    if secret.contains(':') {
        return false;
    }
    (6..=15).contains(&bot_id.len())
        && bot_id.bytes().all(|b| b.is_ascii_digit())
        && (25..=64).contains(&secret.len())
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn is_valid_telegram_path(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/bot") else {
        return false;
    };
    let Some(token) = rest.strip_suffix("/sendMessage") else {
        return false;
    };
    is_valid_telegram_token_part(token)
}

/// Resolve `(host, 443)` via OS DNS, reject any non-public address, and build a DNS-pinned
/// `reqwest::Client` (`Policy::none()`, HTTPS-only, `no_proxy`, strict connect/total timeouts).
///
/// # Errors
/// Returns [`EgressGuardError`] on host validation failure, DNS failure, disallowed IP, or client error.
pub async fn build_pinned_client_for_url(
    url: &Url,
    connect_timeout: Duration,
    request_timeout: Duration,
) -> Result<Client, EgressGuardError> {
    let host = url.host_str().ok_or_else(|| {
        EgressGuardError::blocked("egress_blocked", "Missing host on validated provider URL")
    })?;
    let port = url.port_or_known_default().unwrap_or(443);
    if port != 443 || url.scheme() != "https" {
        return Err(EgressGuardError::blocked(
            "egress_blocked",
            "Only HTTPS port 443 is permitted",
        ));
    }

    let resolved: Vec<SocketAddr> = lookup_host((host, port))
        .await
        .map_err(|_| {
            EgressGuardError::blocked("dns_error", "DNS resolution failed for provider host")
        })?
        .collect();
    let pinned_addrs = validate_resolved_addrs(&resolved)?;

    Client::builder()
        .resolve_to_addrs(host, &pinned_addrs)
        .redirect(Policy::none())
        .https_only(true)
        .no_proxy()
        .connect_timeout(connect_timeout)
        .timeout(request_timeout)
        .build()
        .map_err(|_| {
            EgressGuardError::blocked("client_init_error", "Failed to initialize HTTP client")
        })
}

/// Execute a validated outbound JSON POST against `provider` with strict SSRF pinning.
///
/// When `test_override` is `Some` (provided strictly via in-process test `shared_store`), the
/// request preserves path/payload while routing to the test listener without redirects, proxies,
/// or unbounded response reads.
///
/// # Errors
/// Returns `(error_code, redacted_summary)` without ever exposing webhook URLs or bot tokens.
pub async fn dispatch_json(
    provider: EgressProvider,
    secret_url_or_token: &str,
    payload: &serde_json::Value,
    connect_timeout: Duration,
    request_timeout: Duration,
    test_override: Option<&ChatopsTestEndpointOverride>,
) -> Result<EgressDispatchOutcome, (String, String)> {
    let validated_url = match provider {
        EgressProvider::Telegram => build_telegram_send_url(secret_url_or_token),
        EgressProvider::Discord | EgressProvider::Slack => {
            validate_provider_url(provider, secret_url_or_token)
        }
    }
    .map_err(|err| (err.code.to_string(), err.message.to_string()))?;

    let extra_secret = secret_url_or_token.trim();

    let (client, target_url) = if let Some(mock) = test_override {
        let mut rewritten = mock.base_url.clone();
        rewritten.set_path(validated_url.path());
        let client = Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(connect_timeout)
            .timeout(request_timeout)
            .build()
            .map_err(|_| {
                (
                    "client_init_error".to_string(),
                    "Failed to initialize test HTTP client".to_string(),
                )
            })?;
        (client, rewritten)
    } else {
        let client = build_pinned_client_for_url(&validated_url, connect_timeout, request_timeout)
            .await
            .map_err(|err| (err.code.to_string(), err.message.to_string()))?;
        (client, validated_url)
    };

    let mut response = client
        .post(target_url)
        .header(reqwest::header::USER_AGENT, "EventHub-ChatOps/1.0")
        .json(payload)
        .send()
        .await
        .map_err(|err| sanitize_reqwest_error(&err, extra_secret))?;

    let status = response.status();
    if status.is_redirection() {
        return Err((
            "redirect_blocked".to_string(),
            format!("HTTP {} redirect blocked by egress guard", status.as_u16()),
        ));
    }

    let retry_after_seconds = parse_retry_after_header(response.headers());
    let body_snippet = read_bounded_body(&mut response, extra_secret).await;

    Ok(EgressDispatchOutcome {
        http_status: status.as_u16(),
        retry_after_seconds,
        body_snippet,
    })
}

/// Read at most [`MAX_RESPONSE_BODY_BYTES`] (`4 KiB`) from `response` and redact any URLs/tokens.
pub async fn read_bounded_body(response: &mut Response, extra_secret: &str) -> String {
    let mut collected = Vec::with_capacity(512);
    while collected.len() < MAX_RESPONSE_BODY_BYTES {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let remaining = MAX_RESPONSE_BODY_BYTES.saturating_sub(collected.len());
                let take = chunk.len().min(remaining);
                collected.extend_from_slice(&chunk[..take]);
                if collected.len() >= MAX_RESPONSE_BODY_BYTES {
                    break;
                }
            }
            Ok(None) | Err(_) => break,
        }
    }
    let lossy = String::from_utf8_lossy(&collected);
    redact_sensitive_substrings(&lossy, &[extra_secret])
}

#[must_use]
fn parse_retry_after_header(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    let raw = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    let trimmed = raw.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(secs);
    }
    None
}

/// Classify a `reqwest::Error` into `(error_code, redacted_summary)` without ever formatting
/// `err.to_string()` directly into logs or database columns (since `reqwest::Error` embeds URLs).
#[must_use]
pub fn sanitize_reqwest_error(err: &reqwest::Error, extra_secret: &str) -> (String, String) {
    let code = if err.is_timeout() {
        "timeout"
    } else if err.is_redirect() {
        "redirect_blocked"
    } else if err.is_connect() {
        "connect_error"
    } else if err.is_request() {
        "request_error"
    } else if err.is_body() || err.is_decode() {
        "response_error"
    } else {
        "transport_error"
    };
    let summary = match code {
        "timeout" => "Provider request timed out",
        "redirect_blocked" => "Provider redirect blocked by egress guard",
        "connect_error" => "TLS or TCP connection to provider failed",
        "request_error" => "Outbound provider request could not be completed",
        "response_error" => "Provider response stream failed",
        _ => "Outbound provider transport failed",
    };
    (
        code.to_string(),
        redact_sensitive_substrings(summary, &[extra_secret]),
    )
}

/// Scrub webhook URLs, Telegram `/bot<token>/` substrings, explicit secrets, and control chars,
/// returning a bounded `<= 240` character diagnostic string.
#[must_use]
pub fn redact_sensitive_substrings(input: &str, extra_secrets: &[&str]) -> String {
    let mut sanitized = input.to_string();
    for secret in extra_secrets {
        let trimmed = secret.trim();
        if trimmed.len() >= 4 {
            sanitized = sanitized.replace(trimmed, REDACTED_MARKER);
        }
    }

    // Scrub URLs and Telegram `/bot<id>:<secret>` substrings even if echoed differently by upstream.
    for prefix in [
        "https://",
        "http://",
        "/api/webhooks/",
        "/services/",
        "/bot",
        "bot",
    ] {
        sanitized = scrub_prefixed_tokens(&sanitized, prefix);
    }

    let cleaned: String = sanitized
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    truncate_chars(cleaned.trim(), MAX_ERROR_SUMMARY_CHARS)
}

fn scrub_prefixed_tokens(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx..];
        let should_scrub = if prefix == "bot" {
            let candidate = after.strip_prefix("bot").unwrap_or("");
            candidate
                .split(['/', ' ', '"', '\'', ',', ';', ')', '>', '\n', '\r', '\t'])
                .next()
                .is_some_and(|tok| tok.contains(':') && tok.len() >= 12)
        } else {
            true
        };
        if !should_scrub {
            out.push_str(prefix);
            rest = &after[prefix.len()..];
            continue;
        }
        let end = after
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ',' | ';')
            })
            .unwrap_or(after.len());
        out.push_str(REDACTED_MARKER);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    for (count, (idx, _)) in s.char_indices().enumerate() {
        if count == max_chars {
            return s[..idx].to_string();
        }
    }
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    const VALID_DISCORD: &str =
        "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD";
    const VALID_DISCORDAPP: &str =
        "https://discordapp.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD";
    const VALID_SLACK: &str =
        "https://hooks.slack.com/services/T01234567/B89ABCDEF/secretTokenValue1234567890";
    const VALID_TELEGRAM_TOKEN: &str = "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw";

    #[test]
    fn allows_valid_provider_urls_and_tokens() {
        assert_eq!(
            validate_provider_url(EgressProvider::Discord, VALID_DISCORD)
                .unwrap()
                .as_str(),
            VALID_DISCORD
        );
        assert_eq!(
            validate_provider_url(EgressProvider::Discord, VALID_DISCORDAPP)
                .unwrap()
                .as_str(),
            VALID_DISCORDAPP
        );
        // Case-insensitive host normalized to lowercase while token preserves case.
        let upper_host =
            "https://DISCORD.COM/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890ABCD";
        assert_eq!(
            validate_provider_url(EgressProvider::Discord, upper_host)
                .unwrap()
                .as_str(),
            VALID_DISCORD
        );
        assert_eq!(
            validate_provider_url(EgressProvider::Slack, VALID_SLACK)
                .unwrap()
                .as_str(),
            VALID_SLACK
        );
        let tg = build_telegram_send_url(VALID_TELEGRAM_TOKEN).unwrap();
        assert_eq!(
            tg.as_str(),
            format!("https://api.telegram.org/bot{VALID_TELEGRAM_TOKEN}/sendMessage")
        );
    }

    #[test]
    fn rejects_ssrf_url_tricks_schemes_ports_ips_and_disallowed_hosts() {
        let bad_discord = [
            "http://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://discord.com:8443/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://127.0.0.1/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://[::1]/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://169.254.169.254/latest/meta-data/",
            "https://discord.com@evil.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://@discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://evil.com/discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://discord.com./api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz1234567890?wait=true",
            "https://discord.com/api/webhooks/123456789012345678/../evil/abcdefghijklmnopqrstuvwxyz1234567890",
            "https://discord.com/api/webhooks/1/a",
        ];
        for url in bad_discord {
            assert!(
                validate_provider_url(EgressProvider::Discord, url).is_err(),
                "expected rejection for `{url}`"
            );
        }

        let bad_slack = [
            "http://hooks.slack.com/services/T01234567/B89ABCDEF/secretTokenValue1234567890",
            "https://hooks.slack.com@evil.com/services/T01234567/B89ABCDEF/secretTokenValue1234567890",
            "https://evil.com/hooks.slack.com/services/T01234567/B89ABCDEF/secretTokenValue1234567890",
            "https://hooks.slack.com/services/T01234567/B89ABCDEF/short",
        ];
        for url in bad_slack {
            assert!(
                validate_provider_url(EgressProvider::Slack, url).is_err(),
                "expected Slack rejection for `{url}`"
            );
        }

        // Cross-provider confusion must be rejected.
        assert!(validate_provider_url(EgressProvider::Slack, VALID_DISCORD).is_err());
        assert!(validate_provider_url(EgressProvider::Discord, VALID_SLACK).is_err());
        assert!(validate_telegram_bot_token("https://evil.com/bot123:abc").is_err());
    }

    #[test]
    fn ip_blocklist_rejects_all_private_loopback_metadata_and_ula_ranges() {
        let disallowed: Vec<IpAddr> = vec![
            Ipv4Addr::new(0, 0, 0, 0).into(),
            Ipv4Addr::new(10, 0, 0, 5).into(),
            Ipv4Addr::new(100, 64, 0, 1).into(),
            Ipv4Addr::new(127, 0, 0, 1).into(),
            Ipv4Addr::new(169, 254, 169, 254).into(),
            Ipv4Addr::new(172, 17, 0, 2).into(),
            Ipv4Addr::new(192, 0, 0, 1).into(),
            Ipv4Addr::new(192, 0, 2, 10).into(),
            Ipv4Addr::new(192, 168, 1, 1).into(),
            Ipv4Addr::new(198, 18, 0, 1).into(),
            Ipv4Addr::new(224, 0, 0, 1).into(),
            Ipv4Addr::new(255, 255, 255, 255).into(),
            Ipv6Addr::UNSPECIFIED.into(),
            Ipv6Addr::LOCALHOST.into(),
            "fc00::1".parse::<IpAddr>().unwrap(),
            "fd12:3456:789a::1".parse::<IpAddr>().unwrap(),
            "fe80::1".parse::<IpAddr>().unwrap(),
            "ff02::1".parse::<IpAddr>().unwrap(),
            "2001:db8::1".parse::<IpAddr>().unwrap(),
            "::ffff:127.0.0.1".parse::<IpAddr>().unwrap(),
            "::ffff:169.254.169.254".parse::<IpAddr>().unwrap(),
            "::ffff:10.0.0.1".parse::<IpAddr>().unwrap(),
            "64:ff9b::169.254.169.254".parse::<IpAddr>().unwrap(),
        ];

        for ip in disallowed {
            assert!(
                !is_globally_routable_ip(ip),
                "expected non-routable IP rejection for {ip}"
            );
            let sock = SocketAddr::new(ip, 443);
            assert!(validate_resolved_addrs(&[sock]).is_err());
        }

        // Mixed public + private resolution must still reject!
        let public_v4: IpAddr = "162.159.135.232".parse().unwrap();
        let private_v4: IpAddr = "172.17.0.2".parse().unwrap();
        assert!(is_globally_routable_ip(public_v4));
        assert!(validate_resolved_addrs(&[SocketAddr::new(public_v4, 443)]).is_ok());
        assert!(validate_resolved_addrs(&[
            SocketAddr::new(public_v4, 443),
            SocketAddr::new(private_v4, 443),
        ])
        .is_err());
        assert!(validate_resolved_addrs(&[]).is_err());
    }

    #[test]
    fn redacts_telegram_bot_tokens_and_webhook_urls_from_errors() {
        let tg_url = format!("https://api.telegram.org/bot{VALID_TELEGRAM_TOKEN}/sendMessage");
        let raw = format!(
            "error sending request for url ({tg_url}): bot{VALID_TELEGRAM_TOKEN} token leaked alongside {VALID_SLACK}"
        );
        let redacted = redact_sensitive_substrings(&raw, &[VALID_TELEGRAM_TOKEN, VALID_SLACK]);
        assert!(!redacted.contains(VALID_TELEGRAM_TOKEN), "{redacted}");
        assert!(
            !redacted.contains("AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"),
            "{redacted}"
        );
        assert!(!redacted.contains("secretTokenValue"), "{redacted}");
        assert!(redacted.contains("[REDACTED]"), "{redacted}");
        assert!(redacted.chars().count() <= MAX_ERROR_SUMMARY_CHARS);
    }
}
