# Phase 5 verification notes

Each workstream appends its own `## ws-X` section: what was built, commands run with their real results, deviations from PLAN.md, open issues.

## ws-A

### Built
- Migration `migration/src/m20261230_000001_notifications.rs` (one migration for the three tables, since they reference each other): the 19.2 DDL verbatim (all constraint and index names), raw SQL. `down` drops `email_notifications`, `outbox_events`, `notification_preferences` (`IF EXISTS`). Registered in `migration/src/lib.rs`.
- Entities regenerated with `cargo loco db entities` (sea-orm-cli 2.0.4). `users` and `events` gained `has_many` relations. Generated types:
  - `notification_preferences::Model`: `id: i64, user_id: i64, notification_type: String, email_enabled: bool, consented_at: Option<DateTimeWithTimeZone>, created_at, updated_at`. The unique `(user_id, notification_type)` appears as `unique_key = "uq_notification_preferences_user_type"`. FK to `users` is `on_delete = "Cascade"`.
  - `outbox_events::Model`: `id: i64, event_type, aggregate_type: String, aggregate_id: i64, dedupe_key: String (unique), payload: Json, status: String, attempts: i32, available_at, queued_at: Option, lease_token: Option<Uuid>, lease_expires_at: Option, fanout_upper_bound: Option<i64>, fanout_cursor: i64, recipients_created: i32, processed_at / failed_at: Option, last_error: Option<String>, created_at, updated_at`.
  - `email_notifications::Model`: `id: i64, pid: Uuid (unique), notification_type: String, user_id: i64, event_id: Option<i64>, outbox_event_id: Option<i64>, recipient_email: String, dedupe_key: String (unique), status: String, attempts: i32, available_at, queued_at: Option, lease_token: Option<Uuid>, lease_expires_at: Option, send_started_at / sent_at / failed_at: Option, skipped_reason / last_error_code / last_error / message_id: Option<String>, created_at, updated_at`. FKs: users `Restrict`, events `Restrict`, outbox_events `SetNull`.
- Models (`src/models/{notification_preferences,outbox_events,email_notifications}.rs`):
  - `NotificationType` (`ALL`, `as_str`, `FromStr`; an unknown value is `AppError::validation("type", "unknown_type", ..)`), `OutboxStatus`, `EmailStatus`, plus `status_enum()` on the outbox and email models.
  - `before_save`: `updated_at = now` on update (all three); `pid = new_v4()` on insert (email only; the caller's pid is overwritten).
  - Preferences: `Model::find_for_user(db, user_id) -> Vec<Model>` (ordered by type), `Model::upsert(db, user_id, NotificationType, enabled) -> Model` (one `INSERT .. ON CONFLICT DO UPDATE .. RETURNING *`: enabling sets `consented_at = now()`, disabling keeps it, a new disabled row has NULL), `Model::is_enabled(db, user_id, NotificationType) -> bool`. All take `&impl ConnectionTrait`, so a transaction works.
  - Key helpers: `outbox_events::event_published_dedupe_key(event_id)` gives `event.published:<id>`; consts `outbox_events::{EVENT_PUBLISHED, AGGREGATE_EVENT}`; `email_notifications::recipient_dedupe_key(type, event_id, user_id)` gives `event_published:<e>:<u>`. Finders: `outbox_events::Model::{find_by_id, find_by_dedupe_key}`, `email_notifications::Model::{find_by_pid, find_by_id}`.
- `App::truncate` order: `email_notifications`, `outbox_events`, `notification_preferences`, then the existing order (test `truncate_hook_clears_notification_tables_first`).
- Settings (`src/settings.rs`): `NotificationSettings` has all 13.4 keys plus `unsubscribe_token_secret`, `outbox_retention_days` (30), `email_retention_days` (180); `#[serde(default)]` on the struct, defaults are the 13.4 values. `unsubscribe_token_secret` is a `Secret` newtype (`expose()`, `Debug` prints `Secret(***)`), default empty, which fails validation. `NotificationSettings::validate()` is called by `AppSettings::from_config`, which `after_context` calls, so a violation fails the boot; the message contains `settings.notifications.<key>`. Config files updated: dev (`get_env UNSUBSCRIBE_TOKEN_SECRET` with a fake default), test and test_queue (fixed fake literal, `send_timeout_seconds: 2`, `max_sends_per_second: 1000`), production (`get_env(name="UNSUBSCRIBE_TOKEN_SECRET")`, no default). `.env.example` and README list the new variable.
- `src/services/unsubscribe_tokens.rs`: `issue(secret: &str, user_pid: Uuid, notification_type: &str) -> String`, `verify(secret: &str, token: &str) -> Result<(Uuid, String), AppError>` (`AppError::InvalidToken` for every failure). `hmac` `verify_slice` (constant time), MAC checked before the payload is parsed, length cap 512.
- `src/services/rate_limiter.rs`: `RateLimiter::new(max_per_second)`, `acquire_within(Duration) -> bool`, `RateLimiter::get(&AppContext) -> Result<Arc<RateLimiter>>`. Stored by `after_context` as `Arc<RateLimiter>` in `shared_store`.
- Tests: `tests/models/notifications.rs` (12), add-only helpers in `tests/support/mod.rs` (`preference_insert_sql`, `outbox_insert_sql`, `email_notification_insert_sql`), 12 settings unit tests, 7 token unit tests, 5 rate limiter unit tests, enum and key unit tests in the three models.

### hmac version
`hmac = "0.12"` (resolves to 0.12.1, the copy loco-rs already uses; it uses digest 0.10, the same as the direct `sha2 0.10`). `Cargo.lock` still has exactly two `hmac` packages (0.12.1 and 0.13.0 from sqlx), so no new copy was added. I also added `"time", "sync"` to the direct `tokio` features (the limiter needs them; before they were enabled only through feature unification).

### Migration round trip (dev DB)
`cargo loco db migrate` (applied `m20261230_000001_notifications`), `cargo loco db down` (rolled it back), `cargo loco db migrate` (applied again). All three succeeded. The dev DB is left migrated.

### Rate limiter accuracy (measured with `cargo test --lib rate_limiter -- --nocapture`)
- 1 task, 26 permits at 50/s: 511.7 ms (ideal 500 ms).
- 5 tasks x 6 permits at 50/s: 588.2 ms (ideal 580 ms).
- Design: bucket size 1, refilled at `rate`, so permits are evenly spaced (at most rate + 1 in any one-second window). A waiter reserves its slot (the balance goes negative), so waiters queue in order. A caller whose wait exceeds the budget gets `false` and consumes nothing (tested: the refusal is immediate, then a patient caller still gets the permit after about 1 s).
- Test bounds are loose (for example 450 to 1500 ms) to stay stable on a loaded machine; the whole limiter suite takes about 1 s.

### Commands and results
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 94 unit passed (baseline 66, +28), 344 integration passed (baseline 332, +12), 0 failed.

### Deviations and notes
- One migration instead of three (PLAN allowed it).
- Extra boot constraints beyond 13.4 (all name the key): `unsubscribe_token_secret` at least 16 characters; retry bases, batch sizes, statement/prepare/send timeouts, `max_sends_per_second` and both retention days greater than 0; `*_retry_max_seconds >= *_retry_base_seconds`. Reason: a zero base or batch size would misbehave later. The 13.4 constraints are implemented as written (strict `>` for the outbox lease, `>=` for the others).
- A lone `lease_token` (with `lease_expires_at` NULL) on a non-leased row is legal under the DDL `ck_*_lease` (both sides evaluate to false), so the tests only assert the real violations (leased status with no lease; both lease columns set on a non-leased row).
- Timestamps in the hook tests are truncated to microseconds (Postgres precision) before comparing round trips.
- `config/test.yaml` and `config/test_queue.yaml` had a stray CRLF line (index was `mixed`); they are LF now. `.env.example` and `README.md` lost one stray CRLF each for the same reason.
- Scheduler entries and workers are not touched (WS-B and WS-C own them). The production config was not boot-tested with real env vars (no production environment here); `get_env` without a default is the same pattern as `JWT_SECRET`.
- No contract signature changed; PLAN.md is untouched.

### ws-A review fixes

Closed MINOR-1, MINOR-3, MINOR-5 and MINOR-6 of `review-a.md`. MINOR-2 (lease CHECK gap) and MINOR-4 (cosmetic spaces in `down`) are left for the integration step, as instructed.

- MINOR-1: `notification_preferences::Model::upsert` now stamps `consented_at` only when the preference turns on: `CASE WHEN EXCLUDED.email_enabled AND NOT notification_preferences.email_enabled THEN now() ELSE notification_preferences.consented_at END`, still one `ON CONFLICT` statement. `preference_hooks_and_helpers` now also asserts that true to true keeps `consented_at` (and that false to true after a disable still moves it forward).
- MINOR-3: `config/production.yaml` header lists `UNSUBSCRIBE_TOKEN_SECRET` among the required variables.
- MINOR-5: rate limiter timing tests measure from the first acquire (the permit is due 1 s after it, not after the refusals). Upper bounds were widened: 1500 to 4000 ms and 1800 to 5000 ms in the two throughput tests; the refusal check is now "under 900 ms" (a sleep would take about 1 s); the permit must arrive between 900 and 1950 ms after the first acquire (the upper bound still catches refusals that wrongly reserved slots, which would push it to 2 s or more); the queueing test dropped its `done[0] <= 150 ms` bound for `done[0] >= 30 ms`, keeping `done[3] >= 170 ms`.
- MINOR-6: `unsubscribe_tokens::verify` rejects a payload whose type part contains `:` (`InvalidToken`). `authentic_but_malformed_payloads_are_rejected` gained `<uuid>:event:published` and `<uuid>:event_published:`.

Gate results:
- `cargo fmt --all -- --check`: OK.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: 94 unit passed, 344 integration passed, 0 failed (counts unchanged: only assertions were added).
