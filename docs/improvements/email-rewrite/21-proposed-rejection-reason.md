# 21 - PROPOSED: optional reason in the registration rejection mail (owner decision)

Affects `11-attendee_application_reviewed.md`, rejected branch. Today the mail has fixed wording and no reason.

## Recommendation
Do NOT mail a free-text reason by default. Rejections in curated registration are mostly capacity-based; individual reasons invite disputes and the internal review note may be written for staff. Keep the fixed text. Offer an optional, attendee-facing reason only if the owner wants it.

## If the owner says yes
Rejected branch gains one block (text version):
```
{% if rejection_reason %}Note from the organizers
{{ rejection_reason }}

{% endif %}
```
HTML: a grey quote block, `{{ rejection_reason | escape_html }}`.

**[NEEDS NEW VARIABLE: rejection_reason]** a NEW attendee-facing field, separate from the internal `review_note`/`notes_to_admin` (which `event_notifications.rs` explicitly never mails). It needs an optional text input in the finalize/review UI and a DB column or reuse of an existing public-note field; render tests must assert the internal note never leaks.

**[DECISION]** Mail a reason: no (default) / optional attendee-facing note / always required.
