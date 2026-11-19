<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Thời gian hoặc địa điểm của sự kiện <strong>{{ event.title | escape_html }}</strong> vừa được ban tổ chức cập nhật:</p>
  <ul>
    <li>Bắt đầu: {{ event.starts_at_local | escape_html }}</li>
    <li>Kết thúc: {{ event.ends_at_local | escape_html }}</li>
    <li>Hình thức: {{ event.location_label | escape_html }}</li>
    {% if event.venue_name %}<li>Địa điểm: {{ event.venue_name | escape_html }}</li>{% endif %}
    {% if event.venue_address %}<li>Địa chỉ: {{ event.venue_address | escape_html }}</li>{% endif %}
  </ul>
  <p>Đối với sự kiện trực tuyến hoặc kết hợp, vui lòng truy cập ứng dụng để xem liên kết tham dự.</p>
  <p><a href="{{ event_url | escape_html }}">Xem trang sự kiện</a> | <a href="{{ participations_url | escape_html }}">Tham gia của tôi</a></p>
</body>
</html>
