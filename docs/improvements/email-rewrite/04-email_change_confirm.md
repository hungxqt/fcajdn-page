# 04 - email_change_confirm

**Sent:** Sent to the NEW address when a user asks to change the sign-in e-mail. Link `{FRONTEND_URL}/me/email-change?token=...`, valid `{{ ttl_hours }}` hours. The old address stays active until confirmation.

**Subject:** `Confirm your new e-mail address`

```
Hi {{ name }},

You asked to use this e-mail address to sign in to your FCAJ Da Nang account.

Confirm the change:
{{ link }}

Please open the link while you are signed in to that account. It is valid for {{ ttl_hours }} hours.

If you did not ask for this, ignore this e-mail. The e-mail address on your account will not change.

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```
