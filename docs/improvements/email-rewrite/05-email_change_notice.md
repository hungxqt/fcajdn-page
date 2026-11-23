# 05 - email_change_notice

Template folder: `src/mailers/auth/email_change_notice/` (`AuthEmailKind::EmailChangeNotice`).
Security notice sent to the CURRENT address when an e-mail change was requested. `{{ link }}` = `{FRONTEND_URL}/me` (account page). `ttl_hours` is passed but not needed.

## Current
Subject: `Thông báo yêu cầu thay đổi địa chỉ email tài khoản`
> Hệ thống vừa ghi nhận một yêu cầu thay đổi địa chỉ email cho tài khoản của bạn. Một liên kết xác nhận đã được gửi tới địa chỉ email mới; địa chỉ hiện tại giữ nguyên cho tới khi xác nhận hoàn tất. Nếu không phải bạn, hãy vào trang quản lý tài khoản để hủy yêu cầu, đổi mật khẩu và đăng xuất khỏi mọi thiết bị: {{ link }}

## New draft
**Subject:** `Someone asked to change the e-mail on your FCAJ Da Nang account`

**Text version**
```
Hi {{ name }},

We received a request to change the e-mail address on your FCAJ Da Nang account. We sent a confirmation link to the new address. Your current address stays active until that link is used.

If this was you, no action is needed.

If this was not you, open your account now. You can cancel the request, change your password and sign out of all devices:
{{ link }}

Questions? Contact us on the FCAJ Facebook community: {{ contact_url }}

FCAJ Da Nang Organizing Team - AWS First Cloud AI Journey, Da Nang
```

**HTML notes:** headline "E-mail change requested", warning-coloured block "Was this not you?" with button "Secure my account" -> `{{ link }}`, footer.

**Variables:** `name`, `link`, `contact_url`.

The new address is deliberately not named in the mail. Showing a masked address (e.g. `n***@gmail.com`) would help, but it needs `[NEEDS NEW VARIABLE: new_email_masked]` (Rust change); left out of the first release.
