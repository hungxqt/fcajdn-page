# Runbook: Event Tickets & Admin Check-in

Matches `docs/SYSTEM_DESIGN.md` (sections `0.16`, `0.17`, `1.10`, `1.11`, `2.10`, `2.11`, `5.11`, `5.12`, `6.18`, `6.19`, `8.22`, `8.23`, `11.22`, `11.23`, `14.12`, `14.13`, `15.12`, `15.13`, `16.11`, `16.12`, `18.9`, `18.10`, `19.2.7`, `19.2.8`, `19.3.8`, `19.3.9`), `docs/UI_DESIGN/DESIGN.md`, `docs/superpowers/plans/2026-11-17-ticket-check-in.md`, and `docs/superpowers/plans/2026-11-17-attendance-and-no-show-insights.md`.

---

## 1. Scope: Explicit User Requirements vs Proposed Release Defaults

To keep operational decisions transparent, this runbook distinguishes the **explicit user requirements** from the **proposed defaults** adopted for this first Ticket & Check-in release (`v1.8`):

| Category | Rule | Origin |
|---|---|---|
| Participant tickets | Confirmed attendees and approved speakers receive an event ticket containing both a scannable QR code and a human-readable ticket ID. | **Explicit user requirement** |
| Admin check-in section | Admins have a dedicated phone-friendly check-in section supporting both phone camera QR scanning and manual ticket ID entry. | **Explicit user requirement** |
| Eligibility for ticket issuance & admission | Attendees receive a ticket only when `status = 'registered'`; speakers receive a ticket only when `status = 'approved'`. `pending`, `rejected`, `cancelled`, and `withdrawn` participations are never eligible for admission. | **Proposed default** |
| Delivery channel | Tickets are viewed in-app (`/me/participations` and `/me/submissions/:submissionId` → `/me/participations/:participationId/ticket`). Screenshots and printed pages scan normally; server-side PDF generation and email QR attachments are not included in this release. | **Proposed default** |
| Event location types | All event location types (`offline`, `online`, `hybrid`) issue tickets and support admin check-in. Automatic meeting-platform attendance sync is out of scope. | **Proposed default** |
| Check-in window | Check-in opens **2 hours before `starts_at`** and closes **at `ends_at`**: half-open UTC interval `[starts_at - 2 hours, ends_at)` evaluated against live event dates on a `published` event. No per-event window configuration or late-admission override in this release. | **Proposed default** |
| Single admission per person per event | At most one check-in record per `(event_id, user_id)` across roles and reapplication history. No checkout, undo, bulk check-in, ticket transfer, guest pass, or participant self-check-in. Scans recorded offline against the downloaded check-in pack wait in an encrypted queue on the device and are admitted only when the server accepts the sync (section 5.2, ADR-056). | **Proposed default** (offline queue: 2026-11-18 plan, ownership rules: ADR-056) |
| Immediate admission & visual verification | Valid QR scan or manual ID submission records admission immediately (`201` new / `200` duplicate) and displays the participant's **name** and **role** for staff to compare with the person present. | **Proposed default** |

---

## 2. Ticket Availability, Format & Participant Access

1. **Issuance lifecycle**:
   - **New approvals**: `event_tickets::Model::issue_in_tx` issues one durable ticket inside the same PostgreSQL transaction as attendee approval (`API-50`, `src/services/participation.rs`) or speaker approval (`API-40`, `src/services/speaker_submissions.rs`). Approval retries reuse the existing ticket; if ticket issuance fails, the entire approval transaction (status, counters, outbox) rolls back atomically.
   - **Existing events**: `cargo loco task backfill_event_tickets` issues missing tickets in batches of 200 for active users with `attendee/registered` or `speaker/approved` participations on `published` events where `ends_at > now()` (upcoming and ongoing events), with zero email fan-out.
   - **Pure reads**: `GET /api/v1/me/participations/{participation_id}/ticket` (`API-70`) never mints or rotates a ticket ID on refresh.
2. **Canonical format**:
   - **Canonical `ticket_id`**: 20 uppercase hexadecimal characters generated from 10 `OsRng` bytes (`^[0-9A-F]{20}$`, 80 bits of entropy), preserving leading zeroes.
   - **Readable display**: 5 groups of 4 characters (`7A2F-9C10-BD63-E084-52AC`) with a 1-tap copy button.
   - **QR payload**: exact versioned string `EH1:<20-char-ticket_id>` (for example `EH1:7A2F9C10BD63E08452AC`), rendered locally in the SPA as a black-on-white `<QRCodeSVG>` (`>= 240px` on roomy screens, 4-module quiet zone, no center logo) and embedded on approval emails by `src/services/ticket_qr.rs` as an in-memory integer-scaled grayscale PNG (`EcLevel::M`, 4-module quiet zone, ~320x320 px, black-on-white). It contains **no URL, JWT, email, or PII**.
3. **Where participants open or receive their ticket**:
   - **Approval email (`attendee_application_reviewed` / `speaker_submission_reviewed` with approved decision)**: `SendEmailNotificationWorker::recheck_and_render` resolves the existing `event_tickets` row under live eligibility checks, renders the QR PNG in memory, and sends `multipart/alternative` -> [`text/plain`, `multipart/related` -> (`text/html`, inline `image/png` with `Content-Disposition: inline` and non-sensitive `Content-ID`)]. Approved attendees and speakers can present the email QR image or grouped Ticket ID directly at registration without logging in. Rejections and canceled/revoked/ended participations never receive QR emails, and worker retries reuse the same existing ticket (`missing_event_ticket` fails cleanly without issuing in the worker).
   - **Tham gia của tôi (`/me/participations`)**: `"Xem vé"` button on `registered` attendee rows, `approved` speaker rows, and historical rows that already had a ticket issued.
   - **Chi tiết đơn trình bày (`/me/submissions/:submissionId`)**: `"Xem vé"` link using the owner DTO's `participation_id` UUID (never `submission.id`).
   - **Admin Preview & Test-send (`API-103` / `API-104`)**: Uses fixed demonstration constants (`DEMO_PREVIEW_TICKET_ID_DISPLAY = "DEMO-NOTV-ALID-QR00-PRVW"`, `DEMO_PREVIEW_QR_PAYLOAD = "PREVIEW-NOT-A-VALID-TICKET"`), guaranteed rejected by `API-71` check-in (`400 validation_failed`) and never querying or minting real `event_tickets`.
   - **Upcoming before doors open**: Eligible tickets are visible immediately after approval (showing the check-in opening time `starts_at - 2h`) so participants can save or print them ahead of arrival.
   - **Cancelled / withdrawn / ended state**: If a participation or event later becomes ineligible (`admission_status = "ineligible"`), `API-70` still returns the ticket record to its owner for history, but the UI **hides the QR code**, displays the `blocked_reason`, and retains the readable ID and any prior `checked_in_at` timestamp. Unissued `pending` rows return `409 ticket_not_issued` and show a clear application-status notice rather than a blank QR.

---

## 3. Two-Hour Check-in Window Rules

- **Exact formula**: Admission via `POST /api/v1/admin/events/{event_id}/check-ins` (`API-71`) is permitted **only** when:
  1. `events.status = 'published'`, **and**
  2. `events.starts_at - interval '2 hours' <= now() < events.ends_at` (evaluated in PostgreSQL / backend UTC time under `events FOR UPDATE`).
- **Boundary behavior**:
  - `now < starts_at - 2h` → rejected with `409 check_in_unavailable` (`errors.reason = "not_open"`).
  - `now == starts_at - 2h` → **allowed**.
  - `now < ends_at` → **allowed**.
  - `now >= ends_at` → rejected immediately with `409 check_in_unavailable` (`errors.reason = "ended"`), even if the periodic `complete_past_events` scheduler job has not yet marked the event `completed`.
  - `draft`, `cancelled`, or `completed` events → rejected with `409 check_in_unavailable` (`errors.reason = "not_published" | "cancelled" | "completed"`).
- **Live schedule updates**: Because the window is computed from live `events.starts_at` and `events.ends_at` (and exposed as `check_in_opens_at` / `check_in_closes_at`), rescheduling an event via `API-32` shifts the check-in window automatically without reissuing tickets.
- **Closed-event inspection**: Admins can still select past, upcoming, or cancelled events on `/admin/check-in` to inspect `GET /api/v1/admin/events/{event_id}/check-ins` (`API-72`) attendance history and role totals while admission controls explain why check-in is closed.

---

## 4. Admin Door Workflow (`/admin/check-in`)

1. **Open Check-in**:
   - Sign in as an active `admin` on a phone (over HTTPS) or laptop and open **Check-in** (`/admin/check-in`), or tap **Check-in** on `/admin/events/:eventId` (which preselects `/admin/check-in?event_id=<uuid>`; never put `ticket_id` in URLs).
2. **Confirm Selected Event & Window**:
   - Verify the prominent event header shows the expected **event title**, **date/time** (`vi-VN`, Vietnam time), and **check-in window** status before admitting guests.
3. **Option A — Phone Camera QR Scan**:
   - Tap **"Bật camera"**. Only then does the browser request rear-camera access (`preferredCamera: 'environment'`, `playsInline`, `muted`, no microphone).
   - Point the camera at the guest's screen or printed QR (`EH1:...`).
   - As soon as one `EH1:` QR is accepted, scanning pauses synchronously and submits `API-71` (`{"method": "qr", "qr_payload": "..."}`).
   - Read the result banner (`role="status"`), verify the **participant name** and **role badge** (`Người tham dự` / `Diễn giả`) against the person standing at the door, then tap **"Quét vé tiếp theo"** for the next guest.
4. **Option B — Manual Ticket ID Entry (No Camera Required)**:
   - Type or paste the 20-character Ticket ID (grouped `7A2F-9C10-BD63-E084-52AC` or ungrouped `7a2f9c10bd63e08452ac`; lowercase, spaces, and hyphens are normalized automatically, preserving leading zeroes) into the labelled input field (`maxLength=64`, spellcheck/autocorrect off).
   - Tap **"Check-in"** (or press `Enter`) to submit `{"method": "manual", "ticket_id": "..."}`.
5. **Attendance Summary & History**:
   - Below the result card, review event-wide summary counters (`checked_in_total`, `checked_in_attendees`, `checked_in_speakers`), filter recent check-ins by role (`attendee` / `speaker`), or tap **"Làm mới"** to refresh when multiple admins are staffing separate doors.

---

## 5. Duplicate Handling, Timeouts & the Offline Queue

### 5.1 Duplicate Scans & Multi-Admin Races
- **First valid admission**: Inserts one row in `event_check_ins` and returns **`201 Created`** with `result: "checked_in"` → UI shows **"Check-in thành công"**.
- **Subsequent scan or manual entry (same admin or second admin)**: Enforced by `UNIQUE (ticket_id)` and `uq_event_check_ins_person UNIQUE (event_id, user_id)` under `events FOR UPDATE`. Returns **`200 OK`** with `result: "already_checked_in"` and the **original** `checked_in_at`, original `method`, and original `checked_in_by` → UI shows **"Đã check-in"** with the original check-in time (never overwriting the original audit receipt).
- **Cross-ticket / reapplication deduplication**: If a participant checked in, cancelled, reapplied, and received a second approved ticket for the same event, scanning the new valid ticket still returns `200 already_checked_in` referencing their original event attendance.
- **Wrong-event ticket**: Scanning a valid ticket from Event A while Event B is selected returns `404 ticket_not_found` — identical to an unknown code, leaking zero information about Event A or its participant.

### 5.2 Network Timeouts & the Offline Queue
- **Online, no optimistic admission**: while the device is online, `/admin/check-in` never shows a "checked in" state before PostgreSQL commits.
- **Timeout / dropped connection recovery (online)**:
  - `POST /api/v1/admin/events/{event_id}/check-ins` runs with `retryOnTransient: false` so staff remain in explicit control at the door.
  - If mobile data drops or requests time out, the UI displays: **"Chưa xác nhận kết quả. Thử lại cùng mã vé."** while keeping the selected event and ticket credential ready.
  - Staff simply taps retry with the **same ticket**:
    - If the first request never reached commit, the retry records the admission (`201 checked_in`).
    - If the first request committed just before the response was lost, server idempotency returns `200 already_checked_in` with the exact timestamp just recorded.
  - If the proxy/server returns `429` or `503` with `Retry-After`, wait the indicated seconds before retrying.
- **Offline (check-in pack downloaded)**: with **Download offline pack**, the desk verifies codes against the encrypted attendee list on the device and queues the scan ("Queued offline · pending sync"). It does this when the browser is offline, and also when an online request ends without a confirmed result while the pack is on the device. The queue is the account's own (ADR-056):
  - Each pending check-in is encrypted for the account that scanned it and holds only the ticket credential, its hash, the method and the scan time; no attendee name or email.
  - It syncs (`POST /api/v1/admin/events/{event_id}/check-ins/sync`) only through a currently valid session of that account, with the account's current check-in permission and an open sync window. The server records `checked_in_by` = that account, `checked_in_at` = the scan time and `synced_at` = the sync time.
  - It leaves the device in exactly three ways: the server answered it in a sync, its owner discarded it, or its sync deadline passed (24 h after the event ends, measured on the server's clock: offline, a record past its deadline is hidden from sync and deleted after the next server answer; the server answering `check_in_window_closed` from the sync endpoint ends it too). Signing out, switching accounts, a session that expired or was revoked, a browser restart, a kiosk "Clear attendee list & sign out" and another account signing in never delete it.
  - After a sign-out, a switch or a session end, the records wait. They sync as soon as the same account signs in again on this device (admins and event staff sign in at full strength). No other account sees how many there are, and none can sync, discard or take them over.
  - The attendee list itself is session-bound: it is deleted when the session ends, when the account signs out or switches away, and when check-in closes. Download it again after signing in.
- **Before signing out or switching with pending check-ins**: the account menu asks first. Online, **Sync now and sign out** (or **Sync now and switch**) is the default; **Sign out and keep them** / **Switch and keep them** keeps them for later; **Discard and sign out** deletes them. Offline, syncing and discarding are unavailable.
- **Discard (owner only, online)**: **Discard check-ins** on the desk asks twice; the second dialog states the count ("Permanently delete N check-ins recorded offline for <event>?"). The server records `check_in.offline_discarded {count}` in the admin audit log and the device deletes the records only after it answers `204`. Discarded attendees are not checked in.
- **Deploy timing**: deploy (or roll back) outside every event's window from check-in opening until its sync deadline. If that cannot be avoided, sync every device before it reloads the new version.

---

## 6. Ticket-Sharing Limitation & Door Dispute Procedure

- **What the server guarantees**: Cryptographic randomness (80-bit `OsRng` `ticket_code`) prevents guessing IDs, and `(event_id, user_id)` uniqueness prevents one ticket or one account from creating multiple attendance records.
- **What a QR code cannot prove by itself**: A screenshot or forwarded `ticket_id` does **not** prove physical identity. If Participant X forwards their screenshot to Person Y and Person Y arrives first, the server sees a valid eligible ticket and records `201 checked_in` under Participant X's name. When Participant X arrives later, scanning the same ticket returns `200 already_checked_in` with the earlier timestamp and staff name.
- **Door staff procedure**:
  1. Always compare the **participant name** and **role** (`Attendee` vs `Speaker`) shown on the check-in result card with the person present.
  2. When **"Đã check-in"** appears unexpectedly for a guest claiming they just arrived, check the original `checked_in_at` time and verify the guest's identity against their account profile / photo ID per event organizer policy before admitting or escalating to the event lead.

---

## 7. HTTPS Requirement, Production Headers & Camera Permission Recovery

### 7.1 Mandatory Browser & Deployment Preconditions
1. **HTTPS Secure Context**: Mobile browsers (`getUserMedia`) strictly require `https://` (except `http://localhost` on desktop dev). Opening `http://<LAN-IP>:5150` on an iPhone or Android phone **will always disable camera access**; always use a trusted HTTPS domain/staging URL for phone testing and door operations.
2. **Production CSP & Permissions-Policy (`config/production.yaml` / reverse proxy)**:
   - `Cache-Control: no-store` is set on all `API-70..72` responses.
   - `Content-Security-Policy` keeps `script-src 'self'` and `style-src 'self'` (no `unsafe-eval`, no wildcard origins, no external QR endpoints). Because `qr-scanner` constructs its fallback Web Worker via `Blob` (`URL.createObjectURL(new Blob(...))`) whenever native `BarcodeDetector` is unavailable (e.g., iOS Safari or Firefox), `config/production.yaml` includes `worker-src 'self' blob:` in `Content-Security-Policy`.
   - `config/production.yaml` also sets `Permissions-Policy: "camera=(self), microphone=()"` under `server.middlewares.secure_headers.overrides` (ensure no upstream reverse proxy overrides this with `camera=()`), allowing same-origin rear-camera QR scanning while keeping microphone access disabled.

### 7.2 Recovering from Denied or Stuck Camera Permissions
If an admin tapped *"Don't Allow"* / *"Block"* or the camera fails to open:
- **Immediate workaround (zero downtime at the door)**: Use the **Manual Ticket ID** input right below the camera panel — every ticket displays its 20-character ID (`XXXX-XXXX-XXXX-XXXX-XXXX`) beneath the QR code.
- **iOS Safari recovery**:
  1. Tap the **`aA`** or **Page Settings** icon in Safari's address bar → **Website Settings** (`Cài đặt trang web`).
  2. Set **Camera** (`Máy ảnh`) to **Allow** (`Cho phép`). (If still blocked globally: iOS **Settings → Safari → Camera → Ask / Allow**, and ensure **Settings → Privacy & Security → Camera** allows Safari.)
  3. Reload `/admin/check-in` and tap **"Bật camera"**.
- **Android Chrome recovery**:
  1. Tap the **tune / lock icon** to the left of the URL in Chrome's address bar → **Permissions** (`Quyền`).
  2. Switch **Camera** (`Máy ảnh`) to **Allow** (`Cho phép`).
  3. Tap **"Bật camera"** on `/admin/check-in` (the app never spam-prompts automatically after a denial).
- **Background / lock-screen behavior**: Locking the phone, switching browser tabs (`visibilitychange`), changing the selected event, leaving `/admin/check-in`, or logging out automatically destroys the active camera stream so the camera indicator turns off and battery is saved. Tap **"Bật camera"** when ready to scan again.

---

## 8. Historical Attendance Semantics

- **Append-only audit table**: `event_check_ins` stores `ticket_id`, `event_id`, `user_id`, `checked_in_by`, `checked_in_at`, and `method` (`qr` | `manual`). Rows are never updated or deleted during normal operations.
- **Decoupled from registration status & capacity**:
  - Checking someone in **does not** mutate `event_participations.status` (there is no `checked_in` participation status) and **never** increments or decrements `events.registered_count` or `events.approved_speaker_count`.
  - `API-72` `summary` (`checked_in_total`, `checked_in_attendees`, `checked_in_speakers`) reflects **historical physical/admin attendance** for the event (role derived from the ticket's participation), not current active registration capacity.
- **Post-check-in cancellation, speaker revocation, suspension, or self-deactivation**:
  - If a participant checks in and later cancels their registration (`API-20`), withdraws their speaker submission (`API-25`), has their approved talk revoked by an Admin (`API-98`, `approved -> revoked`), has their account suspended (`API-45`), or closes their own account (`API-95`, `status = 'deactivated'`), their historical `event_check_ins` row **remains intact and counted** in `API-72`, while any subsequent attempt to check in again with an ineligible/revoked ticket or inactive account is blocked (`409 participation_ineligible` / `409 participant_suspended`).
- **Venue Security Desk CSV Guest-List Export (`v1.11` Wave 2, `API-97`)**:
  - When a physical venue or office building requires an offline security-desk roster ahead of or after an event, Admins can export `GET /api/v1/admin/events/{event_id}/roster.csv` (`include=confirmed` default or `include=all`) from `/admin/events/:eventId` (`"Xuất CSV khách mời"`), emitting UTF-8 BOM + OWASP formula-injection-sanitized RFC 4180 CSV containing `name,email,participation_type,status,effective_status,topic_title,ticket_code,checked_in_at,registered_at` (`Cache-Control: no-store`, `X-Content-Type-Options: nosniff`).

### 8.1 Phase 2 Companion: Admin Attendance History & Cutover-Safe No-Show Insights (`v1.9` Wave 1 Feature 4)

Building directly on `event_tickets` and `event_check_ins`, Wave 1 Feature 4 (`docs/superpowers/plans/2026-11-17-attendance-and-no-show-insights.md`) adds a leading-`user_id` composite index (`ix_event_check_ins_user_time ON event_check_ins (user_id, checked_in_at DESC, id DESC)`) and surfaces attendance reliability across Admin review workflows:

1. **Four-Condition Cutover-Safe & Unscanned-Event-Safe `no_show` Rule (Zero False Positives)**:
   A past participation (`ep`) is counted in `tracked_completed_registered_count` — and counted in **`no_show_count`** when lacking a matching `(event_id, user_id)` row in `event_check_ins` — **if and only if all 4 conditions hold**:
   - **(1) Confirmed Attendee Seat**: `ep.participation_type = 'attendee' AND ep.status = 'registered'` *(applicants who cancelled before the event starts freed their seat and are **never** counted as no-shows; `pending` and `rejected` rows, including an Admin-revoked row, are excluded; the curated tracking page `API-218` counts cancellations after approval separately)*.
   - **(2) Completed Event**: `e.status = 'completed'` *(upcoming, ongoing `published`, and `cancelled` events are never counted toward `no_show_count`)*.
   - **(3) Post-Cutover Issued Ticket**: `EXISTS (SELECT 1 FROM event_tickets t WHERE t.participation_id = ep.id)` *(excludes every historical event completed before `v1.8` ticket issuance existed, since `backfill_event_tickets` only backfills events with `ends_at > now()`)*.
   - **(4) Door Check-in Operated at Event**: `EXISTS (SELECT 1 FROM event_check_ins ci_any WHERE ci_any.event_id = e.id)` *(proves staff actually ran check-in for that event — ensuring online webinars or in-person meetups where staff never opened `/admin/check-in` **never** falsely mark 100% of registrants as no-shows)*.
   - **Role-switch / re-registration safety**: Because `event_check_ins` enforces `uq_event_check_ins_person (event_id, user_id)`, if a user checked in at `event_id` via an earlier ticket or as an approved speaker, `ci.id IS NOT NULL` holds for `(event_id, user_id)` and they are never counted as a no-show on that event. `no_show_count <= tracked_completed_registered_count` always holds.
2. **Admin Endpoints & Additive DTOs (Strictly Admin-Only)**:
   - **`API-77` (`GET /api/v1/admin/users/{user_id}/attendance?outcome=all|checked_in|no_show&page=1&page_size=20`)**: `RequireAdmin`, `Cache-Control: no-store`. Returns paginated confirmed participations (`attendee/registered` or `speaker/approved`) on non-draft events where the user either checked in (`outcome: "checked_in"`) or held a tracked completed attendee registration without checking in (`outcome: "no_show"`), ordered by `(COALESCE(ci.checked_in_at, e.starts_at) DESC, ep.id DESC)`. Unknown `outcome` returns `400 validation_failed` (`field: "outcome"`, `code: "invalid_outcome"`).
   - **`API-44` (`GET /api/v1/admin/users/{user_id}`)**: `AdminUserDetailView` adds top-level `attendance_summary: { checked_in_attendee_count, checked_in_speaker_count, tracked_completed_registered_count, no_show_count, last_checked_in_at }` computed inside the same `REPEATABLE READ READ ONLY` transaction.
   - **`API-50..53` (`AdminRegistrationView`)**: adds **top-level** `applicant_attendance: { checked_in_count, tracked_completed_registered_count, no_show_count }` (batch-loaded in 1 SQL round-trip per page via `batch_user_attendance_summaries`, keeping `ApplicantBrief` / `user` sub-objects unchanged).
   - **`API-36` (`GET /api/v1/admin/events/{event_id}/registrations`)**: `AttendeeView` adds `checked_in_at: Option<String>` and `check_in_method: Option<String>` (`"qr" | "manual" | null`); `AttendeeSummary` adds `checked_in: i64` (total `attendee` check-ins on that event).
3. **Operational & Privacy Policy**:
   - Attendance summaries and `no_show_count` are **strictly Admin-only** (never exposed on public `API-14..16` or `/me/*` DTOs).
   - Reliability badges on `/admin/registrations*` are **purely informational** for human Admin curation; they never auto-reject applicants, alter `registered_count`, or reduce `max_applications_per_event`.

---

## 9. Production Rollout Sequence & Zero-Missing-Ticket Reconciliation

Because `event_tickets` and `event_check_ins` are **strictly additive** tables (and `participation_id` on owner `SpeakerSubmissionView` + `API-70..72` are additive API extensions), rollout follows an online **expand → deploy backend → backfill → drain & rerun → reconcile → expose UI** sequence:

### Step 1 — Pre-Flight Disposable Database Migration Check (Staging / CI Only)
Verify the new migration applies cleanly (`up`), rolls back cleanly (`down`), and re-applies (`up`) on an isolated **disposable** PostgreSQL database without breaking schema parity:
```powershell
# Disposable dev/test DB only — NEVER run `down` on production!
cargo loco db status
cargo loco db down
cargo loco db migrate
```

### Step 2 — Apply Additive Schema Migration in Production
Run the forward-only migration `m20261117_150421_add_event_tickets_and_check_ins` (appended as the 20th migration in `migration/src/lib.rs`) as `app_owner` (via `./deploy/release.sh` or migration runner) to create `event_tickets` and `event_check_ins` (with `ON DELETE RESTRICT`, `ticket_code ~ '^[0-9A-F]{20}$'`, `uq_event_check_ins_person`, and `ix_event_check_ins_event_time`) and apply `deploy/postgres/harden.sql` grants.

### Step 3 — Deploy Backend Issuance & Protected APIs (`API-70..72`)
Deploy the updated `api` and `worker` containers so all **new** attendee (`API-50`) and speaker (`API-40`) approvals atomically issue `event_tickets` rows. Keep the new frontend routes/buttons unannounced (or behind the staged frontend activation) until Step 6 reconciliation returns `0`.

### Step 4 — Run Backfill in Dry-Run Mode
Inspect how many existing eligible participations (`attendee/registered` and `speaker/approved` of `active` users on `published` events with `ends_at > now()`) need tickets:
```bash
cargo loco task backfill_event_tickets dry_run:true
```
Confirm `0` database errors and review the candidate count (`scanned`, `would_issue`, `missing_after`).

### Step 5 — Run Live Backfill, Drain Old Processes & Re-Run Backfill
1. Execute live backfill (processes in ascending `participation.id` batches of 200 under global lock order `events → event_participations → users`, zero email fan-out):
   ```bash
   cargo loco task backfill_event_tickets
   ```
2. Confirm **zero pre-v1.8 `api` or `worker` processes** remain running (`docker compose ps` / `pg_stat_activity`) so no older binary can approve a participation without issuing a ticket.
3. **Re-run `backfill_event_tickets` once more** after old processes have fully drained to cover any approvals committed during the rolling container replacement:
   ```bash
   cargo loco task backfill_event_tickets
   ```

### Step 6 — Zero-Missing-Ticket Reconciliation Gate (Mandatory Before UI Activation)
Run the built-in task reconciliation mode and/or the SQL reconciliation query below against PostgreSQL. **Do not announce or activate participant ticket / admin check-in UI until `missing_eligible_tickets = 0` and all integrity counts equal `0`**:

```bash
cargo loco task backfill_event_tickets mode:reconcile
```

```sql
SELECT
  -- (1) Must be 0 before enabling UI: eligible ongoing/upcoming participations missing a ticket
  (SELECT COUNT(*)
     FROM event_participations ep
     JOIN events e ON e.id = ep.event_id
     JOIN users u ON u.id = ep.user_id
     LEFT JOIN event_tickets et ON et.participation_id = ep.id
    WHERE e.status = 'published'
      AND e.ends_at > now()
      AND u.status = 'active'
      AND (
        (ep.participation_type = 'attendee' AND ep.status = 'registered')
        OR (ep.participation_type = 'speaker' AND ep.status = 'approved')
      )
      AND et.id IS NULL) AS missing_eligible_tickets,

  -- (2) Must be 0: check-in row event/user mismatch against its ticket's participation
  (SELECT COUNT(*)
     FROM event_check_ins ci
     JOIN event_tickets et ON et.id = ci.ticket_id
     JOIN event_participations ep ON ep.id = et.participation_id
    WHERE ci.event_id <> ep.event_id
       OR ci.user_id <> ep.user_id) AS mismatched_check_in_identity;
```

### Step 7 — Frontend Activation & Smoke Verification
1. Serve the updated SPA build (`frontend/dist`) and verify HTTP response headers on `/` and `/admin/check-in` (`Content-Security-Policy`, `Permissions-Policy` if present) plus `Cache-Control: no-store` on `API-70..72`.
2. Confirm existing `check_registration_counters` and `ops_report` tasks remain healthy (`0` counter drift).

---

## 10. Production Rollback Policy

1. **Application rollback with tables & attendance retained (Standard Production Rollback)**:
   - SeaORM migrations in production are **strictly forward-only** (`docs/runbooks/release.md` §3).
   - If a defect is found in Ticket & Check-in after deployment, roll back the **application image** (`api`, `worker`, `proxy` serving the prior SPA/backend SHA) while **leaving `event_tickets` and `event_check_ins` tables and all recorded rows untouched**.
   - Older binaries do not query `event_tickets` or `event_check_ins`, and `ON DELETE RESTRICT` does not interfere with normal operations because `events`, `users`, and `event_participations` are never hard-deleted in production (`6.12`).
   - When rolling forward again later, re-run `cargo loco task backfill_event_tickets` and the Step 6 reconciliation SQL to issue tickets for any approvals that occurred while running on the rolled-back binary.
2. **Never drop attendance history**: Never run `cargo loco db down` or `DROP TABLE event_check_ins, event_tickets` in production as routine rollback.

---

## 11. Pinned Dependencies & Automated Verification Record

> **Current Status (2026-11-17):** **Implemented & Verified locally** across PostgreSQL, Cargo test suites, and Vite/Vitest builds (uncommitted working tree). Physical HTTPS phone acceptance tests (`§12`, `V83`) and live multi-container staging/production rollout remain **Pending / Not Executed**.

| Item | Target / Command | Recorded Version / Outcome | Status |
|---|---|---|---|
| Frontend QR SVG renderer (`qrcode.react`) | Exact pinned version in `frontend/package.json` & `package-lock.json` | **`"4.2.0"`** (`peerDependencies.react` supports `^19.0.0`); rendered `<QRCodeSVG>` (`size=240`, `level="M"`, `marginSize=4`) verified to decode via `QrScanner.scanImage` + `qr-scanner-worker.min.js` to exact `EH1:<ticket_id>` payload (`EventTicket.test.tsx`) | **Verified locally** |
| Frontend camera QR decoder (`qr-scanner`) | Exact pinned version in `frontend/package.json` & `package-lock.json` (lazy-loaded + local fallback worker) | **`"1.4.2"`**; Vite `8.3.8` emits same-origin lazy chunks `dist/assets/qr-scanner.min-DF5i7DS-.js` (`15.75 kB`, gzip `5.58 kB`) and `dist/assets/qr-scanner-worker.min-CJaXo3yu.js` (`43.95 kB`, gzip `10.37 kB`), tested with `BarcodeDetector` absent | **Verified locally** |
| Production headers (`config/production.yaml` & `src/transport.rs`) | `Content-Security-Policy` / `Permissions-Policy` check against built `frontend/dist` | `worker-src 'self' blob:` added to `Content-Security-Policy` (supporting `qr-scanner`'s `Blob` fallback worker while preserving `script-src 'self'` and `style-src 'self'`, zero inline `style` attributes) + `Permissions-Policy: "camera=(self), microphone=()"` asserted in `src/transport.rs::tests::production_secure_headers_are_strict`; `Cache-Control: no-store` asserted on `API-70..72` | **Verified locally** |
| Disposable DB migration `up -> down -> up` rehearsal | `migration::tc_mig_v18::tc_mig_16_ticket_and_check_in_schema_constraints_and_down_up_round_trip` | **PASS** — `m20261117_150421_add_event_tickets_and_check_ins` (20th migration) verified `up -> down -> up` with exact column, constraint, FK (`ON DELETE RESTRICT`), regex check (`^[0-9A-F]{20}$`), unique (`uq_event_check_ins_person`), and index (`ix_event_check_ins_event_time`) parity against fresh 19- and 20-migration DBs | **Verified locally** |
| Backfill & reconciliation rehearsal | `cargo loco task backfill_event_tickets` (`dry_run:true`, live, rerun, `mode:reconcile`) | **PASS** — `dry_run:true`: `scanned=1 issued=0 would_issue=1 missing_after=1`; live run: `scanned=1 issued=1 would_issue=0 missing_after=0`; rerun: `scanned=0 issued=0 missing_after=0`; `mode:reconcile`: `missing_eligible_tickets=0` | **Verified locally** |
| Registered Loco routes | `cargo loco routes` | **PASS** — `/api/v1/me/participations/{participation_id}/ticket` (`GET`, `API-70`) and `/api/v1/admin/events/{event_id}/check-ins` (`GET,POST`, `API-71` & `API-72`) | **Verified locally** |
| Backend formatting, lint & full test suite | `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` | **PASS** — `cargo fmt --all -- --check`: exit 0 (`0` diffs); `cargo clippy --all-targets -- -D warnings`: exit 0 (`0` warnings); `cargo test`: exit 0 (`src/lib.rs`: `183` passed, `0` failed; `tests/mod.rs`: `619` passed, `0` failed — **`802/802`** green) *(Note on Windows PowerShell: clear `Env:CC` / `MSYS2` from `PATH` if set so `x86_64-pc-windows-msvc` + `rust-lld` builds `ring`/`aws-lc-sys` cleanly)* | **Verified locally** |
| Frontend unit/component tests, lint & production build | `npm.cmd --prefix frontend test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend run build` | **PASS** — Vitest: `20 passed (20)` files, **`149 passed (149)`** tests (`10.75s`, exit 0); ESLint (`eslint .`): exit 0 (`0` errors, `0` warnings); Production build (`tsc -b && vite build`): exit 0 (`2214` modules transformed) | **Verified locally** |

---

## 12. Real-Device HTTPS Acceptance Checklist (Staging / Pre-Go-Live Gate)

## 13. Curated Registration Ticket Eligibility

Only registered attendee participations and approved speaker participations have valid tickets. Pending or rejected attendee applications do not receive a usable ticket. When an Admin approves a speaker who has a registered attendee application, the attendee participation is cancelled in the same transaction and its QR code must fail check-in; the newly issued speaker QR code must remain valid. Recheck this role-transfer behavior after restore or migration before opening check-in.

> **Execution Status:** **Pending / Not Executed** (`V83`).
> Physical iOS Safari and Android Chrome camera/network acceptance tests over a trusted HTTPS staging origin **have NOT been executed** in this local CLI environment. Do not mark any row below `[x]` until an operator/QA runs the scenario on real hardware over `https://` (`http://<LAN-IP>` is invalid for `getUserMedia`) and records the exact device, OS, browser version, and observed result.

| # | Acceptance Scenario | Expected Behavior | Device / OS / Browser Version | Observed Outcome | Done |
|---|---|---|---|---|---|
| 1 | **iOS Safari HTTPS camera scan** | Rear camera starts only after tapping `"Bật camera"` (`playsInline`, muted, zero microphone prompt); decodes QR locally and submits once. | *Not yet executed* | *Pending* | [ ] |
| 2 | **Android Chrome HTTPS camera scan** | Rear camera starts only after tapping `"Bật camera"`; local decode succeeds; `"Quét vé tiếp theo"` required before next scan. | *Not yet executed* | *Pending* | [ ] |
| 3 | **Responsive phone & narrow desktop widths** | Single-column flow (`event → camera → manual ID → result → history`), `>= 48px` touch targets, `16px` input font (no iOS zoom-on-focus), no horizontal overflow at `375px`. | *Not yet executed* | *Pending* | [ ] |
| 4 | **Attendee QR from screen & printed paper** | Both another device's screen and a physical paper printout of `<QRCodeSVG>` scan cleanly and return `201 Check-in thành công` with attendee name & role. | *Not yet executed* | *Pending* | [ ] |
| 5 | **Approved Speaker QR from screen & printed paper** | Ticket opened from `/me/submissions/:id` (`participation_id`) scans cleanly from screen and paper and records speaker attendance (`201`). | *Not yet executed* | *Pending* | [ ] |
| 6 | **Manual ID typing & paste (leading zeroes)** | Typing/pasting lowercase, hyphenated, or spaced 20-char hex ID (including leading `0`s) + `Enter`/button admits cleanly and matches QR lookup. | *Not yet executed* | *Pending* | [ ] |
| 7 | **Two admins scanning one ticket** | First admin gets `201 Check-in thành công`; second admin gets `200 Đã check-in` showing the first admin's name, method, and original timestamp; DB has 1 row. | *Not yet executed* | *Pending* | [ ] |
| 8 | **Wrong-event ticket** | Scanning/entering a valid ticket belonging to another event returns `404 ticket_not_found` without revealing the other event or participant name. | *Not yet executed* | *Pending* | [ ] |
| 9 | **Cancelled / withdrawn ticket** | Owner ticket page hides QR and marks ticket invalid; scanning an older screenshot at the door returns `409 participation_ineligible`. | *Not yet executed* | *Pending* | [ ] |
| 10 | **Exact check-in closing boundary (`ends_at`)** | Admission before `ends_at` succeeds; at/after `ends_at` returns `409 check_in_unavailable` (`reason = "ended"`), even before `complete_past_events` runs. | *Not yet executed* | *Pending* | [ ] |
| 11 | **Camera permission denied & recovery** | Denying camera shows concise recovery guidance without repeated prompts; manual ID check-in still works; re-enabling permission + `"Bật camera"` recovers cleanly. | *Not yet executed* | *Pending* | [ ] |
| 12 | **Browser background / phone lock & restore** | Locking phone or switching tabs stops active video tracks immediately; returning requires explicit resume tap. | *Not yet executed* | *Pending* | [ ] |
| 13 | **Event switch, route departure & logout shutdown** | Changing selected event, leaving `/admin/check-in`, or logging out destroys scanner instance/worker and turns off camera indicator immediately. | *Not yet executed* | *Pending* | [ ] |
| 14 | **Production CSP + fallback decoder (`BarcodeDetector` absent)** | Built `frontend/dist` under production CSP decodes QR via bundled same-origin worker when `BarcodeDetector` is absent; DevTools Network shows zero external requests. | *Not yet executed* | *Pending* | [ ] |
| 15 | **Interrupted network followed by retry** | Dropping connection mid-POST shows `"Chưa xác nhận kết quả. Thử lại cùng mã vé."` (no optimistic success; without a downloaded check-in pack nothing is queued, with a pack the desk verifies the code offline and queues it, section 5.2); retrying after reconnect resolves idempotently. | *Not yet executed* | *Pending* | [ ] |
