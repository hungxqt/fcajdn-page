<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Bài trình bày <strong>{{ topic_title | escape_html }}</strong> của bạn tại sự kiện <strong>{{ event.title | escape_html }}</strong> đã bị ban tổ chức thu hồi.</p>
  <p>Quyền diễn giả và mã vé QR cho bài trình bày này không còn hiệu lực. Bạn có thể truy cập ứng dụng để xem thông tin chi tiết và ghi chú từ ban tổ chức.</p>
  <p><a href="{{ submission_url | escape_html }}">Xem chi tiết đề xuất trình bày</a></p>
</body>
</html>