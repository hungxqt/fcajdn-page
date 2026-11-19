//! Per-recipient notification email (design 10.4.5, 10.6, 10.8): rate-limit deferral, claim,
//! recheck and render, revalidate, SMTP, fenced result writes, sweep and admin retry.

pub mod claim_lease;
pub mod delivery;
pub mod recheck;
pub mod sweep;

use sea_orm::{DbBackend, DbErr, Statement, Value};
use std::time::Duration;

pub use claim_lease::*;
pub use delivery::*;
pub use recheck::*;
pub use sweep::*;

/// Pauses between the tries of `write`: the first try, then retries after 200 ms, 1 s and 5 s
/// (6.2 s in total, inside `email_persist_margin_seconds`).
pub const WRITE_PAUSES: [Duration; 3] = [
    Duration::from_millis(200),
    Duration::from_secs(1),
    Duration::from_secs(5),
];

fn stmt(sql: &str, values: Vec<Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

/// A short, value-free description of a database error for `last_error` and logs.
#[must_use]
pub fn error_code(err: &DbErr) -> String {
    crate::services::outbox::error_code(err)
}

/// Queue key of an email job (`email:<id>`).
#[must_use]
pub fn unique_key(id: i64) -> String {
    crate::workers::send_email_notification::SendEmailArgs {
        email_notification_id: id,
    }
    .unique_key()
}

/// `l***@example.com`: the first character of the local part and the whole domain. Used wherever
/// an address could reach a log or an admin list (design 10.10).
#[must_use]
pub fn mask_email(email: &str) -> String {
    match email.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}***@{domain}")
        }
        None => "***".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const TEST_PAUSES: [Duration; 3] = [Duration::from_millis(1); 3];

    #[test]
    fn masks_all_but_the_first_character_of_the_local_part() {
        assert_eq!(mask_email("lan@example.com"), "l***@example.com");
        assert_eq!(mask_email("x@example.com"), "x***@example.com");
        assert_eq!(mask_email("not-an-address"), "***");
        assert_eq!(mask_email(""), "***");
    }

    #[test]
    fn write_pauses_are_200ms_1s_5s() {
        assert_eq!(
            WRITE_PAUSES,
            [
                Duration::from_millis(200),
                Duration::from_secs(1),
                Duration::from_secs(5)
            ]
        );
    }

    #[test]
    fn unique_key_is_email_id() {
        assert_eq!(unique_key(12), "email:12");
    }

    #[tokio::test]
    async fn write_makes_one_try_plus_one_per_pause_then_gives_up() {
        let calls = AtomicUsize::new(0);
        let r = write_with(&TEST_PAUSES, || {
            calls.fetch_add(1, Ordering::SeqCst);
            async { Err::<u64, _>(DbErr::Custom("down".into())) }
        })
        .await;
        assert!(r.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn write_stops_at_the_first_success() {
        let calls = AtomicUsize::new(0);
        let r = write_with(&TEST_PAUSES, || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if n < 2 {
                    Err(DbErr::Custom("blip".into()))
                } else {
                    Ok(1)
                }
            }
        })
        .await;
        assert_eq!(r.unwrap(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 3);
    }
}
