# 01 - welcome (verify e-mail address)

Template folder: `src/mailers/auth/welcome/` (`AuthEmailKind::Verification`).
Sent right after sign-up to the new account's e-mail address. Link: `{{ link }}` = `{FRONTEND_URL}/verify-email?token=...`. Valid `{{ ttl_hours }}` hours.

## Current
Subject: `Xác minh địa chỉ email của bạn`
> Xin chào, Cảm ơn bạn đã đăng ký tài khoản. Hãy xác minh địa chỉ email bằng liên kết sau (có hiệu lực trong {{ ttl_hours }} giờ): {{ link }}. Nếu bạn không đăng ký tài khoản, hãy bỏ qua email này.

## New draft
**Subject:** `Verify your e-mail address for FCAJ Da Nang`

**Text version**
```
Hi {{ name }},   [DECISION: `name` is already in the context but the old template never used it. Use it, or keep plain "Hi,"?]

Welcome to the FCAJ Da Nang community. Please verify your e-mail address to finish creating your account.

Verify your e-mail:
{{ link }}

This link is valid for {{ ttl_hours }} hours.

If you did not create an account, you can ignore this e-mail. Nothing will happen.

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** header band (existing style from `attendee_application_received/html.t`), headline "Verify your e-mail address", one primary button "Verify e-mail" -> `{{ link }}`, small grey line with validity, plain-text fallback of the link under the button, footer with fanpage link and signature. Current html.t is an unstyled 5-line page; it needs the styled layout.

**Variables:** `name`, `link`, `ttl_hours`. No new variables.
