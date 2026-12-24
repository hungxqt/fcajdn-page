# Event feature switches

Which settings turn event features on and off, where each one is enforced, and what an organizer
can still change after publishing. The API is the authority for every switch; the frontend only
hides what the API would refuse.

## Inventory

| Setting | Level | Default | What it controls | Enforced by | After publish |
|---|---|---|---|---|---|
| `system_feature_flags`: `realtime.enabled` and the `realtime.*` modules (`live_qa`, `event_details`, `announcements`, ...) | Platform | on | SSE push only. When a module is off, pages fall back to fetching (`EventDetailPage` revalidates on tab focus after 30 s). It never turns a feature on or off. | `src/services/realtime` | Admin realtime settings |
| `system_feature_flags`: `multi_account_enabled` | Platform | off | Multi-account Switch: up to 5 signed-in accounts per browser, the account menu entries (Add another account, other accounts, Manage accounts, Sign out of all accounts on this browser) and the `/accounts`, `/accounts/add` and `/accounts/choose` pages. Off: the menu is the single-account menu. The identity guard (`X-Account-Context`) and the offline check-in ownership rules apply either way. | `src/services/account_sessions.rs` reads the row inside every add, switch, list, remove and regroup (403 `multi_account_disabled`); bootstrap reports `multi_account.enabled` | Admin settings, "Multiple accounts per browser" (`PATCH /api/v1/admin/settings/multi-account`, audited `policy.multi_account_updated`) |
| `ink_theme_enabled` switch (`system_feature_flags`; initial value `settings.theme.ink_theme_enabled`) | Platform (runtime switch, ADR-057) | on | The Ink theme and every theme control (quick toggle, account menu, Site menu sheet, Appearance tab). Off forces Light; the stored `fcaj:theme` preference is kept and returns when the switch is back on. | `GET /theme-init.js` (`src/controllers/theme_init.rs`) writes `data-ink-theme`; the SPA reads it (`src/lib/theme`) | the "Ink theme" switch on `/admin/settings` (any admin, audited); `INK_THEME_ENABLED` only seeds a missing row at boot; applies on the next full page load |
| `community_leaderboard_enabled` switch (`system_feature_flags`; initial value `settings.contributions.leaderboard_public_enabled`) | Platform (runtime switch, ADR-057) | off in production, on in development | The public Community Leaderboard, the contribution sections of public member profiles and the leaderboard opt-in. Off: `GET /api/v1/community/leaderboard` and `/api/v1/members/{id}/contributions*` answer 404 `not_found` and `/api/v1/community/contributions/config` reports `leaderboard_enabled: false`; the ledger, the reconcile jobs, the admin contribution tools and the members' opt-in choices keep working. | `src/services/feature_switches.rs` (`is_enabled(FeatureSwitch::CommunityLeaderboard)`), read by `src/controllers/community_leaderboard.rs` and `src/controllers/members.rs` | the "Community leaderboard" switch on `/admin/settings` (needs `contributions.configure`, a step-up and the rollout checks; audited `policy.feature_switch_updated`); `COMMUNITY_LEADERBOARD_ENABLED` only seeds a missing row at boot; applies on the next request (other processes within 30 s) |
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

## Multiple accounts per browser (`multi_account_enabled`)

- **Default off.** The migration seeds the row `false`. Enable it at least one day after the
  release that adds it (`docs/environments/deployment-and-rollback-guide.md`), so old cached
  bundles have reloaded first.
- **Enforced by the backend.** Every multi-account operation reads the flag row in its own
  transaction, so a change applies to the next request. The SPA only hides entry points: with the
  flag off, `/auth/accounts` answers 403 `multi_account_disabled`, add-mode sign-ins
  (`intent = add_account`) answer 403 before credentials are checked, and the menu shows the
  single-account items. Denials of Add Account, Switch and Remove write an
  `account_session_audit_logs` row; List and Regroup denials are metrics only.
- **Turning it off (kill switch).** No mass sign-out. Existing browser account groups are frozen:
  nothing can be added, switched, listed or regrouped, and the active account keeps working. Each
  group is dissolved at that browser's next sign-in or sign-out (the other members' sessions are
  revoked with reason `multi_account_disabled` and a `group_dissolved` row is written). "Sign out
  of all accounts on this browser" keeps working with the flag off. Unsynced offline check-ins
  are never affected by the flag (ADR-056).
- **Turning it back on.** Browsers that were dissolved start a new list at their next Add
  Account; frozen groups that were not dissolved yet work again at once.
- Tests: `tests/requests/multi_account.rs` (flag on and off, MA-T14-*),
  `frontend/src/components/layout/AccountMenu.test.tsx`, `frontend/e2e/multi-account.spec.ts`.
