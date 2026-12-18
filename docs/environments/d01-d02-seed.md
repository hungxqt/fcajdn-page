# Dữ liệu QA đăng ký D01 và D02 trên Dev

Task `seed_d01_d02` tạo dữ liệu giả lập cho bộ lọc và CSV lượt đăng ký của sự kiện D01, cùng lịch sử đăng ký theo người dùng D02. Các sự kiện có tiền tố `[D01-D02 QA]`. Mọi địa chỉ fixture thuộc `example.test`, các tài khoản đều có quyền `user` và không có mật khẩu. Tài khoản điều phối và duyệt mẫu ở trạng thái suspended. Dùng tài khoản QA được cấp riêng bằng `deploy/provision-dev-account.sh` theo [hướng dẫn Dev](development-guide.md).

## Điều kiện chạy

- PR đã merge vào `develop`, image chứa task đã được triển khai lên Dev và các migration đã hoàn tất.
- Dùng user `devci`, Docker Rootless và hai file Compose Dev đang vận hành. Service `api` phải có marker `ENABLE_D01_D02_DEV_SEED=true` từ Compose Dev.
- Guard kiểm tra cả `HOST` và `FRONTEND_URL` hiệu lực phải khớp origin `https://dev-page.awsfcaj.tech`. Qua kết nối hiện tại, `current_database()` phải trả `event_platform_dev`. Dev sử dụng `LOCO_ENV=production` như sẵn có.
- Task cài fixture bằng tài khoản DB runtime hiện tại. Cả dry run và verify dùng giao dịch chỉ đọc. Chế độ apply yêu cầu cặp `dry_run:false confirm:dev-page`.

## Chạy thủ công

```bash
cd /opt/fcajdn-page-dev
export DOCKER_HOST="unix:///run/user/$(id -u)/docker.sock"
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml ps
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml exec -T api \
  ./event_platform-cli task seed_d01_d02 dry_run:true
```

Xem báo cáo dry run, đối chiếu `mode`, `guard` và số bản ghi `skipped` hoặc `existing`. Lần xem trước khi cài sẽ báo các bản ghi dự kiến còn thiếu dưới `skipped`. Chạy apply sau khi kiểm tra target và bộ đếm:

```bash
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml exec -T api \
  ./event_platform-cli task seed_d01_d02 dry_run:false confirm:dev-page
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml exec -T api \
  ./event_platform-cli task seed_d01_d02 verify_only:true
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml exec -T api \
  ./event_platform-cli task check_registration_counters
```

`check_registration_counters` kiểm tra toàn DB. Khi cần phân biệt lỗi đã có sẵn, lấy baseline của lệnh này trước apply và đối chiếu với cùng lệnh sau apply. `verify_only:true` trả mã lỗi nếu thiếu fixture hoặc có drift.

## D01 · Filtered CSV Workshop

Mở [sự kiện D01 trong Admin](https://dev-page.awsfcaj.tech/admin/events/44303144-3032-4f00-a000-000000020001). Báo cáo chứa `registrations_url` và `registrations_csv_url` để thử API `/api/v1/admin/events/{id}/registrations` và `/api/v1/admin/events/{id}/registrations.csv`. Thêm query bên dưới vào URL rồi so sánh tổng kết quả của danh sách với số dòng dữ liệu CSV, bỏ dòng tiêu đề. Route CSV theo bộ lọc cần phiên bản D01 đã được triển khai.

| Query | `expected_count` |
| --- | ---: |
| `status=registered` | 24 |
| `status=pending` | 12 |
| `status=pending&stale_hours=48` | 6 khi mới tạo |
| `status=rejected` | 4 |
| `status=cancelled` | 4 |
| `status=revoked` | 4 |
| `status=registered&reconfirmation_status=confirmed` | 12 |
| `status=registered&reconfirmation_status=pending` | 8 |
| `status=registered&reconfirmation_status=not_requested` | 4 |
| `status=cancelled&reconfirmation_status=released` | 2 |
| `status=cancelled&reconfirmation_status=auto_released` | 2 |
| `status=registered&q=nguyen` | 10 |
| `status=pending&q=nguyen` | 5 |
| `status=registered&q=d01-attendee-001%40example.test` | 1 |

- Tổng 48 attendee với `registered_count = 24`. D01 có 2 câu hỏi intake đang hoạt động và 84 đáp án, gồm 12 trường hợp để trống câu tùy chọn.
- Kiểm tra Unicode, dấu phẩy, dấu ngoặc kép và tiền tố chống công thức cho `=1+1`, `+1+1` và `@SUM(1,2)` ở các ô văn bản. Lý do đăng ký có xuống dòng. Câu trả lời `short_text` dùng một dòng theo quy tắc nhập liệu.
- 6 hồ sơ pending mới được tạo với tuổi khoảng 6 giờ. Kết quả bộ lọc 48 giờ sẽ thay đổi sau khoảng 42 giờ. Báo cáo verify đánh dấu thay đổi này là drift.

## D02 · Lịch sử đăng ký của thành viên

- Mở [Nguyễn Minh Lịch](https://dev-page.awsfcaj.tech/admin/users/44303144-3032-4f00-a000-000000010065) với `d02-history@example.test`. Gọi `GET /api/v1/admin/users/{id}/registrations?page=1&page_size=20` trên phiên bản có D02. Trang 1 có 20 dòng, trang 2 có 6 dòng, tổng cộng 26 lượt trên 24 sự kiện.
- Đối chiếu 9 `registered`, 5 `pending`, 6 `rejected`, 3 `cancelled` và 3 `revoked`. Hai sự kiện có hai lượt cùng thành viên, lần lượt là `cancelled` → `registered` và `rejected` → `registered`.
- Lý do ứng tuyển lấy từ application, gồm lý do dài có dấu tiếng Việt và một trường hợp manual-add. Sự kiện lịch sử 24 có lượt legacy trước mốc migration, với lý do `null` và cờ có application là `false`. Dùng thứ tự thời gian trong kết quả API để đối chiếu lượt legacy với các lượt mới hơn.
- Mở [Nguyễn Chưa Đăng Ký](https://dev-page.awsfcaj.tech/admin/users/44303144-3032-4f00-a000-000000010066) với `d02-empty@example.test`. Lịch sử trả 0 lượt và UI hiển thị trạng thái trống.

## Chạy lại và xử lý lỗi

- Một lần apply thành công tạo toàn bộ fixture trong một giao dịch có khóa PostgreSQL. Các lần apply sau báo `existing`, giữ nguyên UUID, timestamp và các chỉnh sửa QA. Xem chi tiết `drift`, `mismatched`, `skipped` trong JSON để xác định bản ghi cần đối chiếu.
- `guard refused` cần kiểm tra đúng service `api`, image và cấu hình Dev hiệu lực. Khi không đọc được mốc migration, xem log triển khai migration trước khi thử lại.
- `collision` là khóa fixture trùng với bản ghi khác hoặc fixture đang dở dang. Apply dừng và rollback lần chạy hiện tại. So sánh loại bản ghi và UUID báo cáo rồi chuyển cho người phụ trách Dev. Task không có tùy chọn reset, cleanup hoặc force.
- Apply không tạo email, webhook, outbox hay job. Các sự kiện mẫu còn mở có ngày bắt đầu cách thời điểm seed ít nhất 120 ngày, ở ngoài cửa sổ nhắc lịch khi cài. RSVP định kỳ tắt cho các fixture, trạng thái RSVP được lưu theo ma trận kiểm thử. Verify không dịch lịch khi thời gian trôi qua.
