# Review: Phase 5 WS-D (commit `5a33449`)

**Scope:** the signup opt-in, the preferences API (#11–13), the admin notification API (#43–45), and the fixes for review-c MINOR 1–5.

**Verdict:** **APPROVED.** No BLOCKER, no MAJOR, 5 MINOR.

## Evidence

### Gates (reviewer)

| Command | Result |
|---|---|
| `cargo fmt --all -- --check` | exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo test --workspace --test mod -- requests::notification_preferences requests::admin_notifications workers::email_notification requests::auth` | **88 passed, 0 failed** (47.7 s) |
| `cargo test --workspace --lib -- email_notifications notification_preferences` | **9 passed, 0 failed**, including the new `send_outcomes_use_the_design_vocabulary` |
| `cargo loco routes` | All 5 routes are present (listed below) |

I did not re-run the full suite. The worker reports 113 unit and 436 integration tests passing.

The routes from `cargo loco routes`:

```
GET      /api/v1/admin/email-notifications
POST     /api/v1/admin/email-notifications/{notification_id}/retry
GET      /api/v1/admin/events/{event_id}/notification-summary
GET,PUT  /api/v1/me/notification-preferences
POST     /api/v1/notification-preferences/unsubscribe
```

**Hygiene**
- Line endings: none of the 19 files in the commit contains a CR.
- Generator leftovers: no stub tests or stub views remain.
- Working tree: `git status` shows only the untracked review files from earlier phases.

### 1. Signup (N9, 7.2, TC-AUTH-05)

`src/services/identity.rs:126-157`

- **Existing email.** `find_by_email` hits and returns `Ok(None)` (`:128`) before the user insert and before any preference write. An existing address with `subscribe_event_announcements = true` therefore creates and changes nothing. That means no leak and no way to opt in a victim. `signup_of_an_existing_email_changes_no_preference` asserts there are no rows.
- **Concurrent signup race.** A unique violation on the user insert returns `Ok(None)` and drops `tx`, which rolls it back. The preference upsert sits after that branch, so it never runs.
- **New email.**
  - Opted in: `NotificationPreference::upsert(&tx, …, EventPublished, true)` runs inside the register transaction (`:154-157`). For a brand-new user this is an insert with `consented_at = now()`.
  - Not opted in: no row is written.
- **Response.** It is the same constant 202 in every case. `signup_without_opt_in_…_identical` compares the bodies for yes, no and omitted. The Phase 1 test `tc_auth_05_register_response_is_identical_for_existing_email` still passes.

### 2. #11 / #12 (`src/services/notification_preferences.rs`)

- **GET.** It iterates `NotificationType::ALL` and returns `false`/`null` where no row exists, and it creates no rows (tested). The rows come from `find_for_user(user_id)`, where `user_id` comes from `CurrentUser`.
- **PUT.**
  - The whole list is parsed first (`:739-750`): `from_str` gives `unknown_type`, a repeat gives `duplicate_type`. Only then are the upserts run, in a single transaction (`:751-757`). So either error applies nothing, and the tests check that no rows exist afterwards.
  - Missing, null or mistyped fields return `invalid_request` (8 shapes tested). An empty list returns 200 and changes nothing.
- **`consented_at`.** `UPSERT_SQL` (`src/models/notification_preferences.rs:64-73`) stamps `now()` only for an insert with true, or for a false → true update. Enabling an already-enabled row and disabling a row both keep the old value. The test checks all four transitions: enable, re-enable, disable, and re-enable after a 20 ms sleep (a strictly later stamp).
- **BOLA.** Every query is keyed by `current.user.id`. `get_shows_the_stored_row_and_only_my_own` covers this.

### 3. #13 unsubscribe

- **Guest access.** The route has no auth extractor. `UnsubscribeParams` has no `Debug`. There is no `tracing` anywhere on the path: controller, service, `unsubscribe_tokens` and `valid_json`.
- **Order of checks** (`:766-782`):
  1. HMAC verify. Length, format, base64, a constant-time `verify_slice`, UTF-8 and the UUID each map to `InvalidToken`.
  2. Catalogue type. An unknown type maps to `InvalidToken`.
  3. **User lookup by pid.** A missing user returns `InvalidToken`.
  4. Only then the upsert with `false`.

  So a row for an unknown user is impossible, and a forged pid cannot pass the HMAC anyway. The test case "unknown user" asserts that the global `notification_preferences` count stays at 1.
- **Deleted users.** Users are never deleted (6.12), so no FK race exists between the lookup and the upsert.
- **Effect.** Disabling keeps `consented_at`, and a missing row is created disabled with a null `consented_at`. Both are tested. A repeated call returns 200 with the same body (tested in a loop of 2). A token for user A never touches user B (tested).
- **Bad tokens.** Nine bad-token cases all return `400 invalid_token`, and the token is never echoed in the body.

### 4. #43 summary

- **Keys.** The response has exactly the 12 keys of 8.8, checked with full-object equality plus `len() == 12`.
- **Lookups.** The outbox is found by `dedupe_key = event.published:<id>`. The counts come from one `GROUP BY status`, so another event's rows are excluded (tested).
- **No outbox.** The outbox fields are `null` and the counts are 0. **Judgement on `recipients_created = null`:** this is correct. It is an `outbox_events` column (6.9), not a count over `email_notifications`, so with no outbox row there is nothing to report. `0` would wrongly suggest that a fan-out ran and found nobody. This also matches N10's "null outbox fields". Record it in 8.8 at integration.
- **Access.** `RequireAdmin` plus the service's `require_admin` gives 401/403. Unknown and malformed ids (including `12345`) return 404. Draft events are visible to admins.
- **Numeric fields.** `fanout_cursor` and `fanout_upper_bound` are internal user-id positions. They are exposed only because 8.8 lists them, and this is documented in the view and handed to WS-E.

### 5. #44 list

- **Filters.**
  - `status` defaults to `failed`; a bad value returns `invalid_status`.
  - A malformed `event_id` returns `invalid_event_id`; an unknown one returns an empty page with `total_items: 0`.
  - `sort` accepts `-created_at` and `-failed_at`; anything else returns `invalid_sort`.
  - Pagination (`page_size` 101 and `page` 0) returns `validation_failed`.
- **Order.** Both sorts add `id DESC` as a tiebreak. The test uses fixed timestamps with an exact tie (`c`/`d`). Pagination meta (`total_items`, `total_pages`, and an empty page past the end) is tested.
- **Events.** They are batch-loaded with one `IN` query over the page's deduplicated `event_id`s. The test checks that each row names its own event.
- **View** (`AdminEmailView`):
  - `id` is the pid, and `recipient_email` goes through `mask_email`.
  - It carries no `message_id`, `user_id`, `event_id`, lease fields or numeric ids. The test asserts the exact key set and that the raw text contains no `lan.nguyen`, no `message_id` and no `secret@`.
- **Masking robustness** (`src/services/email_notifications.rs:89-97`):

  | Input | Output |
  |---|---|
  | `x@example.com` | `x***@example.com` (one character is shown, as the design format `l***` prescribes) |
  | `@example.com` | `***@example.com` |
  | no `@`, or empty | `***` |
  | non-ASCII first character | Safe, because `chars().take(1)` is used. |

  `split_once('@')` splits on the first `@`, so `a@b@c` would show `b@c`. That address cannot reach the table: the `RegisterParams` `#[validate(email)]` rejects `@` in the local part. So it is not a finding.

### 6. #45 retry

- **Statement.** It is a single autocommit `UPDATE … WHERE pid = $1 AND status = 'failed' RETURNING *`. It sets `attempts = 0`, `available_at = now()` and `queued_at = now()`, and clears the errors, `failed_at` and the lease columns. It keeps `send_started_at`, so a resend after an unknown outcome still logs `email_outcome_unknown_resend`, as 10.8 requires.
- **Ordering.** The enqueue runs after the statement has committed, and a failure only logs `warn`.
- **Response.** It returns the `RETURNING` row, and the response is 202 with `status: "pending"`, `attempts: 0` and null errors. The DB then shows `sent`, with one delivery through the stub.
- **Not failed.** Any other status returns `409 invalid_state_transition`, with `errors: {from: <status>, to: "pending"}` from `errors.rs:227-228`. Pending, sending, sent and skipped are all tested, and each row is unchanged afterwards (full-model equality).
- **Not found.** An unknown pid, `not-a-uuid` and `7` all return 404.
- **Concurrent retries.** The loser sees `pending` and gets 409. That is correct.

### 7. Review-c fixes, re-checked against 10.4.5

| # | Status | Evidence |
|---|---|---|
| 1 | Closed | `purge_history.rs:36` adds `AND status IN ('sent','failed','skipped')` inside the `FOR UPDATE SKIP LOCKED` subquery. `purge_history_never_deletes_pending_or_sending_rows` gives 3 deleted, with pending and sending kept. The batch test now uses `sent` rows. The outbox purge is unchanged. |
| 2 | Closed | The worker uses `claimed.message_id.unwrap_or_else(compute)` for (b) (`send_email_notification.rs:287-292`). `recheck_and_render` overwrites `headers.message_id` with the stored value (`email_notifications.rs:306-312`). The mailer always sets `headers: Some(..)` (`event_notifications.rs:140`), so the override always applies. `the_stored_message_id_survives_a_domain_change` changes `mail.domain` between attempts and asserts that the column and both SMTP messages keep the original ID. It would fail if the fix were reverted, because attempt 2 would compute `@changed.example`. |
| 3 | Closed (one leftover, MINOR-1) | `to_send_result` and `notification_error_code`:<br>• `timeout` / `smtp_timeout` → `timeout`, with `outcome_unknown = true`, so (e) keeps `send_started_at`.<br>• `smtp_transient` / `smtp_connection` / `smtp_tls` / `mailer_error` → `smtp_transient`.<br>• `message_build_error` / `mailer_not_configured` → `render_error`, plus `tracing::error!`.<br>• `smtp_permanent` and `invalid_address` pass through.<br>`classify_send` in `auth_email.rs` is untouched. The unit test pins every mapping. |
| 4 | Closed | `admin_retry` returns `row`. The worker test and the request test both assert `pending` in the result and `sent` in the DB afterwards. |
| 5 | Closed | `Report` carries `id` and `message_id`, which is set at claim from the stored value and overwritten with the value used for (b). `finish_write`'s `tracing::error!` now logs `email_notification_id` and `message_id`. There is no test, which is accepted (it needs a failing DB write). |

**SQL drift.**
- (b) is byte-identical to review-c's text, `$4` `message_id` included.
- (a0), (a), (c)–(h) are untouched by this commit; the diff touches only the purge `WHERE` and the `admin_retry` return.
- The `admin_retry` UPDATE matches 8.8 #45.

### 8. Authz and BOLA

- **Admin routes.** All three admin routes use `RequireAdmin`, and each service function calls `require_admin(actor)`, which uses `policies::can_review_application`, i.e. `role == Admin`. This is defense in depth, as 7.1 requires. `every_route_needs_an_admin` covers anonymous (401), user (403) and speaker (403), asserting `forbidden`.
- **Preferences.** The routes only use `current.user.id`. Suspended users are rejected by `CurrentUser`.

### 9. Tests against PLAN D2

Every D2 item is covered, with exact error codes and assertions on DB state.

- The end-to-end test is real: two API signups (one opted in), then publish through the HTTP endpoint (ForegroundBlocking). It asserts:
  - the outbox is `processed` with `recipients_created = 1`;
  - exactly one `email_notifications` row exists, for the opted-in user, in `sent` with `attempts = 1`;
  - one stub delivery;
  - #43 and #44 agree, and the #44 address is masked.
- Small gaps are listed as MINOR-3.

### 10. Ownership

The WS-C files (`email_notifications.rs`, `send_email_notification.rs`, `purge_history.rs`, `tests/workers/email_notification.rs`) are touched only for the assigned review-c fixes. The `src/models/users.rs` change is to a comment only. `PLAN.md` and the design doc are untouched.

## Findings

### MINOR-1: `recipient_missing` is still outside the 6.10 vocabulary

`src/services/email_notifications.rs:254`

Review-c MINOR-3 listed `recipient_missing` among the codes outside the vocabulary. The fix mapped only the `send()` codes.

In practice the path cannot be reached: the FK is `RESTRICT`, and users are never deleted (6.12). Even so, the code can still be written to `last_error_code`.

**Fix:** return `Prepared::Permanent("render_error")` there, and log `error` with `email_notification_id`. Alternatively, add `recipient_missing` to 6.10 at integration.

### MINOR-2: the `render_error` error log in `to_send_result` has no row id

`src/services/email_notifications.rs:392-396`

The `tracing::error!` for `message_build_error` / `mailer_not_configured` carries only `error_code`. An operator can correlate it only by timestamp with the per-run `info` line.

**Fix:** pass the id (or `&Claimed`) into `send` / `to_send_result`, or log the error in the worker where `report.id` is known, adding `email_notification_id` (and `message_id`).

### MINOR-3: small test gaps

1. `tests/requests/admin_notifications.rs:659`: the #45 409 test asserts only `error`.
   **Fix:** add `assert_eq!(body["errors"], json!({"from": name, "to": "pending"}))`, so the `{from, to}` contract is pinned at the endpoint.
2. `tests/requests/notification_preferences.rs:148`: an existing email with opt-in asserts only the status.
   **Fix:** compare the full `(status, body)` against a new-email opt-in registration, as TC-AUTH-05 does for the existing-email case.

### MINOR-4: an overlong doc-comment line

`src/tasks/purge_history.rs:17`

The line is 157 characters, and rustfmt does not wrap comments.

**Fix:** reflow it to 100 columns.

### MINOR-5 (integration note): record the WS-D design deviations

Record these in the design at integration:

- **#44:** an unknown `event_id` returns an empty page rather than 404, and `status` defaults to `failed` with sort `-created_at`.
- **#43:** `recipients_created` is null when there is no outbox, and `fanout_cursor` / `fanout_upper_bound` are numeric user-id positions.
- **6.12:** the email purge deletes terminal rows only (review-c MINOR-1).

**Fix:** add these to 8.8 and 6.12 in the integration doc pass.
