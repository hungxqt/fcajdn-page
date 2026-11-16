# Task: implement v1.4 approval-based attendee registration

Source of truth: `docs/SYSTEM_DESIGN.md` (v1.4, status Proposed). Read first: 0.11, 2.3.5, 2.5, 6.5.1, 6.11.8, 6.14, 7.10.1, 8.7, 8.12, 9.5, 9.9.1, 9.10, 10.15, 13.4.4, 15.3.9, 15.7.4, 16.7, 19.2.4, 19.3.6. Also read `AGENTS.md` and `.claude/skills/loco/`.

## Authorization
Gate G1 is waived by the user. Use the documented defaults for Q52–Q60 (18.2.3). Implementation is authorized.

## Order (strictly sequential, 16.7)
R1 schema/model -> R2 service/concurrency -> R3 API/views -> R4 notifications -> R5 frontend/ops.
Do not start a phase until the previous one meets its acceptance criteria (tests named in 16.7 and 15.3.9).
R1..R3 must ship in one release (14.6): a v1.3 binary must never run on the v1.4 schema.

## Core rules
- Submitting an application NEVER changes `registered_count`. Only approval does `+1`; only cancelling a `registered` row does `-1`.
- New table `attendee_applications` (19.2.4); every reapplication creates a new participation row. Never reactivate a `cancelled` or `rejected` row.
- Lock order: events -> event_participations -> attendee_applications -> users -> outbox insert (5.6, 6.11.8).
- Admin cannot approve or reject their own application (403, checked before status checks).
- `reason` and `review_note` must never appear in public DTOs, emails, outbox payloads or logs.
- Legacy attendee rows get no fabricated application or approval metadata.
- Never edit an already-applied migration. New migrations only: `m20261401_...` (R1), `m20261402_...` (R4).
- Generate files with `cargo loco generate` where applicable.

## Do not
- Do not modify `docs/SYSTEM_DESIGN.md` except to update status labels for what you actually verified.
- Do not commit or push.
- Do not report a check as passed unless you ran it.

## Per phase
`cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (plus Vitest for R5). Report what ran, what failed, what was skipped.
