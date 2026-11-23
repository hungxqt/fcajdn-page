# 07 - event_reminder_24h

Template folder: `src/mailers/event_notifications/event_reminder_24h/`.
Sent about 24 hours before start to users with a confirmed registration.

## Current
Subject: `Nhắc lịch sự kiện sắp diễn ra: {{ event.title }}`
> Sự kiện "{{ event.title }}" mà bạn đã xác nhận tham gia sắp diễn ra: Bắt đầu / Kết thúc / Hình thức / Địa điểm / Địa chỉ ... Với sự kiện trực tuyến hoặc kết hợp, liên kết tham dự đã sẵn sàng trong ứng dụng. Trang sự kiện: {{ event_url }}. Tham gia của tôi: {{ participations_url }}

## New draft
**Subject:** `Reminder: {{ event.title }}`

The subject and text do not say "tomorrow", so they stay true even if the mail is sent a little earlier or later than 24 h.

**Text version**
```
Hi {{ recipient_name }},

{{ event.title }} is coming up soon. We look forward to seeing you!

When?
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where?
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}

Your ticket
Your ticket and, for online or hybrid events, the join link are on your event page. Please bring your QR ticket.
{{ ticket_url }}

Event details:
{{ event_url }}

If you can no longer come, please cancel early so someone else can take your place.

Enjoy the event!

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "{{ event.title }} is coming up", blocks When? / Where? / Your ticket, primary button "Open my ticket" -> `{{ ticket_url }}` (`{FRONTEND_URL}/me/events/{eventId}#ticket`), secondary text link to the event page.

**Variables:** `recipient_name`, `event.title`, `event.starts_at_local`, `event.ends_at_local`, `event.location_label`, `event.venue_name`, `event.venue_address`, `event_url`, `ticket_url`, `contact_url`.

**[NEEDS NEW VARIABLE: ticket_url]** = `{FRONTEND_URL}/me/events/{eventId}#ticket` (replaces `participations_url`; `event_pid` is already available here).

The mail keeps NOT containing `online_url` (hard rule in the Rust header of `event_notifications.rs`); the join link is only on the event page.

**Roles:** the wording is neutral on purpose ("your ticket", "registration"), so it reads correctly for attendees and approved speakers. If the mail context later carries a role, a speaker-specific sentence ("Your speaker ticket is on your event page.") can be added; this is not needed for the first release.
