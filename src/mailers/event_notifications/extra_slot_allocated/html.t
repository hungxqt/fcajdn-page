<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Đơn đăng ký tham dự sự kiện <strong>{{ event_title | escape_html }}</strong> của bạn đã được Ban tổ chức phân bổ suất xét duyệt bổ sung và hiện đang ở trạng thái <strong>chờ xét duyệt cuối cùng</strong>.</p>
  <p>Lưu ý quan trọng: Thông báo này <strong>chưa phải xác nhận tham dự chính thức và chưa phát hành vé</strong>. Bạn chỉ được xác nhận chỗ ngồi và cấp vé sau khi Quản trị viên hoàn tất bước duyệt đơn cuối cùng.</p>
  <p><a href="{{ registration_url | escape_html }}">Xem tham gia của tôi</a></p>
</body>
</html>
