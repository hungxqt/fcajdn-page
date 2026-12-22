//! Self-service personal data export (Finding 38).
//!
//! Password-gated snapshot of the caller's own profile, participations, speaker activity,
//! check-ins, certificates, feedback, Q&A questions, topic bank requests, badges, recaps,
//! notification preferences, passkey metadata, active sessions, and the community contribution
//! ledger rows (public fields only). Never exports secret hashes.

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, Statement};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::{
    authz::{AccountStatus, Actor},
    errors::AppError,
    models::{
        _entities::{
            event_directory_opt_ins, notification_preferences, user_avatars, user_passkeys,
            user_sessions,
        },
        member_leaderboard_settings, user_oauth_identities,
        user_passkeys::Model as PasskeyModel,
        users::Model as UserModel,
    },
    services::{
        begin_locking_tx,
        identity::{db_now, ensure_active_status, preverify_password_for_step_up},
        step_up::{self, StepUpAction},
    },
    settings::AppSettings,
    views::{
        auth::LinkedOAuthIdentityView,
        common::rfc3339,
        users::{ActiveSessionView, PasskeyView, UserView},
    },
};

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ExportMemberProfileView {
    pub member_bio: Option<String>,
    pub interest_tags: Vec<String>,
    pub expertise_tags: Vec<String>,
    pub public_profile_enabled: bool,
    pub profile_show_bio_and_tags: bool,
    pub profile_show_professional_info: bool,
    pub profile_show_links: bool,
    pub profile_show_attendance_history: bool,
    pub profile_show_speaking_history: bool,
    pub profile_show_certificates: bool,
    pub profile_show_badges: bool,
    pub profile_show_volunteering: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ExportCalendarFeedView {
    pub has_active_token: bool,
    pub rotated_at: Option<String>,
    pub revoked_at: Option<String>,
    pub last_fetched_at: Option<String>,
    pub include_volunteer_shifts: bool,
    pub reminder_minutes: Option<i16>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ExportNotificationPreferenceView {
    pub notification_type: String,
    pub email_enabled: bool,
    pub scope: String,
    pub series_slug: Option<String>,
    pub topic_tag: Option<String>,
    pub updated_at: String,
}

/// The member's own contribution ledger rows and leaderboard opt-in (design 4.14). Public fields
/// only: no internal reasons, actors, operations or evidence.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct ExportCommunityContributionsView {
    pub leaderboard_opt_in: bool,
    pub leaderboard_opted_in_at: Option<String>,
    /// `{ id, kind, entry_type, points, contributed_at, recorded_at, public_description,
    /// event_title, topic_title, status }`, newest first. `status` is `counted`, `reversed` or
    /// `replaced`.
    #[ts(type = "Array<Record<string, unknown>>")]
    pub entries: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
pub struct PersonalDataExportView {
    pub exported_at: String,
    pub schema_version: String,
    pub profile: UserView,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub registrations: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub speaker_submissions: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub co_speaker_invitations: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub check_ins: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub certificates: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub feedbacks: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub qa_questions: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub topic_requests: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub topic_votes: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub topic_speaker_interests: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub badges: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub event_recaps: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub lucky_draw_wins: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub photo_takedown_requests: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub lab_checklist_progress: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub directory_opt_ins: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub poll_votes: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub attributions: Vec<Value>,
    #[ts(type = "Array<Record<string, unknown>>")]
    pub volunteer_assignments: Vec<Value>,
    pub notification_preferences: Vec<ExportNotificationPreferenceView>,
    pub calendar_feed: Option<ExportCalendarFeedView>,
    pub member_profile: ExportMemberProfileView,
    pub active_sessions: Vec<ActiveSessionView>,
    pub passkeys: Vec<PasskeyView>,
    pub linked_oauth_identities: Vec<LinkedOAuthIdentityView>,
    pub personalization_enabled: bool,
    pub community_contributions: ExportCommunityContributionsView,
}

async fn query_json_rows(
    ctx: &AppContext,
    sql: &str,
    user_id: i64,
) -> Result<Vec<Value>, AppError> {
    let rows = ctx
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [user_id.into()],
        ))
        .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let item: Value = row.try_get("", "item")?;
        out.push(item);
    }
    Ok(out)
}

/// Export all non-secret personal data belonging to `actor` after unified step-up verification.
///
/// # Errors
/// `Unauthorized`, `AccountSuspended`/`AccountDeactivated`, `InvalidCredentials`,
/// `StepUpRequired`/`StepUpInvalid`, or DB errors.
pub async fn export_personal_data(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    current_session_id: i64,
    current_password: Option<&str>,
    step_up_token: Option<&str>,
) -> Result<PersonalDataExportView, AppError> {
    let settings = AppSettings::get(ctx)?;
    let preverified =
        preverify_password_for_step_up(ctx, actor, actor_tv, current_password).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let Some(user) = UserModel::find_by_id_for_update(&tx, actor.id).await? else {
        return Err(AppError::Unauthorized);
    };
    if user.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    if user.account_status()? != AccountStatus::Active {
        ensure_active_status(user.account_status()?)?;
    }
    let tx_now = db_now(&tx).await?;
    if user.locked_until.is_some_and(|until| until > tx_now) {
        return Err(AppError::InvalidCredentials);
    }
    step_up::authorize_in_tx(
        &tx,
        &settings,
        &user,
        current_session_id,
        StepUpAction::DataExport,
        Some("data_export"),
        step_up_token,
        preverified.as_ref(),
    )
    .await?;
    tx.commit().await?;

    let avatar = user_avatars::Entity::find()
        .filter(user_avatars::Column::UserId.eq(user.id))
        .filter(user_avatars::Column::Status.eq("active"))
        .one(&ctx.db)
        .await?;

    let leaderboard_setting =
        member_leaderboard_settings::Model::find_by_user(&ctx.db, user.id).await?;

    let registrations = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', ep.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'status', ep.status,
           'reason', aa.reason,
           'review_note', aa.review_note,
           'submitted_at', aa.submitted_at,
           'registered_at', ep.registered_at,
           'cancelled_at', ep.cancelled_at
         ) AS item
         FROM event_participations ep
         JOIN events e ON e.id = ep.event_id
         LEFT JOIN attendee_applications aa ON aa.participation_id = ep.id
         WHERE ep.user_id = $1 AND ep.participation_type = 'attendee'
         ORDER BY ep.created_at DESC, ep.id DESC",
        user.id,
    )
    .await?;

    let speaker_submissions = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', ss.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'status', ep.status,
           'topic_title', ss.topic_title,
           'topic_description', ss.topic_description,
           'speaker_bio', ss.speaker_bio,
           'tags', ss.tags,
           'estimated_duration_minutes', ss.estimated_duration_minutes,
           'session_starts_at', ss.session_starts_at,
           'session_ends_at', ss.session_ends_at,
           'session_room', ss.session_room,
           'recording_url', ss.recording_url,
           'repo_url', ss.repo_url,
           'submitted_at', ss.submitted_at
         ) AS item
         FROM event_participations ep
         JOIN events e ON e.id = ep.event_id
         JOIN speaker_submissions ss ON ss.participation_id = ep.id
         WHERE ep.user_id = $1 AND ep.participation_type = 'speaker'
         ORDER BY ss.submitted_at DESC, ss.id DESC",
        user.id,
    )
    .await?;

    let co_speaker_invitations = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', cs.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'topic_title', ss.topic_title,
           'status', cs.status,
           'speaker_bio', cs.speaker_bio,
           'responded_at', cs.responded_at,
           'created_at', cs.created_at
         ) AS item
         FROM speaker_submission_co_speakers cs
         JOIN events e ON e.id = cs.event_id
         JOIN speaker_submissions ss ON ss.id = cs.submission_id
         WHERE cs.user_id = $1
         ORDER BY cs.created_at DESC, cs.id DESC",
        user.id,
    )
    .await?;

    let check_ins = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', c.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'checked_in_at', c.checked_in_at,
           'method', c.method
         ) AS item
         FROM event_check_ins c
         JOIN events e ON e.id = c.event_id
         WHERE c.user_id = $1
         ORDER BY c.checked_in_at DESC, c.id DESC",
        user.id,
    )
    .await?;

    let certificates = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', ec.pid,
           'certificate_code', ec.certificate_code,
           'event_id', e.pid,
           'event_title', ec.event_title_snapshot,
           'role_kind', ec.role_kind,
           'topic_title', ec.topic_title_snapshot,
           'issued_at', ec.issued_at
         ) AS item
         FROM event_certificates ec
         JOIN events e ON e.id = ec.event_id
         WHERE ec.user_id = $1
         ORDER BY ec.issued_at DESC, ec.id DESC",
        user.id,
    )
    .await?;

    let feedbacks = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', ef.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'overall_rating', ef.overall_rating,
           'comment', ef.comment,
           'created_at', ef.created_at
         ) AS item
         FROM event_feedbacks ef
         JOIN events e ON e.id = ef.event_id
         WHERE ef.user_id = $1
         ORDER BY ef.created_at DESC, ef.id DESC",
        user.id,
    )
    .await?;

    let qa_questions = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', eq.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'body', eq.body,
           'is_anonymous', eq.is_anonymous,
           'status', eq.status,
           'upvote_count', eq.upvote_count,
           'created_at', eq.created_at
         ) AS item
         FROM event_questions eq
         JOIN events e ON e.id = eq.event_id
         WHERE eq.author_user_id = $1
         ORDER BY eq.created_at DESC, eq.id DESC",
        user.id,
    )
    .await?;

    let topic_requests = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', ctr.pid,
           'title', ctr.title,
           'description', ctr.description,
           'tags', ctr.tags,
           'status', ctr.status,
           'vote_count', ctr.vote_count,
           'speaker_interest_count', ctr.speaker_interest_count,
           'moderation_note', ctr.moderation_note,
           'withdrawn_at', ctr.withdrawn_at,
           'created_at', ctr.created_at
         ) AS item
         FROM community_topic_requests ctr
         WHERE ctr.author_user_id = $1
         ORDER BY ctr.created_at DESC, ctr.id DESC",
        user.id,
    )
    .await?;

    let topic_votes = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'topic_request_id', ctr.pid,
           'title', ctr.title,
           'voted_at', v.created_at
         ) AS item
         FROM community_topic_votes v
         JOIN community_topic_requests ctr ON ctr.id = v.topic_request_id
         WHERE v.user_id = $1
         ORDER BY v.created_at DESC",
        user.id,
    )
    .await?;

    let topic_speaker_interests = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'topic_request_id', ctr.pid,
           'title', ctr.title,
           'note', si.note,
           'created_at', si.created_at,
           'updated_at', si.updated_at
         ) AS item
         FROM community_topic_speaker_interests si
         JOIN community_topic_requests ctr ON ctr.id = si.topic_request_id
         WHERE si.user_id = $1
         ORDER BY si.created_at DESC",
        user.id,
    )
    .await?;

    let badges = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', ub.pid,
           'slug', b.slug,
           'name', b.name,
           'description', b.description,
           'awarded_at', ub.awarded_at
         ) AS item
         FROM user_badges ub
         JOIN badges b ON b.id = ub.badge_id
         WHERE ub.user_id = $1
         ORDER BY ub.awarded_at DESC, ub.id DESC",
        user.id,
    )
    .await?;

    let event_recaps = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', r.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'summary', r.summary_json,
           'generated_at', r.generated_at
         ) AS item
         FROM user_event_recaps r
         JOIN events e ON e.id = r.event_id
         WHERE r.user_id = $1
         ORDER BY r.generated_at DESC",
        user.id,
    )
    .await?;

    let lucky_draw_wins = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', w.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'prize_id', p.pid,
           'prize_title', p.title,
           'round_number', w.round_number,
           'eligible_pool_size', w.eligible_pool_size,
           'status', w.status,
           'drawn_at', w.drawn_at,
           'claimed_at', w.claimed_at,
           'forfeited_at', w.forfeited_at,
           'forfeit_reason', w.forfeit_reason
         ) AS item
         FROM event_lucky_draw_winners w
         JOIN event_lucky_draw_prizes p ON p.id = w.prize_id
         JOIN events e ON e.id = w.event_id
         WHERE w.user_id = $1
         ORDER BY w.drawn_at DESC, w.id DESC",
        user.id,
    )
    .await?;

    let photo_takedown_requests = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', r.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'photo_id', p.pid,
           'reason', r.reason,
           'status', r.status,
           'resolution_note', r.resolution_note,
           'resolved_at', r.resolved_at,
           'created_at', r.created_at
         ) AS item
         FROM event_photo_takedown_requests r
         JOIN events e ON e.id = r.event_id
         JOIN event_photos p ON p.id = r.photo_id
         WHERE r.requester_user_id = $1
         ORDER BY r.created_at DESC, r.id DESC",
        user.id,
    )
    .await?;

    let lab_checklist_progress = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'event_id', e.pid,
           'event_title', e.title,
           'item_id', i.pid,
           'item_title', i.title,
           'category', i.category,
           'is_required', i.is_required,
           'item_status', i.status,
           'completed_at', p.completed_at
         ) AS item
         FROM event_lab_checklist_progress p
         JOIN event_lab_checklist_items i ON i.id = p.item_id
         JOIN events e ON e.id = p.event_id
         WHERE p.user_id = $1
         ORDER BY p.completed_at DESC, p.item_id DESC",
        user.id,
    )
    .await?;

    let directory_opt_ins = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', o.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'opted_in', o.opted_in,
           'show_linkedin', o.show_linkedin,
           'show_github', o.show_github,
           'focus_tags', to_jsonb(o.focus_tags),
           'networking_note', o.networking_note,
           'opted_in_at', o.opted_in_at,
           'withdrawn_at', o.withdrawn_at,
           'created_at', o.created_at,
           'updated_at', o.updated_at
         ) AS item
         FROM event_directory_opt_ins o
         JOIN events e ON e.id = o.event_id
         WHERE o.user_id = $1
         ORDER BY o.updated_at DESC, o.id DESC",
        user.id,
    )
    .await?;
    let _ = event_directory_opt_ins::Entity;

    let poll_votes = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'poll_id', p.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'question', p.question,
           'poll_kind', p.poll_kind,
           'selected_option_labels', COALESCE(
             (
               SELECT jsonb_agg(o.label ORDER BY o.display_order ASC, o.id ASC)
                 FROM event_poll_vote_selections vs
                 JOIN event_poll_options o ON o.id = vs.option_id
                WHERE vs.submission_id = s.id
             ),
             '[]'::jsonb
           ),
           'vote_version', s.vote_version,
           'is_correct', CASE WHEN p.answer_revealed_at IS NOT NULL THEN s.is_correct ELSE NULL END,
           'voted_at', s.created_at,
           'updated_at', s.updated_at
         ) AS item
         FROM event_poll_vote_submissions s
         JOIN event_polls p ON p.id = s.poll_id
         JOIN events e ON e.id = s.event_id
         WHERE s.user_id = $1
           AND p.is_anonymous = FALSE
         ORDER BY s.created_at DESC, s.id DESC",
        user.id,
    )
    .await?;

    let attributions = query_json_rows(
        ctx,
        "SELECT jsonb_build_object(
           'id', ea.pid,
           'event_id', e.pid,
           'event_title', e.title,
           'source_channel', ea.source_channel,
           'source_key', ea.source_key,
           'referral_code', rc.code,
           'utm_source', ea.utm_source,
           'utm_medium', ea.utm_medium,
           'utm_campaign', ea.utm_campaign,
           'utm_content', ea.utm_content,
           'self_reported_source', ea.self_reported_source,
           'captured_at', ea.captured_at,
           'created_at', ea.created_at
         ) AS item
         FROM event_attributions ea
         JOIN events e ON e.id = ea.event_id
         LEFT JOIN referral_codes rc ON rc.id = ea.referral_code_id
         WHERE ea.user_id = $1
         ORDER BY ea.created_at DESC, ea.id DESC",
        user.id,
    )
    .await?;
    let community_contributions = ExportCommunityContributionsView {
        leaderboard_opt_in: leaderboard_setting
            .as_ref()
            .is_some_and(|row| row.opted_in),
        leaderboard_opted_in_at: leaderboard_setting
            .as_ref()
            .and_then(|row| row.opted_in_at)
            .map(rfc3339),
        entries: query_json_rows(
            ctx,
            "SELECT jsonb_build_object(
               'id', e.pid,
               'kind', e.kind,
               'entry_type', e.entry_type,
               'points', e.points,
               'contributed_at', e.contributed_at,
               'recorded_at', e.recorded_at,
               'public_description', e.public_description,
               'event_title', e.event_title_snapshot,
               'topic_title', t.title,
               'status', CASE
                 WHEN EXISTS (SELECT 1 FROM contribution_entries rp WHERE rp.replaces_entry_id = e.id)
                   THEN 'replaced'
                 WHEN EXISTS (SELECT 1 FROM contribution_entries rv WHERE rv.reverses_entry_id = e.id)
                   THEN 'reversed'
                 ELSE 'counted'
               END
             ) AS item
             FROM contribution_entries e
             LEFT JOIN community_topic_requests t
                    ON e.source_type = 'topic_request' AND t.id = e.source_id
             WHERE e.member_user_id = $1
             ORDER BY e.contributed_at DESC, e.id DESC",
            user.id,
        )
        .await?,
    };

    let pref_rows = ctx
        .db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT np.notification_type, np.email_enabled, s.slug AS series_slug, np.topic_tag, np.updated_at
             FROM notification_preferences np
             LEFT JOIN event_series s ON s.id = np.series_id
             WHERE np.user_id = $1
             ORDER BY np.id ASC",
            [user.id.into()],
        ))
        .await?;
    let mut pref_views = Vec::with_capacity(pref_rows.len());
    for row in pref_rows {
        let series_slug: Option<String> = row.try_get("", "series_slug")?;
        let topic_tag: Option<String> = row.try_get("", "topic_tag")?;
        let scope = if series_slug.is_some() {
            "series".to_string()
        } else if topic_tag.is_some() {
            "topic_tag".to_string()
        } else {
            "global".to_string()
        };
        let updated_at: chrono::DateTime<chrono::FixedOffset> = row.try_get("", "updated_at")?;
        pref_views.push(ExportNotificationPreferenceView {
            notification_type: row.try_get("", "notification_type")?,
            email_enabled: row.try_get("", "email_enabled")?,
            scope,
            series_slug,
            topic_tag,
            updated_at: rfc3339(updated_at),
        });
    }
    let _ = notification_preferences::Entity;

    let active_sessions: Vec<ActiveSessionView> =
        crate::models::user_sessions::list_active_for_user(&ctx.db, user.id)
            .await?
            .into_iter()
            .map(|s| ActiveSessionView::from_model(&s, current_session_id))
            .collect();
    let _ = user_sessions::Entity;

    let passkeys: Vec<PasskeyView> = PasskeyModel::list_active_for_user(&ctx.db, user.id)
        .await?
        .into_iter()
        .map(|k| PasskeyView::from_model(&k))
        .collect();
    let _ = user_passkeys::Entity;

    let volunteer_assignments =
        crate::services::volunteers::list_for_data_export(&ctx.db, user.id).await?;

    let linked_oauth_identities: Vec<LinkedOAuthIdentityView> =
        user_oauth_identities::Model::list_active_for_user(&ctx.db, user.id)
            .await?
            .into_iter()
            .map(|id| LinkedOAuthIdentityView {
                id: id.pid,
                provider: id.provider,
                email: id.provider_email,
                email_verified: id.provider_email_verified,
                hosted_domain: id.hosted_domain,
                linked_at: rfc3339(id.created_at),
                last_authenticated_at: id.last_authenticated_at.map(rfc3339),
            })
            .collect();

    let calendar_feed =
        crate::models::user_calendar_feeds::Model::find_by_user_id(&ctx.db, user.id)
            .await?
            .map(|row| {
                let active = row.has_active_token();
                ExportCalendarFeedView {
                    has_active_token: active,
                    rotated_at: active.then(|| rfc3339(row.rotated_at)),
                    revoked_at: row.revoked_at.map(rfc3339),
                    last_fetched_at: row.last_fetched_at.map(rfc3339),
                    include_volunteer_shifts: row.include_volunteer_shifts,
                    reminder_minutes: row.reminder_minutes,
                    created_at: rfc3339(row.created_at),
                }
            });

    let member_profile = ExportMemberProfileView {
        member_bio: user.member_bio.clone(),
        interest_tags: user.interest_tags.clone(),
        expertise_tags: user.expertise_tags.clone(),
        public_profile_enabled: user.public_profile_enabled,
        profile_show_bio_and_tags: user.profile_show_bio_and_tags,
        profile_show_professional_info: user.profile_show_professional_info,
        profile_show_links: user.profile_show_links,
        profile_show_attendance_history: user.profile_show_attendance_history,
        profile_show_speaking_history: user.profile_show_speaking_history,
        profile_show_certificates: user.profile_show_certificates,
        profile_show_badges: user.profile_show_badges,
        profile_show_volunteering: user.profile_show_volunteering,
    };

    Ok(PersonalDataExportView {
        exported_at: rfc3339(Utc::now().fixed_offset()),
        schema_version: "wave5.v1".to_string(),
        profile: UserView::with_avatar_and_ttl(
            &user,
            avatar.as_ref(),
            settings.auth.email_verification_ttl_hours,
        ),
        registrations,
        speaker_submissions,
        co_speaker_invitations,
        check_ins,
        certificates,
        feedbacks,
        qa_questions,
        topic_requests,
        topic_votes,
        topic_speaker_interests,
        badges,
        event_recaps,
        lucky_draw_wins,
        photo_takedown_requests,
        lab_checklist_progress,
        directory_opt_ins,
        poll_votes,
        attributions,
        volunteer_assignments,
        notification_preferences: pref_views,
        calendar_feed,
        member_profile,
        active_sessions,
        passkeys,
        linked_oauth_identities,
        personalization_enabled: user.personalization_enabled,
        community_contributions,
    })
}
