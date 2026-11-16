-- Fixture FX-V12: canonical v1.2 schema dataset loaded after Migrator::up(db, Some(6))
-- Covers admin, approved speakers (with/without profile, unassigned, attendee-collision),
-- pending/rejected speaker applicants, active/suspended attendees, published/completed/draft events,
-- active/cancelled registrations, notification preferences, outbox events, and email notifications.

INSERT INTO users (
    id, pid, email, password, api_key, name,
    email_verified_at, role, status, status_reason, status_changed_at, status_changed_by,
    token_version, failed_login_attempts, email_verification_generation, password_reset_generation,
    created_at, updated_at
) VALUES
    (1, '00000000-0000-4000-8000-000000000001', 'admin@fx.test', 'hash_admin', 'api_admin_1', 'FX Admin',
     '2026-08-01T00:00:00Z', 'admin', 'active', NULL, NULL, NULL, 2, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z'),
    (2, '00000000-0000-4000-8000-000000000002', 'speaker_sa@fx.test', 'hash_sa', 'api_sa_2', 'Speaker SA',
     '2026-08-01T00:00:00Z', 'speaker', 'active', NULL, NULL, NULL, 1, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z'),
    (3, '00000000-0000-4000-8000-000000000003', 'speaker_sb@fx.test', 'hash_sb', 'api_sb_3', 'Speaker SB',
     '2026-08-01T00:00:00Z', 'speaker', 'active', NULL, NULL, NULL, 5, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z'),
    (4, '00000000-0000-4000-8000-000000000004', 'speaker_sc@fx.test', 'hash_sc', 'api_sc_4', 'Speaker SC',
     '2026-08-01T00:00:00Z', 'speaker', 'active', NULL, NULL, NULL, 1, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z'),
    (5, '00000000-0000-4000-8000-000000000005', 'speaker_sd@fx.test', 'hash_sd', 'api_sd_5', 'Speaker SD',
     '2026-08-01T00:00:00Z', 'speaker', 'active', NULL, NULL, NULL, 1, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z'),
    (6, '00000000-0000-4000-8000-000000000006', 'applicant_pending@fx.test', 'hash_ap', 'api_ap_6', 'Applicant Pending',
     '2026-08-01T00:00:00Z', 'user', 'active', NULL, NULL, NULL, 3, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z'),
    (7, '00000000-0000-4000-8000-000000000007', 'applicant_rejected@fx.test', 'hash_ar', 'api_ar_7', 'Applicant Rejected',
     '2026-08-01T00:00:00Z', 'user', 'active', NULL, NULL, NULL, 1, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z'),
    (8, '00000000-0000-4000-8000-000000000008', 'attendee_a@fx.test', 'hash_aa', 'api_aa_8', 'Attendee A',
     '2026-08-01T00:00:00Z', 'user', 'active', NULL, NULL, NULL, 4, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z'),
    (9, '00000000-0000-4000-8000-000000000009', 'attendee_b@fx.test', 'hash_ab', 'api_ab_9', 'Attendee B',
     '2026-08-01T00:00:00Z', 'user', 'suspended', 'Policy hold', '2026-08-15T00:00:00Z', 1, 1, 0, 0, 0, '2026-08-01T00:00:00Z', '2026-08-15T00:00:00Z');
SELECT setval('users_id_seq', 9, true);

INSERT INTO speaker_applications (
    id, pid, user_id, headline, bio, expertise, links, motivation,
    status, reviewed_by, reviewed_at, review_note, created_at, updated_at
) VALUES
    (1, '10000000-0000-4000-8000-000000000001', 2, 'Systems Architect', 'Speaker SA detailed biography covering systems architecture and Postgres migrations.', ARRAY['rust','postgres'], '["https://example.test/sa"]'::jsonb, 'Share migration patterns',
     'approved', 1, '2026-08-02T10:00:00Z', 'Approved SA', '2026-08-02T00:00:00Z', '2026-08-02T10:00:00Z'),
    (2, '10000000-0000-4000-8000-000000000002', 3, 'Backend Engineer', 'Speaker SB detailed biography covering backend engineering and Loco worker systems.', ARRAY['loco'], '[]'::jsonb, 'Talk about Loco',
     'approved', 1, '2026-08-03T10:00:00Z', 'Approved SB', '2026-08-03T00:00:00Z', '2026-08-03T10:00:00Z'),
    (3, '10000000-0000-4000-8000-000000000003', 4, 'Security Lead', 'Speaker SC detailed biography covering application security and threat modeling.', ARRAY['security'], '[]'::jsonb, 'Security talk',
     'approved', 1, '2026-08-04T10:00:00Z', 'Approved SC', '2026-08-04T00:00:00Z', '2026-08-04T10:00:00Z'),
    (4, '10000000-0000-4000-8000-000000000004', 5, 'Cloud Engineer', 'Speaker SD detailed biography covering cloud operations and reliable deployments.', ARRAY['cloud'], '[]'::jsonb, 'Cloud ops talk',
     'approved', 1, '2026-08-05T10:00:00Z', 'Approved SD', '2026-08-05T00:00:00Z', '2026-08-05T10:00:00Z'),
    (5, '10000000-0000-4000-8000-000000000005', 6, 'Frontend Lead', 'Frontend Lead detailed biography covering React UI state and client performance.', ARRAY['react'], '[]'::jsonb, 'UI talk',
     'pending', NULL, NULL, NULL, '2026-08-06T00:00:00Z', '2026-08-06T00:00:00Z'),
    (6, '10000000-0000-4000-8000-000000000006', 7, 'QA Engineer', 'QA Engineer detailed biography covering automated integration and regression suites.', ARRAY['testing'], '[]'::jsonb, 'Test talk',
     'rejected', 1, '2026-08-07T10:00:00Z', 'Needs outline', '2026-08-07T00:00:00Z', '2026-08-07T10:00:00Z');
SELECT setval('speaker_applications_id_seq', 6, true);

INSERT INTO speaker_profiles (
    id, user_id, headline, bio, expertise, links, source_application_id, created_at, updated_at
) VALUES
    (1, 2, 'Systems Architect', 'Speaker SA profile biography for M2 backfill.', ARRAY['rust','postgres'], '["https://example.test/sa"]'::jsonb, 1, '2026-08-02T10:05:00Z', '2026-08-02T10:05:00Z'),
    (2, 4, 'Security Lead', 'Speaker SC profile biography.', ARRAY['security'], '[]'::jsonb, 3, '2026-08-04T10:05:00Z', '2026-08-04T10:05:00Z'),
    (3, 5, 'Cloud Engineer', 'Speaker SD profile biography.', ARRAY['cloud'], '[]'::jsonb, 4, '2026-08-05T10:05:00Z', '2026-08-05T10:05:00Z');
SELECT setval('speaker_profiles_id_seq', 3, true);

INSERT INTO events (
    id, pid, title, description, starts_at, ends_at, timezone,
    location_type, venue_name, venue_address, online_url,
    capacity, registered_count, speaker_id, created_by, status,
    published_at, cancelled_at, cancellation_reason, completed_at, created_at, updated_at
) VALUES
    (1, '20000000-0000-4000-8000-000000000001', 'Published Event E1', 'E1 description', '2026-12-10T09:00:00Z', '2026-12-10T11:00:00Z', 'UTC',
     'in_person', 'Hall A', '100 Main St', NULL, 50, 1, 2, 1, 'published',
     '2026-10-01T08:00:00Z', NULL, NULL, NULL, '2026-09-20T00:00:00Z', '2026-10-01T08:00:00Z'),
    (2, '20000000-0000-4000-8000-000000000002', 'Completed Event E2', 'E2 description', '2026-09-10T09:00:00Z', '2026-09-10T11:00:00Z', 'UTC',
     'online', NULL, NULL, 'https://meet.example.test/e2', 40, 1, 3, 1, 'completed',
     '2026-09-01T08:00:00Z', NULL, NULL, '2026-09-11T08:00:00Z', '2026-08-25T00:00:00Z', '2026-09-11T08:00:00Z'),
    (3, '20000000-0000-4000-8000-000000000003', 'Collision Event E3', 'E3 description', '2026-12-15T09:00:00Z', '2026-12-15T11:00:00Z', 'UTC',
     'hybrid', 'Room B', '200 Oak Ave', 'https://meet.example.test/e3', 30, 2, 5, 1, 'published',
     '2026-10-05T08:00:00Z', NULL, NULL, NULL, '2026-09-25T00:00:00Z', '2026-10-05T08:00:00Z'),
    (4, '20000000-0000-4000-8000-000000000004', 'Draft Assigned E4', 'E4 description', '2026-12-20T09:00:00Z', '2026-12-20T11:00:00Z', 'UTC',
     'in_person', 'Hall C', '300 Pine Rd', NULL, 20, 0, 2, 1, 'draft',
     NULL, NULL, NULL, NULL, '2026-10-06T00:00:00Z', '2026-10-06T00:00:00Z'),
    (5, '20000000-0000-4000-8000-000000000005', 'Draft Unassigned E5', 'E5 description', '2026-12-25T09:00:00Z', '2026-12-25T11:00:00Z', 'UTC',
     'online', NULL, NULL, 'https://meet.example.test/e5', 25, 0, NULL, 1, 'draft',
     NULL, NULL, NULL, NULL, '2026-10-07T00:00:00Z', '2026-10-07T00:00:00Z');
SELECT setval('events_id_seq', 5, true);

INSERT INTO event_registrations (
    id, pid, event_id, user_id, status, registered_at, cancelled_at, created_at, updated_at
) VALUES
    (1, '30000000-0000-4000-8000-000000000001', 1, 8, 'registered', '2026-10-02T10:00:00Z', NULL, '2026-10-02T10:00:00Z', '2026-10-02T10:00:00Z'),
    (2, '30000000-0000-4000-8000-000000000002', 2, 8, 'cancelled', '2026-09-02T10:00:00Z', '2026-09-03T12:00:00Z', '2026-09-02T10:00:00Z', '2026-09-03T12:00:00Z'),
    (3, '30000000-0000-4000-8000-000000000003', 2, 9, 'registered', '2026-09-04T10:00:00Z', NULL, '2026-09-04T10:00:00Z', '2026-09-04T10:00:00Z'),
    (4, '30000000-0000-4000-8000-000000000004', 3, 5, 'registered', '2026-10-06T10:00:00Z', NULL, '2026-10-06T10:00:00Z', '2026-10-06T10:00:00Z'),
    (5, '30000000-0000-4000-8000-000000000005', 3, 8, 'registered', '2026-10-06T11:00:00Z', NULL, '2026-10-06T11:00:00Z', '2026-10-06T11:00:00Z');
SELECT setval('event_registrations_id_seq', 5, true);

INSERT INTO notification_preferences (
    id, user_id, notification_type, email_enabled, consented_at, created_at, updated_at
) VALUES
    (1, 8, 'event_published', true, '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z', '2026-08-01T00:00:00Z');
SELECT setval('notification_preferences_id_seq', 1, true);

INSERT INTO outbox_events (
    id, event_type, aggregate_type, aggregate_id, dedupe_key, payload,
    status, attempts, available_at, fanout_upper_bound, fanout_cursor, recipients_created,
    processed_at, created_at, updated_at
) VALUES
    (1, 'event.published', 'event', 1, 'event.published:1', '{"event_id":1}'::jsonb,
     'processed', 1, '2026-10-01T08:00:00Z', 9, 9, 1,
     '2026-10-01T08:01:00Z', '2026-10-01T08:00:00Z', '2026-10-01T08:01:00Z');
SELECT setval('outbox_events_id_seq', 1, true);

INSERT INTO email_notifications (
    id, pid, notification_type, user_id, event_id, outbox_event_id,
    recipient_email, dedupe_key, status, attempts, available_at, sent_at, created_at, updated_at
) VALUES
    (1, '40000000-0000-4000-8000-000000000001', 'event_published', 8, 1, 1,
     'attendee_a@fx.test', 'event_published:1:8', 'sent', 1, '2026-10-01T08:00:00Z',
     '2026-10-01T08:01:05Z', '2026-10-01T08:00:00Z', '2026-10-01T08:01:05Z');
SELECT setval('email_notifications_id_seq', 1, true);
