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
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use std::{path::Path, time::Duration};

use crate::{
    controllers,
    models::_entities::{
        account_verification_audits, admin_audit_logs, attendee_application_answers,
        attendee_applications, backup_runs, email_delivery_events, email_notifications,
        email_ownership_policies, email_ownership_policy_audits, email_suppressions,
        event_agenda_items, event_announcements, event_banners, event_certificates,
        event_check_ins, event_feedbacks, event_intake_questions, event_participation_restrictions,
        event_participations, event_staff_assignments, event_tickets, events, http_rate_limits,
        notification_preferences, outbox_events, speaker_applications, speaker_profiles,
        speaker_session_feedbacks, speaker_submission_files, speaker_submissions, user_avatars,
        user_notifications, user_recovery_codes, user_sessions, user_totp_credentials, users,
    },
    services::{ops::QueueMonitorPool, rate_limiter::RateLimiter},
    settings::AppSettings,
    tasks,
    workers::{
        auth_email::AuthEmailWorker, chatops_dispatch::ChatOpsDispatchWorker,
        outbox_dispatch::OutboxDispatchWorker, security_alert::SecurityAlertWorker,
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
        mut config: Config,
    ) -> Result<BootResult> {
        let is_test_env = matches!(environment, Environment::Test)
            || matches!(environment, Environment::Any(name) if name == "test_queue");
        if is_test_env && config.database.dangerously_recreate {
            test_db_template::recreate_test_db(&config.database.uri).await?;
            config.database.dangerously_recreate = false;
            config.database.auto_migrate = false;
            config.database.dangerously_truncate = false;
        }
        create_app::<Self, Migrator>(mode, environment, config).await
    }

    async fn after_context(ctx: AppContext) -> Result<AppContext> {
        // Fail the boot on invalid or missing settings (13.4 constraints included): and share
        // the parsed value and the process-wide notification rate limiter (design 10.11).
        crate::transport::check(&ctx)?;
        let settings = AppSettings::from_config(&ctx.config)?;
        // Weak secrets or non-HTTPS URLs fail the production boot (design 11.2, 11.9; SEC-07).
        crate::settings::enforce_production(&ctx.environment, &ctx.config, &settings)?;
        if let Some(queue_pool) = QueueMonitorPool::connect_from_config(&ctx.config).await? {
            ctx.shared_store.insert(std::sync::Arc::new(queue_pool));
        }
        ctx.shared_store
            .insert(std::sync::Arc::new(RateLimiter::new(
                settings.notifications.max_sends_per_second,
                settings.notifications.smtp_burst,
            )));
        let realtime_hub = crate::services::realtime::RealtimeHub::new(&settings.realtime);
        let realtime_config =
            crate::services::realtime::RealtimeFeatureConfig::load_from_db(&ctx.db).await?;
        ctx.shared_store.insert(std::sync::Arc::new(realtime_hub));
        ctx.shared_store
            .insert(std::sync::Arc::new(realtime_config));
        let feature_switches =
            crate::services::feature_switches::FeatureSwitches::load_at_boot(&ctx.db, &settings)
                .await?;
        ctx.shared_store
            .insert(std::sync::Arc::new(feature_switches));
        ctx.shared_store.insert(std::sync::Arc::new(settings));
        ctx.shared_store.insert(std::sync::Arc::new(
            crate::services::metrics::MetricsSnapshotCache::default(),
        ));
        ctx.shared_store.insert(std::sync::Arc::new(
            crate::services::resources::ResourceFacetsCache::default(),
        ));
        ctx.shared_store.insert(std::sync::Arc::new(
            crate::services::analytics::CommunityImpactCache::default(),
        ));
        let spa_shell = crate::services::seo::SpaShellTemplate::load_for_boot(&ctx)?;
        ctx.shared_store.insert(std::sync::Arc::new(spa_shell));
        Ok(ctx)
    }

    async fn initializers(_ctx: &AppContext) -> Result<Vec<Box<dyn Initializer>>> {
        Ok(vec![])
    }

    fn routes(ctx: &AppContext) -> AppRoutes {
        AppRoutes::with_default_routes() // controller routes below
            .add_route(controllers::community_leaderboard::routes())
            .add_route(controllers::offline_check_ins::routes())
            .add_route(controllers::accounts::routes())
            .add_route(controllers::metrics::routes())
            .add_route(controllers::seo::routes())
            .add_route(controllers::theme_init::routes())
            .add_route(controllers::announcements::admin_routes())
            .add_route(controllers::announcements::event_routes())
            .add_route(controllers::speakers::routes())
            .add_route(controllers::members::routes())
            .add_route(controllers::user_notifications::routes())
            .add_route(controllers::event_staff::routes())
            .add_route(controllers::webhooks::routes())
            .add_route(controllers::admin_audit_logs::routes())
            .add_route(controllers::admin_chatops::routes())
            .add_route(controllers::volunteers::event_routes())
            .add_route(controllers::volunteers::me_routes())
            .add_route(controllers::volunteers::admin_routes())
            .add_route(controllers::admin_ops::routes())
            .add_route(controllers::admin_participation_tracking::routes())
            .add_route(controllers::event_banners::routes(ctx))
            .add_route(controllers::event_photos::routes(ctx))
            .add_route(controllers::sponsors::routes())
            .add_route(controllers::admin_sponsors::routes(ctx))
            .add_route(controllers::admin_check_ins::routes())
            .add_route(controllers::admin_kiosk::routes())
            .add_route(controllers::admin_feedback::routes())
            .add_route(controllers::feedback::event_routes())
            .add_route(controllers::feedback::me_routes())
            .add_route(controllers::certificates::me_routes())
            .add_route(controllers::certificates::public_routes())
            .add_route(controllers::tickets::routes())
            .add_route(controllers::admin_notifications::routes())
            .add_route(controllers::notification_preferences::routes())
            .add_route(controllers::admin_events::routes())
            .add_route(controllers::admin_event_prep::routes())
            .add_route(controllers::admin_lucky_draw::routes())
            .add_route(controllers::lab_checklists::admin_routes())
            .add_route(controllers::admin_registrations::routes())
            .add_route(controllers::admin_registrations::people_lookup_routes())
            .add_route(controllers::events::routes())
            .add_route(controllers::lab_checklists::event_routes())
            .add_route(controllers::registrations::event_routes())
            .add_route(controllers::registrations::me_routes())
            .add_route(controllers::rsvp_reconfirmation::public_routes())
            .add_route(controllers::rsvp_reconfirmation::me_routes())
            .add_route(controllers::speaker_submissions::event_routes())
            .add_route(controllers::speaker_submissions::me_routes())
            .add_route(controllers::speaker_submissions::co_speaker_routes())
            .add_route(controllers::series::public_routes())
            .add_route(controllers::series::admin_routes())
            .add_route(controllers::topic_bank::public_routes())
            .add_route(controllers::topic_bank::admin_routes())
            .add_route(controllers::calendar_feeds::routes())
            .add_route(controllers::event_qa::public_routes())
            .add_route(controllers::event_qa::admin_routes())
            .add_route(controllers::event_polls::public_routes())
            .add_route(controllers::event_polls::admin_routes())
            .add_route(controllers::admin_analytics::routes())
            .add_route(controllers::community_impact::routes())
            .add_route(controllers::attribution::routes())
            .add_route(controllers::badges::routes())
            .add_route(controllers::live_interaction::routes())
            .add_route(controllers::venue_maps::public_routes())
            .add_route(controllers::venue_maps::admin_routes())
            .add_route(controllers::recaps::routes())
            .add_route(controllers::recaps::me_routes())
            .add_route(controllers::resources::public_routes())
            .add_route(controllers::resources::admin_routes())
            .add_route(controllers::ui_hints::routes())
            .add_route(controllers::speaker_submissions::alias_routes())
            .add_route(controllers::admin_speaker_submissions::routes())
            .add_route(controllers::admin_settings::routes())
            .add_route(controllers::realtime::routes())
            .add_route(controllers::admin_users::routes())
            .add_route(controllers::auth::routes())
            .add_route(controllers::oauth::routes())
            .add_route(controllers::step_up::routes())
            .add_route(controllers::passkeys::auth_routes())
            .add_route(controllers::me::routes())
            .add_route(controllers::members::me_routes())
            .add_route(controllers::passkeys::me_routes())
            .add_route(controllers::avatars::routes(ctx))
            .add_route(controllers::brand::routes())
            .add_route(controllers::networking_directory::routes())
            .add_route(controllers::admin_contributions::routes())
            .add_route(controllers::admin_feature_switches::routes())
            .add_route(api_fallback_routes())
    }

    fn middlewares(
        ctx: &AppContext,
    ) -> Vec<Box<dyn loco_rs::controller::middleware::MiddlewareLayer>> {
        crate::client_ip::middleware_stack(ctx)
    }

    async fn after_routes(router: axum::Router, ctx: &AppContext) -> Result<axum::Router> {
        // Server start only (Loco runs this hook when it builds the HTTP router): one warning per
        // runtime switch whose env value differs from the admin setting.
        crate::services::feature_switches::warn_env_mismatch(ctx);
        // Server start only: the board and admin SSE notices for ledger writes from any process.
        crate::services::contributions::notice_watcher::spawn(ctx.clone());
        // Every 503 and fallback 429 gets `Retry-After: 1`: Loco's `CustomError` cannot carry headers.
        Ok(router.layer(axum::middleware::map_response(
            crate::errors::retry_after_headers,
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
        queue.register(SecurityAlertWorker::build(ctx)).await?;
        queue.register(ChatOpsDispatchWorker::build(ctx)).await?;
        Ok(())
    }

    #[allow(unused_variables)]
    fn register_tasks(tasks: &mut Tasks) {
        tasks.register(tasks::backfill_event_tickets::BackfillEventTickets);
        tasks.register(tasks::enqueue_event_reminders::EnqueueEventReminders);
        tasks.register(tasks::enqueue_finalize_reminders::EnqueueFinalizeReminders);
        tasks.register(tasks::enqueue_rsvp_reconfirmations::EnqueueRsvpReconfirmations);
        tasks.register(
            tasks::release_expired_rsvp_reconfirmations::ReleaseExpiredRsvpReconfirmations,
        );
        tasks.register(tasks::contribution_access::ContributionAccess);
        tasks.register(tasks::contribution_evidence_cleanup::ContributionEvidenceCleanup);
        tasks.register(tasks::contributions_backfill::ContributionsBackfill);
        tasks.register(tasks::contributions_reconcile::ContributionsReconcile);
        // tasks-inject (do not remove)
        tasks.register(tasks::chatops_sweep::ChatopsSweep);
        tasks.register(tasks::chatops_threshold_sweep::ChatopsThresholdSweep);
        tasks.register(tasks::create_admin::CreateAdmin);
        tasks.register(tasks::complete_past_events::CompletePastEvents);
        tasks.register(tasks::check_registration_counters::CheckRegistrationCounters);
        tasks.register(tasks::seed_d01_d02::SeedD01D02);
        tasks.register(tasks::seed_d04::SeedD04);
        tasks.register(tasks::outbox_sweep::OutboxSweep);
        tasks.register(tasks::auth_email_sweep::AuthEmailSweep);
        tasks.register(tasks::email_notification_sweep::EmailNotificationSweep);
        tasks.register(tasks::purge_history::PurgeHistory);
        tasks.register(tasks::session_cleanup::SessionCleanup);
        tasks.register(tasks::submission_file_cleanup::SubmissionFileCleanup);
        tasks.register(tasks::avatar_cleanup::AvatarCleanup);
        tasks.register(tasks::event_banner_cleanup::EventBannerCleanup);
        tasks.register(tasks::event_photo_cleanup::EventPhotoCleanup);
        tasks.register(tasks::sponsor_logo_cleanup::SponsorLogoCleanup);
        tasks.register(tasks::ops_report::OpsReport);
    }
    async fn truncate(ctx: &AppContext) -> Result<()> {
        // FK order (child before parent, design 6.13, 15.5):
        // 1. speaker_submission_files references speaker_submissions and users
        // 2. attendee_applications references event_participations and users
        // 3. speaker_submissions references event_participations and users
        // 4. email_notifications references events, users, outbox_events
        // 5. outbox_events referenced by email_notifications
        // 6. notification_preferences references users (ON DELETE CASCADE)
        // 7. event_participations references events and users
        // 8. events references users (speaker_id, created_by)
        // 9. speaker_profiles references speaker_applications and users
        // 10. speaker_applications references users
        // 11. user_avatars, account_verification_audits, admin_audit_logs,
        //     email_ownership_policy_audits, and email_ownership_policies reference users (ON DELETE RESTRICT)
        // 12. users is the root parent
        // Truncate Wave 5 tables only when present so historical migration parity tests work.
        async fn truncate_if_exists<E: sea_orm::EntityTrait>(
            db: &sea_orm::DatabaseConnection,
            table_name: &str,
            entity: E,
        ) -> Result<()> {
            let exists = db
                .query_one_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "SELECT to_regclass($1) IS NOT NULL AS exists",
                    [table_name.into()],
                ))
                .await?
                .is_some_and(|row| row.try_get::<bool>("", "exists").unwrap_or(false));
            if exists {
                truncate_table(db, entity).await?;
            }
            Ok(())
        }

        // Community contribution tables (ADR-057), child first. The eight seed rules
        // (`created_by IS NULL`) and the ledger state row stay; the counters go back to 0/0.
        let contributions_exist = ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT to_regclass('contribution_entries') IS NOT NULL AS exists",
            ))
            .await?
            .is_some_and(|row| row.try_get::<bool>("", "exists").unwrap_or(false));
        if contributions_exist {
            ctx.db
                .execute_unprepared(
                    "DELETE FROM contribution_evidence;
                     DELETE FROM contribution_entries;
                     DELETE FROM contribution_reconcile_queue;
                     DELETE FROM contribution_rules WHERE created_by IS NOT NULL;
                     DELETE FROM contribution_operations;
                     DELETE FROM contribution_backfill_runs;
                     DELETE FROM member_leaderboard_settings;
                     DELETE FROM admin_capability_grants;
                     UPDATE contribution_ledger_state
                        SET revision = 0, public_revision = 0, updated_at = now()
                      WHERE id = 1;",
                )
                .await?;
        }
        truncate_if_exists(
            &ctx.db,
            "resource_access_counters",
            crate::models::_entities::resource_access_counters::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "community_resource_reports",
            crate::models::_entities::community_resource_reports::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "community_resources",
            crate::models::_entities::community_resources::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "user_ui_hint_dismissals",
            crate::models::_entities::user_ui_hint_dismissals::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "user_event_recaps",
            crate::models::_entities::user_event_recaps::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_presence",
            crate::models::_entities::event_presence::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_venue_maps",
            crate::models::_entities::event_venue_maps::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_reactions",
            crate::models::_entities::event_reactions::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "user_badges",
            crate::models::_entities::user_badges::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_question_upvotes",
            crate::models::_entities::event_question_upvotes::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_questions",
            crate::models::_entities::event_questions::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "speaker_submission_co_speakers",
            crate::models::_entities::speaker_submission_co_speakers::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "community_topic_speaker_interests",
            crate::models::_entities::community_topic_speaker_interests::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "community_topic_votes",
            crate::models::_entities::community_topic_votes::Entity,
        )
        .await?;

        truncate_table(&ctx.db, http_rate_limits::Entity).await?;
        truncate_table(&ctx.db, backup_runs::Entity).await?;
        truncate_table(&ctx.db, event_certificates::Entity).await?;
        truncate_table(&ctx.db, speaker_session_feedbacks::Entity).await?;
        truncate_table(&ctx.db, event_feedbacks::Entity).await?;
        truncate_if_exists(
            &ctx.db,
            "event_poll_vote_selections",
            crate::models::_entities::event_poll_vote_selections::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_poll_vote_submissions",
            crate::models::_entities::event_poll_vote_submissions::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_poll_options",
            crate::models::_entities::event_poll_options::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_polls",
            crate::models::_entities::event_polls::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_lucky_draw_winners",
            crate::models::_entities::event_lucky_draw_winners::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_lucky_draw_prizes",
            crate::models::_entities::event_lucky_draw_prizes::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_attributions",
            crate::models::_entities::event_attributions::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "referral_codes",
            crate::models::_entities::referral_codes::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "chatops_deliveries",
            crate::models::_entities::chatops_deliveries::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "chatops_endpoints",
            crate::models::_entities::chatops_endpoints::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_volunteer_assignments",
            crate::models::_entities::event_volunteer_assignments::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_volunteer_roles",
            crate::models::_entities::event_volunteer_roles::Entity,
        )
        .await?;
        truncate_table(&ctx.db, event_check_ins::Entity).await?;
        truncate_table(&ctx.db, event_tickets::Entity).await?;
        truncate_table(&ctx.db, attendee_application_answers::Entity).await?;
        truncate_table(&ctx.db, event_agenda_items::Entity).await?;
        truncate_table(&ctx.db, speaker_submission_files::Entity).await?;
        truncate_table(&ctx.db, attendee_applications::Entity).await?;
        truncate_table(&ctx.db, speaker_submissions::Entity).await?;
        truncate_table(&ctx.db, event_announcements::Entity).await?;
        truncate_table(&ctx.db, email_delivery_events::Entity).await?;
        truncate_table(&ctx.db, user_notifications::Entity).await?;
        truncate_table(&ctx.db, email_notifications::Entity).await?;
        truncate_table(&ctx.db, outbox_events::Entity).await?;
        truncate_table(&ctx.db, notification_preferences::Entity).await?;
        truncate_table(&ctx.db, event_staff_assignments::Entity).await?;
        truncate_table(&ctx.db, event_intake_questions::Entity).await?;
        truncate_if_exists(
            &ctx.db,
            "event_participation_restrictions",
            event_participation_restrictions::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_directory_opt_ins",
            crate::models::_entities::event_directory_opt_ins::Entity,
        )
        .await?;
        truncate_table(&ctx.db, event_participations::Entity).await?;
        truncate_if_exists(
            &ctx.db,
            "event_photo_takedown_requests",
            crate::models::_entities::event_photo_takedown_requests::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_photo_albums",
            crate::models::_entities::event_photo_albums::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_photos",
            crate::models::_entities::event_photos::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_prep_tasks",
            crate::models::_entities::event_prep_tasks::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_prep_template_items",
            crate::models::_entities::event_prep_template_items::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_prep_templates",
            crate::models::_entities::event_prep_templates::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_lab_checklist_progress",
            crate::models::_entities::event_lab_checklist_progress::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_lab_checklist_items",
            crate::models::_entities::event_lab_checklist_items::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "lab_checklist_template_items",
            crate::models::_entities::lab_checklist_template_items::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "lab_checklist_templates",
            crate::models::_entities::lab_checklist_templates::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_sponsors",
            crate::models::_entities::event_sponsors::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "sponsor_logos",
            crate::models::_entities::sponsor_logos::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "sponsors",
            crate::models::_entities::sponsors::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_kiosk_configs",
            crate::models::_entities::event_kiosk_configs::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "user_step_up_proofs",
            crate::models::_entities::user_step_up_proofs::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "oauth_transactions",
            crate::models::_entities::oauth_transactions::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "account_session_group_members",
            crate::models::_entities::account_session_group_members::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "account_session_groups",
            crate::models::_entities::account_session_groups::Entity,
        )
        .await?;
        truncate_if_exists(&ctx.db, "user_sessions", user_sessions::Entity).await?;
        truncate_table(&ctx.db, event_banners::Entity).await?;
        truncate_table(&ctx.db, events::Entity).await?;
        if ctx
            .db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT 1 FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'community_topic_requests' AND column_name = 'merged_into_topic_id'",
            ))
            .await?
            .is_some()
        {
            ctx.db
                .execute_unprepared(
                    "UPDATE community_topic_requests SET merged_into_topic_id = NULL, merged_at = NULL WHERE merged_into_topic_id IS NOT NULL",
                )
                .await?;
        }
        truncate_if_exists(
            &ctx.db,
            "community_topic_requests",
            crate::models::_entities::community_topic_requests::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "event_series",
            crate::models::_entities::event_series::Entity,
        )
        .await?;
        truncate_table(&ctx.db, speaker_profiles::Entity).await?;
        truncate_table(&ctx.db, speaker_applications::Entity).await?;
        truncate_if_exists(
            &ctx.db,
            "user_calendar_feeds",
            crate::models::_entities::user_calendar_feeds::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "webauthn_challenges",
            crate::models::_entities::webauthn_challenges::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "user_passkeys",
            crate::models::_entities::user_passkeys::Entity,
        )
        .await?;
        truncate_if_exists(
            &ctx.db,
            "user_oauth_identities",
            crate::models::_entities::user_oauth_identities::Entity,
        )
        .await?;
        truncate_table(&ctx.db, email_suppressions::Entity).await?;
        truncate_table(&ctx.db, user_avatars::Entity).await?;
        truncate_table(&ctx.db, admin_audit_logs::Entity).await?;
        truncate_table(&ctx.db, account_verification_audits::Entity).await?;
        truncate_table(&ctx.db, email_ownership_policy_audits::Entity).await?;
        truncate_table(&ctx.db, email_ownership_policies::Entity).await?;
        truncate_if_exists(
            &ctx.db,
            "system_feature_flags",
            crate::models::_entities::system_feature_flags::Entity,
        )
        .await?;
        truncate_table(&ctx.db, user_recovery_codes::Entity).await?;
        truncate_table(&ctx.db, user_totp_credentials::Entity).await?;
        truncate_if_exists(
            &ctx.db,
            "account_session_audit_logs",
            crate::models::_entities::account_session_audit_logs::Entity,
        )
        .await?;
        truncate_table(&ctx.db, users::Entity).await?;
        crate::models::smtp_rate_limits::Model::reset_singleton(&ctx.db, 1.0).await?;
        Ok(())
    }
    async fn seed(ctx: &AppContext, base: &Path) -> Result<()> {
        db::seed::<users::ActiveModel>(&ctx.db, &base.join("users.yaml").display().to_string())
            .await?;
        Ok(())
    }
}

async fn api_not_found() -> Result<axum::response::Response> {
    Err(crate::errors::AppError::NotFound.into())
}

fn api_fallback_routes() -> loco_rs::controller::Routes {
    loco_rs::controller::Routes::new()
        .add("/api", axum::routing::any(api_not_found))
        .add("/api/{*rest}", axum::routing::any(api_not_found))
}

mod test_db_template {
    use std::collections::HashSet;
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::time::{Duration, Instant};

    use loco_rs::{db, Error, Result};
    use migration::{Migrator, MigratorTrait};
    use sea_orm::{ConnectOptions, ConnectionTrait, Database, DbBackend, Statement};
    use tokio::sync::Mutex;

    static READY_TEMPLATES: Mutex<Option<HashSet<String>>> = Mutex::const_new(None);

    fn is_ident_byte(b: u8) -> bool {
        b.is_ascii_alphanumeric() || b == b'_'
    }

    fn is_safe_test_db_name(name: &str) -> bool {
        !name.is_empty() && name.contains("test") && name.bytes().all(is_ident_byte)
    }

    fn replace_db_in_uri(uri: &str, new_db: &str) -> Result<String> {
        let (base, query) = match uri.split_once('?') {
            Some((b, q)) => (b, Some(q)),
            None => (uri, None),
        };
        let Some((prefix, _)) = base.rsplit_once('/') else {
            return Err(Error::string("invalid Postgres URI: missing path"));
        };
        let rebuilt = match query {
            Some(q) => format!("{prefix}/{new_db}?{q}"),
            None => format!("{prefix}/{new_db}"),
        };
        Ok(rebuilt)
    }

    async fn connect_single(uri: &str) -> Result<sea_orm::DatabaseConnection> {
        let mut opt = ConnectOptions::new(uri);
        opt.max_connections(1)
            .min_connections(1)
            .connect_timeout(Duration::from_secs(30))
            .acquire_timeout(Duration::from_secs(60))
            .sqlx_logging(false);
        Ok(Database::connect(opt).await?)
    }

    fn record_metric(kind: &str, db_name: &str, elapsed: Duration) {
        let Ok(path) = std::env::var("TEST_DB_METRICS_FILE") else {
            return;
        };
        if path.trim().is_empty() {
            return;
        }
        let mut opts = OpenOptions::new();
        opts.create(true).append(true);
        if let Ok(mut file) = opts.open(path) {
            let _ = writeln!(file, "{kind}\t{db_name}\t{}", elapsed.as_micros());
        }
    }

    async fn wait_zero_backends(
        admin_db: &sea_orm::DatabaseConnection,
        db_name: &str,
    ) -> Result<()> {
        let terminate_sql = format!(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
             WHERE datname = '{db_name}' AND pid <> pg_backend_pid()"
        );
        admin_db.execute_unprepared(&terminate_sql).await?;
        let count_sql = format!(
            "SELECT count(*)::bigint AS cnt FROM pg_stat_activity \
             WHERE datname = '{db_name}' AND pid <> pg_backend_pid()"
        );
        for _ in 0..50 {
            let stmt = Statement::from_string(DbBackend::Postgres, count_sql.clone());
            let row = admin_db.query_one_raw(stmt).await?;
            let active = match row {
                Some(r) => r.try_get::<i64>("", "cnt").unwrap_or(0),
                None => 0,
            };
            if active == 0 {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }

    pub(super) async fn recreate_test_db(db_uri: &str) -> Result<()> {
        let db_name = db::extract_db_name(db_uri)?.to_string();
        if !is_safe_test_db_name(&db_name) {
            return Err(Error::string(&format!(
                "refusing template recreate for unsafe database name '{db_name}'"
            )));
        }
        let tpl_name = format!("{db_name}_tpl");
        let admin_uri = replace_db_in_uri(db_uri, "postgres")?;
        let tpl_uri = replace_db_in_uri(db_uri, &tpl_name)?;

        let mut guard = READY_TEMPLATES.lock().await;
        let ready = guard.get_or_insert_with(HashSet::new);
        let admin_db = connect_single(&admin_uri).await?;

        if !ready.contains(&tpl_uri) {
            let init_start = Instant::now();
            let drop_tpl = format!("DROP DATABASE IF EXISTS \"{tpl_name}\" WITH (FORCE);");
            let create_tpl = format!("CREATE DATABASE \"{tpl_name}\";");
            admin_db.execute_unprepared(&drop_tpl).await?;
            admin_db.execute_unprepared(&create_tpl).await?;

            let tpl_db = connect_single(&tpl_uri).await?;
            Migrator::up(&tpl_db, None).await?;
            tpl_db.execute_unprepared("ANALYZE;").await?;
            tpl_db.close().await?;

            wait_zero_backends(&admin_db, &tpl_name).await?;
            record_metric("template_init", &tpl_name, init_start.elapsed());
            ready.insert(tpl_uri);
        }

        let clone_start = Instant::now();
        let drop_sql = format!("DROP DATABASE IF EXISTS \"{db_name}\" WITH (FORCE);");
        let clone_sql = format!("CREATE DATABASE \"{db_name}\" TEMPLATE \"{tpl_name}\";");
        admin_db.execute_unprepared(&drop_sql).await?;
        admin_db.execute_unprepared(&clone_sql).await?;
        admin_db.close().await?;
        record_metric("template_clone", &db_name, clone_start.elapsed());
        Ok(())
    }
}
