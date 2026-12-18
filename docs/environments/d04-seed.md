# D04 · Dữ liệu QA so khớp người tham dự trên Dev

Task `seed_d04` tạo hai event `completed` và 32 tài khoản giả thuộc `@example.test`. Tất cả có role `user`, không có password và tắt public profile. Tài khoản điều phối ở trạng thái `suspended`. Dùng tài khoản QA global admin được cấp riêng theo [hướng dẫn Dev](development-guide.md).

## Điều kiện và giới hạn

- Triển khai image có task và chạy xong migration trên Dev. Chỉ service `api` của Dev Compose có marker `ENABLE_D04_DEV_SEED=true`. Deploy không tự chạy task.
- Cả `HOST` và `FRONTEND_URL` hiệu lực phải khớp `https://dev-page.awsfcaj.tech`. Guard kiểm tra `current_database() = 'event_platform_dev'` trong transaction của task. Dev cũng dùng `LOCO_ENV=production`.
- Task dùng UUID, email và ticket code riêng cho D04. Có thể chạy độc lập với [D01/D02](d01-d02-seed.md). Task không gửi email hay tạo notification.
- Dry-run mặc định và verify chỉ đọc. Apply yêu cầu đủ hai tham số `dry_run:false confirm:dev-page`. Transaction giữ advisory lock để hai phiên apply đồng thời không tạo trùng.
- Dữ liệu đã cài được giữ nguyên khi chạy lại. Task không xóa, sửa hoặc tự bổ sung row bị thiếu trong bộ đã cài. Nếu cần giữ kết quả kiểm thử ban đầu, tránh chỉnh sửa hai event này.

## Chạy thủ công

Đăng nhập bằng user `devci`, dùng Docker Rootless và hai file Compose Dev đang vận hành. Kiểm tra service và xem trước.

```bash
cd /opt/fcajdn-page-dev
export DOCKER_HOST="unix:///run/user/$(id -u)/docker.sock"
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml ps
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml exec -T api \
  ./event_platform-cli task seed_d04 dry_run:true
```

Xác nhận `guard`, `event_a`, `event_b` và `mode`. Trên Dev chưa cài D04, báo cáo dự kiến có `missing=261`, `existing=0`, `created=0`, `drift=[]`, `complete=false`. Nếu `complete=true`, chuyển thẳng sang verify. Dừng khi thấy collision, drift hoặc chỉ có một phần dữ liệu.

Khi cần cài lần đầu, chạy apply sau khi kiểm tra target và báo cáo.

```bash
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml exec -T api \
  ./event_platform-cli task seed_d04 dry_run:false confirm:dev-page
```

Lần đầu tạo 261 row trong một transaction. Verify và các lần apply tiếp theo phải cho `complete=true`, `created=0`, `existing=261`, `missing=0`, `drift=[]` và `observed` khớp `expected`.

```bash
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml exec -T api \
  ./event_platform-cli task seed_d04 verify_only:true
docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml exec -T api \
  ./event_platform-cli task check_registration_counters
```

Lệnh kiểm tra counter xét toàn DB. Có thể lưu baseline trước apply để nhận diện sai lệch có sẵn.

## Kiểm thử D04

Sau khi API và UI D04 đã triển khai, mở [Compare events](https://dev-page.awsfcaj.tech/admin/analytics/compare). Tìm theo `D04 QA` và chọn đúng thứ tự.

| Event | Tên | UUID |
| --- | --- | --- |
| A | [D04 QA] Workshop A | `44303400-0000-4000-a000-000000020001` |
| B | [D04 QA] Workshop B | `44303400-0000-4000-a000-000000020002` |

| Basis | Tổng A | Tổng B | Both events | Only A | Only B | Both trang 2 với 20 dòng/trang |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `registered` (mặc định) | 27 | 26 | 23 | 4 | 3 | 3 |
| `checked_in` | 26 | 24 | 21 | 5 | 3 | 1 |

Trang Compare events mặc định chọn Registered khi URL thiếu `basis` hoặc giá trị không hợp lệ. API dùng `registered` khi bỏ tham số `basis`. Chọn Checked in để đặt `basis=checked_in` trên URL.

Dùng [API mặc định](https://dev-page.awsfcaj.tech/api/v1/admin/attendee-overlap?event_a=44303400-0000-4000-a000-000000020001&event_b=44303400-0000-4000-a000-000000020002) để đối chiếu. Thử đổi `basis`, `segment` (`both`, `a_only`, `b_only`), `page` và `page_size`. Đảo A/B phải giữ nguyên Both và hoán đổi hai nhóm Only.

- Hai user Nguyễn Minh An có link profile khác nhau. Một người hủy rồi đăng ký lại ở A, người kia RSVP pending nhưng đã check-in. Cả hai xuất hiện đúng một lần trong Both.
- Lê Hà Linh đăng ký cả hai và chỉ check-in A. Trần Đăng Ký RSVP confirmed cả hai nhưng không check-in. Cả hai có mặt trong Both khi chọn Registered.
- Phạm Ánh Dương 23 hủy B và Phạm Ánh Dương 27 bị thu hồi suất A. Họ lần lượt ở Only A và Only B.
- Đỗ Diễn Giả là speaker có check-in cả hai. Hai lượt này nằm trong tổng 52 check-in của fixture và bị loại khỏi cả hai chế độ D04.
- Kiểm tra email được mask, ví dụ `d***@example.test`.

## Xử lý lỗi

- `guard refused` — kiểm tra marker, origin, kết nối DB và tham số CLI. Không đổi cấu hình production để vượt guard.
- Collision hoặc lỗi database — transaction cài mới sẽ rollback. Kiểm tra UUID và trạng thái fixture trước khi thử lại.
- Verify trả mã lỗi khi thiếu dữ liệu, có chỉnh sửa hoặc lệch kết quả. Lưu báo cáo và trao đổi với người quản lý Dev trước khi xử lý dữ liệu QA.
