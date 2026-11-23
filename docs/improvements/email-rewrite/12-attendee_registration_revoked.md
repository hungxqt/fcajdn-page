# 12 - attendee_registration_revoked

**Sent:** Sent to an attendee whose already-approved seat is withdrawn by an admin ("revoke"). Never includes the admin note today (`notes_to_admin` / `review_note` are excluded by design).

**Subject:** `[FCAJ] Your seat for {{ event.title }} has been withdrawn`

```
Hi {{ recipient_name }},

We're sorry to let you know that, after further review, the organizers have withdrawn your seat for {{ event.title }}.

What this means
Your QR ticket for this event is no longer valid.
{% if revoke_note %}
Note from the organizers
{{ revoke_note }}
{% endif %}
Next steps
You don't need to do anything. You can see the status of your registration here:
{{ registration_url }}

We're sorry for the change and thank you for your interest in the event. We hope to see you at a future event.

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
