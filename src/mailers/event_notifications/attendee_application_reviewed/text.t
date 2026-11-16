Xin chào {{ recipient_name }},

Đơn đăng ký tham dự sự kiện "{{ event.title }}" của bạn {{ status_label }}.

{% if approved %}Suất tham dự của bạn đã được xác nhận. Bạn có thể xem chi tiết tham gia (bao gồm thông tin tham dự trực tuyến nếu có) trong ứng dụng.
{% else %}Bạn có thể xem phản hồi chi tiết từ quản trị viên trong ứng dụng.
{% endif %}Xem chi tiết đơn tại: {{ registration_url }}