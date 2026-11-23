# 06 - event_published

Template folder: `src/mailers/event_notifications/event_published/`.
Sent to every user who has "new event" notifications enabled when an event is published. This is the only mail with preferences and unsubscribe links (the only one where they exist today).

## Current
Subject: `Sự kiện mới: {{ event.title }}`
> Một sự kiện mới vừa được công bố: {{ event.title }}. Thời gian: ... Hình thức: ... Địa điểm: ... Xem chi tiết và đăng ký: {{ event_url }}. Bạn nhận email này vì đã bật thông báo sự kiện mới. Quản lý thông báo / Hủy nhận email này.

## New draft
**Subject:** `New event: {{ event.title }}`

**Text version**
```
Hi {{ recipient_name }},

A new FCAJ Da Nang event has been announced: {{ event.title }}

When?
{{ event.starts_at_local }}

Where?
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}

See the details and register here:
{{ event_url }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang

You are receiving this e-mail because you turned on notifications for new events.
Manage notifications: {{ preferences_url }}
Unsubscribe: {{ unsubscribe_url }}
```

**HTML notes:** headline = event title, small label "New event", blocks "When?" and "Where?", primary button "View event and register" -> `{{ event_url }}`, footer with preferences + unsubscribe links (keep, they exist).

**Variables:** `recipient_name`, `event.title`, `event.starts_at_local`, `event.location_label`, `event.venue_name` (optional), `event_url`, `preferences_url`, `unsubscribe_url`, `contact_url`.

**[NEEDS NEW VARIABLE: event.ends_at_local]** to show a time range ("Sat, Nov 14, 1:00 PM - 5:00 PM (GMT+07:00)"). Optional: if it is not added, the mail shows the start time only.

The wording says "has been announced" (not "open for registration"), because registration may not be open at publish time.

`location_label` is currently Vietnamese ("Trực tiếp", "Trực tuyến", "Kết hợp ..."): it must become `In person` / `Online` / `Hybrid (in person and online)` (Rust change, see README).
