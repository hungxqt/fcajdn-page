# Phase 1 final integration review

Reviewed: HEAD `6cb175d` (commits `edab647`, `6cb49ad`, `d291884`, `7bd9e9c`, `6cb175d`), `REPORT.md`, `verification-notes.md`, the `docs/SYSTEM_DESIGN.md` diff in `6cb175d`, the recorded test log `target/verify-test.log`, and the ws-A..D review verdicts (all APPROVED, no findings). I did not re-run the suites.

## Evidence checked

- **Test run.** `target/verify-test.log` (13/11/2026 12:44) has lib `30 passed; 0 failed; 0 ignored` and `tests\mod.rs` `99 passed; 0 failed; 0 ignored; 0 filtered out; finished in 85.69s`, with 129 `... ok` lines. These match REPORT section 5 and the `6cb175d` commit message. Every test that REPORT maps to an acceptance criterion is in the log as `ok`: TC-AUTH-01..05, TC-AUTHMAIL-01/02, TC-AUTH-STALE-01..05, TC-QUEUE-RETRY-01, `requests::jwt::*` (9), `security::payload::*`, `workers::mailpit::*`, and the `v12_`/`v13_`/`v16_` tests. The Mailpit test fails instead of skipping when Mailpit is down (`tests/workers/mailpit.rs:1-2`), and no test returns early when infrastructure is missing.
- **fmt, clippy, migrations, doctor, live run, queue payload.** The results are recorded with commands and outputs in REPORT section 5, `verification-notes.md` and the `6cb175d` message. The live run covers `/_ping`, `/_health` and `/_readiness`, then register, the Mailpit API, verify, login (`expires_in=86400`), reset, old JWT 401, logout-all and 401 again. The `pg_loco_queue` query shows priority 100, keys `kind`/`user_id`/`generation` and 0 rows matching token, `@`, `http` or 43-character patterns.
- **V1, V2, V3, V12, V13, V16.** Each has a source citation for loco-rs 1.3.1 (file and line) and a named test that passed, or for V2 the generator command and its output. The discrepancies are documented: the `error` key on failed rows (V1), the `"1.3"` requirement pinned to `=1.3.1` with no template prompt (V2), no auto `updated_at` (V3), 404/405/408 outside `ErrorDetail` (V12), and `perform_later_unique` storing priority 0 (V13). `mailer::template` being `pub(crate)` is also documented.
- **REPORT.md.** It has all eight required sections plus a section 16 criterion-to-evidence table. Its numbers match the log and the notes.
- **Design doc diff (`6cb175d`, +50/−26).** The diff adds section 0.4, notes in 0.3, 5.7, 5.8, 6.1, 8.1 and 10.6, a status row in section 16 and a status column in 18.3. All edits are verification results, discrepancies or Phase 1 status, and nothing is redesigned. The confirmed decisions Q2, Q27, Q28/Q29, Q3 and Q6/12/14/22 are recorded in 18.0.
- **Constraints.**
  - `loco-rs = { version = "=1.3.1" }` in `Cargo.toml`.
  - Compose has only `postgres:17` and `axllent/mailpit:v1.33.1`, so no extra infrastructure was added.
  - The only tracked env file is `.env.example`. `.env` and `.env.*` are git-ignored. `config/production.yaml` reads every secret through `get_env` with no default. The JWT secrets in the dev and test configs are fake, labelled base64 strings.
  - No speaker, event, registration or outbox code exists. "speaker" appears only in the `Role` enum and the CHECK constraint (Phase 2 readiness), and there is no publication path.
  - `rust-toolchain.toml` sets `1.95.0`.

## Non-blocking notes

- **CI never ran.** The "CI xanh" deliverable is unconfirmed because the repo has no remote. CI is not one of the section 16 acceptance criteria or the mandatory checks, and REPORT section 7 and the design doc status row state the gap. The same commands were run locally.
- **Caveats recorded in REPORT section 7:**
  - Loco logs SMTP error text at `error` level.
  - `subscribe_event_announcements` is not stored until Phase 5.
  - The password and name bounds are constants rather than settings.
  - The production config was verified in ws-A only.

## Blockers

None.
