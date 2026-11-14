<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Một sự kiện mới vừa được công bố: <strong>{{ event.title | escape_html }}</strong></p>
  <ul>
    <li>Thời gian: {{ event.starts_at_local | escape_html }}</li>
    <li>Hình thức: {{ event.location_label | escape_html }}</li>
    {% if event.venue_name %}<li>Địa điểm: {{ event.venue_name | escape_html }}</li>{% endif %}
    {% if speaker.name %}<li>Diễn giả: {{ speaker.name | escape_html }}</li>{% endif %}
  </ul>
  <p><a href="{{ event_url | escape_html }}">Xem chi tiết và đăng ký</a></p>
  <hr>
  <p>Bạn nhận email này vì đã bật thông báo sự kiện mới.
    <a href="{{ preferences_url | escape_html }}">Quản lý thông báo</a> |
    <a href="{{ unsubscribe_url | escape_html }}">Hủy nhận email này</a></p>
</body>
</html>
