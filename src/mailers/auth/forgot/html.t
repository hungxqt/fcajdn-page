<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ name | escape_html }},</p>
  <p>Chúng tôi nhận được yêu cầu đặt lại mật khẩu cho tài khoản của bạn. Dùng liên kết sau để đặt mật khẩu mới (có hiệu lực trong {{ ttl_minutes }} phút):</p>
  <p><a href="{{ link | escape_html }}">Đặt lại mật khẩu</a></p>
  <p>Nếu bạn không yêu cầu, hãy bỏ qua email này. Mật khẩu của bạn sẽ không thay đổi.</p>
</body>
</html>
