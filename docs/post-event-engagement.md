# Post-event Engagement

Implements the two post-event workflows for completed events:

1. **Post-event Follow-up Email** (`event.post_event_followup` -> `post_event_followup`)
2. **After this event** unified hub on `EventDetailPage`

---

## 1. Post-event Follow-up Email

### 1.1 Trigger & Migration
- **Migration**: [`migration/src/m20262104_000001_post_event_followup_notifications.rs`](../migration/src/m20262104_000001_post_event_followup_notifications.rs) (additive, reversible `down()`).
  - Expands `ck_notification_preferences_type` to allow `'post_event_followup'` and adds `ck_notification_preferences_type_scope` so scoped (`series_id` / `topic_tag`) rows remain restricted to `'event_published'`.
  - Expands `ck_outbox_events_type` and `ck_outbox_events_fanout_bound` to include `'event.post_event_followup'`.
  - Expands `ck_email_notifications_type` to include `'post_event_followup'`.
  - Never backfills historical `completed` events.
- **Trigger**: [`events::Model::complete_past_with_outbox`](../src/models/events.rs) (invoked by `CompletePastEvents` in `src/tasks/complete_past_events.rs` and `events::Model::complete_past`) atomically marks `published` events whose `ends_at <= now()` as `completed` (`completed_at = now()`) and inserts an `event.post_event_followup` outbox row in the same database transaction for newly transitioned rows only, followed by best-effort post-commit worker enqueueing (`enqueue_after_commit`).

### 1.2 Recipient Eligibility, Deduplication & Rechecks
- **Fan-out**: [`src/services/outbox/followup_fanout.rs`](../src/services/outbox/followup_fanout.rs) runs keyset-paginated batches over `event_participations.id` inside leased transactions (`OutboxDispatchWorker`).
- **One email per `(event_id, user_id)`**: inserts into `email_notifications` using `ON CONFLICT (dedupe_key) DO NOTHING`.
- **Eligible participants**:
  - Active, email-verified users who pass email ownership policy checks (when enforced), are not present in `email_suppressions`, are not under restriction/revocation, and have not opted out of `post_event_followup`, AND hold either:
    - Confirmed registration (`attendee` / `registered`) with a recorded check-in (`event_check_ins`), OR
    - Approved primary speaker (`speaker` / `approved`), OR
    - Active approved co-speaker (`co_speaker` / `approved`) tied to an approved primary talk.
- **Delivery-time stale rechecks & retries**: [`src/services/email_notifications/recheck.rs`](../src/services/email_notifications/recheck.rs) re-verifies event status (`completed`), participation eligibility, account status, email verification/ownership, and opt-out state right before SMTP send (`SendEmailNotificationWorker`), preserving existing exponential backoff / transient SMTP retry behavior.

### 1.3 Content, Preferences & Admin Support
- **Template**: [`src/mailers/event_notifications.rs`](../src/mailers/event_notifications.rs) and `src/mailers/event_notifications/post_event_followup/{subject.t, text.t, html.t}`.
  - Includes recipient greeting, event title, organizer attribution, local date/location, stable deep links (`#after-this-event`, `#materials`, `#feedback`, `#certificate`, `#personal-recap`), CTA links into feedback/speaker dashboard/certificates/personal recap, notification settings URL, and RFC 8058 one-click unsubscribe headers.
  - Never embeds short-lived presigned S3/MinIO download URLs, `online_url`, or private/per-reviewer ratings.
- **Preferences & Unsubscribe**: `NotificationType::PostEventFollowup` in [`src/models/notification_preferences.rs`](../src/models/notification_preferences.rs) and [`src/services/notification_preferences.rs`](../src/services/notification_preferences.rs) defaults `email_enabled = true` and supports per-type opt-out and `/unsubscribe`.
- **Admin Manual Emails**: [`src/services/admin_manual_emails.rs`](../src/services/admin_manual_emails.rs), [`src/views/notifications.rs`](../src/views/notifications.rs), and [`frontend/src/components/admin/manual-email/catalog.ts`](../frontend/src/components/admin/manual-email/catalog.ts) support preview, test-send, audience dispatch on `completed` events, and resend.

---

## 2. After this event & Feedback Guards

- **UI Hub**: [`frontend/src/components/events/AfterThisEventSection.tsx`](../frontend/src/components/events/AfterThisEventSection.tsx) mounted in [`frontend/src/pages/public/EventDetailPage.tsx`](../frontend/src/pages/public/EventDetailPage.tsx) once the event has ended (`status === 'completed'`, or `ends_at` has passed while the completion task catches up). Two areas under the `After this event` heading, both built from one row layout (icon, title and description, actions) with hairline dividers and no nested cards. Deep-link fragments stay stable for the follow-up email and the resource library: `#after-this-event`, `#materials`, `#photos`, `#feedback`, `#talk-feedback`, `#certificate`, `#personal-recap` (a participant-only fragment falls back to the hub for guests).
  - **Event materials** (everyone): event recording, the organizer **Event recap** (`recap_markdown`, expandable), per-talk slides (short-lived presigned download, `Sign in to download slides` for guests), per-talk recording and repository links, and the photo gallery. With nothing published it shows one line, "Slides, recordings, photos and event recap will appear here once published.", plus `Browse resource library`.
  - **Your participation** (confirmed `attendee/registered` or approved `speaker`/`co_speaker` only; hidden for guests, other members and restricted viewers):
    - **Event feedback** (attendees): `Submit feedback` / `Edit feedback` / `View feedback` link to the `?tab=feedback` view ([`EventFeedbackPanel.tsx`](../frontend/src/components/feedback/EventFeedbackPanel.tsx)); `Feedback closed` after the 30-day window. State comes from `API-78` (`can_submit`, `unavailable_reason`, `closes_at`, `event_feedback`).
    - **Talk feedback** (approved speakers and co-speakers): `View talk feedback` opens `/me/submissions/:id` (anonymous aggregate). Speakers cannot rate their own talk.
    - **Certificate**: `Download certificate` opens `/me/participations/:id/certificate` (mint or fetch, `API-130`) for checked-in attendees and approved speakers; `Certificate not yet available` before completion; registered attendees without a check-in are told only checked-in attendees receive one.
    - **Personal recap**: per-participant summary (`/me/recap`): `View recap` expands it (share card, refresh); `Personal recap is not yet available` with `Create recap` until one is generated.
  - The `Supported by` sponsor band renders below the hub. Certificate verification is not part of the event page.
- **Certificate verification**: public, no sign-in. `/certificates` asks for a code; `/certificates/:code` shows the result (`API-131`: zero PII, `404` for unknown codes and for owners whose account is not active). Linked from the site footer (`Verify certificate`); the certificate page prints the verification URL and its QR code on the PDF sheet.- **Backend Co-Speaker Self-Rating Guard**: [`src/services/feedback.rs`](../src/services/feedback.rs) (`upsert_session_feedback`) checks both `speaker_part.user_id` and accepted `speaker_submission_co_speakers` rows before checking attendee registration eligibility, returning `403 cannot_rate_own_session` even when the speaker or co-speaker also holds a checked-in attendee ticket.
