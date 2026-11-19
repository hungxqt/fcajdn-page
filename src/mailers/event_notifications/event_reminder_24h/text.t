Xin chào {{ recipient_name }},

Sự kiện "{{ event.title }}" mà bạn đã xác nhận tham gia sắp diễn ra:

Bắt đầu: {{ event.starts_at_local }}
Kết thúc: {{ event.ends_at_local }}
Hình thức: {{ event.location_label }}
{% if event.venue_name %}Địa điểm: {{ event.venue_name }}
{% endif %}{% if event.venue_address %}Địa chỉ: {{ event.venue_address }}
{% endif %}
Đối với sự kiện trực tuyến hoặc kết hợp, liên kết tham dự trực tuyến đã sẵn sàng trong ứng dụng.
Trang sự kiện: {{ event_url }}
Tham gia của tôi: {{ participations_url }}
