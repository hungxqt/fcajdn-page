# 03 - ownership (confirm e-mail ownership)

Template folder: `src/mailers/auth/ownership/` (`AuthEmailKind::EmailOwnership`).
Sent to a signed-in user who must prove they own the e-mail address (e.g. account created via social/Google login). Link `{FRONTEND_URL}/me/email-ownership?token=...`, valid `{{ ttl_hours }}` hours; the user must be signed in to the same account.

## Current
Subject: `Xác nhận quyền sở hữu địa chỉ email`
> Bạn đã yêu cầu xác nhận quyền sở hữu địa chỉ email cho tài khoản của mình. Hãy mở liên kết sau khi đang đăng nhập vào đúng tài khoản đó (có hiệu lực trong {{ ttl_hours }} giờ) ... Nếu bạn không yêu cầu, hãy bỏ qua email này và cân nhắc đổi mật khẩu.

## New draft
**Subject:** `Confirm you own this e-mail address`

**Text version**
```
Hi {{ name }},

You asked to confirm that you own this e-mail address for your FCAJ Da Nang account.

Confirm ownership:
{{ link }}

Please open the link while you are signed in to the same account. It is valid for {{ ttl_hours }} hours.

If you did not ask for this, you can ignore this e-mail. If you are worried about your account, change your password.

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Confirm your e-mail address", button "Confirm ownership", a highlighted note "Sign in to the same account first", footer.

**Variables:** `name`, `link`, `ttl_hours`.
