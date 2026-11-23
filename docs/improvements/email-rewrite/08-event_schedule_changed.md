# 08 - event_schedule_changed

**Sent:** Sent to registered users when the organizers change the event time or venue.

**Subject:** `Updated: date or location changed for {{ event.title }}`

```
Hi {{ recipient_name }},

The date or location of {{ event.title }} has changed. Please check the new details below.

New time
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}{% if previous_starts_at_local %}
Was: {{ previous_starts_at_local }}{% endif %}

New location
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if previous_venue_name %}
Was: {{ previous_venue_name }}{% endif %}

Your registration and ticket are still valid. If the new plan does not work for you, please cancel early so someone else can take your place.

View your ticket:
{{ ticket_url }}

Event details:
{{ event_url }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
