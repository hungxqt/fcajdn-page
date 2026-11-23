# 17 - admin_finalize_reminder

Template folder: `src/mailers/event_notifications/admin_finalize_reminder/`.
Sent to organizers/admins when registration has closed but applications are still pending and the list is not finalized. `review_queue_url` = `{FRONTEND_URL}/admin/registrations?event_id={eventId}&status=pending`.

## Current
Subject: `[EventHub] Cần chốt danh sách tham dự: {{ event_title }}`
> Đã đến hạn đóng đăng ký sự kiện "{{ event_title }}", nhưng còn {{ pending_count }} đơn tham dự đang chờ và danh sách chưa được chốt. Vui lòng xem đơn và chốt danh sách để gửi kết quả: {{ review_queue_url }}

## New draft
**Subject:** `Action needed: finalize the attendee list for {{ event_title }}`

The old `[EventHub]` prefix is dropped (it was the only mail with it; the brand is FCAJ). Admins can filter on the subject text `Action needed: finalize`.

**Text version**
```
Hi {{ recipient_name }},

Registration for {{ event_title }} has closed, but {% if pending_count == 1 %}1 application is{% else %}{{ pending_count }} applications are{% endif %} still waiting for review. The attendee list has not been finalized yet.

What happens next?
Review the pending applications and finalize the list. Applicants will receive their result by e-mail as soon as you finalize.

Review applications:
{{ review_queue_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Attendee list needs finalizing", count shown large ("{{ pending_count }} pending"), button "Review applications" -> `{{ review_queue_url }}`.

**Variables:** `recipient_name`, `event_title` (flat, not `event.title`), `pending_count`, `review_queue_url`.

This is an internal mail, so the "Questions? Contact us..." line is omitted (the recipients are the organizers). The singular/plural wording uses an `{% if pending_count == 1 %}` branch (small template change).
