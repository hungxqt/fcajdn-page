# 14 - speaker_submission_reviewed

**Sent:** Sent to the proposer when the organizers approve or reject a talk proposal. Branches: `{% if approved %}`, inside it optional `materials_closes_at_local` and `attendee_application_canceled`; else-branch has optional `review_note`.

**Subject:** `[FCAJ] Your talk proposal result: {{ event.title }}`

```
Hi {{ recipient_name }},

{% if approved %}Congratulations! Your talk "{{ topic_title }}" has been approved for {{ event.title }}. We're excited to have you as a speaker.

Next steps
{% if materials_closes_at_local %}Please upload your slides by {{ materials_closes_at_local }}.
{% else %}Please upload your slides on the proposal page.
{% endif %}{% if attendee_application_canceled %}Your attendee registration was canceled because you're now a speaker. You don't need to register as an attendee.
{% endif %}
Open your proposal:
{{ submission_url }}
{% else %}Thank you for proposing "{{ topic_title }}" for {{ event.title }}. We're sorry, but we couldn't include your talk this time.
{% if review_note %}
Feedback from the organizers
{{ review_note }}
{% endif %}
We would love to see you propose again for a future event.

View your proposal:
{{ submission_url }}
{% endif %}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
