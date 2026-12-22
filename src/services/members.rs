//! Public community member profile aggregation and owner configuration service (`P4-F01`).

use std::{collections::HashMap, str::FromStr};

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::prelude::AppContext;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, FromQueryResult,
    IntoActiveModel, JsonValue, QueryFilter, Statement, Value,
};
use uuid::Uuid;

use crate::models::profile_links::ProfilePlatform;
use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    models::{
        _entities::{event_participations, speaker_profiles, users},
        member_leaderboard_settings,
        speaker_submission_files::Model as SubmissionFileModel,
        tags::{MAX_TAG_LENGTH, MIN_TAG_LENGTH},
        user_avatars,
        users::{MemberProfilePatch, MemberProfileVisibilityPatch, MEMBER_EXPERTISE_TAGS_MAX},
    },
    services::{
        avatars, begin_locking_tx,
        contributions::realtime as contributions_realtime,
        feature_switches::{self, FeatureSwitch},
        identity::ensure_active_status,
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
    views::{
        common::{rfc3339, PageMeta},
        members::{
            LegacySpeakerImportSuggestionView, MemberActivityTab, MemberAttendanceItemView,
            MemberBadgeItemView, MemberCertificateItemView, MemberLinksView,
            MemberProfessionalInfoView, MemberProfileActivityPageView, MemberProfileSectionsView,
            MemberProfileSettingsView, MemberProfileSummaryView, MemberProfileView,
            MemberProfileVisibilityView, MemberTalkItemView, MemberVolunteerItemView,
            UpdateMemberProfileParams,
        },
        speaker_submissions::SharedSlideProgramView,
    },
};

const OVERVIEW_SECTION_LIMIT: u64 = 20;

/// Bytes + public/owner-preview cache visibility returned for member avatar downloads.
#[derive(Debug)]
pub struct MemberAvatarDownload {
    pub bytes: Vec<u8>,
    pub is_public: bool,
}

#[derive(Debug, FromQueryResult)]
struct CountRow {
    total: i64,
}

#[derive(Debug, FromQueryResult)]
struct SpeakingSummaryRow {
    total: i64,
    has_primary: bool,
}

#[derive(Debug, FromQueryResult)]
struct AttendanceSqlRow {
    event_pid: Uuid,
    event_title: String,
    event_starts_at: DateTime<FixedOffset>,
    event_ends_at: DateTime<FixedOffset>,
    checked_in: bool,
}

#[derive(Debug, FromQueryResult)]
struct TalkSqlRow {
    submission_id: i64,
    submission_pid: Uuid,
    role: String,
    topic_title: String,
    tags_json: JsonValue,
    speaker_share_slides: bool,
    admin_share_slides_approved: bool,
    event_id: i64,
    event_pid: Uuid,
    event_title: String,
    event_starts_at: DateTime<FixedOffset>,
    event_ends_at: DateTime<FixedOffset>,
    event_status: String,
}

#[derive(Debug, FromQueryResult)]
struct VolunteerSqlRow {
    assignment_pid: Uuid,
    role_title: String,
    event_pid: Uuid,
    event_title: String,
    event_starts_at: DateTime<FixedOffset>,
    event_ends_at: DateTime<FixedOffset>,
}

#[derive(Debug, FromQueryResult)]
struct CertificateSqlRow {
    pid: Uuid,
    certificate_code: String,
    role_kind: String,
    event_pid: Uuid,
    event_title_snapshot: String,
    topic_title_snapshot: Option<String>,
    issued_at: DateTime<FixedOffset>,
}

#[derive(Debug, FromQueryResult)]
struct BadgeSqlRow {
    badge_pid: Uuid,
    slug: String,
    name: String,
    description: String,
    icon_key: String,
    awarded_at: DateTime<FixedOffset>,
    event_pid: Option<Uuid>,
}

fn parse_uuid_or_not_found(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::NotFound)
}

fn non_empty_trimmed(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn build_page_meta(page: u64, page_size: u64, total_items: u64) -> PageMeta {
    let total_pages = if total_items == 0 {
        0
    } else {
        total_items.div_ceil(page_size.max(1))
    };
    PageMeta {
        page,
        page_size,
        total_pages,
        total_items,
    }
}

fn page_offset(page: u64, page_size: u64) -> u64 {
    page.saturating_sub(1).saturating_mul(page_size)
}

fn visibility_view(user: &crate::models::_entities::users::Model) -> MemberProfileVisibilityView {
    MemberProfileVisibilityView {
        show_bio_and_tags: user.profile_show_bio_and_tags,
        show_professional_info: user.profile_show_professional_info,
        show_links: user.profile_show_links,
        show_attendance_history: user.profile_show_attendance_history,
        show_speaking_history: user.profile_show_speaking_history,
        show_certificates: user.profile_show_certificates,
        show_badges: user.profile_show_badges,
        show_volunteering: user.profile_show_volunteering,
    }
}

fn suggest_tags_from_legacy(raw_items: &[String], max_items: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in raw_items {
        let mut slug = String::new();
        let mut prev_dash = false;
        for ch in raw.trim().chars() {
            if ch.is_ascii_alphanumeric() {
                slug.push(ch.to_ascii_lowercase());
                prev_dash = false;
            } else if !prev_dash && !slug.is_empty() {
                slug.push('-');
                prev_dash = true;
            }
        }
        while slug.ends_with('-') {
            slug.pop();
        }
        if slug.len() >= MIN_TAG_LENGTH && slug.len() <= MAX_TAG_LENGTH && !out.contains(&slug) {
            out.push(slug);
            if out.len() >= max_items {
                break;
            }
        }
    }
    out
}

/// Leaderboard fields of [`MemberProfileSettingsView`].
#[derive(Debug, Clone, Copy)]
struct LeaderboardSetting {
    opted_in: bool,
    available: bool,
}

async fn build_settings_view<C: ConnectionTrait>(
    db: &C,
    user: crate::models::_entities::users::Model,
    leaderboard: LeaderboardSetting,
) -> Result<MemberProfileSettingsView, AppError> {
    let legacy_sp = speaker_profiles::Entity::find()
        .filter(speaker_profiles::Column::UserId.eq(user.id))
        .one(db)
        .await?;

    let headline = non_empty_trimmed(user.headline.as_deref()).or_else(|| {
        legacy_sp
            .as_ref()
            .and_then(|s| non_empty_trimmed(Some(&s.headline)))
    });
    let bio = non_empty_trimmed(user.default_speaker_bio.as_deref()).or_else(|| {
        legacy_sp
            .as_ref()
            .and_then(|s| non_empty_trimmed(Some(&s.bio)))
    });
    let expertise = legacy_sp
        .as_ref()
        .map(|s| suggest_tags_from_legacy(&s.expertise, MEMBER_EXPERTISE_TAGS_MAX))
        .unwrap_or_default();
    let technical_interests = user.technical_interests.clone();

    let legacy_import_suggestion = if headline.is_some()
        || bio.is_some()
        || !expertise.is_empty()
        || !technical_interests.is_empty()
    {
        Some(LegacySpeakerImportSuggestionView {
            headline,
            bio,
            expertise,
            technical_interests: technical_interests.clone(),
        })
    } else {
        None
    };

    let visibility = visibility_view(&user);
    Ok(MemberProfileSettingsView {
        public_profile_enabled: user.public_profile_enabled,
        public_url: format!("/members/{}", user.pid),
        member_bio: non_empty_trimmed(user.member_bio.as_deref()),
        interest_tags: user.interest_tags,
        expertise_tags: user.expertise_tags,
        visibility,
        technical_interests,
        legacy_import_suggestion,
        leaderboard_opt_in: leaderboard.opted_in,
        leaderboard_available: leaderboard.available,
    })
}

async fn load_attendance_page<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    page: u64,
    page_size: u64,
) -> Result<(Vec<MemberAttendanceItemView>, u64), AppError> {
    let count_stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT COUNT(*)::bigint AS total
         FROM events e
         WHERE e.status = 'completed'
           AND (
             EXISTS (
               SELECT 1
               FROM event_check_ins eci
               WHERE eci.event_id = e.id AND eci.user_id = $1::bigint
             )
             OR EXISTS (
               SELECT 1
               FROM event_participations ep
               WHERE ep.event_id = e.id
                 AND ep.user_id = $1::bigint
                 AND ep.participation_type = 'attendee'
                 AND ep.status = 'registered'
             )
           )",
        vec![Value::from(user_id)],
    );
    let total = u64::try_from(
        CountRow::find_by_statement(count_stmt)
            .one(db)
            .await?
            .map_or(0, |r| r.total),
    )
    .unwrap_or(0);

    let offset = page_offset(page, page_size);
    if total == 0 || offset >= total {
        return Ok((Vec::new(), total));
    }

    let limit_i64 = i64::try_from(page_size).unwrap_or(20);
    let offset_i64 = i64::try_from(offset).unwrap_or(0);
    let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           e.pid AS event_pid,
           e.title AS event_title,
           e.starts_at AS event_starts_at,
           e.ends_at AS event_ends_at,
           EXISTS (
             SELECT 1
             FROM event_check_ins eci
             WHERE eci.event_id = e.id AND eci.user_id = $1::bigint
           ) AS checked_in
         FROM events e
         WHERE e.status = 'completed'
           AND (
             EXISTS (
               SELECT 1
               FROM event_check_ins eci
               WHERE eci.event_id = e.id AND eci.user_id = $1::bigint
             )
             OR EXISTS (
               SELECT 1
               FROM event_participations ep
               WHERE ep.event_id = e.id
                 AND ep.user_id = $1::bigint
                 AND ep.participation_type = 'attendee'
                 AND ep.status = 'registered'
             )
           )
         ORDER BY e.starts_at DESC, e.id DESC
         LIMIT $2::bigint OFFSET $3::bigint",
        vec![
            Value::from(user_id),
            Value::from(limit_i64),
            Value::from(offset_i64),
        ],
    );

    let rows = AttendanceSqlRow::find_by_statement(stmt).all(db).await?;
    let items = rows
        .into_iter()
        .map(|row| MemberAttendanceItemView {
            event_id: row.event_pid,
            event_title: row.event_title,
            event_starts_at: rfc3339(row.event_starts_at),
            event_ends_at: rfc3339(row.event_ends_at),
            checked_in: row.checked_in,
        })
        .collect();
    Ok((items, total))
}

async fn load_speaking_page<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    viewer: Option<&Actor>,
    page: u64,
    page_size: u64,
) -> Result<(Vec<MemberTalkItemView>, u64, bool), AppError> {
    let summary_stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           (
             (
               SELECT COUNT(*)
               FROM speaker_submissions ss
               INNER JOIN event_participations ep ON ep.id = ss.participation_id
               INNER JOIN events e ON e.id = ep.event_id
               WHERE ep.user_id = $1::bigint
                 AND ep.participation_type = 'speaker'
                 AND ep.status = 'approved'
                 AND e.status IN ('published', 'completed')
             )
             +
             (
               SELECT COUNT(*)
               FROM speaker_submission_co_speakers cs
               INNER JOIN speaker_submissions ss ON ss.id = cs.submission_id
               INNER JOIN event_participations ep ON ep.id = ss.participation_id
               INNER JOIN events e ON e.id = cs.event_id
               WHERE cs.user_id = $1::bigint
                 AND cs.status = 'accepted'
                 AND ep.participation_type = 'speaker'
                 AND ep.status = 'approved'
                 AND e.status IN ('published', 'completed')
                 AND ep.user_id <> $1::bigint
             )
           )::bigint AS total,
           EXISTS (
             SELECT 1
             FROM speaker_submissions ss
             INNER JOIN event_participations ep ON ep.id = ss.participation_id
             INNER JOIN events e ON e.id = ep.event_id
             WHERE ep.user_id = $1::bigint
               AND ep.participation_type = 'speaker'
               AND ep.status = 'approved'
               AND e.status IN ('published', 'completed')
           ) AS has_primary",
        vec![Value::from(user_id)],
    );
    let summary_row = SpeakingSummaryRow::find_by_statement(summary_stmt)
        .one(db)
        .await?;
    let total = u64::try_from(summary_row.as_ref().map_or(0, |r| r.total)).unwrap_or(0);
    let has_primary = summary_row.is_some_and(|r| r.has_primary);

    let offset = page_offset(page, page_size);
    if total == 0 || offset >= total {
        return Ok((Vec::new(), total, has_primary));
    }

    let limit_i64 = i64::try_from(page_size).unwrap_or(20);
    let offset_i64 = i64::try_from(offset).unwrap_or(0);
    let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           submission_id,
           submission_pid,
           role,
           topic_title,
           tags_json,
           speaker_share_slides,
           admin_share_slides_approved,
           event_id,
           event_pid,
           event_title,
           event_starts_at,
           event_ends_at,
           event_status
         FROM (
           SELECT
             ss.id AS submission_id,
             ss.pid AS submission_pid,
             'speaker'::text AS role,
             ss.topic_title,
             COALESCE(to_jsonb(ss.tags), '[]'::jsonb) AS tags_json,
             ss.speaker_share_slides,
             ss.admin_share_slides_approved,
             e.id AS event_id,
             e.pid AS event_pid,
             e.title AS event_title,
             e.starts_at AS event_starts_at,
             e.ends_at AS event_ends_at,
             e.status AS event_status,
             COALESCE(ss.session_starts_at, e.starts_at) AS effective_session_ts
           FROM speaker_submissions ss
           INNER JOIN event_participations ep ON ep.id = ss.participation_id
           INNER JOIN events e ON e.id = ep.event_id
           WHERE ep.user_id = $1::bigint
             AND ep.participation_type = 'speaker'
             AND ep.status = 'approved'
             AND e.status IN ('published', 'completed')

           UNION ALL

           SELECT
             ss.id AS submission_id,
             ss.pid AS submission_pid,
             'co_speaker'::text AS role,
             ss.topic_title,
             COALESCE(to_jsonb(ss.tags), '[]'::jsonb) AS tags_json,
             ss.speaker_share_slides,
             ss.admin_share_slides_approved,
             e.id AS event_id,
             e.pid AS event_pid,
             e.title AS event_title,
             e.starts_at AS event_starts_at,
             e.ends_at AS event_ends_at,
             e.status AS event_status,
             COALESCE(ss.session_starts_at, e.starts_at) AS effective_session_ts
           FROM speaker_submission_co_speakers cs
           INNER JOIN speaker_submissions ss ON ss.id = cs.submission_id
           INNER JOIN event_participations ep ON ep.id = ss.participation_id
           INNER JOIN events e ON e.id = cs.event_id
           WHERE cs.user_id = $1::bigint
             AND cs.status = 'accepted'
             AND ep.participation_type = 'speaker'
             AND ep.status = 'approved'
             AND e.status IN ('published', 'completed')
             AND ep.user_id <> $1::bigint
         ) talks
         ORDER BY event_starts_at DESC, effective_session_ts DESC, submission_id DESC
         LIMIT $2::bigint OFFSET $3::bigint",
        vec![
            Value::from(user_id),
            Value::from(limit_i64),
            Value::from(offset_i64),
        ],
    );

    let talk_rows = TalkSqlRow::find_by_statement(stmt).all(db).await?;
    let sub_ids: Vec<i64> = talk_rows.iter().map(|r| r.submission_id).collect();
    let active_files = SubmissionFileModel::find_active_map_for_submissions(db, &sub_ids).await?;

    let mut event_ids: Vec<i64> = talk_rows.iter().map(|r| r.event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();
    let viewer_parts = load_viewer_participations_map(db, viewer, &event_ids).await?;

    let now = Utc::now();
    let mut items = Vec::with_capacity(talk_rows.len());
    for row in talk_rows {
        let event_status = row.event_status.parse()?;
        let event_starts_utc = row.event_starts_at.to_utc();
        let active_file = active_files.get(&row.submission_id);
        let viewer_part_pair = viewer_parts
            .get(&row.event_id)
            .map(|p| (p.participation_type.as_str(), p.status.as_str()));

        let shared_slide = if policies::is_slide_shared_on_program(
            event_status,
            now,
            event_starts_utc,
            "approved",
            row.speaker_share_slides,
            row.admin_share_slides_approved,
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
                        row.speaker_share_slides,
                        row.admin_share_slides_approved,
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

        let tags: Vec<String> = serde_json::from_value(row.tags_json).unwrap_or_default();
        items.push(MemberTalkItemView {
            submission_id: row.submission_pid,
            role: row.role,
            topic_title: row.topic_title,
            tags,
            event_id: row.event_pid,
            event_title: row.event_title,
            event_starts_at: rfc3339(row.event_starts_at),
            event_ends_at: rfc3339(row.event_ends_at),
            shared_slide,
        });
    }

    Ok((items, total, has_primary))
}

async fn load_viewer_participations_map<C: ConnectionTrait>(
    db: &C,
    viewer: Option<&Actor>,
    event_ids: &[i64],
) -> Result<HashMap<i64, event_participations::Model>, AppError> {
    let Some(actor) = viewer else {
        return Ok(HashMap::new());
    };
    if event_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let rows = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.is_in(event_ids.iter().copied()))
        .filter(event_participations::Column::UserId.eq(actor.id))
        .filter(
            event_participations::Column::Status
                .is_in(crate::models::event_participations::ACTIVE_STATUSES),
        )
        .all(db)
        .await?;

    let is_admitted = |p: &event_participations::Model| -> bool {
        matches!(
            (p.participation_type.as_str(), p.status.as_str()),
            ("attendee", "registered") | ("speaker" | "co_speaker", "approved")
        )
    };

    let mut map: HashMap<i64, event_participations::Model> = HashMap::new();
    for p in rows {
        map.entry(p.event_id)
            .and_modify(|cur| {
                if !is_admitted(cur) && is_admitted(&p) {
                    *cur = p.clone();
                }
            })
            .or_insert(p);
    }
    Ok(map)
}

async fn load_volunteering_page<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    page: u64,
    page_size: u64,
) -> Result<(Vec<MemberVolunteerItemView>, u64), AppError> {
    let count_stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT COUNT(*)::bigint AS total
         FROM event_volunteer_assignments eva
         INNER JOIN event_volunteer_roles evr ON evr.id = eva.role_id
         INNER JOIN events e ON e.id = eva.event_id
         WHERE eva.user_id = $1::bigint
           AND eva.status = 'completed'
           AND evr.status <> 'archived'
           AND e.status IN ('published', 'completed')",
        vec![Value::from(user_id)],
    );
    let total = u64::try_from(
        CountRow::find_by_statement(count_stmt)
            .one(db)
            .await?
            .map_or(0, |r| r.total),
    )
    .unwrap_or(0);

    let offset = page_offset(page, page_size);
    if total == 0 || offset >= total {
        return Ok((Vec::new(), total));
    }

    let limit_i64 = i64::try_from(page_size).unwrap_or(20);
    let offset_i64 = i64::try_from(offset).unwrap_or(0);
    let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           eva.pid AS assignment_pid,
           evr.title AS role_title,
           e.pid AS event_pid,
           e.title AS event_title,
           e.starts_at AS event_starts_at,
           e.ends_at AS event_ends_at
         FROM event_volunteer_assignments eva
         INNER JOIN event_volunteer_roles evr ON evr.id = eva.role_id
         INNER JOIN events e ON e.id = eva.event_id
         WHERE eva.user_id = $1::bigint
           AND eva.status = 'completed'
           AND evr.status <> 'archived'
           AND e.status IN ('published', 'completed')
         ORDER BY e.starts_at DESC, eva.confirmed_at DESC NULLS LAST, eva.id DESC
         LIMIT $2::bigint OFFSET $3::bigint",
        vec![
            Value::from(user_id),
            Value::from(limit_i64),
            Value::from(offset_i64),
        ],
    );

    let rows = VolunteerSqlRow::find_by_statement(stmt).all(db).await?;
    let items = rows
        .into_iter()
        .map(|row| MemberVolunteerItemView {
            assignment_id: row.assignment_pid,
            role_title: row.role_title,
            event_id: row.event_pid,
            event_title: row.event_title,
            event_starts_at: rfc3339(row.event_starts_at),
            event_ends_at: rfc3339(row.event_ends_at),
        })
        .collect();
    Ok((items, total))
}

async fn load_certificates_page<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    page: u64,
    page_size: u64,
) -> Result<(Vec<MemberCertificateItemView>, u64), AppError> {
    let count_stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT COUNT(*)::bigint AS total
         FROM event_certificates ec
         INNER JOIN events e ON e.id = ec.event_id
         WHERE ec.user_id = $1::bigint
           AND e.status IN ('published', 'completed')",
        vec![Value::from(user_id)],
    );
    let total = u64::try_from(
        CountRow::find_by_statement(count_stmt)
            .one(db)
            .await?
            .map_or(0, |r| r.total),
    )
    .unwrap_or(0);

    let offset = page_offset(page, page_size);
    if total == 0 || offset >= total {
        return Ok((Vec::new(), total));
    }

    let limit_i64 = i64::try_from(page_size).unwrap_or(20);
    let offset_i64 = i64::try_from(offset).unwrap_or(0);
    let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           ec.pid,
           ec.certificate_code,
           ec.role_kind,
           e.pid AS event_pid,
           ec.event_title_snapshot,
           ec.topic_title_snapshot,
           ec.issued_at
         FROM event_certificates ec
         INNER JOIN events e ON e.id = ec.event_id
         WHERE ec.user_id = $1::bigint
           AND e.status IN ('published', 'completed')
         ORDER BY ec.issued_at DESC, ec.id DESC
         LIMIT $2::bigint OFFSET $3::bigint",
        vec![
            Value::from(user_id),
            Value::from(limit_i64),
            Value::from(offset_i64),
        ],
    );

    let rows = CertificateSqlRow::find_by_statement(stmt).all(db).await?;
    let items = rows
        .into_iter()
        .map(|row| MemberCertificateItemView {
            id: row.pid,
            verify_url: format!("/certificates/{}", row.certificate_code),
            certificate_code: row.certificate_code,
            role_kind: row.role_kind,
            event_id: row.event_pid,
            event_title: row.event_title_snapshot,
            topic_title: row.topic_title_snapshot,
            issued_at: rfc3339(row.issued_at),
        })
        .collect();
    Ok((items, total))
}

async fn load_badges_page<C: ConnectionTrait>(
    db: &C,
    user_id: i64,
    page: u64,
    page_size: u64,
) -> Result<(Vec<MemberBadgeItemView>, u64), AppError> {
    let count_stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT COUNT(*)::bigint AS total
         FROM user_badges ub
         INNER JOIN badges b ON b.id = ub.badge_id
         LEFT JOIN events e ON e.id = ub.event_id
         WHERE ub.user_id = $1::bigint
           AND (e.id IS NULL OR e.status <> 'draft')",
        vec![Value::from(user_id)],
    );
    let total = u64::try_from(
        CountRow::find_by_statement(count_stmt)
            .one(db)
            .await?
            .map_or(0, |r| r.total),
    )
    .unwrap_or(0);

    let offset = page_offset(page, page_size);
    if total == 0 || offset >= total {
        return Ok((Vec::new(), total));
    }

    let limit_i64 = i64::try_from(page_size).unwrap_or(20);
    let offset_i64 = i64::try_from(offset).unwrap_or(0);
    let stmt = Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           b.pid AS badge_pid,
           b.slug,
           b.name,
           b.description,
           b.icon_key,
           ub.awarded_at,
           e.pid AS event_pid
         FROM user_badges ub
         INNER JOIN badges b ON b.id = ub.badge_id
         LEFT JOIN events e ON e.id = ub.event_id
         WHERE ub.user_id = $1::bigint
           AND (e.id IS NULL OR e.status <> 'draft')
         ORDER BY ub.awarded_at DESC, ub.id DESC
         LIMIT $2::bigint OFFSET $3::bigint",
        vec![
            Value::from(user_id),
            Value::from(limit_i64),
            Value::from(offset_i64),
        ],
    );

    let rows = BadgeSqlRow::find_by_statement(stmt).all(db).await?;
    let items = rows
        .into_iter()
        .map(|row| MemberBadgeItemView {
            id: row.badge_pid,
            slug: row.slug,
            name: row.name,
            description: row.description,
            icon_key: row.icon_key,
            awarded_at: rfc3339(row.awarded_at),
            event_id: row.event_pid,
        })
        .collect();
    Ok((items, total))
}

fn to_usize_count(total: u64) -> usize {
    usize::try_from(total).unwrap_or(usize::MAX)
}

async fn resolve_visible_target<C: ConnectionTrait>(
    db: &C,
    viewer: Option<&Actor>,
    member_id_raw: &str,
) -> Result<(users::Model, bool), AppError> {
    let member_pid = parse_uuid_or_not_found(member_id_raw)?;
    let target = users::Entity::find()
        .filter(users::Column::Pid.eq(member_pid))
        .one(db)
        .await?
        .ok_or(AppError::NotFound)?;

    let target_status = target.account_status()?;
    let is_owner = viewer.is_some_and(|v| v.id == target.id && v.status == AccountStatus::Active);
    if !policies::can_view_public_member_profile(
        target_status,
        target.public_profile_enabled,
        is_owner,
    ) {
        return Err(AppError::NotFound);
    }

    Ok((target, is_owner))
}

/// Returns the authenticated user's community member profile settings (`GET /api/v1/me/member-profile`).
///
/// # Errors
///
/// Returns `AppError::NotFound`, `AppError::AccountSuspended`, or `AppError::AccountDeactivated`
/// when the account does not exist or is inactive, or database errors.
pub async fn get_my_member_profile(
    ctx: &AppContext,
    actor: &Actor,
) -> Result<MemberProfileSettingsView, AppError> {
    let user = users::Entity::find_by_id(actor.id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    ensure_active_status(user.account_status()?)?;
    let leaderboard = LeaderboardSetting {
        opted_in: member_leaderboard_settings::Model::is_opted_in(&ctx.db, user.id).await?,
        available: feature_switches::is_enabled(ctx, FeatureSwitch::CommunityLeaderboard).await,
    };
    build_settings_view(&ctx.db, user, leaderboard).await
}

/// Updates the authenticated user's opt-in status, member bio/tags, and section visibility
/// toggles (`PATCH /api/v1/me/member-profile`).
///
/// # Errors
///
/// Returns [`AppError::ValidationFailed`] on invalid bio/tags, account-status errors for inactive
/// accounts, or database errors.
pub async fn update_my_member_profile(
    ctx: &AppContext,
    actor: &Actor,
    params: UpdateMemberProfileParams,
) -> Result<MemberProfileSettingsView, AppError> {
    let vis = params.visibility.unwrap_or_default();
    let patch = MemberProfilePatch::normalize(MemberProfilePatch {
        public_profile_enabled: params.public_profile_enabled,
        member_bio: params.member_bio,
        interest_tags: params.interest_tags,
        expertise_tags: params.expertise_tags,
        visibility: MemberProfileVisibilityPatch {
            show_bio_and_tags: vis.show_bio_and_tags,
            show_professional_info: vis.show_professional_info,
            show_links: vis.show_links,
            show_attendance_history: vis.show_attendance_history,
            show_speaking_history: vis.show_speaking_history,
            show_certificates: vis.show_certificates,
            show_badges: vis.show_badges,
            show_volunteering: vis.show_volunteering,
        },
    })?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let user = users::Model::find_by_id_for_update(&tx, actor.id)
        .await?
        .ok_or(AppError::NotFound)?;
    ensure_active_status(user.account_status()?)?;

    // Leaderboard opt-in (design 5.2): `true` needs the profile public after this request;
    // `false` is always accepted, and turning the profile off never touches the stored value.
    let stored_opt_in = member_leaderboard_settings::Model::is_opted_in(&tx, user.id).await?;
    let public_after = patch
        .public_profile_enabled
        .unwrap_or(user.public_profile_enabled);
    if params.leaderboard_opt_in == Some(true) && !public_after {
        return Err(AppError::validation(
            "leaderboard_opt_in",
            "public_profile_required",
            "Turn on your public profile before joining the community leaderboard.",
        ));
    }
    let opt_in_after = params.leaderboard_opt_in.unwrap_or(stored_opt_in);
    let opt_in_changed = opt_in_after != stored_opt_in;
    if opt_in_changed {
        member_leaderboard_settings::Model::set_opt_in(&tx, user.id, opt_in_after).await?;
    }
    let visible_before =
        contributions_realtime::publicly_visible(true, user.public_profile_enabled, stored_opt_in);
    let visible_after = contributions_realtime::publicly_visible(true, public_after, opt_in_after);

    let saved_id = user.id;
    let saved_pid = user.pid;
    let was_noop = patch.is_noop();
    let saved = if was_noop {
        user
    } else {
        let mut am = user.into_active_model();
        patch.apply_to(&mut am);
        am.update(&tx).await?
    };
    tx.commit().await?;

    if !was_noop || opt_in_changed {
        realtime::publish(
            ctx,
            RealtimeModule::Community,
            format!("member:{saved_pid}"),
            EventAudience::Public,
        );
        realtime::publish(
            ctx,
            RealtimeModule::Community,
            "me:profile",
            EventAudience::User(saved_id),
        );
        realtime::publish(
            ctx,
            RealtimeModule::AdminDashboard,
            "admin:users",
            EventAudience::AdminOnly,
        );
    }
    contributions_realtime::publish_visibility_changed(ctx, visible_before, visible_after);

    let leaderboard = LeaderboardSetting {
        opted_in: opt_in_after,
        available: feature_switches::is_enabled(ctx, FeatureSwitch::CommunityLeaderboard).await,
    };
    build_settings_view(&ctx.db, saved, leaderboard).await
}

/// Returns the public community member profile or authenticated owner preview
/// (`GET /api/v1/members/{member_id}`).
///
/// Anti-enumeration: unknown UUIDs, suspended/deactivated accounts, and opted-out profiles (for
/// any non-owner caller, including admins) return `AppError::NotFound`.
///
/// # Errors
///
/// Returns `AppError::NotFound` when unavailable/ineligible or database errors.
pub async fn get_public_member_profile(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    member_id_raw: &str,
) -> Result<MemberProfileView, AppError> {
    let (target, is_owner) = resolve_visible_target(&ctx.db, viewer, member_id_raw).await?;
    let active_avatar = user_avatars::Model::find_active_for_user(&ctx.db, target.id).await?;
    let avatar_url =
        active_avatar.map(|av| format!("/api/v1/members/{}/avatar/{}", target.pid, av.pid));

    let (attendance_history, events_attended_count) = if target.profile_show_attendance_history {
        let (items, total) =
            load_attendance_page(&ctx.db, target.id, 1, OVERVIEW_SECTION_LIMIT).await?;
        (Some(items), Some(to_usize_count(total)))
    } else {
        (None, None)
    };

    let (speaking_history, talks_given_count, has_primary_speaker_talk) =
        if target.profile_show_speaking_history {
            let (items, total, has_primary) =
                load_speaking_page(&ctx.db, target.id, viewer, 1, OVERVIEW_SECTION_LIMIT).await?;
            (Some(items), Some(to_usize_count(total)), has_primary)
        } else {
            (None, None, false)
        };

    let (volunteer_history, volunteers_completed_count) = if target.profile_show_volunteering {
        let (items, total) =
            load_volunteering_page(&ctx.db, target.id, 1, OVERVIEW_SECTION_LIMIT).await?;
        (Some(items), Some(to_usize_count(total)))
    } else {
        (None, None)
    };

    let (certificates, certificates_count) = if target.profile_show_certificates {
        let (items, total) =
            load_certificates_page(&ctx.db, target.id, 1, OVERVIEW_SECTION_LIMIT).await?;
        (Some(items), Some(to_usize_count(total)))
    } else {
        (None, None)
    };

    let (badges, badges_earned_count) = if target.profile_show_badges {
        let (items, total) =
            load_badges_page(&ctx.db, target.id, 1, OVERVIEW_SECTION_LIMIT).await?;
        (Some(items), Some(to_usize_count(total)))
    } else {
        (None, None)
    };

    let professional_info = if target.profile_show_professional_info {
        let occupation_status = non_empty_trimmed(target.occupation_status.as_deref());
        let job_title = non_empty_trimmed(target.job_title.as_deref());
        let company_name = non_empty_trimmed(target.company_name.as_deref());
        let cloud_experience_band = non_empty_trimmed(target.cloud_experience_band.as_deref());
        if occupation_status.is_some()
            || job_title.is_some()
            || company_name.is_some()
            || cloud_experience_band.is_some()
        {
            Some(MemberProfessionalInfoView {
                occupation_status,
                job_title,
                company_name,
                cloud_experience_band,
            })
        } else {
            None
        }
    } else {
        None
    };

    let links = if target.profile_show_links {
        let github_url = non_empty_trimmed(target.github_url.as_deref());
        let linkedin_url = ProfilePlatform::LinkedIn.href(target.linkedin_url.as_deref());
        let website_url = non_empty_trimmed(target.website_url.as_deref());
        if github_url.is_some() || linkedin_url.is_some() || website_url.is_some() {
            Some(MemberLinksView {
                github_url,
                linkedin_url,
                website_url,
            })
        } else {
            None
        }
    } else {
        None
    };

    let (member_bio, interest_tags, expertise_tags) = if target.profile_show_bio_and_tags {
        (
            non_empty_trimmed(target.member_bio.as_deref()),
            Some(target.interest_tags.clone()),
            Some(target.expertise_tags.clone()),
        )
    } else {
        (None, None, None)
    };

    let speaker_portfolio_url = (target.profile_show_speaking_history && has_primary_speaker_talk)
        .then(|| format!("/speakers/{}", target.pid));
    let visibility = is_owner.then_some(visibility_view(&target));
    let is_owner_preview = is_owner && !target.public_profile_enabled;
    let public_profile_enabled = if is_owner {
        target.public_profile_enabled
    } else {
        true
    };

    Ok(MemberProfileView {
        id: target.pid,
        name: target.name,
        headline: non_empty_trimmed(target.headline.as_deref()),
        avatar_url,
        member_since: rfc3339(target.created_at),
        is_owner,
        is_owner_preview,
        public_profile_enabled,
        member_bio,
        interest_tags,
        expertise_tags,
        visibility,
        professional_info,
        links,
        speaker_portfolio_url,
        summary: MemberProfileSummaryView {
            events_attended_count,
            talks_given_count,
            volunteers_completed_count,
            certificates_count,
            badges_earned_count,
        },
        sections: MemberProfileSectionsView {
            attendance_history,
            speaking_history,
            volunteer_history,
            certificates,
            badges,
        },
    })
}

/// Paginates one activity section for a visible public member profile
/// (`GET /api/v1/members/{member_id}/activity`).
///
/// # Errors
///
/// Returns `AppError::NotFound` when the member is unavailable or the requested section toggle is
/// disabled, `AppError::ValidationFailed` for an unknown `tab`, or database errors.
pub async fn get_public_member_activity(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    member_id_raw: &str,
    tab_raw: &str,
    page: u64,
    page_size: u64,
) -> Result<MemberProfileActivityPageView, AppError> {
    let (target, _) = resolve_visible_target(&ctx.db, viewer, member_id_raw).await?;
    let tab = MemberActivityTab::from_str(tab_raw)?;

    let section_visible = match tab {
        MemberActivityTab::Attendance => target.profile_show_attendance_history,
        MemberActivityTab::Speaking => target.profile_show_speaking_history,
        MemberActivityTab::Volunteering => target.profile_show_volunteering,
        MemberActivityTab::Certificates => target.profile_show_certificates,
        MemberActivityTab::Badges => target.profile_show_badges,
    };
    if !section_visible {
        return Err(AppError::NotFound);
    }

    let mut out = MemberProfileActivityPageView {
        tab,
        attendance: None,
        speaking: None,
        volunteering: None,
        certificates: None,
        badges: None,
        meta: build_page_meta(page, page_size, 0),
    };

    let total = match tab {
        MemberActivityTab::Attendance => {
            let (items, total) = load_attendance_page(&ctx.db, target.id, page, page_size).await?;
            out.attendance = Some(items);
            total
        }
        MemberActivityTab::Speaking => {
            let (items, total, _) =
                load_speaking_page(&ctx.db, target.id, viewer, page, page_size).await?;
            out.speaking = Some(items);
            total
        }
        MemberActivityTab::Volunteering => {
            let (items, total) =
                load_volunteering_page(&ctx.db, target.id, page, page_size).await?;
            out.volunteering = Some(items);
            total
        }
        MemberActivityTab::Certificates => {
            let (items, total) =
                load_certificates_page(&ctx.db, target.id, page, page_size).await?;
            out.certificates = Some(items);
            total
        }
        MemberActivityTab::Badges => {
            let (items, total) = load_badges_page(&ctx.db, target.id, page, page_size).await?;
            out.badges = Some(items);
            total
        }
    };

    out.meta = build_page_meta(page, page_size, total);
    Ok(out)
}

/// Fetches avatar bytes for an opted-in public member (or owner preview)
/// (`GET /api/v1/members/{member_id}/avatar/{avatar_id}`).
///
/// # Errors
///
/// Returns `AppError::NotFound` when the member or avatar is inaccessible, or storage errors.
pub async fn fetch_public_member_avatar(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    member_id_raw: &str,
    avatar_id_raw: &str,
) -> Result<MemberAvatarDownload, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let member_pid = parse_uuid_or_not_found(member_id_raw)?;
    let avatar_pid = parse_uuid_or_not_found(avatar_id_raw)?;

    let target = users::Entity::find()
        .filter(users::Column::Pid.eq(member_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let target_status = target.account_status()?;
    let is_owner = viewer.is_some_and(|v| v.id == target.id && v.status == AccountStatus::Active);
    let avatar = user_avatars::Model::find_by_pid_and_user(&ctx.db, avatar_pid, target.id)
        .await?
        .ok_or(AppError::NotFound)?;

    if !policies::can_fetch_public_member_avatar(
        target_status,
        &avatar.status,
        target.public_profile_enabled,
        is_owner,
    ) {
        return Err(AppError::NotFound);
    }

    let download = avatars::read_stored_avatar_bytes(ctx, &settings, &target, &avatar).await?;
    Ok(MemberAvatarDownload {
        bytes: download.bytes.to_vec(),
        is_public: target.public_profile_enabled,
    })
}
