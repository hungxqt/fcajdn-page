# Hướng dẫn Backup và Restore (PostgreSQL & MinIO)

## 1. Kiến trúc Backup & Cô lập dữ liệu

Cả **Dev** (`event_platform_dev`, bucket `event-platform-dev-slides`) và **Production** (`event_platform`, bucket/S3 riêng) đều dùng chung bộ script đã nâng cấp để hỗ trợ **Compose trực tiếp không cần file `.env` bên ngoài** (`--compose-file`, `--project-directory`, `--project-name`, `--env-file ""`), đồng thời vẫn tương thích ngược hoàn toàn với tham số `--env-file` truyền thống:

| Script | Mục đích | Đầu ra |
|---|---|---|
| [deploy/backup.sh](file:///C:/cmd-folder/fcajdn-page/deploy/backup.sh) | Dump PostgreSQL định dạng custom (`pg_dump -Fc`), kiểm tra TOC, ghi `.sha256` & `public.backup_runs` | `deploy/backups/<db>_<ts>.dump` + `.sha256` |
| [deploy/backup-app.sh](file:///C:/cmd-folder/fcajdn-page/deploy/backup-app.sh) | Backup trọn gói: PostgreSQL (`db.dump` + tùy chọn `db.sql.gz`) **và** MinIO/S3 (`storage.tar.gz`), đóng gói tar.gz + `SHA256SUMS` | `deploy/backups/app-backup-<env>-<ts>.tar.gz` + `.sha256` |
| [deploy/restore.sh](file:///C:/cmd-folder/fcajdn-page/deploy/restore.sh) | Khôi phục dump `.dump` vào DB kiểm thử (`event_platform_restore`) hoặc DB đích, áp dụng lại `harden.sql`, `loco_queue`, chạy sweeps + kiểm tra toàn bộ invariant v1.3–v1.5 | DB đã restore + báo cáo invariant |

---

## 2. Lệnh Backup chuẩn cho từng môi trường

### 2.1. Backup Development (`/opt/fcajdn-page-dev`)

Không cần file `.env` — script tự đọc thông tin DB và MinIO từ `docker compose config --format json` kết hợp `docker-compose.dev.secrets.yml`:

```bash
cd /opt/fcajdn-page-dev

# Backup nhanh PostgreSQL Dev
bash deploy/backup.sh \
  --project-directory /opt/fcajdn-page-dev \
  --project-name event-platform-dev \
  --compose-file deploy/docker-compose.prod.yml,deploy/docker-compose.dev.yml,docker-compose.dev.secrets.yml \
  --env-file "" \
  --out-dir deploy/backups \
  --kind manual

# Backup đầy đủ PostgreSQL + MinIO bucket (event-platform-dev-slides)
bash deploy/backup-app.sh \
  --project-directory /opt/fcajdn-page-dev \
  --project-name event-platform-dev \
  --compose-file deploy/docker-compose.prod.yml,deploy/docker-compose.dev.yml,docker-compose.dev.secrets.yml \
  --env-file "" \
  --with-sql \
  --out-dir deploy/backups
```

### 2.2. Backup Production (`/opt/fcajdn-page`)

Khi Production dùng `docker-compose.local.yml` inline (không có `.env`):

```bash
cd /opt/fcajdn-page

# Backup nhanh PostgreSQL Production
bash deploy/backup.sh \
  --project-directory /opt/fcajdn-page \
  --project-name event-platform-prod \
  --compose-file docker-compose.local.yml \
  --env-file "" \
  --out-dir deploy/backups \
  --kind scheduled

# Backup đầy đủ PostgreSQL + Storage (MinIO hoặc S3 theo cấu hình Production)
bash deploy/backup-app.sh \
  --project-directory /opt/fcajdn-page \
  --project-name event-platform-prod \
  --compose-file docker-compose.local.yml \
  --env-file "" \
  --out-dir deploy/backups
```

*(Nếu Production dùng `deploy/docker-compose.prod.yml` kèm `--env-file`, chỉ cần truyền `--env-file deploy/.env.prod` như cũ.)*

---

## 3. Lệnh Restore & Restore Drill

### 3.1. Restore Drill an toàn sang database phụ (không ảnh hưởng DB sống)

Luôn kiểm tra restore vào database riêng (ví dụ `event_platform_dev_restore` hoặc `event_platform_restore`) trước khi cân nhắc cutover:

```bash
# Ví dụ diễn tập restore trên Dev
cd /opt/fcajdn-page-dev
bash deploy/restore.sh deploy/backups/event_platform_dev_YYYYMMDDTHHMMSSZ.dump \
  --project-directory /opt/fcajdn-page-dev \
  --project-name event-platform-dev \
  --compose-file deploy/docker-compose.prod.yml,deploy/docker-compose.dev.yml,docker-compose.dev.secrets.yml \
  --env-file "" \
  --target-db event_platform_dev_restore
```

`restore.sh` tự động thực hiện:
1. Kiểm tra TOC của file `.dump` (`TABLE public events`).
2. Tạo lại DB đích với owner `app_owner`, cấp quyền hạn chế cho `app_runtime` & `app_queue`.
3. Restore riêng schema `public` (bằng `app_owner`) và `loco_queue` (bằng `app_queue`).
4. Áp dụng `/opt/harden.sql`.
5. Chạy task `outbox_sweep`, `email_notification_sweep`, kiểm tra tất cả data-integrity invariants (`drift=0`, `active_dupes=0`, ...), và chạy `ops_report`.

Sau khi xác minh xong restore drill, xóa database tạm để giải phóng dung lượng:

```bash
docker compose -p event-platform-dev exec postgres psql -U db_admin -d postgres -c "DROP DATABASE IF EXISTS event_platform_dev_restore;"
```

### 3.2. Restore ghi đè Database chính (chỉ khi khắc phục sự cố)

1. Kiểm tra lại toàn vẹn archive: `sha256sum -c <backup>.sha256`.
2. Dừng các container ghi dữ liệu (`api`, `worker`, `scheduler`) của **đúng môi trường cần restore**.
3. Chạy `deploy/restore.sh` với `--target-db event_platform_dev` (trên Dev) hoặc `--target-db event_platform` (trên Prod) kèm cờ `--allow-overwrite-primary`.
4. Nếu khôi phục từ gói `app-backup-*.tar.gz` có `storage.tar.gz`, giải nén và `mc mirror` vào đúng bucket của môi trường đó (ví dụ `event-platform-dev-slides` trên Dev; **tuyệt đối kiểm tra kỹ alias & bucket name trước khi mirror**).
5. Triển khai lại image ứng dụng có version schema khớp với bản dump, xác nhận smoke test và state JSON.

---

## 4. Lịch backup khuyến nghị

- **Production:** giữ cron backup tối thiểu hằng ngày (hoặc trước mọi migration qua `maintenance=true`), lưu bản sao ngoài VM (S3/offsite) cho các bản `app-backup-production-*.tar.gz`. Thời gian lưu cục bộ mặc định 14 ngày (`BACKUP_RETENTION_DAYS`).
- **Dev:** backup trước khi diễn tập migration lớn hoặc trước khi reset dữ liệu QA; dùng `--retention-days 7` để tiết kiệm disk (VM còn ~63 GB).
