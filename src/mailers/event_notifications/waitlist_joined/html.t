<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Bạn đã được thêm vào <strong>danh sách chờ</strong> (Waiting List) của sự kiện <strong>{{ event.title | escape_html }}</strong>.</p>
  {% if fallback_source %}<p>Bạn được đưa vào danh sách chờ này từ lựa chọn dự phòng trong đơn trình bày không được chọn của bạn.</p>
  {% endif %}<p>Việc nằm trong danh sách chờ không đảm bảo bạn sẽ được nhận vào sự kiện, và hiện chưa có suất nào được giữ cho bạn. Khi có chỗ trống, đơn của bạn có thể được chuyển sang trạng thái chờ Admin xét duyệt và chúng tôi sẽ thông báo cho bạn.</p>
  <p><a href="{{ registration_url | escape_html }}">Xem tham gia của tôi</a></p>
</body>
</html>
