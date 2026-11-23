# 05 - email_change_notice

**Sent:** Security notice sent to the CURRENT address when an email change was requested. `{{ link }}` = `{FRONTEND_URL}/me` (account page). `ttl_hours` is passed but not needed.

**Subject:** `[FCAJ] Email change requested for your FCAJ Da Nang account`

```
Hi {{ name }},

We received a request to change the email address on your FCAJ Da Nang account. We sent a confirmation link to the new address. Your current address stays active until that link is used.

If this was you, no action is needed.

If this wasn't you, open your account now. You can cancel the request, change your password and sign out of all devices:
{{ link }}

Message us in the FCAJ Da Nang Facebook group: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
