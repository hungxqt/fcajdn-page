# 01 - welcome (verify e-mail address)

**Sent:** Sent right after sign-up to the new account's e-mail address. Link: `{{ link }}` = `{FRONTEND_URL}/verify-email?token=...`. Valid `{{ ttl_hours }}` hours.

**Subject:** `Verify your e-mail address for FCAJ Da Nang`

```
Hi {{ name }},

Welcome to the FCAJ Da Nang community. Please verify your e-mail address to finish creating your account.

Verify your e-mail:
{{ link }}

This link is valid for {{ ttl_hours }} hours.

If you did not create an account, you can ignore this e-mail. Nothing will happen.

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
