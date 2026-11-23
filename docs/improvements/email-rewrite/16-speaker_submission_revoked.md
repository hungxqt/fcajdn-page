# 16 - speaker_submission_revoked

Template folder: `src/mailers/event_notifications/speaker_submission_revoked/`.
Sent to a speaker whose approved talk is withdrawn by the organizers. The admin note is not mailed (the proposer can read it in the app).

## Current
Subject: `Bài trình bày tại sự kiện đã bị thu hồi: {{ event.title }}`
> Bài trình bày "{{ topic_title }}" của bạn tại "{{ event.title }}" đã bị ban tổ chức thu hồi. Quyền diễn giả và mã vé QR cho bài trình bày này không còn hiệu lực. Bạn có thể vào ứng dụng để xem chi tiết và ghi chú từ ban tổ chức: {{ submission_url }}

## New draft
**Subject:** `Your speaker slot at {{ event.title }} has been withdrawn`

**Text version**
```
Hi {{ recipient_name }},

We are sorry to tell you that the organizers have withdrawn your talk "{{ topic_title }}" at {{ event.title }}.

What this means
Your speaker status and the QR ticket that came with it are no longer valid.

What happens next?
You can read the organizers' notes on your proposal page:
{{ submission_url }}

We are sorry for the change and thank you for the time you put into your proposal.

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Your speaker slot was withdrawn", "What this means" block, button "View proposal and notes" -> `{{ submission_url }}`.

**Variables:** `recipient_name`, `event.title`, `topic_title`, `submission_url`.

**[DECISION]** Same question as 12: mail the admin note? Today it is only visible in the app, which this draft keeps ("read the organizers' notes on your proposal page"). If the owner wants it in the mail: `[NEEDS NEW VARIABLE: revoke_note]`.
