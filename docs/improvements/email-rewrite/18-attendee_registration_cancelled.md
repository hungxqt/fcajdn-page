# 18 - attendee_registration_cancelled (NEW e-mail, not sent today)

**Sent:** **Status: proposal, does not exist today (decision: send it).** When a user cancels their own registration, no e-mail is sent. Backend work needed: new e-mail type 20 needs a migration (see below). Trigger: the user cancels their own APPROVED (registered) seat, from the event page or `/me/events/{eventId}`. Not sent when the user withdraws a still-pending application (see decisions). Recipient: that user only. Suggested template folder: `src/mailers/event_notifications/attendee_registration_cancelled/` (`subject.t`, `text.t`, `html.t`).

**Subject:** `You cancelled your registration: {{ event.title }}`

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
