Hi {{ recipient_name }},

Thanks for applying to volunteer as "{{ role_title }}" for {{ event.title }}.
We've received your application and the organizers will review it shortly.

When
{{ event.starts_at_local }}

Where
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if event.venue_maps_url %}
Map: {{ event.venue_maps_url }}{% endif %}

Manage your volunteer application:
{{ volunteer_url }}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang