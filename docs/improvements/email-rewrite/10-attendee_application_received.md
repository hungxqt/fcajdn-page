# 10 - attendee_application_received

Template folder: `src/mailers/event_notifications/attendee_application_received/`.
Sent to the applicant right after they register for an event that needs organizer approval (curated registration). The seat is NOT held yet.

## Current
Subject: `Đã nhận đơn đăng ký tham dự: {{ event.title }}`
> Cảm ơn bạn đã đăng ký tham dự "{{ event.title }}". TRẠNG THÁI: Đang chờ ban tổ chức xét duyệt. Suất tham dự chưa được giữ cho đến khi đơn được duyệt ... Theo dõi trạng thái đơn tại: {{ registration_url }}. Email gửi tự động, vui lòng không trả lời.

## New draft
**Subject:** `We received your registration: {{ event.title }}`

**Text version**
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

**HTML notes:** keep the existing styled layout (header band, grey Status box with amber text, pill button). Change the headline to the event title with the label "Registration received", add When?/Where? blocks, button "View my application" -> `{{ registration_url }}`.

**Variables today:** `recipient_name`, `event.title`, `registration_url` (= `{FRONTEND_URL}/me/participations`), plus `contact_url`.

**[NEEDS NEW VARIABLE: event.starts_at_local, event.location_label, event.venue_name]** (and optionally `event.ends_at_local`) for the When?/Where? blocks. `registration_url` becomes `{FRONTEND_URL}/me/events/{eventId}` (needs `event_pid` in the mail input). Rust changes.

The "Please do not reply" line stays (as today, in 10 and 11 only). It is consistent with the contact line because replies are not monitored (`mail.from` is a no-reply address) and the Facebook community is the contact channel. Other mails do not carry it.
