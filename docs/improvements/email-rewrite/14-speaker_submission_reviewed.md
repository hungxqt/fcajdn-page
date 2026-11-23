# 14 - speaker_submission_reviewed

Template folder: `src/mailers/event_notifications/speaker_submission_reviewed/`.
Sent to the proposer when the organizers approve or reject a talk proposal. Branches: `{% if approved %}`, inside it optional `materials_closes_at_local` and `attendee_application_cancelled`; else-branch has optional `review_note`.

## Current
Subject: `Kết quả đề xuất trình bày: {{ event.title }}`
> Đề xuất "{{ topic_title }}" tại "{{ event.title }}" {{ status_label }}. Approved: Chúc mừng bạn đã trở thành diễn giả. Hạn nộp tài liệu: {{ materials_closes_at_local }}. Vui lòng cập nhật tài liệu. Đơn đăng ký tham dự của bạn đã được hủy khi chuyển sang vai trò diễn giả. Rejected: Cảm ơn bạn đã gửi đề xuất ... Lý do: {{ review_note }}. Xem chi tiết: {{ submission_url }}

## New draft
**Subject:** `{% if approved %}Your talk is approved: {{ event.title }}{% else %}Update on your talk proposal: {{ event.title }}{% endif %}`

**[DECISION]** Branching subject vs neutral `Your talk proposal result: {{ event.title }}` (same trade-off as 11).

**Text version**
```
Hi {{ recipient_name }},

{% if approved %}Congratulations! Your talk "{{ topic_title }}" has been approved for {{ event.title }}. You are now a speaker.

What happens next?
{% if materials_closes_at_local %}Please upload your slides by {{ materials_closes_at_local }}.
{% else %}Please upload your slides on the proposal page.
{% endif %}{% if attendee_application_cancelled %}Your attendee registration was cancelled because you are now a speaker, so you do not need a separate ticket.
{% endif %}
Open your proposal:
{{ submission_url }}
{% else %}Thank you for proposing "{{ topic_title }}" for {{ event.title }}. We are sorry, but we could not include your talk this time.
{% if review_note %}
Feedback from the organizers
{{ review_note }}
{% endif %}
We would love to see you propose again for a future event.

View your proposal:
{{ submission_url }}
{% endif %}

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** approved: green headline "Your talk is approved", block "What happens next?", deadline highlighted, button "Open my proposal". Rejected: neutral headline "Update on your proposal", optional "Feedback from the organizers" quote block (`{{ review_note | escape_html }}`), button "View my proposal".

**Variables today:** `recipient_name`, `event.title`, `topic_title`, `approved`, `status_label` (Vietnamese: "đã được duyệt" / "bị từ chối"; not used by the new draft), `review_note`, `materials_closes_at_local`, `attendee_application_cancelled`, `submission_url`.

No new variables. `materials_closes_at_local` must use the new English date format.

**[DECISION]** "so you do not need a separate ticket": today's text only says the attendee registration was cancelled. Confirm speakers get their own QR ticket (the revoked mail mentions "mã vé QR" for speakers).

**[DECISION]** "We would love to see you propose again": fine for all rejections?
