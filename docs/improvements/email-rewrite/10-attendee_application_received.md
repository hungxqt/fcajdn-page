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

When?   [NEEDS NEW VARIABLE: event.starts_at_local]
{{ event.starts_at_local }}

Where?   [NEEDS NEW VARIABLE: event.location_label, event.venue_name]
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}

Track your application:
{{ registration_url }}

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang

This e-mail was sent automatically because you registered for an event. Please do not reply to it.
```

**HTML notes:** keep the existing styled layout (header band, grey Status box with amber text, pill button). Change the headline to the event title with the label "Registration received", add When?/Where? blocks, button "View my application" -> `{{ registration_url }}`.

**Variables today:** `recipient_name`, `event.title`, `registration_url` (= `{FRONTEND_URL}/me/participations`).

**[NEEDS NEW VARIABLE]** `event.starts_at_local`, `event.ends_at_local`, `event.location_label`, `event.venue_name`; and `registration_url` should become `/me/events/{eventId}` (needs `event_pid` in the mail input).

**[DECISION]** Keep the "Please do not reply" line? The footer invites contact via Facebook, so both are consistent as long as `mail.from` is a no-reply address (it is today).
