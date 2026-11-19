<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Sự kiện <strong>{{ event.title | escape_html }}</strong> mà bạn đã xác nhận tham gia sắp diễn ra:</p>
  <ul>
    <li>Bắt đầu: {{ event.starts_at_local | escape_html }}</li>
    <li>Kết thúc: {{ event.ends_at_local | escape_html }}</li>
    <li>Hình thức: {{ event.location_label | escape_html }}</li>
    {% if event.venue_name %}<li>Địa điểm: {{ event.venue_name | escape_html }}</li>{% endif %}
    {% if event.venue_address %}<li>Địa chỉ: {{ event.venue_address | escape_html }}</li>{% endif %}
  </ul>
  <p>Đối với sự kiện trực tuyến hoặc kết hợp, liên kết tham dự trực tuyến đã sẵn sàng trong ứng dụng.</p>
  <p><a href="{{ event_url | escape_html }}">Xem trang sự kiện</a> | <a href="{{ participations_url | escape_html }}">Tham gia của tôi</a></p>
</body>
</html>
