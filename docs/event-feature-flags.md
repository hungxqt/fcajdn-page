# Event feature switches

Which settings turn event features on and off, where each one is enforced, and what an organizer
can still change after publishing. The API is the authority for every switch; the frontend only
hides what the API would refuse.

## Inventory

| Setting | Level | Default | What it controls | Enforced by | After publish |
|---|---|---|---|---|---|
| `system_feature_flags`: `realtime.enabled` and the `realtime.*` modules (`live_qa`, `event_details`, `announcements`, ...) | Platform | on | SSE push only. When a module is off, pages fall back to fetching (`EventDetailPage` revalidates on tab focus after 30 s). It never turns a feature on or off. | `src/services/realtime` | Admin realtime settings |
| `ink_theme_enabled` switch (`system_feature_flags`; initial value `settings.theme.ink_theme_enabled`) | Platform (runtime switch, ADR-056) | on | The Ink theme and every theme control (quick toggle, account menu, Site menu sheet, Appearance tab). Off forces Light; the stored `fcaj:theme` preference is kept and returns when the switch is back on. | `GET /theme-init.js` (`src/controllers/theme_init.rs`) writes `data-ink-theme`; the SPA reads it (`src/lib/theme`) | the "Ink theme" switch on `/admin/settings` (any admin, audited); `INK_THEME_ENABLED` only seeds a missing row at boot; applies on the next full page load |
| `settings.feedback.window_days` | Platform (config) | 30 | How long feedback stays open after `ends_at` | `src/services/feedback.rs` (`feedback_window_closed`) | Config only |
| `speaker_applications_enabled` | Event | on | New speaker proposals. Deadlines and `max_speakers` are kept while it is off. | `src/services/speaker_submissions/proposals.rs`: 409 `event_not_open_for_speaker_applications`, `errors.reason = "disabled"` | Editable |
| `qa_enabled` | Event | on | New questions and upvotes | `src/services/event_qa.rs`: 403 `qa_disabled` | Editable |
| `qa_require_check_in` | Event | off | Only checked-in attendees, approved speakers and admins may ask. Kept while Q&A is off. | `src/services/event_qa.rs`: 403 `qa_check_in_required` | Editable |
| `live_engagement_enabled` | Event | on | Live reactions and presence | `src/services/live_interaction.rs`: 403 `live_engagement_disabled` | Editable |
| `networking_directory_enabled` | Event | on | The attendee networking directory | `src/services/networking_directory.rs`: 403 `directory_disabled` | Editable |
| `rsvp_reconfirmation_enabled`, `_lead_hours`, `_auto_release_enabled`, `_deadline_hours` | Event | on (auto-release off) | RSVP reconfirmation prompts | `src/services/rsvp_reconfirmation.rs`: 409 `reconfirmation_policy_locked` | Until the prompts are sent |
| `capacity`, `venue_capacity_limit` | Event | n/a | Seats | `validate_capacity_adjustment_guards`: 409 `event_not_open_for_registration`, `reason = "started"` | Until the event starts |
| Poll `status`, `eligibility_mode`, `results_visibility` | Resource | draft | Each poll; the organizer opens and closes it | `src/services/event_polls.rs` | Per poll |
| Photo album `visibility` | Resource | n/a | Who sees event photos | `src/services/event_photos.rs` | Per album |
| Sponsor `is_visible` | Resource | n/a | Sponsor on the event page | `src/services/sponsors.rs` | Per sponsor |
| `speaker_share_slides` with `admin_share_slides_approved` | Session | off | Slide downloads for a talk | `src/services/submission_files/download.rs` | Per talk |

No event page feature is driven by a frontend-only switch.

Features without a switch, on purpose:

- **Polls**: nothing shows until the organizer opens a poll.
- **Event materials** (slides, recordings, photos, recap): each appears once published or approved.
- **Certificates**: issued only for completed events and checked-in attendees or approved speakers.
- **Pre-event Q&A**: not supported. Questions open with the live window (below).

## The live window

Questions, upvotes, poll votes, reactions and presence heartbeats are accepted only on a published
event, from check-in opening (`starts_at` minus `CHECK_IN_EARLY_HOURS`, 2 hours) until `ends_at`,
and only while the feature's switch is on. Reaching the start time does not turn on a feature
whose switch is off.

- Outside the window: 409 `live_interaction_closed` with `errors.reason` set to `not_started` or
  `ended`. A completed event always answers `ended`.
- Backend: `events::Model::live_interaction_closed_reason`, `ensure_live_interaction_open` and
  `is_live_interaction_open` (`src/models/events.rs`).
- Frontend: `frontend/src/lib/eventLifecycle.ts` mirrors the window. `eventTimeline` derives the
  phase (`draft`, `upcoming`, `live`, `ended`, `cancelled`), the registration state and
  `liveWindowOpen`. `liveFeatureAvailability` returns `qa` and `polls` (`off`, `live` or `archive`)
  and `engagement`. After the event, Q&A and poll results are read-only.

## Changing switches after publish

- `PATCH /api/v1/admin/events/{id}` accepts draft and published events. Completed and cancelled
  events answer 409 `invalid_state_transition`, and the edit form explains the lock.
- The edit form sends only the fields that changed (`frontend/src/pages/admin/eventFormPatch.ts`).
  Changing one switch never resets another, and a concurrent edit to another field survives.
- Turning a switch off keeps existing data: questions and upvotes, reactions, directory opt-ins and
  approved speakers. Turning it on again reuses that data and reopens nothing by itself.
- `GET /api/v1/events/{id}` is `private, no-cache` with an ETag, so a reload always sees the saved
  switches. Open pages update through SSE, or revalidate on tab focus when SSE is not live.

Regression tests: `tests/requests/event_feature_flags.rs`, `frontend/src/lib/__tests__/eventLifecycle.test.ts`
and `frontend/src/pages/admin/eventFormPatch.test.ts`.
