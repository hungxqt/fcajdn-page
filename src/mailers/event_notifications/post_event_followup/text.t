Hi {{ recipient_name }},

Thank you for joining us at {{ event.title }}!

Event details
Title: {{ event.title }}
Organizer: {{ organizer_name }}
When: {{ event.starts_at_local }} - {{ event.ends_at_local }}
Where: {{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if event.venue_maps_url %}
Map: {{ event.venue_maps_url }}{% endif %}

After this event hub:
{{ after_event_url }}

Event Materials
{{ materials_summary }}
Browse materials:
{{ materials_url }}

Share Your Feedback
{{ feedback_summary }}
{{ feedback_cta_label }}:
{{ feedback_url }}{% if submission_url %}
Speaker dashboard & anonymous feedback:
{{ submission_url }}{% endif %}

Your Certificate
{{ certificate_summary }}
{{ primary_certificate_label }}:
{{ primary_certificate_url }}{% if secondary_certificate_url %}
{{ secondary_certificate_label }}:
{{ secondary_certificate_url }}{% endif %}

Recaps
Event Recap: {{ event_recap_summary }}
Personal Recap: {{ personal_recap_summary }}
Open Personal Recap:
{{ personal_recap_url }}
{% if sponsors and sponsors | length > 0 %}
Thank you to our event sponsors
{% for sponsor in sponsors %}- {{ sponsor.name }} ({{ sponsor.tier_label }}){% if sponsor.custom_note %} - {{ sponsor.custom_note }}{% endif %}{% if sponsor.website_url %} | Website: {{ sponsor.website_url }}{% endif %}{% if sponsor.promo_url %} | {{ sponsor.promo_label }}: {{ sponsor.promo_url }}{% endif %}
{% endfor %}{% endif %}
Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang

You're receiving this post-event follow-up email because you participated in {{ event.title }}.
Manage notifications: {{ preferences_url }}
Unsubscribe: {{ unsubscribe_url }}