<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Ban tổ chức sự kiện <strong>{{ event.title | escape_html }}</strong> vừa gửi thông báo mới ({{ audience_label | escape_html }}):</p>
  <h2>{{ announcement_subject | escape_html }}</h2>
  <div>
    {% for line in body_lines %}
      {% if line %}<p>{{ line | escape_html }}</p>{% endif %}
    {% endfor %}
  </div>
  <hr>
  <ul>
    <li>Thời gian: {{ event.starts_at_local | escape_html }} - {{ event.ends_at_local | escape_html }}</li>
    <li>Hình thức: {{ event.location_label | escape_html }}</li>
    {% if event.venue_name %}<li>Địa điểm: {{ event.venue_name | escape_html }}</li>{% endif %}
    {% if event.venue_address %}<li>Địa chỉ: {{ event.venue_address | escape_html }}</li>{% endif %}
    {% if event.venue_maps_url %}<li><a href="{{ event.venue_maps_url | escape_html }}">Open in Google Maps</a></li>{% endif %}
  </ul>
  <p><a href="{{ announcements_url | escape_html }}">Xem thông báo sự kiện</a> | <a href="{{ event_url | escape_html }}">Xem trang sự kiện</a></p>
</body>
</html>
