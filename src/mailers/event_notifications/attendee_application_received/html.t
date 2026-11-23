<!DOCTYPE html>
<html lang="vi">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>Đã nhận đơn đăng ký tham dự</title>
</head>
<body style="margin:0;padding:0;background-color:#f4f4f5;">
  <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background-color:#f4f4f5;">
    <tr>
      <td align="center" style="padding:32px 16px;">
        <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="max-width:600px;background-color:#ffffff;border:1px solid #e4e4e7;border-radius:12px;font-family:Arial,Helvetica,sans-serif;color:#18181b;">
          <tr>
            <td style="background-color:#18181b;border-radius:12px 12px 0 0;padding:20px 32px;">
              <p style="margin:0;font-size:16px;font-weight:bold;letter-spacing:0.5px;color:#ffffff;">AWS First Cloud AI Journey</p>
              <p style="margin:4px 0 0;font-size:13px;color:#d4d4d8;">Cộng đồng FCAJ Đà Nẵng</p>
            </td>
          </tr>
          <tr>
            <td style="padding:32px;">
              <p style="margin:0 0 8px;font-size:12px;font-weight:bold;letter-spacing:1px;text-transform:uppercase;color:#71717a;">Đã nhận đơn đăng ký</p>
              <h1 style="margin:0 0 24px;font-size:22px;line-height:1.3;color:#18181b;">{{ event.title | escape_html }}</h1>
              <p style="margin:0 0 16px;font-size:15px;line-height:1.6;">Xin chào {{ recipient_name | escape_html }},</p>
              <p style="margin:0 0 16px;font-size:15px;line-height:1.6;">Cảm ơn bạn đã đăng ký tham dự <strong>{{ event.title | escape_html }}</strong>. Chúng tôi đã nhận được đơn của bạn.</p>
              <table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="margin:0 0 24px;background-color:#f4f4f5;border-radius:8px;">
                <tr>
                  <td style="padding:16px 20px;">
                    <p style="margin:0 0 4px;font-size:12px;font-weight:bold;letter-spacing:1px;text-transform:uppercase;color:#71717a;">Trạng thái</p>
                    <p style="margin:0 0 8px;font-size:15px;font-weight:bold;color:#a65f00;">Đang chờ ban tổ chức xét duyệt</p>
                    <p style="margin:0;font-size:14px;line-height:1.6;color:#3f3f46;">Suất tham dự chưa được giữ cho đến khi đơn được duyệt. Chúng tôi sẽ gửi email thông báo ngay khi có kết quả.</p>
                  </td>
                </tr>
              </table>
              <table role="presentation" cellpadding="0" cellspacing="0" border="0" style="margin:0 0 32px;">
                <tr>
                  <td style="background-color:#18181b;border-radius:999px;">
                    <a href="{{ registration_url | escape_html }}" style="display:inline-block;padding:12px 28px;font-size:15px;font-weight:bold;color:#ffffff;text-decoration:none;">Xem trạng thái đơn đăng ký</a>
                  </td>
                </tr>
              </table>
              <p style="margin:0 0 4px;font-size:15px;line-height:1.6;">Trân trọng,</p>
              <p style="margin:0;font-size:15px;font-weight:bold;line-height:1.6;">Ban Tổ chức FCAJ Đà Nẵng</p>
              <p style="margin:0;font-size:13px;line-height:1.6;color:#71717a;">AWS First Cloud AI Journey · Đà Nẵng</p>
            </td>
          </tr>
          <tr>
            <td style="border-top:1px solid #e4e4e7;padding:16px 32px;">
              <p style="margin:0;font-size:12px;line-height:1.6;color:#71717a;">Email này được gửi tự động vì bạn đã đăng ký tham dự sự kiện. Vui lòng không trả lời trực tiếp email này.</p>
            </td>
          </tr>
        </table>
      </td>
    </tr>
  </table>
</body>
</html>
