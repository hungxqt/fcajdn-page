Xin chào {{ recipient_name }},

{% if approved %}Chúc mừng bạn! Đơn đăng ký tham dự "{{ event.title }}" của bạn {{ status_label }}.

TRẠNG THÁI: Suất tham dự của bạn đã được xác nhận
Vé tham dự, thời gian, địa điểm và thông tin tham dự trực tuyến (nếu có) đều có trong trang tham gia của bạn. Vui lòng mang theo vé khi đến check-in.

Nếu không thể tham dự, bạn vui lòng hủy đăng ký sớm để nhường suất cho người khác.

Xem vé và chi tiết tham gia: {{ registration_url }}

Hẹn gặp bạn tại sự kiện!
{% else %}Đơn đăng ký tham dự "{{ event.title }}" của bạn {{ status_label }}.

Cảm ơn bạn đã quan tâm và đăng ký tham dự. Rất tiếc lần này chúng tôi chưa thể mời bạn tham gia vì số lượng chỗ có hạn. Hy vọng được gặp bạn trong một sự kiện khác của cộng đồng.

Xem chi tiết đơn tại: {{ registration_url }}

Trân trọng,
{% endif %}Ban Tổ chức FCAJ Đà Nẵng
AWS First Cloud AI Journey · Đà Nẵng

--
Email này được gửi tự động vì bạn đã đăng ký tham dự sự kiện. Vui lòng không trả lời trực tiếp email này.
