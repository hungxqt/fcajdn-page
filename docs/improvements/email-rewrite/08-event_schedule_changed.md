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
Ends: {{ event.ends_at_local }}

New location
{{ event.location_label }}{% if event.venue_name %}
{{ event.venue_name }}{% endif %}{% if event.venue_address %}
{{ event.venue_address }}{% endif %}

Your registration is still valid. If the new plan does not work for you, you can cancel your registration so someone else can take your place.

View your event:
{{ participations_url }}

Event details:
{{ event_url }}

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Event details updated", highlighted block "New time / New location", primary button "View my event" -> `{{ participations_url }}` (-> `/me/events/{eventId}` later), secondary link to the event page.

**Variables:** same as 07.

**[NEEDS NEW VARIABLE: previous_starts_at_local, previous_venue_name]** optional, to show "Was: ..." next to the new value (Google style). Not required for the first release.

**[DECISION]** "Your registration is still valid" assumes a schedule change never drops tickets. Confirm.
