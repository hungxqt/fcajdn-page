# 06 - event_published

**Sent:** Sent to every user who has "new event" notifications enabled when an event is published. This is the only mail with preferences and unsubscribe links (the only one where they exist today).

**Subject:** `New event: {{ event.title }}`

```
Hi {{ recipient_name }},

A new FCAJ Da Nang event has been announced: {{ event.title }}

When?
{{ event.starts_at_local }}

Where?
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}

See the details and register here:
{{ event_url }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang

You are receiving this e-mail because you turned on notifications for new events.
Manage notifications: {{ preferences_url }}
Unsubscribe: {{ unsubscribe_url }}
```
