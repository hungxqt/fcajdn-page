<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Sự kiện <strong>{{ event.title | escape_html }}</strong> (dự kiến diễn ra lúc {{ event.starts_at_local | escape_html }}) đã bị ban tổ chức hủy.</p>
  <p><a href="{{ event_url | escape_html }}">Xem chi tiết trên trang sự kiện</a></p>
</body>
</html>
