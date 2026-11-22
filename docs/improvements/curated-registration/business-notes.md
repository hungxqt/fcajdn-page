# Ghi chú: Logic đăng ký Diễn giả & Người tham dự

> **Implementation status (2026-11-22):** The curated-registration decisions in this document are implemented on the integration branch through Task 9. The business rule is that a speaker application does not automatically create an attendee application when it is rejected. A separate attendee application may be created only by the attendee apply action. Tasks 10–12 cover legacy schema cleanup, rollout documentation, and English non-email source copy; until those tasks are complete, this document is not a release sign-off.

> Ghi chú thiết kế (chưa phải spec chính thức). Ngày: 2026-11-19.

## 1. Tách bạch Diễn giả và Người tham dự

- Logic này nằm ở **database (trạng thái đăng ký)**, không phải hàng đợi (queue).
- Người đã đăng ký tức là **muốn tham dự**. Đăng ký làm diễn giả là một nguyện vọng *thêm*, không thay thế việc tham dự.
- Vì vậy, nếu đơn đăng ký diễn giả bị **từ chối**, người đó vẫn phải còn cơ hội tham dự sự kiện.
- **Không** bắt họ quay lại đăng ký tham dự từ đầu chỉ vì bị reject diễn giả.

### Hướng xử lý đề xuất

- Khi reject đơn diễn giả, cho người đăng ký **một lựa chọn**: *"Bạn chưa được chọn làm diễn giả, bạn có muốn tham gia với tư cách người tham dự không?"*
  - Chọn **Có** → chuyển thành đăng ký tham dự (giữ nguyên thông tin đã nhập).
  - Chọn **Không** → kết thúc, không tạo đăng ký tham dự.
- Trạng thái diễn giả và trạng thái tham dự nên lưu **độc lập** trong DB để việc reject diễn giả không làm mất đăng ký tham dự.

## 2. Quy trình duyệt (admin duyệt thủ công)

- Mọi đơn đều **được duyệt**, không tự động chấp nhận.
- Bắt người đăng ký **cập nhật profile** đầy đủ trước/khi đăng ký.
- Mục đích: lúc duyệt phải **biết người này là ai**, tránh duyệt nhầm tài khoản spam / giả mạo.
- **Ưu tiên duyệt** những hồ sơ có để link mạng xã hội/chuyên nghiệp (Facebook, LinkedIn, ...) vì dễ xác minh danh tính.
- Hồ sơ không có link, thông tin sơ sài → xem xét kỹ hơn hoặc yêu cầu bổ sung.

## 3. Việc cần làm (gợi ý)

- [ ] Trường profile bắt buộc/khuyến khích: link Facebook, LinkedIn, ...
- [ ] Hiển thị profile + link ngay trên màn hình duyệt của admin.
- [ ] Tách trạng thái đăng ký diễn giả và tham dự trong DB.
- [ ] Thêm lựa chọn "tham gia với tư cách người tham dự" khi reject diễn giả.
- [ ] (Tuỳ chọn) Gắn cờ/ưu tiên hồ sơ có link xác thực trong danh sách chờ duyệt.

---

## 4. Điểm cần đổi bổ sung (ghi 2026-11-19)

### 4.1. Hàng đợi không giới hạn số người, không cần ưu tiên chặt

- Vào hàng đợi (waiting list) **không giới hạn số người**.
- **Không cần ưu tiên thứ tự chặt** (FIFO bắt buộc), vì mọi đơn đều **duyệt thủ công**: admin tự cân nhắc ai được vào.

**Hiện trạng code (để đối chiếu khi sửa):**
- Duyệt đơn attendee đang bị chặn nếu không phải người đứng đầu hàng: `409 approval_priority_violation` (ADR-042, `services/participation/review.rs`). Muốn duyệt vượt phải bật `override_priority` kèm lý do và ghi audit.
- Hệ thống tự đẩy người đầu hàng chờ lên `pending` (auto-FIFO) khi có chỗ, giới hạn theo số ghế còn trống (`services/waitlist.rs`).
- Chỉ được vào hàng chờ khi chỗ chung đã đầy hoặc hàng chờ đang có người.

**Hướng sửa gợi ý (chưa làm, cần xác nhận):**
- Bỏ chặn `approval_priority_violation`, để admin duyệt bất kỳ đơn `pending` nào.
- Cân nhắc bỏ hoặc tắt auto-FIFO, để admin chủ động chọn người từ hàng chờ.
- Thứ tự (`registered_at`) chỉ còn dùng để hiển thị và sắp xếp gợi ý, không còn là ràng buộc.
- Cần giữ chặn khi chỗ chung đã đầy (`event_full`), trừ khi cũng muốn đổi.

**Cần chốt thêm:**
- Có giữ bảng audit override (`attendee_approval_priority_audits`) không, nếu không còn khái niệm override?
- "Không giới hạn" áp dụng cho số người trong hàng chờ, hay cả số đơn `pending` chờ duyệt?

---

## 5. Đặc tả luồng đề xuất (nháp, ghi 2026-11-20)

### 5.1. Mốc thời gian

- Mở đơn đăng ký trước event 7-10 ngày; đóng đơn trước event 3-4 ngày.
- Duyệt xong trước mốc đóng đơn. Sau đó UI không cho đăng ký, không còn hàng đợi.

### 5.2. Người tham dự

- Mọi đơn đều vào `pending`, kể cả khi sự kiện đã đủ số lượng. Bỏ trạng thái hàng chờ (`waitlisted`) và auto-FIFO.
- Có thể ẩn số ghế còn lại trên UI, chỉ hiện tổng số slot. (Cần kiểm tra API có còn trả số ghế còn lại không.)
- Admin cấu hình N người, dự trù N + M vị trí. (Cần chốt: `capacity = N+M`, hay N + suất bổ sung cho M.)
- Duyệt hoàn toàn thủ công. Duyệt một đơn `pending` thì slot trống giảm 1.
- Bỏ chặn thứ tự duyệt (`approval_priority_violation`). Thứ tự `registered_at` chỉ dùng để sắp xếp gợi ý.
- Sắp xếp danh sách duyệt: ưu tiên hồ sơ có Facebook + LinkedIn chất lượng, sau đó theo thời gian đăng ký.
- Bộ tiêu chí cơ cấu (ví dụ 20 người: tối thiểu 10 sinh viên, 2-3 senior, còn lại junior/mid): cần thêm trường cấp độ vào profile, màn hình duyệt hiển thị bộ đếm theo nhóm. Chỉ cảnh báo mềm, không chặn cứng.
- Người quan trọng bị bỏ sót: admin thêm trực tiếp vào, bỏ qua hạn đăng ký, ghi lý do. (Hiện chưa có chức năng này; suất bổ sung hiện chỉ dùng cho người đã có đơn.)
- Người hủy trước hạn mà không có lý do: ghi nhận vào danh sách theo dõi và thống kê để lần sau tham khảo khi duyệt. (Cần chốt: chỉ gắn cờ hay chặn tự động; nên chỉ gắn cờ.)
- Khi một người hủy: file nguồn không còn yêu cầu riêng (dòng về nhãn "đăng ký hàng đợi" đã bị bỏ). Hủy đơn `pending` không đổi bộ đếm; hủy đơn `registered` trả lại 1 ghế; không tự thay người.

### 5.3. Diễn giả (quy tắc đã chốt 2026-11-20)

Có hai loại diễn giả; loại đang mô tả ở đây là **diễn giả trong community** (sinh viên, dev). Loại còn lại chưa mô tả.

**Quy tắc:**
1. Diễn giả và người tham dự là **hai đăng ký độc lập**. Một người có thể có cả đơn diễn giả lẫn đơn tham dự cùng lúc.
2. Diễn giả nộp ý tưởng (kèm slide mẫu nếu có) cho một event.
3. Nút UI "vừa đăng ký diễn giả vừa đăng ký tham dự" chỉ là UI gửi hai đơn cùng lúc.
4. Người quên bấm nút: đăng ký tham dự bình thường như người tham dự khác, không bị chặn.
5. Người tham dự muốn làm diễn giả: nộp form diễn giả bình thường, đơn tham dự giữ nguyên.
6. **Duyệt đồng ý diễn giả:** phát vé diễn giả (QR); tự hủy đơn tham dự đang hoạt động của người đó và trả lại ghế.
7. **Từ chối diễn giả:** không làm gì thêm; đơn tham dự (nếu có) vẫn nằm nguyên trong luồng `pending`.
8. Duyệt đơn diễn giả: nhắn tin qua Messenger để hiểu thêm ý tưởng và góp ý slide. Ghi kết luận vào ghi chú duyệt để có dấu vết trong hệ thống.

Luồng này **không phụ thuộc thứ tự duyệt**. Duyệt diễn giả trước hay sau khi đơn tham dự được duyệt đều được, miễn là trước giờ bắt đầu event (code chặn duyệt diễn giả từ `starts_at`).

Nếu duyệt diễn giả **sau** khi đơn tham dự đã `registered`: đơn tham dự bị hủy và ghế được trả lại. Cần lưu ý:
- Vé và QR tham dự đã phát phải bị vô hiệu và thay bằng QR diễn giả, tránh một người có hai QR. (Chưa kiểm tra `event_tickets` xử lý thế nào khi hủy đơn.)
- Ghế trống phát sinh sau khi đóng đơn: xem mục chưa chốt ở 5.5.

Cơ chế tham dự dự phòng (fallback) hiện có sẽ không còn cần dùng; có thể để nằm đó, chưa cần xóa.

### 5.4. Ràng buộc hiện tại cần sửa để thực hiện 5.3

- **DB:** unique index `uq_event_participations_active` trên `(event_id, user_id)` cho các trạng thái active, không phân biệt loại, nên một người không thể có hai dòng active. Cần migration đổi thành `(event_id, user_id, participation_type)`.
- **`services/participation/apply.rs`:** đang chặn đăng ký tham dự khi người đó có đơn diễn giả `pending` hoặc `approved` (`ParticipationConflict`). Cần bỏ chặn khi `pending`; giữ chặn khi đã `approved` diễn giả (đã có vé).
- **`services/speaker_submissions/proposals.rs`:** đang chặn nộp đề xuất khi người đó có đơn tham dự active. Cần bỏ chặn này.
- **`services/speaker_submissions/admin_review.rs` (`admin_approve`):** thêm bước hủy đơn tham dự active của người đó và trả ghế đúng loại (chung hay suất bổ sung). `admin_approve` hiện chỉ khóa dòng diễn giả; cần khóa toàn bộ dòng của `(event, user)` như `admin_reject` đang làm, theo đúng thứ tự khóa của hệ thống để tránh deadlock.
- Cần kiểm tra vé diễn giả và QR có được ưu tiên khi check-in không.

**Hệ quả chấp nhận:** nếu thu hồi diễn giả đã duyệt (`revoke`) thì đơn tham dự trước đó đã bị hủy, người đó mất chỗ tham dự (mặc định chấp nhận, chưa xác nhận lại).

### 5.5. Còn cần chốt

- [ ] Đặt `capacity` bằng N hay N+M.
- [ ] Người hủy sau khi đóng đơn: ghế trống xử lý thế nào.
- [ ] Danh sách theo dõi người hủy: chỉ gắn cờ hay chặn tự động.
- [ ] Giữ hay bỏ bảng audit override thứ tự duyệt.
- [ ] Thu hồi diễn giả: chấp nhận mất đơn tham dự, hay tự tạo lại đơn `pending`.
- [ ] Hủy tự động đơn tham dự khi duyệt diễn giả, hay chỉ gắn nhãn để admin hủy tay.

---

## 6. Quyết định business đã trả lời (ghi 2026-11-20)

**Chung:** hệ thống đang test, dữ liệu event/đơn đăng ký xóa được hết, **chỉ giữ tài khoản**. Đổi thẳng sang mô hình mới, không cần giữ chế độ hàng chờ cũ. Mọi admin đều duyệt được, không chia vai trò.

**Tham dự và duyệt**
- Duyệt (đồng ý): gửi email ngay.
- Từ chối: đổi trạng thái, ghi lý do nội bộ; **email từ chối (kèm lời cảm ơn) chỉ gửi hàng loạt khi event "khóa"**, để tránh người bị từ chối nộp lại.
- Khi chốt event: hệ thống báo admin "còn X đơn pending, có muốn từ chối tất cả không"; admin tự quyết và sửa.
- Admin có chức năng **thêm người thủ công** vào event (kể cả vượt N, vượt slot), dùng cho "người quan trọng bị bỏ quên"; làm được bất cứ lúc nào. Duyệt vượt N không bắt buộc ghi lý do.
- Quy mô: khoảng 50-60 đơn mỗi event, chọn 20-30 người; dự trù tổng khoảng 30 gồm cả diễn giả và khách.

**Hồ sơ (một hồ sơ chung, bắt buộc điền khi đăng ký)**
- Trạng thái: sinh viên (kèm tên trường) hoặc đi làm.
- Kinh nghiệm cloud: dưới 1 năm / 1-3 năm / 3-5 năm / trên 5 năm.
- Chức danh, link Facebook, link LinkedIn; tên công ty tùy chọn.
- Người duyệt tự mở link xem. Danh sách duyệt có bộ lọc (kinh nghiệm, sinh viên...).
- Tiêu chí cơ cấu mỗi event (ví dụ 10 sinh viên, 2-3 senior): admin tự điền dạng **văn bản tham khảo**, hệ thống không tính toán hay cảnh báo.

**Diễn giả**
- Tính riêng, không trừ vào N; dự trù riêng.
- Hạn nộp diễn giả đặt riêng, thường trước hoặc cùng lúc với hạn đăng ký tham dự.
- Sau khi trao đổi qua Messenger, admin ghi một số thông tin vào hệ thống.
- Thu hồi diễn giả: **không khôi phục** đơn tham dự, người đó đăng ký tham dự thủ công lại.

**Diễn giả mời (không cần tài khoản)**
- Vào cửa: admin tick "đã đến" trên danh sách, không cần QR.
- Thông tin do admin tự điền (tên, công ty, kinh nghiệm...), không bắt buộc đủ; **hiện trên lịch công khai**.
- Thường 2-3 người mỗi event.

**Theo dõi**
- Trang tracking số lần hủy và số lần đăng ký nhưng không tham gia (no-show).
- Trang công khai: hiện N chỗ; không hiện số đơn đã nộp (admin xem được số liệu).

### 6.1. Bổ sung sau vòng hỏi đáp thứ hai (2026-11-20)

- **Chốt danh sách:** admin bấm nút "Chốt danh sách"; bấm xong hiện thông báo còn X đơn pending. Hệ thống gửi email nhắc admin khi đến hạn đóng đơn.
- Trong lúc chờ, người dùng luôn thấy "Đang chờ" cho đến khi admin chốt và email kết quả được gửi.
- **Bỏ M.** Chỉ còn N (số người tham dự) và trần phòng; admin tự cân đối, hệ thống chỉ **cảnh báo** khi vượt (không chặn). Admin thêm thủ công cũng chỉ bị cảnh báo.
- **Thêm thủ công:** chỉ mời được người **đã có tài khoản**; họ nhận email và QR ngay, kể cả khi trước đó đã bị từ chối (dùng để sửa trường hợp duyệt nhầm).
- Kinh nghiệm hiển thị bằng khoảng số năm, không quy đổi sang cấp độ.
- Hạn nộp diễn giả **bị ép** không được sau hạn đóng đơn tham dự.
- Ghi chú sau Messenger: dạng ghi chú tự do.
- Diễn giả mời không tài khoản: tạm thời admin tự liên lạc ngoài hệ thống, làm sau.
- Theo dõi: hủy khi đã được duyệt và đăng ký nhưng không đến phải được **ghi log kỹ**; hủy lúc `pending` không tính. Không bắt buộc nhập lý do khi hủy.
- Từ chối diễn giả: gửi email ngay, kèm lý do ghi rõ ràng và lời cảm ơn.

### 6.2. Bổ sung sau vòng hỏi đáp thứ ba (2026-11-20)

- Khi admin bấm nút chốt, hệ thống **ngừng nhận đơn mới ngay** (tính là hết hạn). Nút này không phải khóa vĩnh viễn: sau đó admin vẫn thêm người và bấm lại để xác nhận bổ sung. Cần đặt lại tên nút cho dễ hiểu.
- Đến giờ event bắt đầu mà admin chưa chốt: **giữ nguyên** các đơn chờ duyệt, không tự động từ chối.
- Mỗi người **một đơn đang chờ** cho mỗi event. Rút đơn rồi nộp lại được nhưng **giới hạn khoảng 5 lần** để chống spam.
- Ô "lý do muốn tham dự": **bắt buộc**, có gợi ý mô tả chi tiết (ví dụ theo mức kinh nghiệm: bạn hứng thú điều gì).
- Người chưa từng nộp đơn muốn tham dự sau hạn: **nhờ admin thêm thủ công**, không có cách tự đăng ký trong hệ thống.
- Trang event trước ngày mở: hiện "Mở đăng ký ngày X".
- Hồ sơ bắt buộc áp dụng cho cả tham dự và diễn giả; tài khoản cũ điền khi đăng ký lần tới.
- Vượt N hoặc trần phòng: hộp xác nhận khi duyệt, không bắt ghi lý do. **Trần phòng bắt buộc nhập** khi tạo event. Vượt số diễn giả tối đa: chỉ cảnh báo.
- Admin có chức năng **hủy người đã duyệt**, ghi lý do nội bộ, có gửi email.
- Trang theo dõi: chỉ xem số liệu, kèm huy hiệu trong danh sách duyệt, không có nút chặn đăng ký.
- No-show: tính cho **người tham dự và diễn giả đăng ký trên web** (khách mời chưa có tài khoản chưa tính).
- Lý do từ chối: gửi cho diễn giả trong email; với người tham dự chỉ admin xem.
- Khách mời không tài khoản: bỏ hẳn khỏi giai đoạn này, không chuẩn bị trước.
