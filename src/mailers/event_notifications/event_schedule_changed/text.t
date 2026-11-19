Xin chào {{ recipient_name }},

Thời gian hoặc địa điểm của sự kiện "{{ event.title }}" vừa được ban tổ chức cập nhật:

Bắt đầu: {{ event.starts_at_local }}
Kết thúc: {{ event.ends_at_local }}
Hình thức: {{ event.location_label }}
{% if event.venue_name %}Địa điểm: {{ event.venue_name }}
{% endif %}{% if event.venue_address %}Địa chỉ: {{ event.venue_address }}
{% endif %}
Đối với sự kiện trực tuyến hoặc kết hợp, vui lòng truy cập trang sự kiện hoặc mục Tham gia của tôi để xem liên kết tham dự.
Trang sự kiện: {{ event_url }}
Tham gia của tôi: {{ participations_url }}
