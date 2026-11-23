# 04 - email_change_confirm

Template folder: `src/mailers/auth/email_change_confirm/` (`AuthEmailKind::EmailChangeConfirm`).
Sent to the NEW address when a user asks to change the sign-in e-mail. Link `{FRONTEND_URL}/me/email-change?token=...`, valid `{{ ttl_hours }}` hours. The old address stays active until confirmation.

## Current
Subject: `Xác nhận địa chỉ email mới`
> Bạn đã yêu cầu chuyển địa chỉ email đăng nhập cho tài khoản của mình sang địa chỉ email này. Để hoàn tất, hãy mở liên kết sau khi đang đăng nhập vào đúng tài khoản đó (hiệu lực {{ ttl_hours }} giờ) ... Nếu không yêu cầu, bỏ qua email này. Email hiện tại sẽ không bị thay đổi.

## New draft
**Subject:** `Confirm your new e-mail address`

**Text version**
```
Hi {{ name }},   [DECISION: this mail goes to the NEW address; `name` is the account name. Keep the greeting?]

You asked to use this e-mail address to sign in to your FCAJ Da Nang account.

Confirm the change:
{{ link }}

Please open the link while you are signed in to that account. It is valid for {{ ttl_hours }} hours.

If you did not ask for this, ignore this e-mail. The e-mail address on your account will not change.

Questions? Contact us on the FCAJ Facebook page: https://www.facebook.com/groups/1829595901579920

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "Confirm your new e-mail address", button "Confirm new e-mail", sign-in note, footer.

**Variables:** `name`, `link`, `ttl_hours`.
