Hi {{ recipient_name }},

{{ event.title }} is coming up soon. We look forward to seeing you!
{% if reconfirmation_confirmed %}
Seat confirmed: Thanks for confirming your attendance.
{% endif %}{% if reconfirmation_pending %}
Still coming? Please confirm or release your seat:
- Confirm my seat: {{ reconfirmation_confirm_url }}
- Release my seat: {{ reconfirmation_release_url }}
{% if auto_release_deadline_local %}Cutoff deadline: {{ auto_release_deadline_local }} (unconfirmed seats after this cutoff are automatically released).
{% endif %}{% endif %}
When
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if event.venue_maps_url %}
Map: {{ event.venue_maps_url }}{% endif %}

Your ticket
Your ticket and, for online or hybrid events, the join link are on your event page. Please bring your QR ticket.
{{ ticket_url }}

Event details:
{{ event_url }}

If you can no longer come, please cancel early so someone else can take your place.

Enjoy the event!

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
