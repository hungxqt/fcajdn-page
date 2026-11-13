# Phase 2 report: Speaker Management

Date: 2026-11-13. Repo `C:\cmd-folder\fcaj-sharing\web-source`, branch `main` (local only). Design: `docs/SYSTEM_DESIGN.md` v1.2 (Phase 2 results in 0.5; 5.6, 8.5.3, 16 and 18.2 Q30 updated).

All results below were produced on HEAD of the `phase2` commits with the Compose stack up (Postgres 17 on 55432, Mailpit v1.33.1). Toolchain: Rust 1.95.0 msvc, `loco-rs = "=1.3.1"`, SeaORM 2.0.4.

## 1. How it was built

The work ran as a multi-model workflow:
- Opus wrote `PLAN.md`, which sets the shared contract, decisions D1–D10, file ownership and four sequential workstreams.
- A Sonnet worker implemented each workstream and committed it.
- A fresh Opus reviewer reviewed each one. Workers fixed every BLOCKER, MAJOR and selected MINOR finding in a follow-up commit.
- Haiku checked the routes against design 8.2.
- Opus ran the integration step.

| WS | Scope | Commits | Review |
|---|---|---|---|
| A | Migration, entities, models, `AppError` 409 variants, `authz::policies`, listing helpers, truncate order | `01de81d`, `0a5e3d4` | Changes requested (2 MAJOR: wrong lock-order note, nested validation errors dropped), then fixed |
| B | #18–23, #33–36: `services::speakers`, views, controllers, `OptionalValidJson` | `3e4d0a6`, `ca83fb1` | Changes requested (1 MAJOR: admin list `reviewed_by` always null), then fixed |
| C | #37–41: `services::admin_users`, `AdminUserView`, controllers | `af64d14` | Approved (5 MINOR, closed in WS-D) |
| D | Concurrency, security and lock-timeout tests; review-c follow-ups | `22951d9`, `ff8662e` | Approved (5 MINOR test-strength items, closed) |

Reviews: `review-{a,b,c,d}.md/json`. Evidence: `verification-notes.md`.

## 2. Schema

`m20261215_000001_speakers` adds `speaker_applications` and `speaker_profiles`, exactly as in design 19.2. That covers every CHECK, `uq_speaker_applications_pid`, the partial unique index `uq_speaker_applications_one_pending`, the two indexes, `uq_speaker_profiles_user`, RESTRICT FKs to `users`, and `source_application_id … ON DELETE SET NULL`. `cargo loco db status` reports all three migrations as Applied. The up/down/up round trip was checked on the dev DB. The reviewer compared the live catalog with 19.2.

## 3. Endpoints (all 30 implemented endpoints match design 8.2; Haiku check: CONFORMS)

| # | Route | Notes |
|---|---|---|
| 18 | `POST /api/v1/me/speaker-applications` | 201 + `Location`; 409 `already_speaker` / `application_already_pending` |
| 19, 20 | `GET /api/v1/me/speaker-applications[/{id}]` | own only; foreign or malformed id → 404 |
| 21, 22 | `GET/PATCH /api/v1/me/speaker-profile` | speaker only, else 403 |
| 23 | `GET /api/v1/speakers/{user_id}` | public; current speakers only (Phase 3 adds past event speakers) |
| 33, 34 | `GET /api/v1/admin/speaker-applications[/{id}]` | `status`, `sort`, pagination; `applicant`, `reviewed_by` |
| 35, 36 | `POST …/{id}/approve`, `…/reject` | one transaction; idempotent repeats; 409 `application_not_pending` / `applicant_not_active` |
| 37, 38 | `GET /api/v1/admin/users[/{id}]` | `role`, `status`, `q` (ILIKE with escaping), `sort`, pagination |
| 39, 40 | `POST …/{id}/suspend`, `…/reactivate` | 403 for self or admin target (TC-AZ-09); idempotent |
| 41 | `POST …/{id}/revoke-speaker` | role → user, `token_version + 1`, profile kept; 409 `invalid_state_transition` |

Lists return `{"data": [...], "meta": {page, page_size, total_pages, total_items}}`.

## 4. Verification

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo test --workspace` (orchestrator, HEAD `ff8662e`) | 49 unit + 173 integration passed, 0 failed (138 s). Before that, WS-D ran it 3× and 2×, and the WS-D reviewer 3×; no flake. Phase 1 had 30 + 99. |
| Acceptance (design 16) | TC-SPK-01 (2 and 10 concurrent submissions), TC-SPK-02 (approve vs reject, 20 rounds), TC-AZ-09 pass. Approve changes role, application and profile in one transaction. The partial unique index prevents a second `pending` application. |
| Extra concurrency | approve vs suspend (20 rounds), TC-SPK-CON-01(b) (revoke shown as waiting on a held `FOR SHARE` via `pg_blocking_pids`), revoke vs suspend (`token_version + 2`), lock timeout → 503 + `Retry-After: 1` with no partial writes. No `40P01`. |
| Security | BOLA (identical 404 bodies), mass assignment, no echo of submitted text in about 35 bad requests, secret scan of every new view and write response, log lines carry pids and `reason_len` only |
| Reconciliation 19.3 (speaker without profile) | empty on dev DB |
| Live smoke test (server + Mailpit, `target/run/`) | register → verify via mail → login → submit → duplicate 409 → admin queue → user 403 → approve → old token sees `role: speaker` → PATCH profile → public profile (no email) → admin self-suspend 403 → revoke → old token 401 → revoke again 409 → public 404 → suspend → login 403 → reactivate → login 200: all as designed |

## 5. Findings recorded in the design (0.5)

- SeaORM needs `postgres-array` for `text[]`.
- `#[serde(flatten)]` breaks numeric query params; `lenient_u64` is the workaround.
- sea-query 1.0.2 `ilike(...).escape()` generates invalid SQL; constant SQL with bound values is used instead.
- Loco `truncate_table` is `DELETE`, so FK order matters.
- Lock order for submit and profile update was added to 5.6.
- The `invalid_request` (missing or null field) vs `validation_failed` (rule violation) rule is documented in 8.5.3.

## 6. Deferred / open

- **Q30:** the revoke-speaker reason is validated but not stored, because there is no column. It is decided by Product.
- `GET /admin/users/{id}` counts (registrations, managed events) come in Phases 3/4.
- The public speaker profile's "past speaker of a non-draft event" rule comes in Phase 3, along with TC-SPK-CON-01 (a)/(c) (publish vs revoke).
- MINOR from review-a: `CONSTRAINT_ERRORS` ignores the SQLSTATE. Add the SQLSTATE when the first non-`23505` row arrives (Phase 3/4).
- `tests/security/mod.rs`, `src/data/mod.rs` and `src/initializers/mod.rs` are still CRLF from Phase 1. This is cosmetic.
