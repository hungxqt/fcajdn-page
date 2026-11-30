Hi {{ recipient_name }},

A new FCAJ Da Nang event has been announced: {{ event.title }}

When
{{ event.starts_at_local }}

Where
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if event.venue_maps_url %}
Map: {{ event.venue_maps_url }}{% endif %}

See the details and register here:
{{ event_url }}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang

You're receiving this email because you turned on notifications for new events.
Manage notifications: {{ preferences_url }}
Unsubscribe: {{ unsubscribe_url }}
