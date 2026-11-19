<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Hệ thống đã nhận đề xuất trình bày <strong>{{ topic_title | escape_html }}</strong> của bạn cho sự kiện <strong>{{ event.title | escape_html }}</strong>.</p>
  <p>Đề xuất hiện ở trạng thái <strong>Đang chờ duyệt</strong>. Bạn có thể tải lên tài liệu trình bày (slide) hoặc quản lý lựa chọn dự phòng tại trang chi tiết đề xuất.</p>
  <p><a href="{{ submission_url | escape_html }}">Xem chi tiết đề xuất trình bày</a></p>
</body>
</html>
