# 10 - attendee_application_received

**Sent:** Sent to the applicant right after they register for an event that needs organizer approval (curated registration). The seat is NOT held yet.

**Subject:** `[FCAJ] We received your registration: {{ event.title }}`

```
Hi {{ recipient_name }},

Thanks for registering for {{ event.title }}. We've received your application and the organizers will review it.

Status
Waiting for review. Your seat isn't reserved yet.

Next steps
We'll email you as soon as the organizers decide. If you're approved, your ticket will be ready on your event page.

When
{{ event.starts_at_local }}

Where
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}

Track your application:
{{ registration_url }}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang

This email was sent automatically because you registered for an event. Please don't reply to it.
```
