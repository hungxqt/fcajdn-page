<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Đề xuất trình bày <strong>{{ topic_title | escape_html }}</strong> của bạn tại sự kiện <strong>{{ event.title | escape_html }}</strong> <strong>{{ status_label | escape_html }}</strong>.</p>
  {% if approved %}<p>Chúc mừng bạn đã trở thành diễn giả của sự kiện.{% if materials_closes_at_local %} Hạn nộp tài liệu trình bày: {{ materials_closes_at_local | escape_html }}.{% endif %} Vui lòng truy cập trang đề xuất để cập nhật tài liệu trình bày và xem chi tiết tham gia.</p>{% if attendee_application_cancelled %}<p>Đơn đăng ký tham dự của bạn đã được hủy khi chuyển sang vai trò diễn giả.</p>{% endif %}
  {% else %}<p>Cảm ơn bạn đã dành thời gian gửi đề xuất trình bày.</p>{% if review_note %}<p>Lý do: {{ review_note | escape_html }}</p>{% endif %}
  {% endif %}<p><a href="{{ submission_url | escape_html }}">Xem chi tiết đề xuất trình bày</a></p>
</body>
</html>
