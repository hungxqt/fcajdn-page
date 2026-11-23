# 20 - PROPOSED NEW E-MAIL: attendee_registration_cancelled

**Status: proposal, does not exist today.** When a user cancels their own registration, no e-mail is sent.

Trigger: the user cancels their own registration (from the event page or `/me/events/{eventId}`).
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
Your ticket (QR code) is no longer valid. You do not need to do anything else.
Changed your mind? If registration is still open, you can register again from the event page:
{{ event_url }}

Thanks for letting us know, so we can offer your seat to someone else.

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Registration cancelled", neutral grey accent, "Was scheduled for" block, secondary button "View event page" -> `{{ event_url }}`.

**Variables:** `recipient_name`, `event.title`, `event.starts_at_local` (new English format), `event_url`. All already exist in `build_event_cancelled`, so the builder can be modelled on it.

## Code changes required (this is a NEW e-mail type)
- New migration that drops and re-adds `ck_outbox_events_type` and `ck_email_notifications_type` including `attendee_registration_cancelled` (pattern: `migration/src/m20261119_000001_speaker_revocation_and_revision_controls.rs`).
- New notification type in `src/models/email_notifications.rs`, builder in `src/mailers/event_notifications.rs`, include_dir static + `render_from_dir` mapping, enqueue in the cancel-registration service, entry in `admin_manual_emails.rs` preview list if previews are per type.
- Render test (text + html, no `online_url`, HTML escaping, subject without newline).

## Decisions
**[DECISION]** Send this mail at all? Pros: confirms the action, matches Google's event mails, protects against accidental or hijacked-session cancels. Cons: one more mail type and migration.

**[DECISION]** Cancelling after approval vs cancelling a pending application: same mail, or a shorter one for pending ("You withdrew your application")? Draft above covers both with the neutral "registration".

**[DECISION]** "you can register again": only true if the backend allows re-registration after cancel and registration is open. Remove otherwise.
