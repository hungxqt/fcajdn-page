use crate::{
    models::{
        email_notifications::{
            self as email_model, ApplicationDecision, SpeakerReviewDecision,
            TYPE_ATTENDEE_APPLICATION_RECEIVED, TYPE_ATTENDEE_APPLICATION_REVIEWED,
            TYPE_ATTENDEE_REGISTRATION_REVOKED, TYPE_EXTRA_SLOT_ALLOCATED,
            TYPE_SPEAKER_FALLBACK_UNAVAILABLE, TYPE_SPEAKER_SUBMISSION_RECEIVED,
            TYPE_SPEAKER_SUBMISSION_REVIEWED, TYPE_SPEAKER_SUBMISSION_REVISION_REQUESTED,
            TYPE_SPEAKER_SUBMISSION_REVOKED, TYPE_WAITLIST_JOINED, TYPE_WAITLIST_PROMOTED,
        },
        outbox_events::{
            ATTENDEE_APPLICATION_RECEIVED, ATTENDEE_APPLICATION_REVIEWED,
            ATTENDEE_REGISTRATION_REVOKED, EXTRA_SLOT_ALLOCATED, SPEAKER_FALLBACK_UNAVAILABLE,
            SPEAKER_SUBMISSION_RECEIVED, SPEAKER_SUBMISSION_REVIEWED,
            SPEAKER_SUBMISSION_REVISION_REQUESTED, SPEAKER_SUBMISSION_REVOKED, WAITLIST_JOINED,
            WAITLIST_PROMOTED,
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
        WAITLIST_JOINED => Ok((
            TYPE_WAITLIST_JOINED,
            email_model::waitlist_joined_dedupe_key(st.aggregate_id),
        )),
        WAITLIST_PROMOTED => Ok((
            TYPE_WAITLIST_PROMOTED,
            email_model::waitlist_promoted_dedupe_key(st.aggregate_id),
        )),
        SPEAKER_FALLBACK_UNAVAILABLE => Ok((
            TYPE_SPEAKER_FALLBACK_UNAVAILABLE,
            email_model::speaker_fallback_unavailable_dedupe_key(st.aggregate_id),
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
        EXTRA_SLOT_ALLOCATED => Ok((
            TYPE_EXTRA_SLOT_ALLOCATED,
            email_model::extra_slot_allocated_dedupe_key(st.aggregate_id),
        )),
        _ => Err(DbErr::Custom("outbox:unknown_event_type".to_string())),
    }
}

const TARGET_FROM_APPLICATION: &str = r"SELECT p.user_id, p.event_id, u.email,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)) AS eligible
      FROM attendee_applications a
      JOIN event_participations p ON p.id = a.participation_id
      JOIN users u ON u.id = p.user_id
     WHERE a.id = $1::bigint";

const TARGET_FROM_FALLBACK: &str = r"SELECT p.user_id, p.event_id, u.email,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)) AS eligible
      FROM speaker_submission_fallbacks f
      JOIN speaker_submissions s ON s.id = f.submission_id
      JOIN event_participations p ON p.id = s.participation_id
      JOIN users u ON u.id = p.user_id
     WHERE f.id = $1::bigint";

const TARGET_FROM_SUBMISSION: &str = r"SELECT p.user_id, p.event_id, u.email,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)) AS eligible
      FROM speaker_submissions s
      JOIN event_participations p ON p.id = s.participation_id
      JOIN users u ON u.id = p.user_id
     WHERE s.id = $1::bigint";

const TARGET_FROM_EXTRA_SLOT_ALLOCATION: &str = r"SELECT esa.beneficiary_user_id AS user_id, esa.event_id, u.email,
           (u.status = 'active'
            AND u.email_verified_at IS NOT NULL
            AND (NOT $5::boolean OR u.email_ownership_verified_at IS NOT NULL)) AS eligible
      FROM event_extra_slot_allocations esa
      JOIN users u ON u.id = esa.beneficiary_user_id
     WHERE esa.id = $1::bigint";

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
    let policy = email_ownership_policies::load_effective_policy(tx).await?;
    let is_submission = matches!(
        st.event_type.as_str(),
        SPEAKER_SUBMISSION_RECEIVED
            | SPEAKER_SUBMISSION_REVIEWED
            | SPEAKER_SUBMISSION_REVOKED
            | SPEAKER_SUBMISSION_REVISION_REQUESTED
    );
    let is_extra_slot = st.event_type == EXTRA_SLOT_ALLOCATED;
    let target_sql = if st.event_type == SPEAKER_FALLBACK_UNAVAILABLE {
        TARGET_FROM_FALLBACK
    } else if is_submission {
        TARGET_FROM_SUBMISSION
    } else if is_extra_slot {
        TARGET_FROM_EXTRA_SLOT_ALLOCATION
    } else {
        TARGET_FROM_APPLICATION
    };

    let row = tx
        .query_one_raw(stmt(
            &format!(
                r"WITH target AS (
    {target_sql}
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), $2::text, t.user_id, t.event_id, $3::bigint,
           t.email, $4::text, 'pending', now(), now()
      FROM target t
     WHERE t.eligible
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
            ],
        ))
        .await?
        .ok_or_else(|| DbErr::Custom("outbox:single_recipient_select_returned_no_row".into()))?;

    let target_count: i64 = row.try_get("", "target_count")?;
    if target_count == 0 {
        return Err(DbErr::Custom(if is_submission {
            "outbox:submission_not_found".to_string()
        } else if is_extra_slot {
            "outbox:extra_slot_allocation_not_found".to_string()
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
