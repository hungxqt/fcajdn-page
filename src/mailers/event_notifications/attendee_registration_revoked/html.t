<!DOCTYPE html>
<html><body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Sau khi xem xét lại, Ban tổ chức rất tiếc phải thu hồi suất tham dự sự kiện <strong>{{ event.title | escape_html }}</strong> của bạn. Chúng tôi xin lỗi vì sự thay đổi này và cảm ơn bạn đã quan tâm đến sự kiện.</p>
  <p><a href="{{ registration_url | escape_html }}">Xem thông tin tham gia</a></p>
</body></html>
