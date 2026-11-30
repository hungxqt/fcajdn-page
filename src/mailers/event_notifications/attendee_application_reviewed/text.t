Hi {{ recipient_name }},

{% if approved %}Good news: your registration for {{ event.title }} is approved. Your seat is confirmed.

When
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if event.venue_maps_url %}
Map: {{ event.venue_maps_url }}{% endif %}

Your ticket
{% if qr_cid %}Your QR check-in code is embedded inline in the HTML version of this email. Show it at check-in without signing in, or provide your Ticket ID below:
Ticket ID: {{ ticket_id }}
Keep this ticket private and do not share your QR code or Ticket ID. For online or hybrid events, the join link is on your event page.
{% elif preview_demo_qr %}Check-in QR code preview (demo only). Real approval emails embed the attendee's live QR code PNG inline.
Demo Ticket ID: {{ ticket_id }}
Sample QR payload: {{ demo_qr_payload }}
{% else %}Your QR ticket is on your event page. Please bring it to check-in. For online or hybrid events, the join link is there too.
{% endif %}{{ ticket_url }}

Next steps
We usually send a reminder about 24 hours before the event. If you can no longer come, please cancel early so someone else can take your place.

Enjoy the event!
{% else %}{% if after_approval %}We're writing to let you know that your previously approved registration for {{ event.title }} has been rejected after review.

What this means
Your QR ticket for this event is no longer valid and cannot be used for check-in.
{% else %}Thank you for your interest in {{ event.title }}.

Unfortunately, we couldn't offer you a seat this time. Seats are limited.
{% endif %}{% if review_note %}
Reason from the organizers
{{ review_note }}
{% endif %}
You are welcome to submit a new application if registration for this event is still open and eligible, or join us at a future event.

Your application:
{{ registration_url }}
{% endif %}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
