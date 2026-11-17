<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Đơn tham dự sự kiện <strong>{{ event.title | escape_html }}</strong> của bạn đã được chuyển từ danh sách chờ sang trạng thái chờ duyệt.</p>
  <p>Đơn của bạn hiện đang chờ Admin xét duyệt, chưa phải vé/suất chính thức. Hệ thống không giữ chỗ cho bạn; bạn chỉ được xác nhận tham dự sau khi Admin duyệt đơn, và chúng tôi sẽ thông báo kết quả cho bạn.</p>
  <p><a href="{{ registration_url | escape_html }}">Xem tham gia của tôi</a></p>
</body>
</html>
