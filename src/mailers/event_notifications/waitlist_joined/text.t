Xin chào {{ recipient_name }},

Bạn đã được thêm vào danh sách chờ (Waiting List) của sự kiện "{{ event.title }}".
{% if fallback_source %}
Bạn được đưa vào danh sách chờ này từ lựa chọn dự phòng trong đơn trình bày không được chọn của bạn.
{% endif %}
Việc nằm trong danh sách chờ không đảm bảo bạn sẽ được nhận vào sự kiện, và hiện chưa có suất nào được giữ cho bạn. Khi có chỗ trống, đơn của bạn có thể được chuyển sang trạng thái chờ Admin xét duyệt và chúng tôi sẽ thông báo cho bạn.

Theo dõi trạng thái tại: {{ registration_url }}
