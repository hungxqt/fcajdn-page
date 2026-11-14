Xin chào {{ recipient_name }},

Một sự kiện mới vừa được công bố: {{ event.title }}

Thời gian: {{ event.starts_at_local }}
Hình thức: {{ event.location_label }}
{% if event.venue_name %}Địa điểm: {{ event.venue_name }}
{% endif %}{% if speaker.name %}Diễn giả: {{ speaker.name }}
{% endif %}
Xem chi tiết và đăng ký: {{ event_url }}

Bạn nhận email này vì đã bật thông báo sự kiện mới.
Quản lý thông báo: {{ preferences_url }}
Hủy nhận email này: {{ unsubscribe_url }}
