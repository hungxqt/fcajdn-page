use async_trait::async_trait;
use loco_rs::{
    app::{AppContext, Hooks, Initializer},
    bgworker::{BackgroundWorker, Queue, RetryPolicy},
    boot::{create_app, BootResult, StartMode},
    config::Config,
    controller::AppRoutes,
    db::{self, truncate_table},
    environment::Environment,
    task::Tasks,
    Result,
};
use migration::Migrator;
use std::{path::Path, time::Duration};

use crate::{
    controllers,
    models::_entities::{
        email_notifications, event_registrations, events, notification_preferences, outbox_events,
        speaker_applications, speaker_profiles, users,
    },
    services::rate_limiter::RateLimiter,
    settings::AppSettings,
    tasks,
    workers::{
        auth_email::AuthEmailWorker, outbox_dispatch::OutboxDispatchWorker,
        send_email_notification::SendEmailNotificationWorker,
    },
};

pub struct App;
#[async_trait]
impl Hooks for App {
    fn app_name() -> &'static str {
        env!("CARGO_CRATE_NAME")
    }

    fn app_version() -> String {
        format!(
            "{} ({})",
            env!("CARGO_PKG_VERSION"),
            option_env!("BUILD_SHA")
                .or(option_env!("GITHUB_SHA"))
                .unwrap_or("dev")
        )
    }

    async fn boot(
        mode: StartMode,
        environment: &Environment,
        config: Config,
    ) -> Result<BootResult> {
        create_app::<Self, Migrator>(mode, environment, config).await
    }

    async fn after_context(ctx: AppContext) -> Result<AppContext> {
        // Fail the boot on invalid or missing settings (13.4 constraints included): and share
        // the parsed value and the process-wide notification rate limiter (design 10.11).
        crate::transport::check(&ctx)?;
        let settings = AppSettings::from_config(&ctx.config)?;
        // Weak secrets or non-HTTPS URLs fail the production boot (design 11.2, 11.9; SEC-07).
        crate::settings::enforce_production(&ctx.environment, &ctx.config, &settings)?;
        ctx.shared_store
            .insert(std::sync::Arc::new(RateLimiter::new(
                settings.notifications.max_sends_per_second,
            )));
        ctx.shared_store.insert(std::sync::Arc::new(settings));
        Ok(ctx)
    }

    async fn initializers(_ctx: &AppContext) -> Result<Vec<Box<dyn Initializer>>> {
        Ok(vec![])
    }

    fn routes(_ctx: &AppContext) -> AppRoutes {
        AppRoutes::with_default_routes() // controller routes below
            .add_route(controllers::admin_notifications::routes())
            .add_route(controllers::notification_preferences::routes())
            .add_route(controllers::me_events::routes())
            .add_route(controllers::admin_events::routes())
            .add_route(controllers::events::routes())
            .add_route(controllers::registrations::event_routes())
            .add_route(controllers::registrations::me_routes())
            .add_route(controllers::admin_users::routes())
            .add_route(controllers::admin_speaker_applications::routes())
            .add_route(controllers::speakers::routes())
            .add_route(controllers::speaker_applications::routes())
            .add_route(controllers::auth::routes())
            .add_route(controllers::me::routes())
    }

    fn middlewares(
        ctx: &AppContext,
    ) -> Vec<Box<dyn loco_rs::controller::middleware::MiddlewareLayer>> {
        crate::client_ip::middleware_stack(ctx)
    }

    async fn after_routes(router: axum::Router, _ctx: &AppContext) -> Result<axum::Router> {
        // Every 503 gets `Retry-After: 1` (design 5.6): Loco's `CustomError` cannot carry headers.
        Ok(router.layer(axum::middleware::map_response(
            crate::errors::retry_after_on_503,
        )))
    }

    async fn connect_workers(ctx: &AppContext, queue: &Queue) -> Result<()> {
        // Retry policy comes from settings.auth_email (design 10.4.6): Loco re-runs a failed
        // job max_retries times with ackoff * 2^(n-1).
        let settings = AppSettings::get(ctx)?;
        queue
            .register_with_retry_policy(
                AuthEmailWorker::build(ctx),
                RetryPolicy {
                    max_retries: settings.auth_email.max_retries,
                    backoff: Duration::from_secs(settings.auth_email.retry_backoff_seconds),
                },
            )
            .await?;
        // Outbox and email notifications: the DB owns retries, so Loco's max_retries stays 0
        // (design 10.4.1, 10.1).
        queue.register(OutboxDispatchWorker::build(ctx)).await?;
        queue
            .register(SendEmailNotificationWorker::build(ctx))
            .await?;
        Ok(())
    }

    #[allow(unused_variables)]
    fn register_tasks(tasks: &mut Tasks) {
        // tasks-inject (do not remove)
        tasks.register(tasks::create_admin::CreateAdmin);
        tasks.register(tasks::complete_past_events::CompletePastEvents);
        tasks.register(tasks::check_registration_counters::CheckRegistrationCounters);
        tasks.register(tasks::outbox_sweep::OutboxSweep);
        tasks.register(tasks::email_notification_sweep::EmailNotificationSweep);
        tasks.register(tasks::purge_history::PurgeHistory);
        tasks.register(tasks::ops_report::OpsReport);
    }
    async fn truncate(ctx: &AppContext) -> Result<()> {
        // FK order: email notifications reference `outbox_events`, `events` and `users`;
        // preferences reference `users` (CASCADE, cleared explicitly first); registrations
        // reference `events` and `users` (RESTRICT), so they go next;
        // events reference `users` (speaker_id, created_by) with ON DELETE RESTRICT;
        // both speaker tables reference `users` with ON DELETE RESTRICT and the
        // profile references the application (`delete_many` per table, no CASCADE).
        truncate_table(&ctx.db, email_notifications::Entity).await?;
        truncate_table(&ctx.db, outbox_events::Entity).await?;
        truncate_table(&ctx.db, notification_preferences::Entity).await?;
        truncate_table(&ctx.db, event_registrations::Entity).await?;
        truncate_table(&ctx.db, events::Entity).await?;
        truncate_table(&ctx.db, speaker_profiles::Entity).await?;
        truncate_table(&ctx.db, speaker_applications::Entity).await?;
        truncate_table(&ctx.db, users::Entity).await?;
        Ok(())
    }
    async fn seed(ctx: &AppContext, base: &Path) -> Result<()> {
        db::seed::<users::ActiveModel>(&ctx.db, &base.join("users.yaml").display().to_string())
            .await?;
        Ok(())
    }
}
