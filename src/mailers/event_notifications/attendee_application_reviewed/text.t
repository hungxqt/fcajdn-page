Xin chào {{ recipient_name }},

Đơn đăng ký tham dự sự kiện "{{ event.title }}" của bạn {{ status_label }}.

{% if approved %}Suất tham dự của bạn đã được xác nhận. Bạn có thể xem chi tiết tham gia (bao gồm thông tin tham dự trực tuyến nếu có) trong ứng dụng.
{% else %}Cảm ơn bạn đã quan tâm và đăng ký tham dự. Rất tiếc lần này chúng tôi chưa thể mời bạn tham gia. Hy vọng được gặp bạn trong một sự kiện khác.
{% endif %}Xem chi tiết đơn tại: {{ registration_url }}
