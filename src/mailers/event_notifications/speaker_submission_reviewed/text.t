Hi {{ recipient_name }},

{% if approved %}Congratulations! Your talk "{{ topic_title }}" has been approved for {{ event.title }}. We're excited to have you as a speaker.

{% if qr_cid %}Your check-in ticket
Your QR check-in code is embedded inline in the HTML version of this email. Show it at check-in without needing to sign in, or provide your Ticket ID below:
Ticket ID: {{ ticket_id }}
Keep this ticket private and do not share your QR code or Ticket ID.
View your ticket online:
{{ ticket_url }}

{% elif preview_demo_qr %}Your check-in ticket
Check-in QR code preview (demo only). Real approval emails embed the speaker's live QR code PNG inline.
Demo Ticket ID: {{ ticket_id }}
Sample QR payload: {{ demo_qr_payload }}
View your ticket online:
{{ ticket_url }}

{% endif %}Next steps
{% if materials_closes_at_local %}Please upload your slides by {{ materials_closes_at_local }}.
{% else %}Please upload your slides on the proposal page.
{% endif %}{% if attendee_application_cancelled %}Your attendee registration was canceled because you're now a speaker. You don't need to register as an attendee.
{% endif %}
Open your proposal:
{{ submission_url }}
{% else %}{% if after_approval %}We're writing to let you know that the previous approval for your talk "{{ topic_title }}" at {{ event.title }} has been rejected after review.

What this means
Your speaker slot and the QR check-in ticket issued for it are no longer valid.
{% else %}Thank you for proposing "{{ topic_title }}" for {{ event.title }}. We're sorry, but we couldn't include your talk this time.
{% endif %}{% if review_note %}
Feedback from the organizers
{{ review_note }}
{% endif %}
You are welcome to submit a new proposal if speaker submissions remain open and eligible, or propose again for a future event.

View your proposal:
{{ submission_url }}
{% endif %}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
