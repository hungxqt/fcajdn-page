//! Idempotent admin contribution writes (design 4.7, FR-PTS-24).
//!
//! Every admin write carries an idempotency key. The canonical `request_hash` binds the key to
//! the request: the same key with the same request replays the stored result, and the same key
//! with a different request is refused. The lookup runs before step-up (so a replay needs no
//! proof) and again under the ledger lock (so a concurrent duplicate never writes).

use sea_orm::{ConnectionTrait, DbErr};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{errors::AppError, models::contribution_operations};

/// The hashed form of an admin request: the operation, the ids in its path and the
/// post-validation input. The input struct serializes its fields in declaration order; the
/// step-up token and the idempotency key are never part of it.
#[derive(Debug, Serialize)]
pub struct CanonicalRequest<'a, T: Serialize> {
    pub operation: &'a str,
    pub path_ids: &'a [Uuid],
    pub input: &'a T,
}

/// `hex(sha256(serde_json::to_vec(&CanonicalRequest)))`.
///
/// # Errors
/// `AppError::Internal` when the input cannot be serialized.
pub fn request_hash<T: Serialize>(
    operation: &str,
    path_ids: &[Uuid],
    input: &T,
) -> Result<String, AppError> {
    let bytes = serde_json::to_vec(&CanonicalRequest {
        operation,
        path_ids,
        input,
    })
    .map_err(|e| AppError::Internal(format!("canonical request: {e}")))?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

/// De-duplicate and sort ids (member ids, evidence ids) for the canonical input.
#[must_use]
pub fn dedup_sorted(mut ids: Vec<Uuid>) -> Vec<Uuid> {
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Trim free text for the canonical input (`internal_reason`, `public_description`).
#[must_use]
pub fn trimmed(text: &str) -> String {
    text.trim().to_string()
}

/// Parse the required `idempotency_key` (a UUID v4).
///
/// # Errors
/// `400 idempotency_key required / invalid_uuid`.
pub fn parse_key(raw: Option<&str>) -> Result<Uuid, AppError> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(AppError::validation(
            "idempotency_key",
            "required",
            "An idempotency key is required.",
        ));
    };
    match Uuid::parse_str(raw) {
        Ok(key) if key.get_version_num() == 4 => Ok(key),
        _ => Err(AppError::validation(
            "idempotency_key",
            "invalid_uuid",
            "The idempotency key must be a UUID v4.",
        )),
    }
}

/// The stored outcome of an earlier operation with the same key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replay {
    pub operation_pid: Uuid,
    pub result: Value,
}

/// Look up `(actor_user_id, idempotency_key)`: the stored result for the same `request_hash`,
/// nothing for a new key.
///
/// # Errors
/// `409 idempotency_key_reused` for the same key with a different hash; a database error.
pub async fn lookup<C: ConnectionTrait>(
    db: &C,
    actor_user_id: i64,
    idempotency_key: Uuid,
    request_hash: &str,
) -> Result<Option<Replay>, AppError> {
    let found =
        contribution_operations::Model::find_by_actor_key(db, actor_user_id, idempotency_key)
            .await
            .map_err(|e: DbErr| AppError::from(e))?;
    match found {
        None => Ok(None),
        Some(op) if op.request_hash == request_hash => Ok(Some(Replay {
            operation_pid: op.pid,
            result: op.result,
        })),
        Some(_) => Err(AppError::IdempotencyKeyReused),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct Input {
        member_ids: Vec<Uuid>,
        points: i32,
        internal_reason: String,
        contributed_at: String,
    }

    fn input() -> Input {
        Input {
            member_ids: dedup_sorted(vec![
                Uuid::from_u128(3),
                Uuid::from_u128(1),
                Uuid::from_u128(3),
            ]),
            points: 40,
            internal_reason: trimmed("  Ran the venue  "),
            contributed_at: "2026-12-01T10:00:00Z".to_string(),
        }
    }

    #[test]
    fn the_canonical_hash_is_pinned() {
        let hash = request_hash("bulk_award", &[Uuid::from_u128(9)], &input()).unwrap();
        assert_eq!(
            hash, "ff9427defb3937ae0ec330e83b57bb441067cb689592567d4b78b1186c3909c6",
            "a field reorder or rename changes every stored request hash"
        );
        assert_eq!(hash.len(), 64);
    }

    #[test]
    fn ids_are_deduplicated_and_sorted_and_text_is_trimmed() {
        let a = input();
        assert_eq!(a.member_ids, vec![Uuid::from_u128(1), Uuid::from_u128(3)]);
        assert_eq!(a.internal_reason, "Ran the venue");
        let b = Input {
            member_ids: dedup_sorted(vec![Uuid::from_u128(1), Uuid::from_u128(3)]),
            internal_reason: trimmed("Ran the venue"),
            ..input()
        };
        assert_eq!(
            request_hash("bulk_award", &[], &a).unwrap(),
            request_hash("bulk_award", &[], &b).unwrap()
        );
        assert_ne!(
            request_hash("bulk_award", &[], &a).unwrap(),
            request_hash("bulk_preview", &[], &a).unwrap()
        );
        let c = Input { points: 41, ..b };
        assert_ne!(
            request_hash("bulk_award", &[], &a).unwrap(),
            request_hash("bulk_award", &[], &c).unwrap()
        );
    }

    #[test]
    fn keys_must_be_uuid_v4() {
        assert!(parse_key(None).is_err());
        assert!(parse_key(Some("  ")).is_err());
        assert!(parse_key(Some("not-a-uuid")).is_err());
        assert!(parse_key(Some("00000000-0000-1000-8000-000000000000")).is_err());
        let key = Uuid::new_v4();
        assert_eq!(parse_key(Some(&key.to_string())).unwrap(), key);
    }
}
