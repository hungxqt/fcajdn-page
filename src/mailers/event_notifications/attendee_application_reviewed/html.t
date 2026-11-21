<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Đơn đăng ký tham dự sự kiện <strong>{{ event.title | escape_html }}</strong> của bạn <strong>{{ status_label | escape_html }}</strong>.</p>
  {% if approved %}<p>Suất tham dự của bạn đã được xác nhận. Vui lòng truy cập ứng dụng để xem chi tiết tham gia.</p>
  {% else %}<p>Cảm ơn bạn đã quan tâm và đăng ký tham dự. Rất tiếc lần này chúng tôi chưa thể mời bạn tham gia. Hy vọng được gặp bạn trong một sự kiện khác.</p>
  {% endif %}<p><a href="{{ registration_url | escape_html }}">Xem tham gia của tôi</a></p>
</body>
</html>
