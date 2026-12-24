#![allow(elided_lifetimes_in_paths)]
#![allow(clippy::wildcard_imports)]
pub use sea_orm_migration::prelude::*;

mod m20220101_000001_users;
mod m20261117_000001_add_admin_audit_logs;
mod m20261117_150421_add_event_tickets_and_check_ins;
mod m20261118_000001_add_event_banners;
mod m20261118_140000_add_vietnamese_trgm_search;
mod m20261118_150000_add_etag_to_speaker_submission_files;
mod m20261119_000001_add_email_change_and_account_deactivation;
mod m20261119_000001_speaker_revocation_and_revision_controls;
mod m20261201_000001_extend_users;
mod m20261215_000001_speakers;
mod m20261220_000001_events;
mod m20261225_000001_event_registrations;
mod m20261230_000001_notifications;
mod m20261301_000001_event_participations;
mod m20261302_000001_backfill_speakers;
mod m20261303_000001_transition_user_roles;
mod m20261304_000001_speaker_submission_files;
mod m20261305_000001_contract_legacy_speaker;
mod m20261306_000001_add_participation_user_event_index;
mod m20261401_000001_attendee_applications;
mod m20261402_000001_attendee_notification_types;
mod m20261501_000001_account_verification_and_ownership;
mod m20261502_000001_user_avatars;
mod m20261601_000001_email_ownership_policies;
mod m20261701_000001_waitlist_and_speaker_fallback;
mod m20261702_000001_waitlist_fallback_notification_types;
mod m20261801_000001_speaker_and_event_lifecycle_notifications;
mod m20261802_000001_event_agenda_and_slide_sharing;
mod m20261803_000001_event_reminder_notifications;
mod m20261804_000001_add_event_check_ins_user_index;
mod m20261805_000001_add_post_event_feedback;
mod m20261901_000001_unified_capacity_priority_and_extra_slots;
mod m20261902_000001_extra_slot_and_stalled_alert_notifications;
mod m20261903_000001_add_event_announcements;
mod m20261904_000001_add_user_speaker_profile_fields;
mod m20261905_000001_add_user_totp_mfa;
mod m20261906_000001_add_smtp_rate_limits;
mod m20261907_000001_hard_delete_event_announcements;
mod m20262001_000001_add_event_staff_assignments;
mod m20262002_000001_add_email_suppressions_and_delivery_events;
mod m20262003_000001_add_user_notifications;
mod m20262004_000001_add_backup_runs_and_missing_indexes;
mod m20262005_000001_add_knowledge_hub_and_certificates;
mod m20262006_000001_add_http_rate_limits;
mod m20262007_000001_add_event_intake_questions;

mod m20261120_000001_enable_full_event_removal;
mod m20261120_123145_curated_registration_phase1;
mod m20261121_000001_add_event_agenda_items;
mod m20261121_000001_allow_admin_revocation_tracking;
mod m20261121_000002_allow_revoked_cancel_timestamp;
mod m20261121_000003_preserve_speaker_withdrawal_timestamps;
mod m20261122_141653_curated_registration_phase2_contract;
mod m20261123_121327_add_attendee_revoked_status;
mod m20261123_163915_user_sessions;
mod m20261124_081709_add_wave5_core_features;
mod m20261124_081737_add_wave5_engagement_and_hard_delete;
mod m20261124_235900_add_auth_attempt_correlation;
mod m20261204_150100_event_certificates_dual_role;
mod m20261204_150200_add_event_photo_gallery;
mod m20261204_150300_add_lucky_draw;
mod m20261204_150400_add_rsvp_reconfirmation;
mod m20261204_160100_add_speaker_digest_indexes;
mod m20261204_160200_add_networking_directory;
mod m20261204_160300_add_event_polls;
mod m20261204_160400_add_lab_checklists;
mod m20261204_160500_add_discovery_attribution;
mod m20261205_070100_add_event_prep_checklists;
mod m20261205_070200_add_sponsors_and_event_sponsors;
mod m20261205_070300_add_kiosk_mode_and_badges;
mod m20261205_070400_add_chatops_webhooks;
mod m20261206_060100_add_volunteer_management;
mod m20261206_060200_extend_topic_bank_p4;
mod m20261206_060300_add_community_resource_library;
mod m20261206_060400_extend_user_calendar_feeds;
mod m20261206_070100_add_member_profile_fields;
mod m20261206_070200_community_impact_analytics_indexes;
mod m20261206_070300_user_personalization_preference;
mod m20261216_172918_events_live_engagement_flag;
mod m20261218_061301_add_account_session_groups;
mod m20262101_000001_google_oidc_and_identity;
mod m20262102_000001_unified_reject_and_revoke_lifecycle;
mod m20262103_000001_add_guest_search_check_ins;
mod m20262103_000002_validate_guest_search_check_ins;
mod m20262104_000001_post_event_followup_notifications;
mod m20262105_000001_add_system_feature_flags;
mod m20262106_000001_default_realtime_disabled;

mod m20261221_035136_add_community_contributions;
pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20220101_000001_users::Migration),
            Box::new(m20261201_000001_extend_users::Migration),
            Box::new(m20261215_000001_speakers::Migration),
            Box::new(m20261220_000001_events::Migration),
            Box::new(m20261225_000001_event_registrations::Migration),
            Box::new(m20261230_000001_notifications::Migration),
            Box::new(m20261301_000001_event_participations::Migration),
            Box::new(m20261302_000001_backfill_speakers::Migration),
            Box::new(m20261303_000001_transition_user_roles::Migration),
            Box::new(m20261304_000001_speaker_submission_files::Migration),
            Box::new(m20261305_000001_contract_legacy_speaker::Migration),
            Box::new(m20261306_000001_add_participation_user_event_index::Migration),
            Box::new(m20261401_000001_attendee_applications::Migration),
            Box::new(m20261402_000001_attendee_notification_types::Migration),
            Box::new(m20261501_000001_account_verification_and_ownership::Migration),
            Box::new(m20261502_000001_user_avatars::Migration),
            Box::new(m20261601_000001_email_ownership_policies::Migration),
            Box::new(m20261701_000001_waitlist_and_speaker_fallback::Migration),
            Box::new(m20261702_000001_waitlist_fallback_notification_types::Migration),
            Box::new(m20261117_150421_add_event_tickets_and_check_ins::Migration),
            Box::new(m20261801_000001_speaker_and_event_lifecycle_notifications::Migration),
            Box::new(m20261802_000001_event_agenda_and_slide_sharing::Migration),
            Box::new(m20261803_000001_event_reminder_notifications::Migration),
            Box::new(m20261804_000001_add_event_check_ins_user_index::Migration),
            Box::new(m20261805_000001_add_post_event_feedback::Migration),
            Box::new(m20261901_000001_unified_capacity_priority_and_extra_slots::Migration),
            Box::new(m20261902_000001_extra_slot_and_stalled_alert_notifications::Migration),
            Box::new(m20261117_000001_add_admin_audit_logs::Migration),
            Box::new(m20261118_000001_add_event_banners::Migration),
            Box::new(m20261118_140000_add_vietnamese_trgm_search::Migration),
            Box::new(m20261118_150000_add_etag_to_speaker_submission_files::Migration),
            Box::new(m20261119_000001_add_email_change_and_account_deactivation::Migration),
            Box::new(m20261119_000001_speaker_revocation_and_revision_controls::Migration),
            Box::new(m20261120_000001_enable_full_event_removal::Migration),
            Box::new(m20261120_123145_curated_registration_phase1::Migration),
            Box::new(m20261121_000001_allow_admin_revocation_tracking::Migration),
            Box::new(m20261121_000002_allow_revoked_cancel_timestamp::Migration),
            Box::new(m20261121_000003_preserve_speaker_withdrawal_timestamps::Migration),
            Box::new(m20261121_000001_add_event_agenda_items::Migration),
            Box::new(m20261122_141653_curated_registration_phase2_contract::Migration),
            Box::new(m20261903_000001_add_event_announcements::Migration),
            Box::new(m20261904_000001_add_user_speaker_profile_fields::Migration),
            Box::new(m20261905_000001_add_user_totp_mfa::Migration),
            Box::new(m20261906_000001_add_smtp_rate_limits::Migration),
            Box::new(m20261907_000001_hard_delete_event_announcements::Migration),
            Box::new(m20262001_000001_add_event_staff_assignments::Migration),
            Box::new(m20262002_000001_add_email_suppressions_and_delivery_events::Migration),
            Box::new(m20262003_000001_add_user_notifications::Migration),
            Box::new(m20262004_000001_add_backup_runs_and_missing_indexes::Migration),
            Box::new(m20262005_000001_add_knowledge_hub_and_certificates::Migration),
            Box::new(m20262006_000001_add_http_rate_limits::Migration),
            Box::new(m20262007_000001_add_event_intake_questions::Migration),
            Box::new(m20261123_121327_add_attendee_revoked_status::Migration),
            Box::new(m20261123_163915_user_sessions::Migration),
            Box::new(m20261124_081709_add_wave5_core_features::Migration),
            Box::new(m20261124_081737_add_wave5_engagement_and_hard_delete::Migration),
            Box::new(m20261124_235900_add_auth_attempt_correlation::Migration),
            Box::new(m20262101_000001_google_oidc_and_identity::Migration),
            Box::new(m20262102_000001_unified_reject_and_revoke_lifecycle::Migration),
            Box::new(m20262103_000001_add_guest_search_check_ins::Migration),
            Box::new(m20262103_000002_validate_guest_search_check_ins::Migration),
            Box::new(m20262104_000001_post_event_followup_notifications::Migration),
            Box::new(m20261204_150100_event_certificates_dual_role::Migration),
            Box::new(m20261204_150200_add_event_photo_gallery::Migration),
            Box::new(m20261204_150300_add_lucky_draw::Migration),
            Box::new(m20261204_150400_add_rsvp_reconfirmation::Migration),
            Box::new(m20261204_160100_add_speaker_digest_indexes::Migration),
            Box::new(m20261204_160200_add_networking_directory::Migration),
            Box::new(m20261204_160300_add_event_polls::Migration),
            Box::new(m20261204_160400_add_lab_checklists::Migration),
            Box::new(m20261204_160500_add_discovery_attribution::Migration),
            Box::new(m20261205_070100_add_event_prep_checklists::Migration),
            Box::new(m20261205_070200_add_sponsors_and_event_sponsors::Migration),
            Box::new(m20261205_070300_add_kiosk_mode_and_badges::Migration),
            Box::new(m20261205_070400_add_chatops_webhooks::Migration),
            Box::new(m20261206_060100_add_volunteer_management::Migration),
            Box::new(m20261206_060200_extend_topic_bank_p4::Migration),
            Box::new(m20261206_060300_add_community_resource_library::Migration),
            Box::new(m20261206_060400_extend_user_calendar_feeds::Migration),
            Box::new(m20261206_070100_add_member_profile_fields::Migration),
            Box::new(m20261206_070200_community_impact_analytics_indexes::Migration),
            Box::new(m20261206_070300_user_personalization_preference::Migration),
            Box::new(m20262105_000001_add_system_feature_flags::Migration),
            Box::new(m20262106_000001_default_realtime_disabled::Migration),
            Box::new(m20261216_172918_events_live_engagement_flag::Migration),
            Box::new(m20261218_061301_add_account_session_groups::Migration),
            Box::new(m20261221_035136_add_community_contributions::Migration),
            // inject-above (do not remove this comment)
        ]
    }
}
