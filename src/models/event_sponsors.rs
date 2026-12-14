//! Per-event sponsor attachments and canonical query helpers (`P3-F01`).

use std::{cmp::Ordering, collections::HashMap, str::FromStr};

use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, QueryFilter, QueryOrder,
    QuerySelect, Statement,
};
use uuid::Uuid;

pub use super::_entities::event_sponsors::{self, ActiveModel, Column, Entity, Model, Relation};
use super::{
    sponsor_logos::{self, Model as SponsorLogoModel},
    sponsors::{self, EventSponsorTier, Model as SponsorModel, SponsorStatus},
};
use crate::errors::AppError;

#[derive(Debug, Clone)]
pub struct ResolvedEventSponsorRow {
    pub attachment: Model,
    pub sponsor: SponsorModel,
    pub active_logo: Option<SponsorLogoModel>,
    pub effective_promo_url: Option<String>,
    pub effective_promo_label: Option<String>,
}

/// Canonical comparator for event sponsor attachments:
/// tier precedence -> display_order ASC -> lowercase sponsor name ASC -> attachment id ASC.
#[must_use]
pub fn cmp_event_sponsor_rows(
    a: &ResolvedEventSponsorRow,
    b: &ResolvedEventSponsorRow,
) -> Ordering {
    let rank_a = EventSponsorTier::from_str(&a.attachment.tier).map_or(99, EventSponsorTier::rank);
    let rank_b = EventSponsorTier::from_str(&b.attachment.tier).map_or(99, EventSponsorTier::rank);

    rank_a
        .cmp(&rank_b)
        .then_with(|| a.attachment.display_order.cmp(&b.attachment.display_order))
        .then_with(|| {
            a.sponsor
                .name
                .to_lowercase()
                .cmp(&b.sponsor.name.to_lowercase())
        })
        .then_with(|| a.attachment.id.cmp(&b.attachment.id))
}

/// Lock all `event_sponsors` rows for `event_id` in ascending `id` order `FOR UPDATE`.
///
/// # Errors
/// Returns a database error if locking fails.
pub async fn lock_for_event<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<Vec<Model>, AppError> {
    Ok(Entity::find()
        .filter(Column::EventId.eq(event_id))
        .order_by_asc(Column::Id)
        .lock_exclusive()
        .all(db)
        .await?)
}

/// Find a single `event_sponsors` attachment on `event_id` by its public `pid` `FOR UPDATE`.
///
/// # Errors
/// Returns `404 event_sponsor_not_found` when no matching row exists.
pub async fn lock_by_pid_for_event<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    attachment_pid: Uuid,
) -> Result<Model, AppError> {
    Entity::find()
        .filter(Column::EventId.eq(event_id))
        .filter(Column::Pid.eq(attachment_pid))
        .lock_exclusive()
        .one(db)
        .await?
        .ok_or(AppError::EventSponsorNotFound)
}

/// Load event sponsor attachments paired with their catalog sponsor and active logo, sorted canonically.
///
/// # Errors
/// Returns a database error if querying fails.
pub async fn load_for_event<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    visible_only: bool,
) -> Result<Vec<ResolvedEventSponsorRow>, AppError> {
    let mut query = Entity::find().filter(Column::EventId.eq(event_id));
    if visible_only {
        query = query.filter(Column::IsVisible.eq(true));
    }
    let attachments = query
        .order_by_asc(Column::DisplayOrder)
        .order_by_asc(Column::Id)
        .all(db)
        .await?;

    if attachments.is_empty() {
        return Ok(Vec::new());
    }

    let mut sponsor_ids: Vec<i64> = attachments.iter().map(|a| a.sponsor_id).collect();
    sponsor_ids.sort_unstable();
    sponsor_ids.dedup();

    let sponsor_rows = sponsors::Entity::find()
        .filter(sponsors::Column::Id.is_in(sponsor_ids.iter().copied()))
        .all(db)
        .await?;
    let sponsors_by_id: HashMap<i64, SponsorModel> =
        sponsor_rows.into_iter().map(|s| (s.id, s)).collect();

    let logos_by_sponsor = sponsor_logos::find_active_map_for_sponsors(db, &sponsor_ids).await?;

    let mut resolved = Vec::with_capacity(attachments.len());
    for att in attachments {
        let Some(sponsor) = sponsors_by_id.get(&att.sponsor_id).cloned() else {
            return Err(AppError::Internal(format!(
                "event_sponsors({}) missing catalog sponsor({})",
                att.id, att.sponsor_id
            )));
        };
        if visible_only && sponsor.status != SponsorStatus::Active.as_str() {
            continue;
        }
        let effective_promo_url = att
            .override_promo_url
            .clone()
            .or_else(|| sponsor.promo_url.clone());
        let effective_promo_label = att
            .override_promo_label
            .clone()
            .or_else(|| sponsor.promo_label.clone());
        let active_logo = logos_by_sponsor.get(&sponsor.id).cloned();
        resolved.push(ResolvedEventSponsorRow {
            attachment: att,
            sponsor,
            active_logo,
            effective_promo_url,
            effective_promo_label,
        });
    }

    resolved.sort_by(cmp_event_sponsor_rows);
    Ok(resolved)
}

#[derive(Debug, FromQueryResult)]
struct SponsorEventCountRow {
    sponsor_id: i64,
    cnt: i64,
}

/// Count how many events each sponsor is attached to (one batched query).
///
/// # Errors
/// Returns a database error if querying fails.
pub async fn count_events_by_sponsor<C: ConnectionTrait>(
    db: &C,
    sponsor_ids: &[i64],
) -> Result<HashMap<i64, i64>, AppError> {
    if sponsor_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = SponsorEventCountRow::find_by_statement(Statement::from_sql_and_values(
        sea_orm::DatabaseBackend::Postgres,
        "SELECT sponsor_id, COUNT(*)::bigint AS cnt
           FROM event_sponsors
          WHERE sponsor_id = ANY($1)
          GROUP BY sponsor_id",
        vec![sponsor_ids.to_vec().into()],
    ))
    .all(db)
    .await?;

    Ok(rows.into_iter().map(|r| (r.sponsor_id, r.cnt)).collect())
}
