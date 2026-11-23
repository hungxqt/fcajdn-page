# 03 - ownership (confirm email ownership)

**Sent:** Sent to a signed-in user who must prove they own the email address (e.g. account created via social/Google login). Link `{FRONTEND_URL}/me/email-ownership?token=...`, valid `{{ ttl_hours }}` hours; the user must be signed in to the same account.

**Subject:** `[FCAJ] Confirm you own this email address`

```
Hi {{ name }},

You asked to confirm that you own this email address for your FCAJ Da Nang account.

Confirm ownership:
{{ link }}

Please open the link while you're signed in to the same account. It is valid for {{ ttl_hours }} hours.

If you didn't ask for this, you can ignore this email. If you suspect unauthorized access, change your password right away.

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
