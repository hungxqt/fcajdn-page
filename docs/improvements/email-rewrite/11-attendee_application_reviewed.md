# 11 - attendee_application_reviewed

Template folder: `src/mailers/event_notifications/attendee_application_reviewed/`.
Sent to the applicant when the organizers finalize the list: one branch for approved (`{% if approved %}`), one for rejected. Also used for the "result" notice after the admin finalize step.

## Current
Subject: `Kết quả đơn đăng ký tham dự: {{ event.title }}`
> Approved: "Chúc mừng bạn! Đơn đăng ký ... {{ status_label }}. TRẠNG THÁI: Suất tham dự của bạn đã được xác nhận. Vé, thời gian, địa điểm, thông tin trực tuyến có trong trang tham gia ... Nếu không thể tham dự, hãy hủy đăng ký sớm ... Hẹn gặp bạn tại sự kiện!"
> Rejected: "Đơn đăng ký ... {{ status_label }}. Rất tiếc lần này chúng tôi chưa thể mời bạn vì số lượng chỗ có hạn. Hy vọng được gặp bạn trong một sự kiện khác."

## New draft
**Subject:** `{% if approved %}You are in: {{ event.title }}{% else %}Your registration for {{ event.title }}{% endif %}`

**[DECISION]** One subject with a branch (as above) or a neutral one for both: `Your registration result: {{ event.title }}`. The branch tells the user the outcome before opening the mail; the neutral one is safer if you want rejections to be less blunt. Note: today `subject.t` has no branch, so a branch is a (small) template change.

**Text version**
```
Hi {{ recipient_name }},

{% if approved %}Good news: your registration for {{ event.title }} is approved. Your seat is confirmed.

When?   [NEEDS NEW VARIABLE: event.starts_at_local, event.ends_at_local]
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}

Where?   [NEEDS NEW VARIABLE: event.location_label, event.venue_name, event.venue_address]
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}

Your ticket
Your ticket and, for online or hybrid events, the join link are on your event page. Please bring your ticket (QR code) to check-in.
{{ registration_url }}

What happens next?
We will send you a reminder about 24 hours before the event. If you can no longer come, please cancel your registration so someone else can take your place.

Enjoy the event!
{% else %}Thank you for your interest in {{ event.title }}.

Unfortunately we could not offer you a seat this time. Seats are limited, and we had more applications than places.   [DECISION: confirm this wording is true for every rejection; see 21-proposed-rejection-reason.md]

We hope to see you at one of our next events.

Your application:
{{ registration_url }}
{% endif %}

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** two layouts in one `{% if approved %}`. Approved: green accent headline "You are in!", blocks When? / Where? / Your ticket, primary button "View my ticket" -> `{{ registration_url }}`, then "Enjoy the event!". Rejected: neutral headline "Registration update", short paragraph, secondary button "View my application".

**Variables today:** `recipient_name`, `event.title`, `approved`, `status_label`, `registration_url`.

**`status_label` must be removed from the text.** It is a Vietnamese string produced in `src/models/email_notifications.rs` ("đã được duyệt" / "không được chọn"); the draft does not use it, so no Rust change is needed except removing the now-unused insert.

**[NEEDS NEW VARIABLE]** `event.starts_at_local`, `event.ends_at_local`, `event.location_label`, `event.venue_name`, `event.venue_address` (approved branch). `registration_url` -> `/me/events/{eventId}`.

**[DECISION]** "bring your ticket (QR code)": the current text says "mang theo vé". Confirm the ticket is a QR code the attendee shows at check-in.

**[DECISION]** The 24 h reminder sentence is true only if reminders are on for this event.
