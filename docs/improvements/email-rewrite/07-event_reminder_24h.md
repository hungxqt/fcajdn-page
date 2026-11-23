# 07 - event_reminder_24h

Template folder: `src/mailers/event_notifications/event_reminder_24h/`.
Sent about 24 hours before start to users with a confirmed registration.

## Current
Subject: `Nhắc lịch sự kiện sắp diễn ra: {{ event.title }}`
> Sự kiện "{{ event.title }}" mà bạn đã xác nhận tham gia sắp diễn ra: Bắt đầu / Kết thúc / Hình thức / Địa điểm / Địa chỉ ... Với sự kiện trực tuyến hoặc kết hợp, liên kết tham dự đã sẵn sàng trong ứng dụng. Trang sự kiện: {{ event_url }}. Tham gia của tôi: {{ participations_url }}

## New draft
**Subject:** `Reminder: {{ event.title }} starts tomorrow`

**[DECISION]** "starts tomorrow" assumes the mail is always sent about 24 h before. Safer alternative: `Reminder: {{ event.title }}`.

**Text version**
```
Hi {{ recipient_name }},

Reminder: {{ event.title }} is coming up. We look forward to seeing you!

When?
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where?
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}

Your ticket
Your ticket and, for online or hybrid events, the join link are on your event page:
{{ participations_url }}

Event details:
{{ event_url }}

If you can no longer come, please cancel your registration so someone else can take your place.

Enjoy the event!

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "{{ event.title }} starts tomorrow", blocks When? / Where? / Your ticket, primary button "Open my ticket" -> `{{ participations_url }}` (becomes `/me/events/{eventId}` after the UX plan), secondary text link to the event page.

**Variables:** `recipient_name`, `event.title`, `event.starts_at_local`, `event.ends_at_local`, `event.location_label`, `event.venue_name`, `event.venue_address`, `event_url`, `participations_url`.

**[NEEDS NEW VARIABLE: ticket_url]** = `{FRONTEND_URL}/me/events/{eventId}` once the UX plan lands (replaces `participations_url`).

**[DECISION]** The mail must keep NOT containing `online_url` (hard rule in the Rust header of `event_notifications.rs`). Keep the wording "join link is on your event page".
