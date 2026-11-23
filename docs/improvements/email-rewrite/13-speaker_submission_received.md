# 13 - speaker_submission_received

**Sent:** Sent to a user right after they submit a talk proposal. `submission_url` = `{FRONTEND_URL}/me/submissions/{submissionId}`.

**Subject:** `[FCAJ] We received your talk proposal: {{ event.title }}`

```
Hi {{ recipient_name }},

Thanks for your proposal. We've received your talk for {{ event.title }}.

Your proposal
Title: {{ topic_title }}
Status: Waiting for review

Next steps
The organizers will review your proposal and email you the result. While you wait, you can upload your slides on the proposal page:
{{ submission_url }}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
