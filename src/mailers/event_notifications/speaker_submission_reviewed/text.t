Xin chào {{ recipient_name }},

Đề xuất trình bày "{{ topic_title }}" của bạn tại sự kiện "{{ event.title }}" {{ status_label }}.
{% if approved %}
Chúc mừng bạn đã trở thành diễn giả của sự kiện.{% if materials_closes_at_local %} Hạn nộp tài liệu trình bày: {{ materials_closes_at_local }}.{% endif %} Vui lòng truy cập trang đề xuất để cập nhật tài liệu trình bày và xem chi tiết tham gia.
{% if attendee_application_cancelled %}Đơn đăng ký tham dự của bạn đã được hủy khi chuyển sang vai trò diễn giả.
{% endif %}
{% else %}
Cảm ơn bạn đã dành thời gian gửi đề xuất trình bày. Bạn có thể truy cập ứng dụng để xem phản hồi từ ban tổ chức.
{% if review_note %}Lý do: {{ review_note }}
{% endif %}
{% endif %}
Xem chi tiết đề xuất: {{ submission_url }}
