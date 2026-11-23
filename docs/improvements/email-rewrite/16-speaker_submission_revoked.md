# 16 - speaker_submission_revoked

**Sent:** Sent to a speaker whose approved talk is withdrawn by the organizers. The admin note is not mailed (the proposer can read it in the app).

**Subject:** `[FCAJ] Your speaker slot at {{ event.title }} has been withdrawn`

```
Hi {{ recipient_name }},

We're sorry to let you know that the organizers have withdrawn your talk "{{ topic_title }}" at {{ event.title }}.

What this means
Your speaker status and the QR ticket that came with it are no longer valid.

Next steps
{% if revoke_note %}Note from the organizers
{{ revoke_note }}

{% endif %}You can also see your proposal here:
{{ submission_url }}

We're sorry for the change and thank you for the time you put into your proposal.

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
