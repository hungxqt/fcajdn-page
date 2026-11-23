# 16 - speaker_submission_revoked

**Sent:** Sent to a speaker whose approved talk is withdrawn by the organizers. The admin note is not mailed (the proposer can read it in the app).

**Subject:** `Your speaker slot at {{ event.title }} has been withdrawn`

```
Hi {{ recipient_name }},

We are sorry to tell you that the organizers have withdrawn your talk "{{ topic_title }}" at {{ event.title }}.

What this means
Your speaker status and the QR ticket that came with it are no longer valid.

What happens next?
{% if revoke_note %}Note from the organizers
{{ revoke_note }}

{% endif %}You can also see your proposal here:
{{ submission_url }}

We are sorry for the change and thank you for the time you put into your proposal.

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
