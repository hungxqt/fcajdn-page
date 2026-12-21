//! The contribution ledger (`contribution_entries`, design 4.2/4.3): insert-only.
//!
//! The database revokes `UPDATE, DELETE, TRUNCATE` from the runtime role; `before_save` refuses
//! updates as well. Corrections are new rows: a reversal copies the reversed row's key fields
//! ([`NewEntry::reversal_of`]) and negates its points.

use chrono::{DateTime, FixedOffset};
use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, DbBackend, Statement, Value};

pub use super::_entities::contribution_entries::{self, ActiveModel, Column, Entity, Model};
use crate::services::contributions::{
    ContributionKind, EntryType, Origin, SourceType, SystemReason,
};

pub type ContributionEntries = Entity;

/// Rows per multi-row `INSERT` (23 parameters each, far below PostgreSQL's 65,535).
const INSERT_CHUNK_ROWS: usize = 1_000;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert {
            return Err(DbErr::Custom(
                "contribution_entries is insert-only".to_string(),
            ));
        }
        Ok(self)
    }
}

/// One ledger row to insert. `revision` and `recorded_at` come from the writing transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    /// Pre-generated `pid` (admin operations store it in their result before the insert);
    /// `None` lets the database generate it.
    pub pid: Option<Uuid>,
    pub member_user_id: i64,
    pub entry_type: EntryType,
    pub kind: ContributionKind,
    pub points: i32,
    pub source_type: Option<SourceType>,
    pub source_id: Option<i64>,
    pub source_generation: Option<i32>,
    pub event_id: Option<i64>,
    pub event_pid: Option<Uuid>,
    pub event_title_snapshot: Option<String>,
    pub contributed_at: DateTime<FixedOffset>,
    pub public_description: Option<String>,
    pub internal_reason: Option<String>,
    pub system_reason: Option<SystemReason>,
    pub origin: Origin,
    pub created_by_user_id: Option<i64>,
    pub operation_id: Option<i64>,
    pub rule_id: Option<i64>,
    pub reverses_entry_id: Option<i64>,
    pub replaces_entry_id: Option<i64>,
    pub backfill_run_id: Option<i64>,
}

impl NewEntry {
    /// A reversal of `reversed`: it copies `member_user_id, kind, source_type, source_id,
    /// event_pid, event_title_snapshot, contributed_at` and `event_id` as stored (NULL once the
    /// event was deleted), with `points = -reversed.points` (design 4.2).
    ///
    /// # Errors
    /// The reversed row is itself a reversal, or holds a kind or source type this build does not
    /// know.
    pub fn reversal_of(
        reversed: &Model,
        origin: Origin,
        system_reason: Option<SystemReason>,
    ) -> std::result::Result<Self, DbErr> {
        if reversed.entry_type == EntryType::Reversal.as_str() {
            return Err(DbErr::Custom("a reversal cannot be reversed".to_string()));
        }
        let kind = ContributionKind::parse(&reversed.kind)
            .ok_or_else(|| DbErr::Custom(format!("unknown contribution kind {}", reversed.kind)))?;
        let source_type = reversed
            .source_type
            .as_deref()
            .map(|raw| {
                SourceType::parse(raw)
                    .ok_or_else(|| DbErr::Custom(format!("unknown contribution source {raw}")))
            })
            .transpose()?;
        Ok(Self {
            pid: None,
            member_user_id: reversed.member_user_id,
            entry_type: EntryType::Reversal,
            kind,
            points: -reversed.points,
            source_type,
            source_id: reversed.source_id,
            source_generation: None,
            event_id: reversed.event_id,
            event_pid: reversed.event_pid,
            event_title_snapshot: reversed.event_title_snapshot.clone(),
            contributed_at: reversed.contributed_at,
            public_description: None,
            internal_reason: None,
            system_reason,
            origin,
            created_by_user_id: None,
            operation_id: None,
            rule_id: None,
            reverses_entry_id: Some(reversed.id),
            replaces_entry_id: None,
            backfill_run_id: None,
        })
    }
}

/// The id, pid and member of an inserted row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InsertedEntry {
    pub id: i64,
    pub pid: Uuid,
    pub member_user_id: i64,
}

/// Insert `rows` with `revision` in multi-row `INSERT ... RETURNING` statements, in the given
/// order. The caller holds the ledger lock and has bumped the revision.
///
/// # Errors
/// A database error, including a CHECK or unique violation.
pub async fn insert_batch(
    tx: &DatabaseTransaction,
    rows: &[NewEntry],
    revision: i64,
) -> std::result::Result<Vec<InsertedEntry>, DbErr> {
    let mut inserted = Vec::with_capacity(rows.len());
    for chunk in rows.chunks(INSERT_CHUNK_ROWS) {
        let mut sql = String::from(
            "INSERT INTO contribution_entries (pid, member_user_id, entry_type, kind, points, \
             source_type, source_id, source_generation, event_id, event_pid, \
             event_title_snapshot, contributed_at, public_description, internal_reason, \
             system_reason, origin, created_by_user_id, operation_id, rule_id, \
             reverses_entry_id, replaces_entry_id, backfill_run_id, revision) VALUES ",
        );
        let mut values: Vec<Value> = Vec::with_capacity(chunk.len() * 23);
        for (i, row) in chunk.iter().enumerate() {
            if i > 0 {
                sql.push_str(", ");
            }
            let base = values.len();
            sql.push_str("(COALESCE($");
            sql.push_str(&(base + 1).to_string());
            sql.push_str("::uuid, gen_random_uuid())");
            for col in 1..23 {
                sql.push_str(", $");
                sql.push_str(&(base + col + 1).to_string());
            }
            sql.push(')');
            values.extend([
                row.pid.into(),
                row.member_user_id.into(),
                row.entry_type.as_str().into(),
                row.kind.as_str().into(),
                row.points.into(),
                row.source_type.map(SourceType::as_str).into(),
                row.source_id.into(),
                row.source_generation.into(),
                row.event_id.into(),
                row.event_pid.into(),
                row.event_title_snapshot.clone().into(),
                row.contributed_at.into(),
                row.public_description.clone().into(),
                row.internal_reason.clone().into(),
                row.system_reason.map(SystemReason::as_str).into(),
                row.origin.as_str().into(),
                row.created_by_user_id.into(),
                row.operation_id.into(),
                row.rule_id.into(),
                row.reverses_entry_id.into(),
                row.replaces_entry_id.into(),
                row.backfill_run_id.into(),
                revision.into(),
            ]);
        }
        sql.push_str(" RETURNING id, pid, member_user_id");
        let returned = tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                sql,
                values,
            ))
            .await?;
        for row in returned {
            inserted.push(InsertedEntry {
                id: row.try_get("", "id")?,
                pid: row.try_get("", "pid")?,
                member_user_id: row.try_get("", "member_user_id")?,
            });
        }
    }
    Ok(inserted)
}

/// The member's all-time total (`SUM(points)`, reversals included).
///
/// # Errors
/// A database error.
pub async fn member_total<C: ConnectionTrait>(
    db: &C,
    member_user_id: i64,
) -> std::result::Result<i64, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT COALESCE(SUM(points), 0)::bigint AS total
               FROM contribution_entries WHERE member_user_id = $1",
            [member_user_id.into()],
        ))
        .await?;
    row.map_or(Ok(0), |r| r.try_get("", "total"))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn award() -> Model {
        let now = Utc::now().fixed_offset();
        Model {
            id: 7,
            pid: Uuid::new_v4(),
            member_user_id: 42,
            entry_type: "award".to_string(),
            kind: "speaker_talk".to_string(),
            points: 50,
            source_type: Some("event_participation".to_string()),
            source_id: Some(9),
            source_generation: Some(1),
            event_id: None,
            event_pid: Some(Uuid::from_u128(5)),
            event_title_snapshot: Some("Rust Meetup".to_string()),
            contributed_at: now,
            recorded_at: now,
            public_description: Some("Talk".to_string()),
            internal_reason: None,
            system_reason: Some("event_completed".to_string()),
            origin: "system".to_string(),
            created_by_user_id: None,
            operation_id: None,
            rule_id: Some(5),
            reverses_entry_id: None,
            replaces_entry_id: None,
            backfill_run_id: None,
            revision: 3,
        }
    }

    #[test]
    fn reversal_copies_the_key_fields_and_negates_points() {
        let reversed = award();
        let reversal =
            NewEntry::reversal_of(&reversed, Origin::System, Some(SystemReason::EventDeleted))
                .expect("reversal");
        assert_eq!(reversal.entry_type, EntryType::Reversal);
        assert_eq!(reversal.member_user_id, 42);
        assert_eq!(reversal.kind, ContributionKind::SpeakerTalk);
        assert_eq!(reversal.points, -50);
        assert_eq!(reversal.source_type, Some(SourceType::EventParticipation));
        assert_eq!(reversal.source_id, Some(9));
        assert_eq!(reversal.source_generation, None);
        assert_eq!(reversal.event_id, None, "event_id is copied as stored");
        assert_eq!(reversal.event_pid, reversed.event_pid);
        assert_eq!(reversal.event_title_snapshot, reversed.event_title_snapshot);
        assert_eq!(reversal.contributed_at, reversed.contributed_at);
        assert_eq!(reversal.reverses_entry_id, Some(7));
        assert_eq!(reversal.public_description, None);
        assert_eq!(reversal.rule_id, None);

        let mut with_event = reversed.clone();
        with_event.event_id = Some(11);
        let copied = NewEntry::reversal_of(&with_event, Origin::System, None).unwrap();
        assert_eq!(copied.event_id, Some(11));
    }

    #[test]
    fn reversal_of_a_reversal_is_refused() {
        let mut row = award();
        row.entry_type = "reversal".to_string();
        row.points = -50;
        row.reverses_entry_id = Some(1);
        assert!(NewEntry::reversal_of(&row, Origin::System, None).is_err());
    }

    #[tokio::test]
    async fn updates_are_refused_before_reaching_the_database() {
        let db = sea_orm::DatabaseConnection::default();
        let am: ActiveModel = award().into();
        let err = am
            .before_save(&db, false)
            .await
            .expect_err("update refused");
        assert!(err.to_string().contains("insert-only"));
    }
}
