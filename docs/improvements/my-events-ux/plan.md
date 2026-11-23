# Plan: attendee "My events" (registration and ticket in one place) and related UI fixes

> **Status (2026-11-23): PLAN ONLY, frontend only.** Nothing here is implemented. Written after the curated-registration cutover (PR #39) from the owner's manual testing. Branch: `feature/Nguyentp_my-events-ux`, rebased on `main` @ 99e7303 (PR #40) on 2026-11-23; all files named below were re-checked to exist there.
>
> **Scope decisions by the owner (2026-11-23):**
> - **No backend changes in this plan.** The optional read endpoint (`GET /me/events`) and the check-in cancel guard are dropped. Where a backend guard would be ideal, the frontend hides the control instead (section 6).
> - **Focus on the attendee flow** (register, get approved, see the QR, withdraw/cancel). The speaker flow (proposal, slides, speaker ticket redesign) is **postponed** to a later plan (section 8). It must keep working exactly as today.
> - **Decided:** route `/me/events/{eventId}` and nav label "My events" are accepted; the upcoming-ticket banner is removed; History becomes the `Past` tab of My events.
> - **E-mails are now part of this plan (Task E, section 4):** rewrite every system e-mail in clear English in a Google-event-mail style. The review drafts (one file per mail, the 17 existing mails) are in `docs/improvements/email-rewrite/`; no template is changed until the owner approves them. The longer implementation notes (required new variables, Rust date-format change, 31 decisions taken) were removed from that folder at the owner's request and live in git history: `git show 6200021:docs/improvements/email-rewrite/README.md`. (Generic admin-entered agenda items were delivered by PR #40.)
> - **Re-checked after PR #40:** it touched `FeaturedMeetingCard.tsx` (new layout and image), `EventDetailPage.tsx` (agenda block) and `EventActionCard.tsx`, but **not** the Register-now logic, so problem P4 is still present on `main` (`canRegister = status === 'published' && seats.tone !== 'error'`, line 13). Task A must be written against the new layout.

## 1. How registration and ticket are modelled today

Everything hangs off `event_participations` (one row per user, per event, per role).

```
users + events ──> event_participations   participation_type = attendee | speaker
                     status  attendee: pending | registered | rejected | cancelled
                     cancelled_by (user | admin | system), cancel_reason, cancelled_at
                     |
                     |-- attendee_applications   reason, reviewed_by, review_note (the registration form)
                     `-- event_tickets           ticket_code (the QR); exists only once the attendee is registered
                           `-- event_check_ins   one row per (event, user): checked_in_at, method
```

- "Registration" and "ticket" are two views of the same attendee participation: the **application** (status of the request) and the **ticket** (the QR, only when registered). The current UI splits them across My tickets, Registrations and ticket pages.
- Pending rows have no ticket. Rejected rows are shown as `pending` to the applicant until the admin finalizes (rule INV-08: never show `review_note` before then).
- A user has at most one valid ticket per event (approving a speaker proposal cancels the attendee row, `closed_reason = converted_to_speaker`).
- Existing endpoints used by this plan (no new ones): `GET /api/v1/me/registrations` (attendee rows, has `closed_reason`), `GET /api/v1/me/speaker-submissions` (only to keep the speaker entry points alive), `GET /api/v1/me/participations/{participation_id}/ticket` (returns ticket code, QR data and `checked_in_at`), `POST /api/v1/me/registrations/{id}/cancel`, `GET /api/v1/events/{id}` (viewer block).

## 2. Problems to fix (attendee flow)

| # | Problem | Where |
|---|---|---|
| P1 | My tickets enlarges one default ticket (hero) instead of letting the person choose; unclear which ticket belongs to which event | `components/me/MeOverview.tsx`, `components/tickets/UpcomingTicketBanner.tsx` (a second, different selection rule), `ActiveTicketHero.tsx` |
| P2 | Registration and ticket live on different pages; the user jumps between them; will not scale when someone joins many events | `MeOverview`, `MyParticipationsPage` + `RegistrationsTab`, `MyTicketPage` |
| P3 | Registrations -> View ticket is messy: several destinations called "ticket", Back on the ticket page always goes to `/me`, cancelled rows still offer a ticket, converted rows are noise, History's "View ticket" means something else | `RegistrationsTab.tsx` (`canViewTicket`), `MyTicketPage.tsx`, `EventParticipationSidebar.tsx`, `ParticipationHistory.tsx` |
| P4 | An **Applications closed** event still shows **Register now**; an already-registered user still sees **Register now** | `components/events/FeaturedMeetingCard.tsx:14,79` (`canRegister = status === 'published' && seats.tone !== 'error'`; `seatState` no longer returns `error`, so it is always true; the card has no viewer awareness) |
| P5 | A checked-in attendee can still cancel (the API has no guard) | `src/services/participation/cancel.rs` - **not fixed in the backend by decision; frontend hides the control** (section 6) |

Confirmed by code reading: `Applications closed` comes from `registration_window.is_open` (open from `registration_opens_at` to `registration_closes_at`, default event start; finalize closes it immediately). The event detail page already computes `canAttend` correctly; the home featured card is the only place that is wrong.

## 3. Target design (attendee, frontend)

### 3.1 One list of events: "My events"

- Route `/me` becomes **My events** (nav label "My events"). Keep old paths as redirects: `/me/participations`, `/me/participations?tab=...`, `/me/participations/{id}/ticket` (redirect to the event view). `/me/submissions/{id}` and `/events/{id}/apply` are **not touched** (speaker flow, section 8).
- Tabs `Upcoming` | `Past`. **One card per event**: title, date and time, venue, and an attendee status chip: `Pending review`, `Registered`, `Not selected` (only after finalize), `Canceled`. Cards are compact so many events stay readable.
- Pending applications are on the same card (status chip); there is no separate "pending" block.
- A registered card shows a "Show ticket" affordance; clicking any card opens the event view (3.2). No hero, no automatic default ticket.
- If the user is also a speaker at that event the card shows a second chip `Speaker: <status>` and a link **Manage proposal and slides** to the existing `/me/submissions/{id}`. No other speaker behaviour changes. A converted attendee row is folded into the speaker chip ("Speaker: Approved - replaces attendee registration") and never appears as a separate cancelled entry.

### 3.2 Event view (everything for one event in one place)

Route `/me/events/{eventId}` (the sidebar of `/events/{id}` embeds the same block). Sections in this order:

1. **Header:** title, date/time/venue, "View event page".
2. **Your ticket** (only when registered): QR, ticket code, check-in opening time or **Checked in at HH:mm**, "Download ticket". The QR is fetched when the view opens (one request), not for the list.
3. **Registration:** status, the reason submitted. Pending -> `Withdraw`. Registered -> `Cancel registration`, **hidden once the ticket response says checked in** (section 6). Rejected only after finalize. Converted -> one line "You are speaking at this event".
4. **Speaker entry** (only if the user has a speaker row): status chip and the **Manage proposal and slides** link. Nothing else.
5. Add to calendar, Rate event (after the event), as today.

### 3.3 Single destination for "ticket"

Every "View ticket" / "View attendee ticket" link goes to `/me/events/{eventId}#ticket`. The standalone ticket page stays only as a redirect. The event view uses real history for Back.

## 4. Tasks (in order, each its own small commit; A is its own PR)

| Task | What | Files |
|---|---|---|
| **A** (done on this branch, see commit) | Fix **Register now**: show it only when `event.status === 'published' && registration_window.is_open` and the viewer has no row; viewer registered -> `View ticket`; pending -> `View registration`; closed or not published -> `View event`. Remove the dead `seats.tone !== 'error'` and other leftovers of the old seat model. Check the same rule on the discovery list and calendar cards. Finding: the public list payload has **no `viewer` field** (the `viewer` on `EventSummaryView` is only filled by `GET /events/{id}`), so the home page asks the detail endpoint about the one featured event when the user is signed in; guests and failures fall back to the registration window rule. Pure logic lives in `lib/featuredAction.ts`. | `FeaturedMeetingCard.tsx`, `lib/seatState.ts`, `EventsDiscoveryPage`, `EventsCalendar`, tests |
| **B1** | Data layer: hook `useMyEvents()` that loads `/me/registrations` and `/me/speaker-submissions` (paginated, `page_size=100`), groups by `event.id`, derives the attendee chip from the applicant-visible status only, folds converted rows, splits Upcoming/Past. Pure functions with unit tests. | `lib/myEvents.ts`, `hooks/useMyEvents.ts` |
| **B2** | `MyEventsPage` and `EventParticipationCard`; route `/me`; nav labels; redirects for the old paths; History tab folded into `Past` (or removed). | `components/me/*`, `pages/me/*`, `App.tsx`, `AppShell.tsx`, `MobileBottomNav.tsx`, `AccountFrame.tsx` |
| **B3** | `EventParticipationView` (route `/me/events/{eventId}`): ticket QR section, registration section with Withdraw/Cancel, checked-in hiding, speaker entry link, calendar/rate. Reuse the existing ticket components (`ActiveTicketHero` content) instead of rewriting QR rendering. Sidebar on `/events/{id}` uses the same block. | `components/me/EventParticipationView.tsx`, `components/events/EventParticipationSidebar.tsx`, `components/tickets/*` |
| **B4** | Clean-up: remove the hero and the upcoming-ticket banner entirely (`UpcomingTicketBanner`, `findUpcomingTicketRegistration`, and the same strip on the home page, `components/tickets/HomeUpcomingTicket.tsx`; decided by the owner: every ticket is already in the list), `RegistrationsTab` ticket buttons, `SubmissionsTab` list duplication (keep its link targets), History's ambiguous "View ticket". Delete dead components only after tests pass. | `MeOverview.tsx`, `UpcomingTicketBanner.tsx`, `RegistrationsTab.tsx`, `SubmissionsTab.tsx`, `ParticipationHistory.tsx`, `MyTicketPage.tsx` |
| **E** | **Rewrite all system e-mails in English** (the 17 existing mails). Process: (1) owner reviews the drafts in `docs/improvements/email-rewrite/` (required variables and decisions: see the git-history note in the header); (2) after approval, edit the `.t` text and html templates and `src/mailers/*.rs` (English date format `Sat, Nov 14, 1:00 PM (GMT+07:00)`, English labels, new variables, a configurable `contact_url`), update render tests and the Vietnamese-word assertions in `admin_manual_emails`; (3) no new e-mail type is added: the proposed cancel-confirmation mail was dropped by the owner, so a user who cancels still receives no e-mail and no migration is needed. Links point to `/me/events/{eventId}` once B3 has landed. | `src/mailers/**`, `src/services/admin_manual_emails.rs`, tests |
| **B5** | Tests, Playwright, docs: update/remove `MeOverview.test`, `UpcomingTicketBanner.test`, `RegistrationsTab` tests; add tests for grouping, ticket-in-view, masking, redirects, Back, cancel hidden after check-in; Playwright at 1280 and 375 px; update `docs/SYSTEM_DESIGN.md` (UI section) and the smoke list wording in `docs/improvements/curated-registration/release-checklist.md`. | tests, docs |

## 5. Acceptance criteria

1. **Register now** never appears for a closed event or for a user who already has an application, on the home card, discovery list and calendar.
2. After login the user sees one list of events; opening an event shows the registration status and, when registered, the QR, without visiting any other page.
3. Pending and (before finalize) rejected applications show no QR and no `review_note` (they render as pending).
4. A converted attendee row shows no cancelled ticket anywhere; the user's entry for that event shows the speaker chip.
5. Every old URL still works (redirects); Back from the event view returns to the previous page.
6. 1280 px and 375 px: no horizontal scroll, no clipped buttons, dialogs fit, no console errors.
7. **The speaker flow is unchanged:** submit a proposal through the wizard, edit it, upload a slide, toggle slide sharing, withdraw, admin approve/reject; the proposal opens from the new list through **Manage proposal and slides**. Existing tests for `MySubmissionDetailPage`, `SlideUploader` and the wizard stay green.
8. Vitest, lint, `tsc -b` green; Playwright pass recorded.

## 6. Known limitation (no backend change by decision)

The cancel API does not refuse a checked-in attendee (`cancel_in_tx` only checks event status, a notified rejection and `now >= starts_at`). The frontend hides **Cancel registration** when the ticket response contains `checked_in_at`, but a direct API call or a page opened before check-in can still cancel. Effect: seat count drops, the ticket becomes ineligible, and the unique check-in row blocks re-check-in. Revisit with a one-line backend guard (`409 already_checked_in`) when backend work is allowed.

## 7. Risks

- **Large UI refactor touching many files:** Task A is a separate small PR; B behind redirects; delete dead components last.
- **Two list requests for My events:** acceptable for the first version; no ticket is fetched for the list.
- **Stale links in e-mails and docs:** e-mails link to `/me/participations` (the approved mail says "Xem vé và chi tiết tham gia" and links there), `/me/participations/{id}/ticket` and `/events/{id}`; the redirects keep them valid, so no e-mail change is needed. The e-mail owner may later point the approved mail straight at `/me/events/{id}#ticket`.
- **Masking rule INV-08:** use the applicant-visible status from the API only; a test asserts a rejected-before-finalize row renders as pending.
- **Old tab state in bookmarks:** redirect `?tab=registrations|submissions|history` sensibly (submissions -> the list, with the speaker chip visible).

## 8. Postponed (later plans)

- **Speaker flow:** proposal list and detail redesign, speaker ticket in the event view with its own QR section, "Also apply to attend" polish, speaker check-in display. Until then the speaker entry points keep today's behaviour and the event view only links to `/me/submissions/{id}`.
- **Backend items dropped from this plan:** `GET /me/events` aggregate endpoint, `409 already_checked_in` guard, `checked_in_at` on `/me/registrations`.
- **Other contributors:** recipient e-mail content and new e-mail types. State on `main` after PR #40: `attendee_application_received` and `attendee_application_reviewed` were reworded (the approved mail now says the ticket is on the participation page and asks to cancel early if not attending). Still open from the audit and verified live: a user who cancels gets **no** e-mail; the revoke mail omits the admin's note; the stale "fallback" sentence in `speaker_submission_received`; the 24 h reminder wording is wrong for speakers; the e-mail-change notice links to `/me`; links use `FRONTEND_URL` (default `http://localhost:3000`, production must set it). Venue/time-change recipients were verified live and are correct (registered attendees and approved speakers only); a change to the online link alone sends nothing by design. Generic agenda items were delivered by PR #40 (new `event_agenda_items` table and admin tab).

## 9. Open questions for the owner

None. Route name, nav label, banner removal and the History -> Past merge were decided on 2026-11-23 (see the header).
