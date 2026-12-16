use chrono::{DateTime, Duration, Utc};
use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, QueryResult, Statement, Value};
use serde_json::{json, Map};
use uuid::Uuid;

use super::seed_d01_d02_app::models::attendee_applications::MANUAL_ADD_REASON;

use super::{guard::Mode, report::Report};

const PREFIX: &str = "[D01-D02 QA]";
const QA_APPROVAL: &str = "Duyệt hồ sơ kiểm thử Dev.";
const QA_REJECTION: &str = "Từ chối hồ sơ kiểm thử Dev.";
const QA_REVOCATION: &str = "Thu hồi suất tham dự kiểm thử Dev.";
const CUTOVER_VERSION: &str = "m20261401_000001_attendee_applications";
const LOCK_KEY: i64 = 0x4430_3144_3032;

// Reserve a UUID namespace and separate number ranges by entity. Public IDs
// stay stable across databases, and internal primary keys are database-assigned.
const fn pid(kind: u16, number: u16) -> Uuid {
    Uuid::from_u128(
        0x4430_3144_3032_4f00_a000_0000_0000_0000 | ((kind as u128) << 16) | number as u128,
    )
}

pub(super) const MAIN_EVENT: Uuid = pid(2, 1);
pub(super) const HISTORY_USER: Uuid = pid(1, 101);
pub(super) const EMPTY_USER: Uuid = pid(1, 102);

pub(super) async fn inspect_or_install(tx: &DatabaseTransaction, mode: Mode) -> Result<Report> {
    if mode == Mode::Apply {
        query(tx, "SELECT pg_advisory_xact_lock($1)", [LOCK_KEY.into()]).await?;
    }
    let existing = query(
        tx,
        "SELECT created_at FROM events WHERE pid = $1",
        [MAIN_EVENT.into()],
    )
    .await?
    .map(|row| get::<DateTime<Utc>>(&row, "created_at"))
    .transpose()?;
    let now = required_query(
        tx,
        "SELECT date_trunc('second', clock_timestamp()) AS clock",
        [],
    )
    .await?;
    let now: DateTime<Utc> = get(&now, "clock")?;
    let cutover = required_query(
        tx,
        "SELECT to_timestamp(applied_at) AS cutover FROM seaql_migrations WHERE version = $1 AND applied_at > 0",
        [CUTOVER_VERSION.into()],
    )
    .await
    .and_then(|row| get::<DateTime<Utc>>(&row, "cutover"))
    .map_err(|_| Error::string("seed_d01_d02 could not read the attendee application migration cutover"))?;
    let anchor = existing.map_or(now, |created| created + Duration::days(7));
    if cutover > now || anchor > now {
        return Err(Error::string(
            "seed_d01_d02 found an invalid fixture or migration timestamp",
        ));
    }

    let mut seed = Import {
        tx,
        anchor,
        install: mode == Mode::Apply && existing.is_none(),
        previous_install: existing.is_some(),
        report: Report::default(),
    };
    seed.run(cutover, now).await?;
    Ok(seed.report)
}

struct Import<'a> {
    tx: &'a DatabaseTransaction,
    anchor: DateTime<Utc>,
    install: bool,
    previous_install: bool,
    report: Report,
}

impl Import<'_> {
    async fn run(&mut self, cutover: DateTime<Utc>, now: DateTime<Utc>) -> Result<()> {
        let main_created = self.anchor;
        let qa_created = self.anchor.min(cutover) - Duration::days(370);
        let organizer = self
            .user(
                pid(1, 100),
                "d01-d02-organizer@example.test",
                "[D01-D02 QA] Điều phối",
                qa_created,
                true,
            )
            .await?;
        let reviewer = self
            .user(
                pid(1, 103),
                "d01-d02-reviewer@example.test",
                "[D01-D02 QA] Duyệt hồ sơ",
                qa_created,
                true,
            )
            .await?;
        let history = self
            .user(
                HISTORY_USER,
                "d02-history@example.test",
                "Nguyễn Minh Lịch",
                qa_created,
                false,
            )
            .await?;
        let empty = self
            .user(
                EMPTY_USER,
                "d02-empty@example.test",
                "Nguyễn Chưa Đăng Ký",
                qa_created,
                false,
            )
            .await?;

        // The main event row is the install marker. A transaction commits it
        // with the whole fixture. On reruns, every row is inspected read-only.
        let main = self
            .event(Event {
                pid: MAIN_EVENT,
                title: "Filtered CSV Workshop".to_owned(),
                baseline: main_created,
                starts: self.anchor + Duration::days(120),
                prep: Duration::days(7),
                registered: 24,
                completed: false,
                organizer,
            })
            .await?;
        let questions = [
            self.question(main, 1, "Mục tiêu, \"ví dụ\" thực hành?", true)
                .await?,
            self.question(main, 2, "Ghi chú thêm (tùy chọn)", false)
                .await?,
        ];
        for number in 1..=48 {
            let user = self
                .user(
                    pid(1, number),
                    &format!("d01-attendee-{number:03}@example.test"),
                    &attendee_name(number),
                    qa_created,
                    false,
                )
                .await?;
            let (state, rsvp, age) = match number {
                1..=12 => (State::Registered, "confirmed", 96),
                13..=20 => (State::Registered, "pending", 96),
                21..=24 => (State::Registered, "not_requested", 96),
                25..=30 => (State::Pending, "not_requested", 72),
                31..=36 => (State::Pending, "not_requested", 6),
                37..=40 => (State::Rejected, "not_requested", 96),
                41..=42 => (State::Cancelled, "released", 96),
                43..=44 => (State::Cancelled, "auto_released", 96),
                _ => (State::Revoked, "not_requested", 96),
            };
            self.registration(Registration {
                number,
                event: main,
                user,
                reviewer,
                state,
                rsvp,
                submitted: self.anchor
                    - Duration::hours(age)
                    - Duration::minutes(i64::from(number)),
                reason: Some(format!(
                    "Hồ sơ {number:03} tham gia để thực hành AWS, chia sẻ kinh nghiệm cùng nhóm.\nMục tiêu cụ thể: \"kiểm thử\" trên Dev."
                )),
                questions: Some(questions),
            })
            .await?;
        }

        for number in 1..=24 {
            let legacy = number == 24;
            let state = match number {
                1..=2 | 13..=17 | 23..=24 => State::Registered,
                3..=7 => State::Pending,
                8..=12 => State::Rejected,
                18..=20 => State::Revoked,
                _ => State::Cancelled,
            };
            let completed = legacy || (13..=17).contains(&number);
            let baseline = if legacy {
                self.anchor.min(cutover) - Duration::days(365)
            } else {
                self.anchor - Duration::days(i64::from(number))
            };
            let starts = if completed {
                baseline + Duration::hours(20)
            } else {
                self.anchor + Duration::days(120 + i64::from(number))
            };
            let event = self
                .event(Event {
                    pid: pid(2, number + 1),
                    title: format!("Hành trình đăng ký {number:02}"),
                    baseline,
                    starts,
                    prep: Duration::days(4),
                    registered: i32::from(state == State::Registered),
                    completed,
                    organizer,
                })
                .await?;
            if number <= 2 {
                self.registration(Registration {
                    number: 150 + number,
                    event,
                    user: history,
                    reviewer,
                    state: if number == 1 {
                        State::Cancelled
                    } else {
                        State::Rejected
                    },
                    rsvp: "not_requested",
                    submitted: baseline - Duration::days(2),
                    reason: Some(history_reason(number, "lần đầu")),
                    questions: None,
                })
                .await?;
            }
            let reason = match number {
                23 => Some(MANUAL_ADD_REASON.to_owned()),
                24 => None,
                _ => Some(history_reason(
                    number,
                    if number <= 2 {
                        "lần đăng ký lại"
                    } else {
                        "hồ sơ theo sự kiện"
                    },
                )),
            };
            self.registration(Registration {
                number: 100 + number,
                event,
                user: history,
                reviewer,
                state,
                rsvp: "not_requested",
                submitted: baseline + Duration::hours(3),
                reason,
                questions: None,
            })
            .await?;
        }
        self.check_scope(main, history, empty, now).await
    }

    async fn user(
        &mut self,
        id: Uuid,
        email: &str,
        name: &str,
        at: DateTime<Utc>,
        suspended: bool,
    ) -> Result<i64> {
        self.row(
            "users",
            id,
            "r.pid = e.pid OR lower(r.email) = e.email",
            &["pid", "email"],
            json!({
                "pid": id, "email": email, "name": name, "role": "user",
                "status": if suspended { "suspended" } else { "active" },
                "status_reason": suspended.then_some("Fixture actor without login access"),
                "status_changed_at": suspended.then_some(at),
                "password": null, "api_key": format!("lo-{}", Uuid::new_v4()),
                "email_verified_at": (!suspended).then_some(at),
                "public_profile_enabled": false, "personalization_enabled": false,
                "created_at": at, "updated_at": at
            }),
        )
        .await
    }

    async fn event(&mut self, event: Event) -> Result<i64> {
        let Event {
            pid,
            title,
            baseline,
            starts,
            prep,
            registered,
            completed,
            organizer,
        } = event;
        let ends = starts + Duration::hours(2);
        let published = baseline - prep;
        self.row(
            "events", pid, "r.pid = e.pid", &["pid", "created_by"],
            json!({
                "pid": pid, "title": format!("{PREFIX} {title}"),
                "description": format!("{PREFIX} Sự kiện giả lập để kiểm thử đăng ký trên Dev."),
                "starts_at": starts, "ends_at": ends, "timezone": "Asia/Ho_Chi_Minh",
                "location_type": "online", "online_url": "https://workshop.example.test/qa",
                "capacity": 100, "venue_capacity_limit": 100, "registered_count": registered, "created_by": organizer,
                "status": if completed { "completed" } else { "published" }, "published_at": published,
                "created_at": published, "updated_at": if completed { ends } else { baseline },
                "registration_opens_at": published, "registration_closes_at": completed.then_some(starts),
                "completed_at": completed.then_some(ends), "finalized_at": completed.then_some(starts),
                "finalized_by": completed.then_some(organizer),
                "rsvp_reconfirmation_enabled": false, "rsvp_reconfirmation_auto_release_enabled": false,
                "speaker_applications_enabled": false
            }),
        ).await
    }

    async fn question(
        &mut self,
        main: i64,
        number: u16,
        label: &str,
        required: bool,
    ) -> Result<i64> {
        let id = pid(3, number);
        let created = self.anchor - Duration::days(7);
        self.row(
            "event_intake_questions", id, "r.pid = e.pid", &["pid", "event_pid", "event_id"],
            json!({ "pid": id, "event_id": main, "event_pid": MAIN_EVENT, "label": label,
                "field_type": "short_text", "options": [], "status": "active", "is_required": required,
                "display_order": number - 1, "created_at": created, "updated_at": created }),
        ).await
    }

    async fn registration(&mut self, spec: Registration) -> Result<()> {
        let Registration {
            number,
            event,
            user,
            reviewer,
            state,
            rsvp,
            submitted,
            reason,
            questions,
        } = spec;
        let id = pid(4, number);
        let approved = matches!(state, State::Registered | State::Cancelled | State::Revoked);
        let approved_at = approved.then_some(if reason.is_none() {
            submitted
        } else {
            submitted + Duration::hours(1)
        });
        let decision_at = match state {
            State::Pending => None,
            State::Rejected => Some(submitted + Duration::hours(1)),
            State::Registered | State::Cancelled => approved_at,
            State::Revoked => Some(submitted + Duration::hours(4)),
        };
        let cancelled_at = matches!(state, State::Cancelled | State::Revoked)
            .then_some(submitted + Duration::hours(4));
        let cancel_reason = match (state, rsvp) {
            (State::Cancelled, "released") => Some("Người tham dự đã nhường suất RSVP."),
            (State::Cancelled, "auto_released") => Some("Suất RSVP được thu lại sau hạn xác nhận."),
            (State::Cancelled, _) => Some("Người tham dự đã hủy đăng ký."),
            (State::Revoked, _) => Some(QA_REVOCATION),
            _ => None,
        };
        let cancelled_by = match (state, rsvp) {
            (State::Cancelled, "auto_released") => Some("system"),
            (State::Cancelled, _) => Some("user"),
            (State::Revoked, _) => Some("admin"),
            _ => None,
        };
        let requested = (rsvp != "not_requested").then_some(submitted + Duration::hours(2));
        let responded = match rsvp {
            "confirmed" => Some(submitted + Duration::hours(3)),
            "released" | "auto_released" => cancelled_at,
            _ => None,
        };
        let registered_at = approved_at.unwrap_or(submitted);
        let part = self.row(
            "event_participations", id, "r.pid = e.pid", &["pid", "event_id", "user_id", "participation_type"],
            json!({
                "pid": id, "event_id": event, "user_id": user, "participation_type": "attendee",
                "status": state.name(), "registered_at": registered_at, "created_at": submitted,
                "cancelled_at": cancelled_at, "cancelled_from_status": cancelled_at.map(|_| "registered"),
                "cancel_reason": cancel_reason, "cancelled_by": cancelled_by, "reconfirmation_status": rsvp,
                "reconfirmation_requested_at": requested, "reconfirmation_responded_at": responded,
                "updated_at": cancelled_at.or(responded).or(requested).or(decision_at).unwrap_or(submitted)
            }),
        ).await?;
        if let Some(reason) = reason {
            let app_pid = pid(5, number);
            let decision_note = match state {
                State::Pending => None,
                State::Rejected => Some(QA_REJECTION),
                State::Revoked => Some(QA_REVOCATION),
                State::Registered | State::Cancelled => Some(QA_APPROVAL),
            };
            let app = self.row(
                "attendee_applications", app_pid, "r.pid = e.pid OR r.participation_id = e.participation_id",
                &["pid", "participation_id", "participation_type"],
                json!({
                    "pid": app_pid, "participation_id": part, "participation_type": "attendee",
                    "reason": reason, "submitted_at": submitted, "created_at": submitted,
                    "reviewed_by": decision_at.map(|_| reviewer), "reviewed_at": decision_at, "review_note": decision_note,
                    "approved_by": approved_at.map(|_| reviewer), "approved_at": approved_at,
                    "approval_note": approved_at.map(|_| QA_APPROVAL),
                    "reviewed_from_status": decision_at.map(|_| if state == State::Revoked { "registered" } else { "pending" }),
                    "rejection_notified_at": matches!(state, State::Rejected | State::Revoked).then_some(decision_at).flatten(),
                    "updated_at": decision_at.unwrap_or(submitted)
                }),
            ).await?;
            if let Some([required, optional]) = questions {
                let answer = match number % 4 {
                    0 => "=1+1",
                    1 => "Thực hành IAM, \"quyền tối thiểu\" Kết hợp VPC và tiếng Việt.",
                    2 => "+1+1",
                    _ => "@SUM(1,2)",
                };
                self.answer(app_pid, app, required, answer, submitted)
                    .await?;
                if number % 4 != 0 {
                    self.answer(
                        app_pid,
                        app,
                        optional,
                        "Hà Nội, \"nhóm học\" Đường dẫn giả lập.",
                        submitted,
                    )
                    .await?;
                }
            }
        } else if query(
            self.tx,
            "SELECT id FROM attendee_applications WHERE participation_id = $1",
            [part.into()],
        )
        .await?
        .is_some()
        {
            self.report.drift.push(format!(
                "unexpected application for legacy participation {id}"
            ));
        }
        if let Some(issued) = approved_at {
            let ticket_pid = pid(6, number);
            self.row(
                "event_tickets", ticket_pid, "r.pid = e.pid OR r.participation_id = e.participation_id OR r.ticket_code = e.ticket_code",
                &["pid", "participation_id", "ticket_code"],
                json!({
                    "pid": ticket_pid, "participation_id": part, "ticket_code": format!("443031443032{number:08X}"),
                    "status": if cancelled_at.is_some() { "invalidated" } else { "active" }, "issued_at": issued,
                    "invalidated_at": cancelled_at, "invalidated_by": (state == State::Revoked).then_some(reviewer),
                    "invalidation_reason": cancel_reason, "created_at": issued, "updated_at": cancelled_at.unwrap_or(issued)
                }),
            ).await?;
        }
        if state == State::Revoked {
            let restriction_pid = pid(7, number);
            self.row(
                "event_participation_restrictions", restriction_pid,
                "r.pid = e.pid OR (r.event_id = e.event_id AND r.user_id = e.user_id AND r.status = 'active')",
                &["pid", "event_id", "user_id", "source_participation_id", "source_participation_type"],
                json!({
                    "pid": restriction_pid, "event_id": event, "user_id": user,
                    "source_participation_id": part, "source_participation_type": "attendee", "status": "active",
                    "reason": QA_REVOCATION, "created_by": reviewer, "created_at": cancelled_at,
                    "updated_at": cancelled_at
                }),
            ).await?;
        }
        Ok(())
    }

    async fn answer(
        &mut self,
        app_pid: Uuid,
        app: i64,
        question: i64,
        text: &str,
        created: DateTime<Utc>,
    ) -> Result<()> {
        self.row(
            "attendee_application_answers",
            app_pid,
            "r.application_id = e.application_id AND r.question_id = e.question_id",
            &["application_id", "question_id"],
            json!({ "application_id": app, "question_id": question, "answer_text": text,
                "answer_options": null, "answer_bool": null, "created_at": created }),
        )
        .await?;
        Ok(())
    }

    async fn row(
        &mut self,
        table: &'static str,
        public_id: Uuid,
        candidates: &str,
        identity: &[&str],
        expected: serde_json::Value,
    ) -> Result<i64> {
        let fields = expected.as_object().ok_or_else(database_error)?;
        let mut comparable = fields.clone();
        // The users table requires an API key. Generate an unreported random
        // value at insert time, and never read or compare the stored key.
        comparable.remove("api_key");
        let same_identity = same_columns(identity.iter().copied());
        let same_content = same_columns(comparable.keys().map(String::as_str));
        let sql = format!(
            "SELECT r.id, {same_identity} AS owned, {same_content} AS matches
               FROM {table} r CROSS JOIN jsonb_populate_record(NULL::{table}, $1) e
              WHERE {candidates} LIMIT 2"
        );
        let found = self
            .tx
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                sql,
                [serde_json::Value::Object(comparable).into()],
            ))
            .await
            .map_err(|_| database_error())?;
        let counts = self.report.rows.entry(table).or_default();
        if let Some(row) = found.first() {
            if found.len() != 1 || !self.previous_install || !get::<bool>(row, "owned")? {
                return Err(Error::string(&format!(
                    "seed_d01_d02 collision at {table} fixture {public_id}"
                )));
            }
            counts.existing += 1;
            if !get::<bool>(row, "matches")? {
                counts.mismatched += 1;
                self.report
                    .drift
                    .push(format!("{table} fixture {public_id} was edited"));
            }
            return get(row, "id");
        }
        if !self.install {
            counts.skipped += 1;
            if self.previous_install {
                self.report
                    .drift
                    .push(format!("missing {table} fixture {public_id}"));
            }
            // A missing parent can have no DB children. Negative IDs let the
            // read-only walk still check deterministic child UUID collisions.
            return Ok(-1);
        }
        let row = self.insert(table, fields).await?;
        self.report.rows.entry(table).or_default().created += 1;
        get(&row, "id")
    }

    async fn insert(
        &self,
        table: &str,
        fields: &Map<String, serde_json::Value>,
    ) -> Result<QueryResult> {
        // Table and column names come only from the fixture definitions here.
        // All values use a typed PostgreSQL bind for conversion to native columns.
        let columns = fields.keys().cloned().collect::<Vec<_>>().join(", ");
        required_query(
            self.tx,
            &format!("INSERT INTO {table} ({columns}) SELECT {columns} FROM jsonb_populate_record(NULL::{table}, $1) RETURNING id"),
            [serde_json::Value::Object(fields.clone()).into()],
        ).await
    }

    async fn check_scope(
        &mut self,
        event: i64,
        history: i64,
        empty: i64,
        now: DateTime<Utc>,
    ) -> Result<()> {
        let counts: serde_json::Value = get(&required_query(self.tx, r#"
WITH d01 AS (
  SELECT p.* FROM event_participations p WHERE p.event_id = $1 AND p.participation_type = 'attendee'
), d02 AS (
  SELECT p.* FROM event_participations p WHERE p.user_id = $2 AND p.participation_type = 'attendee'
)
SELECT jsonb_build_object(
 'd01_attendees', (SELECT count(*) FROM d01),
 'd01_stored_registered_count', (SELECT registered_count FROM events WHERE id = $1),
 'd01_status', COALESCE((SELECT jsonb_object_agg(status, n) FROM (SELECT status, count(*) n FROM d01 GROUP BY status) s), '{}'::jsonb),
 'd01_rsvp_by_status', COALESCE((SELECT jsonb_object_agg(status || ':' || reconfirmation_status, n) FROM
       (SELECT status, reconfirmation_status, count(*) n FROM d01 GROUP BY status, reconfirmation_status) s), '{}'::jsonb),
 'd01_stale_pending', (SELECT count(*) FROM d01 WHERE status = 'pending' AND registered_at <= $4::timestamptz - interval '48 hours'),
 'd01_active_intake_questions', (SELECT count(*) FROM event_intake_questions WHERE event_id = $1 AND status = 'active'),
 'd01_intake_answers', (SELECT count(*) FROM d01 p JOIN attendee_applications a ON a.participation_id = p.id
       JOIN attendee_application_answers x ON x.application_id = a.id),
 'd02_registrations', (SELECT count(*) FROM d02),
 'd02_events', (SELECT count(DISTINCT event_id) FROM d02),
 'd02_reapply_events', (SELECT count(*) FROM (SELECT event_id FROM d02 GROUP BY event_id HAVING count(*) > 1) s),
 'd02_status', COALESCE((SELECT jsonb_object_agg(status, n) FROM (SELECT status, count(*) n FROM d02 GROUP BY status) s), '{}'::jsonb),
 'd02_legacy_without_application', (SELECT count(*) FROM d02 p LEFT JOIN attendee_applications a ON a.participation_id = p.id WHERE a.id IS NULL),
 'd02_manual_add', (SELECT count(*) FROM d02 p JOIN attendee_applications a ON a.participation_id = p.id WHERE a.reason = $5),
 'd02_empty_registrations', (SELECT count(*) FROM event_participations WHERE user_id = $3)
) AS counts"#, [event.into(), history.into(), empty.into(), now.into(), MANUAL_ADD_REASON.into()]).await?, "counts")?;
        if self.install || self.previous_install {
            let expected = json!({
                "d01_attendees": 48, "d01_stored_registered_count": 24,
                "d01_status": { "registered": 24, "pending": 12, "rejected": 4, "cancelled": 4, "revoked": 4 },
                "d01_rsvp_by_status": {
                    "registered:confirmed": 12, "registered:pending": 8, "registered:not_requested": 4,
                    "cancelled:released": 2, "cancelled:auto_released": 2, "pending:not_requested": 12,
                    "rejected:not_requested": 4, "revoked:not_requested": 4
                },
                "d01_stale_pending": 6, "d01_active_intake_questions": 2, "d01_intake_answers": 84,
                "d02_registrations": 26, "d02_events": 24, "d02_reapply_events": 2,
                "d02_status": { "registered": 9, "pending": 5, "rejected": 6, "cancelled": 3, "revoked": 3 },
                "d02_legacy_without_application": 1, "d02_manual_add": 1, "d02_empty_registrations": 0
            });
            for (key, value) in expected.as_object().ok_or_else(database_error)? {
                if counts[key] != *value {
                    self.report.drift.push(format!("unexpected {key}"));
                }
            }
        }
        self.report.observed = counts;
        if self.install && !self.report.complete() {
            return Err(Error::string(
                "seed_d01_d02 fixture scope failed verification and was rolled back",
            ));
        }
        Ok(())
    }
}

struct Event {
    pid: Uuid,
    title: String,
    baseline: DateTime<Utc>,
    starts: DateTime<Utc>,
    prep: Duration,
    registered: i32,
    completed: bool,
    organizer: i64,
}

struct Registration {
    number: u16,
    event: i64,
    user: i64,
    reviewer: i64,
    state: State,
    rsvp: &'static str,
    submitted: DateTime<Utc>,
    reason: Option<String>,
    questions: Option<[i64; 2]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Registered,
    Pending,
    Rejected,
    Cancelled,
    Revoked,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            Self::Registered => "registered",
            Self::Pending => "pending",
            Self::Rejected => "rejected",
            Self::Cancelled => "cancelled",
            Self::Revoked => "revoked",
        }
    }
}

fn attendee_name(number: u16) -> String {
    let names = [
        "Nguyễn Văn An",
        "Nguyễn Thị Hương",
        "Trần Quốc Bảo",
        "Đặng Thị Ánh",
        "Phạm Minh Đức",
        "Nguyễn Gia Linh",
        "Lê Đức Tâm",
        "Hoàng Thanh Hà",
        "Vũ Hải Yến",
        "Nguyễn Thảo My",
    ];
    let name = names[usize::from((number - 1) % 10)];
    if number <= 10 {
        name.to_owned()
    } else {
        format!("{name} {number:03}")
    }
}

fn history_reason(number: u16, round: &str) -> String {
    format!(
        "Hồ sơ D02 số {number:02}, {round}. Tôi muốn thực hành triển khai hạ tầng đám mây \
        ổn định, theo dõi chi phí và bảo vệ thông tin người dùng; sau buổi học tôi sẽ chia sẻ \
        bài thực hành bằng tiếng Việt, kèm sơ đồ và hướng dẫn để các bạn mới cùng thử nghiệm."
    )
}

fn same_columns<'a>(columns: impl Iterator<Item = &'a str>) -> String {
    columns
        .map(|name| format!("r.{name} IS NOT DISTINCT FROM e.{name}"))
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn database_error() -> Error {
    // A PostgreSQL failure can embed submitted values or connection details.
    Error::string("seed_d01_d02 database operation failed; fixture transaction was not committed")
}

async fn query<const N: usize>(
    tx: &DatabaseTransaction,
    sql: &str,
    values: [Value; N],
) -> Result<Option<QueryResult>> {
    tx.query_one_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        values,
    ))
    .await
    .map_err(|_| database_error())
}

async fn required_query<const N: usize>(
    tx: &DatabaseTransaction,
    sql: &str,
    values: [Value; N],
) -> Result<QueryResult> {
    query(tx, sql, values).await?.ok_or_else(database_error)
}

fn get<T: sea_orm::TryGetable>(row: &QueryResult, key: &str) -> Result<T> {
    row.try_get("", key).map_err(|_| database_error())
}
