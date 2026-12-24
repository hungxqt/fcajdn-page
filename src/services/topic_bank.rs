//! Community topic bank & CFP demand voting service (`Finding 37`, extended `P4-F03`).

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    ActiveValue::Set, ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, FromQueryResult,
    IntoActiveModel, QueryFilter, Statement,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::listing::{fold_vn_search, ilike_pattern, parse_vn_search_patterns, PageParams},
    models::{
        _entities::{events, users},
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        community_topic_requests::{
            self as topic_model, sanitize_moderation_note, sanitize_topic_tags,
            TopicRequestListFilter, TopicRequestSort, TopicRequestStatus, DESCRIPTION_MAX_LEN,
            TITLE_MAX_LEN, TITLE_MIN_LEN,
        },
        community_topic_speaker_interests::{
            self as interest_model, sanitize_speaker_interest_note, AdminSpeakerInterestRow,
        },
        community_topic_votes as vote_model, outbox_events,
    },
    services::{
        begin_locking_tx, outbox,
        realtime::{self, EventAudience, RealtimeModule},
    },
};

const SIMILAR_TOPICS_LIMIT: i64 = 5;
const SIMILAR_MIN_CHARS: usize = 3;
const SIMILAR_MAX_CHARS: usize = 160;

#[derive(Debug, Clone)]
pub struct TopicRequestHydrated {
    pub topic: topic_model::Model,
    pub author_pid: Uuid,
    pub author_name: String,
    pub target_event: Option<(Uuid, String)>,
    pub merged_into_topic: Option<(Uuid, String)>,
    pub viewer_has_voted: bool,
    pub viewer_has_speaker_interest: bool,
    pub viewer_speaker_interest_note: Option<String>,
    pub can_withdraw: bool,
    pub is_author: bool,
}

#[derive(Debug, Clone)]
pub struct SimilarTopicHydrated {
    pub id: Uuid,
    pub title: String,
    pub status: String,
    pub vote_count: i32,
    pub speaker_interest_count: i32,
}

#[derive(Debug, Clone)]
pub struct MergeTopicResult {
    pub source: TopicRequestHydrated,
    pub target: TopicRequestHydrated,
    pub merged_votes: i64,
    pub merged_speaker_interests: i64,
    pub repointed_submissions: i64,
}

#[derive(Debug, Clone)]
pub struct CreateTopicInput {
    pub title: String,
    pub description: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdateTopicInput {
    pub title: Option<String>,
    pub description: Option<Option<String>>,
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub struct ModerateTopicInput {
    pub status: Option<String>,
    pub target_event_id: Option<Option<Uuid>>,
    pub moderation_note: Option<Option<String>>,
}

#[derive(Debug, FromQueryResult)]
struct TopicIdRow {
    topic_request_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct CountRow {
    transferred: i64,
}

fn validate_title_desc(
    title: &str,
    description: Option<&str>,
) -> Result<(String, Option<String>), AppError> {
    let title_clean = title.trim().to_string();
    let title_len = title_clean.chars().count();
    if !(TITLE_MIN_LEN..=TITLE_MAX_LEN).contains(&title_len) {
        return Err(AppError::validation(
            "title",
            "invalid_length",
            "Topic title must be between 5 and 160 characters.",
        ));
    }
    let desc_clean = description
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    if desc_clean
        .as_ref()
        .is_some_and(|d| d.chars().count() > DESCRIPTION_MAX_LEN)
    {
        return Err(AppError::validation(
            "description",
            "too_long",
            "Topic description must not exceed 2,000 characters.",
        ));
    }
    Ok((title_clean, desc_clean))
}

async fn verify_active_verified_member<C: ConnectionTrait>(
    db: &C,
    actor: &Actor,
) -> Result<(), AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    let user = users::Entity::find_by_id(actor.id)
        .one(db)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if user.account_status()? != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }
    Ok(())
}

async fn linked_submission_topic_ids<C: ConnectionTrait>(
    db: &C,
    topic_ids: &[i64],
) -> Result<HashSet<i64>, AppError> {
    if topic_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let rows = TopicIdRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT DISTINCT topic_request_id
           FROM speaker_submissions
          WHERE topic_request_id = ANY($1::bigint[])",
        vec![topic_ids.to_vec().into()],
    ))
    .all(db)
    .await?;
    Ok(rows.into_iter().map(|r| r.topic_request_id).collect())
}

async fn hydrate_list<C: ConnectionTrait>(
    db: &C,
    viewer_id: Option<i64>,
    topics: Vec<topic_model::Model>,
    include_draft_target_events: bool,
) -> Result<Vec<TopicRequestHydrated>, AppError> {
    if topics.is_empty() {
        return Ok(Vec::new());
    }
    let mut user_ids: Vec<i64> = topics.iter().map(|t| t.author_user_id).collect();
    user_ids.sort_unstable();
    user_ids.dedup();
    let users_map: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(user_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let mut event_ids: Vec<i64> = topics.iter().filter_map(|t| t.target_event_id).collect();
    event_ids.sort_unstable();
    event_ids.dedup();
    let events_map: HashMap<i64, events::Model> = if event_ids.is_empty() {
        HashMap::new()
    } else {
        events::Entity::find()
            .filter(events::Column::Id.is_in(event_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|e| (e.id, e))
            .collect()
    };

    let mut merge_ids: Vec<i64> = topics
        .iter()
        .filter_map(|t| t.merged_into_topic_id)
        .collect();
    merge_ids.sort_unstable();
    merge_ids.dedup();
    let merged_map = topic_model::Model::find_by_ids_map(db, &merge_ids).await?;

    let topic_ids: Vec<i64> = topics.iter().map(|t| t.id).collect();
    let (voted_set, interest_notes) = if let Some(uid) = viewer_id {
        let votes = vote_model::Model::voted_ids_for_user(db, uid, &topic_ids).await?;
        let notes = interest_model::Model::interest_notes_for_user(db, uid, &topic_ids).await?;
        (votes, notes)
    } else {
        (HashSet::new(), HashMap::new())
    };

    let withdraw_check_ids: Vec<i64> = viewer_id
        .map(|uid| {
            topics
                .iter()
                .filter(|t| {
                    t.author_user_id == uid && t.status == TopicRequestStatus::Open.as_str()
                })
                .map(|t| t.id)
                .collect()
        })
        .unwrap_or_default();
    let linked_sub_ids = linked_submission_topic_ids(db, &withdraw_check_ids).await?;

    let mut out = Vec::with_capacity(topics.len());
    for t in topics {
        let author = users_map.get(&t.author_user_id);
        let author_pid = author.map_or(Uuid::nil(), |u| u.pid);
        let author_name = author.map_or_else(|| "Community Member".to_string(), |u| u.name.clone());
        let target_event = t
            .target_event_id
            .and_then(|eid| events_map.get(&eid))
            .filter(|ev| include_draft_target_events || ev.status != "draft")
            .map(|ev| (ev.pid, ev.title.clone()));
        let merged_into_topic = t
            .merged_into_topic_id
            .and_then(|mid| merged_map.get(&mid))
            .map(|target| (target.pid, target.title.clone()));
        let viewer_has_voted = voted_set.contains(&t.id);
        let (viewer_has_speaker_interest, viewer_speaker_interest_note) =
            match interest_notes.get(&t.id) {
                Some(note) => (true, note.clone()),
                None => (false, None),
            };
        let is_author = viewer_id == Some(t.author_user_id);
        let can_withdraw = is_author
            && t.status == TopicRequestStatus::Open.as_str()
            && !linked_sub_ids.contains(&t.id);
        out.push(TopicRequestHydrated {
            topic: t,
            author_pid,
            author_name,
            target_event,
            merged_into_topic,
            viewer_has_voted,
            viewer_has_speaker_interest,
            viewer_speaker_interest_note,
            can_withdraw,
            is_author,
        });
    }
    Ok(out)
}

/// Query filters for listing community topic requests.
#[derive(Debug, Clone, Copy, Default)]
pub struct TopicBankListFilter<'a> {
    pub topic_id: Option<Uuid>,
    pub status: Option<&'a str>,
    pub include_archived: bool,
    pub tag: Option<&'a str>,
    pub q: Option<&'a str>,
    pub sort: Option<&'a str>,
}

/// Public paginated listing of community topic requests.
pub async fn list_public(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    filter: TopicBankListFilter<'_>,
    page: &PageParams,
) -> Result<PageResponse<TopicRequestHydrated>, AppError> {
    let is_admin = viewer.is_some_and(|a| policies::can_manage_events(a.role, a.status));
    list(ctx, viewer, filter, page, false, is_admin).await
}

/// Admin listing, including archived/withdrawn topics and draft target events.
pub async fn list_admin(
    ctx: &AppContext,
    admin: &Actor,
    filter: TopicBankListFilter<'_>,
    page: &PageParams,
) -> Result<PageResponse<TopicRequestHydrated>, AppError> {
    list(
        ctx,
        Some(admin),
        TopicBankListFilter {
            include_archived: true,
            ..filter
        },
        page,
        true,
        true,
    )
    .await
}

async fn list(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    filter: TopicBankListFilter<'_>,
    page: &PageParams,
    include_draft_target_events: bool,
    include_withdrawn: bool,
) -> Result<PageResponse<TopicRequestHydrated>, AppError> {
    let status_enum = filter
        .status
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::parse::<TopicRequestStatus>)
        .transpose()?;
    let sort_enum = TopicRequestSort::parse(filter.sort)?;
    let q_folded = filter
        .q
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| parse_vn_search_patterns(s).map(|(p, _)| p))
        .transpose()?;

    let fetched = topic_model::Model::list_page(
        &ctx.db,
        TopicRequestListFilter {
            topic_id: filter.topic_id,
            status: status_enum,
            include_archived: filter.include_archived || filter.topic_id.is_some(),
            include_withdrawn,
            viewer_user_id: viewer.map(|a| a.id),
            tag: filter.tag,
            q_folded_pattern: q_folded.as_deref(),
            sort: sort_enum,
        },
        page,
    )
    .await?;

    let hydrated = hydrate_list(
        &ctx.db,
        viewer.map(|a| a.id),
        fetched.page,
        include_draft_target_events,
    )
    .await?;
    Ok(PageResponse {
        page: hydrated,
        meta: fetched.meta,
    })
}

/// Fetch a single topic request by UUID (`GET /api/v1/topic-bank/{id}`).
///
/// Withdrawn topics are hidden (`404 topic_request_not_found`) from non-authors/non-admins.
pub async fn get_public_by_pid(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    id_raw: &str,
) -> Result<TopicRequestHydrated, AppError> {
    let pid = Uuid::parse_str(id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;
    let topic = topic_model::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;

    let is_admin = viewer.is_some_and(|a| policies::can_manage_events(a.role, a.status));
    let is_author = viewer.is_some_and(|a| a.id == topic.author_user_id);
    if topic.status_enum()? == TopicRequestStatus::Withdrawn && !is_author && !is_admin {
        return Err(AppError::TopicRequestNotFound);
    }

    let hydrated = hydrate_list(&ctx.db, viewer.map(|a| a.id), vec![topic], is_admin).await?;
    hydrated
        .into_iter()
        .next()
        .ok_or(AppError::TopicRequestNotFound)
}

/// Find up to 5 active, non-merged topics matching `q` via trigram folding on title.
pub async fn find_similar(
    ctx: &AppContext,
    q_raw: &str,
) -> Result<Vec<SimilarTopicHydrated>, AppError> {
    let trimmed = q_raw.trim();
    let len = trimmed.chars().count();
    if len < SIMILAR_MIN_CHARS {
        return Ok(Vec::new());
    }
    if len > SIMILAR_MAX_CHARS {
        return Err(AppError::validation(
            "q",
            "too_long",
            "Search query must be 160 characters or fewer.",
        ));
    }
    let folded = fold_vn_search(trimmed);
    let folded_trimmed = folded.trim();
    if folded_trimmed.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let folded_like = ilike_pattern(folded_trimmed);
    let matches = topic_model::Model::find_similar_by_title(
        &ctx.db,
        trimmed,
        &folded_like,
        SIMILAR_TOPICS_LIMIT,
    )
    .await?;

    Ok(matches
        .into_iter()
        .map(|m| SimilarTopicHydrated {
            id: m.pid,
            title: m.title,
            status: m.status,
            vote_count: m.vote_count,
            speaker_interest_count: m.speaker_interest_count,
        })
        .collect())
}

/// Create a community topic request (starts with the author's initial vote).
pub async fn create(
    ctx: &AppContext,
    actor: &Actor,
    input: CreateTopicInput,
) -> Result<TopicRequestHydrated, AppError> {
    let (title, description) = validate_title_desc(&input.title, input.description.as_deref())?;
    let tags = sanitize_topic_tags(input.tags)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    verify_active_verified_member(&tx, actor).await?;

    let now = Utc::now().fixed_offset();
    let am = topic_model::ActiveModel {
        pid: Set(Uuid::new_v4()),
        author_user_id: Set(actor.id),
        title: Set(title),
        description: Set(description),
        tags: Set(tags),
        status: Set(TopicRequestStatus::Open.as_str().to_string()),
        vote_count: Set(1),
        speaker_interest_count: Set(0),
        target_event_id: Set(None),
        moderated_by: Set(None),
        moderated_at: Set(None),
        moderation_note: Set(None),
        merged_into_topic_id: Set(None),
        merged_at: Set(None),
        withdrawn_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    let created = sea_orm::ActiveModelTrait::insert(am, &tx).await?;
    vote_model::Model::insert_in_tx(&tx, created.id, actor.id).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:topics",
        EventAudience::Public,
    );

    crate::services::badges::try_reconcile_best_effort(&ctx.db, actor.id, None).await;

    let hydrated = hydrate_list(&ctx.db, Some(actor.id), vec![created], false).await?;
    hydrated
        .into_iter()
        .next()
        .ok_or(AppError::TopicRequestNotFound)
}

/// Author update of an `open` topic request.
pub async fn update_own(
    ctx: &AppContext,
    actor: &Actor,
    id_raw: &str,
    input: UpdateTopicInput,
) -> Result<TopicRequestHydrated, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let pid = Uuid::parse_str(id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let topic = topic_model::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;

    if topic.author_user_id != actor.id {
        return Err(AppError::TopicRequestNotFound);
    }
    if topic.status_enum()? != TopicRequestStatus::Open {
        return Err(AppError::TopicRequestNotEditable);
    }

    let next_title = input.title.unwrap_or_else(|| topic.title.clone());
    let next_desc = input
        .description
        .unwrap_or_else(|| topic.description.clone());
    let (title, description) = validate_title_desc(&next_title, next_desc.as_deref())?;
    let next_tags = match input.tags {
        Some(raw) => sanitize_topic_tags(raw)?,
        None => topic.tags.clone(),
    };

    let now = Utc::now().fixed_offset();
    let mut am = topic.into_active_model();
    am.title = Set(title);
    am.description = Set(description);
    am.tags = Set(next_tags);
    am.updated_at = Set(now);
    let updated = sea_orm::ActiveModelTrait::update(am, &tx).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:topics",
        EventAudience::Public,
    );

    let hydrated = hydrate_list(&ctx.db, Some(actor.id), vec![updated], false).await?;
    hydrated
        .into_iter()
        .next()
        .ok_or(AppError::TopicRequestNotFound)
}

/// Author withdrawal of an unlinked `open` topic request.
pub async fn withdraw_own(
    ctx: &AppContext,
    actor: &Actor,
    id_raw: &str,
) -> Result<TopicRequestHydrated, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let pid = Uuid::parse_str(id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let topic = topic_model::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;

    if topic.author_user_id != actor.id {
        return Err(AppError::TopicRequestNotFound);
    }
    if topic.status_enum()? != TopicRequestStatus::Open || topic.merged_into_topic_id.is_some() {
        return Err(AppError::TopicRequestNotEditable);
    }
    if topic_model::Model::count_linked_submissions(&tx, topic.id).await? > 0 {
        return Err(AppError::TopicHasLinkedSubmissions);
    }

    let now = Utc::now().fixed_offset();
    let mut am = topic.into_active_model();
    am.status = Set(TopicRequestStatus::Withdrawn.as_str().to_string());
    am.withdrawn_at = Set(Some(now));
    am.updated_at = Set(now);
    let updated = sea_orm::ActiveModelTrait::update(am, &tx).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:topics",
        EventAudience::Public,
    );

    let hydrated = hydrate_list(&ctx.db, Some(actor.id), vec![updated], false).await?;
    hydrated
        .into_iter()
        .next()
        .ok_or(AppError::TopicRequestNotFound)
}

/// Toggle upvote on a non-archived, non-withdrawn, unmerged topic request.
pub async fn toggle_vote(
    ctx: &AppContext,
    actor: &Actor,
    id_raw: &str,
) -> Result<(Uuid, i32, bool), AppError> {
    let pid = Uuid::parse_str(id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let topic = topic_model::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;

    if matches!(
        topic.status_enum()?,
        TopicRequestStatus::Archived | TopicRequestStatus::Withdrawn
    ) || topic.merged_into_topic_id.is_some()
    {
        return Err(AppError::TopicRequestNotEditable);
    }

    verify_active_verified_member(&tx, actor).await?;

    let already = vote_model::Model::exists_for_user(&tx, topic.id, actor.id).await?;
    let (updated, viewer_has_voted) = if already {
        vote_model::Model::delete_in_tx(&tx, topic.id, actor.id).await?;
        let u = topic_model::Model::adjust_vote_count_in_tx(&tx, topic, -1).await?;
        (u, false)
    } else {
        vote_model::Model::insert_in_tx(&tx, topic.id, actor.id).await?;
        let u = topic_model::Model::adjust_vote_count_in_tx(&tx, topic, 1).await?;
        (u, true)
    };
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:topics",
        EventAudience::Public,
    );

    Ok((updated.pid, updated.vote_count, viewer_has_voted))
}

/// Signal or update speaker willingness on an `open` or `accepted_for_cfp` topic request.
pub async fn upsert_speaker_interest(
    ctx: &AppContext,
    actor: &Actor,
    id_raw: &str,
    note_raw: Option<String>,
) -> Result<(Uuid, i32, Option<String>), AppError> {
    let pid = Uuid::parse_str(id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;
    let note = sanitize_speaker_interest_note(note_raw)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let topic = topic_model::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;

    if !matches!(
        topic.status_enum()?,
        TopicRequestStatus::Open | TopicRequestStatus::AcceptedForCfp
    ) || topic.merged_into_topic_id.is_some()
    {
        return Err(AppError::TopicRequestNotEditable);
    }

    verify_active_verified_member(&tx, actor).await?;

    let saved = interest_model::Model::upsert_in_tx(&tx, topic.id, actor.id, note).await?;
    let (_, interest_count) = topic_model::Model::recompute_counts_in_tx(&tx, topic.id).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:topics",
        EventAudience::Public,
    );

    Ok((topic.pid, interest_count, saved.note))
}

/// Remove caller's speaker interest signal on a non-archived, non-withdrawn topic request.
pub async fn remove_speaker_interest(
    ctx: &AppContext,
    actor: &Actor,
    id_raw: &str,
) -> Result<(Uuid, i32), AppError> {
    let pid = Uuid::parse_str(id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let topic = topic_model::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;

    if matches!(
        topic.status_enum()?,
        TopicRequestStatus::Archived | TopicRequestStatus::Withdrawn
    ) || topic.merged_into_topic_id.is_some()
    {
        return Err(AppError::TopicRequestNotEditable);
    }

    verify_active_verified_member(&tx, actor).await?;

    interest_model::Model::delete_in_tx(&tx, topic.id, actor.id).await?;
    let (_, interest_count) = topic_model::Model::recompute_counts_in_tx(&tx, topic.id).await?;
    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:topics",
        EventAudience::Public,
    );

    Ok((topic.pid, interest_count))
}

/// List interested speakers for `id_raw` (admin-only, zero-PII).
pub async fn list_admin_speaker_interests(
    ctx: &AppContext,
    admin: &Actor,
    id_raw: &str,
) -> Result<Vec<AdminSpeakerInterestRow>, AppError> {
    if !policies::can_manage_events(admin.role, admin.status) {
        return Err(AppError::Forbidden);
    }
    let pid = Uuid::parse_str(id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;
    let topic = topic_model::Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;
    Ok(interest_model::Model::list_for_topic_admin(&ctx.db, topic.id).await?)
}

/// Admin moderation of a topic request (status transition, moderation note, and target event link).
pub async fn admin_moderate(
    ctx: &AppContext,
    actor: &Actor,
    id_raw: &str,
    input: ModerateTopicInput,
) -> Result<TopicRequestHydrated, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let pid = Uuid::parse_str(id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;

    let next_status = input
        .status
        .as_deref()
        .map(str::parse::<TopicRequestStatus>)
        .transpose()?;
    if next_status == Some(TopicRequestStatus::Withdrawn) {
        return Err(AppError::validation(
            "status",
            "invalid_status",
            "Admins cannot set withdrawn status; archive instead.",
        ));
    }
    let next_note = match input.moderation_note {
        Some(raw_opt) => Some(sanitize_moderation_note(raw_opt)?),
        None => None,
    };

    let tx = begin_locking_tx(&ctx.db).await?;
    let target_event = match input.target_event_id {
        Some(Some(ev_pid)) => {
            let ev = crate::models::events::Model::find_by_pid_for_update(&tx, ev_pid)
                .await?
                .ok_or(AppError::NotFound)?;
            Some(Some(ev))
        }
        Some(None) => Some(None),
        None => None,
    };

    let topic = topic_model::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;
    if topic.merged_into_topic_id.is_some() {
        return Err(AppError::TopicMergeConflict);
    }

    let from_status = topic.status.clone();
    let to_status = next_status
        .map(|s| s.as_str().to_string())
        .unwrap_or_else(|| from_status.clone());
    let to_status_enum: TopicRequestStatus = to_status.parse()?;
    let next_target_event_id = match &target_event {
        Some(Some(ev)) => Some(ev.id),
        Some(None) => None,
        None => topic.target_event_id,
    };
    let audit_event_pid = match &target_event {
        Some(Some(ev)) => Some(ev.pid),
        _ => None,
    };

    let now = Utc::now().fixed_offset();
    let mut am = topic.into_active_model();
    am.status = Set(to_status.clone());
    am.target_event_id = Set(next_target_event_id);
    if let Some(note_opt) = next_note {
        am.moderation_note = Set(note_opt);
    }
    am.moderated_by = Set(Some(actor.id));
    am.moderated_at = Set(Some(now));
    am.updated_at = Set(now);
    let updated = sea_orm::ActiveModelTrait::update(am, &tx).await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::TopicRequestModerated {
            from_status: from_status.clone(),
            to_status: to_status.clone(),
            target_event_pid: audit_event_pid,
        },
    )
    .await?;

    let outbox_id = if from_status != to_status
        && matches!(
            to_status_enum,
            TopicRequestStatus::AcceptedForCfp | TopicRequestStatus::Scheduled
        ) {
        outbox_events::insert_topic_request_status_changed(
            &tx,
            updated.id,
            updated.pid,
            &from_status,
            &updated.status,
            updated.target_event_id,
            updated.moderation_note.as_deref(),
        )
        .await?
    } else {
        None
    };

    // Topic proposal points follow the approval (ADR-057); the hook reads the audit row above.
    let contribution_changes = if from_status == to_status {
        crate::services::contributions::ContributionChangeSet::default()
    } else {
        crate::services::contributions::hooks::on_topic_changed(&tx, updated.id).await?
    };

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:topics",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);
    crate::services::contributions::realtime::publish_changes(ctx, &contribution_changes);

    if let Some(id) = outbox_id {
        outbox::enqueue_after_commit(ctx, id).await;
    }

    let hydrated = hydrate_list(&ctx.db, Some(actor.id), vec![updated], true).await?;
    hydrated
        .into_iter()
        .next()
        .ok_or(AppError::TopicRequestNotFound)
}

/// Merge a duplicate topic request (`source_id_raw`) into a canonical topic (`target_id_raw`).
///
/// Locks both rows in ascending `id` order, deduplicates votes & speaker interests into the
/// canonical topic, repoints linked `speaker_submissions`, archives `source` with
/// `merged_into_topic_id`, and writes an append-only audit log entry.
pub async fn admin_merge(
    ctx: &AppContext,
    actor: &Actor,
    source_id_raw: &str,
    target_id_raw: &str,
    moderation_note_raw: Option<String>,
) -> Result<MergeTopicResult, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let source_pid =
        Uuid::parse_str(source_id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;
    let target_pid =
        Uuid::parse_str(target_id_raw.trim()).map_err(|_| AppError::TopicRequestNotFound)?;
    if source_pid == target_pid {
        return Err(AppError::TopicMergeConflict);
    }
    let note_override = sanitize_moderation_note(moderation_note_raw)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let source_lookup = topic_model::Model::find_by_pid(&tx, source_pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;
    let target_lookup = topic_model::Model::find_by_pid(&tx, target_pid)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;

    let locked =
        topic_model::Model::find_pair_for_update(&tx, source_lookup.id, target_lookup.id).await?;
    let source = locked
        .iter()
        .find(|t| t.id == source_lookup.id)
        .cloned()
        .ok_or(AppError::TopicRequestNotFound)?;
    let target = locked
        .iter()
        .find(|t| t.id == target_lookup.id)
        .cloned()
        .ok_or(AppError::TopicRequestNotFound)?;

    if source.merged_into_topic_id.is_some()
        || target.merged_into_topic_id.is_some()
        || source.status_enum()? == TopicRequestStatus::Withdrawn
        || target.status_enum()? == TopicRequestStatus::Withdrawn
    {
        return Err(AppError::TopicMergeConflict);
    }

    // Preserve single-hop merge chains: reject merging a topic that other topics merged into.
    let has_inbound_merges = topic_model::Entity::find()
        .filter(topic_model::Column::MergedIntoTopicId.eq(source.id))
        .one(&tx)
        .await?
        .is_some();
    if has_inbound_merges {
        return Err(AppError::TopicMergeConflict);
    }

    let merged_votes = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "WITH inserted AS (
           INSERT INTO community_topic_votes (topic_request_id, user_id, created_at)
           SELECT $2::bigint, v.user_id, v.created_at
             FROM community_topic_votes v
            WHERE v.topic_request_id = $1::bigint
           ON CONFLICT (topic_request_id, user_id) DO NOTHING
           RETURNING user_id
         ),
         deleted AS (
           DELETE FROM community_topic_votes WHERE topic_request_id = $1::bigint
         )
         SELECT count(*)::bigint AS transferred FROM inserted",
        vec![source.id.into(), target.id.into()],
    ))
    .one(&tx)
    .await?
    .map_or(0, |r| r.transferred);

    let merged_speaker_interests = CountRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "WITH inserted AS (
           INSERT INTO community_topic_speaker_interests (topic_request_id, user_id, note, created_at, updated_at)
           SELECT $2::bigint, si.user_id, si.note, si.created_at, si.updated_at
             FROM community_topic_speaker_interests si
            WHERE si.topic_request_id = $1::bigint
           ON CONFLICT (topic_request_id, user_id) DO NOTHING
           RETURNING user_id
         ),
         deleted AS (
           DELETE FROM community_topic_speaker_interests WHERE topic_request_id = $1::bigint
         )
         SELECT count(*)::bigint AS transferred FROM inserted",
        vec![source.id.into(), target.id.into()],
    ))
    .one(&tx)
    .await?
    .map_or(0, |r| r.transferred);

    let repoint_res = tx
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE speaker_submissions
                SET topic_request_id = $2::bigint,
                    updated_at = now()
              WHERE topic_request_id = $1::bigint",
            vec![source.id.into(), target.id.into()],
        ))
        .await?;
    let repointed_submissions = i64::try_from(repoint_res.rows_affected()).unwrap_or(0);

    let now = Utc::now().fixed_offset();
    let source_id = source.id;
    let source_pid = source.pid;
    let target_id = target.id;
    let target_pid = target.pid;
    let next_note = note_override.or(source.moderation_note.clone());

    let mut source_am = source.into_active_model();
    source_am.status = Set(TopicRequestStatus::Archived.as_str().to_string());
    source_am.merged_into_topic_id = Set(Some(target_id));
    source_am.merged_at = Set(Some(now));
    source_am.vote_count = Set(0);
    source_am.speaker_interest_count = Set(0);
    source_am.moderated_by = Set(Some(actor.id));
    source_am.moderated_at = Set(Some(now));
    source_am.moderation_note = Set(next_note);
    source_am.updated_at = Set(now);
    let updated_source = sea_orm::ActiveModelTrait::update(source_am, &tx).await?;

    topic_model::Model::recompute_counts_in_tx(&tx, target_id).await?;
    let updated_target = topic_model::Model::find_by_id(&tx, target_id)
        .await?
        .ok_or(AppError::TopicRequestNotFound)?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        source_pid,
        AuditPayload::TopicRequestMerged {
            target_topic_pid: target_pid,
            merged_votes,
            merged_speaker_interests,
            repointed_submissions,
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:topics",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);

    let hydrated = hydrate_list(
        &ctx.db,
        Some(actor.id),
        vec![updated_source, updated_target],
        true,
    )
    .await?;
    let mut source_hydrated = None;
    let mut target_hydrated = None;
    for item in hydrated {
        if item.topic.id == source_id {
            source_hydrated = Some(item);
        } else if item.topic.id == target_id {
            target_hydrated = Some(item);
        }
    }

    Ok(MergeTopicResult {
        source: source_hydrated.ok_or(AppError::TopicRequestNotFound)?,
        target: target_hydrated.ok_or(AppError::TopicRequestNotFound)?,
        merged_votes,
        merged_speaker_interests,
        repointed_submissions,
    })
}
