//! Community topic bank & CFP demand voting service (`Finding 37`).

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{ActiveValue::Set, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::listing::{parse_vn_search_patterns, PageParams},
    models::{
        _entities::{events, users},
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        community_topic_requests::{
            self as topic_model, sanitize_topic_tags, TopicRequestListFilter, TopicRequestSort,
            TopicRequestStatus, DESCRIPTION_MAX_LEN, TITLE_MAX_LEN, TITLE_MIN_LEN,
        },
        community_topic_votes as vote_model,
    },
    services::begin_locking_tx,
};

#[derive(Debug, Clone)]
pub struct TopicRequestHydrated {
    pub topic: topic_model::Model,
    pub author_pid: Uuid,
    pub author_name: String,
    pub target_event: Option<(Uuid, String)>,
    pub viewer_has_voted: bool,
    pub is_author: bool,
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

async fn hydrate_list<C: sea_orm::ConnectionTrait>(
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

    let voted_set = if let Some(uid) = viewer_id {
        let topic_ids: Vec<i64> = topics.iter().map(|t| t.id).collect();
        vote_model::Model::voted_ids_for_user(db, uid, &topic_ids).await?
    } else {
        std::collections::HashSet::new()
    };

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
        let viewer_has_voted = voted_set.contains(&t.id);
        let is_author = viewer_id == Some(t.author_user_id);
        out.push(TopicRequestHydrated {
            topic: t,
            author_pid,
            author_name,
            target_event,
            viewer_has_voted,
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
    list(ctx, viewer, filter, page, false).await
}

/// Admin listing, including archived topics and draft target events.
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
    )
    .await
}

async fn list(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    filter: TopicBankListFilter<'_>,
    page: &PageParams,
    include_draft_target_events: bool,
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

/// Create a community topic request (starts with the author's initial vote).
pub async fn create(
    ctx: &AppContext,
    actor: &Actor,
    input: CreateTopicInput,
) -> Result<TopicRequestHydrated, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let (title, description) = validate_title_desc(&input.title, input.description.as_deref())?;
    let tags = sanitize_topic_tags(input.tags)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let user = users::Entity::find_by_id(actor.id)
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if user.account_status()? != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    let now = Utc::now().fixed_offset();
    let am = topic_model::ActiveModel {
        pid: Set(Uuid::new_v4()),
        author_user_id: Set(actor.id),
        title: Set(title),
        description: Set(description),
        tags: Set(tags),
        status: Set(TopicRequestStatus::Open.as_str().to_string()),
        vote_count: Set(1),
        target_event_id: Set(None),
        moderated_by: Set(None),
        moderated_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    let created = sea_orm::ActiveModelTrait::insert(am, &tx).await?;
    vote_model::Model::insert_in_tx(&tx, created.id, actor.id).await?;
    tx.commit().await?;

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

    let hydrated = hydrate_list(&ctx.db, Some(actor.id), vec![updated], false).await?;
    hydrated
        .into_iter()
        .next()
        .ok_or(AppError::TopicRequestNotFound)
}

/// Toggle upvote on a non-archived topic request.
pub async fn toggle_vote(
    ctx: &AppContext,
    actor: &Actor,
    id_raw: &str,
) -> Result<(Uuid, i32, bool), AppError> {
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

    if topic.status_enum()? == TopicRequestStatus::Archived {
        return Err(AppError::TopicRequestNotEditable);
    }

    let user = users::Entity::find_by_id(actor.id)
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if user.account_status()? != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if user.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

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

    Ok((updated.pid, updated.vote_count, viewer_has_voted))
}

/// Admin moderation of a topic request (status transition & optional target event link).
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
    let from_status = topic.status.clone();
    let to_status = next_status
        .map(|s| s.as_str().to_string())
        .unwrap_or_else(|| from_status.clone());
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
    am.moderated_by = Set(Some(actor.id));
    am.moderated_at = Set(Some(now));
    am.updated_at = Set(now);
    let updated = sea_orm::ActiveModelTrait::update(am, &tx).await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::TopicRequestModerated {
            from_status,
            to_status,
            target_event_pid: audit_event_pid,
        },
    )
    .await?;
    tx.commit().await?;

    let hydrated = hydrate_list(&ctx.db, Some(actor.id), vec![updated], false).await?;
    hydrated
        .into_iter()
        .next()
        .ok_or(AppError::TopicRequestNotFound)
}
