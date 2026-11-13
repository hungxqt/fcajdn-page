<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ name | escape_html }},</p>
  <p>Cảm ơn bạn đã đăng ký tài khoản. Hãy xác minh địa chỉ email bằng liên kết sau (có hiệu lực trong {{ ttl_hours }} giờ):</p>
  <p><a href="{{ link | escape_html }}">Xác minh địa chỉ email</a></p>
  <p>Nếu bạn không đăng ký tài khoản, hãy bỏ qua email này.</p>
</body>
</html>
