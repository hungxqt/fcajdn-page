-- Idempotent seed for WS-C k6 load tests (reads, contended registration, publish fan-out).
-- Intended ONLY for local/staging benchmarks via `deploy/loadtest/run.sh`; run as `app_owner`.

BEGIN;

-- Refuse to run if a seeded address already belongs to an account the seed did not create:
-- the upserts below would otherwise promote that account (keeping its password) to admin/speaker.
DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM users
     WHERE (email LIKE 'loaduser%@loadtest.local'
            OR email IN ('load-speaker@loadtest.local', 'load-admin@loadtest.local', 'load-admin2@loadtest.local'))
       AND pid::text NOT LIKE '00000000-0000-4000-8%'
  ) THEN
    RAISE EXCEPTION 'loadtest seed: a seeded address belongs to a non-loadtest account; refusing';
  END IF;
END $$;

-- Clean up prior load-test sessions and events and their dependent rows (FK-safe order).
DELETE FROM user_sessions
 WHERE user_id IN (
   SELECT id FROM users
    WHERE email LIKE 'loaduser%@loadtest.local'
       OR email IN ('load-speaker@loadtest.local', 'load-admin@loadtest.local', 'load-admin2@loadtest.local')
 );

DELETE FROM email_notifications
 WHERE event_id IN (
   SELECT id FROM events
    WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid
       OR pid = '00000000-0000-4000-9000-000000000002'::uuid
       OR pid = '00000000-0000-4000-9000-000000000003'::uuid
       OR pid = '00000000-0000-4000-9000-000000000004'::uuid
       OR pid = '00000000-0000-4000-9000-000000000005'::uuid
       OR pid::text LIKE '00000000-0000-4000-9100-%'
 );

DELETE FROM outbox_events
 WHERE (aggregate_type = 'event'
   AND aggregate_id IN (
     SELECT id FROM events
      WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid
         OR pid = '00000000-0000-4000-9000-000000000002'::uuid
         OR pid = '00000000-0000-4000-9000-000000000003'::uuid
         OR pid = '00000000-0000-4000-9000-000000000004'::uuid
         OR pid = '00000000-0000-4000-9000-000000000005'::uuid
         OR pid::text LIKE '00000000-0000-4000-9100-%'
   ))
   OR (aggregate_type = 'attendee_application'
   AND aggregate_id IN (
     SELECT aa.id
       FROM attendee_applications aa
       JOIN event_participations ep ON ep.id = aa.participation_id
       JOIN events e ON e.id = ep.event_id
      WHERE e.pid = '00000000-0000-4000-9000-000000000001'::uuid
         OR e.pid = '00000000-0000-4000-9000-000000000005'::uuid
   ));

DELETE FROM attendee_applications
 WHERE participation_id IN (
   SELECT ep.id
     FROM event_participations ep
     JOIN events e ON e.id = ep.event_id
    WHERE e.pid = '00000000-0000-4000-9000-000000000001'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000002'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000003'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000004'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000005'::uuid
       OR e.pid::text LIKE '00000000-0000-4000-9100-%'
 );

DELETE FROM speaker_submission_files
 WHERE submission_id IN (
   SELECT ss.id
     FROM speaker_submissions ss
     JOIN event_participations ep ON ep.id = ss.participation_id
     JOIN events e ON e.id = ep.event_id
    WHERE e.pid = '00000000-0000-4000-9000-000000000001'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000002'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000003'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000004'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000005'::uuid
       OR e.pid::text LIKE '00000000-0000-4000-9100-%'
 );

DELETE FROM speaker_submissions
 WHERE participation_id IN (
   SELECT ep.id
     FROM event_participations ep
     JOIN events e ON e.id = ep.event_id
    WHERE e.pid = '00000000-0000-4000-9000-000000000001'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000002'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000003'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000004'::uuid
       OR e.pid = '00000000-0000-4000-9000-000000000005'::uuid
       OR e.pid::text LIKE '00000000-0000-4000-9100-%'
 );

DELETE FROM event_participations
 WHERE event_id IN (
   SELECT id FROM events
    WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid
       OR pid = '00000000-0000-4000-9000-000000000002'::uuid
       OR pid = '00000000-0000-4000-9000-000000000003'::uuid
       OR pid = '00000000-0000-4000-9000-000000000004'::uuid
       OR pid = '00000000-0000-4000-9000-000000000005'::uuid
       OR pid::text LIKE '00000000-0000-4000-9100-%'
 );

DELETE FROM events
 WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid
    OR pid = '00000000-0000-4000-9000-000000000002'::uuid
    OR pid = '00000000-0000-4000-9000-000000000003'::uuid
    OR pid = '00000000-0000-4000-9000-000000000004'::uuid
    OR pid = '00000000-0000-4000-9000-000000000005'::uuid
    OR pid::text LIKE '00000000-0000-4000-9100-%';

-- 1. Load-test speaker user (regular 'user' role in v1.3; speaker status is per-event)
INSERT INTO users (
  pid, email, password, api_key, name, role, status,
  email_verified_at, account_verification_method, email_ownership_verified_at,
  token_version, failed_login_attempts,
  email_verification_generation, password_reset_generation,
  created_at, updated_at
)
VALUES (
  '00000000-0000-4000-8100-000000000001'::uuid,
  'load-speaker@loadtest.local',
  '$argon2id$v=19$m=19456,t=2,p=1$aaaaaaaaaaaaaaaaaaaaaa$bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',
  'loadtest-api-key-speaker',
  'Load Test Speaker',
  'user',
  'active',
  now(),
  'email_link',
  now(),
  0,
  0,
  0,
  0,
  now(),
  now()
)
ON CONFLICT (email) DO UPDATE
  SET role = 'user',
      status = 'active',
      email_verified_at = COALESCE(users.email_verified_at, now()),
      account_verification_method = COALESCE(users.account_verification_method, 'email_link'),
      email_ownership_verified_at = COALESCE(users.email_ownership_verified_at, COALESCE(users.email_verified_at, now())),
      token_version = 0,
      updated_at = now();

-- 2. Load-test admins (2 distinct admins for multi-admin approval contention V55)
INSERT INTO users (
  pid, email, password, api_key, name, role, status,
  email_verified_at, account_verification_method, email_ownership_verified_at,
  token_version, failed_login_attempts,
  email_verification_generation, password_reset_generation,
  created_at, updated_at
)
VALUES (
  '00000000-0000-4000-8200-000000000001'::uuid,
  'load-admin@loadtest.local',
  '$argon2id$v=19$m=19456,t=2,p=1$aaaaaaaaaaaaaaaaaaaaaa$bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',
  'loadtest-api-key-admin',
  'Load Test Admin',
  'admin',
  'active',
  now(),
  'email_link',
  now(),
  0,
  0,
  0,
  0,
  now(),
  now()
), (
  '00000000-0000-4000-8200-000000000002'::uuid,
  'load-admin2@loadtest.local',
  '$argon2id$v=19$m=19456,t=2,p=1$aaaaaaaaaaaaaaaaaaaaaa$bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',
  'loadtest-api-key-admin2',
  'Load Test Admin 2',
  'admin',
  'active',
  now(),
  'email_link',
  now(),
  0,
  0,
  0,
  0,
  now(),
  now()
)
ON CONFLICT (email) DO UPDATE
  SET role = 'admin',
      status = 'active',
      email_verified_at = COALESCE(users.email_verified_at, now()),
      account_verification_method = COALESCE(users.account_verification_method, 'email_link'),
      email_ownership_verified_at = COALESCE(users.email_ownership_verified_at, COALESCE(users.email_verified_at, now())),
      token_version = 0,
      updated_at = now();

-- 3. 60 active verified users (with email ownership proof per v1.5 Q63) opted in for `event_published` fan-out
INSERT INTO users (
  pid, email, password, api_key, name, role, status,
  email_verified_at, account_verification_method, email_ownership_verified_at,
  token_version, failed_login_attempts,
  email_verification_generation, password_reset_generation,
  created_at, updated_at
)
SELECT
  ('00000000-0000-4000-8000-' || lpad(i::text, 12, '0'))::uuid,
  'loaduser' || lpad(i::text, 2, '0') || '@loadtest.local',
  '$argon2id$v=19$m=19456,t=2,p=1$aaaaaaaaaaaaaaaaaaaaaa$bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',
  'loadtest-api-key-user-' || lpad(i::text, 2, '0'),
  'Load User ' || i::text,
  'user',
  'active',
  now(),
  'email_link',
  now(),
  0,
  0,
  0,
  0,
  now(),
  now()
FROM generate_series(1, 60) AS s(i)
ON CONFLICT (email) DO UPDATE
  SET status = 'active',
      email_verified_at = COALESCE(users.email_verified_at, now()),
      account_verification_method = COALESCE(users.account_verification_method, 'email_link'),
      email_ownership_verified_at = COALESCE(users.email_ownership_verified_at, COALESCE(users.email_verified_at, now())),
      token_version = 0,
      updated_at = now();

-- Record v1.5 account_verified + ownership_established audits for design 19.6 parity.
INSERT INTO account_verification_audits (
  pid, target_user_id, event_kind, actor_user_id, method, source, verified_at, reason, created_at
)
SELECT
  gen_random_uuid(),
  u.id,
  k.event_kind,
  NULL,
  'email_link',
  'verify_email',
  CASE
    WHEN k.event_kind = 'account_verified' THEN u.email_verified_at
    ELSE u.email_ownership_verified_at
  END,
  NULL,
  now()
FROM users u
CROSS JOIN (VALUES ('account_verified'), ('ownership_established')) AS k(event_kind)
WHERE (u.email IN ('load-speaker@loadtest.local', 'load-admin@loadtest.local', 'load-admin2@loadtest.local')
       OR u.email LIKE 'loaduser%@loadtest.local')
  AND u.account_verification_method = 'email_link'
  AND u.email_verified_at IS NOT NULL
  AND u.email_ownership_verified_at IS NOT NULL
  -- The table has no unique key on (target_user_id, event_kind): `account_verified` is unique per
  -- user through a partial index and `ownership_established` may repeat, so guard the re-run here.
  AND NOT EXISTS (
    SELECT 1 FROM account_verification_audits a
    WHERE a.target_user_id = u.id AND a.event_kind = k.event_kind
  );

INSERT INTO notification_preferences (
  user_id, notification_type, email_enabled, consented_at, created_at, updated_at
)
SELECT
  u.id,
  'event_published',
  true,
  now(),
  now(),
  now()
FROM users u
WHERE u.email LIKE 'loaduser%@loadtest.local'
ON CONFLICT (user_id, notification_type) DO UPDATE
  SET email_enabled = true,
      consented_at = COALESCE(notification_preferences.consented_at, now()),
      updated_at = now();

-- 4. 20 published future events for the read-mix benchmark (each with 1 approved speaker submission)
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, venue_capacity_limit,
  speaker_applications_enabled, approved_speaker_count,
  speaker_id, created_by, status, published_at, created_at, updated_at
)
SELECT
  ('00000000-0000-4000-9100-' || lpad(i::text, 12, '0'))::uuid,
  'Benchmark Talk #' || i::text || ': Scaling Postgres & Rust',
  'Detailed load-test event description for concurrent public read benchmarking across list, detail, and program endpoints.',
  now() + ((7 + i)::text || ' days')::interval,
  now() + ((7 + i)::text || ' days')::interval + interval '2 hours',
  'Asia/Ho_Chi_Minh',
  'in_person',
  'Hall ' || i::text,
  '123 Benchmark Street, Da Nang',
  NULL,
  500,
  0,
  now() + ((7 + i)::text || ' days')::interval,
  500,
  true,
  1,
  NULL,
  adm.id,
  'published',
  now() - interval '1 hour',
  now(),
  now()
FROM generate_series(1, 20) AS s(i)
CROSS JOIN (SELECT id FROM users WHERE pid = '00000000-0000-4000-8200-000000000001'::uuid) AS adm;

INSERT INTO event_participations (
  pid, event_id, user_id, participation_type, status, registered_at, cancelled_at, created_at, updated_at
)
SELECT
  replace(e.pid::text, '00000000-0000-4000-9100-', '00000000-0000-4000-a100-')::uuid,
  e.id,
  spk.id,
  'speaker',
  'approved',
  now() - interval '2 hours',
  NULL,
  now() - interval '2 hours',
  now()
FROM events e
CROSS JOIN (SELECT id FROM users WHERE pid = '00000000-0000-4000-8100-000000000001'::uuid) AS spk
WHERE e.pid::text LIKE '00000000-0000-4000-9100-%';

INSERT INTO speaker_submissions (
  pid, participation_id, participation_type, topic_title, topic_description,
  speaker_bio, tags, estimated_duration_minutes, notes_to_admin,
  submitted_at, reviewed_by, reviewed_at, review_note, created_at, updated_at
)
SELECT
  replace(ep.pid::text, '00000000-0000-4000-a100-', '00000000-0000-4000-b100-')::uuid,
  ep.id,
  'speaker',
  e.title,
  'Approved load-test talk covering Postgres concurrency control and reliable outbox fan-out pipelines.',
  'Principal Systems Engineer focused on Rust backends and Postgres.',
  ARRAY['rust', 'postgresql']::text[],
  45,
  NULL,
  now() - interval '2 hours',
  adm.id,
  now() - interval '1 hour',
  'Approved for load-test program benchmark.',
  now() - interval '2 hours',
  now()
FROM event_participations ep
JOIN events e ON e.id = ep.event_id
CROSS JOIN (SELECT id FROM users WHERE pid = '00000000-0000-4000-8200-000000000001'::uuid) AS adm
WHERE ep.participation_type = 'speaker'
  AND e.pid::text LIKE '00000000-0000-4000-9100-%';

-- 5. Contended published event (capacity = 25) for 50 concurrent registration requests
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, venue_capacity_limit,
  speaker_id, created_by, status, published_at, created_at, updated_at
)
SELECT
  '00000000-0000-4000-9000-000000000001'::uuid,
  'Contended Seat Workshop (Cap 25)',
  'Contended concurrency test event with 25 capacity targeted by 50 simultaneous authenticated users.',
  now() + interval '10 days',
  now() + interval '10 days 2 hours',
  'Asia/Ho_Chi_Minh',
  'in_person',
  'Room 101',
  '123 Benchmark Street, Da Nang',
  NULL,
  25,
  0,
  now() + interval '10 days',
  25,
  NULL,
  adm.id,
  'published',
  now() - interval '1 hour',
  now(),
  now()
FROM (SELECT id FROM users WHERE pid = '00000000-0000-4000-8200-000000000001'::uuid) AS adm;

-- 6. Draft event for publish -> outbox fan-out latency benchmark
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, venue_capacity_limit,
  speaker_id, created_by, status, published_at, created_at, updated_at
)
SELECT
  '00000000-0000-4000-9000-000000000002'::uuid,
  'Publish Fanout Benchmark Event',
  'Draft event published via POST /api/v1/admin/events/{id}/publish to measure outbox enqueue and fan-out latency across 60+ opted-in users.',
  now() + interval '14 days',
  now() + interval '14 days 2 hours',
  'Asia/Ho_Chi_Minh',
  'in_person',
  'Auditorium B',
  '123 Benchmark Street, Da Nang',
  NULL,
  100,
  0,
  now() + interval '14 days',
  100,
  NULL,
  adm.id,
  'draft',
  NULL,
  now(),
  now()
FROM (SELECT id FROM users WHERE pid = '00000000-0000-4000-8200-000000000001'::uuid) AS adm;

-- 7. Contended speaker approval event (max_speakers = 5, 10 pending submissions from loaduser01..10)
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, venue_capacity_limit,
  speaker_applications_enabled, speaker_application_closes_at,
  max_speakers, approved_speaker_count,
  speaker_id, created_by, status, published_at, created_at, updated_at
)
SELECT
  '00000000-0000-4000-9000-000000000003'::uuid,
  'Contended Speaker Approval Benchmark (Max 5)',
  'Published future event with max_speakers = 5 targeted by 10 concurrent admin approvals.',
  now() + interval '14 days',
  now() + interval '14 days 4 hours',
  'Asia/Ho_Chi_Minh',
  'in_person',
  'Auditorium C',
  '123 Benchmark Street, Da Nang',
  NULL,
  100,
  0,
  now() + interval '14 days',
  100,
  true,
  now() + interval '12 days',
  5,
  0,
  NULL,
  adm.id,
  'published',
  now() - interval '1 hour',
  now(),
  now()
FROM (SELECT id FROM users WHERE pid = '00000000-0000-4000-8200-000000000001'::uuid) AS adm;

INSERT INTO event_participations (
  pid, event_id, user_id, participation_type, status, registered_at, cancelled_at, created_at, updated_at
)
SELECT
  ('00000000-0000-4000-a300-' || lpad(s.i::text, 12, '0'))::uuid,
  e.id,
  u.id,
  'speaker',
  'pending',
  now() - interval '2 hours',
  NULL,
  now() - interval '2 hours',
  now()
FROM generate_series(1, 10) AS s(i)
JOIN events e ON e.pid = '00000000-0000-4000-9000-000000000003'::uuid
JOIN users u ON u.pid = ('00000000-0000-4000-8000-' || lpad(s.i::text, 12, '0'))::uuid;

INSERT INTO speaker_submissions (
  pid, participation_id, participation_type, topic_title, topic_description,
  speaker_bio, tags, estimated_duration_minutes, notes_to_admin,
  submitted_at, reviewed_by, reviewed_at, review_note, created_at, updated_at
)
SELECT
  replace(ep.pid::text, '00000000-0000-4000-a300-', '00000000-0000-4000-b300-')::uuid,
  ep.id,
  'speaker',
  'Contended Speaker Proposal #' || right(ep.pid::text, 2),
  'Concurrent admin speaker-approval benchmark proposal testing max_speakers locking.',
  'Distributed systems engineer working with PostgreSQL and Rust.',
  ARRAY['rust', 'concurrency']::text[],
  30,
  NULL,
  now() - interval '2 hours',
  NULL,
  NULL,
  NULL,
  now() - interval '2 hours',
  now()
FROM event_participations ep
JOIN events e ON e.id = ep.event_id
WHERE ep.participation_type = 'speaker'
  AND e.pid = '00000000-0000-4000-9000-000000000003'::uuid;

-- 8. File upload lifecycle event & 10 approved submissions (loaduser11..20)
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, venue_capacity_limit,
  speaker_applications_enabled, speaker_application_closes_at, speaker_materials_closes_at,
  approved_speaker_count,
  speaker_id, created_by, status, published_at, created_at, updated_at
)
SELECT
  '00000000-0000-4000-9000-000000000004'::uuid,
  'Speaker File Upload Lifecycle Benchmark',
  'Published future event with open speaker_materials_closes_at window and 10 approved speaker submissions.',
  now() + interval '12 days',
  now() + interval '12 days 4 hours',
  'Asia/Ho_Chi_Minh',
  'in_person',
  'Room 204',
  '123 Benchmark Street, Da Nang',
  NULL,
  100,
  0,
  now() + interval '12 days',
  100,
  true,
  now() + interval '10 days',
  now() + interval '10 days',
  10,
  NULL,
  adm.id,
  'published',
  now() - interval '1 hour',
  now(),
  now()
FROM (SELECT id FROM users WHERE pid = '00000000-0000-4000-8200-000000000001'::uuid) AS adm;

INSERT INTO event_participations (
  pid, event_id, user_id, participation_type, status, registered_at, cancelled_at, created_at, updated_at
)
SELECT
  ('00000000-0000-4000-a400-' || lpad(s.i::text, 12, '0'))::uuid,
  e.id,
  u.id,
  'speaker',
  'approved',
  now() - interval '2 hours',
  NULL,
  now() - interval '2 hours',
  now()
FROM generate_series(1, 10) AS s(i)
JOIN events e ON e.pid = '00000000-0000-4000-9000-000000000004'::uuid
JOIN users u ON u.pid = ('00000000-0000-4000-8000-' || lpad((10 + s.i)::text, 12, '0'))::uuid;

INSERT INTO speaker_submissions (
  pid, participation_id, participation_type, topic_title, topic_description,
  speaker_bio, tags, estimated_duration_minutes, notes_to_admin,
  submitted_at, reviewed_by, reviewed_at, review_note, created_at, updated_at
)
SELECT
  replace(ep.pid::text, '00000000-0000-4000-a400-', '00000000-0000-4000-b400-')::uuid,
  ep.id,
  'speaker',
  'File Upload Lifecycle Talk #' || right(ep.pid::text, 2),
  'Approved speaker submission used for concurrent upload init, validation, BOLA, rate-limit, and completion load checks.',
  'Backend engineer specializing in object storage and API security.',
  ARRAY['storage', 'security']::text[],
  40,
  NULL,
  now() - interval '2 hours',
  adm.id,
  now() - interval '1 hour',
  'Approved for file upload lifecycle benchmark.',
  now() - interval '2 hours',
  now()
FROM event_participations ep
JOIN events e ON e.id = ep.event_id
CROSS JOIN (SELECT id FROM users WHERE pid = '00000000-0000-4000-8200-000000000001'::uuid) AS adm
WHERE ep.participation_type = 'speaker'
  AND e.pid = '00000000-0000-4000-9000-000000000004'::uuid;

-- 9. Contended attendee approval event (v1.4 V55: capacity = 25, 50 pending applications from loaduser01..50)
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, venue_capacity_limit,
  speaker_id, created_by, status, published_at, created_at, updated_at
)
SELECT
  '00000000-0000-4000-9000-000000000005'::uuid,
  'Contended Attendee Approval Benchmark (Cap 25)',
  'Published future event with capacity = 25 and 50 pending attendee applications targeted by concurrent multi-admin approvals.',
  now() + interval '11 days',
  now() + interval '11 days 3 hours',
  'Asia/Ho_Chi_Minh',
  'in_person',
  'Hall D',
  '123 Benchmark Street, Da Nang',
  NULL,
  25,
  0,
  now() + interval '11 days',
  25,
  NULL,
  adm.id,
  'published',
  now() - interval '1 hour',
  now(),
  now()
FROM (SELECT id FROM users WHERE pid = '00000000-0000-4000-8200-000000000001'::uuid) AS adm;

INSERT INTO event_participations (
  pid, event_id, user_id, participation_type, status, registered_at, cancelled_at, created_at, updated_at
)
SELECT
  ('00000000-0000-4000-a500-' || lpad(s.i::text, 12, '0'))::uuid,
  e.id,
  u.id,
  'attendee',
  'pending',
  now(),
  NULL,
  now(),
  now()
FROM generate_series(1, 50) AS s(i)
JOIN events e ON e.pid = '00000000-0000-4000-9000-000000000005'::uuid
JOIN users u ON u.pid = ('00000000-0000-4000-8000-' || lpad(s.i::text, 12, '0'))::uuid;

INSERT INTO attendee_applications (
  pid, participation_id, participation_type, reason,
  reviewed_by, reviewed_at, review_note, created_at, updated_at
)
SELECT
  replace(ep.pid::text, '00000000-0000-4000-a500-', '00000000-0000-4000-c500-')::uuid,
  ep.id,
  'attendee',
  'Load-test attendee application #' || right(ep.pid::text, 2) || ' requesting admission for approval contention benchmark.',
  NULL,
  NULL,
  NULL,
  now(),
  now()
FROM event_participations ep
JOIN events e ON e.id = ep.event_id
WHERE ep.participation_type = 'attendee'
  AND e.pid = '00000000-0000-4000-9000-000000000005'::uuid;

-- Record settled outbox rows for all 24 seeded published events so 19.3 invariant #2 stays 0.
INSERT INTO outbox_events (
  event_type, aggregate_type, aggregate_id, dedupe_key, payload,
  status, attempts, available_at, fanout_upper_bound, fanout_cursor,
  recipients_created, processed_at, created_at, updated_at
)
SELECT
  'event.published',
  'event',
  e.id,
  'event.published:' || e.id::text,
  jsonb_build_object('event_pid', e.pid::text),
  'processed',
  1,
  now(),
  0,
  0,
  0,
  now(),
  now(),
  now()
FROM events e
WHERE e.pid = '00000000-0000-4000-9000-000000000001'::uuid
   OR e.pid = '00000000-0000-4000-9000-000000000003'::uuid
   OR e.pid = '00000000-0000-4000-9000-000000000004'::uuid
   OR e.pid = '00000000-0000-4000-9000-000000000005'::uuid
   OR e.pid::text LIKE '00000000-0000-4000-9100-%';

INSERT INTO user_sessions (
  pid, user_id, token_hash, created_at, expires_at, last_seen_at
)
SELECT
  ('00000000-0000-4000-a' || substr(u.pid::text, 21))::uuid,
  u.id,
  encode(sha256(('loadtest-session-' || u.pid::text)::bytea), 'hex'),
  now(),
  now() + interval '1 day',
  now()
FROM users u
WHERE u.email IN ('load-speaker@loadtest.local', 'load-admin@loadtest.local', 'load-admin2@loadtest.local')
   OR u.email LIKE 'loaduser%@loadtest.local';

COMMIT;
