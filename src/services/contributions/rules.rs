//! Effective-dated scoring rules (design 4.2 `contribution_rules`, FR-PTS-04/05).
//!
//! The rule in force for a kind at time `t` is the row with the greatest `effective_from <= t`.
//! Batches preload the whole (small) table into a [`RuleTimeline`]; a re-score preview overlays a
//! backdated version with [`RuleTimeline::with_backdated`].

use chrono::{DateTime, FixedOffset};
use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};
use uuid::Uuid;

use super::ContributionKind;

/// One rule version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleVersion {
    /// `contribution_rules.id`; `None` for a not-yet-stored backdated preview version.
    pub id: Option<i64>,
    pub pid: Option<Uuid>,
    pub kind: ContributionKind,
    pub points: Option<i32>,
    pub enabled: bool,
    pub effective_from: DateTime<FixedOffset>,
}

impl RuleVersion {
    /// The points an automatic award of this rule earns, or `None` when the kind is disabled or
    /// has no fixed points (`special_contribution`).
    #[must_use]
    pub fn award_points(&self) -> Option<i32> {
        if self.enabled {
            self.points
        } else {
            None
        }
    }
}

/// All rule versions, ordered by `(kind, effective_from)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleTimeline {
    versions: Vec<RuleVersion>,
}

impl RuleTimeline {
    /// Load every rule version.
    ///
    /// # Errors
    /// A database error.
    pub async fn load<C: ConnectionTrait>(db: &C) -> Result<Self, DbErr> {
        let rows = db
            .query_all_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT id, pid, kind, points, enabled, effective_from
                   FROM contribution_rules
                  ORDER BY kind, effective_from, id",
            ))
            .await?;
        let mut versions = Vec::with_capacity(rows.len());
        for row in rows {
            let kind_raw: String = row.try_get("", "kind")?;
            let Some(kind) = ContributionKind::parse(&kind_raw) else {
                return Err(DbErr::Custom(format!(
                    "unknown contribution rule kind {kind_raw}"
                )));
            };
            versions.push(RuleVersion {
                id: Some(row.try_get("", "id")?),
                pid: Some(row.try_get("", "pid")?),
                kind,
                points: row.try_get("", "points")?,
                enabled: row.try_get("", "enabled")?,
                effective_from: row.try_get("", "effective_from")?,
            });
        }
        Ok(Self::from_versions(versions))
    }

    #[must_use]
    pub fn from_versions(mut versions: Vec<RuleVersion>) -> Self {
        versions.sort_by(|a, b| {
            (a.kind, a.effective_from, a.id).cmp(&(b.kind, b.effective_from, b.id))
        });
        Self { versions }
    }

    /// The rule in force for `kind` at `at`: the greatest `effective_from <= at`.
    #[must_use]
    pub fn rule_at(
        &self,
        kind: ContributionKind,
        at: DateTime<FixedOffset>,
    ) -> Option<&RuleVersion> {
        self.versions
            .iter()
            .filter(|v| v.kind == kind && v.effective_from <= at)
            .max_by_key(|v| v.effective_from)
    }

    /// A copy of this timeline with `rule` added. A version with the same kind and
    /// `effective_from` is replaced (re-score preview, design 4.7).
    #[must_use]
    pub fn with_backdated(&self, rule: RuleVersion) -> Self {
        let mut versions: Vec<RuleVersion> = self
            .versions
            .iter()
            .filter(|v| !(v.kind == rule.kind && v.effective_from == rule.effective_from))
            .cloned()
            .collect();
        versions.push(rule);
        Self::from_versions(versions)
    }

    #[must_use]
    pub fn versions(&self) -> &[RuleVersion] {
        &self.versions
    }
}

/// The rule in force for `kind` at `at`, read from the database.
///
/// # Errors
/// A database error.
pub async fn rule_at<C: ConnectionTrait>(
    db: &C,
    kind: ContributionKind,
    at: DateTime<FixedOffset>,
) -> Result<Option<RuleVersion>, DbErr> {
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id, pid, points, enabled, effective_from
               FROM contribution_rules
              WHERE kind = $1 AND effective_from <= $2
              ORDER BY effective_from DESC, id DESC
              LIMIT 1",
            [kind.as_str().into(), at.into()],
        ))
        .await?;
    row.map(|row| {
        Ok(RuleVersion {
            id: Some(row.try_get("", "id")?),
            pid: Some(row.try_get("", "pid")?),
            kind,
            points: row.try_get("", "points")?,
            enabled: row.try_get("", "enabled")?,
            effective_from: row.try_get("", "effective_from")?,
        })
    })
    .transpose()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn at(year: i32, month: u32, day: u32) -> DateTime<FixedOffset> {
        FixedOffset::east_opt(7 * 3600)
            .unwrap()
            .with_ymd_and_hms(year, month, day, 0, 0, 0)
            .unwrap()
    }

    fn version(
        id: i64,
        kind: ContributionKind,
        points: Option<i32>,
        enabled: bool,
        from: DateTime<FixedOffset>,
    ) -> RuleVersion {
        RuleVersion {
            id: Some(id),
            pid: None,
            kind,
            points,
            enabled,
            effective_from: from,
        }
    }

    #[test]
    fn rule_in_force_is_the_latest_effective_version() {
        let timeline = RuleTimeline::from_versions(vec![
            version(
                1,
                ContributionKind::EventAttendance,
                Some(10),
                true,
                at(2000, 1, 1),
            ),
            version(
                2,
                ContributionKind::EventAttendance,
                Some(15),
                true,
                at(2027, 1, 1),
            ),
            version(
                3,
                ContributionKind::QaQuestion,
                Some(2),
                true,
                at(2000, 1, 1),
            ),
            version(
                4,
                ContributionKind::QaQuestion,
                Some(2),
                false,
                at(2026, 6, 1),
            ),
        ]);
        let before = timeline
            .rule_at(ContributionKind::EventAttendance, at(2026, 12, 31))
            .unwrap();
        assert_eq!(before.award_points(), Some(10));
        let after = timeline
            .rule_at(ContributionKind::EventAttendance, at(2027, 1, 1))
            .unwrap();
        assert_eq!(after.award_points(), Some(15));
        assert!(timeline
            .rule_at(ContributionKind::EventAttendance, at(1999, 1, 1))
            .is_none());
        let disabled = timeline
            .rule_at(ContributionKind::QaQuestion, at(2026, 7, 1))
            .unwrap();
        assert_eq!(disabled.award_points(), None);
    }

    #[test]
    fn backdated_version_overlays_the_timeline() {
        let timeline = RuleTimeline::from_versions(vec![version(
            1,
            ContributionKind::SpeakerTalk,
            Some(50),
            true,
            at(2000, 1, 1),
        )]);
        let overlay = timeline.with_backdated(RuleVersion {
            id: None,
            pid: None,
            kind: ContributionKind::SpeakerTalk,
            points: Some(60),
            enabled: true,
            effective_from: at(2026, 1, 1),
        });
        assert_eq!(
            overlay
                .rule_at(ContributionKind::SpeakerTalk, at(2026, 2, 1))
                .and_then(RuleVersion::award_points),
            Some(60)
        );
        assert_eq!(
            timeline
                .rule_at(ContributionKind::SpeakerTalk, at(2026, 2, 1))
                .and_then(RuleVersion::award_points),
            Some(50)
        );
    }
}
