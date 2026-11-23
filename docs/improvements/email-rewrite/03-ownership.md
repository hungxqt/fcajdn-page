# 03 - ownership (confirm e-mail ownership)

**Sent:** Sent to a signed-in user who must prove they own the e-mail address (e.g. account created via social/Google login). Link `{FRONTEND_URL}/me/email-ownership?token=...`, valid `{{ ttl_hours }}` hours; the user must be signed in to the same account.

**Subject:** `Confirm you own this e-mail address`

```
Hi {{ name }},

You asked to confirm that you own this e-mail address for your FCAJ Da Nang account.

Confirm ownership:
{{ link }}

Please open the link while you are signed in to the same account. It is valid for {{ ttl_hours }} hours.

If you did not ask for this, you can ignore this e-mail. If you are worried about your account, change your password.

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
