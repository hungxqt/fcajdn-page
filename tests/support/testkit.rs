//! Small helpers shared by the stale-job, concurrency, queue and security tests.
// Not every test file uses every helper.
#![allow(dead_code)]

use std::net::SocketAddr;

use event_platform::workers::auth_email::AuthEmailKind;
use loco_rs::{app::AppContext, boot::BootResult, TestServer};
use sea_orm::{ConnectionTrait, DbBackend, Statement};

/// A test server over the booted app's real router.
pub fn app_server(boot: &BootResult) -> TestServer {
    TestServer::new(
        boot.router
            .clone()
            .expect("router")
            .into_make_service_with_connect_info::<SocketAddr>(),
    )
    .expect("test server")
}

/// A test server over the router without a TCP socket. Use it for requests whose body is larger
/// than the server accepts: over real HTTP the server answers `413` and closes the connection
/// while the client is still uploading, and on Windows loopback the client then sometimes sees a
/// connection reset instead of the response (observed once in about a dozen runs).
pub fn mock_server(boot: &BootResult) -> TestServer {
    TestServer::builder()
        .mock_transport()
        .default_content_type("application/json")
        .build(boot.router.clone().expect("router"))
        .expect("test server")
}

/// Run a statement with Postgres placeholders.
pub async fn execute(ctx: &AppContext, sql: &str, values: Vec<sea_orm::Value>) {
    ctx.db
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            values,
        ))
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// Move the request time of `kind` into the past by `seconds` (to get out of the 60 s cooldown
/// without waiting).
pub async fn request_was_accepted_seconds_ago(
    ctx: &AppContext,
    user_id: i64,
    kind: AuthEmailKind,
    seconds: i64,
) {
    let column = match kind {
        AuthEmailKind::Verification | AuthEmailKind::EmailOwnership => {
            "email_verification_requested_at"
        }
        AuthEmailKind::PasswordReset => "reset_requested_at",
        AuthEmailKind::EmailChangeConfirm | AuthEmailKind::EmailChangeNotice => {
            "email_change_requested_at"
        }
    };
    execute(
        ctx,
        &format!("UPDATE users SET {column} = now() - make_interval(secs => $1) WHERE id = $2"),
        vec![(seconds as f64).into(), user_id.into()],
    )
    .await;
}
