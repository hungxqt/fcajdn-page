Hi {{ recipient_name }},

{% if approved %}Good news: your volunteer application for "{{ role_title }}" at {{ event.title }} has been approved!

When
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if event.venue_maps_url %}
Map: {{ event.venue_maps_url }}{% endif %}
{% if briefing_note %}
Briefing note from the organizers
{{ briefing_note }}
{% endif %}
View your volunteer assignment:
{{ volunteer_url }}
{% else %}Thank you for volunteering for "{{ role_title }}" at {{ event.title }}.

Unfortunately, we couldn't assign you to this volunteer role this time.
{% if briefing_note %}
Note from the organizers
{{ briefing_note }}
{% endif %}
You can still participate in the event or apply for another open role if available:
{{ volunteer_url }}
{% endif %}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang