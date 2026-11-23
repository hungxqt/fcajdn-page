# 08 - event_schedule_changed

Template folder: `src/mailers/event_notifications/event_schedule_changed/`.
Sent to registered users when the organizers change the event time or venue.

## Current
Subject: `Cập nhật lịch/địa điểm sự kiện: {{ event.title }}`
> Thời gian hoặc địa điểm của sự kiện "{{ event.title }}" vừa được ban tổ chức cập nhật: Bắt đầu / Kết thúc / Hình thức / Địa điểm / Địa chỉ. Với sự kiện trực tuyến/kết hợp, vui lòng vào trang sự kiện hoặc Tham gia của tôi để xem liên kết. Trang sự kiện / Tham gia của tôi.

## New draft
**Subject:** `Updated: date or location changed for {{ event.title }}`

**Text version**
```
Hi {{ recipient_name }},

The date or location of {{ event.title }} has changed. Please check the new details below.

New time
Starts: {{ event.starts_at_local }}
Ends: {{ event.ends_at_local }}{% if previous_starts_at_local %}
Was: {{ previous_starts_at_local }}{% endif %}

New location
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}{% if previous_venue_name %}
Was: {{ previous_venue_name }}{% endif %}

Your registration and ticket are still valid. If the new plan does not work for you, please cancel early so someone else can take your place.

View your ticket:
{{ ticket_url }}

Event details:
{{ event_url }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Event details updated", highlighted block "New time / New location", primary button "View my event" -> `{{ ticket_url }}`, secondary link to the event page.

**Variables:** same as 07, plus the optional `previous_starts_at_local` and `previous_venue_name`.

**[NEEDS NEW VARIABLE: previous_starts_at_local, previous_venue_name]** to show "Was: ..." next to the new value (Google style). The "Was:" lines are wrapped in `{% if %}`, so the mail still renders correctly when the previous values are not known (it then shows only the new details). Needs Rust work to read the change history.

A "Was:" line appears only for the part that changed (time, venue or both).

The mail says the registration and ticket are still valid, because a schedule change does not cancel registrations. Backend check before release: confirm the schedule-change flow leaves registrations untouched.
