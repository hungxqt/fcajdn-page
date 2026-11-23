# 12 - attendee_registration_revoked

**Sent:** Sent to an attendee whose already-approved seat is withdrawn by an admin ("revoke"). Never includes the admin note today (`notes_to_admin` / `review_note` are excluded by design).

**Subject:** `Your seat for {{ event.title }} has been withdrawn`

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
