Hi {{ recipient_name }},

{% if after_approval %}We're sorry to let you know that the organizers have withdrawn your talk "{{ topic_title }}" at {{ event.title }}.

What this means
Your speaker status and the QR ticket that came with it are no longer valid, and self-service registration or proposal submission for this event is disabled.
{% else %}We're sorry to let you know that the organizers have revoked your talk proposal "{{ topic_title }}" for {{ event.title }}.

What this means
Your proposal is closed, and self-service registration or proposal submission for this event is disabled.
{% endif %}
Next steps
{% if revoke_note %}Note from the organizers
{{ revoke_note }}

{% endif %}You can also see your proposal here:
{{ submission_url }}

We're sorry for the change and thank you for the time you put into your proposal.

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
