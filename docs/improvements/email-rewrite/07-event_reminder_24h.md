# 07 - event_reminder_24h

**Sent:** Sent about 24 hours before start to users with a confirmed registration.

**Subject:** `Reminder: {{ event.title }}`

```
Hi {{ recipient_name }},

{{ event.title }} is coming up soon. We look forward to seeing you!

When?
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where?
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}

Your ticket
Your ticket and, for online or hybrid events, the join link are on your event page. Please bring your QR ticket.
{{ ticket_url }}

Event details:
{{ event_url }}

If you can no longer come, please cancel early so someone else can take your place.

Enjoy the event!

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
