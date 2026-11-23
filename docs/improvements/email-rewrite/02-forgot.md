# 02 - forgot (password reset)

**Sent:** Sent when someone requests a password reset. Link `{FRONTEND_URL}/reset-password?token=...`, valid `{{ ttl_minutes }}` minutes.

**Subject:** `Reset your FCAJ Da Nang password`

```
Hi {{ name }},

We received a request to reset the password for your FCAJ Da Nang account.

Choose a new password:
{{ link }}

This link is valid for {{ ttl_minutes }} minutes.

If you did not ask for this, you can ignore this e-mail. Your password will not change.

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
