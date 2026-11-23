# 09 - event_cancelled

Template folder: `src/mailers/event_notifications/event_cancelled/`.
Sent to registered users when the organizers cancel an event. Never includes `cancellation_reason` today.

## Current
Subject: `Sự kiện đã hủy: {{ event.title }}`
> Sự kiện "{{ event.title }}" (dự kiến diễn ra lúc {{ event.starts_at_local }}) đã bị ban tổ chức hủy. Vui lòng truy cập trang sự kiện để xem chi tiết: {{ event_url }}

## New draft
**Subject:** `Cancelled: {{ event.title }}`

**Text version**
```
Hi {{ recipient_name }},

We are sorry to tell you that {{ event.title }} has been cancelled.

Was scheduled for
{{ event.starts_at_local }}

What happens next?
Your ticket for this event is void. You do not need to do anything.
We hope to see you at one of our next events.

Event page:
{{ event_url }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Event cancelled" with a calm red accent, "Was scheduled for" block, button "View event page" -> `{{ event_url }}`.

**Variables:** `recipient_name`, `event.title`, `event.starts_at_local`, `event_url`, `contact_url`.

The cancellation reason is deliberately not mailed (as today). Backend check before release: confirm cancelling an event also cancels the registrations, otherwise "your ticket is void" is not true.
