//! RFC 6238 TOTP, AES-256-GCM secret encryption, and single-use recovery-code cryptography.
//!
//! Security invariants:
//! - Plaintext 20-byte TOTP secrets live only in `TotpSecret`, which zeroes memory on drop and
//!   masks `Debug` (`TotpSecret(***)`).
//! - Secrets are encrypted at rest with `AES-256-GCM`, a fresh 12-byte `OsRng` nonce per setup,
//!   and `user_id`-bound Associated Data (`AAD`) to prevent cross-user ciphertext transplantation.
//! - TOTP step evaluation checks `[t - 1, t, t + 1]` in constant time without early exit and
//!   enforces strictly monotonic `matched_step > COALESCE(last_used_step, -1)`.

use std::fmt;

use aws_lc_rs::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM},
    constant_time::verify_slices_are_equal,
    hmac::{self, HMAC_SHA1_FOR_LEGACY_USE_ONLY},
};
use chrono::{DateTime, Duration, FixedOffset, Utc};
use loco_rs::app::AppContext;
use rand::{rngs::OsRng, TryRngCore};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction, EntityTrait,
    IntoActiveModel, QueryFilter,
};

use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    models::{
        _entities::user_oauth_identities,
        user_recovery_codes, user_sessions,
        user_totp_credentials::{self, TotpStatus},
        users,
    },
    services::{
        account_sessions::{self, AuthStrength, SessionPlacement},
        begin_locking_tx, email_ownership_policies,
        identity::{
            checked_next_i32, db_now, ensure_active_status, issue_session_in_conn,
            issue_session_in_conn_with_meta_and_attempt, now, preverify_password_for_step_up,
            LoginResult,
        },
        step_up::{self, StepUpAction, StepUpMethod},
        tokens,
    },
    settings::{AppSettings, AuthSettings, MFA_KEY_BYTES},
};

pub const TOTP_SECRET_BYTES: usize = 20;
pub const TOTP_NONCE_BYTES: usize = 12;
pub const TOTP_CIPHERTEXT_BYTES: usize = TOTP_SECRET_BYTES + 16;
pub const TOTP_PERIOD_SECONDS: i64 = 30;
pub const TOTP_DIGITS: u32 = 6;
pub const RECOVERY_CODE_COUNT: usize = 8;
pub const RECOVERY_CODE_RAW_LEN: usize = 10;

const BASE32_ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const RECOVERY_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

fn wipe_bytes(buf: &mut [u8]) {
    for b in buf {
        // SAFETY: `b` is a valid, aligned, mutable reference within `buf`.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Zeroizing wrapper for a raw 160-bit (`20`-byte) TOTP shared secret.
/// Never implements `Display`, `Serialize`, or `Clone`, and masks `Debug`.
pub struct TotpSecret([u8; TOTP_SECRET_BYTES]);

impl TotpSecret {
    /// Generate a fresh 160-bit CSPRNG secret from `OsRng`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if the OS RNG fails.
    pub fn generate() -> Result<Self, AppError> {
        let mut bytes = [0u8; TOTP_SECRET_BYTES];
        OsRng
            .try_fill_bytes(&mut bytes)
            .map_err(|e| AppError::Internal(format!("OS RNG unavailable for TOTP secret: {e}")))?;
        Ok(Self(bytes))
    }

    /// Wrap an existing 20-byte secret (e.g., decrypted ciphertext or test vector).
    #[must_use]
    pub const fn from_bytes(bytes: [u8; TOTP_SECRET_BYTES]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; TOTP_SECRET_BYTES] {
        &self.0
    }

    /// Encode the secret as 32 unpadded RFC 4648 uppercase Base32 characters.
    #[must_use]
    pub fn to_base32(&self) -> String {
        encode_base32_unpadded(&self.0)
    }
}

impl Drop for TotpSecret {
    fn drop(&mut self) {
        wipe_bytes(&mut self.0);
    }
}

impl fmt::Debug for TotpSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TotpSecret(***)")
    }
}

/// Zeroizing wrapper for the 256-bit (`32`-byte) AES-256-GCM key used to wrap TOTP secrets.
pub struct MfaEncryptionKey([u8; MFA_KEY_BYTES]);

impl MfaEncryptionKey {
    /// Decode the configured `settings.auth.mfa_encryption_key`.
    ///
    /// # Errors
    /// Returns `AppError::Internal` if settings failed validation.
    pub fn from_settings(settings: &AuthSettings) -> Result<Self, AppError> {
        let bytes = settings
            .mfa_encryption_key_bytes()
            .map_err(AppError::Internal)?;
        Ok(Self(bytes))
    }

    #[must_use]
    pub const fn from_bytes(bytes: [u8; MFA_KEY_BYTES]) -> Self {
        Self(bytes)
    }
}

impl Drop for MfaEncryptionKey {
    fn drop(&mut self) {
        wipe_bytes(&mut self.0);
    }
}

impl fmt::Debug for MfaEncryptionKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MfaEncryptionKey(***)")
    }
}

/// Zeroizing wrapper for newly generated plaintext recovery codes (masked in `Debug`).
pub struct GeneratedRecoveryCodes(Vec<String>);

impl GeneratedRecoveryCodes {
    #[must_use]
    pub fn expose(&self) -> &[String] {
        &self.0
    }

    #[must_use]
    pub fn into_vec(mut self) -> Vec<String> {
        std::mem::take(&mut self.0)
    }
}

impl Drop for GeneratedRecoveryCodes {
    fn drop(&mut self) {
        for s in &mut self.0 {
            // SAFETY: Overwriting UTF-8 bytes with ASCII `0` keeps valid UTF-8 before deallocation.
            unsafe {
                wipe_bytes(s.as_bytes_mut());
            }
        }
    }
}

impl fmt::Debug for GeneratedRecoveryCodes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GeneratedRecoveryCodes(***)")
    }
}

fn totp_aad(user_id: i64) -> Vec<u8> {
    format!("eventhub:totp:v1:user:{user_id}").into_bytes()
}

/// Encrypt a 20-byte `TotpSecret` with `AES-256-GCM`, a fresh 12-byte `OsRng` nonce,
/// and `user_id`-bound AAD. Returns `(ciphertext_with_tag_36, nonce_12)`.
///
/// # Errors
/// Returns `AppError::Internal` on RNG or AEAD failure.
pub fn encrypt_secret(
    key: &MfaEncryptionKey,
    user_id: i64,
    secret: &TotpSecret,
) -> Result<(Vec<u8>, Vec<u8>), AppError> {
    let mut nonce_bytes = [0u8; TOTP_NONCE_BYTES];
    OsRng
        .try_fill_bytes(&mut nonce_bytes)
        .map_err(|e| AppError::Internal(format!("OS RNG unavailable for TOTP nonce: {e}")))?;

    let unbound = UnboundKey::new(&AES_256_GCM, &key.0)
        .map_err(|_| AppError::Internal("invalid AES-256-GCM key length".to_string()))?;
    let aead = LessSafeKey::new(unbound);

    let mut in_out = secret.as_bytes().to_vec();
    let aad = totp_aad(user_id);
    if let Err(e) = aead.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(&aad),
        &mut in_out,
    ) {
        wipe_bytes(&mut in_out);
        return Err(AppError::Internal(format!(
            "AES-256-GCM encryption failed: {e}"
        )));
    }
    if in_out.len() != TOTP_CIPHERTEXT_BYTES {
        wipe_bytes(&mut in_out);
        return Err(AppError::Internal(
            "unexpected TOTP ciphertext length".to_string(),
        ));
    }

    Ok((in_out, nonce_bytes.to_vec()))
}

/// Decrypt a 36-byte `AES-256-GCM` ciphertext and 12-byte nonce bound to `user_id`.
///
/// # Errors
/// Returns `AppError::Internal` on length mismatch, wrong key, tampered bytes, or `user_id` AAD mismatch.
pub fn decrypt_secret(
    key: &MfaEncryptionKey,
    user_id: i64,
    ciphertext: &[u8],
    nonce: &[u8],
) -> Result<TotpSecret, AppError> {
    if ciphertext.len() != TOTP_CIPHERTEXT_BYTES {
        return Err(AppError::Internal(
            "stored TOTP ciphertext has invalid length".to_string(),
        ));
    }
    let nonce_arr: [u8; TOTP_NONCE_BYTES] = nonce
        .try_into()
        .map_err(|_| AppError::Internal("stored TOTP nonce has invalid length".to_string()))?;

    let unbound = UnboundKey::new(&AES_256_GCM, &key.0)
        .map_err(|_| AppError::Internal("invalid AES-256-GCM key length".to_string()))?;
    let aead = LessSafeKey::new(unbound);

    let mut buf = ciphertext.to_vec();
    let aad = totp_aad(user_id);
    let plaintext = match aead.open_in_place(
        Nonce::assume_unique_for_key(nonce_arr),
        Aad::from(&aad),
        &mut buf,
    ) {
        Ok(pt) => pt,
        Err(_) => {
            wipe_bytes(&mut buf);
            return Err(AppError::Internal(
                "TOTP secret authentication failed".to_string(),
            ));
        }
    };

    if plaintext.len() != TOTP_SECRET_BYTES {
        wipe_bytes(&mut buf);
        return Err(AppError::Internal(
            "decrypted TOTP secret has invalid length".to_string(),
        ));
    }

    let mut out = [0u8; TOTP_SECRET_BYTES];
    out.copy_from_slice(plaintext);
    wipe_bytes(&mut buf);
    Ok(TotpSecret(out))
}

/// RFC 4648 Base32 encoding without `=` padding.
#[must_use]
pub fn encode_base32_unpadded(input: &[u8]) -> String {
    encode_base32_inner(input, false)
}

/// RFC 4648 Base32 encoding with `=` padding to 8-character blocks.
#[must_use]
pub fn encode_base32_padded(input: &[u8]) -> String {
    encode_base32_inner(input, true)
}

fn encode_base32_inner(input: &[u8], padded: bool) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity((input.len() * 8).div_ceil(5) + 7);
    let mut buffer: u16 = 0;
    let mut bits_left: u8 = 0;
    for &byte in input {
        buffer = (buffer << 8) | u16::from(byte);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            let idx = ((buffer >> bits_left) & 0x1f) as usize;
            out.push(BASE32_ALPHABET[idx] as char);
        }
    }
    if bits_left > 0 {
        let idx = ((buffer << (5 - bits_left)) & 0x1f) as usize;
        out.push(BASE32_ALPHABET[idx] as char);
    }
    if padded {
        while !out.len().is_multiple_of(8) {
            out.push('=');
        }
    }
    out
}

/// Group a Base32 secret into 4-character blocks separated by spaces for manual entry.
#[must_use]
pub fn format_manual_entry_key(secret_base32: &str) -> String {
    let bytes = secret_base32.as_bytes();
    let mut out = String::with_capacity(secret_base32.len() + secret_base32.len() / 4);
    for (idx, chunk) in bytes.chunks(4).enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        if let Ok(s) = std::str::from_utf8(chunk) {
            out.push_str(s);
        }
    }
    out
}

fn percent_encode_uri_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if matches!(
            byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~'
        ) {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(hex_upper(byte >> 4));
            out.push(hex_upper(byte & 0x0f));
        }
    }
    out
}

const fn hex_upper(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

/// Build an RFC-compatible `otpauth://totp/...` provisioning URI for authenticator apps.
#[must_use]
pub fn build_otpauth_uri(issuer: &str, account_name: &str, secret_base32: &str) -> String {
    let enc_issuer = percent_encode_uri_component(issuer.trim());
    let enc_account = percent_encode_uri_component(account_name.trim());
    format!(
        "otpauth://totp/{enc_issuer}:{enc_account}?secret={secret_base32}&issuer={enc_issuer}&algorithm=SHA1&digits={TOTP_DIGITS}&period={TOTP_PERIOD_SECONDS}"
    )
}

/// Compute an RFC 4226 / RFC 6238 `HMAC-SHA1` HOTP value zero-padded to `digits`.
#[must_use]
pub fn hotp_sha1(secret: &[u8], counter: u64, digits: u32) -> String {
    let key = hmac::Key::new(HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = hmac::sign(&key, &counter.to_be_bytes());
    let digest = tag.as_ref();
    let offset = (digest[digest.len() - 1] & 0x0f) as usize;
    let binary = u32::from_be_bytes([
        digest[offset] & 0x7f,
        digest[offset + 1],
        digest[offset + 2],
        digest[offset + 3],
    ]);
    let modulo = 10u32.pow(digits);
    let code = binary % modulo;
    format!("{code:0width$}", width = digits as usize)
}

/// Compute the 6-digit TOTP code for a given 30-second time step (`step >= 0`).
#[must_use]
pub fn totp_code_for_step(secret: &TotpSecret, step: i64) -> Option<String> {
    let counter = u64::try_from(step).ok()?;
    Some(hotp_sha1(secret.as_bytes(), counter, TOTP_DIGITS))
}

/// Verify a submitted 6-digit TOTP code against `db_now_unix_secs` within `±1` 30-second steps
/// (`90`s window), enforcing strictly monotonic `matched_step > COALESCE(last_used_step, -1)`.
///
/// Checks all 3 steps in constant time without early exit on match.
#[must_use]
pub fn verify_totp_step(
    secret: &TotpSecret,
    submitted_code: &str,
    db_now_unix_secs: i64,
    last_used_step: Option<i64>,
) -> Option<i64> {
    if submitted_code.len() != TOTP_DIGITS as usize
        || !submitted_code.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }

    let current_step = db_now_unix_secs.div_euclid(TOTP_PERIOD_SECONDS);
    let mut matched_step: Option<i64> = None;

    for step in [current_step - 1, current_step, current_step + 1] {
        if let Some(expected) = totp_code_for_step(secret, step) {
            if verify_slices_are_equal(expected.as_bytes(), submitted_code.as_bytes()).is_ok() {
                matched_step = Some(step);
            }
        }
    }

    let floor = last_used_step.unwrap_or(-1);
    matched_step.filter(|&step| step > floor)
}

/// Generate `8` unique `XXXXX-XXXXX` single-use recovery codes from an unambiguous 32-char alphabet.
///
/// # Errors
/// Returns `AppError::Internal` if the OS RNG fails.
pub fn generate_recovery_codes() -> Result<GeneratedRecoveryCodes, AppError> {
    let mut codes = Vec::with_capacity(RECOVERY_CODE_COUNT);
    let mut attempts = 0usize;
    while codes.len() < RECOVERY_CODE_COUNT {
        attempts += 1;
        if attempts > 64 {
            return Err(AppError::Internal(
                "failed to generate unique recovery codes".to_string(),
            ));
        }
        let mut raw_bytes = [0u8; RECOVERY_CODE_RAW_LEN];
        OsRng.try_fill_bytes(&mut raw_bytes).map_err(|e| {
            AppError::Internal(format!("OS RNG unavailable for recovery codes: {e}"))
        })?;
        let mut formatted = String::with_capacity(RECOVERY_CODE_RAW_LEN + 1);
        for (idx, b) in raw_bytes.iter().enumerate() {
            if idx == 5 {
                formatted.push('-');
            }
            formatted.push(RECOVERY_ALPHABET[(b & 0x1f) as usize] as char);
        }
        wipe_bytes(&mut raw_bytes);
        if !codes.contains(&formatted) {
            codes.push(formatted);
        }
    }
    Ok(GeneratedRecoveryCodes(codes))
}

/// Normalize a user-supplied recovery code (`"k7m4p-9r2wt"` / `"K7M4P 9R2WT"` -> `"K7M4P9R2WT"`).
/// Returns `None` if the stripped input is not exactly 10 ASCII alphanumeric characters.
#[must_use]
pub fn normalize_recovery_code(input: &str) -> Option<String> {
    let mut normalized = String::with_capacity(RECOVERY_CODE_RAW_LEN);
    for ch in input.trim().chars() {
        if ch == '-' || ch == ' ' {
            continue;
        }
        if !ch.is_ascii_alphanumeric() {
            return None;
        }
        normalized.push(ch.to_ascii_uppercase());
    }
    if normalized.len() == RECOVERY_CODE_RAW_LEN {
        Some(normalized)
    } else {
        None
    }
}

/// Compute the 64-character lowercase SHA-256 hex digest of a normalized recovery code.
#[must_use]
pub fn hash_recovery_code(normalized: &str) -> String {
    tokens::hash(normalized)
}

/// Match a candidate 64-char hex digest against stored active `(id, code_hash)` pairs
/// in constant time, scanning every active entry without early-exit timing side channels.
#[must_use]
pub fn match_recovery_code_hash<'a, I>(candidate_hash: &str, active_hashes: I) -> Option<i64>
where
    I: IntoIterator<Item = (i64, &'a str)>,
{
    let mut matched_id = None;
    for (id, stored_hash) in active_hashes {
        if verify_slices_are_equal(stored_hash.as_bytes(), candidate_hash.as_bytes()).is_ok() {
            matched_id = Some(id);
        }
    }
    matched_id
}

/// Output of `API-113` (`POST /api/v1/me/mfa/totp/setup`) with masked `Debug`.
pub struct TotpSetupDetails {
    pub otpauth_uri: String,
    pub secret_base32: String,
    pub manual_entry_key: String,
    pub issuer: String,
    pub account_name: String,
    pub algorithm: &'static str,
    pub digits: u32,
    pub period: i64,
}

impl fmt::Debug for TotpSetupDetails {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotpSetupDetails")
            .field("issuer", &self.issuer)
            .field("account_name", &self.account_name)
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .field("secret_base32", &"***")
            .finish()
    }
}

/// Output of `API-114` (`POST /api/v1/me/mfa/totp/enable`) with masked `Debug`.
pub struct TotpEnableResult {
    pub session: LoginResult,
    pub recovery_codes: GeneratedRecoveryCodes,
    pub recovery_codes_remaining: u32,
}

impl fmt::Debug for TotpEnableResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TotpEnableResult")
            .field("recovery_codes_remaining", &self.recovery_codes_remaining)
            .field("recovery_codes", &"***")
            .finish()
    }
}

/// Output of `API-112` (`POST /api/v1/auth/login/mfa`).
#[derive(Debug)]
pub struct MfaLoginResult {
    pub session: LoginResult,
    pub recovery_codes_remaining: u32,
}

/// Validate that a TOTP code string consists of exactly 6 ASCII digits.
///
/// # Errors
/// Returns `AppError::ValidationFailed` on `code` if malformed.
pub fn validate_totp_code(code: &str) -> Result<(), AppError> {
    if code.len() != TOTP_DIGITS as usize || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(AppError::validation(
            "code",
            "invalid_totp_code",
            "Mã xác thực phải gồm đúng 6 chữ số.",
        ));
    }
    Ok(())
}

/// Validate that exactly one of `code` (6 ASCII digits) or `recovery_code` (non-empty) is supplied.
///
/// # Errors
/// Returns `AppError::ValidationFailed` if both or neither are supplied or syntax is invalid.
pub fn validate_mfa_factor_pair(
    code: Option<&str>,
    recovery_code: Option<&str>,
) -> Result<(), AppError> {
    match (code, recovery_code) {
        (Some(c), None) => validate_totp_code(c),
        (None, Some(rc)) => {
            if rc.trim().is_empty() || rc.len() > 64 {
                return Err(AppError::validation(
                    "recovery_code",
                    "invalid_recovery_code",
                    "Mã khôi phục không hợp lệ.",
                ));
            }
            Ok(())
        }
        _ => Err(AppError::validation(
            "body",
            "mfa_factor_required",
            "Vui lòng cung cấp đúng một mã xác thực 6 chữ số hoặc một mã khôi phục.",
        )),
    }
}

/// Persist an MFA verification failure on the locked `users` row (`failed_login_attempts` increment,
/// or `locked_until` lockout + `mfa_challenge` wipe) and commit before returning `Err`.
async fn record_failed_mfa_in_tx(
    tx: DatabaseTransaction,
    locked_user: users::Model,
    tx_now: DateTime<FixedOffset>,
    auth: &AuthSettings,
) -> Result<(), AppError> {
    let max_attempts = auth.login_max_failed_attempts;
    let next_attempts = locked_user.failed_login_attempts.saturating_add(1);
    let mut am = locked_user.into_active_model();
    am.updated_at = Set(tx_now);
    if next_attempts >= max_attempts {
        am.failed_login_attempts = Set(0);
        am.locked_until = Set(Some(tx_now + Duration::minutes(auth.login_lockout_minutes)));
        users::Model::clear_mfa_challenge(&mut am);
        am.update(&tx).await?;
        tx.commit().await?;
        return Err(AppError::InvalidCredentials);
    }
    am.failed_login_attempts = Set(next_attempts);
    am.update(&tx).await?;
    tx.commit().await?;
    Err(AppError::InvalidMfaCode)
}

async fn clear_challenge_and_commit(
    tx: DatabaseTransaction,
    locked_user: users::Model,
    tx_now: DateTime<FixedOffset>,
) -> Result<(), AppError> {
    let mut am = locked_user.into_active_model();
    users::Model::clear_mfa_challenge(&mut am);
    am.updated_at = Set(tx_now);
    am.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Evaluate a TOTP or recovery factor against `cred` under open row locks inside `tx`.
/// Returns `Ok(Some(matched_step))` for TOTP, `Ok(None)` if a recovery code was consumed,
/// or `Err(false)` if verification failed without DB error.
async fn verify_second_factor_in_tx(
    tx: &DatabaseTransaction,
    cred: &user_totp_credentials::Model,
    auth: &AuthSettings,
    now_utc: DateTime<Utc>,
    code: Option<&str>,
    recovery_code: Option<&str>,
    enforce_last_used_step: bool,
) -> Result<Result<Option<i64>, ()>, AppError> {
    if let Some(submitted_code) = code {
        let Some(ct) = cred.secret_ciphertext.as_deref() else {
            return Err(AppError::Internal(
                "active/pending TOTP missing ciphertext".into(),
            ));
        };
        let Some(nonce) = cred.nonce.as_deref() else {
            return Err(AppError::Internal(
                "active/pending TOTP missing nonce".into(),
            ));
        };
        let key = MfaEncryptionKey::from_settings(auth)?;
        let secret = decrypt_secret(&key, cred.user_id, ct, nonce)?;
        let floor = if enforce_last_used_step {
            cred.last_used_step
        } else {
            None
        };
        let matched = verify_totp_step(&secret, submitted_code, now_utc.timestamp(), floor);
        drop(secret);
        drop(key);
        return match matched {
            Some(step) if step >= 0 => Ok(Ok(Some(step))),
            _ => Ok(Err(())),
        };
    }

    if let Some(raw_rc) = recovery_code {
        let active_codes =
            user_recovery_codes::Model::find_active_for_user_for_update(tx, cred.user_id).await?;
        let Some(normalized) = normalize_recovery_code(raw_rc) else {
            return Ok(Err(()));
        };
        let candidate_hash = hash_recovery_code(&normalized);
        let matched_id = match_recovery_code_hash(
            &candidate_hash,
            active_codes.iter().map(|c| (c.id, c.code_hash.as_str())),
        );
        if let Some(code_id) = matched_id {
            if let Some(code_row) = active_codes.into_iter().find(|c| c.id == code_id) {
                code_row.consume_in_tx(tx, now_utc).await?;
                return Ok(Ok(None));
            }
        }
        return Ok(Err(()));
    }

    Ok(Err(()))
}

/// `API-113` (`POST /api/v1/me/mfa/totp/setup`): verify unified step-up, generate & encrypt a new
/// pending TOTP secret bound to `actor.id`, and return provisioning URI + Base32 key.
///
/// # Errors
/// `Unauthorized`, `AccountSuspended`/`AccountDeactivated`, `InvalidCredentials`,
/// `MfaAlreadyEnabled`, `StepUpRequired`/`StepUpInvalid`, or internal/DB errors.
pub async fn setup_totp(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
) -> Result<TotpSetupDetails, AppError> {
    let settings = AppSettings::get(ctx)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let user_ro = match preverified {
        Some(ref verified) => verified.clone(),
        None => {
            let Some(u) = users::Entity::find_by_id(actor.id).one(&ctx.db).await? else {
                return Err(AppError::Unauthorized);
            };
            if u.token_version != actor_tv {
                return Err(AppError::Unauthorized);
            }
            ensure_active_status(u.account_status()?)?;
            if u.locked_until.is_some_and(|until| until > now()) {
                return Err(AppError::InvalidCredentials);
            }
            u
        }
    };

    let key = MfaEncryptionKey::from_settings(&settings.auth)?;
    let secret = TotpSecret::generate()?;
    let secret_base32 = secret.to_base32();
    let manual_entry_key = format_manual_entry_key(&secret_base32);
    let otpauth_uri = build_otpauth_uri(&settings.auth.mfa_issuer, &user_ro.email, &secret_base32);
    let (ct, nonce) = encrypt_secret(&key, user_ro.id, &secret)?;
    drop(secret);
    drop(key);

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = users::Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    let tx_now_offset = db_now(&tx).await?;
    if locked
        .locked_until
        .is_some_and(|until| until > tx_now_offset)
    {
        return Err(AppError::InvalidCredentials);
    }

    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        StepUpAction::TotpSetup,
        None,
        step_up_token,
        preverified.as_ref(),
    )
    .await?;

    let existing = user_totp_credentials::Model::find_for_user_for_update(&tx, locked.id).await?;
    if existing
        .as_ref()
        .and_then(user_totp_credentials::Model::parsed_status)
        == Some(TotpStatus::Active)
        || locked.mfa_enabled_at.is_some()
    {
        return Err(AppError::MfaAlreadyEnabled);
    }

    user_totp_credentials::Model::upsert_pending_in_tx(
        &tx,
        locked.id,
        existing,
        ct,
        nonce,
        tx_now_offset.with_timezone(&Utc),
    )
    .await?;
    tx.commit().await?;

    Ok(TotpSetupDetails {
        otpauth_uri,
        secret_base32,
        manual_entry_key,
        issuer: settings.auth.mfa_issuer.clone(),
        account_name: user_ro.email,
        algorithm: "SHA1",
        digits: TOTP_DIGITS,
        period: TOTP_PERIOD_SECONDS,
    })
}

/// `API-114` (`POST /api/v1/me/mfa/totp/enable`): verify initial 6-digit TOTP code against the
/// pending credential, activate TOTP, record `last_used_step`, mint 8 recovery codes, bump
/// `token_version + 1`, and issue a fresh JWT session. `session_id` is the calling session: its
/// browser group member row moves to the fresh session (INV-14).
///
/// # Errors
/// `ValidationFailed`, `Unauthorized`, `AccountSuspended`/`AccountDeactivated`,
/// `InvalidCredentials` (locked), `InvalidMfaCode`, `MfaAlreadyEnabled`, `MfaSetupRequired`,
/// or `MfaSetupExpired`.
pub async fn enable_totp(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    code: &str,
) -> Result<TotpEnableResult, AppError> {
    validate_totp_code(code)?;
    let settings = AppSettings::get(ctx)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = users::Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    let calling = account_sessions::lock_calling_session_in_tx(&tx, session_id).await?;
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    let tx_now_offset = db_now(&tx).await?;
    let tx_now_utc = tx_now_offset.with_timezone(&Utc);
    if locked
        .locked_until
        .is_some_and(|until| until > tx_now_offset)
    {
        return Err(AppError::InvalidCredentials);
    }

    let existing = user_totp_credentials::Model::find_for_user_for_update(&tx, locked.id).await?;
    let Some(cred) = existing else {
        if locked.mfa_enabled_at.is_some() {
            return Err(AppError::MfaAlreadyEnabled);
        }
        return Err(AppError::MfaSetupRequired);
    };
    match cred.parsed_status() {
        Some(TotpStatus::Active) => return Err(AppError::MfaAlreadyEnabled),
        Some(TotpStatus::Pending) => {}
        Some(TotpStatus::Disabled) | None => return Err(AppError::MfaSetupRequired),
    }

    let setup_ttl = Duration::minutes(settings.auth.mfa_setup_ttl_minutes);
    if cred.updated_at + setup_ttl < tx_now_offset {
        return Err(AppError::MfaSetupExpired);
    }

    let outcome = verify_second_factor_in_tx(
        &tx,
        &cred,
        &settings.auth,
        tx_now_utc,
        Some(code),
        None,
        false,
    )
    .await?;

    let matched_step = match outcome {
        Ok(Some(step)) => step,
        Ok(None) | Err(()) => {
            record_failed_mfa_in_tx(tx, locked, tx_now_offset, &settings.auth).await?;
            return Err(AppError::InvalidMfaCode);
        }
    };

    let recovery_codes = generate_recovery_codes()?;
    let hashes: Vec<String> = recovery_codes
        .expose()
        .iter()
        .map(|raw| {
            let norm = normalize_recovery_code(raw)
                .ok_or_else(|| AppError::Internal("generated recovery code invalid".into()))?;
            Ok(hash_recovery_code(&norm))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let remaining = u32::try_from(hashes.len()).unwrap_or(u32::MAX);

    cred.activate_in_tx(&tx, matched_step, tx_now_utc).await?;
    user_recovery_codes::Model::revoke_unused_in_tx(&tx, locked.id, tx_now_utc).await?;
    user_recovery_codes::Model::insert_batch_in_tx(&tx, locked.id, &hashes, tx_now_utc).await?;

    let next_tv = checked_next_i32(locked.token_version, "token_version")?;
    let mut am = locked.into_active_model();
    am.mfa_enabled_at = Set(Some(tx_now_offset));
    am.failed_login_attempts = Set(0);
    am.locked_until = Set(None);
    am.token_version = Set(next_tv);
    am.updated_at = Set(tx_now_offset);
    users::Model::clear_mfa_challenge(&mut am);
    let updated_user = am.update(&tx).await?;
    user_sessions::revoke_all_for_user(&tx, updated_user.id, user_sessions::REASON_MFA_ENABLED)
        .await?;
    let session = issue_session_in_conn(&tx, ctx, updated_user).await?;
    account_sessions::repoint_member_in_tx(&tx, &calling, session.session_id).await?;
    tx.commit().await?;

    Ok(TotpEnableResult {
        session,
        recovery_codes,
        recovery_codes_remaining: remaining,
    })
}

/// `API-112` (`POST /api/v1/auth/login/mfa`): complete Step-2 login using a 6-digit TOTP code
/// (`> last_used_step`) or a single-use recovery code.
///
/// # Errors
/// `ValidationFailed`, `InvalidToken`, `InvalidCredentials` (locked), `AccountSuspended`,
/// `AccountDeactivated`, `EmailNotVerified`, or `InvalidMfaCode`.
pub async fn login_mfa(
    ctx: &AppContext,
    mfa_challenge_token: &str,
    code: Option<&str>,
    recovery_code: Option<&str>,
    replaced_session_hash: Option<&str>,
) -> Result<MfaLoginResult, AppError> {
    login_mfa_with_device(
        ctx,
        mfa_challenge_token,
        code,
        recovery_code,
        replaced_session_hash,
        None,
    )
    .await
}

/// Complete step-2 MFA login recording `device_label` on the created `user_sessions` row.
///
/// # Errors
/// `ValidationFailed`, `InvalidToken`, `InvalidCredentials`, `AccountSuspended`,
/// `AccountDeactivated`, `EmailNotVerified`, or `InvalidMfaCode`.
pub async fn login_mfa_with_device(
    ctx: &AppContext,
    mfa_challenge_token: &str,
    code: Option<&str>,
    recovery_code: Option<&str>,
    replaced_session_hash: Option<&str>,
    device_label: Option<&str>,
) -> Result<MfaLoginResult, AppError> {
    login_mfa_with_device_and_attempt(
        ctx,
        mfa_challenge_token,
        None,
        code,
        recovery_code,
        &SessionPlacement::legacy(replaced_session_hash),
        device_label,
        None,
    )
    .await
}

/// Inspect a raw `eh_mfa_pending` (`{challenge}.{binding}`) cookie to confirm whether the pending
/// Google OAuth MFA challenge is active, unconsumed, non-expired, and browser-bound.
///
/// # Errors
/// Database read failures.
pub async fn inspect_pending_mfa_cookie<C: sea_orm::ConnectionTrait>(
    db: &C,
    raw_cookie: &str,
) -> Result<bool, AppError> {
    let Some((raw_challenge, raw_binding)) = raw_cookie.trim().split_once('.') else {
        return Ok(false);
    };
    if raw_challenge.is_empty()
        || raw_binding.is_empty()
        || raw_challenge.len() > 256
        || raw_binding.len() > 256
    {
        return Ok(false);
    }
    let challenge_hash = tokens::hash(raw_challenge);
    let Some(user) = users::Model::find_by_mfa_challenge_hash(db, &challenge_hash).await? else {
        return Ok(false);
    };
    let current_now = now();
    if user.locked_until.is_some_and(|until| until > current_now)
        || ensure_active_status(user.account_status()?).is_err()
        || user.email_verified_at.is_none()
        || user.mfa_enabled_at.is_none()
        || user
            .mfa_challenge_expires_at
            .is_none_or(|exp| exp < current_now)
        || user
            .mfa_challenge_token_version
            .is_some_and(|tv| tv != user.token_version)
    {
        return Ok(false);
    }
    let Some(expected_binding) = user.mfa_challenge_binding_hash.as_deref() else {
        return Ok(false);
    };
    let supplied_binding = tokens::hash(raw_binding);
    if verify_slices_are_equal(expected_binding.as_bytes(), supplied_binding.as_bytes()).is_err() {
        return Ok(false);
    }
    if let Some(identity_id) = user.mfa_challenge_oauth_identity_id {
        let active_link = user_oauth_identities::Entity::find_by_id(identity_id)
            .filter(user_oauth_identities::Column::UserId.eq(user.id))
            .filter(user_oauth_identities::Column::RevokedAt.is_null())
            .one(db)
            .await?;
        if active_link.is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Step 2 of a sign-in with TOTP or a recovery code, placed by `placement`
/// (ADR-multi-account 3.5.1): the session joins, adopts or replaces according to the browser's
/// group. A placement refusal rolls back the whole transaction, so the TOTP step, a recovery code
/// and the challenge stay unconsumed (MA-T15-01). In add mode with a valid context a wrong code
/// also writes `account_add_denied` (`invalid_mfa_code`) after the failure was committed.
///
/// # Errors
/// `ValidationFailed`, `InvalidToken`, `InvalidCredentials`, `AccountSuspended`,
/// `AccountDeactivated`, `EmailNotVerified`, `InvalidMfaCode`, and the placement errors of
/// `account_sessions::place_new_session_in_tx`.
#[allow(clippy::too_many_arguments)]
pub async fn login_mfa_with_device_and_attempt(
    ctx: &AppContext,
    mfa_challenge_token: &str,
    mfa_binding_secret: Option<&str>,
    code: Option<&str>,
    recovery_code: Option<&str>,
    placement: &SessionPlacement,
    device_label: Option<&str>,
    login_attempt_hash: Option<&str>,
) -> Result<MfaLoginResult, AppError> {
    if mfa_challenge_token.trim().is_empty() || mfa_challenge_token.len() > 256 {
        return Err(AppError::validation(
            "mfa_challenge_token",
            "invalid_mfa_challenge_token",
            "Phiên xác thực không hợp lệ.",
        ));
    }
    validate_mfa_factor_pair(code, recovery_code)?;
    let settings = AppSettings::get(ctx)?;
    let challenge_hash = tokens::hash(mfa_challenge_token);

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) =
        users::Model::find_by_mfa_challenge_hash_for_update(&tx, &challenge_hash).await?
    else {
        return Err(AppError::InvalidToken);
    };
    let tx_now_offset = db_now(&tx).await?;
    let tx_now_utc = tx_now_offset.with_timezone(&Utc);

    if locked
        .locked_until
        .is_some_and(|until| until > tx_now_offset)
    {
        clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
        return Err(AppError::InvalidCredentials);
    }
    if let Err(status_err) = ensure_active_status(locked.account_status()?) {
        clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
        return Err(status_err);
    }
    if locked.email_verified_at.is_none() {
        clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
        return Err(AppError::EmailNotVerified);
    }
    if locked
        .mfa_challenge_expires_at
        .is_none_or(|exp| exp < tx_now_offset)
    {
        clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
        return Err(AppError::InvalidToken);
    }
    if locked
        .mfa_challenge_token_version
        .is_some_and(|tv| tv != locked.token_version)
    {
        clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
        return Err(AppError::InvalidToken);
    }
    let is_google_mfa = locked.mfa_challenge_auth_method.as_deref()
        == Some(user_sessions::AUTH_METHOD_GOOGLE_OAUTH);
    if is_google_mfa || locked.mfa_challenge_binding_hash.is_some() {
        let Some(expected_binding_hash) = locked.mfa_challenge_binding_hash.as_deref() else {
            clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
            return Err(AppError::InvalidToken);
        };
        let Some(raw_binding) = mfa_binding_secret.filter(|s| !s.trim().is_empty()) else {
            return Err(AppError::OAuthBrowserBindingMismatch);
        };
        let supplied_hash = tokens::hash(raw_binding.trim());
        if verify_slices_are_equal(expected_binding_hash.as_bytes(), supplied_hash.as_bytes())
            .is_err()
        {
            return Err(AppError::OAuthBrowserBindingMismatch);
        }
        if let Some(identity_id) = locked.mfa_challenge_oauth_identity_id {
            let active_link = user_oauth_identities::Entity::find_by_id(identity_id)
                .filter(user_oauth_identities::Column::UserId.eq(locked.id))
                .filter(user_oauth_identities::Column::RevokedAt.is_null())
                .one(&tx)
                .await?;
            if active_link.is_none() {
                clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
                return Err(AppError::InvalidToken);
            }
        }
    }

    let cred = user_totp_credentials::Model::find_for_user_for_update(&tx, locked.id).await?;
    let Some(cred) = cred.filter(|c| c.parsed_status() == Some(TotpStatus::Active)) else {
        clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
        return Err(AppError::InvalidToken);
    };
    if locked.mfa_enabled_at.is_none() {
        clear_challenge_and_commit(tx, locked, tx_now_offset).await?;
        return Err(AppError::InvalidToken);
    }

    let factor_res = verify_second_factor_in_tx(
        &tx,
        &cred,
        &settings.auth,
        tx_now_utc,
        code,
        recovery_code,
        true,
    )
    .await?;

    match factor_res {
        Ok(Some(matched_step)) => {
            cred.advance_last_used_step_in_tx(&tx, matched_step, tx_now_utc)
                .await?;
        }
        Ok(None) => {}
        Err(()) => {
            let challenge_user_id = locked.id;
            let err = match record_failed_mfa_in_tx(tx, locked, tx_now_offset, &settings.auth).await
            {
                Ok(()) => AppError::InvalidMfaCode,
                Err(err) => err,
            };
            if matches!(err, AppError::InvalidMfaCode | AppError::InvalidCredentials) {
                account_sessions::deny_placement(
                    ctx,
                    placement,
                    "invalid_mfa_code",
                    Some(challenge_user_id),
                )
                .await;
            }
            return Err(err);
        }
    }

    let mut am = locked.into_active_model();
    am.failed_login_attempts = Set(0);
    am.locked_until = Set(None);
    am.last_login_at = Set(Some(tx_now_offset));
    am.updated_at = Set(tx_now_offset);
    users::Model::clear_mfa_challenge(&mut am);
    let updated_user = am.update(&tx).await?;
    let remaining =
        user_recovery_codes::Model::count_available_for_user(&tx, updated_user.id).await?;
    let (session_auth_method, strength) = if is_google_mfa {
        (
            user_sessions::AUTH_METHOD_GOOGLE_OAUTH_MFA,
            AuthStrength::GoogleMfa,
        )
    } else {
        (
            user_sessions::AUTH_METHOD_PASSWORD_MFA,
            AuthStrength::PasswordMfa,
        )
    };
    let user_id = updated_user.id;
    let placed = match account_sessions::place_new_session_in_tx(
        &tx,
        ctx,
        placement,
        updated_user,
        session_auth_method,
        strength,
        device_label,
        login_attempt_hash,
    )
    .await
    {
        Ok(placed) => placed,
        Err(err) => {
            drop(tx);
            account_sessions::record_placement_failure(ctx, placement, &err, user_id).await;
            return Err(err);
        }
    };
    tx.commit().await?;

    Ok(MfaLoginResult {
        session: placed.finish(ctx),
        recovery_codes_remaining: remaining,
    })
}

/// `API-115` (`POST /api/v1/me/mfa/totp/disable`): require unified step-up plus a TOTP code
/// (`> last_used_step`) or recovery code, enforce `V52` `last_mfa_admin_protected`, wipe
/// ciphertext/nonce in place, revoke unused recovery codes, bump `token_version + 1`, and issue
/// a fresh session.
///
/// # Errors
/// `ValidationFailed`, `Unauthorized`, `AccountSuspended`/`AccountDeactivated`,
/// `InvalidCredentials`, `MfaNotEnabled`, `LastMfaAdminProtected`, `InvalidMfaCode`, or
/// `StepUpRequired`/`StepUpInvalid`.
#[allow(clippy::too_many_arguments)]
pub async fn disable_totp(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
    code: Option<&str>,
    recovery_code: Option<&str>,
) -> Result<LoginResult, AppError> {
    validate_mfa_factor_pair(code, recovery_code)?;
    let settings = AppSettings::get(ctx)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let locked_users = users::Model::lock_active_admins_and_self_for_update(&tx, actor.id).await?;
    let Some(locked) = locked_users.iter().find(|u| u.id == actor.id).cloned() else {
        return Err(AppError::Unauthorized);
    };
    let calling = account_sessions::lock_calling_session_in_tx(&tx, session_id).await?;
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    let tx_now_offset = db_now(&tx).await?;
    let tx_now_utc = tx_now_offset.with_timezone(&Utc);
    if locked
        .locked_until
        .is_some_and(|until| until > tx_now_offset)
    {
        return Err(AppError::InvalidCredentials);
    }

    let step_up_method = step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        StepUpAction::TotpDisable,
        None,
        step_up_token,
        preverified.as_ref(),
    )
    .await?;

    let cred = user_totp_credentials::Model::find_for_user_for_update(&tx, locked.id).await?;
    let Some(cred) = cred.filter(|c| c.parsed_status() == Some(TotpStatus::Active)) else {
        return Err(AppError::MfaNotEnabled);
    };
    if locked.mfa_enabled_at.is_none() {
        return Err(AppError::MfaNotEnabled);
    }

    // `V52` global lock order: `users (id ASC)` -> `user_totp_credentials` -> `email_ownership_policies (FOR SHARE)`.
    if locked.role == Role::Admin.as_str() && locked.status == AccountStatus::Active.as_str() {
        let active_admin_ids: Vec<i64> = locked_users
            .iter()
            .filter(|u| {
                u.role == Role::Admin.as_str() && u.status == AccountStatus::Active.as_str()
            })
            .map(|u| u.id)
            .collect();
        let active_mfa_ids =
            user_totp_credentials::Model::find_active_user_ids_for_share(&tx, &active_admin_ids)
                .await?;
        let policy = email_ownership_policies::load_effective_for_share(&tx).await?;
        if policy.require_mfa_for_admins {
            let active_mfa_admin_count = locked_users
                .iter()
                .filter(|u| {
                    u.role == Role::Admin.as_str()
                        && u.status == AccountStatus::Active.as_str()
                        && u.mfa_enabled_at.is_some()
                        && active_mfa_ids.contains(&u.id)
                })
                .count();
            if active_mfa_admin_count <= 1 {
                return Err(AppError::LastMfaAdminProtected);
            }
        }
    }

    let factor_res = verify_second_factor_in_tx(
        &tx,
        &cred,
        &settings.auth,
        tx_now_utc,
        code,
        recovery_code,
        true,
    )
    .await?;

    if matches!(factor_res, Err(())) {
        record_failed_mfa_in_tx(tx, locked, tx_now_offset, &settings.auth).await?;
        return Err(AppError::InvalidMfaCode);
    }

    cred.disable_in_tx(&tx, tx_now_utc).await?;
    user_recovery_codes::Model::revoke_unused_in_tx(&tx, locked.id, tx_now_utc).await?;

    let next_tv = checked_next_i32(locked.token_version, "token_version")?;
    let mut am = locked.into_active_model();
    am.mfa_enabled_at = Set(None);
    am.failed_login_attempts = Set(0);
    am.locked_until = Set(None);
    am.token_version = Set(next_tv);
    am.updated_at = Set(tx_now_offset);
    users::Model::clear_mfa_challenge(&mut am);
    let updated_user = am.update(&tx).await?;
    user_sessions::revoke_all_for_user(&tx, updated_user.id, user_sessions::REASON_MFA_DISABLED)
        .await?;
    let auth_method = match step_up_method {
        StepUpMethod::GoogleOauth => user_sessions::AUTH_METHOD_GOOGLE_OAUTH,
        StepUpMethod::Passkey => user_sessions::AUTH_METHOD_PASSKEY,
        StepUpMethod::Password => user_sessions::AUTH_METHOD_PASSWORD,
    };
    let session = issue_session_in_conn_with_meta_and_attempt(
        &tx,
        ctx,
        updated_user,
        auth_method,
        None,
        None,
    )
    .await?;
    account_sessions::repoint_member_in_tx(&tx, &calling, session.session_id).await?;
    tx.commit().await?;

    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4648_base32_vectors_and_20_byte_unpadded() {
        let vectors = [
            (b"".as_slice(), ""),
            (b"f".as_slice(), "MY======"),
            (b"fo".as_slice(), "MZXQ===="),
            (b"foo".as_slice(), "MZXW6==="),
            (b"foob".as_slice(), "MZXW6YQ="),
            (b"fooba".as_slice(), "MZXW6YTB"),
            (b"foobar".as_slice(), "MZXW6YTBOI======"),
        ];
        for (input, expected) in vectors {
            assert_eq!(encode_base32_padded(input), expected);
        }

        let secret = TotpSecret::from_bytes(*b"12345678901234567890");
        let b32 = secret.to_base32();
        assert_eq!(b32.len(), 32);
        assert!(!b32.contains('='));
        assert_eq!(b32, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!(
            format_manual_entry_key(&b32),
            "GEZD GNBV GY3T QOJQ GEZD GNBV GY3T QOJQ"
        );
        assert_eq!(
            build_otpauth_uri("EventHub", "admin@example.com", &b32),
            "otpauth://totp/EventHub:admin%40example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=EventHub&algorithm=SHA1&digits=6&period=30"
        );
    }

    #[test]
    fn rfc6238_appendix_b_sha1_vectors_and_replay_window() {
        // RFC 6238 Appendix B SHA1 secret ("12345678901234567890") with 8 digits.
        let rfc_secret = b"12345678901234567890";
        let vectors = [
            (59i64, "94287082"),
            (1_111_111_109, "07081804"),
            (1_111_111_111, "14050471"),
            (1_234_567_890, "89005924"),
            (2_000_000_000, "69279037"),
            (20_000_000_000, "65353130"),
        ];
        for (ts, expected) in vectors {
            let step = u64::try_from(ts.div_euclid(30)).unwrap();
            assert_eq!(hotp_sha1(rfc_secret, step, 8), expected, "ts={ts}");
        }

        // ±1 step acceptance, ±2 step rejection, and strict monotonic last_used_step enforcement.
        let secret = TotpSecret::from_bytes(*rfc_secret);
        let now_secs = 1_700_000_010i64;
        let current_step = now_secs.div_euclid(30);
        let prev_code = totp_code_for_step(&secret, current_step - 1).unwrap();
        let curr_code = totp_code_for_step(&secret, current_step).unwrap();
        let next_code = totp_code_for_step(&secret, current_step + 1).unwrap();
        let too_old = totp_code_for_step(&secret, current_step - 2).unwrap();
        let too_new = totp_code_for_step(&secret, current_step + 2).unwrap();

        assert_eq!(
            verify_totp_step(&secret, &prev_code, now_secs, None),
            Some(current_step - 1)
        );
        assert_eq!(
            verify_totp_step(&secret, &curr_code, now_secs, None),
            Some(current_step)
        );
        assert_eq!(
            verify_totp_step(&secret, &next_code, now_secs, None),
            Some(current_step + 1)
        );
        assert_eq!(verify_totp_step(&secret, &too_old, now_secs, None), None);
        assert_eq!(verify_totp_step(&secret, &too_new, now_secs, None), None);

        // Same step or earlier step after last_used_step is strictly rejected.
        assert_eq!(
            verify_totp_step(&secret, &curr_code, now_secs, Some(current_step)),
            None
        );
        assert_eq!(
            verify_totp_step(&secret, &prev_code, now_secs, Some(current_step)),
            None
        );
        assert_eq!(
            verify_totp_step(&secret, &curr_code, now_secs, Some(current_step + 1)),
            None
        );
        assert_eq!(
            verify_totp_step(&secret, &next_code, now_secs, Some(current_step)),
            Some(current_step + 1)
        );
    }

    #[test]
    fn aes_256_gcm_roundtrip_tamper_wrong_key_and_aad_binding() {
        let key = MfaEncryptionKey::from_bytes(*b"fedcba9876543210fedcba9876543210");
        let wrong_key = MfaEncryptionKey::from_bytes(*b"0123456789abcdef0123456789abcdef");
        let secret = TotpSecret::generate().expect("generate secret");

        let (ct1, nonce1) = encrypt_secret(&key, 42, &secret).expect("encrypt");
        let (ct2, nonce2) = encrypt_secret(&key, 42, &secret).expect("encrypt again");
        assert_eq!(ct1.len(), TOTP_CIPHERTEXT_BYTES);
        assert_eq!(nonce1.len(), TOTP_NONCE_BYTES);
        assert_ne!(nonce1, nonce2, "nonces must be fresh per encryption");
        assert_ne!(ct1, ct2, "fresh nonces must yield distinct ciphertexts");

        let decrypted = decrypt_secret(&key, 42, &ct1, &nonce1).expect("decrypt");
        assert_eq!(decrypted.as_bytes(), secret.as_bytes());

        // Cross-user AAD mismatch must fail.
        assert!(decrypt_secret(&key, 43, &ct1, &nonce1).is_err());
        // Wrong key must fail.
        assert!(decrypt_secret(&wrong_key, 42, &ct1, &nonce1).is_err());
        // Tampered ciphertext or nonce must fail.
        let mut tampered_ct = ct1.clone();
        tampered_ct[0] ^= 0x01;
        assert!(decrypt_secret(&key, 42, &tampered_ct, &nonce1).is_err());
        let mut tampered_nonce = nonce1.clone();
        tampered_nonce[0] ^= 0x01;
        assert!(decrypt_secret(&key, 42, &ct1, &tampered_nonce).is_err());

        // Masked Debug hygiene.
        assert_eq!(format!("{secret:?}"), "TotpSecret(***)");
        assert_eq!(format!("{key:?}"), "MfaEncryptionKey(***)");
    }

    #[test]
    fn recovery_codes_generation_normalization_constant_time_match_and_debug() {
        let codes = generate_recovery_codes().expect("generate recovery codes");
        assert_eq!(codes.expose().len(), 8);
        assert_eq!(format!("{codes:?}"), "GeneratedRecoveryCodes(***)");

        let mut normalized_set = std::collections::HashSet::new();
        let mut stored_rows = Vec::new();
        for (idx, code) in codes.expose().iter().enumerate() {
            assert_eq!(code.len(), 11);
            assert_eq!(code.as_bytes()[5], b'-');
            let norm = normalize_recovery_code(code).expect("valid generated code");
            assert_eq!(norm.len(), 10);
            assert!(normalized_set.insert(norm.clone()));
            stored_rows.push((i64::try_from(idx + 1).unwrap(), hash_recovery_code(&norm)));
        }

        let target_raw = &codes.expose()[3];
        let lowercase_spaced = format!("  {}  ", target_raw.to_ascii_lowercase().replace('-', " "));
        let normalized_input = normalize_recovery_code(&lowercase_spaced).expect("normalized");
        let candidate_hash = hash_recovery_code(&normalized_input);

        let refs = stored_rows
            .iter()
            .map(|(id, h)| (*id, h.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            match_recovery_code_hash(&candidate_hash, refs.iter().copied()),
            Some(4)
        );

        let wrong_hash = hash_recovery_code("AAAAAAAAAA");
        assert_eq!(match_recovery_code_hash(&wrong_hash, refs), None);
        assert_eq!(normalize_recovery_code("short"), None);
        assert_eq!(normalize_recovery_code("ABCD!-EFGH1"), None);
    }
}
