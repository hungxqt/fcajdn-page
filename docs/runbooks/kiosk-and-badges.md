# Runbook: Kiosk Mode & Name Badge Export

Covers Phase 3 Feature `P3-F02` (`/admin/check-in/kiosk`, `event_kiosk_configs`, `user_sessions.kiosk_locked_event_id`, and `@media print` Name Badge sheets & thermal labels).

---

## 1. Pre-Event Kiosk Setup (`/admin/check-in` or `/admin/events/:eventId`)

1. Sign in as an active global **Admin** or event **Co-organizer** on the dedicated check-in tablet/laptop.
2. Open **Kiosk Settings** for a published event and configure:
   - **Exit PIN** (`6–8` numeric digits, stored only as an Argon2id hash in `event_kiosk_configs.exit_pin_hash`). Never share or write the raw PIN inside application logs or audit metadata.
   - **Auto-reset dwell** (`2..=15` seconds, default `4s`) controlling how quickly guest PII clears back to the idle scanner screen.
   - **Allow masked manual lookup**: requires `>= 3` characters, caps results at 5 rows, shows masked emails + ticket last-4 digits only.
   - **Allow 1-tap badge printing**: permits printing only the current checked-in guest's badge while locked (batch export stays blocked).
   - **Default badge layout**: `a4_8up`, `a4_4up`, `letter_8up`, `letter_4up`, `thermal_100x62`, or `thermal_4x3`.
3. Open **Kiosk Mode** (`/admin/check-in/kiosk?event=<eventId>`), confirm the AES-GCM encrypted offline verification pack downloads cleanly, and tap **Lock kiosk** (`POST /api/v1/admin/events/{event_id}/kiosk/lock`).

---

## 2. Server-Enforced Session Lock Guarantees & Multi-Station Sync

- While locked (`user_sessions.kiosk_locked_event_id IS NOT NULL`):
  - Backend middleware (`KioskSessionLockLayer`) rejects all non-kiosk `/api/v1/*` calls — including `/api/v1/admin/users`, CSV exports, `PUT .../kiosk/config`, batch `GET .../badges`, and other events' check-ins — with **`403 kiosk_session_locked`**.
  - Frontend `AppShell` mirrors `AuthBootstrapResponse.kiosk_locked_event_id` and immediately redirects all non-kiosk routes back to `/admin/check-in/kiosk?event=<locked_event_id>`.
- **Multi-station check-in & offline sync**:
  - Live scans and offline outbox sync share PostgreSQL unique index `uq_event_check_ins_person (event_id, user_id)`.
  - Concurrent door stations or delayed 30-second offline outbox syncs reconcile duplicates idempotently as `already_checked_in`, preserving the original admission timestamp and method.
- **Privacy shielding**:
  - Guest confirmation banners clear automatically after `auto_reset_seconds` AND immediately upon `document.visibilitychange` (`hidden`) or `pagehide`.
  - Use **Clear attendee list & sign out** when retiring a shared tablet. It deletes this account's offline attendee list (the check-in pack in IndexedDB `eventhub-offline-check-in-v2`) and signs out. Online, it first syncs the account's check-ins recorded offline. Check-ins that still could not sync are **kept** on the device, encrypted and bound to the account that scanned them, and the kiosk says how many stay and until when (24 h after the event ends). They sync the next time that account signs in on this device (ADR-056). Nobody else can see, sync or discard them.
  - The unlock dialog's **Clear offline attendee list on unlock** option (on by default) deletes only the attendee list, never pending check-ins.
- **Multiple accounts**: a kiosk can be locked only while the browser has one signed-in account (`409 kiosk_requires_single_account`). A locked kiosk session cannot add, switch or remove accounts, and the offline discard endpoint answers `403 kiosk_session_locked`.

---

## 3. Locked Session Recovery (Forgot Exit PIN / Cooldown)

- **PIN brute-force protection**: 5 failed PIN/password unlock attempts trigger a 5-minute cooldown (`429 kiosk_unlock_cooldown` + `Retry-After`).
- **Self-recovery via password**: Tap **Use account password** inside the Unlock modal to unlock the session using the signed-in operator's account password (`kiosk.session_unlocked` audited).
- **Staff forgot both PIN & password**:
  - Have another organizer update `exit_pin` from their own workstation via **Kiosk Settings**, OR
  - Tap **Clear attendee list & sign out** (`POST /api/v1/auth/logout`; pending check-ins stay on the device for the account that scanned them, see section 2), OR
  - Operator DB emergency clear (privileged maintenance role only, audited by incident ticket):
    ```sql
    UPDATE public.user_sessions
       SET kiosk_locked_event_id = NULL,
           kiosk_locked_at = NULL,
           kiosk_unlock_failed_attempts = 0,
           kiosk_unlock_locked_until = NULL
     WHERE pid = '<session-pid>'::uuid;
    ```

---

## 4. CSP-Safe Name Badge Printing (`@media print`)

- Badges render without inline `style={{...}}` or dynamic `<style>` elements (strict `style-src 'self'` compliant). Layout geometry switches via `[data-badge-layout="..."]` in `frontend/src/styles/badge-print.css` with named `@page` rules (`badge-a4`, `badge-letter`, `badge-thermal-100x62`, `badge-thermal-4x3`).
- **Role deduplication precedence**: `Speaker > Co-Speaker > Staff > Volunteer > Attendee` (each person prints once by default, with optional secondary dual-role pill; `Staff` without an event ticket still prints cleanly without QR).
- **Printer calibration checklist**:
  1. Set Chrome/Edge/Firefox print scale to **100%** (Default / Actual Size, never Fit-to-Page).
  2. Disable **Headers and footers** and enable **Background graphics** so dark role pills and crisp border frames print clearly on monochrome/thermal media.
  3. On thermal printers (`100×62 mm` or `4×3 in`), select the matching stock size in the OS printer driver to prevent multi-label feed skew.
