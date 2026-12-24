# System-Wide Real-Time Updates (SSE) & Centralized Feature Flags Architecture

## 1. Executive Summary

This document captures the exhaustive codebase audit, business-action realtime matrix, backend SSE architecture, frontend synchronization architecture, centralized feature flags design, reverse-proxy settings, and operational runbook for the Event Platform.

### Core Design Principles
1. **Invalidation-Only SSE**: Server-Sent Events carry compact invalidation notifications (`event_id`, `topic`, `module`, `version`, `timestamp`) and control frames (`config_changed`, `resync`) with **zero PII and zero sensitive payloads**.
2. **REST API Remains Primary Source of Truth**: Upon receiving an invalidation notification, clients re-fetch the affected resource using existing REST APIs (and `ETag` / `If-None-Match` -> `304 Not Modified` where supported).
3. **Strictly Post-Commit Publishing**: Notifications are published via an in-process `tokio::sync::broadcast` channel **only after** PostgreSQL transaction commit (`tx.commit().await?`). Failed or rolled-back transactions never emit SSE notifications. Notification delivery never rolls back committed transactions.
4. **Zero DB Connection Held Per SSE Client**: `GET /api/v1/events/stream` authenticates once via existing HttpOnly session cookies, loads a lightweight `StreamPrincipal` snapshot (roles, active per-event staff assignments, confirmed event participations, kiosk session lock state), drops the DB connection immediately, and streams from `tokio::sync::broadcast` + `tokio::sync::watch`.
5. **Centralized Feature Flags**: Admin-managed flags persisted in PostgreSQL (`system_feature_flags`) govern global SSE (`realtime.enabled`) and 14 real functional modules (`Effective = Global && Module`).

> **Phase 2 Note on `realtime.waitlist`**: `event_participations.status = 'waitlisted'` and automatic waitlist promotion were removed in Phase 2 (`src/models/event_participations.rs`) and replaced by curated registrations (`pending` -> `registered` / `rejected` / `revoked`) and RSVP reconfirmation. Per the rule not to create dead flags for non-existent features, `realtime.waitlist` is intentionally omitted; curated seat approvals, rejections, revocations, capacity changes, and RSVP reconfirmations are covered under `realtime.attendee_registration` and `realtime.review_queue`.

---

## 2. Exhaustive Feature Inventory (Pre-Implementation Audit)

### 2.1 Public / Guest Surfaces
| Page / Component | REST Endpoints | Previous Sync | Stale Data Gaps Covered by SSE | Module Flag |
|---|---|---|---|---|
| `HomePage` (`/`), `RecommendedEventsSection`, `CommunityPartnersSection` | `GET /api/v1/events`, `/events/recommendations`, `/community-partners` | Mount only | Event publish/cancel/edit, seat capacity, community partners | `realtime.public_events` |
| `EventsDiscoveryPage` (`/events`), `EventsCalendar` | `GET /api/v1/events`, `GET /api/v1/events/calendar` | Mount / param change | New published events, cancellations, capacity & date changes | `realtime.public_events` |
| `SeriesDirectoryPage` (`/series`), `SeriesDetailPage` (`/series/:id`) | `GET /api/v1/series`, `/series/:id` | Mount only | Series created/updated, event membership changes | `realtime.public_events` |
| `EventDetailPage` (`/events/:id`), `EventAgenda`, `EventBannerImage` | `GET /api/v1/events/:id`, `/program`, `/agenda`, `/announcements` | Mount only | Event metadata/status, capacity, agenda, schedule, banner, recap, intake questions | `realtime.event_details` |
| `EventLiveInteractionSection`, `LivePollsPanel` | `GET /events/:id/polls` (ETag), `/questions`, `/reactions`, `/presence` | Polls via `useConditionalPoll` (20s); Q&A/reactions via 20s `setInterval` | Poll open/close/vote/reveal, Q&A creation/upvote/moderation, live presence & reactions | `realtime.live_qa` |
| `EventPhotoGallerySection`, `EventSponsorsSection`, `EventLabPrerequisitesPreview`, `EventVenueMapSection` | `GET /events/:id/{photos,sponsors,lab-checklist,venue-map}` | Mount only | Photo uploads/reordering/album visibility, event sponsors, lab checklist items, venue map edits | `realtime.event_details` |
| `EventVolunteerSection` | `GET /api/v1/events/:id/volunteer-roles` | Mount + local mutation | Role openings/closures/remaining slots | `realtime.volunteers` |
| `TopicBankPage` (`/topic-bank`, `/topic-bank/:id`) | `GET /api/v1/topic-bank` | Mount + local mutation | Topic creations, edits, votes, moderation status, speaker interest, merges | `realtime.community` |
| `ResourceLibraryPage` (`/resources`) | `GET /api/v1/resources`, `/resources/facets` | Mount / filter change | Curated resources, newly approved public slides, event recordings/recaps, access counts | `realtime.event_resources` |
| `CommunityImpactPage` (`/impact`) | `GET /api/v1/community/impact` (ETag) | Mount only | Longitudinal community impact metrics (invalidated + throttled) | `realtime.community` |
| `MemberProfilePage` (`/members/:id`), `SpeakerPortfolioPage` (`/speakers/:id`), `CertificateVerifyPage` (`/certificates/:code`) | `GET /members/:id`, `/speakers/:id`, `/certificates/:code` | Mount only | Speaker portfolio updates, public slides, member opt-in profile/activity | `realtime.community`, `realtime.speaker_proposals` |

### 2.2 Attendee Surfaces
| Page / Component | REST Endpoints | Previous Sync | Stale Data Gaps Covered by SSE | Module Flag |
|---|---|---|---|---|
| `MyEventsPage` (`/me`, `useMyEvents`), `MyVolunteerAssignmentsSection` | `GET /api/v1/me/registrations`, `/me/speaker-submissions`, `/me/volunteer-assignments` | Mount only | Registration approval/rejection/revocation, RSVP reconfirmation open/auto-release, volunteer decisions | `realtime.attendee_registration`, `realtime.volunteers` |
| `EventParticipationView` (`/me/events/:id`), `useParticipationTicket`, `MyTicketPage` | `GET /api/v1/me/participations/:id/ticket`, `/events/:id`, `/events/:id/lab-checklist` | Ticket revalidated on `visibilitychange`/focus only | Registration approval -> ticket minted, revocation/cancel -> ticket invalidated, check-in status, lab checklist changes | `realtime.attendee_registration`, `realtime.checkin`, `realtime.event_details` |
| `EventDirectoryPage` (`/events/:id/directory`) | `GET /api/v1/events/:id/directory`, `/directory/me` | Mount + local consent | Participant opt-in/opt-out directory updates | `realtime.event_details` |
| `AfterThisEventSection`, `EventPersonalRecapCard`, `MyCertificatePage`, `MyEngagementPage` (`/me/engagement`) | `GET /me/certificates`, `/me/recaps`, `/me/badges`, `/me/co-speaker-invitations`, `/events/:id/me/recap` | Mount only | Badges earned, certificates minted, recaps generated, co-speaker invitations received/updated | `realtime.community`, `realtime.speaker_proposals` |
| `NotificationBell` (Global TopNav), `NotificationsPage` (`/me/notifications`) | `GET /api/v1/me/notifications` | Mount + dropdown open + `CustomEvent` | New in-app notifications from outbox fan-outs / auto-release, read-state sync across tabs | `realtime.announcements` |
| `RsvpReconfirmPage` (`/rsvp/reconfirm`), `EventDetailPage` (announcements tab) | `POST /rsvp-reconfirmation/inspect`, `GET /events/:id/announcements` | Mount only | New organizer announcements, RSVP reconfirmation status changes | `realtime.announcements`, `realtime.attendee_registration` |

### 2.3 Speaker & Co-Speaker Surfaces
| Page / Component | REST Endpoints | Previous Sync | Stale Data Gaps Covered by SSE | Module Flag |
|---|---|---|---|---|
| `ApplyToSpeakPage` (`/events/:id/apply`) | `GET /api/v1/events/:id` | Mount only | CFP deadline / event status updates (protected with dirty-form notice!) | `realtime.event_details` |
| `MySubmissionDetailPage` (`/me/submissions/:id`), `SlideUploader`, `SubmissionCoSpeakersPanel`, `SpeakerFeedbackSummaryCard` | `GET /me/speaker-submissions/:id`, `/co-speakers`, `/feedback-summary` | Mount + local mutation | Admin approval/rejection/revision-request/revocation + reason, schedule slot assignment, slide approval & lock state, co-speaker acceptance/revocation, new session feedback | `realtime.speaker_proposals`, `realtime.community` |
| `MyEventsPage`, `MyEngagementPage` | `GET /api/v1/me/speaker-submissions`, `/me/co-speaker-invitations` | Mount only | Proposal review outcome, co-speaker invites | `realtime.speaker_proposals` |

### 2.4 Organizer / Scoped Event Staff & Admin Surfaces
*(Note: In this repository, Organizer capability is modeled as Global `Admin` OR Scoped `co_organizer` / `check_in_staff` via `event_staff_assignments`.)*

| Page / Tab / Component | REST Endpoints | Previous Sync | Stale Data Gaps Covered by SSE | Module Flag |
|---|---|---|---|---|
| `AdminEventDetailPage` (Parent + `EventSubNav`) | `GET /admin/events/:id`, `/notification-summary`, `/registrations`, `/speaker-submissions` | Mount + manual action | Cross-staff changes, new applications/proposals, capacity, event status | `realtime.event_details`, `realtime.review_queue` |
| — Tab 1: `AdminEventAttendeesTab` + `CuratedRegistrationControls` | Parent registrations + `/finalize-preview`, `/people-lookup` | Parent reload | New registrations, approvals/rejections/revokes, reconfirmations (preserve bulk selection & filters!) | `realtime.attendee_registration`, `realtime.review_queue` |
| — Tab 2: `AdminEventAgendaTab` | `GET/PUT /admin/events/:id/agenda` | Mount only | Concurrent agenda edits (dirty-form notice!) | `realtime.event_details` |
| — Tab 3: `AdminEventSubmissionsTab` | Parent `/admin/speaker-submissions` | Parent reload | New proposals, edits, resubmissions, withdrawals, reviews | `realtime.speaker_proposals`, `realtime.review_queue` |
| — Tab 4: `AdminEventNotificationsTab` + `AdminEventAnnouncementsSection` + `AdminEventChatopsCard` | `/notification-summary`, `/announcements`, `/chatops/endpoints` | Mount only | New announcements, email queue status, ChatOps endpoint changes (preserve open composer!) | `realtime.announcements`, `realtime.admin_dashboard` |
| — Tab 5: `AdminEventFeedbackTab` | `GET /admin/events/:id/feedback-summary`, `/feedback` | Mount only | New attendee event/session ratings & feedback | `realtime.community` |
| — Tab 6: `AdminEventRecapTab` | Parent event `recap_markdown`, `recording_url` | Parent reload | Concurrent recap/recording edits (dirty-form notice!) | `realtime.event_details` |
| — Tab 7: `AdminEventPhotosTab` + `AdminPhotoTakedownPanel` | `GET /admin/events/:id/photos`, `/photo-takedown-requests` | Mount + action | Photo uploads, reordering, album visibility, user takedown requests & resolutions | `realtime.event_details` |
| — Tab 8: `AdminEventSponsorsTab` | `GET /admin/events/:id/sponsors` | Mount + action | Sponsor attachments, ordering, tier/logo updates | `realtime.event_details` |
| — Tab 9: `AdminEventResourcesTab` | `GET /admin/resources?event_id=...` | Mount + action | Resource creates/edits/archives | `realtime.event_resources` |
| — Tab 10: `AdminEventAttributionTab` + `ReferralCodesManagerPanel` | `GET /admin/events/:id/attribution`, `/referral-codes` | Mount + action | Registration/check-in attribution funnel shifts, referral code updates | `realtime.analytics` |
| — Tab 11: `AdminEventLiveOpsTab` + `AdminEventPollsManager` | `/live-analytics`, `/questions?include_hidden=true`, `/venue-map`, `/polls` (ETag) | LiveOps: manual refresh! Polls: `useConditionalPoll` | Q&A questions/upvotes/moderation, live reactions/presence/analytics, polls (venue map builder protected by dirty notice!) | `realtime.live_qa`, `realtime.analytics`, `realtime.event_details` |
| — Tab 12: `AdminEventLuckyDrawTab` | `GET /admin/events/:id/lucky-draw` | Mount + manual button | Prize edits, winner draws/claims/forfeits, new check-ins enlarging eligible pool | `realtime.live_qa`, `realtime.checkin` |
| — Tab 13: `AdminEventIntakeTab` | `GET/PUT /admin/events/:id/intake-questions` | Mount only | Concurrent intake builder edits (dirty-form notice!) | `realtime.event_details` |
| — Tab 14: `AdminEventPrepTab` | `GET /admin/events/:id/prep-checklist` | Mount + action | Prep task assignments, status toggles, reordering, template application | `realtime.admin_dashboard` |
| — Tab 15: `AdminEventLabChecklistTab` | `GET/PUT /admin/events/:id/lab-checklist` | Mount only | Concurrent checklist edits (dirty-form notice!) | `realtime.event_details` |
| — Tab 16: `AdminEventVolunteersTab` | `GET /admin/events/:id/volunteer-{roles,assignments}` | Mount + action | Volunteer role edits, new applications, withdrawals, reviews, completions | `realtime.volunteers` |
| — Tab 17: `AdminEventStaffTab` | `GET /admin/events/:id/staff` | Mount + action | Staff role assignments & revocations | `realtime.admin_dashboard` |
| `AdminCheckInPage`, `AdminCheckInKioskPage` | `/check-ins/progress`, `/check-ins`, `/kiosk/config` | 18s/30s custom loops | Door check-in progress across multiple scanners, offline sync completions, kiosk config changes | `realtime.checkin` |
| `AdminEventPollPresenterPage` | `GET /admin/events/:id/polls` (ETag) | `useConditionalPoll` (3s) | Instant vote tally, open/close/reveal state | `realtime.live_qa` |
| `AdminLuckyDrawPresentPage` | `GET /admin/events/:id/lucky-draw` | Mount + manual refresh | Multi-operator draw/claim/forfeit + new check-ins | `realtime.live_qa`, `realtime.checkin` |
| `AdminRegistrationsQueuePage`, `AdminRegistrationDetailPage`, `AdminParticipationTrackingPage` | `/admin/registrations*`, `/admin/participation-tracking` | Mount + post-action | New applications, peer reviewer decisions, revokes, reconfirmations (preserve drawer/bulk selection/notes!) | `realtime.review_queue`, `realtime.attendee_registration` |
| `AdminReviewQueuePage`, `AdminSubmissionDetailPage` | `/admin/speaker-submissions*` | Mount + post-action | New proposals, edits, resubmissions, peer reviews, file uploads (preserve schedule/resource/notes forms!) | `realtime.review_queue`, `realtime.speaker_proposals` |
| `AdminEventsPage`, `AdminEventFormPage` | `/admin/events*` | Mount only | Event list mutations; form protected by dirty notice in edit mode | `realtime.admin_dashboard`, `realtime.event_details` |
| `AdminUsersPage`, `AdminUserDetailPage`, `MyStaffEventsPage` | `/admin/users*`, `/me/staff-events` | Mount + action | Role changes, suspensions/reactivations, manual verifications, staff grants/revokes | `realtime.admin_dashboard` |
| `AdminSeriesPage`, `AdminSponsorsPage` | `/admin/series`, `/admin/sponsors` | Mount + action | Series and sponsor catalog mutations | `realtime.public_events` |
| `AdminTopicBankPage`, `AdminResourcesPage` | `/admin/topic-bank`, `/admin/resources*`, `/reports` | Mount + action | Topic bank & resource catalog/user report updates | `realtime.community`, `realtime.event_resources` |
| `AdminAnalyticsPage` | `/admin/analytics/overview` | Mount + filter | Cross-event longitudinal registration/check-in/feedback shifts (throttled) | `realtime.analytics` |
| `AdminNotificationsPage`, `AdminChatopsPage`, `AdminPrepTemplatesPage`, `AdminHealthPage` | `/admin/email-notifications`, `/email-suppressions`, `/chatops/*`, `/prep-templates`, `/ops/health` | Mount + manual | Email delivery/suppression webhooks, ChatOps deliveries, prep templates, system health | `realtime.admin_dashboard` |
| `AdminAuditLogsPage`, `AdminSettingsPage` | `/admin/audit-logs`, `/admin/settings/{email-ownership,realtime}` | Mount only | Append-only audit entries, policy/feature flag changes | `realtime.audit_logs` |

---

## 3. Business Actions -> Realtime Topics & Authorization Matrix

| Business Action | Actor | DB Commit Point | Topics Emitted | Module Flag | Audience / Authorization |
|---|---|---|---|---|---|
| Event created / cloned (draft) | Admin | `events::lifecycle::{create,clone_event}` | `admin:events` | `realtime.admin_dashboard` | `AdminOnly` |
| Event updated (non-draft) | Admin | `events::lifecycle::update` | `event:{eid}:detail`, `public:events`, `admin:events`, `admin:audit_logs` (if policy/cap audited) | `realtime.event_details`, `realtime.public_events`, `realtime.admin_dashboard`, `realtime.audit_logs` | `Public` (non-draft) / `AdminOnly` (draft) |
| Event published / cancelled | Admin | `events::lifecycle::{publish,cancel}` | `public:events`, `event:{eid}:detail`, `admin:events`, `admin:audit_logs`, `community:impact` (throttled) | `realtime.public_events`, `realtime.event_details`, `realtime.admin_dashboard`, `realtime.audit_logs`, `realtime.community` | `Public` (event) + `AdminOnly` (admin/audit) |
| Event completed (scheduled task) | System | `events::Model::complete_past_with_outbox` | `public:events`, `event:{eid}:detail`, `admin:events`, `public:resources`, `community:impact` | `realtime.public_events`, `realtime.event_details`, `realtime.event_resources`, `realtime.community` | `Public`. The scheduler runs this in its own `task` process, whose hub has no browser connections, so these publishes reach no browser; the contribution board and admin topics come from the api process's notice watcher instead (section 7). |
| Event deleted | Admin | `events::lifecycle::delete` | `admin:events`, `admin:audit_logs`, `me:staff_events` (retired staff) | `realtime.admin_dashboard`, `realtime.audit_logs` | `AdminOnly` / `Users(retired_staff)` |
| Event recap / recording updated | Admin / `co_organizer` | `events::lifecycle::update_recap` | `event:{eid}:detail`, `public:resources`, `admin:audit_logs` | `realtime.event_details`, `realtime.event_resources`, `realtime.audit_logs` | `Public` (non-draft) + `AdminOnly` (audit) |
| Event agenda / intake / banner / venue map | Admin | `agenda::replace_agenda`, `put_intake_questions`, `event_banners::*`, `venue_maps::*` | `event:{eid}:schedule` / `event:{eid}:detail` / `event:{eid}:venue_map`, `public:events` (banner), `admin:audit_logs` | `realtime.event_details`, `realtime.public_events`, `realtime.audit_logs` | `Public` (non-draft) / `AdminOnly` (draft/audit) |
| Event photos / album / takedown | Admin / `co_organizer` / Participant | `services::event_photos::*` | `event:{eid}:photos`, `event:{eid}:takedowns`, `admin:audit_logs` | `realtime.event_details`, `realtime.audit_logs` | Album visibility (`Public` / `EventParticipants` / `EventStaff(CoOrganizer)`) |
| Registration created | Attendee | `participation::apply` | `me:registrations`, `event:{eid}:registrations`, `admin:registrations`, `admin:analytics` | `realtime.attendee_registration`, `realtime.review_queue`, `realtime.analytics` | `User(applicant)`, `EventStaff(CoOrganizer)`, `AdminOnly` |
| Registration approved / batch-approved / manual-add | Admin / `co_organizer` | `participation::{review,admin_actions}` | `me:registrations`, `me:tickets`, `event:{eid}:registrations`, `admin:registrations`, `event:{eid}:detail`, `public:events`, `admin:analytics`, `community:impact`, `admin:audit_logs`, `ControlSignal::RefreshPrincipal` | `realtime.attendee_registration`, `realtime.review_queue`, `realtime.event_details`, `realtime.public_events`, `realtime.analytics`, `realtime.community`, `realtime.audit_logs` | `User(applicant)`, `EventStaff(CoOrganizer)`, `Public` (capacity), `AdminOnly` |
| Registration rejected / revoked / cancelled / finalized / RSVP released | Attendee / Admin / `co_organizer` / System | `participation::{cancel,review,finalize,admin_actions}`, `rsvp_reconfirmation::*` | `me:registrations`, `me:tickets`, `event:{eid}:registrations`, `admin:registrations`, `event:{eid}:detail`, `public:events`, `admin:analytics`, `admin:audit_logs`, `ControlSignal::RefreshPrincipal` (if seat removed) | `realtime.attendee_registration`, `realtime.review_queue`, `realtime.event_details`, `realtime.public_events`, `realtime.analytics`, `realtime.audit_logs` | `User(applicant)`, `EventStaff(CoOrganizer)`, `Public` (capacity), `AdminOnly` |
| Participation restriction lifted | Admin | `participation::admin_actions::lift_participation_restriction` | `me:registrations`, `event:{eid}:registrations`, `admin:registrations`, `admin:audit_logs` | `realtime.attendee_registration`, `realtime.review_queue`, `realtime.audit_logs` | `User(target)`, `AdminOnly` |
| Check-in admitted / synced | Admin / `check_in_staff` | `models::event_check_ins::{admit_*,sync_batch}` | `event:{eid}:checkins`, `me:tickets`, `event:{eid}:lucky_draw`, `admin:analytics`, `community:impact`, `admin:audit_logs` | `realtime.checkin`, `realtime.attendee_registration`, `realtime.live_qa`, `realtime.analytics`, `realtime.community`, `realtime.audit_logs` | `EventStaff(CheckInStaff)`, `User(attendee)`, `EventStaff(CoOrganizer)`, `AdminOnly` |
| Kiosk config / lock / unlock | `check_in_staff` / `co_organizer` | `services::check_in_kiosk::*` | `event:{eid}:checkins`, `admin:audit_logs`, `ControlSignal::InvalidateSession` | `realtime.checkin`, `realtime.audit_logs` | `EventStaff(CheckInStaff)`, `AdminOnly`, Session owner |
| Proposal submitted / edited / withdrawn / resubmitted / files / co-speakers | Speaker / Co-speaker | `speaker_submissions::{proposals,co_speakers}`, `submission_files::upload` | `me:submissions`, `me:tickets` (if approved withdrawn/co-speaker changed), `event:{eid}:submissions`, `admin:submissions`, `event:{eid}:schedule` (if approved), `public:resources` (if shared) | `realtime.speaker_proposals`, `realtime.review_queue`, `realtime.event_details`, `realtime.event_resources` | `Users(primary+co_speakers)`, `EventStaff(CoOrganizer)`, `AdminOnly`, `Public` (approved program) |
| Proposal approved / rejected / revoked / changes / schedule / slides / resources | Admin / `co_organizer` | `speaker_submissions::admin_review` | `me:submissions`, `me:tickets`, `event:{eid}:submissions`, `admin:submissions`, `event:{eid}:schedule`, `public:resources` (slides/recording), `public:events` (speaker count), `admin:audit_logs` | `realtime.speaker_proposals`, `realtime.review_queue`, `realtime.event_details`, `realtime.event_resources`, `realtime.public_events`, `realtime.audit_logs` | `Users(primary+co_speakers)`, `EventStaff(CoOrganizer)`, `Public` (program/slides/resources), `AdminOnly` |
| Live Poll created / opened / closed / revealed / archived / voted | Admin / `co_organizer` / Voter | `services::event_polls::*` | `event:{eid}:polls`, `admin:audit_logs` | `realtime.live_qa`, `realtime.audit_logs` | `Public` (non-draft) + `EventStaff(CoOrganizer)` + `AdminOnly` (audit) |
| Q&A created / upvoted / moderated | Participant / Admin | `services::event_qa::*` | `event:{eid}:qa`, `me:engagement` (badge), `admin:audit_logs` | `realtime.live_qa`, `realtime.community`, `realtime.audit_logs` | `Public` (non-draft) + `AdminOnly` (audit) |
| Reactions / presence heartbeat | Participant | `services::live_interaction::*` | `event:{eid}:live` (throttled), `admin:analytics` (throttled) | `realtime.live_qa`, `realtime.analytics` | `Public` (non-draft) + `AdminOnly` |
| Lucky draw prize / draw / claim / forfeit | Admin / `co_organizer` | `services::lucky_draw::*` | `event:{eid}:lucky_draw`, `admin:audit_logs` | `realtime.live_qa`, `realtime.audit_logs` | `EventStaff(CoOrganizer)`, `AdminOnly` |
| Lab checklist edited / progress toggled | Admin / `co_organizer` / Participant | `services::lab_checklists::*` | `event:{eid}:lab_checklist`, `admin:audit_logs` | `realtime.event_details`, `realtime.audit_logs` | `Public` (items), `User(participant)` + `EventStaff(CoOrganizer)` (progress) |
| Announcement published | Admin | `services::announcements::create` | `event:{eid}:announcements`, `admin:audit_logs` | `realtime.announcements`, `realtime.audit_logs` | `EventParticipants { event_pid }` + `AdminOnly` |
| In-app notification created / read | `OutboxDispatchWorker` / Owner / System | `outbox_dispatch::perform`, `rsvp_reconfirmation::release_expired_for_event`, `user_notifications::*` | `me:notifications` | `realtime.announcements` | `User(recipient_id)` (BL-06 owner-only) |
| Networking directory opt-in / withdraw | Confirmed Participant | `services::networking_directory::*` | `event:{eid}:directory` | `realtime.event_details` | `EventParticipants { event_pid }` |
| Volunteer role / apply / withdraw / review / complete | Admin / `co_organizer` / User | `services::volunteers::*` | `event:{eid}:volunteers`, `me:volunteers`, `me:engagement` (badge), `admin:audit_logs` | `realtime.volunteers`, `realtime.community`, `realtime.audit_logs` | `Public` (roles), `User(applicant)` + `EventStaff(CoOrganizer)` (assignments) |
| Feedback / certificate / recap / member profile | User | `services::{feedback,recaps,members}`, `models::event_certificates` | `event:{eid}:feedback`, `me:engagement`, `admin:analytics` (throttled), `community:impact` (throttled) | `realtime.community`, `realtime.analytics` | `User(owner)`, `Users(session_speakers)`, `EventStaff(CoOrganizer)`, `Public` (impact) |
| Topic bank / Resources / Sponsors / Series / Referral codes | User / `co_organizer` / Admin | `services::{topic_bank,resources,sponsors,event_series,attribution}::*` | `community:topics`, `public:resources`, `admin:resources:reports`, `public:sponsors`, `event:{eid}:sponsors`, `public:series`, `admin:analytics`, `admin:audit_logs` | `realtime.community`, `realtime.event_resources`, `realtime.public_events`, `realtime.analytics`, `realtime.audit_logs` | `Public` (published catalogs), `AdminOnly` (reports/audit/analytics) |
| Users / Staff / Prep / Email Ops / ChatOps / Settings / Feature Flags | Admin | `services::{admin_users,event_staff,event_prep,admin_notifications,email_deliverability,chatops,email_ownership_policies,realtime::config}` | `admin:users`, `event:{eid}:staff`, `me:staff_events`, `event:{eid}:prep`, `admin:notifications`, `admin:chatops`, `admin:settings`, `admin:audit_logs`, `ControlSignal::{InvalidateUser,RefreshPrincipal}` | `realtime.admin_dashboard`, `realtime.audit_logs` | `AdminOnly`, `User(affected_staff)`, `EventStaff(CoOrganizer)` |
| Logout / Session revoke / Deactivate | Session holder | `controllers::{auth,me}::*` | `ControlSignal::{InvalidateSession,InvalidateUser}` | Always active (security) | Matching session / user streams close immediately |
| Webhook email delivery event | Mail provider | `services::email_deliverability::ingest_webhook_events` | `admin:notifications` | `realtime.admin_dashboard` | `AdminOnly` |

---

## 4. Backend SSE & Feature Flag Architecture

### 4.1 Components
- **`system_feature_flags` table + `RealtimeFeatureConfig`** (`src/services/realtime/config.rs`):
  - Stores `realtime.enabled` and the 14 `realtime.<module>` keys in PostgreSQL.
  - Maintains an atomic `tokio::sync::watch::Sender<Arc<RealtimeConfigSnapshot>>` in `ctx.shared_store`.
  - Updates commit in PostgreSQL inside `begin_locking_tx` alongside `admin_audit_logs` (`policy.realtime_feature_flags_updated`), then update the `watch` channel post-commit so every active SSE stream reacts immediately.
- **`RealtimeHub` & `RealtimeTransport`** (`src/services/realtime/hub.rs`):
  - Defines an internal `RealtimeTransport` trait (`publish`, `subscribe`, `replay_since`) implemented by `InMemoryBroadcastTransport` (`tokio::sync::broadcast` + bounded `VecDeque` ring buffer).
  - Enforces bounded channel capacity, per-topic throttles, and connection limits (`max_total_connections`, `max_connections_per_user`, `max_connections_per_ip`) via RAII `ConnectionGuard`.
  - Future multi-instance scaling only requires implementing `RealtimeTransport` over PostgreSQL `LISTEN/NOTIFY` or Redis Pub/Sub without modifying any controller or service call site.
- **SSE Endpoint (`GET /api/v1/events/stream`)** (`src/controllers/realtime.rs`, `src/services/realtime/stream.rs`):
  - Returns `503 Service Unavailable` (`realtime_disabled`) if `realtime.enabled` is `false`.
  - Reads existing HttpOnly session cookie via `OptionalUser`, resolves `StreamPrincipal` once, drops the DB connection, and opens an `axum::response::sse::Sse` stream driven by `async_stream::stream!` and `tokio::select!`.
  - Emits heartbeats (`event: heartbeat` comment/keep-alive) every `settings.realtime.heartbeat_seconds` (default 20s) and caps individual stream lifetimes (`max_stream_lifetime_seconds`, default 600s, or earlier at `session.expires_at`) so long-lived clients periodically re-validate session cookies on reconnect.
  - Replays missed authorized events on reconnect via `Last-Event-ID`, or sends `event: resync` when the client lagged beyond the ring buffer.

- **Account context on the stream (Multi-account Switch, ADR-056)**:
  - `EventSource` cannot send headers, so the SPA declares the identity it renders as `GET /api/v1/events/stream?account_context=<user pid | anonymous>`. The session guard (`src/middleware/auth_security.rs`) reads that single query value for this route only and answers `409 account_context_mismatch` when it differs from the cookie's identity, exactly like `X-Account-Context` on other requests (`400 invalid_account_context` for a malformed or repeated value). The query is not logged (Nginx logs `$uri`; `SafeRequestLog` drops the query).
  - Streams are bound to the session they were opened with. Every multi-account operation that ends a browser's use of a session publishes `ControlSignal::InvalidateSession(session_id)` after commit (`account_sessions::publish_invalidations`): every switch (for the departing session, whether it stays valid as an ordinary member or is revoked as a privileged one), Remove, Sign out of all accounts on this browser, Regroup (the abandoned members), Logout Current, the flag-off dissolution at the next sign-in or sign-out, and a sign-in that replaces a member's session (re-authentication or `login_replaced`). The hub closes the matching streams at once, so no stream keeps delivering a departed or revoked account's events.
  - A switch keeps the departing ordinary account's session valid, but its streams close. In another tab that still renders that account, the stream's error handler fetches `/api/v1/config/realtime` with the old `X-Account-Context`, gets `409 account_context_mismatch`, and the tab shows the transition overlay and reloads as the new account; the new document connects with the new `account_context`.

---

## 5. Frontend Architecture & UX Guarantees

- **`EventStreamManager`** (`frontend/src/lib/eventStream.ts`):
  - Single shared `EventSource('/api/v1/events/stream', { withCredentials: true })` per browser tab.
  - StrictMode-safe 150ms disconnect grace window avoids duplicate connections during React 19 Strict Mode double-mount.
  - Exponential backoff (`1s -> 2s -> 4s -> 8s -> 16s -> 30s` + jitter), `visibilitychange` pause (5s after hiding) and immediate reconnect + resync on return, `online`/`offline` handling, and cross-tab config synchronization via `BroadcastChannel('eventhub-realtime-config')`.
- **`RealtimeContext` & Hooks** (`frontend/src/context/RealtimeContext.tsx`, `src/hooks/useEventStream.ts`, `src/hooks/useRealtimeDirtyNotice.ts`):
  - Fetches `GET /api/v1/config/realtime` on bootstrap; if unavailable or `enabled === false`, never opens an SSE connection.
  - `useRealtimeSubscription` triggers debounced silent refresh callbacks when matching topics arrive and their module flag is effectively enabled.
  - `useRealtimeDirtyNotice` protects editable forms (`AdminEventFormPage`, `AdminEventAgendaTab`, `AdminEventRecapTab`, `AdminEventIntakeTab`, `AdminEventLabChecklistTab`, Venue Map Builder, `MySubmissionDetailPage`, `AdminSubmissionDetailPage`, `ApplyToSpeakPage`): silently refreshes when clean, or surfaces `<RemoteUpdateNotice />` without overwriting unsaved edits when dirty.
- **`useConditionalPoll` Fallback** (`frontend/src/lib/polling.ts`):
  - When SSE is `live`, periodic timer polling is paused to eliminate duplicate network traffic.
  - When SSE drops (`reconnecting`), fallback polling engages automatically using ETag / `If-None-Match` (`304 Not Modified`).
  - When realtime is disabled globally or for that module, surfaces with `fallbackOnlyWhenRealtimeEnabled: true` cease background polling while preserving normal REST loads and manual refresh.

- **Account switches (ADR-056)**:
  - `buildEventStreamUrl()` adds `?account_context=` on every (re)connect from `lib/accountContext.ts`; before the first bootstrap the tab connects without it.
  - When the tab learns that the browser now holds another account (a `409`, a broadcast, a focus refresh), the transition handler calls `eventStreamManager.suspend()` before showing the overlay, so nothing more is received as the previous account; the reload as the new account opens a fresh stream. "Switch back" in place calls `resume()`.

---

## 6. Reverse Proxy (Nginx & Cloudflare) & Operations Runbook

### 6.1 Nginx (`deploy/nginx/nginx.conf.template`)
`location = /api/v1/events/stream` explicitly configures:
- `proxy_buffering off;`
- `proxy_cache off;` / `proxy_no_cache 1;` / `proxy_cache_bypass 1;`
- `gzip off;`
- `proxy_http_version 1.1;` with `proxy_set_header Connection "";`
- `proxy_read_timeout 3600s; proxy_send_timeout 60s;`
- `Cache-Control: no-cache, no-store, no-transform`

### 6.2 Cloudflare Configuration Checklist
When placing Cloudflare in front of Nginx:
1. **Cache Rule**: Bypass cache for URI Path equals `/api/v1/events/stream` (and `/api/v1/config/realtime`).
2. **Speed / Optimization**: Ensure Email Address Obfuscation, Rocket Loader, and Auto-Minify do not rewrite `/api/*` responses.
3. **Idle Timeout**: Cloudflare enforces a ~100s read idle timeout on proxied HTTP connections. The backend's default **20s SSE heartbeat** keeps the stream active well within Cloudflare's window.
4. **Compression**: `Cache-Control: no-transform` + `Content-Type: text/event-stream` prevents Cloudflare proxy buffering/re-compression.

### 6.3 Operational Runbook
- **Inspect Live Status**: Navigate to **Admin -> Settings -> Realtime & Live Updates** (`GET /api/v1/admin/settings/realtime`) to check `active_connections`, enabled module count, and configuration audit history.
- **Incident Mitigation**: Toggle `Enable Realtime Updates` OFF (or toggle an individual noisy module OFF) in Admin Settings. All connected SSE clients receive `config_changed` and close their connections immediately without redeploying or disabling REST APIs.
- **Persistence**: Flag states live in PostgreSQL (`system_feature_flags`) and survive backend restarts. Every change writes an append-only row to `admin_audit_logs` (`policy.realtime_feature_flags_updated`).

## 7. Community Contribution Topics (ADR-057)

The hub lives inside each process. Ledger writes from task processes (event completion, `contributions_backfill`, `contributions_reconcile`) therefore can't publish to browsers, so the api process runs `ContributionNoticeWatcher` (`src/services/contributions/notice_watcher.rs`, started from `Hooks::after_routes`). Every `notice_watch_interval_seconds` (15 s in production, 3 s in development, 300 s in test) it reads `revision` and `public_revision` of `contribution_ledger_state`, which every ledger writer bumps in its own transaction. It runs no query while neither `realtime.community` nor `realtime.admin_dashboard` is effective, takes a baseline on its first effective tick (and again when the counters go down after a truncate), and logs one `warn` per streak of failed reads.

| Topic | Module | Audience | Published by |
|---|---|---|---|
| `community:leaderboard` | `realtime.community` | `Public` | the watcher when `public_revision` grew (unthrottled, at most one per tick); the api process after commit, throttled to one per 5 s, when a member's public visibility changed (profile save, admin suspend or reactivate) |
| `admin:contributions` | `realtime.admin_dashboard` | `AdminOnly` | the watcher when `revision` grew |
| `member:{pid}:contributions` | `realtime.community` | `Public` | the writing process after commit, for publicly eligible members (reaches browsers only for writes in the api process: admin operations, Q&A and topic moderation, volunteer completion, offline sync, event deletion) |
| `me:contributions` | `realtime.community` | `Users(affected members)` | the writing process after commit (same limit) |

Payloads carry no data. The leaderboard and contribution pages show `RemoteUpdateNotice` ("Refresh") instead of reordering. With realtime off, the board shows the notice when a later page load sees a newer `latest_revision`.