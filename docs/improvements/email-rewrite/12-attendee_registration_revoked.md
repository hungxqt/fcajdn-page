# 12 - attendee_registration_revoked

Template folder: `src/mailers/event_notifications/attendee_registration_revoked/`.
Sent to an attendee whose already-approved seat is withdrawn by an admin ("revoke"). Never includes the admin note today (`notes_to_admin` / `review_note` are excluded by design).

## Current
Subject: `Thay đổi suất tham dự: {{ event.title }}`
> Sau khi xem xét lại, Ban tổ chức rất tiếc phải thu hồi suất tham dự sự kiện "{{ event.title }}" của bạn. Chúng tôi xin lỗi vì sự thay đổi này và cảm ơn bạn đã quan tâm. Xem thông tin tham gia: {{ registration_url }}

## New draft
**Subject:** `Your seat for {{ event.title }} has been withdrawn`

**Text version**
```
Hi {{ recipient_name }},

We are sorry to tell you that, after a new review, the organizers have withdrawn your seat for {{ event.title }}.

What this means
Your QR ticket for this event is no longer valid.
{% if revoke_note %}
Note from the organizers
{{ revoke_note }}
{% endif %}
What happens next?
You do not need to do anything. You can see the status of your registration here:
{{ registration_url }}

We are sorry for the change and thank you for your interest in the event. We hope to see you at a future one.

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Your seat was withdrawn" (neutral grey/red accent, not alarming), "What this means" block, optional "Note from the organizers" quote block shown only `{% if revoke_note %}` (`{{ revoke_note | escape_html }}`), button "View my registration" -> `{{ registration_url }}`.

**Variables today:** `recipient_name`, `event.title`, `registration_url` (becomes `{FRONTEND_URL}/me/events/{eventId}`), plus `contact_url`.

**[NEEDS NEW VARIABLE: revoke_note]** the note the admin typed when revoking; the block appears only when a note was entered. Today it is deliberately not mailed (Rust change to pass it in). Because the text is sent verbatim, the revoke dialog should say "This note will be e-mailed to the attendee" (frontend change).

Backend check before release: confirm the QR ticket is invalidated on revoke, otherwise "no longer valid" is not true.
