# 20 - PROPOSED NEW E-MAIL: attendee_registration_cancelled

**Status: proposal, does not exist today (decision: send it).** When a user cancels their own registration, no e-mail is sent. Backend work needed: new e-mail type 20 needs a migration (see below).

Trigger: the user cancels their own APPROVED (registered) seat, from the event page or `/me/events/{eventId}`.
Not sent when the user withdraws a still-pending application (see decisions).
Recipient: that user only.
Suggested template folder: `src/mailers/event_notifications/attendee_registration_cancelled/` (`subject.t`, `text.t`, `html.t`).

## Draft
**Subject:** `You cancelled your registration: {{ event.title }}`

**Text version**
```
Hi {{ recipient_name }},

You have cancelled your registration for {{ event.title }}. Your seat has been released.

Was scheduled for
{{ event.starts_at_local }}

What happens next?
Your QR ticket is no longer valid. You do not need to do anything else.
Changed your mind? If registration is still open, you can apply again from the event page:
{{ event_url }}

Thanks for letting us know early, so we can offer your seat to someone else.

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Registration cancelled", neutral grey accent, "Was scheduled for" block, secondary button "View event page" -> `{{ event_url }}`.

**Variables:** `recipient_name`, `event.title`, `event.starts_at_local` (new English format), `event_url`, `contact_url`. All already exist in `build_event_cancelled`, so the builder can be modelled on it.

## Code changes required (this is a NEW e-mail type)
- New migration that drops and re-adds `ck_outbox_events_type` and `ck_email_notifications_type` including `attendee_registration_cancelled` (pattern: `migration/src/m20261119_000001_speaker_revocation_and_revision_controls.rs`).
- New notification type in `src/models/email_notifications.rs`, builder in `src/mailers/event_notifications.rs`, include_dir static + `render_from_dir` mapping, enqueue in the cancel-registration service (only when the cancelled registration was approved), entry in `admin_manual_emails.rs` preview list if previews are per type.
- Render test (text + html, no `online_url`, HTML escaping, subject without newline).

## Decisions taken
- Send the mail: yes. It confirms the action, matches Google's event mails and warns the user if someone else cancelled from a hijacked session.
- Pending applications: no mail. Withdrawing a pending application does not hold a seat, so there is nothing to release; the My events page already shows the new status. Only cancelling an approved seat sends this mail.
- "You can apply again": kept, but phrased conditionally ("If registration is still open"). Backend check before release: confirm re-registration after cancel is allowed; remove the sentence if it is not.
