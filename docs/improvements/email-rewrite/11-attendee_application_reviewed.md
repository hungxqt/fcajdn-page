# 11 - attendee_application_reviewed

Template folder: `src/mailers/event_notifications/attendee_application_reviewed/`.
Sent to the applicant when the organizers finalize the list: one branch for approved (`{% if approved %}`), one for rejected. Also used for the "result" notice after the admin finalize step.

## Current
Subject: `Kết quả đơn đăng ký tham dự: {{ event.title }}`
> Approved: "Chúc mừng bạn! Đơn đăng ký ... {{ status_label }}. TRẠNG THÁI: Suất tham dự của bạn đã được xác nhận. Vé, thời gian, địa điểm, thông tin trực tuyến có trong trang tham gia ... Nếu không thể tham dự, hãy hủy đăng ký sớm ... Hẹn gặp bạn tại sự kiện!"
> Rejected: "Đơn đăng ký ... {{ status_label }}. Rất tiếc lần này chúng tôi chưa thể mời bạn vì số lượng chỗ có hạn. Hy vọng được gặp bạn trong một sự kiện khác."

## New draft
**Subject:** `Your registration result: {{ event.title }}`

The subject is neutral for both outcomes, so it needs no template branch (today's `subject.t` has none) and a rejection is not announced bluntly in the inbox. The outcome is the first line of the mail.

**Text version**
```
Hi {{ recipient_name }},

{% if approved %}Good news: your registration for {{ event.title }} is approved. Your seat is confirmed.

When?
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where?
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}

Your ticket
Your QR ticket is on your event page. Please bring it to check-in. For online or hybrid events, the join link is there too.
{{ ticket_url }}

What happens next?
We usually send a reminder about 24 hours before the event. If you can no longer come, please cancel early so someone else can take your place.

Enjoy the event!
{% else %}Thank you for your interest in {{ event.title }}.

Unfortunately we could not offer you a seat this time. Seats are limited.

We hope to see you at one of our next events.

Your application:
{{ registration_url }}
{% endif %}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** two layouts in one `{% if approved %}`. Approved: green accent headline "You are in!", blocks When? / Where? / Your ticket, primary button "View my ticket" -> `{{ registration_url }}`, then "Enjoy the event!". Rejected: neutral headline "Registration update", short paragraph, secondary button "View my application".

**Variables today:** `recipient_name`, `event.title`, `approved`, `status_label`, `registration_url`.

**`status_label` must be removed from the text.** It is a Vietnamese string produced in `src/models/email_notifications.rs` ("đã được duyệt" / "không được chọn"); the draft does not use it, so no Rust change is needed except removing the now-unused insert.

**[NEEDS NEW VARIABLE: event.starts_at_local, event.ends_at_local, event.location_label, event.venue_name, event.venue_address]** (approved branch), **[NEEDS NEW VARIABLE: ticket_url]** (= `{FRONTEND_URL}/me/events/{eventId}#ticket`, approved branch), `contact_url`. `registration_url` becomes `{FRONTEND_URL}/me/events/{eventId}` (rejected branch). Needs `event_pid` in the mail input. Rust changes.

Decisions in this draft: neutral subject; the rejection says only "Seats are limited" (true for every rejection) and gives no reason (see 21); the 24 h reminder is described as "usually", because it is only sent if reminders are on for the event; the ticket is described as a QR ticket to bring to check-in.
