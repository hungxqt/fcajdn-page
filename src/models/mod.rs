pub mod _entities;
pub mod account_verification_audits;
pub mod admin_audit_logs;
pub mod attendee_applications;
pub mod email_notifications;
pub mod email_ownership_policies;
pub mod email_ownership_policy_audits;
pub mod event_banners;
pub mod event_check_ins;
pub mod event_feedbacks;
pub mod event_participations;
pub mod event_tickets;
pub mod events;
pub mod notification_preferences;
pub mod outbox_events;
pub mod speaker_applications;
pub mod speaker_profiles;
pub mod speaker_session_feedbacks;
pub mod speaker_submission_files;
pub mod speaker_submissions;
pub mod user_avatars;
pub mod users;

/// Behavior impls the generated `_entities` of the four tables dropped by the Phase 2 migration
/// still require to compile. No code reads or writes these tables; delete this module together
/// with the regenerated entities (Task 10.D).
mod dropped_table_entities {
    use sea_orm::ActiveModelBehavior;

    use super::_entities::{
        attendee_approval_priority_audits, event_capacity_audits, event_extra_slot_allocations,
        speaker_submission_fallbacks,
    };

    impl ActiveModelBehavior for attendee_approval_priority_audits::ActiveModel {}
    impl ActiveModelBehavior for event_capacity_audits::ActiveModel {}
    impl ActiveModelBehavior for event_extra_slot_allocations::ActiveModel {}
    impl ActiveModelBehavior for speaker_submission_fallbacks::ActiveModel {}
}
