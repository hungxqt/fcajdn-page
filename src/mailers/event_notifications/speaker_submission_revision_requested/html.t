<!DOCTYPE html>
<html>
<body>
  <p>Xin chào {{ recipient_name | escape_html }},</p>
  <p>Ban tổ chức yêu cầu chỉnh sửa đề xuất trình bày <strong>{{ topic_title | escape_html }}</strong> của bạn tại sự kiện <strong>{{ event.title | escape_html }}</strong>.</p>
  <p>Vui lòng truy cập trang chi tiết đề xuất để xem ghi chú từ ban tổ chức, cập nhật nội dung hoặc tài liệu trình bày (slide), và gửi duyệt lại trước khi sự kiện bắt đầu.</p>
  <p><a href="{{ submission_url | escape_html }}">Xem chi tiết và chỉnh sửa đề xuất</a></p>
</body>
</html>