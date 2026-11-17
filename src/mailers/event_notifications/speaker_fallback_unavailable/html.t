<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Đơn trình bày của bạn tại sự kiện <strong>{{ event.title | escape_html }}</strong> không được chọn, và đăng ký tham dự dự phòng của bạn không thể được tạo.</p>
  <p>Lý do: {{ outcome_label | escape_html }}.</p>
  <p><a href="{{ submission_url | escape_html }}">Xem đơn trình bày của tôi</a></p>
</body>
</html>
