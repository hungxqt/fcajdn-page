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
Your registration and ticket for this event are no longer valid. You do not need to do anything.
We hope to see you at one of our next events.

Event page:
{{ event_url }}

We are sorry for the inconvenience.

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Event cancelled" with a calm red accent, "Was scheduled for" block, button "View event page" -> `{{ event_url }}`.

**Variables:** `recipient_name`, `event.title`, `event.starts_at_local`, `event_url`.

**[DECISION]** "Your ticket is no longer valid" - confirm the backend also cancels the registrations.

**[NEEDS NEW VARIABLE: cancellation_reason]** optional line "Reason: ...". The Rust doc says the reason is deliberately never put in the mail; the owner decides whether to change that.
