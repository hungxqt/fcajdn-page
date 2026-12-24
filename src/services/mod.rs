// Application services (identity, auth_email, ...). Transaction boundaries live here (design 5.5, 5.6).

pub mod account_sessions;
pub mod admin_analytics;
pub mod admin_audit_logs;
pub mod admin_manual_emails;
pub mod admin_notifications;
pub mod admin_users;
pub mod analytics;
pub mod announcements;
pub mod attribution;
pub mod auth_email;
pub mod auth_metrics;
pub mod avatar_codec;
pub mod avatars;
pub mod badges;
pub mod chatops;
pub mod check_in_kiosk;
pub mod contributions;
pub mod cookies;
pub mod csrf;
pub mod data_export;
pub mod egress_guard;
pub mod email_deliverability;
pub mod email_notifications;
pub mod email_ownership_policies;
pub mod event_banners;
pub mod event_photos;
pub mod event_polls;
pub mod event_prep;
pub mod event_qa;
pub mod event_series;
pub mod event_staff;
pub mod events;
pub mod feedback;
pub mod feedback_digest;
pub mod http_rate_limit;
pub mod icalendar;
pub mod identity;
pub mod lab_checklists;
pub mod live_interaction;
pub mod lucky_draw;
pub mod members;
pub mod metrics;
pub mod moderation;
pub mod name_badges;
pub mod networking_directory;
pub mod notification_preferences;
pub mod offline_check_ins;
pub mod oidc;
pub mod ops;
pub mod outbox;
pub mod participation;
pub mod participation_tracking;
pub mod rate_limiter;
pub mod realtime;
pub mod recaps;
pub mod recommendations;
pub mod registrations;
pub mod resources;
pub mod rsvp_reconfirmation;
pub mod rsvp_reconfirmation_tokens;
pub mod seo;
pub mod speaker_submissions;
pub mod speakers;
pub mod sponsor_logos;
pub mod sponsors;
pub mod step_up;
pub mod submission_files;
pub mod ticket_qr;
pub mod tokens;
pub mod topic_bank;
pub mod totp_mfa;
pub mod ui_hints;
pub mod unsubscribe_tokens;
pub mod user_notifications;
pub mod venue_maps;
pub mod volunteers;
pub mod webauthn;

pub mod feature_switches;

use sea_orm::{
    ConnectionTrait, DatabaseConnection, DatabaseTransaction, QuerySelect, TransactionTrait,
};

use crate::errors::AppError;

/// Start a transaction for use-cases that take row locks. `lock_timeout` keeps a contended
/// request from hanging: after 3 s the lock wait fails with `55P03` (mapped to 503, design 5.6).
///
/// # Errors
/// A database error while beginning the transaction or setting the timeout.
pub async fn begin_locking_tx(db: &DatabaseConnection) -> Result<DatabaseTransaction, AppError> {
    let tx = db.begin().await?;
    tx.execute_unprepared("SET LOCAL lock_timeout = '3s'")
        .await?;
    Ok(tx)
}

/// Open a transaction with a bounded `SET LOCAL lock_timeout` clamped to `1..=3000 ms`.
pub async fn begin_locking_tx_bounded(
    db: &DatabaseConnection,
    max_lock_wait: std::time::Duration,
) -> Result<DatabaseTransaction, AppError> {
    let ms = u64::try_from(max_lock_wait.as_millis())
        .unwrap_or(3_000)
        .clamp(1, 3_000);
    let tx = db.begin().await?;
    tx.execute_unprepared(&format!("SET LOCAL lock_timeout = '{ms}ms'"))
        .await?;
    Ok(tx)
}

/// Run an ordered select as one page. Unlike `loco_rs::model::query::paginate` the error stays a
/// `DbErr`, so `55P03` and connection problems still map to `503` through `AppError::from`.
///
/// # Errors
/// A database error.
pub async fn fetch_page<E, C>(
    db: &C,
    select: sea_orm::Select<E>,
    page: &crate::extractors::listing::PageParams,
) -> Result<loco_rs::model::query::PageResponse<E::Model>, AppError>
where
    E: sea_orm::EntityTrait,
    E::Model: Sync,
    C: ConnectionTrait,
{
    use loco_rs::controller::views::pagination::PagerMeta;
    use sea_orm::PaginatorTrait;

    let paginator = select.paginate(db, page.page_size);
    let counts = paginator.num_items_and_pages().await?;
    let rows = paginator.fetch_page(page.page.saturating_sub(1)).await?;
    Ok(loco_rs::model::query::PageResponse {
        page: rows,
        meta: PagerMeta {
            page: page.page,
            page_size: page.page_size,
            total_pages: counts.number_of_pages,
            total_items: counts.number_of_items,
        },
    })
}

/// Keyset cursor pagination helper skipping `SELECT COUNT(*)` (`LIMIT page_size + 1`).
///
/// # Errors
/// Propagates database query errors.
pub async fn fetch_cursor_page<E, C, F>(
    db: &C,
    select: sea_orm::Select<E>,
    page_size: u64,
    encode: F,
) -> Result<
    (
        Vec<E::Model>,
        crate::views::common::CursorPageMeta,
        Option<String>,
    ),
    AppError,
>
where
    E: sea_orm::EntityTrait,
    E::Model: Sync,
    C: ConnectionTrait,
    F: FnOnce(&E::Model) -> Option<String>,
{
    let limit = page_size.saturating_add(1);
    let mut rows = select.limit(limit).all(db).await?;
    let page_size_usize = usize::try_from(page_size).unwrap_or(usize::MAX);
    let has_more = rows.len() > page_size_usize;
    if has_more {
        rows.truncate(page_size_usize);
    }
    let next_cursor = if has_more {
        rows.last().and_then(encode)
    } else {
        None
    };
    Ok((
        rows,
        crate::views::common::CursorPageMeta {
            page_size,
            has_more,
        },
        next_cursor,
    ))
}
