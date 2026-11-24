# 01 - welcome (verify email address)

**Sent:** Sent right after sign-up to the new account's email address. Link: `{{ link }}` = `{FRONTEND_URL}/verify-email?token=...`. Valid `{{ ttl_hours }}` hours.

**Subject:** `[FCAJ] Verify your email address for FCAJ Da Nang`

```
Hi {{ name }},

Welcome to the FCAJ Da Nang community. Please verify your email address to finish creating your account.

Verify your email:
{{ link }}

This link is valid for {{ ttl_hours }} hours.

If you didn't create an account, you can ignore this email. No account will be activated.

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
