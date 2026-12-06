Hi {{ recipient_name }},

This is a friendly reminder about your approved volunteer shift as "{{ role_title }}" at {{ event.title }}.

When
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if event.venue_maps_url %}
Map: {{ event.venue_maps_url }}{% endif %}
{% if briefing_note %}
Briefing note
{{ briefing_note }}
{% endif %}
View your volunteer assignment:
{{ volunteer_url }}

Unsubscribe from volunteer update emails: {{ unsubscribe_url }}
Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang