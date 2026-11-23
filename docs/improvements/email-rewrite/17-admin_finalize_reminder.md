# 17 - admin_finalize_reminder

Template folder: `src/mailers/event_notifications/admin_finalize_reminder/`.
Sent to organizers/admins when registration has closed but applications are still pending and the list is not finalized. `review_queue_url` = `{FRONTEND_URL}/admin/registrations?event_id={eventId}&status=pending`.

## Current
Subject: `[EventHub] Cần chốt danh sách tham dự: {{ event_title }}`
> Đã đến hạn đóng đăng ký sự kiện "{{ event_title }}", nhưng còn {{ pending_count }} đơn tham dự đang chờ và danh sách chưa được chốt. Vui lòng xem đơn và chốt danh sách để gửi kết quả: {{ review_queue_url }}

## New draft
**Subject:** `Action needed: finalize the attendee list for {{ event_title }}`

**[DECISION]** The old subject had a `[EventHub]` prefix, the only mail with it. Drop it (brand is FCAJ) or keep it for admin mail filtering?

**Text version**
```
Hi {{ recipient_name }},

Registration for {{ event_title }} has closed, but {{ pending_count }} application(s) are still waiting for review. The attendee list has not been finalized yet.

What happens next?
Review the pending applications and finalize the list. Applicants will receive their result by e-mail as soon as you finalize.

Review applications:
{{ review_queue_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Attendee list needs finalizing", count shown large ("{{ pending_count }} pending"), button "Review applications" -> `{{ review_queue_url }}`.

**Variables:** `recipient_name`, `event_title` (flat, not `event.title`), `pending_count`, `review_queue_url`.

**[DECISION]** This is an internal mail: the draft omits the "Questions? Contact us on the Facebook page" line because the recipients are the organizers. Add it if you want one footer everywhere.

**[DECISION]** "application(s)": use `{{ pending_count }} application{% if pending_count != 1 %}s{% endif %}` for correct plural (small template change).
