# Plan: event-centric "My events" (registration, ticket, proposal) and related UI fixes

> **Status (2026-11-23): PLAN ONLY.** Nothing here is implemented. Written after the curated-registration cutover (PR #39) from the owner's manual testing. Branch: `feature/Nguyentp_my-events-ux` (from `main` @ de2c548).
> **Scope rule:** frontend first. Backend changes are listed separately and each one needs the owner's explicit go-ahead.
> **Out of scope (owned by other people, do not touch here):** recipient e-mail content and new e-mail types (cancel e-mail, schedule/location-change e-mail), and generic agenda items. They are listed in section 9 only so nobody duplicates work.

## 1. How registration, ticket and proposal are modelled today

Everything hangs off `event_participations` (one row per user, per event, per role).

```
users + events ──> event_participations   participation_type = attendee | speaker
                     status  attendee: pending | registered | rejected | cancelled
                             speaker : pending | revision_requested | approved | rejected | withdrawn | revoked
                     cancelled_by (user | admin | system), cancel_reason, cancelled_at
                     |
                     |-- attendee_applications   reason, reviewed_by, review_note (attendee "registration" form)
                     |-- speaker_submissions     topic, description, bio, session time/room (the "proposal")
                     `-- event_tickets           ticket_code (the QR); exists only once approved/registered
                           `-- event_check_ins   one row per (event, user): checked_in_at, method
```

Facts that drive the design:

- **"Registration", "proposal" and "ticket" are three views of the same participation, not three separate things.** The current UI splits them into three areas (My tickets, Registrations, My proposals), which forces the user to hop between pages.
- **A user has at most one valid ticket per event.** Approving a speaker proposal cancels the attendee row in the same transaction (`cancelled_by = system`, reason `Converted to speaker`, exposed to the client as `closed_reason = converted_to_speaker`). So per event the QR to use is unambiguous: the speaker ticket if the speaker is approved, otherwise the attendee ticket if registered. A revoke does not restore the attendee row.
- Pending rows have no ticket. Rejected rows are shown as `pending` to the applicant until the admin finalizes (rule INV-08; never show `review_note` before then).
- Endpoints that exist today: `GET /api/v1/me/registrations` (attendee rows, has `closed_reason`), `GET /api/v1/me/speaker-submissions` (carries `participation_id`), `GET /api/v1/me/participations/{participation_id}/ticket` (serves attendee and speaker tickets), `GET /api/v1/events/{id}` (viewer block with `attendee_participation` / `speaker_participation`).

## 2. Problems reported by the owner

| # | Problem | Where | Side |
|---|---|---|---|
| P1 | My tickets enlarges one default ticket (hero) instead of letting the person choose; unclear which ticket belongs to which event | `components/me/MeOverview.tsx` (hero = soonest registered/approved), `components/tickets/UpcomingTicketBanner.tsx` (second, different selection rule), `ActiveTicketHero.tsx` | FE |
| P2 | Registration, proposal and ticket live on different pages; the user jumps between them. Will not scale when someone joins many events | `MeOverview`, `MyParticipationsPage` + `RegistrationsTab` / `SubmissionsTab`, `MyTicketPage` | FE |
| P3 | Registrations -> View ticket flow is messy: three destinations called "ticket", Back on the ticket page always goes to `/me`, cancelled rows still offer a ticket, converted rows are noise, History's "View ticket" means something else | `RegistrationsTab.tsx` (`canViewTicket`), `MyTicketPage.tsx`, `EventParticipationSidebar.tsx`, `ParticipationHistory.tsx` | FE |
| P4 | "Applications closed" event still shows **Register now**; an already-registered user still sees **Register now** | `components/events/FeaturedMeetingCard.tsx:14,79` (`canRegister = status === 'published' && seats.tone !== 'error'`; `seatState` no longer returns `error`, so this is always true; the card has no viewer awareness) | FE |
| P5 | A checked-in attendee can still cancel the registration (hiding the button is not enough: the API has no guard) | `src/services/participation/cancel.rs` `cancel_in_tx` | BE (+FE) - **decision pending, see section 8** |
| P6 | Check-in state is not visible in Registrations | needs `checked_in_at` on `/me/registrations` | BE+FE - **owner says not needed now** |

Confirmed by code reading: when the event is `Applications closed`, the label comes from `registration_window.is_open` (opens at `registration_opens_at`, closes at `registration_closes_at`, default event start; the finalize action closes it immediately). The event detail page already computes `canAttend` correctly (window open, no existing attendee row, not an approved speaker); the home featured card is the only place that is wrong.

## 3. Target design (frontend)

### 3.1 One list of events: "My events"

- Replace the three sibling areas (My tickets, Registrations, My proposals) by one page, route `/me` (keep the old list/ticket paths as redirects: `/me/participations`, `/me/participations?tab=...`, `/me/participations/{id}/ticket`). **`/me/submissions/{submissionId}` is NOT redirected and not changed:** it stays the page where a speaker edits the proposal, uploads slides (`SlideUploader`), toggles slide sharing and withdraws (`MySubmissionDetailPage.tsx`); `/events/{id}/apply` (speaker wizard) is untouched too.
- The list shows **events**, tabs `Upcoming` | `Past`. One card per event: title, date and time, venue, and role chips: `Attendee: Pending | Approved | Not selected | Canceled` and `Speaker: Pending | Approved | ...`. Cards are compact, so many events stay readable.
- A card with a valid ticket shows a small "Show ticket" affordance; clicking the card opens the event participation view (3.2). No hero, no automatic default ticket.
- Pending applications live on the same card (status chip), not in a separate block.
- Converted attendee rows are folded into the speaker chip ("Speaker: Approved - replaces attendee registration"); they never appear as a separate cancelled entry.

### 3.2 Event participation view (everything for one event in one place)

Route `/me/events/{eventId}` (also embeddable in the sidebar of `/events/{id}`). Sections, in this order:

1. **Header:** event title, date/time/venue, link "View event page".
2. **Your ticket** (only if a valid ticket exists): QR, ticket code, check-in opening time or "Checked in" if known, "Download ticket". If both roles somehow exist, the speaker ticket is shown (it is the only valid one).
3. **Attendee registration:** status and the reason submitted; pending -> `Withdraw`; registered -> `Cancel registration` (see P5); rejected only after finalize; converted -> one line "Converted to speaker".
4. **Speaker proposal:** status, topic and a summary, plus a single button **Manage proposal and slides** that opens the existing `/me/submissions/{submissionId}` page (edit, slide upload, slide sharing, withdraw all stay exactly as they are today). Nothing about proposal editing or file upload is re-implemented in the event view.
5. Add to calendar, Rate event (only after the event), as today.

No ticket QR is fetched for the list; it is fetched when the view opens (one request per event view).

### 3.3 Single destination for "ticket"

Every "View ticket" / "View attendee ticket" / "View speaker ticket" link in the app goes to `/me/events/{eventId}` (anchor `#ticket`); the speaker's former "View speaker ticket" link to `/me/submissions/{id}` becomes this link, while "Manage proposal and slides" keeps pointing at `/me/submissions/{id}`. The standalone ticket page stays only as a redirect to it. The ticket view uses real navigation history for Back.

## 4. Phases

### Phase A - fix the Register now bug (frontend only, small)

File: `components/events/FeaturedMeetingCard.tsx` (+ its test, `lib/seatState.ts` cleanup).

- Show **Register now** only when `event.status === 'published' && event.registration_window?.is_open` and the viewer has no attendee/speaker row.
- If the viewer already has a row: show `View ticket` (registered or approved speaker) or `View registration` (pending), linking to the participation view (until Phase B exists, to the event page).
- Closed or not published: `View event`.
- Remove the dead `seats.tone !== 'error'` condition and any other leftovers of the old seat model in `seatState.ts` consumers.
- Check the same rule on other cards/lists that render an action button (`EventsDiscoveryPage`, calendar cards). Use `EventSummaryView.viewer` (check what the list payload really carries; if it lacks the viewer block, the card falls back to `View event` for logged-in users and a follow-up decides whether the list payload needs it).
- Tests: published+open+no row -> Register now; closed -> View event; open + registered -> View ticket; pending -> View registration; draft/cancelled event -> View event.

### Phase B - "My events" with existing endpoints (frontend only)

- New components: `MyEventsPage`, `EventParticipationCard`, `EventParticipationView` (in `frontend/src/components/me/` and `pages/me/`), built from `GET /me/registrations` + `GET /me/speaker-submissions`, grouped by `event.id` in the client; ticket fetched on open via `GET /me/participations/{participation_id}/ticket`.
- Do not touch: `pages/me/MySubmissionDetailPage.tsx`, `components/submissions/*` (`SlideUploader`, `SubmissionForm`), `pages/me/ApplyToSpeakPage.tsx` and `SpeakerWizardStepper`. Only the proposal **list** (`SubmissionsTab`) is replaced by the event list; its row links point to the event view and to `/me/submissions/{id}`.
- Remove: the hero and second selection rule (`MeOverview` hero, `findUpcomingTicketRegistration` banner logic; keep a banner only if a single ticket is within 72 h and it links to its event view), `RegistrationsTab` ticket buttons, per-tab duplication, History's confusing "View ticket" (rename to "Check-in details" or drop).
- Route table and redirects as in 3.1 / 3.3; update `AppShell` / `MobileBottomNav` / `AccountFrame` navigation items (`My events`, `History` if kept).
- Sidebar on `/events/{id}` (`EventParticipationSidebar.tsx`): show the same compact participation block, with the QR inline when a valid ticket exists, and never an `Apply again` for a converted row (already fixed).
- Cost note: the list needs two list requests (both paginated today, `page_size=100`). That is acceptable for the first version; see Phase C.
- Tests: Vitest for grouping (attendee only, speaker only, both, converted, rejected-before-finalize masked as pending), ticket choice (speaker wins), redirects, Back behaviour; update/remove `MeOverview.test`, `UpcomingTicketBanner.test`, `RegistrationsTab` tests.
- Playwright (1280 and 375 px): approved attendee shows QR in the event view; pending shows no QR; approved speaker shows speaker QR; converted shows one QR; many events (seed 10+) keep the list usable; no horizontal overflow; no console errors.

### Phase C - optional backend read endpoint (needs owner approval, no migration)

`GET /api/v1/me/events?scope=upcoming|past`: one request returns, per event, `{event summary, attendee: {status, participation_id, closed_reason}, speaker: {status, submission_id, participation_id}, has_valid_ticket}`. Read-only query over existing tables, tested with request tests (owner-only, no admin fields, no `review_note`, rejected masked as pending before finalize). Switch Phase B's list to it only if the double request proves slow.

### Phase D - backend guard for check-in then cancel (needs owner decision)

`cancel_in_tx` currently lets a checked-in attendee cancel (observed by code reading; a live check is in progress). Proposed: after the participation lock and before the transition, refuse with `409 already_checked_in` when an `event_check_ins` row exists; hide the Cancel button when the participation view knows the user is checked in (the ticket endpoint already returns `checked_in_at`). Needs: new error code in `src/errors.rs` + frontend message, a race test (check-in vs cancel under the lock). Decision needed: may an admin undo a check-in?

## 5. Files expected to change (Phase A and B)

Frontend: `components/events/FeaturedMeetingCard.tsx`, `lib/seatState.ts`, `components/me/MeOverview.tsx` (becomes `MyEventsPage`), `components/me/ParticipationHistory.tsx`, `components/me/AccountFrame.tsx`, `components/tickets/UpcomingTicketBanner.tsx`, `components/tickets/ActiveTicketHero.tsx`, `components/participations/RegistrationsTab.tsx` and `SubmissionsTab.tsx`, `pages/me/MyParticipationsPage.tsx`, `pages/me/MyTicketPage.tsx`, `components/events/EventParticipationSidebar.tsx`, `components/layout/AppShell.tsx` / `MobileBottomNav.tsx`, `App.tsx` (routes and redirects), `types/api.ts`, plus their tests. Backend only in Phases C and D.

## 6. Acceptance criteria

1. From the home page and event lists, **Register now** never appears for a closed event or for a user who already has an application.
2. After login, the user sees one list of events; opening an event shows its registration/proposal status and, when valid, the QR, without visiting any other page.
3. At most one QR is shown per event; speaker-approved users never see an attendee QR.
4. Pending and (before finalize) rejected applications show no QR and no `review_note`.
5. Every old URL still works (redirects); Back from the event view returns to the previous page.
6. 1280 px and 375 px: no horizontal scroll, no clipped buttons, no console errors, dialogs fit.
7. The speaker flow is unchanged: submit a proposal through the wizard, edit it, upload a slide, toggle slide sharing, withdraw, admin approve/reject. Existing tests for `MySubmissionDetailPage`, `SlideUploader` and the wizard stay green and a Playwright pass walks the flow end to end (including opening the proposal from the new event view).
8. Vitest, lint, `tsc -b` green; Playwright pass recorded; docs updated (`docs/SYSTEM_DESIGN.md` UI section and `docs/improvements/curated-registration/release-checklist.md` smoke list wording).

## 7. Risks and how they are handled

- **Large UI refactor touching many files:** keep Phase A as its own small PR; Phase B behind redirects; delete dead components only after tests pass.
- **N requests on the list:** no ticket fetch in the list; revisit with Phase C.
- **Stale links in e-mails and docs:** e-mails link to `/me/participations`, `/me/participations/{id}/ticket` and `/events/{id}`; the redirects keep them valid, so no e-mail change is needed here. The e-mail owner may later point them at `/me/events/{id}`.
- **Masking rule INV-08:** the grouping code must use the applicant-visible status from the API only; add a test that a rejected-before-finalize row renders as pending.

## 8. Open questions for the owner

1. After check-in the Cancel button disappears (needs Phase D for a real guard). May an admin undo a check-in or cancel on the person's behalf?
2. Route name `/me/events/{eventId}` and nav label "My events": acceptable? (`/me` stays as the entry.)
3. Keep a small banner for an event within 72 h, or no banner at all?
4. Should History remain a separate tab (past events) or become the `Past` tab of My events?
5. Approve Phase C (read-only `GET /me/events`) now or only if the list is slow?

## 9. Handled elsewhere (for awareness)

- Recipient e-mail content and new e-mail types (cancel confirmation, location/time-change recipients incl. online-link-only changes), owned by another contributor. Findings from the code audit worth passing on: stale "fallback" sentence in `speaker_submission_received`, approved-attendee mail lacks ticket link/date/venue, revoke mail omits the admin note, 24 h reminder wording wrong for speakers, e-mail-change notice links to `/me`.
- Generic agenda items (admin-created sessions independent of proposals), owned by another contributor: needs a new table, admin CRUD, merged public program, `f_hard_delete_event` update.
- Check-in status in the Registrations list (P6): deferred by the owner.
