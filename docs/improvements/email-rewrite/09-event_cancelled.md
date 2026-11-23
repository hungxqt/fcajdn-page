# 09 - event_canceled

**Sent:** Sent to registered users when the organizers cancel an event. Never includes `cancellation_reason` today.

**Subject:** `[FCAJ] Canceled: {{ event.title }}`

```
Hi {{ recipient_name }},

We're sorry to let you know that {{ event.title }} has been canceled.

Was scheduled for
{{ event.starts_at_local }}

Next steps
Your ticket for this event is void. You don't need to do anything.
We hope to see you at one of our next events.

Event page:
{{ event_url }}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
