# 17 - admin_finalize_reminder

**Sent:** Sent to organizers/admins when registration has closed but applications are still pending and the list is not finalized. `review_queue_url` = `{FRONTEND_URL}/admin/registrations?event_id={eventId}&status=pending`.

**Subject:** `Action needed: finalize the attendee list for {{ event_title }}`

```
Hi {{ recipient_name }},

Registration for {{ event_title }} has closed, but {% if pending_count == 1 %}1 application is{% else %}{{ pending_count }} applications are{% endif %} still waiting for review. The attendee list has not been finalized yet.

What happens next?
Review the pending applications and finalize the list. Applicants will receive their result by e-mail as soon as you finalize.

Review applications:
{{ review_queue_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
