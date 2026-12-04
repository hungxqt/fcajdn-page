Hi {{ recipient_name }},

{{ event.title }} is coming up soon. Please let us know if you still plan to attend.

When
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if event.venue_maps_url %}
Map: {{ event.venue_maps_url }}{% endif %}

Confirm your seat:
{{ confirm_url }}

Release your seat so another member can attend:
{{ release_url }}
{% if auto_release_deadline_local %}
Important: This event requires confirmation by {{ auto_release_deadline_local }}. Unconfirmed seats after this deadline are automatically released so waiting applicants can be approved.
{% else %}
Opening either link lets you confirm your choice on the page. Your seat remains reserved unless you explicitly release it.
{% endif %}
Event details: {{ event_url }}

Questions? Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang