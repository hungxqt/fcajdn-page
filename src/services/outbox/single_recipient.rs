use crate::{
    models::{
        email_notifications::{
            self as email_model, ApplicationDecision, SpeakerReviewDecision,
            TYPE_ATTENDEE_APPLICATION_RECEIVED, TYPE_ATTENDEE_APPLICATION_REVIEWED,
            TYPE_ATTENDEE_REGISTRATION_REVOKED, TYPE_CO_SPEAKER_INVITED,
            TYPE_SPEAKER_SUBMISSION_RECEIVED, TYPE_SPEAKER_SUBMISSION_REVIEWED,
            TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED, TYPE_SPEAKER_SUBMISSION_REVOKED,
            TYPE_VOLUNTEER_APPLICATION_RECEIVED, TYPE_VOLUNTEER_ASSIGNMENT_COMPLETED,
            TYPE_VOLUNTEER_ASSIGNMENT_REVIEWED,
        },
        event_volunteer_assignments::VolunteerReviewDecision,
        outbox_events::{
            ATTENDEE_APPLICATION_RECEIVED, ATTENDEE_APPLICATION_REVIEWED,
            ATTENDEE_REGISTRATION_REVOKED, CO_SPEAKER_INVITED, SPEAKER_SUBMISSION_RECEIVED,
            SPEAKER_SUBMISSION_REVIEWED, SPEAKER_SUBMISSION_REVISION_REQUESTED,
            SPEAKER_SUBMISSION_REVOKED, VOLUNTEER_APPLICATION_RECEIVED,
            VOLUNTEER_ASSIGNMENT_COMPLETED, VOLUNTEER_ASSIGNMENT_REVIEWED,
        },
    },
    services::{
        email_ownership_policies,
        outbox::{classify_fan_out_error, enqueue_emails, stmt, FanOutResult},
    },
    settings::NotificationSettings,
};
use loco_rs::app::AppContext;
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbErr, TransactionTrait};
use uuid::Uuid;

/// Result of one single-recipient dispatch transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SingleRecipientStep {
    /// The lease was lost; nothing was committed.
    LeaseLost,
    /// Transaction committed (`inserted_id` is `None` when `dedupe_key` already existed).
    Done { inserted_id: Option<i64> },
}

pub struct SingleRecipientRenewed {
    pub event_type: String,
    pub aggregate_id: i64,
    pub decision: Option<String>,
    pub revision_count: Option<i32>,
}

async fn renew_single_recipient_lease<C: sea_orm::ConnectionTrait>(
    db: &C,
    s: &NotificationSettings,
    id: i64,
    token: Uuid,
) -> Result<Option<SingleRecipientRenewed>, DbErr> {
    let row = db
        .query_one_raw(stmt(
            r"UPDATE outbox_events
   SET lease_expires_at = now() + make_interval(secs => $1::double precision), updated_at = now()
 WHERE id = $2::bigint AND status = 'processing' AND lease_token = $3::uuid
RETURNING event_type, aggregate_id, payload ->> 'decision' AS decision, (payload ->> 'revision_count')::integer AS revision_count",
            vec![
                (s.outbox_lease_seconds as f64).into(),
                id.into(),
                token.into(),
            ],
        ))
        .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(SingleRecipientRenewed {
        event_type: r.try_get("", "event_type")?,
        aggregate_id: r.try_get("", "aggregate_id")?,
        decision: r.try_get("", "decision")?,
        revision_count: r.try_get("", "revision_count")?,
    }))
}

fn single_recipient_spec(st: &SingleRecipientRenewed) -> Result<(&'static str, String), DbErr> {
    match st.event_type.as_str() {
        ATTENDEE_APPLICATION_RECEIVED => Ok((
            TYPE_ATTENDEE_APPLICATION_RECEIVED,
            email_model::attendee_application_received_dedupe_key(st.aggregate_id),
        )),
        ATTENDEE_APPLICATION_REVIEWED => {
            let decision = st
                .decision
                .as_deref()
                .ok_or_else(|| DbErr::Custom("outbox:invalid_decision_payload".to_string()))?
                .parse::<ApplicationDecision>()
                .map_err(|_| DbErr::Custom("outbox:invalid_decision_payload".to_string()))?;
            Ok((
                TYPE_ATTENDEE_APPLICATION_REVIEWED,
                email_model::attendee_application_reviewed_dedupe_key(st.aggregate_id, decision),
            ))
        }
        ATTENDEE_REGISTRATION_REVOKED => Ok((
            TYPE_ATTENDEE_REGISTRATION_REVOKED,
            format!("attendee_registration_revoked:{}", st.aggregate_id),
        )),
        SPEAKER_SUBMISSION_RECEIVED => Ok((
            TYPE_SPEAKER_SUBMISSION_RECEIVED,
            email_model::speaker_submission_received_dedupe_key(st.aggregate_id),
        )),
        SPEAKER_SUBMISSION_REVIEWED => {
            let decision = st
                .decision
                .as_deref()
                .ok_or_else(|| DbErr::Custom("outbox:invalid_decision_payload".to_string()))?
                .parse::<SpeakerReviewDecision>()
                .map_err(|_| DbErr::Custom("outbox:invalid_decision_payload".to_string()))?;
            Ok((
                TYPE_SPEAKER_SUBMISSION_REVIEWED,
                email_model::speaker_submission_reviewed_dedupe_key(st.aggregate_id, decision),
            ))
        }
        SPEAKER_SUBMISSION_REVOKED => Ok((
            TYPE_SPEAKER_SUBMISSION_REVOKED,
            email_model::speaker_submission_revoked_dedupe_key(st.aggregate_id),
        )),
        SPEAKER_SUBMISSION_REVISION_REQUESTED => {
            let revision_count = st.revision_count.filter(|&r| r > 0).ok_or_else(|| {
                DbErr::Custom("outbox:invalid_revision_count_payload".to_string())
            })?;
            Ok((
                TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED,
                email_model::speaker_submission_revision_requested_dedupe_key(
                    st.aggregate_id,
                    revision_count,
                ),
            ))
        }
        CO_SPEAKER_INVITED => Ok((
            TYPE_CO_SPEAKER_INVITED,
            email_model::co_speaker_invited_dedupe_key(st.aggregate_id),
        )),
        VOLUNTEER_APPLICATION_RECEIVED => Ok((
            TYPE_VOLUNTEER_APPLICATION_RECEIVED,
            email_model::volunteer_application_received_dedupe_key(st.aggregate_id),
        )),
        VOLUNTEER_ASSIGNMENT_REVIEWED => {
            let decision = st
                .decision
                .as_deref()
                .and_then(VolunteerReviewDecision::parse_token)
                .ok_or_else(|| DbErr::Custom("outbox:invalid_decision_payload".to_string()))?;
            Ok((
                TYPE_VOLUNTEER_ASSIGNMENT_REVIEWED,
                email_model::volunteer_assignment_reviewed_dedupe_key(st.aggregate_id, decision),
            ))
        }
        VOLUNTEER_ASSIGNMENT_COMPLETED => Ok((
            TYPE_VOLUNTEER_ASSIGNMENT_COMPLETED,
            email_model::volunteer_assignment_completed_dedupe_key(st.aggregate_id),
        )),
        _ => Err(DbErr::Custom("outbox:unknown_event_type".to_string())),
    }
}

const TARGET_FROM_APPLICATION: &str = r"SELECT p.user_id, p.event_id, u.email, e.title AS event_title,
           (u.status = 'active' AND u.email_verified_at IS NOT NULL) AS in_app_eligible,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)
            AND NOT EXISTS (
                SELECT 1
                  FROM email_suppressions es
                 WHERE es.email_normalized = lower(btrim(u.email))
                   AND es.active = true
            )) AS email_eligible
      FROM attendee_applications a
      JOIN event_participations p ON p.id = a.participation_id
      JOIN events e ON e.id = p.event_id
      JOIN users u ON u.id = p.user_id
     WHERE a.id = $1::bigint";

const TARGET_FROM_SUBMISSION: &str = r"SELECT p.user_id, p.event_id, u.email, e.title AS event_title,
           (u.status = 'active' AND u.email_verified_at IS NOT NULL) AS in_app_eligible,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)
            AND NOT EXISTS (
                SELECT 1
                  FROM email_suppressions es
                 WHERE es.email_normalized = lower(btrim(u.email))
                   AND es.active = true
            )) AS email_eligible
      FROM speaker_submissions s
      JOIN event_participations p ON p.id = s.participation_id
      JOIN events e ON e.id = p.event_id
      JOIN users u ON u.id = p.user_id
     WHERE s.id = $1::bigint";

const TARGET_FROM_CO_SPEAKER: &str = r"SELECT cs.user_id, cs.event_id, u.email, e.title AS event_title,
           (u.status = 'active' AND u.email_verified_at IS NOT NULL) AS in_app_eligible,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)
            AND NOT EXISTS (
                SELECT 1
                  FROM email_suppressions es
                 WHERE es.email_normalized = lower(btrim(u.email))
                   AND es.active = true
            )) AS email_eligible
      FROM speaker_submission_co_speakers cs
      JOIN events e ON e.id = cs.event_id
      JOIN users u ON u.id = cs.user_id
     WHERE cs.id = $1::bigint";

const TARGET_FROM_VOLUNTEER: &str = r"SELECT eva.user_id, eva.event_id, u.email, e.title AS event_title,
           (u.status = 'active' AND u.email_verified_at IS NOT NULL) AS in_app_eligible,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)
            AND NOT EXISTS (
                SELECT 1
                  FROM email_suppressions es
                 WHERE es.email_normalized = lower(btrim(u.email))
                   AND es.active = true
            )) AS email_eligible
      FROM event_volunteer_assignments eva
      JOIN events e ON e.id = eva.event_id
      JOIN users u ON u.id = eva.user_id
     WHERE eva.id = $1::bigint";

fn in_app_copy_for_single_recipient(
    event_type: &str,
    decision: Option<&str>,
) -> (&'static str, &'static str, &'static str) {
    match event_type {
        ATTENDEE_APPLICATION_RECEIVED => (
            "Registration application received",
            "Your registration application for ",
            " has been received and is pending review.",
        ),
        ATTENDEE_APPLICATION_REVIEWED => match decision {
            Some("approve") => (
                "Registration approved",
                "Your registration for ",
                " has been approved.",
            ),
            _ => (
                "Registration update",
                "Your registration for ",
                " was not approved.",
            ),
        },
        ATTENDEE_REGISTRATION_REVOKED => (
            "Registration revoked",
            "Your registration for ",
            " was revoked.",
        ),
        SPEAKER_SUBMISSION_RECEIVED => (
            "Speaker proposal received",
            "Your speaker proposal for ",
            " has been received.",
        ),
        SPEAKER_SUBMISSION_REVIEWED => match decision {
            Some("approve") => (
                "Speaker proposal approved",
                "Your speaker proposal for ",
                " has been approved.",
            ),
            _ => (
                "Speaker proposal update",
                "Your speaker proposal for ",
                " was not selected.",
            ),
        },
        SPEAKER_SUBMISSION_REVOKED => (
            "Speaker approval revoked",
            "Your speaker approval for ",
            " has been revoked.",
        ),
        SPEAKER_SUBMISSION_REVISION_REQUESTED => (
            "Speaker proposal revision requested",
            "Organizers requested revisions to your speaker proposal for ",
            ".",
        ),
        CO_SPEAKER_INVITED => (
            "Co-speaker invitation received",
            "You have been invited as a co-speaker for ",
            ".",
        ),
        VOLUNTEER_APPLICATION_RECEIVED => (
            "Volunteer application received",
            "Your volunteer application for ",
            " has been received and is pending review.",
        ),
        VOLUNTEER_ASSIGNMENT_REVIEWED => match decision {
            Some("approve") => (
                "Volunteer application approved",
                "Your volunteer application for ",
                " has been approved.",
            ),
            _ => (
                "Volunteer application update",
                "Your volunteer application for ",
                " was not approved.",
            ),
        },
        VOLUNTEER_ASSIGNMENT_COMPLETED => (
            "Thank you for volunteering",
            "Your volunteer shift for ",
            " has been confirmed as completed.",
        ),
        _ => ("Event notification", "You have an update regarding ", "."),
    }
}
#[doc(hidden)]
pub async fn create_single_recipient_in_tx(
    tx: &DatabaseTransaction,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<SingleRecipientStep, DbErr> {
    let Some(st) = renew_single_recipient_lease(tx, s, outbox_id, token).await? else {
        return Ok(SingleRecipientStep::LeaseLost);
    };
    let (notification_type, email_dedupe_key) = single_recipient_spec(&st)?;
    let (in_app_title, in_app_prefix, in_app_suffix) =
        in_app_copy_for_single_recipient(st.event_type.as_str(), st.decision.as_deref());
    let policy = email_ownership_policies::load_effective_policy(tx).await?;
    let is_submission = matches!(
        st.event_type.as_str(),
        SPEAKER_SUBMISSION_RECEIVED
            | SPEAKER_SUBMISSION_REVIEWED
            | SPEAKER_SUBMISSION_REVOKED
            | SPEAKER_SUBMISSION_REVISION_REQUESTED
    );
    let is_co_speaker = st.event_type.as_str() == CO_SPEAKER_INVITED;
    let is_volunteer = matches!(
        st.event_type.as_str(),
        VOLUNTEER_APPLICATION_RECEIVED
            | VOLUNTEER_ASSIGNMENT_REVIEWED
            | VOLUNTEER_ASSIGNMENT_COMPLETED
    );
    let target_sql = if is_co_speaker {
        TARGET_FROM_CO_SPEAKER
    } else if is_volunteer {
        TARGET_FROM_VOLUNTEER
    } else if is_submission {
        TARGET_FROM_SUBMISSION
    } else {
        TARGET_FROM_APPLICATION
    };
    let in_app_target_path = if is_co_speaker {
        "'/me/submissions'"
    } else {
        "'/me/participations'"
    };

    let row = tx
        .query_one_raw(stmt(
            &format!(
                r"WITH target AS (
    {target_sql}
),
ins_in_app AS (
    INSERT INTO user_notifications
           (pid, user_id, event_id, outbox_event_id, notification_type, dedupe_key,
            title, body, target_path, created_at, updated_at)
    SELECT gen_random_uuid(), t.user_id, t.event_id, $3::bigint, $2::text, $4::text,
           $6::text,
           $7::text || COALESCE(NULLIF(left(btrim(regexp_replace(t.event_title, E'[\r\n\t]+', ' ', 'g')), 140), ''), 'this event') || $8::text,
           {in_app_target_path}, now(), now()
      FROM target t
     WHERE t.in_app_eligible
    ON CONFLICT (dedupe_key) DO NOTHING
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), $2::text, t.user_id, t.event_id, $3::bigint,
           t.email, $4::text, 'pending', now(), now()
      FROM target t
     WHERE t.email_eligible
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*) FROM target) AS target_count,
       (SELECT id FROM ins LIMIT 1) AS inserted_id"
            ),
            vec![
                st.aggregate_id.into(),
                notification_type.into(),
                outbox_id.into(),
                email_dedupe_key.into(),
                policy.require_email_ownership_for_event_emails.into(),
                in_app_title.into(),
                in_app_prefix.into(),
                in_app_suffix.into(),
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("outbox:single_recipient_select_returned_no_row".into()))?;

    let target_count: i64 = row.try_get("", "target_count")?;
    if target_count == 0 {
        return Err(DbErr::Custom(if is_volunteer {
            "outbox:volunteer_assignment_not_found".to_string()
        } else if is_submission {
            "outbox:submission_not_found".to_string()
        } else {
            "outbox:application_not_found".to_string()
        }));
    }
    let inserted_id: Option<i64> = row.try_get("", "inserted_id")?;
    if inserted_id.is_some() {
        let updated = tx
            .execute_raw(stmt(
                r"UPDATE outbox_events
   SET recipients_created = recipients_created + 1,
       updated_at = now()
 WHERE id = $1::bigint AND lease_token = $2::uuid",
                vec![outbox_id.into(), token.into()],
            ))
            .await?
            .rows_affected();
        if updated == 0 {
            return Ok(SingleRecipientStep::LeaseLost);
        }
    }
    Ok(SingleRecipientStep::Done { inserted_id })
}

pub async fn create_single_recipient(
    db: &DatabaseConnection,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> Result<SingleRecipientStep, DbErr> {
    let tx = db.begin().await?;
    tx.execute_unprepared("SET LOCAL lock_timeout = '3s'")
        .await?;
    tx.execute_unprepared(&format!(
        "SET LOCAL statement_timeout = '{}s'",
        s.fanout_statement_timeout_seconds
    ))
    .await?;
    let step = create_single_recipient_in_tx(&tx, s, outbox_id, token).await?;
    if step == SingleRecipientStep::LeaseLost {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(step)
}

pub async fn dispatch_attendee_application(
    ctx: &AppContext,
    s: &NotificationSettings,
    outbox_id: i64,
    token: Uuid,
) -> FanOutResult {
    match create_single_recipient(&ctx.db, s, outbox_id, token).await {
        Ok(SingleRecipientStep::LeaseLost) => FanOutResult::LeaseLost,
        Ok(SingleRecipientStep::Done { inserted_id }) => {
            if let Some(email_id) = inserted_id {
                enqueue_emails(ctx, outbox_id, &[email_id]).await;
            }
            FanOutResult::Done
        }
        Err(err) => classify_fan_out_error(&err),
    }
}
