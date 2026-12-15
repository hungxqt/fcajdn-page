# Hướng dẫn Deployment, Rollback, Runner Management & Troubleshooting

## 1. Quy trình Deployment chuẩn & Host-Level Locking

Cả Dev (`deploy-dev.yml`) và Production (`deploy.yml`) đều sử dụng [reusable-deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/reusable-deploy.yml) và [run-deploy.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/run-deploy.sh):

1. **GitHub Concurrency riêng từng môi trường**: `deploy-dev` và `deploy-production` đều đặt `cancel-in-progress: false` để không cắt ngang một bản triển khai đang migration.
2. **Host-level Lock (`flock`)**: trước khi `docker pull` cho tới khi hoàn tất cleanup image, `run-deploy.sh` giữ khóa độc quyền tại `/tmp/fcajdn-docker-deploy.lock` (timeout mặc định `900s`). Nếu Dev và Production cùng chạy một lúc trên VM, job đến sau sẽ chờ tuần tự an toàn, không tranh chấp Docker daemon hoặc `docker rmi`.
3. **Bảo vệ Image chéo môi trường**: khi dọn dẹp image cũ, script thu thập danh sách ID cần giữ từ:
   - Toàn bộ container đang tồn tại (`docker ps -a` ở cả `event-platform-prod` và `event-platform-dev`)
   - `image_ref`, `previous_image_ref`, `retained_images` trong state hiện tại
   - `image_ref`, `previous_image_ref`, `retained_images` trong **peer state file** của môi trường kia
   - Tối thiểu 3 tag app gần nhất (`KEEP_IMAGES >= 3`).

---

## 2. Quy trình Rollback

### 2.1. Rollback Application Image (khi không vướng migration breaking)

Thực hiện độc lập hoàn toàn giữa Dev và Production qua GitHub Actions UI (**workflow_dispatch** trên workflow tương ứng):

1. Kiểm tra `commit_sha` hợp lệ trước đó trong:
   - Dev: `/opt/fcajdn-page-dev/.deploy-state/dev.json` (`previous_image_ref` hoặc lịch sử Actions)
   - Production: `/opt/fcajdn-page/.deploy-state/production.json`
2. Chạy **Run workflow**:
   - Dev: chọn branch `develop` trên workflow **Deploy Dev**, điền `ref=<commit_sha_cũ>`.
   - Production: chọn branch `main` trên workflow **Deploy**, điền `ref=<commit_sha_cũ>`.
3. Cơ chế an toàn tự động của `deploy-plan.sh` & `run-deploy.sh`:
   - Đặt `is_rollback=true` và `publish_latest=false` (không ghi đè `:latest` của Production bằng bản rollback).
   - Quét các migration đã apply trong `public.seaql_migrations` nhưng chưa có ở commit mục tiêu:
     - Nếu là migration chỉ thêm bảng/cột an toàn (`additive`), hệ thống cảnh báo schema giữ forward-only và tiếp tục rollout image cũ.
     - **Nếu vướng migration breaking** (`m20261301_*` .. `m20261122_*`), `run-deploy.sh` **chặn ngay từ đầu** (`Rollback blocked`) vì việc hạ phiên bản image không thể tự đảo ngược cấu trúc database.

### 2.2. Rollback khi đã chạy Migration không tương thích ngược

> **Cảnh báo:** Đổi tag image về bản cũ **không** làm database quay ngược schema. Phải khôi phục database từ bản pre-migration backup trước khi đưa container bản cũ lên.

1. Xác định bản dump trước khi nâng cấp trong `deploy/backups/pre-migrate-*.dump` (hoặc bản backup gần nhất theo [backup-and-restore-guide.md](file:///C:/cmd-folder/fcajdn-page/docs/environments/backup-and-restore-guide.md)).
2. Kiểm tra chéo SHA-256 (`sha256sum -c <file>.dump.sha256`).
3. Dừng ứng dụng của **đúng môi trường gặp sự cố** (`api`, `worker`, `scheduler`), **không dừng môi trường còn lại**:
   ```bash
   # Ví dụ trên Dev:
   cd /opt/fcajdn-page-dev
   docker compose -f deploy/docker-compose.prod.yml -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml \
     stop -t 45 api worker scheduler
   ```
4. Thực hiện restore có kiểm chứng vào DB đích (xem hướng dẫn chi tiết ở mục 3 của `backup-and-restore-guide.md`).
5. Sau khi restore DB khớp với schema của commit cũ, chạy lại workflow **Deploy** / **Deploy Dev** với `ref=<commit_sha_cũ>` và `force=true`.
6. Kiểm tra lại `.deploy-state/<env>.json` đã cập nhật `commit_sha`, `image_digest`, `smoke_passed: true`.

---

## 3. Quản lý Self-Hosted Runners (`dev` & `production`)

Trên VM `100.74.1.52`, hai runner cần tách thư mục cài đặt và nhãn (labels) rõ ràng:

| Thuộc tính | Runner Production | Runner Dev |
|---|---|---|
| Labels bắt buộc | `self-hosted`, `linux`, `production` | `self-hosted`, `linux`, `dev` |
| Group / quyền Docker | Có quyền Docker socket (`docker` group) | Có quyền Docker socket (`docker` group) |
| Thư mục deploy sở hữu | `/opt/fcajdn-page` | `/opt/fcajdn-page-dev` |
| Quyền đọc chéo release manifest | Cần quyền đọc `/opt/fcajdn-page-dev/.deploy-state` (mode `0750`/`0640` theo group chung) | Cần quyền đọc `/opt/fcajdn-page/.deploy-state/production.json` (bảo vệ image cleanup) |
| Khóa host-level | Ghi & flock trên `/tmp/fcajdn-docker-deploy.lock` | Ghi & flock trên `/tmp/fcajdn-docker-deploy.lock` |

### Lệnh kiểm tra nhanh trên VM (chỉ đọc)

```bash
# Xem danh sách systemd services của GitHub Actions runners
systemctl list-units 'actions.runner*' --all

# Xem log live của runner cụ thể
sudo journalctl -u actions.runner.<org>-<repo>.<runner-name>.service -n 100 --no-pager

# Kiểm tra các container và Compose projects đang chạy
docker ps --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}'
docker compose ls
```

---

## 4. Troubleshooting (Xử lý sự cố thường gặp)

### Lỗi: `Timed out waiting for host deployment lock /tmp/fcajdn-docker-deploy.lock`
- **Nguyên nhân:** Môi trường kia đang thực hiện build infra/migrate kéo dài quá 15 phút, hoặc một tiến trình bị treo giữ FD lock.
- **Kiểm tra:** `lsof /tmp/fcajdn-docker-deploy.lock` hoặc `fuser /tmp/fcajdn-docker-deploy.lock`, đối chiếu GitHub Actions đang chạy trên cả `Deploy` và `Deploy Dev`.

### Lỗi: `Incomplete GitHub Environment 'dev' secrets` hoặc `docker-compose.dev.secrets.yml does not exist`
- **Nguyên nhân:** Chưa khai báo đủ 11 secrets `DEV_*` trong GitHub Environment `dev`.
- **Khắc phục:** Kiểm tra lại tên chính xác từng secret trong [env-vars-reference.md](file:///C:/cmd-folder/fcajdn-page/docs/environments/env-vars-reference.md).

### Lỗi: `FAILED CLOSED: non-backward-compatible migration(s) pending`
- **Nguyên nhân:** Có migration breaking nhưng workflow được trigger bằng `push` thường (`maintenance=false`).
- **Khắc phục:** Chạy lại qua **Actions -> workflow_dispatch** với `maintenance=true`.

### Lỗi: Production không promote digest từ Dev mà build lại từ đầu
- **Kiểm tra:**
  1. Commit trên `main` có khác nội dung file `is_deployable()` nào so với bản đã deploy Dev không (ví dụ chỉnh sửa `frontend/src/*`, `src/*`, `config/production.yaml` hay `Dockerfile`)? Kiểm tra `deploy/ci/deploy-paths.sh --tree-hash HEAD`.
  2. File `/opt/fcajdn-page-dev/.deploy-state/releases/<deployable_hash>.json` có tồn tại, có `smoke_passed: true`, và runner `production` có quyền đọc (`0640`/`0750` qua group dùng chung) hay không?

### Lỗi: Dev gửi email nhưng không thấy trong Mailpit
- Kiểm tra `docker compose ... logs -n 50 worker mailpit`.
- Xác nhận từ `docker compose ... config`: `MAILER_HOST=mailpit`, `MAILER_PORT=1025`, `MAILER_TLS=none`, `ALLOW_INSECURE_LOCAL_TRANSPORT=true`.
- Mở SSH tunnel tới `127.0.0.1:28025` để xem Mailpit UI.
