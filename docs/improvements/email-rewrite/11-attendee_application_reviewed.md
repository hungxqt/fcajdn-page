# 11 - attendee_application_reviewed

**Sent:** Sent to the applicant when the organizers finalize the list: one branch for approved (`{% if approved %}`), one for rejected. Also used for the "result" notice after the admin finalize step.

**Subject:** `Your registration result: {{ event.title }}`

```
Hi {{ recipient_name }},

{% if approved %}Good news: your registration for {{ event.title }} is approved. Your seat is confirmed.

When?
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where?
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}

Your ticket
Your QR ticket is on your event page. Please bring it to check-in. For online or hybrid events, the join link is there too.
{{ ticket_url }}

What happens next?
We usually send a reminder about 24 hours before the event. If you can no longer come, please cancel early so someone else can take your place.

Enjoy the event!
{% else %}Thank you for your interest in {{ event.title }}.

Unfortunately we could not offer you a seat this time. Seats are limited.

We hope to see you at one of our next events.

Your application:
{{ registration_url }}
{% endif %}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
