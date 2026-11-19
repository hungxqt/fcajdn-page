Xin chào {{ recipient_name }},

Đề xuất trình bày "{{ topic_title }}" của bạn tại sự kiện "{{ event.title }}" {{ status_label }}.
{% if approved %}
Chúc mừng bạn đã trở thành diễn giả của sự kiện.{% if materials_closes_at_local %} Hạn nộp tài liệu trình bày: {{ materials_closes_at_local }}.{% endif %} Vui lòng truy cập trang đề xuất để cập nhật tài liệu trình bày và xem chi tiết tham gia.
{% else %}
Cảm ơn bạn đã dành thời gian gửi đề xuất trình bày. Bạn có thể truy cập ứng dụng để xem phản hồi từ ban tổ chức.
{% endif %}
Xem chi tiết đề xuất: {{ submission_url }}
