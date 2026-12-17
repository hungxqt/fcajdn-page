use std::collections::BTreeMap;

use chrono::{Duration, TimeZone, Utc};
use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, Statement};
use serde::Serialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::dev_seed::{Mode, DEV_ORIGIN};

// Separate the D04 namespace from all D01/D02 rows, including ticket codes.
const fn pid(kind: u16, number: u16) -> Uuid {
    Uuid::from_u128(
        0x4430_3400_0000_4000_a000_0000_0000_0000 | ((kind as u128) << 16) | number as u128,
    )
}

pub(super) const EVENT_A: Uuid = pid(2, 1);
pub(super) const EVENT_B: Uuid = pid(2, 2);
const LOCK_KEY: i64 = 0x4430_3400_0000;

#[derive(Default, Serialize)]
pub(super) struct Report {
    pub(super) created: usize,
    pub(super) existing: usize,
    pub(super) missing: usize,
    pub(super) drift: Vec<String>,
    pub(super) observed: Value,
}

fn expected() -> Value {
    json!({
        "checked_in":{"a_total":26,"b_total":24,"both":21,"a_only":5,"b_only":3},
        "registered":{"a_total":27,"b_total":26,"both":23,"a_only":4,"b_only":3},
        "participations":58, "check_ins":52
    })
}

impl Report {
    pub(super) fn complete(&self) -> bool {
        self.missing == 0 && self.drift.is_empty() && self.observed == expected()
    }

    pub(super) fn print(&self, mode: Mode) -> Result<()> {
        let output = json!({
            "mode": mode.name(),
            "guard":{"marker":"present","origin":DEV_ORIGIN,"database":"event_platform_dev"},
            "event_a": EVENT_A, "event_b": EVENT_B,
            "url": format!("{DEV_ORIGIN}/admin/analytics/compare"),
            "expected":expected(), "report":self, "complete":self.complete()
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&output)
                .map_err(|_| Error::string("seed_d04 could not format the report"))?
        );
        Ok(())
    }
}

fn db_error() -> Error {
    Error::string("seed_d04 database operation failed. No fixture changes committed")
}

pub(super) async fn inspect_or_install(tx: &DatabaseTransaction, mode: Mode) -> Result<Report> {
    if mode == Mode::Apply {
        tx.query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pg_advisory_xact_lock($1)",
            [LOCK_KEY.into()],
        ))
        .await
        .map_err(|_| db_error())?;
    }
    // Either event is sufficient to put this operation into inspect-only mode.
    // Never repair missing rows, overwrite QA edits or adopt pre-existing users.
    let installed = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT id FROM events WHERE pid IN ($1, $2) LIMIT 1",
            [EVENT_A.into(), EVENT_B.into()],
        ))
        .await
        .map_err(|_| db_error())?
        .is_some();
    let mut seed = Seed {
        tx,
        installed,
        install: !installed && mode == Mode::Apply,
        ids: BTreeMap::new(),
        report: Report::default(),
    };
    seed.populate().await?;
    seed.report.observed = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            include_str!("observe.sql"),
            [EVENT_A.into(), EVENT_B.into()],
        ))
        .await
        .map_err(|_| db_error())?
        .ok_or_else(db_error)?
        .try_get("", "observed")
        .map_err(|_| db_error())?;
    if seed.install && !seed.report.complete() {
        return Err(Error::string(
            "seed_d04 failed fixture verification, rolling back",
        ));
    }
    Ok(seed.report)
}

struct Seed<'a> {
    tx: &'a DatabaseTransaction,
    installed: bool,
    install: bool,
    ids: BTreeMap<Uuid, i64>,
    report: Report,
}

impl Seed<'_> {
    // Missing parents in a preview have no real children. Continue walking all
    // deterministic public IDs to catch collisions even during a first dry run.
    fn id(&self, key: Uuid) -> i64 {
        self.ids.get(&key).copied().unwrap_or(-1)
    }

    // One lookup and at most one INSERT per table. All identifiers are internal
    // constants. The fixture payload is bound and converted by PostgreSQL.
    async fn batch(
        &mut self,
        table: &'static str,
        rows: Vec<Value>,
        alternate: &str,
    ) -> Result<()> {
        let fields = rows
            .first()
            .and_then(Value::as_object)
            .ok_or_else(db_error)?;
        let columns = fields.keys().cloned().collect::<Vec<_>>().join(", ");
        let matches = fields
            .keys()
            .map(|k| format!("r.{k} IS NOT DISTINCT FROM e.{k}"))
            .collect::<Vec<_>>()
            .join(" AND ");
        let records = format!("jsonb_populate_recordset(NULL::{table}, $1)");
        let statement = format!(
            "SELECT e.pid, r.id, r.pid AS actual_pid, {matches} AS matches
               FROM {records} e LEFT JOIN {table} r ON r.pid = e.pid {alternate}"
        );
        let payload = Value::Array(rows);
        let result = self
            .tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                statement,
                [payload.clone().into()],
            ))
            .await
            .map_err(|_| db_error())?;
        for row in result {
            let key: Uuid = row.try_get("", "pid").map_err(|_| db_error())?;
            let Some(id) = row
                .try_get::<Option<i64>>("", "id")
                .map_err(|_| db_error())?
            else {
                if !self.install {
                    self.report.missing += 1;
                }
                continue;
            };
            let actual: Uuid = row.try_get("", "actual_pid").map_err(|_| db_error())?;
            if !self.installed || key != actual {
                return Err(Error::string(&format!(
                    "seed_d04 collision at {table} fixture {key}"
                )));
            }
            self.report.existing += 1;
            self.ids.insert(key, id);
            if !row.try_get::<bool>("", "matches").map_err(|_| db_error())? {
                self.report
                    .drift
                    .push(format!("{table} fixture {key} was edited"));
            }
        }
        if self.install {
            // API keys are generated at insert time and never read or reported.
            let (extra, key) = if table == "users" {
                (", api_key", ", 'lo-' || gen_random_uuid()::text")
            } else {
                ("", "")
            };
            let statement = format!(
                "INSERT INTO {table} ({columns}{extra}) SELECT {columns}{key}
                   FROM {records} RETURNING pid, id"
            );
            let inserted = self
                .tx
                .query_all_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    statement,
                    [payload.into()],
                ))
                .await
                .map_err(|_| db_error())?;
            self.report.created += inserted.len();
            for row in inserted {
                self.ids.insert(
                    row.try_get("", "pid").map_err(|_| db_error())?,
                    row.try_get("", "id").map_err(|_| db_error())?,
                );
            }
        }
        Ok(())
    }

    async fn populate(&mut self) -> Result<()> {
        // Fixed UTC dates keep previews, repeat installs and verification independent of clock time.
        let first = Utc
            .with_ymd_and_hms(2025, 8, 2, 2, 0, 0)
            .single()
            .ok_or_else(db_error)?;
        let created = first - Duration::days(20);
        let users = (0..=31).map(|n| {
            let name = match n {
                0 => "[D04 QA] Điều phối".to_owned(),
                1 | 2 => "Nguyễn Minh An".to_owned(),
                22 => "Lê Hà Linh".to_owned(),
                30 => "Trần Đăng Ký".to_owned(),
                31 => "Đỗ Diễn Giả".to_owned(),
                _ => format!("Phạm Ánh Dương {n:02}"),
            };
            json!({
                "pid":pid(1,n), "name":name, "email":format!("d04-{n:02}@example.test"),
                "role":"user", "password":null, "status":if n == 0 {"suspended"} else {"active"},
                "status_reason":(n == 0).then_some("Fixture actor without login access"),
                "status_changed_at":(n == 0).then_some(created),
                "email_verified_at":(n != 0).then_some(created),
                "public_profile_enabled":false, "personalization_enabled":false,
                "created_at":created, "updated_at":created
            })
        }).collect();
        self.batch("users", users, "OR r.email = e.email").await?;
        let organizer = self.id(pid(1, 0));
        let dates = [(1, first, "A", 27), (2, first + Duration::days(7), "B", 26)];
        let events = dates.iter().map(|&(n,start,label,count)| {
            let published = start - Duration::days(14);
            let end = start + Duration::hours(2);
            json!({
                "pid":pid(2,n), "title":format!("[D04 QA] Workshop {label}"),
                "description":"[D04 QA] So khớp người tham dự giữa hai hội thảo.",
                "created_by":organizer,"created_at":published,"updated_at":end,
                "location_type":"online","online_url":"https://workshop.example.test/d04",
                "timezone":"Asia/Ho_Chi_Minh","starts_at":start,"ends_at":end,
                "capacity":50,"venue_capacity_limit":50,"registered_count":count,
                "status":"completed","published_at":published,"completed_at":end,
                "registration_opens_at":published,"registration_closes_at":start,
                "finalized_at":start,"finalized_by":organizer,"speaker_applications_enabled":true,
                "rsvp_reconfirmation_enabled":true,"rsvp_reconfirmation_auto_release_enabled":false
            })
        }).collect();
        self.batch("events", events, "").await?;

        let mut attempts = Vec::new();
        for (event, start, _, _) in dates {
            for user in 1..=31 {
                let (status, scanned) = match (event, user) {
                    (_, 1..=21) | (1, 22..=26) | (2, 27..=29) => ("registered", true),
                    (2, 22) | (_, 30) => ("registered", false),
                    (2, 23) => ("cancelled", false),
                    (1, 27) => ("revoked", false),
                    (_, 31) => ("approved", true), // speaker only
                    _ => continue,
                };
                let submitted = start - Duration::days(5);
                if (event, user) == (1, 1) {
                    attempts.push(Attempt {
                        number: 100,
                        event: self.id(EVENT_A),
                        user: self.id(pid(1, user)),
                        submitted: submitted - Duration::days(2),
                        start,
                        status: "cancelled",
                        scanned: false,
                        rsvp: "not_requested",
                    });
                }
                attempts.push(Attempt {
                    number: event * 100 + user,
                    event: self.id(pid(2, event)),
                    user: self.id(pid(1, user)),
                    submitted,
                    start,
                    status,
                    scanned,
                    rsvp: match (user, status) {
                        (2, "registered") => "pending",
                        (22 | 30, "registered") => "confirmed",
                        _ => "not_requested",
                    },
                });
            }
        }
        self.batch(
            "event_participations",
            attempts.iter().map(Attempt::participation).collect(),
            "",
        )
        .await?;
        self.details(&attempts, organizer).await
    }

    async fn details(&mut self, attempts: &[Attempt], reviewer: i64) -> Result<()> {
        let mut applications = Vec::new();
        let mut speakers = Vec::new();
        let mut tickets = Vec::new();
        let mut restrictions = Vec::new();
        for attempt in attempts {
            let n = attempt.number;
            let participation = self.id(pid(3, n));
            let approved = attempt.approved();
            let cancelled = attempt.cancelled();
            let revoked = attempt.status == "revoked";
            if attempt.speaker() {
                speakers.push(json!({
                    "pid":pid(4,n),"participation_id":participation,"participation_type":"speaker",
                    "topic_title":"[D04 QA] Kiểm thử dữ liệu sự kiện",
                    "submitted_at":attempt.submitted,"reviewed_by":reviewer,"reviewed_at":approved,
                    "approved_by":reviewer,"approved_at":approved,"reviewed_from_status":"pending",
                    "created_at":attempt.submitted,"updated_at":approved
                }));
            } else {
                let reviewed = if revoked { cancelled } else { Some(approved) };
                applications.push(json!({
                    "pid":pid(4,n),"participation_id":participation,"participation_type":"attendee",
                    "reason":"[D04 QA] Tôi muốn thực hành cùng cộng đồng Đà Nẵng.",
                    "submitted_at":attempt.submitted,"reviewed_by":reviewer,"reviewed_at":reviewed,
                    "review_note":attempt.reason().filter(|_| revoked).unwrap_or("Duyệt hồ sơ QA."),
                    "approved_by":reviewer,"approved_at":approved,"approval_note":"Duyệt hồ sơ QA.",
                    "reviewed_from_status":if revoked {"registered"} else {"pending"},
                    "rejection_notified_at":cancelled.filter(|_| revoked),
                    "created_at":attempt.submitted,"updated_at":reviewed
                }));
            }
            if revoked {
                restrictions.push(json!({
                    "pid":pid(5,n),"event_id":attempt.event,"user_id":attempt.user,
                    "source_participation_id":participation,"source_participation_type":"attendee",
                    "status":"active","reason":attempt.reason(),"created_by":reviewer,
                    "created_at":cancelled,"updated_at":cancelled
                }));
            }
            tickets.push(json!({
                "pid":pid(6,n),"participation_id":participation,"ticket_code":format!("443034000000{n:08X}"),
                "status":if cancelled.is_some() {"invalidated"} else {"active"},
                "issued_at":approved,"invalidated_at":cancelled,"invalidation_reason":attempt.reason(),
                "invalidated_by":revoked.then_some(reviewer),"created_at":approved,
                "updated_at":cancelled.unwrap_or(approved)
            }));
        }
        let by_part = "OR r.participation_id = e.participation_id";
        self.batch("attendee_applications", applications, by_part)
            .await?;
        self.batch("speaker_submissions", speakers, by_part).await?;
        self.batch(
            "event_participation_restrictions",
            restrictions,
            "OR (r.event_id = e.event_id AND r.user_id = e.user_id AND r.status = 'active')",
        )
        .await?;
        self.batch(
            "event_tickets",
            tickets,
            "OR r.participation_id = e.participation_id OR r.ticket_code = e.ticket_code",
        )
        .await?;
        let scans = attempts
            .iter()
            .filter(|a| a.scanned)
            .map(|a| {
                let at = a.start + Duration::minutes(i64::from(a.number % 100));
                json!({
                    "pid":pid(7,a.number),"ticket_id":self.id(pid(6,a.number)),
                    "event_id":a.event,"user_id":a.user,"checked_in_by":reviewer,
                    "method":"manual","checked_in_at":at,"created_at":at,"updated_at":at
                })
            })
            .collect();
        self.batch(
            "event_check_ins",
            scans,
            "OR r.ticket_id = e.ticket_id OR (r.event_id = e.event_id AND r.user_id = e.user_id)",
        )
        .await
    }
}

struct Attempt {
    number: u16,
    event: i64,
    user: i64,
    submitted: chrono::DateTime<Utc>,
    start: chrono::DateTime<Utc>,
    status: &'static str,
    scanned: bool,
    rsvp: &'static str,
}

impl Attempt {
    fn speaker(&self) -> bool {
        self.status == "approved"
    }

    fn approved(&self) -> chrono::DateTime<Utc> {
        self.submitted + Duration::hours(1)
    }

    fn reason(&self) -> Option<&'static str> {
        match self.status {
            "cancelled" => Some("Người tham dự đã hủy đăng ký."),
            "revoked" => Some("Thu hồi suất tham dự kiểm thử."),
            _ => None,
        }
    }

    fn cancelled(&self) -> Option<chrono::DateTime<Utc>> {
        self.reason().map(|_| self.submitted + Duration::hours(4))
    }

    fn participation(&self) -> Value {
        let cancelled = self.cancelled();
        let requested = (self.rsvp != "not_requested").then_some(self.start - Duration::days(2));
        let responded = (self.rsvp == "confirmed").then_some(self.start - Duration::days(1));
        json!({
            "pid":pid(3,self.number),"user_id":self.user,"event_id":self.event,
            "participation_type":if self.speaker() {"speaker"} else {"attendee"},
            "status":self.status,"registered_at":self.approved(),"created_at":self.submitted,
            "cancelled_at":cancelled,"cancelled_from_status":cancelled.map(|_| "registered"),
            "cancel_reason":self.reason(),
            "cancelled_by":cancelled.map(|_| if self.status == "revoked" {"admin"} else {"user"}),
            "reconfirmation_status":self.rsvp,"reconfirmation_requested_at":requested,
            "reconfirmation_responded_at":responded,
            "updated_at":cancelled.or(responded).or(requested).unwrap_or_else(|| self.approved())
        })
    }
}
