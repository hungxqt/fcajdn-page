# 21 - DECIDED: no reason in the registration rejection mail

Affects `11-attendee_application_reviewed.md`, rejected branch. Today the mail has fixed wording and no reason, and the final draft keeps it that way.

## Decision
Do NOT mail a reason. Rejections in curated registration are mostly capacity-based; individual reasons invite disputes and the internal review note may be written for staff. The rejection mail stays short and polite: "Unfortunately we could not offer you a seat this time. Seats are limited."

## Alternative (not adopted)
An optional, attendee-facing note. The rejected branch would gain one block (text version):
```
{% if rejection_reason %}Note from the organizers
{{ rejection_reason }}

{% endif %}
```
HTML: a grey quote block, `{{ rejection_reason | escape_html }}`.

This would need `[NEEDS NEW VARIABLE: rejection_reason]`: a NEW attendee-facing field, separate from the internal `review_note`/`notes_to_admin` (which `event_notifications.rs` explicitly never mails), an optional text input in the finalize/review UI, a DB column or an existing public-note field, and render tests asserting the internal note never leaks. Not part of the first release, so `rejection_reason` is not in the new-variables table.
