# 05 - email_change_notice

**Sent:** Security notice sent to the CURRENT address when an e-mail change was requested. `{{ link }}` = `{FRONTEND_URL}/me` (account page). `ttl_hours` is passed but not needed.

**Subject:** `Someone asked to change the e-mail on your FCAJ Da Nang account`

```
Hi {{ name }},

We received a request to change the e-mail address on your FCAJ Da Nang account. We sent a confirmation link to the new address. Your current address stays active until that link is used.

If this was you, no action is needed.

If this was not you, open your account now. You can cancel the request, change your password and sign out of all devices:
{{ link }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
