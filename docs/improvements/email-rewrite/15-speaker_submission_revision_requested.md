# 15 - speaker_submission_revision_requested

Template folder: `src/mailers/event_notifications/speaker_submission_revision_requested/`.
Sent to the proposer when the organizers ask for changes. The admin note is NOT in the mail (the proposer reads it on the proposal page).

## Current
Subject: `Đề xuất trình bày cần chỉnh sửa: {{ event.title }}`
> Ban tổ chức yêu cầu chỉnh sửa đề xuất trình bày "{{ topic_title }}" của bạn tại "{{ event.title }}". Vui lòng truy cập trang chi tiết đề xuất để xem ghi chú, cập nhật nội dung hoặc slide, và gửi duyệt lại trước khi sự kiện bắt đầu: {{ submission_url }}

## New draft
**Subject:** `Changes requested for your talk proposal: {{ event.title }}`

**Text version**
```
Hi {{ recipient_name }},

The organizers would like you to update your talk proposal "{{ topic_title }}" for {{ event.title }}.

What happens next?
1. Open your proposal and read the organizers' notes.
2. Update the description or your slides.
3. Submit it for review again before the event starts.

Open my proposal:
{{ submission_url }}

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Changes requested", numbered "What happens next?" list, button "Review notes and update" -> `{{ submission_url }}`.

**Variables:** `recipient_name`, `event.title`, `topic_title`, `submission_url`.

**[DECISION]** "before the event starts": the mail has no real deadline. If a revision deadline exists, add `[NEEDS NEW VARIABLE: revision_deadline_local]`; otherwise keep the vague wording.
