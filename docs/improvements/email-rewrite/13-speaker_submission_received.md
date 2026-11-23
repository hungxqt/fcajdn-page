# 13 - speaker_submission_received

Template folder: `src/mailers/event_notifications/speaker_submission_received/`.
Sent to a user right after they submit a talk proposal. `submission_url` = `{FRONTEND_URL}/me/submissions/{submissionId}`.

## Current
Subject: `Đã nhận đề xuất trình bày: {{ event.title }}`
> Hệ thống đã nhận đề xuất trình bày "{{ topic_title }}" của bạn cho sự kiện "{{ event.title }}". Đề xuất hiện ở trạng thái Đang chờ duyệt. Bạn có thể tải lên slide hoặc quản lý lựa chọn dự phòng tại trang chi tiết đề xuất: {{ submission_url }}

## New draft
**Subject:** `We received your talk proposal: {{ event.title }}`

**Text version**
```
Hi {{ recipient_name }},

Thanks for your proposal. We have received your talk for {{ event.title }}.

Your proposal
Title: {{ topic_title }}
Status: Waiting for review

What happens next?
The organizers will review your proposal and e-mail you the result. While you wait, you can upload your slides or manage your backup choice on the proposal page:
{{ submission_url }}

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Proposal received", "Your proposal" block (title + status chip), button "Open my proposal" -> `{{ submission_url }}`.

**Variables:** `recipient_name`, `event.title`, `topic_title`, `submission_url`.

**[DECISION]** "backup choice" = "lựa chọn dự phòng" in the current text. Confirm what the feature is called in the UI (e.g. "fallback attendee registration") and use the same words.
