# v1.7 — Attendee Fallback & Waiting List: report (2026-11-17)

Branch `feat/v1.7-waitlist-fallback` (local, not pushed, not merged):
af4cbe8 ws-1 schema · 9ccc56e ws-2 notifications · f75c2b4 ws-3a services · 3e5e04f ws-3b API/views ·
ab8687a ws-4 concurrency/e2e/reconciliation · 3d4d246 ws-5 frontend · c02f286 design doc.

## Verification (run locally, Windows + PG-17 Docker)
- cargo fmt --all -- --check: clean
- cargo clippy --all-targets -- -D warnings: clean
- cargo test: 0 failed — lib 181 (1 ignored), bin 2, e2e 315, integration 598
- frontend: npm run lint, npx tsc -b, npm test (16 files / 130 tests), npm run build: all pass

## Review
Opus review of ws-1..3a: no BLOCKER; M1 (lock-order inversion in auto-promotion) fixed in ws-3b;
m1/m2/m4/m5 fixed or documented; test gaps 1–5 covered. m3 (NOT VALID pattern on 5 CHECKs) deferred.

## Pending
V76 manual browser walkthrough; V77 EXPLAIN ANALYZE at scale; real SES; release rehearsal
(`deploy/release.sh --maintenance`) for m20261701/1702; merge + deploy.
