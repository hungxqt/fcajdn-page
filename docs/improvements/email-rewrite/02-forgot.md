# 02 - forgot (password reset)

**Sent:** Sent when someone requests a password reset. Link `{FRONTEND_URL}/reset-password?token=...`, valid `{{ ttl_minutes }}` minutes.

**Subject:** `[FCAJ] Reset your FCAJ Da Nang password`

```
Hi {{ name }},

We received a request to reset the password for your FCAJ Da Nang account.

Choose a new password:
{{ link }}

This link is valid for {{ ttl_minutes }} minutes.

If you didn't ask for this, you can ignore this email. Your password won't change.

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
