# 04 - email_change_confirm

**Sent:** Sent to the NEW address when a user asks to change the sign-in email. Link `{FRONTEND_URL}/me/email-change?token=...`, valid `{{ ttl_hours }}` hours. The old address stays active until confirmation.

**Subject:** `[FCAJ] Confirm your new email address`

```
Hi {{ name }},

You asked to use this email address to sign in to your FCAJ Da Nang account.

Confirm the change:
{{ link }}

Please open the link while you're signed in to that account. It is valid for {{ ttl_hours }} hours.

If you didn't ask for this, ignore this email. The email address on your account won't change.

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
