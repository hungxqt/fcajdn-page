// Application services (identity, auth_email, ...). Transaction boundaries live here (design 5.5, 5.6).

pub mod admin_audit_logs;
pub mod admin_manual_emails;
pub mod admin_notifications;
pub mod admin_users;
pub mod announcements;
pub mod auth_email;
pub mod avatar_codec;
pub mod avatars;
pub mod cookies;
pub mod csrf;
pub mod email_notifications;
pub mod email_ownership_policies;
pub mod event_banners;
pub mod events;
pub mod feedback;
pub mod icalendar;
pub mod identity;
pub mod notification_preferences;
pub mod ops;
pub mod outbox;
pub mod participation;
pub mod participation_tracking;
pub mod rate_limiter;
pub mod registrations;
pub mod seo;
pub mod speaker_submissions;
pub mod speakers;
pub mod submission_files;
pub mod tokens;
pub mod totp_mfa;
pub mod unsubscribe_tokens;

use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait};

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
