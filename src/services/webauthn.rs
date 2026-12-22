//! Pure-Rust WebAuthn (FIDO2) passkey registration, authentication, and management service.
//!
//! Uses `aws-lc-rs` (ES256 P-256, RS256 RSA, EdDSA Ed25519) with a strict, bounded RFC 8949
//! CBOR decoder — requiring zero additional third-party cryptography or CBOR crates.

use aws_lc_rs::{
    constant_time::verify_slices_are_equal,
    digest::{digest, SHA256},
    signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1, ED25519, RSA_PKCS1_2048_8192_SHA256},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{Duration, Utc};
use loco_rs::prelude::*;
use rand::{rngs::OsRng, TryRngCore};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, ConnectionTrait, DbBackend,
    EntityTrait, IntoActiveModel, QueryFilter, Statement,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    authz::AccountStatus,
    errors::AppError,
    models::{
        _entities::{user_passkeys, users, webauthn_challenges},
        user_oauth_identities, user_passkeys as passkey_model, user_sessions, users as user_model,
    },
    services::{
        account_sessions::{self, AuthStrength, SessionPlacement},
        begin_locking_tx,
        identity::{db_now, ensure_active_status, preverify_password_for_step_up, LoginResult},
        step_up::{self, StepUpAction},
    },
    settings::{normalize_origin, AppSettings},
};

const CHALLENGE_LEN: usize = 32;
const MIN_AUTH_DATA_LEN: usize = 37;
const MAX_CBOR_DEPTH: u8 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
enum CborValue {
    Int(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<CborValue>),
    Map(Vec<(CborValue, CborValue)>),
    Bool(bool),
    Null,
}

fn read_cbor_uint(bytes: &[u8], pos: &mut usize, additional: u8) -> Result<u64, AppError> {
    match additional {
        0..=23 => Ok(u64::from(additional)),
        24 => {
            let b = *bytes.get(*pos).ok_or(AppError::InvalidWebAuthnResponse)?;
            *pos += 1;
            Ok(u64::from(b))
        }
        25 => {
            let slice = bytes
                .get(*pos..*pos + 2)
                .ok_or(AppError::InvalidWebAuthnResponse)?;
            *pos += 2;
            Ok(u64::from(u16::from_be_bytes([slice[0], slice[1]])))
        }
        26 => {
            let slice = bytes
                .get(*pos..*pos + 4)
                .ok_or(AppError::InvalidWebAuthnResponse)?;
            *pos += 4;
            Ok(u64::from(u32::from_be_bytes([
                slice[0], slice[1], slice[2], slice[3],
            ])))
        }
        27 => {
            let slice = bytes
                .get(*pos..*pos + 8)
                .ok_or(AppError::InvalidWebAuthnResponse)?;
            *pos += 8;
            Ok(u64::from_be_bytes([
                slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
            ]))
        }
        _ => Err(AppError::InvalidWebAuthnResponse),
    }
}

fn decode_cbor_item(bytes: &[u8], pos: &mut usize, depth: u8) -> Result<CborValue, AppError> {
    if depth > MAX_CBOR_DEPTH {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let initial = *bytes.get(*pos).ok_or(AppError::InvalidWebAuthnResponse)?;
    *pos += 1;
    let major = initial >> 5;
    let additional = initial & 0x1f;
    match major {
        0 => {
            let u = read_cbor_uint(bytes, pos, additional)?;
            i64::try_from(u)
                .map(CborValue::Int)
                .map_err(|_| AppError::InvalidWebAuthnResponse)
        }
        1 => {
            let u = read_cbor_uint(bytes, pos, additional)?;
            let val = i128::from(-1) - i128::from(u);
            i64::try_from(val)
                .map(CborValue::Int)
                .map_err(|_| AppError::InvalidWebAuthnResponse)
        }
        2 => {
            let len = usize::try_from(read_cbor_uint(bytes, pos, additional)?)
                .map_err(|_| AppError::InvalidWebAuthnResponse)?;
            let slice = bytes
                .get(*pos..*pos + len)
                .ok_or(AppError::InvalidWebAuthnResponse)?;
            *pos += len;
            Ok(CborValue::Bytes(slice.to_vec()))
        }
        3 => {
            let len = usize::try_from(read_cbor_uint(bytes, pos, additional)?)
                .map_err(|_| AppError::InvalidWebAuthnResponse)?;
            let slice = bytes
                .get(*pos..*pos + len)
                .ok_or(AppError::InvalidWebAuthnResponse)?;
            *pos += len;
            let text = std::str::from_utf8(slice).map_err(|_| AppError::InvalidWebAuthnResponse)?;
            Ok(CborValue::Text(text.to_string()))
        }
        4 => {
            let count = usize::try_from(read_cbor_uint(bytes, pos, additional)?)
                .map_err(|_| AppError::InvalidWebAuthnResponse)?;
            if count > bytes.len().saturating_sub(*pos) {
                return Err(AppError::InvalidWebAuthnResponse);
            }
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(decode_cbor_item(bytes, pos, depth + 1)?);
            }
            Ok(CborValue::Array(items))
        }
        5 => {
            let count = usize::try_from(read_cbor_uint(bytes, pos, additional)?)
                .map_err(|_| AppError::InvalidWebAuthnResponse)?;
            if count.saturating_mul(2) > bytes.len().saturating_sub(*pos) {
                return Err(AppError::InvalidWebAuthnResponse);
            }
            let mut entries = Vec::with_capacity(count);
            for _ in 0..count {
                let k = decode_cbor_item(bytes, pos, depth + 1)?;
                let v = decode_cbor_item(bytes, pos, depth + 1)?;
                entries.push((k, v));
            }
            Ok(CborValue::Map(entries))
        }
        7 => match additional {
            20 => Ok(CborValue::Bool(false)),
            21 => Ok(CborValue::Bool(true)),
            22 | 23 => Ok(CborValue::Null),
            _ => Err(AppError::InvalidWebAuthnResponse),
        },
        _ => Err(AppError::InvalidWebAuthnResponse),
    }
}

fn cbor_map_get<'a>(
    entries: &'a [(CborValue, CborValue)],
    key_text: &str,
) -> Option<&'a CborValue> {
    entries.iter().find_map(|(k, v)| match k {
        CborValue::Text(s) if s == key_text => Some(v),
        _ => None,
    })
}

fn cbor_map_int_key(entries: &[(CborValue, CborValue)], key_int: i64) -> Option<&CborValue> {
    entries.iter().find_map(|(k, v)| match k {
        CborValue::Int(i) if *i == key_int => Some(v),
        _ => None,
    })
}

#[derive(Debug, Clone)]
enum ParsedCoseKey {
    Es256 { sec1_uncompressed: Vec<u8> },
    Ed25519 { public_bytes: Vec<u8> },
    Rs256 { der_rsa_public_key: Vec<u8> },
}

fn encode_der_length(buf: &mut Vec<u8>, len: usize) {
    if len < 0x80 {
        buf.push(u8::try_from(len).expect("len < 128"));
    } else {
        let bytes = len.to_be_bytes();
        let trimmed: Vec<u8> = bytes.into_iter().skip_while(|&b| b == 0).collect();
        buf.push(0x80 | u8::try_from(trimmed.len()).expect("len <= 8"));
        buf.extend_from_slice(&trimmed);
    }
}

fn encode_der_integer(out: &mut Vec<u8>, unsigned_be: &[u8]) {
    let trimmed = unsigned_be
        .iter()
        .position(|&b| b != 0)
        .map_or(&unsigned_be[unsigned_be.len().saturating_sub(1)..], |i| {
            &unsigned_be[i..]
        });
    let mut body = Vec::with_capacity(trimmed.len() + 1);
    if trimmed.first().is_none_or(|b| b & 0x80 != 0) {
        body.push(0x00);
    }
    body.extend_from_slice(trimmed);
    out.push(0x02);
    encode_der_length(out, body.len());
    out.extend_from_slice(&body);
}

fn encode_rsa_public_key_der(n: &[u8], e: &[u8]) -> Result<Vec<u8>, AppError> {
    if n.len() < 128 || n.len() > 1024 || e.is_empty() || e.len() > 16 {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let mut inner = Vec::with_capacity(n.len() + e.len() + 16);
    encode_der_integer(&mut inner, n);
    encode_der_integer(&mut inner, e);
    let mut seq = Vec::with_capacity(inner.len() + 8);
    seq.push(0x30);
    encode_der_length(&mut seq, inner.len());
    seq.extend_from_slice(&inner);
    Ok(seq)
}

fn parse_cose_key(bytes: &[u8]) -> Result<ParsedCoseKey, AppError> {
    let mut pos = 0usize;
    let val = decode_cbor_item(bytes, &mut pos, 0)?;
    if pos != bytes.len() {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let CborValue::Map(entries) = val else {
        return Err(AppError::InvalidWebAuthnResponse);
    };
    let kty = match cbor_map_int_key(&entries, 1) {
        Some(CborValue::Int(v)) => *v,
        _ => return Err(AppError::InvalidWebAuthnResponse),
    };
    let alg = match cbor_map_int_key(&entries, 3) {
        Some(CborValue::Int(v)) => *v,
        _ => return Err(AppError::InvalidWebAuthnResponse),
    };

    match (kty, alg) {
        // EC2 P-256 / ES256 (-7)
        (2, -7) => {
            let crv = match cbor_map_int_key(&entries, -1) {
                Some(CborValue::Int(v)) => *v,
                _ => return Err(AppError::InvalidWebAuthnResponse),
            };
            if crv != 1 {
                return Err(AppError::InvalidWebAuthnResponse);
            }
            let x = match cbor_map_int_key(&entries, -2) {
                Some(CborValue::Bytes(b)) if b.len() == 32 => b,
                _ => return Err(AppError::InvalidWebAuthnResponse),
            };
            let y = match cbor_map_int_key(&entries, -3) {
                Some(CborValue::Bytes(b)) if b.len() == 32 => b,
                _ => return Err(AppError::InvalidWebAuthnResponse),
            };
            let mut sec1 = Vec::with_capacity(65);
            sec1.push(0x04);
            sec1.extend_from_slice(x);
            sec1.extend_from_slice(y);
            Ok(ParsedCoseKey::Es256 {
                sec1_uncompressed: sec1,
            })
        }
        // OKP Ed25519 / EdDSA (-8)
        (1, -8) => {
            let crv = match cbor_map_int_key(&entries, -1) {
                Some(CborValue::Int(v)) => *v,
                _ => return Err(AppError::InvalidWebAuthnResponse),
            };
            if crv != 6 {
                return Err(AppError::InvalidWebAuthnResponse);
            }
            let x = match cbor_map_int_key(&entries, -2) {
                Some(CborValue::Bytes(b)) if b.len() == 32 => b.clone(),
                _ => return Err(AppError::InvalidWebAuthnResponse),
            };
            Ok(ParsedCoseKey::Ed25519 { public_bytes: x })
        }
        // RSA / RS256 (-257)
        (3, -257) => {
            let n = match cbor_map_int_key(&entries, -1) {
                Some(CborValue::Bytes(b)) => b,
                _ => return Err(AppError::InvalidWebAuthnResponse),
            };
            let e = match cbor_map_int_key(&entries, -2) {
                Some(CborValue::Bytes(b)) => b,
                _ => return Err(AppError::InvalidWebAuthnResponse),
            };
            let der_rsa_public_key = encode_rsa_public_key_der(n, e)?;
            Ok(ParsedCoseKey::Rs256 { der_rsa_public_key })
        }
        _ => Err(AppError::InvalidWebAuthnResponse),
    }
}

pub(crate) fn decode_b64url(raw: &str) -> Result<Vec<u8>, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() % 4 == 1
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    URL_SAFE_NO_PAD
        .decode(trimmed)
        .map_err(|_| AppError::InvalidWebAuthnResponse)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(default)]
    cross_origin: Option<bool>,
}

fn verify_client_data(
    client_data_bytes: &[u8],
    expected_type: &str,
    expected_challenge: &[u8],
    allowed_origins: &[String],
) -> Result<(), AppError> {
    let cd: ClientData =
        serde_json::from_slice(client_data_bytes).map_err(|_| AppError::InvalidWebAuthnResponse)?;
    if cd.kind != expected_type {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    if cd.cross_origin == Some(true) {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let received_challenge = decode_b64url(&cd.challenge)?;
    if verify_slices_are_equal(&received_challenge, expected_challenge).is_err() {
        return Err(AppError::WebAuthnChallengeInvalid);
    }
    let norm_origin = normalize_origin(&cd.origin).ok_or(AppError::InvalidWebAuthnResponse)?;
    if !allowed_origins
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&norm_origin))
    {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    Ok(())
}

struct ParsedAuthData<'a> {
    flags: u8,
    sign_count: u32,
    attested_aaguid: Option<Uuid>,
    attested_cred_id: Option<&'a [u8]>,
    attested_public_key_cose: Option<&'a [u8]>,
}

fn parse_auth_data<'a>(
    auth_data: &'a [u8],
    rp_id: &str,
    expect_attested: bool,
) -> Result<ParsedAuthData<'a>, AppError> {
    if auth_data.len() < MIN_AUTH_DATA_LEN {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let expected_rp_hash = digest(&SHA256, rp_id.as_bytes());
    if verify_slices_are_equal(&auth_data[..32], expected_rp_hash.as_ref()).is_err() {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let flags = auth_data[32];
    if flags & 0x01 == 0 {
        // UP bit must be set.
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let sign_count =
        u32::from_be_bytes([auth_data[33], auth_data[34], auth_data[35], auth_data[36]]);
    if !expect_attested {
        return Ok(ParsedAuthData {
            flags,
            sign_count,
            attested_aaguid: None,
            attested_cred_id: None,
            attested_public_key_cose: None,
        });
    }
    if flags & 0x40 == 0 {
        // AT bit required during registration.
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let rest = &auth_data[37..];
    if rest.len() < 18 {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let mut aaguid_bytes = [0u8; 16];
    aaguid_bytes.copy_from_slice(&rest[..16]);
    let cred_len = usize::from(u16::from_be_bytes([rest[16], rest[17]]));
    if cred_len == 0 || cred_len > 1023 || rest.len() < 18 + cred_len {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let cred_id = &rest[18..18 + cred_len];
    let cose_slice = &rest[18 + cred_len..];
    let mut pos = 0usize;
    let _ = decode_cbor_item(cose_slice, &mut pos, 0)?;
    if pos == 0 {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    Ok(ParsedAuthData {
        flags,
        sign_count,
        attested_aaguid: Some(Uuid::from_bytes(aaguid_bytes)),
        attested_cred_id: Some(cred_id),
        attested_public_key_cose: Some(&cose_slice[..pos]),
    })
}

fn verify_signature(
    cose_bytes: &[u8],
    auth_data: &[u8],
    client_data_json: &[u8],
    signature: &[u8],
) -> Result<(), AppError> {
    let parsed_key = parse_cose_key(cose_bytes)?;
    let cd_hash = digest(&SHA256, client_data_json);
    let mut signed = Vec::with_capacity(auth_data.len() + 32);
    signed.extend_from_slice(auth_data);
    signed.extend_from_slice(cd_hash.as_ref());

    let ok = match parsed_key {
        ParsedCoseKey::Es256 { sec1_uncompressed } => {
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, sec1_uncompressed)
                .verify(&signed, signature)
                .is_ok()
        }
        ParsedCoseKey::Ed25519 { public_bytes } => UnparsedPublicKey::new(&ED25519, public_bytes)
            .verify(&signed, signature)
            .is_ok(),
        ParsedCoseKey::Rs256 { der_rsa_public_key } => {
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, der_rsa_public_key)
                .verify(&signed, signature)
                .is_ok()
        }
    };
    if ok {
        Ok(())
    } else {
        Err(AppError::InvalidCredentials)
    }
}

fn generate_challenge() -> Result<[u8; CHALLENGE_LEN], AppError> {
    let mut buf = [0u8; CHALLENGE_LEN];
    OsRng
        .try_fill_bytes(&mut buf)
        .map_err(|e| AppError::Internal(format!("OS RNG failed for WebAuthn challenge: {e}")))?;
    Ok(buf)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RpEntityJson {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserEntityJson {
    pub id: String,
    pub name: String,
    pub display_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredParamJson {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub alg: i32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DescriptorJson {
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub transports: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticatorSelectionJson {
    pub resident_key: &'static str,
    pub require_resident_key: bool,
    pub user_verification: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreationOptionsJson {
    pub rp: RpEntityJson,
    pub user: UserEntityJson,
    pub challenge: String,
    pub pub_key_cred_params: Vec<CredParamJson>,
    pub timeout: u64,
    pub attestation: &'static str,
    pub exclude_credentials: Vec<DescriptorJson>,
    pub authenticator_selection: AuthenticatorSelectionJson,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestOptionsJson {
    pub challenge: String,
    pub rp_id: String,
    pub timeout: u64,
    pub user_verification: &'static str,
    pub allow_credentials: Vec<DescriptorJson>,
}

pub struct RegistrationChallengeResult {
    pub challenge_id: Uuid,
    pub options: CreationOptionsJson,
}

pub struct AuthenticationChallengeResult {
    pub challenge_id: Uuid,
    pub options: RequestOptionsJson,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationAttestationResponse {
    #[serde(rename = "clientDataJSON")]
    pub client_data_json: String,
    pub attestation_object: String,
    #[serde(default)]
    pub transports: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationCredentialPayload {
    pub id: String,
    pub raw_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub response: RegistrationAttestationResponse,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticationAssertionResponse {
    #[serde(rename = "clientDataJSON")]
    pub client_data_json: String,
    pub authenticator_data: String,
    pub signature: String,
    #[serde(default)]
    pub user_handle: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthenticationCredentialPayload {
    pub id: String,
    pub raw_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub response: AuthenticationAssertionResponse,
}

fn normalize_transports(raw: &[String]) -> Vec<String> {
    const ALLOWED: [&str; 6] = ["usb", "nfc", "ble", "smart-card", "hybrid", "internal"];
    let mut out = Vec::new();
    for item in raw {
        let lower = item.trim().to_ascii_lowercase();
        if ALLOWED.contains(&lower.as_str()) && !out.contains(&lower) {
            out.push(lower);
        }
    }
    out
}

fn normalize_nickname(raw: Option<&str>, fallback: Option<&str>) -> Result<String, AppError> {
    let candidate = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(fallback)
        .unwrap_or("Passkey");
    if candidate.chars().any(|c| c.is_control()) {
        return Err(AppError::validation(
            "nickname",
            "invalid",
            "Passkey nickname must not contain control characters.",
        ));
    }
    let count = candidate.chars().count();
    if !(1..=80).contains(&count) {
        return Err(AppError::validation(
            "nickname",
            "length",
            "Passkey nickname must be between 1 and 80 characters.",
        ));
    }
    Ok(candidate.to_string())
}

async fn burn_challenge_atomic<C: ConnectionTrait>(
    db: &C,
    challenge_id: Uuid,
    kind: &str,
    expected_user_id: Option<i64>,
) -> Result<webauthn_challenges::Model, AppError> {
    let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE webauthn_challenges \
         SET consumed_at = now() \
         WHERE challenge_id = $1 \
           AND kind = $2 \
           AND ($3::bigint IS NULL OR user_id = $3::bigint) \
           AND consumed_at IS NULL \
           AND expires_at > now() \
         RETURNING id, challenge_id, user_id, kind, user_verification, \
                   challenge_bytes, expires_at, consumed_at, created_at",
        [challenge_id.into(), kind.into(), expected_user_id.into()],
    );
    webauthn_challenges::Entity::find()
        .from_raw_sql(stmt)
        .one(db)
        .await?
        .ok_or(AppError::WebAuthnChallengeInvalid)
}

/// Begin WebAuthn passkey registration for the authenticated active user after unified step-up.
///
/// # Errors
/// `Unauthorized`, `AccountSuspended`/`AccountDeactivated`/`PasskeyLimitReached`,
/// `StepUpRequired`/`StepUpInvalid`, or database failures.
pub async fn begin_registration(
    ctx: &AppContext,
    actor: &crate::authz::Actor,
    actor_tv: i32,
    session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
) -> Result<RegistrationChallengeResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = user_model::Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    if locked.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    let tx_now = db_now(&tx).await?;
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }

    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        StepUpAction::PasskeyRegister,
        None,
        step_up_token,
        preverified.as_ref(),
    )
    .await?;

    let existing = passkey_model::Model::list_active_for_user(&tx, locked.id).await?;
    if existing.len() >= passkey_model::MAX_PASSKEYS_PER_USER {
        return Err(AppError::PasskeyLimitReached {
            limit: passkey_model::MAX_PASSKEYS_PER_USER,
        });
    }
    let challenge_bytes = generate_challenge()?;
    let challenge_id = Uuid::new_v4();
    let expires_at =
        tx_now + Duration::seconds(settings.auth_session.webauthn_challenge_ttl_seconds);

    webauthn_challenges::ActiveModel {
        challenge_id: Set(challenge_id),
        user_id: Set(Some(locked.id)),
        kind: Set("registration".to_string()),
        user_verification: Set("preferred".to_string()),
        challenge_bytes: Set(challenge_bytes.to_vec()),
        expires_at: Set(expires_at),
        consumed_at: Set(None),
        created_at: Set(tx_now),
        ..Default::default()
    }
    .insert(&tx)
    .await?;
    tx.commit().await?;

    let exclude_credentials = existing
        .into_iter()
        .map(|k| {
            let transports =
                serde_json::from_value::<Vec<String>>(k.transports).unwrap_or_default();
            DescriptorJson {
                kind: "public-key",
                id: k.credential_id_b64url,
                transports,
            }
        })
        .collect();

    Ok(RegistrationChallengeResult {
        challenge_id,
        options: CreationOptionsJson {
            rp: RpEntityJson {
                id: settings.auth_session.effective_webauthn_rp_id(&settings),
                name: settings.auth_session.webauthn_rp_name.clone(),
            },
            user: UserEntityJson {
                id: URL_SAFE_NO_PAD.encode(locked.pid.as_bytes()),
                name: locked.email,
                display_name: locked.name,
            },
            challenge: URL_SAFE_NO_PAD.encode(challenge_bytes),
            pub_key_cred_params: vec![
                CredParamJson {
                    kind: "public-key",
                    alg: -7,
                },
                CredParamJson {
                    kind: "public-key",
                    alg: -257,
                },
                CredParamJson {
                    kind: "public-key",
                    alg: -8,
                },
            ],
            timeout: 60_000,
            attestation: "none",
            exclude_credentials,
            authenticator_selection: AuthenticatorSelectionJson {
                resident_key: "preferred",
                require_resident_key: false,
                user_verification: "preferred",
            },
        },
    })
}

/// Complete WebAuthn registration, validate signature-capable COSE key and attestation, and persist passkey.
///
/// # Errors
/// `WebAuthnChallengeInvalid`, `InvalidWebAuthnResponse`, `PasskeyLimitReached`, or database errors.
pub async fn finish_registration(
    ctx: &AppContext,
    user: &users::Model,
    challenge_id: Uuid,
    nickname: Option<&str>,
    credential: &RegistrationCredentialPayload,
) -> Result<user_passkeys::Model, AppError> {
    if credential.kind != "public-key" || credential.id != credential.raw_id {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let cred_id_bytes = decode_b64url(&credential.id)?;
    let client_data_bytes = decode_b64url(&credential.response.client_data_json)?;
    let attestation_bytes = decode_b64url(&credential.response.attestation_object)?;

    let mut cbor_pos = 0usize;
    let att_val = decode_cbor_item(&attestation_bytes, &mut cbor_pos, 0)?;
    if cbor_pos != attestation_bytes.len() {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let CborValue::Map(att_entries) = att_val else {
        return Err(AppError::InvalidWebAuthnResponse);
    };
    let Some(CborValue::Bytes(auth_data)) = cbor_map_get(&att_entries, "authData") else {
        return Err(AppError::InvalidWebAuthnResponse);
    };

    let settings = AppSettings::get(ctx)?;
    let rp_id = settings.auth_session.effective_webauthn_rp_id(&settings);
    let allowed_origins = settings
        .auth_session
        .effective_webauthn_origins(&settings, &ctx.config);
    let parsed = parse_auth_data(auth_data, &rp_id, true)?;
    let Some(attested_cred_id) = parsed.attested_cred_id else {
        return Err(AppError::InvalidWebAuthnResponse);
    };
    if attested_cred_id != cred_id_bytes.as_slice() {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let Some(cose_bytes) = parsed.attested_public_key_cose else {
        return Err(AppError::InvalidWebAuthnResponse);
    };
    let _ = parse_cose_key(cose_bytes)?;

    let transports = normalize_transports(&credential.response.transports);
    let backup_eligible = parsed.flags & 0x08 != 0;
    let backup_state = parsed.flags & 0x10 != 0;

    // Burn challenge atomically before verification so failed attempts can never replay it.
    let challenge =
        burn_challenge_atomic(&ctx.db, challenge_id, "registration", Some(user.id)).await?;
    if challenge.user_verification == "required" && (parsed.flags & 0x04 == 0) {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    verify_client_data(
        &client_data_bytes,
        "webauthn.create",
        &challenge.challenge_bytes,
        &allowed_origins,
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked_user) = user_model::Model::find_by_id_for_update(&tx, user.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked_user.token_version != user.token_version {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked_user.account_status()?)?;
    if locked_user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    let active_keys = passkey_model::Model::list_active_for_user(&tx, locked_user.id).await?;
    if active_keys.len() >= passkey_model::MAX_PASSKEYS_PER_USER {
        return Err(AppError::PasskeyLimitReached {
            limit: passkey_model::MAX_PASSKEYS_PER_USER,
        });
    }

    let tmp_model_for_label = user_passkeys::Model {
        id: 0,
        pid: Uuid::nil(),
        user_id: user.id,
        credential_id: cred_id_bytes.clone(),
        credential_id_b64url: credential.id.clone(),
        public_key_cose: cose_bytes.to_vec(),
        sign_count: i64::from(parsed.sign_count),
        aaguid: parsed.attested_aaguid,
        backup_eligible,
        backup_state,
        transports: serde_json::json!(transports),
        nickname: String::new(),
        last_used_at: None,
        revoked_at: None,
        created_at: Utc::now().fixed_offset(),
        updated_at: Utc::now().fixed_offset(),
    };
    let resolved_nickname = normalize_nickname(nickname, tmp_model_for_label.provider_name())?;

    let saved = user_passkeys::ActiveModel {
        pid: Set(Uuid::new_v4()),
        user_id: Set(user.id),
        credential_id: Set(cred_id_bytes),
        credential_id_b64url: Set(credential.id.clone()),
        public_key_cose: Set(cose_bytes.to_vec()),
        sign_count: Set(i64::from(parsed.sign_count)),
        aaguid: Set(parsed.attested_aaguid),
        backup_eligible: Set(backup_eligible),
        backup_state: Set(backup_state),
        transports: Set(serde_json::json!(transports)),
        nickname: Set(resolved_nickname),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    tx.commit().await?;
    Ok(saved)
}

/// Begin a User-Verified (`UV = required`) passkey assertion ceremony scoped exclusively to `user`.
///
/// # Errors
/// `AccountSuspended`/`AccountDeactivated`, `PasskeyNotFound`, or database/RNG failures.
pub async fn begin_step_up_authentication(
    ctx: &AppContext,
    user: &users::Model,
) -> Result<AuthenticationChallengeResult, AppError> {
    begin_user_bound_authentication(ctx, user, "step_up").await
}

/// Begin the passkey re-authentication of a member that is privileged now
/// (ADR-multi-account 3.7): a challenge of kind `authentication` bound to `user`, user
/// verification required, and the user's active passkeys in `allowCredentials`.
///
/// # Errors
/// `AccountSuspended`/`AccountDeactivated`, `PasskeyNotFound`, or database/RNG failures.
pub async fn begin_reauth_authentication(
    ctx: &AppContext,
    user: &users::Model,
) -> Result<AuthenticationChallengeResult, AppError> {
    begin_user_bound_authentication(ctx, user, "authentication").await
}

/// A challenge of `kind` bound to `user` with `UV = required` that lists the user's active
/// passkeys (step-up and the re-authentication of a privileged member).
async fn begin_user_bound_authentication(
    ctx: &AppContext,
    user: &users::Model,
    kind: &str,
) -> Result<AuthenticationChallengeResult, AppError> {
    ensure_active_status(user.account_status()?)?;
    let settings = AppSettings::get(ctx)?;
    let active_keys = passkey_model::Model::list_active_for_user(&ctx.db, user.id).await?;
    if active_keys.is_empty() {
        return Err(AppError::PasskeyNotFound);
    }

    let challenge_bytes = generate_challenge()?;
    let challenge_id = Uuid::new_v4();
    let now = Utc::now().fixed_offset();
    let expires_at = now + Duration::seconds(settings.auth_session.webauthn_challenge_ttl_seconds);

    webauthn_challenges::ActiveModel {
        challenge_id: Set(challenge_id),
        user_id: Set(Some(user.id)),
        kind: Set(kind.to_string()),
        user_verification: Set("required".to_string()),
        challenge_bytes: Set(challenge_bytes.to_vec()),
        expires_at: Set(expires_at),
        consumed_at: Set(None),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await?;

    let allow_credentials = active_keys
        .into_iter()
        .map(|k| {
            let transports =
                serde_json::from_value::<Vec<String>>(k.transports).unwrap_or_default();
            DescriptorJson {
                kind: "public-key",
                id: k.credential_id_b64url,
                transports,
            }
        })
        .collect();

    Ok(AuthenticationChallengeResult {
        challenge_id,
        options: RequestOptionsJson {
            challenge: URL_SAFE_NO_PAD.encode(challenge_bytes),
            rp_id: settings.auth_session.effective_webauthn_rp_id(&settings),
            timeout: 60_000,
            user_verification: "required",
            allow_credentials,
        },
    })
}

/// Verify an explicit WebAuthn passkey step-up assertion requiring strict `UV = 1` and exact
/// ownership by `actor_id`, consuming the challenge and returning the locked user model.
///
/// # Errors
/// `Unauthorized`, `InvalidWebAuthnResponse`, `WebAuthnChallengeInvalid`, `PasskeyNotFound`,
/// `InvalidCredentials`, `AccountSuspended`/`AccountDeactivated`, `EmailNotVerified`.
pub async fn verify_user_step_up_assertion(
    ctx: &AppContext,
    actor_id: i64,
    actor_tv: i32,
    challenge_id: Uuid,
    credential: &AuthenticationCredentialPayload,
) -> Result<users::Model, AppError> {
    if credential.kind != "public-key" || credential.id != credential.raw_id {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let cred_id_bytes = decode_b64url(&credential.id)?;
    let client_data_bytes = decode_b64url(&credential.response.client_data_json)?;
    let auth_data = decode_b64url(&credential.response.authenticator_data)?;
    let signature = decode_b64url(&credential.response.signature)?;
    let user_handle_bytes = match credential.response.user_handle.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(decode_b64url(raw)?),
        _ => None,
    };

    let settings = AppSettings::get(ctx)?;
    let rp_id = settings.auth_session.effective_webauthn_rp_id(&settings);
    let allowed_origins = settings
        .auth_session
        .effective_webauthn_origins(&settings, &ctx.config);
    let parsed_auth = parse_auth_data(&auth_data, &rp_id, false)?;
    let challenge = burn_challenge_atomic(&ctx.db, challenge_id, "step_up", Some(actor_id)).await?;
    if challenge.user_verification != "required" {
        return Err(AppError::WebAuthnChallengeInvalid);
    }
    if parsed_auth.flags & 0x04 == 0 {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    verify_client_data(
        &client_data_bytes,
        "webauthn.get",
        &challenge.challenge_bytes,
        &allowed_origins,
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = db_now(&tx).await?;
    let Some(user) = user_model::Model::find_by_id_for_update(&tx, actor_id).await? else {
        return Err(AppError::Unauthorized);
    };
    let Some(passkey) = user_passkeys::Entity::find()
        .filter(user_passkeys::Column::CredentialId.eq(cred_id_bytes))
        .filter(user_passkeys::Column::UserId.eq(actor_id))
        .filter(user_passkeys::Column::RevokedAt.is_null())
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        return Err(AppError::PasskeyNotFound);
    };
    if user.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    if let Some(uh) = user_handle_bytes {
        if uh.as_slice() != user.pid.as_bytes() {
            return Err(AppError::InvalidCredentials);
        }
    }
    ensure_active_status(user.account_status()?)?;
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    verify_signature(
        &passkey.public_key_cose,
        &auth_data,
        &client_data_bytes,
        &signature,
    )?;

    let new_sign_count = i64::from(parsed_auth.sign_count);
    if (passkey.sign_count > 0 || new_sign_count > 0) && new_sign_count <= passkey.sign_count {
        return Err(AppError::InvalidCredentials);
    }

    let backup_eligible = parsed_auth.flags & 0x08 != 0;
    let backup_state = parsed_auth.flags & 0x10 != 0;
    let mut pk_am = passkey.into_active_model();
    pk_am.sign_count = Set(new_sign_count.max(0));
    pk_am.backup_eligible = Set(backup_eligible);
    pk_am.backup_state = Set(backup_state);
    pk_am.last_used_at = Set(Some(tx_now));
    pk_am.updated_at = Set(tx_now);
    pk_am.update(&tx).await?;
    tx.commit().await?;
    Ok(user)
}

/// Begin WebAuthn authentication ceremony (discoverable / Conditional UI compatible).
///
/// # Errors
/// Database or RNG failures.
pub async fn begin_authentication(
    ctx: &AppContext,
) -> Result<AuthenticationChallengeResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    let challenge_bytes = generate_challenge()?;
    let challenge_id = Uuid::new_v4();
    let now = Utc::now().fixed_offset();
    let expires_at = now + Duration::seconds(settings.auth_session.webauthn_challenge_ttl_seconds);

    webauthn_challenges::ActiveModel {
        challenge_id: Set(challenge_id),
        user_id: Set(None),
        kind: Set("authentication".to_string()),
        user_verification: Set("preferred".to_string()),
        challenge_bytes: Set(challenge_bytes.to_vec()),
        expires_at: Set(expires_at),
        consumed_at: Set(None),
        created_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await?;

    Ok(AuthenticationChallengeResult {
        challenge_id,
        options: RequestOptionsJson {
            challenge: URL_SAFE_NO_PAD.encode(challenge_bytes),
            rp_id: settings.auth_session.effective_webauthn_rp_id(&settings),
            timeout: 60_000,
            user_verification: "preferred",
            allow_credentials: Vec::new(),
        },
    })
}

/// Verify WebAuthn assertion and create an authenticated session with `auth_method = "passkey"`.
///
/// # Errors
/// `WebAuthnChallengeInvalid`, `InvalidWebAuthnResponse`, `PasskeyNotFound`, `InvalidCredentials`,
/// `AccountSuspended`, `AccountDeactivated`, `EmailNotVerified`.
pub async fn finish_authentication(
    ctx: &AppContext,
    challenge_id: Uuid,
    credential: &AuthenticationCredentialPayload,
    replaced_session_hash: Option<&str>,
    device_label: Option<&str>,
) -> Result<LoginResult, AppError> {
    finish_authentication_with_attempt(
        ctx,
        challenge_id,
        credential,
        &SessionPlacement::legacy(replaced_session_hash),
        device_label,
        None,
    )
    .await
}

/// Verify a passkey assertion and place the new session by `placement`
/// (ADR-multi-account 3.5.1, 3.7). A member privileged now is re-authenticated only with a
/// challenge bound to its user that requires user verification; any re-authentication must use
/// the member's own passkey. In add mode with a valid context a rejected assertion writes
/// `account_add_denied` (`invalid_webauthn_response`). Passkey sign-in does not check
/// `locked_until` (existing policy).
///
/// # Errors
/// `WebAuthnChallengeInvalid`, `InvalidWebAuthnResponse`, `PasskeyNotFound`, `InvalidCredentials`,
/// `AccountSuspended`, `AccountDeactivated`, `EmailNotVerified`, `ReauthAccountMismatch`, and the
/// placement errors of `account_sessions::place_new_session_in_tx`.
pub async fn finish_authentication_with_attempt(
    ctx: &AppContext,
    challenge_id: Uuid,
    credential: &AuthenticationCredentialPayload,
    placement: &SessionPlacement,
    device_label: Option<&str>,
    login_attempt_hash: Option<&str>,
) -> Result<LoginResult, AppError> {
    let result = verify_assertion_and_place(
        ctx,
        challenge_id,
        credential,
        placement,
        device_label,
        login_attempt_hash,
    )
    .await;
    if matches!(
        &result,
        Err(AppError::InvalidWebAuthnResponse
            | AppError::WebAuthnChallengeInvalid
            | AppError::PasskeyNotFound
            | AppError::InvalidCredentials)
    ) {
        account_sessions::deny_placement(ctx, placement, "invalid_webauthn_response", None).await;
    }
    result
}

async fn verify_assertion_and_place(
    ctx: &AppContext,
    challenge_id: Uuid,
    credential: &AuthenticationCredentialPayload,
    placement: &SessionPlacement,
    device_label: Option<&str>,
    login_attempt_hash: Option<&str>,
) -> Result<LoginResult, AppError> {
    if credential.kind != "public-key" || credential.id != credential.raw_id {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    let cred_id_bytes = decode_b64url(&credential.id)?;
    let client_data_bytes = decode_b64url(&credential.response.client_data_json)?;
    let auth_data = decode_b64url(&credential.response.authenticator_data)?;
    let signature = decode_b64url(&credential.response.signature)?;
    let user_handle_bytes = match credential.response.user_handle.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(decode_b64url(raw)?),
        _ => None,
    };

    let settings = AppSettings::get(ctx)?;
    let rp_id = settings.auth_session.effective_webauthn_rp_id(&settings);
    let allowed_origins = settings
        .auth_session
        .effective_webauthn_origins(&settings, &ctx.config);
    let parsed_auth = parse_auth_data(&auth_data, &rp_id, false)?;

    // A member privileged now is re-authenticated only with a challenge bound to its user that
    // requires user verification (ADR-multi-account 3.7, A4).
    let bound_user = account_sessions::privileged_reauth_user(&ctx.db, placement).await?;
    let challenge =
        burn_challenge_atomic(&ctx.db, challenge_id, "authentication", bound_user).await?;
    if bound_user.is_some() && challenge.user_verification != "required" {
        return Err(AppError::WebAuthnChallengeInvalid);
    }
    if challenge.user_verification == "required" && (parsed_auth.flags & 0x04 == 0) {
        return Err(AppError::InvalidWebAuthnResponse);
    }
    verify_client_data(
        &client_data_bytes,
        "webauthn.get",
        &challenge.challenge_bytes,
        &allowed_origins,
    )?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = db_now(&tx).await?;
    let Some(passkey_ro) = user_passkeys::Entity::find()
        .filter(user_passkeys::Column::CredentialId.eq(cred_id_bytes.clone()))
        .filter(user_passkeys::Column::RevokedAt.is_null())
        .one(&tx)
        .await?
    else {
        return Err(AppError::PasskeyNotFound);
    };

    let Some(user) = user_model::Model::find_by_id_for_update(&tx, passkey_ro.user_id).await?
    else {
        return Err(AppError::PasskeyNotFound);
    };
    let Some(passkey) = user_passkeys::Entity::find()
        .filter(user_passkeys::Column::Id.eq(passkey_ro.id))
        .filter(user_passkeys::Column::UserId.eq(user.id))
        .filter(user_passkeys::Column::RevokedAt.is_null())
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        return Err(AppError::PasskeyNotFound);
    };
    if let Some(uh) = user_handle_bytes {
        if uh.as_slice() != user.pid.as_bytes() {
            return Err(AppError::InvalidCredentials);
        }
    }
    match user.account_status()? {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    verify_signature(
        &passkey.public_key_cose,
        &auth_data,
        &client_data_bytes,
        &signature,
    )?;

    let new_sign_count = i64::from(parsed_auth.sign_count);
    if (passkey.sign_count > 0 || new_sign_count > 0) && new_sign_count <= passkey.sign_count {
        return Err(AppError::InvalidCredentials);
    }

    let backup_eligible = parsed_auth.flags & 0x08 != 0;
    let backup_state = parsed_auth.flags & 0x10 != 0;
    let mut pk_am = passkey.into_active_model();
    pk_am.sign_count = Set(new_sign_count.max(0));
    pk_am.backup_eligible = Set(backup_eligible);
    pk_am.backup_state = Set(backup_state);
    pk_am.last_used_at = Set(Some(tx_now));
    pk_am.updated_at = Set(tx_now);
    pk_am.update(&tx).await?;

    // A re-authentication names its member: another account's passkey re-enters nobody (MA-T3-12).
    if placement
        .reauth_target()
        .is_some_and(|target| target.user_id != user.id)
    {
        let user_id = user.id;
        drop(tx);
        account_sessions::record_placement_failure(
            ctx,
            placement,
            &AppError::ReauthAccountMismatch,
            user_id,
        )
        .await;
        return Err(AppError::ReauthAccountMismatch);
    }

    let mut u_am = user.into_active_model();
    u_am.failed_login_attempts = Set(0);
    u_am.last_login_at = Set(Some(tx_now));
    let updated_user = u_am.update(&tx).await?;

    let strength = if parsed_auth.flags & 0x04 != 0 {
        AuthStrength::PasskeyUv
    } else {
        AuthStrength::PasskeyNoUv
    };
    let user_id = updated_user.id;
    let placed = match account_sessions::place_new_session_in_tx(
        &tx,
        ctx,
        placement,
        updated_user,
        user_sessions::AUTH_METHOD_PASSKEY,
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
    Ok(placed.finish(ctx))
}

pub async fn rename_passkey(
    ctx: &AppContext,
    user_id: i64,
    passkey_pid: Uuid,
    nickname: &str,
) -> Result<user_passkeys::Model, AppError> {
    let cleaned = normalize_nickname(Some(nickname), None)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let tx_now = db_now(&tx).await?;
    let Some(existing) = user_passkeys::Entity::find()
        .filter(
            Condition::all()
                .add(user_passkeys::Column::UserId.eq(user_id))
                .add(user_passkeys::Column::Pid.eq(passkey_pid))
                .add(user_passkeys::Column::RevokedAt.is_null()),
        )
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        return Err(AppError::PasskeyNotFound);
    };
    let mut am = existing.into_active_model();
    am.nickname = Set(cleaned);
    am.updated_at = Set(tx_now);
    let saved = am.update(&tx).await?;
    tx.commit().await?;
    Ok(saved)
}

pub async fn revoke_passkey(
    ctx: &AppContext,
    actor: &crate::authz::Actor,
    actor_tv: i32,
    session_id: i64,
    passkey_pid: Uuid,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
) -> Result<(), AppError> {
    let settings = AppSettings::get(ctx)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(locked) = user_model::Model::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if locked.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    ensure_active_status(locked.account_status()?)?;
    let tx_now = db_now(&tx).await?;
    if locked.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }

    let target_scope = passkey_pid.to_string();
    step_up::authorize_in_tx(
        &tx,
        &settings,
        &locked,
        session_id,
        StepUpAction::PasskeyDelete,
        Some(&target_scope),
        step_up_token,
        preverified.as_ref(),
    )
    .await?;

    let Some(existing) = user_passkeys::Entity::find()
        .filter(
            Condition::all()
                .add(user_passkeys::Column::UserId.eq(actor.id))
                .add(user_passkeys::Column::Pid.eq(passkey_pid))
                .add(user_passkeys::Column::RevokedAt.is_null()),
        )
        .lock_exclusive()
        .one(&tx)
        .await?
    else {
        return Err(AppError::PasskeyNotFound);
    };

    // Atomic last-usable-credential guard under `users FOR UPDATE`.
    let active_passkeys = passkey_model::Model::count_active_for_user(&tx, actor.id).await?;
    let has_active_google = user_oauth_identities::Model::find_active_for_user_provider(
        &tx,
        actor.id,
        user_oauth_identities::PROVIDER_GOOGLE,
    )
    .await?
    .is_some();
    if locked.password.is_none() && !has_active_google && active_passkeys <= 1 {
        return Err(AppError::LastCredentialProtected);
    }

    let mut am = existing.into_active_model();
    am.revoked_at = Set(Some(tx_now));
    am.updated_at = Set(tx_now);
    am.update(&tx).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::{
        rand::SystemRandom,
        signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING},
    };

    use super::*;

    fn encode_cbor_bytes(b: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        if b.len() < 24 {
            out.push(0x40 | u8::try_from(b.len()).unwrap());
        } else if b.len() < 256 {
            out.push(0x58);
            out.push(u8::try_from(b.len()).unwrap());
        } else {
            out.push(0x59);
            out.extend_from_slice(&u16::try_from(b.len()).unwrap().to_be_bytes());
        }
        out.extend_from_slice(b);
        out
    }

    fn encode_cbor_text(s: &str) -> Vec<u8> {
        let b = s.as_bytes();
        let mut out = encode_cbor_bytes(b);
        out[0] = (out[0] & 0x1f) | 0x60;
        out
    }

    fn encode_cose_p256(pub_sec1: &[u8]) -> Vec<u8> {
        assert_eq!(pub_sec1.len(), 65);
        assert_eq!(pub_sec1[0], 0x04);
        let x = &pub_sec1[1..33];
        let y = &pub_sec1[33..65];
        // Map of 5 entries:
        // 1: 2 (EC2), 3: -7 (ES256), -1: 1 (P-256), -2: x, -3: y
        let mut out = vec![0xa5];
        // 1 -> 2
        out.extend_from_slice(&[0x01, 0x02]);
        // 3 -> -7 (major 1, additional 6 => 0x26)
        out.extend_from_slice(&[0x03, 0x26]);
        // -1 (0x20) -> 1
        out.extend_from_slice(&[0x20, 0x01]);
        // -2 (0x21) -> x
        out.push(0x21);
        out.extend_from_slice(&encode_cbor_bytes(x));
        // -3 (0x22) -> y
        out.push(0x22);
        out.extend_from_slice(&encode_cbor_bytes(y));
        out
    }

    #[test]
    fn cbor_cose_and_es256_signature_roundtrip() {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
        let kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref()).unwrap();
        let cose = encode_cose_p256(kp.public_key().as_ref());

        // Build synthetic attested authData
        let rp_id = "localhost";
        let rp_hash = digest(&SHA256, rp_id.as_bytes());
        let cred_id = b"synthetic-passkey-id-0123";
        let mut auth_data = Vec::new();
        auth_data.extend_from_slice(rp_hash.as_ref());
        auth_data.push(0x45); // UP | UV | AT
        auth_data.extend_from_slice(&1u32.to_be_bytes());
        auth_data.extend_from_slice(&[0u8; 16]); // aaguid
        auth_data.extend_from_slice(&u16::try_from(cred_id.len()).unwrap().to_be_bytes());
        auth_data.extend_from_slice(cred_id);
        auth_data.extend_from_slice(&cose);

        let parsed = parse_auth_data(&auth_data, rp_id, true).unwrap();
        assert_eq!(parsed.attested_cred_id, Some(cred_id.as_slice()));
        assert_eq!(parsed.attested_public_key_cose, Some(cose.as_slice()));

        // Verify assertion signature with P-256 keypair
        let challenge = b"test-challenge-32-bytes-01234567";
        let cd_json = serde_json::json!({
            "type": "webauthn.get",
            "challenge": URL_SAFE_NO_PAD.encode(challenge),
            "origin": "http://localhost:5173",
            "crossOrigin": false
        })
        .to_string();
        verify_client_data(
            cd_json.as_bytes(),
            "webauthn.get",
            challenge,
            &["http://localhost:5173".to_string()],
        )
        .unwrap();

        let mut assertion_auth_data = Vec::new();
        assertion_auth_data.extend_from_slice(rp_hash.as_ref());
        assertion_auth_data.push(0x05); // UP | UV
        assertion_auth_data.extend_from_slice(&2u32.to_be_bytes());

        let cd_hash = digest(&SHA256, cd_json.as_bytes());
        let mut to_sign = Vec::new();
        to_sign.extend_from_slice(&assertion_auth_data);
        to_sign.extend_from_slice(cd_hash.as_ref());
        let sig = kp.sign(&rng, &to_sign).unwrap();

        verify_signature(
            &cose,
            &assertion_auth_data,
            cd_json.as_bytes(),
            sig.as_ref(),
        )
        .unwrap();
        let mut tampered = sig.as_ref().to_vec();
        tampered[0] ^= 0xff;
        assert!(
            verify_signature(&cose, &assertion_auth_data, cd_json.as_bytes(), &tampered).is_err()
        );
    }

    #[test]
    fn b64url_rejects_padding_and_invalid_chars() {
        assert!(decode_b64url("YWJj").is_ok());
        assert!(decode_b64url("YWJj=").is_err());
        assert!(decode_b64url("a").is_err());
        assert!(decode_b64url("ab+c/d").is_err());
        let text_cbor = encode_cbor_text("packed");
        let mut pos = 0;
        assert_eq!(
            decode_cbor_item(&text_cbor, &mut pos, 0).unwrap(),
            CborValue::Text("packed".to_string())
        );
    }
}
