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
            OR email IN ('load-speaker@loadtest.local', 'load-admin@loadtest.local'))
       AND pid::text NOT LIKE '00000000-0000-4000-8%'
  ) THEN
    RAISE EXCEPTION 'loadtest seed: a seeded address belongs to a non-loadtest account; refusing';
  END IF;
END $$;

-- Clean up prior load-test events and their dependent rows (FK-safe order).
DELETE FROM email_notifications
 WHERE event_id IN (
   SELECT id FROM events
    WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid
       OR pid = '00000000-0000-4000-9000-000000000002'::uuid
       OR pid::text LIKE '00000000-0000-4000-9100-%'
 );

DELETE FROM outbox_events
 WHERE aggregate_type = 'event'
   AND aggregate_id IN (
     SELECT id FROM events
      WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid
         OR pid = '00000000-0000-4000-9000-000000000002'::uuid
         OR pid::text LIKE '00000000-0000-4000-9100-%'
   );

DELETE FROM event_registrations
 WHERE event_id IN (
   SELECT id FROM events
    WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid
       OR pid = '00000000-0000-4000-9000-000000000002'::uuid
       OR pid::text LIKE '00000000-0000-4000-9100-%'
 );

DELETE FROM events
 WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid
    OR pid = '00000000-0000-4000-9000-000000000002'::uuid
    OR pid::text LIKE '00000000-0000-4000-9100-%';

-- 1. Load-test speaker + speaker_profile
INSERT INTO users (
  pid, email, password, api_key, name, role, status,
  email_verified_at, token_version, failed_login_attempts,
  email_verification_generation, password_reset_generation,
  created_at, updated_at
)
VALUES (
  '00000000-0000-4000-8100-000000000001'::uuid,
  'load-speaker@loadtest.local',
  '$argon2id$v=19$m=19456,t=2,p=1$aaaaaaaaaaaaaaaaaaaaaa$bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb',
  'loadtest-api-key-speaker',
  'Load Test Speaker',
  'speaker',
  'active',
  now(),
  0,
  0,
  0,
  0,
  now(),
  now()
)
ON CONFLICT (email) DO UPDATE
  SET role = 'speaker',
      status = 'active',
      email_verified_at = COALESCE(users.email_verified_at, now()),
      token_version = 0,
      updated_at = now();

INSERT INTO speaker_profiles (
  user_id, headline, bio, expertise, links, created_at, updated_at
)
SELECT
  id,
  'Principal Systems Engineer',
  'Load test speaker profile covering Rust backends, Postgres concurrency control, and reliable asynchronous outbox fan-out pipelines.',
  ARRAY['rust', 'postgresql'],
  '[]'::jsonb,
  now(),
  now()
FROM users
WHERE pid = '00000000-0000-4000-8100-000000000001'::uuid
ON CONFLICT (user_id) DO NOTHING;

-- 2. Load-test admin
INSERT INTO users (
  pid, email, password, api_key, name, role, status,
  email_verified_at, token_version, failed_login_attempts,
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
      token_version = 0,
      updated_at = now();

-- 3. 60 active verified users opted in for `event_published` fan-out
INSERT INTO users (
  pid, email, password, api_key, name, role, status,
  email_verified_at, token_version, failed_login_attempts,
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
      token_version = 0,
      updated_at = now();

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

-- 4. 20 published future events for the read-mix benchmark
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, cancellation_deadline,
  speaker_id, created_by, status, published_at, created_at, updated_at
)
SELECT
  ('00000000-0000-4000-9100-' || lpad(i::text, 12, '0'))::uuid,
  'Benchmark Talk #' || i::text || ': Scaling Postgres & Rust',
  'Detailed load-test event description for concurrent public read benchmarking across list, detail, and speaker endpoints.',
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
  now() + ((6 + i)::text || ' days')::interval,
  spk.id,
  spk.id,
  'published',
  now() - interval '1 hour',
  now(),
  now()
FROM generate_series(1, 20) AS s(i)
CROSS JOIN (SELECT id FROM users WHERE pid = '00000000-0000-4000-8100-000000000001'::uuid) AS spk;

-- 5. Contended published event (capacity = 25) for 50 concurrent registration requests
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, cancellation_deadline,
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
  now() + interval '9 days',
  spk.id,
  spk.id,
  'published',
  now() - interval '1 hour',
  now(),
  now()
FROM (SELECT id FROM users WHERE pid = '00000000-0000-4000-8100-000000000001'::uuid) AS spk;

-- Record settled outbox rows for the 21 seeded published events so 19.3 invariant #2 stays 0.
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
   OR e.pid::text LIKE '00000000-0000-4000-9100-%';

-- 6. Draft event for publish -> outbox fan-out latency benchmark
INSERT INTO events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, online_url,
  capacity, registered_count, registration_closes_at, cancellation_deadline,
  speaker_id, created_by, status, published_at, created_at, updated_at
)
SELECT
  '00000000-0000-4000-9000-000000000002'::uuid,
  'Publish Fanout Benchmark Event',
  'Draft event published via POST /api/v1/events/{id}/publish to measure outbox enqueue and fan-out latency across 60+ opted-in users.',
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
  now() + interval '13 days',
  spk.id,
  spk.id,
  'draft',
  NULL,
  now(),
  now()
FROM (SELECT id FROM users WHERE pid = '00000000-0000-4000-8100-000000000001'::uuid) AS spk;

COMMIT;
