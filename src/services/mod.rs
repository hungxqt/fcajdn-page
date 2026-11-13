// Application services (identity, auth_email, ...). Transaction boundaries live here (design 5.5, 5.6).

pub mod auth_email;
pub mod identity;
pub mod tokens;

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
