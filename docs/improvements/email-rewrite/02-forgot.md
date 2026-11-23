# 02 - forgot (password reset)

Template folder: `src/mailers/auth/forgot/` (`AuthEmailKind::PasswordReset`).
Sent when someone requests a password reset. Link `{FRONTEND_URL}/reset-password?token=...`, valid `{{ ttl_minutes }}` minutes.

## Current
Subject: `Đặt lại mật khẩu của bạn`
> Chúng tôi nhận được yêu cầu đặt lại mật khẩu cho tài khoản của bạn. Dùng liên kết sau để đặt mật khẩu mới (có hiệu lực trong {{ ttl_minutes }} phút) ... Nếu bạn không yêu cầu, hãy bỏ qua email này. Mật khẩu của bạn sẽ không thay đổi.

## New draft
**Subject:** `Reset your FCAJ Da Nang password`

**Text version**
```
Hi {{ name }},   [DECISION: greet by name or plain "Hi,"?]

We received a request to reset the password for your FCAJ Da Nang account.

Choose a new password:
{{ link }}

This link is valid for {{ ttl_minutes }} minutes and can be used once. [DECISION: confirm "can be used once" is true in the backend before keeping this sentence.]

If you did not ask for this, you can ignore this e-mail. Your password will not change.

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Reset your password", button "Choose a new password", validity line, link fallback, footer.

**Variables:** `name`, `link`, `ttl_minutes`.
