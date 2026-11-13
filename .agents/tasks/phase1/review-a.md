# Review: Phase 1 Workstream A (project foundation)

Scope reviewed: commit `edab647` (`phase1 ws-A: ...`, the only `phase1 ws-A` commit), working tree clean (`git status --porcelain` empty). Checked against the brief, PLAN.md section 1, 2.1/2.2/2.3/2.5, 3 (ownership), 4 (A1–A7 and WS-A acceptance), design 5.1, 13.3, 14.5. Suites were not re-run; evidence was read from the commit message and `verification-notes.md`.

## Evidence

- **loco-rs pin:** `Cargo.toml:13` `loco-rs = { version = "=1.3.1", default-features = false }`; `migration/Cargo.toml:12` uses `workspace = true`; `Cargo.lock` resolves `loco-rs 1.3.1`. V2 note records the generated `"1.3"` requirement before pinning and the `cargo tree` output.
- **Toolchain:** `rust-toolchain.toml` channel `1.95.0` with the working host `x86_64-pc-windows-msvc` in a comment; `rustup show active-toolchain` and `rustc -vV` output recorded. The plan's "try gnu first" was not followed; the deviation and its reason are recorded, and msvc builds and tests pass, so it does not affect the requirement to record the toolchain that builds.
- **Scaffold / V2:** command `loco new --db postgres --bg queue-postgres --assets none --os windows`, output and the `wizard.rs` `start()` early-return reference are recorded. Layout matches design 5.1 for Phase 1 (`settings.rs`, `errors.rs`, `authz/mod.rs`, `extractors/valid_json.rs`, `services/mod.rs`, `workers/mod.rs`). `downloader.rs` is deleted and has no registration in `src/app.rs`.
- **Compose:** `postgres:17` on 55432 with healthcheck and named volume, test databases created by an inline `configs:` init script (documented deviation from the bind-mounted SQL file, verified with `\l`); Mailpit pinned `v1.33.1` with healthcheck.
- **Configs:** all four files define every `settings:` key of PLAN 2.5. `AppSettings::from_config` fails on a missing block, because Loco 1.3.1 `Config::settings` (`src/config/mod.rs:142-147`) substitutes `{}` and the required fields then fail to deserialize. Production has no defaults for the 11 required variables; the missing-variable failure (`HOST`) and the V8 CORS rendering are recorded. Dev/test values match 13.4/2.13 (dev BackgroundQueue on Postgres, reaper 10 min, retention 7/7/30, Mailpit 1025 `tls: none`; test ForegroundBlocking, stub mailer, recreate/truncate, 25 connections; test_queue per 2.13).
- **Secrets:** `git grep -nI -E "(JWT_SECRET|PASSWORD)=" -- . ':!*.example' ':!docs/*' ':!.agents/*'` only matches `PGPASSWORD=loco` in the CI service step (local throwaway credential). The JWT secrets in dev/test/test_queue decode to "dev-only-fake-..." / "test-only-fake-..." placeholders. `.env.example` has placeholders only. `.env`, `.env.*` and `*.local.yaml` are ignored, and none are tracked. Loco 1.3.1 does not auto-load `.env` (no `dotenv` in its source).
- **Contract modules:** `AppError` variants, `status()`, `code()`, `validation()`, `from_validation_errors()` (drops `value`, unit-tested), `From<AppError> for loco_rs::Error` per the 2.1 table, `From<DbErr>` → `Internal` with a WS-D note, `From<ModelError>`, `From<loco_rs::Error>`, `db_sqlstate`, empty `CONSTRAINT_ERRORS`; `Role`/`AccountStatus`/`Actor` per 2.3; `ValidJson`/`ValidQuery` and serde helpers per 2.2; `after_context` stores `Arc<AppSettings>` in `shared_store`.
- **CI:** jobs fmt, clippy `-D warnings`, test (postgres:17 and Mailpit services, queue DB creation, env URLs), security (cargo-audit + cargo-deny via `taiki-e/install-action`), toolchain `dtolnay/rust-toolchain@1.95.0`. The deprecated template workflow is replaced. CI has not been executed remotely, and the commit and report say so.
- **Recorded checks (commit message):** fmt exit 0; clippy exit 0; `cargo test --workspace` 14 lib + 26 integration passed; compose healthy; doctor clean after first boot; `/_ping`, `/_health`, `/_readiness` 200; cargo audit exit 0 with one scoped ignore (RUSTSEC-2026-0459, lockfile-only crate, documented); cargo deny all ok with one scoped ignore (RUSTSEC-2024-0449, documented).

## Non-blocking notes for later steps

- V9 preflight on `/api/v1/auth/login` is deferred because WS-A does not own that route. The reason is documented, and WS-B or the integration step must repeat the preflight.
- `.env.example` omits `UNSUBSCRIBE_TOKEN_SECRET` (design 13.3). That is a Phase 5 secret that no Phase 1 config reads, so it is consistent with the Phase 1 production subset. Phase 5 should add it.
- `config/test.yaml` honours `DATABASE_URL` (as planned) and has `dangerously_recreate: true`. If a shell exports `DATABASE_URL` pointing at the development database, `cargo test` recreates that database. The README could warn about this.

## Blockers

None.
