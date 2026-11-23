<!DOCTYPE html>
<html><body>
<p>Xin chào {{ recipient_name | escape_html }},</p>
<p>Đã đến hạn đóng đăng ký sự kiện <strong>{{ event_title | escape_html }}</strong>, nhưng còn {{ pending_count }} đơn tham dự đang chờ và danh sách chưa được chốt.</p>
<p><a href="{{ review_queue_url | escape_html }}">Xem đơn và chốt danh sách</a> để gửi kết quả.</p>
</body></html>
