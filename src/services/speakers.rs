//! Public speaker portfolio (`API-110`) and public speaker avatar (`API-111`) services.

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::models::profile_links::ProfilePlatform;
use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        _entities::event_participations, speaker_submission_files::Model as SubmissionFileModel,
        speaker_submissions, user_avatars, users,
    },
    services::avatars::{self, AvatarDownload},
    settings::AppSettings,
    views::{
        common::rfc3339,
        speaker_submissions::SharedSlideProgramView,
        speakers::{
            PublicSpeakerProfileView, SpeakerPortfolioEventView, SpeakerPortfolioTalkView,
            SpeakerPortfolioView,
        },
    },
};

fn parse_uuid_or_not_found(raw: &str) -> Result<uuid::Uuid, AppError> {
    uuid::Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

/// Public speaker portfolio (`API-110`): active account with at least one approved talk
/// on a `published` or `completed` event.
///
/// Anti-enumeration: malformed UUID, unknown user, suspended/deactivated user, or zero
/// qualifying approved talks all return `AppError::NotFound`.
///
/// # Errors
/// `NotFound` when unavailable/ineligible; database errors.
pub async fn get_public_portfolio(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    speaker_id_raw: &str,
) -> Result<SpeakerPortfolioView, AppError> {
    let speaker_pid = parse_uuid_or_not_found(speaker_id_raw)?;
    let speaker = users::Model::find_by_pid(&ctx.db, &speaker_pid.to_string()).await?;

    let user_status = speaker.account_status()?;
    if user_status != AccountStatus::Active {
        return Err(AppError::NotFound);
    }

    let talk_rows =
        speaker_submissions::Model::list_approved_public_portfolio_talks(&ctx.db, speaker.id)
            .await?;

    if !policies::can_view_public_speaker_portfolio(user_status, !talk_rows.is_empty()) {
        return Err(AppError::NotFound);
    }

    let active_avatar = user_avatars::Model::find_active_for_user(&ctx.db, speaker.id).await?;
    let avatar_url =
        active_avatar.map(|av| format!("/api/v1/speakers/{}/avatar/{}", speaker.pid, av.pid));

    let sub_ids: Vec<i64> = talk_rows.iter().map(|r| r.submission.id).collect();
    let active_files =
        SubmissionFileModel::find_active_map_for_submissions(&ctx.db, &sub_ids).await?;

    let event_ids: Vec<i64> = talk_rows.iter().map(|r| r.event.id).collect();
    let viewer_parts: HashMap<i64, event_participations::Model> = if let Some(actor) = viewer {
        if event_ids.is_empty() {
            HashMap::new()
        } else {
            event_participations::Entity::find()
                .filter(event_participations::Column::EventId.is_in(event_ids))
                .filter(event_participations::Column::UserId.eq(actor.id))
                .filter(
                    event_participations::Column::Status
                        .is_in(crate::models::event_participations::ACTIVE_STATUSES),
                )
                .all(&ctx.db)
                .await?
                .into_iter()
                .fold(HashMap::new(), |mut acc, p| {
                    let replace = acc.get(&p.event_id).is_none_or(|cur| {
                        let is_admitted = |row: &event_participations::Model| {
                            matches!(
                                (row.participation_type.as_str(), row.status.as_str()),
                                ("attendee", "registered") | ("speaker" | "co_speaker", "approved")
                            )
                        };
                        !is_admitted(cur) && is_admitted(&p)
                    });
                    if replace {
                        acc.insert(p.event_id, p);
                    }
                    acc
                })
        }
    } else {
        HashMap::new()
    };

    // Fallback when `users.default_speaker_bio` is absent/empty: use the speaker's newest
    // non-empty approved talk `speaker_bio` on a `published`/`completed` event (already sorted).
    let fallback_bio = talk_rows
        .iter()
        .find_map(|row| non_empty_trimmed(row.submission.speaker_bio.as_deref()));

    let now = Utc::now();
    let mut talks = Vec::with_capacity(talk_rows.len());
    for row in talk_rows {
        let event_status = row.event.status_enum()?;
        let event_starts_utc = row.event.starts_at.to_utc();
        let active_file = active_files.get(&row.submission.id);
        let viewer_part_pair = viewer_parts
            .get(&row.event.id)
            .map(|p| (p.participation_type.as_str(), p.status.as_str()));

        let shared_slide = if policies::is_slide_shared_on_program(
            event_status,
            now,
            event_starts_utc,
            "approved",
            row.submission.speaker_share_slides,
            row.submission.admin_share_slides_approved,
            active_file.map(|f| f.status.as_str()),
        ) {
            active_file.map(|file| {
                let can_download = viewer.is_some_and(|actor| {
                    policies::can_download_shared_program_slide(
                        actor,
                        event_status,
                        now,
                        event_starts_utc,
                        viewer_part_pair,
                        "approved",
                        row.submission.speaker_share_slides,
                        row.submission.admin_share_slides_approved,
                        Some(file.status.as_str()),
                    )
                });
                SharedSlideProgramView {
                    original_filename: file.original_filename.clone(),
                    file_kind: file.file_kind.clone(),
                    size_bytes: file.size_bytes.unwrap_or(file.declared_size_bytes),
                    can_download,
                }
            })
        } else {
            None
        };

        talks.push(SpeakerPortfolioTalkView {
            submission_id: row.submission.pid,
            event: SpeakerPortfolioEventView {
                id: row.event.pid,
                title: row.event.title,
                status: row.event.status,
                starts_at: rfc3339(row.event.starts_at),
                ends_at: rfc3339(row.event.ends_at),
                timezone: row.event.timezone,
                location_type: row.event.location_type,
                venue_name: row.event.venue_name,
            },
            topic_title: row.submission.topic_title,
            topic_description: row.submission.topic_description,
            tags: row.submission.tags,
            estimated_duration_minutes: row.submission.estimated_duration_minutes,
            session_starts_at: row.submission.session_starts_at.map(rfc3339),
            session_ends_at: row.submission.session_ends_at.map(rfc3339),
            session_room: row.submission.session_room,
            shared_slide,
            recording_url: row.submission.recording_url,
            repo_url: row.submission.repo_url,
        });
    }

    let total_talks = talks.len();
    let public_member_profile_url = speaker
        .public_profile_enabled
        .then(|| format!("/members/{}", speaker.pid));
    Ok(SpeakerPortfolioView {
        speaker: PublicSpeakerProfileView {
            id: speaker.pid,
            name: speaker.name,
            headline: non_empty_trimmed(speaker.headline.as_deref()),
            bio: non_empty_trimmed(speaker.default_speaker_bio.as_deref()).or(fallback_bio),
            avatar_url,
            github_url: speaker.github_url,
            linkedin_url: ProfilePlatform::LinkedIn.href(speaker.linkedin_url.as_deref()),
            website_url: speaker.website_url,
        },
        talks,
        total_talks,
        public_member_profile_url,
    })
}

/// Public immutable speaker avatar binary (`API-111`).
///
/// Anti-enumeration: malformed UUID, unknown user, inactive user, unknown/inactive avatar,
/// or zero approved non-draft speaker talks all return `AppError::NotFound`.
///
/// # Errors
/// `NotFound` when inaccessible; `ServiceUnavailable` / `AvatarUnavailable` on storage failures.
pub async fn fetch_public_speaker_avatar(
    ctx: &AppContext,
    speaker_id_raw: &str,
    avatar_id_raw: &str,
) -> Result<AvatarDownload, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let speaker_pid = parse_uuid_or_not_found(speaker_id_raw)?;
    let avatar_pid = parse_uuid_or_not_found(avatar_id_raw)?;

    let speaker = users::Model::find_by_pid(&ctx.db, &speaker_pid.to_string()).await?;
    let user_status = speaker.account_status()?;
    if user_status != AccountStatus::Active {
        return Err(AppError::NotFound);
    }

    let avatar = user_avatars::Model::find_by_pid_and_user(&ctx.db, avatar_pid, speaker.id)
        .await?
        .ok_or(AppError::NotFound)?;

    let has_approved_non_draft_talk =
        speaker_submissions::Model::has_approved_non_draft_speaker_talk(&ctx.db, speaker.id)
            .await?;

    if !policies::can_view_public_speaker_avatar(
        user_status,
        &avatar.status,
        has_approved_non_draft_talk,
    ) {
        return Err(AppError::NotFound);
    }

    avatars::read_stored_avatar_bytes(ctx, &settings, &speaker, &avatar).await
}
