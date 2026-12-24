//! Event locks every ledger writer holds before the ledger lock (design 4.3 step 1, 5.4).
//!
//! Inserting a ledger row with `event_id = X` makes PostgreSQL's FK check take `FOR KEY SHARE` on
//! event X. A writer that already holds the ledger lock must therefore never wait for an event
//! row. [`EventLocks`] proves the events were locked first: `lock_for_write` takes it, and
//! `reconcile::apply` refuses a row whose `event_id` is not in the set.

use std::collections::BTreeSet;

use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, Statement, Value};

/// The set of events the transaction holds a row lock on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventLocks {
    ids: BTreeSet<i64>,
}

impl EventLocks {
    /// Lock `event_ids` `FOR KEY SHARE` in id order. Ids of events that no longer exist are
    /// dropped: their deletion hook has already reversed their sourced awards. An empty input
    /// runs no query (topic awards and adjustments without an event).
    ///
    /// # Errors
    /// A database error, including `55P03` after the caller's `lock_timeout`.
    pub async fn key_share(tx: &DatabaseTransaction, event_ids: &[i64]) -> Result<Self, DbErr> {
        let mut wanted: Vec<i64> = event_ids.to_vec();
        wanted.sort_unstable();
        wanted.dedup();
        if wanted.is_empty() {
            return Ok(Self::default());
        }
        let rows = tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM events WHERE id = ANY($1::bigint[]) ORDER BY id FOR KEY SHARE",
                vec![Value::from(wanted)],
            ))
            .await?;
        let mut ids = BTreeSet::new();
        for row in rows {
            ids.insert(row.try_get::<i64>("", "id")?);
        }
        Ok(Self { ids })
    }

    /// Events the hooked flow already holds `FOR UPDATE` (the first lock each of them takes).
    #[must_use]
    pub fn held_for_update(event_ids: &[i64]) -> Self {
        Self {
            ids: event_ids.iter().copied().collect(),
        }
    }

    /// Add one event under `FOR KEY SHARE NOWAIT`, for a writer that already holds the ledger
    /// lock (re-score). Returns `false` when the event no longer exists.
    ///
    /// # Errors
    /// `55P03` when another transaction holds the event, so the writer never waits while it
    /// holds the ledger lock.
    pub async fn try_add_nowait(
        &mut self,
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> Result<bool, DbErr> {
        if self.ids.contains(&event_id) {
            return Ok(true);
        }
        let row = tx
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id FROM events WHERE id = $1 FOR KEY SHARE NOWAIT",
                [event_id.into()],
            ))
            .await?;
        if row.is_some() {
            self.ids.insert(event_id);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    #[must_use]
    pub fn contains(&self, event_id: i64) -> bool {
        self.ids.contains(&event_id)
    }

    /// Locked event ids, ascending.
    #[must_use]
    pub fn ids(&self) -> Vec<i64> {
        self.ids.iter().copied().collect()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_for_update_records_the_given_events() {
        let locks = EventLocks::held_for_update(&[5, 3, 5]);
        assert_eq!(locks.ids(), vec![3, 5]);
        assert!(locks.contains(3));
        assert!(!locks.contains(4));
        assert!(EventLocks::default().is_empty());
    }
}
