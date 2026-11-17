Xin chào {{ recipient_name }},

Chúng tôi đã nhận được đơn đăng ký tham dự sự kiện "{{ event.title }}" của bạn.

{% if fallback_source %}Đơn này được tạo tự động từ lựa chọn dự phòng trong đơn trình bày của bạn sau khi đơn trình bày không được chọn.

{% endif %}Đơn của bạn hiện đang chờ quản trị viên xét duyệt. Suất tham dự chưa được giữ cho đến khi đơn được duyệt.

Theo dõi trạng thái đơn tại: {{ registration_url }}