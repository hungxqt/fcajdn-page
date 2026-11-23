# 13 - speaker_submission_received

**Sent:** Sent to a user right after they submit a talk proposal. `submission_url` = `{FRONTEND_URL}/me/submissions/{submissionId}`.

**Subject:** `We received your talk proposal: {{ event.title }}`

```
Hi {{ recipient_name }},

Thanks for your proposal. We have received your talk for {{ event.title }}.

Your proposal
Title: {{ topic_title }}
Status: Waiting for review

What happens next?
The organizers will review your proposal and e-mail you the result. While you wait, you can upload your slides on the proposal page:
{{ submission_url }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
