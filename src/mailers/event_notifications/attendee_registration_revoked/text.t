Hi {{ recipient_name }},

{% if after_approval %}We're sorry to let you know that, after further review, the organizers have withdrawn your seat for {{ event.title }}.

What this means
Your QR ticket for this event is no longer valid, and self-service registration or speaker submission for this event is disabled.
{% else %}We're sorry to let you know that, after review, the organizers have revoked your registration request for {{ event.title }}.

What this means
Your pending registration is closed, and self-service registration or speaker submission for this event is disabled.
{% endif %}{% if revoke_note %}
Note from the organizers
{{ revoke_note }}
{% endif %}
Next steps
You don't need to do anything. You can see the status of your registration here:
{{ registration_url }}

We're sorry for the change and thank you for your interest in the event. We hope to see you at a future event.

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
