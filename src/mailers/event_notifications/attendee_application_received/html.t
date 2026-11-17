<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Chúng tôi đã nhận được đơn đăng ký tham dự sự kiện <strong>{{ event.title | escape_html }}</strong> của bạn.</p>
  {% if fallback_source %}<p>Đơn này được tạo tự động từ lựa chọn dự phòng trong đơn trình bày của bạn sau khi đơn trình bày không được chọn.</p>
  {% endif %}<p>Đơn của bạn hiện đang <strong>chờ quản trị viên xét duyệt</strong>. Suất tham dự chưa được giữ cho đến khi đơn được duyệt.</p>
  <p><a href="{{ registration_url | escape_html }}">Xem trạng thái đơn đăng ký</a></p>
</body>
</html>