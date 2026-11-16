<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Đơn đăng ký tham dự sự kiện <strong>{{ event.title | escape_html }}</strong> của bạn <strong>{{ status_label | escape_html }}</strong>.</p>
  {% if approved %}<p>Suất tham dự của bạn đã được xác nhận. Vui lòng truy cập ứng dụng để xem chi tiết tham gia.</p>
  {% else %}<p>Bạn có thể truy cập ứng dụng để xem phản hồi chi tiết từ quản trị viên.</p>
  {% endif %}<p><a href="{{ registration_url | escape_html }}">Xem tham gia của tôi</a></p>
</body>
</html>