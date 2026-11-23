# 10 - attendee_application_received

**Sent:** Sent to the applicant right after they register for an event that needs organizer approval (curated registration). The seat is NOT held yet.

**Subject:** `We received your registration: {{ event.title }}`

```
Hi {{ recipient_name }},

Thanks for registering for {{ event.title }}. We have received your application and the organizers will review it.

Status
Waiting for review. Your seat is not reserved yet.

What happens next?
We will e-mail you as soon as the organizers decide. If you are approved, your ticket will be ready on your event page.

When?
{{ event.starts_at_local }}

Where?
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}

Track your application:
{{ registration_url }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang

This e-mail was sent automatically because you registered for an event. Please do not reply to it.
```
