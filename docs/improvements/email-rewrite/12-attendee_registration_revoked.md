# 12 - attendee_registration_revoked

Template folder: `src/mailers/event_notifications/attendee_registration_revoked/`.
Sent to an attendee whose already-approved seat is withdrawn by an admin ("revoke"). Never includes the admin note today (`notes_to_admin` / `review_note` are excluded by design).

## Current
Subject: `Thay đổi suất tham dự: {{ event.title }}`
> Sau khi xem xét lại, Ban tổ chức rất tiếc phải thu hồi suất tham dự sự kiện "{{ event.title }}" của bạn. Chúng tôi xin lỗi vì sự thay đổi này và cảm ơn bạn đã quan tâm. Xem thông tin tham gia: {{ registration_url }}

## New draft
**Subject:** `Your seat for {{ event.title }} has been withdrawn`

**Text version**
```
Hi {{ recipient_name }},

We are sorry to tell you that, after a new review, the organizers have withdrawn your seat for {{ event.title }}.

What this means
Your ticket (QR code) for this event is no longer valid.

Reason   [NEEDS NEW VARIABLE: revoke_reason]  [DECISION: show a reason at all? see below]
{{ revoke_reason }}

What happens next?
You do not need to do anything. You can see the current status of your registration here:
{{ registration_url }}

We are sorry for the change and thank you for your interest in the event. We hope to see you at a future one.

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Your seat was withdrawn" (neutral grey/red accent, not alarming), "What this means" block, optional "Reason" block shown only `{% if revoke_reason %}`, button "View my registration" -> `{{ registration_url }}`.

**Variables today:** `recipient_name`, `event.title`, `registration_url`.

**[NEEDS NEW VARIABLE: revoke_reason]** the admin-entered reason; today it is deliberately not mailed.

**[DECISION]** Whether to send an admin-written reason to the attendee. Pros: fewer confused replies. Cons: free text written for internal use may be blunt; a revoke note may be sensitive. Suggested compromise: a separate, attendee-facing optional field filled in by the admin in the revoke dialog, never the internal note. Without it, delete the Reason block.

**[DECISION]** "Ticket is no longer valid": confirm the QR is invalidated on revoke.
