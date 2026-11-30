Xin chào {{ recipient_name }},

Ban tổ chức sự kiện "{{ event.title }}" vừa gửi thông báo mới ({{ audience_label }}):

Tiêu đề: {{ announcement_subject }}

{{ body_markdown }}

---
Thông tin sự kiện:
- Thời gian: {{ event.starts_at_local }} - {{ event.ends_at_local }}
- Hình thức: {{ event.location_label }}
{% if event.venue_name %}- Địa điểm: {{ event.venue_name }}
{% endif %}{% if event.venue_address %}- Địa chỉ: {{ event.venue_address }}
{% endif %}{% if event.venue_maps_url %}Map: {{ event.venue_maps_url }}
{% endif %}
Xem tất cả thông báo sự kiện trong ứng dụng: {{ announcements_url }}
Trang sự kiện: {{ event_url }}
