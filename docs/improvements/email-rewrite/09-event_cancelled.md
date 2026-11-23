# 09 - event_cancelled

**Sent:** Sent to registered users when the organizers cancel an event. Never includes `cancellation_reason` today.

**Subject:** `Cancelled: {{ event.title }}`

```
Hi {{ recipient_name }},

We are sorry to tell you that {{ event.title }} has been cancelled.

Was scheduled for
{{ event.starts_at_local }}

What happens next?
Your ticket for this event is void. You do not need to do anything.
We hope to see you at one of our next events.

Event page:
{{ event_url }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
