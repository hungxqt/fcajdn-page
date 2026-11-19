<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Sự kiện <strong>{{ event_title | escape_html }}</strong> (bắt đầu lúc {{ starts_at_local | escape_html }}) hiện đang có <strong>{{ stalled_pending_count }}</strong> đơn đăng ký tham dự chờ xét duyệt vượt ngưỡng thời gian quy định (đơn chờ lâu nhất khoảng <strong>{{ oldest_pending_hours }}</strong> giờ).</p>
  <p>Vui lòng kiểm tra và xử lý hàng đợi xét duyệt để đảm bảo công bằng cho người đăng ký:</p>
  <p><a href="{{ review_queue_url | escape_html }}">Mở hàng đợi xét duyệt tồn đọng</a></p>
</body>
</html>
