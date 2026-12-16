# Hướng dẫn Môi trường Development (`https://dev-page.awsfcaj.tech`)

## 1. Cấu trúc file trên repository & trên VM

Trên repository:
- [deploy/docker-compose.prod.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.prod.yml): File Compose dành cho Production (giữ nguyên kiểm tra biến bắt buộc `${VAR:?...}` fail-closed; không ghép chung với Dev).
- [deploy/docker-compose.dev.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.yml): File Compose đứng **độc lập hoàn toàn** cho Dev (không merge `docker-compose.prod.yml`, không dùng `!reset`/`!override`, chỉ ghép cùng `docker-compose.dev.secrets.yml`):
  - `name: event-platform-dev`
  - Bao gồm đầy đủ `mailpit`, `minio`, `minio-init`, `minio-proxy`, `postgres`, `proxy-certs`, `proxy`, `db-grants`, `migrate`, `doctor`, `api`, `worker`, `scheduler`
  - Image ứng dụng chuẩn hóa theo `ghcr.io/hungxqt/fcajdn-page-dev` gắn digest SHA256 (`dev-<sha12>@sha256:...`)
  - Giới hạn RAM từng container (`512m` cho `api`/`postgres`, `256m` cho `worker`/`minio`, `128m` cho `scheduler`/`proxy`/`mailpit`, `64m` cho `minio-proxy`) thực thi trong cgroup v2 slice của user `devci`
  - Tách tag infra image (`DEV_INFRA_TAG:-dev`) tránh nhầm lẫn với tag `:1`
  - Cấu hình `HOST=https://dev-page.awsfcaj.tech`, `FRONTEND_URL=https://dev-page.awsfcaj.tech`, `GOOGLE_OAUTH_ENABLED="false"`, `ALLOW_INSECURE_LOCAL_TRANSPORT="true"`, `MAILER_HOST=mailpit`, `MAILER_PORT=1025`, `MAILER_TLS=none`, `STORAGE_BUCKET=event-platform-dev-slides`
- [deploy/docker-compose.dev.secrets.example.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.secrets.example.yml): Mẫu cấu trúc file secrets override (không chứa giá trị thật).
- [deploy/provision-dev-account.sh](file:///C:/cmd-folder/fcajdn-page/deploy/provision-dev-account.sh): Công cụ CLI tạo tài khoản kiểm thử nội bộ (không có mật khẩu cố định trong repo).

Trên VM (`/opt/fcajdn-page-dev`, thuộc sở hữu riêng user `devci` chạy Docker Rootless):

```text
/opt/fcajdn-page-dev/
├── docker-compose.dev.secrets.yml   # Quyền 0600, render tự động bởi CD từ GitHub Environment `dev` secrets
├── .deploy-state/                   # Quyền 0700 (chỉ devci đọc/ghi)
│   ├── dev.json                     # Quyền 0600, trạng thái bản triển khai Dev hiện tại
│   └── .deploy.lock                 # Khóa flock riêng của Dev (0600)
└── deploy/
    ├── docker-compose.dev.yml
    ├── docker-compose.dev.secrets.example.yml
    ├── nginx/
    ├── postgres/
    ├── backups/
    ├── artifacts/m5/
    └── (smoke.sh, backup.sh, backup-app.sh, restore.sh, m5_gate.sh, provision-dev-account.sh)
```

---

## 2. Cơ chế không phụ thuộc `.env` bên ngoài

File `docker-compose.dev.secrets.yml` được [deploy/ci/render-dev-secrets.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/render-dev-secrets.sh) tạo tự động trên VM với `umask 077` (chỉ user vận hành đọc được):

- Ghi trực tiếp toàn bộ credentials vào các khối YAML anchors (`x-dev-app-secrets`, `x-dev-runtime-db-secrets`, `x-dev-owner-db-secrets`) và `services.{postgres,minio,minio-init,db-grants}.environment`.
- Không tạo `.env`, `.env.dev`, hay dùng `env_file:`.
- Lệnh chuẩn thao tác thủ công trên `/opt/fcajdn-page-dev` (chạy dưới user `devci` với `DOCKER_HOST=unix:///run/user/$(id -u devci)/docker.sock`):

```bash
cd /opt/fcajdn-page-dev
docker compose \
  -f deploy/docker-compose.dev.yml \
  -f docker-compose.dev.secrets.yml \
  ps
```

---

## 3. Đăng nhập Dev & Cấp phát tài khoản (Không dùng Google OAuth)

Trên Dev:
- `GOOGLE_OAUTH_ENABLED="false"` và các biến `GOOGLE_OAUTH_CLIENT_ID` / `GOOGLE_OAUTH_CLIENT_SECRET` / `GOOGLE_OAUTH_REDIRECT_URI` để rỗng. Nút đăng nhập Google được tắt sạch ở tầng cấu hình ứng dụng mà không sửa business logic xác thực dùng chung.
- Không sao chép user hay password hash từ Production sang Dev.
- Không đặt mật khẩu quản trị mặc định hay tài khoản seed công khai trong Git.

### Tạo tài khoản Dev bằng script `deploy/provision-dev-account.sh`

Khi vận hành trên VM `/opt/fcajdn-page-dev`, quản trị viên tạo tài khoản mới (ví dụ `admin`, `attendee`, `speaker`) bằng mật khẩu nhập tương tác (hoặc đọc từ `DEV_ACCOUNT_PASSWORD` tạm trong shell):

```bash
cd /opt/fcajdn-page-dev
bash deploy/provision-dev-account.sh \
  --email qa-admin@dev-page.awsfcaj.tech \
  --name "QA Admin Dev" \
  --role admin \
  --base-url https://dev-page.awsfcaj.tech \
  --connect-to dev-page.awsfcaj.tech:443:127.0.0.1:18443 \
  --mailpit-url http://127.0.0.1:28025 \
  --compose-files deploy/docker-compose.dev.yml,docker-compose.dev.secrets.yml
```

Script thực hiện quy trình chuẩn của ứng dụng:
1. Lấy CSRF token (`GET /api/v1/auth/csrf`).
2. Đăng ký tài khoản (`POST /api/v1/auth/register`).
3. Lấy token xác minh từ inbox **Mailpit** (`http://127.0.0.1:28025/api/v1/messages`) và gọi `POST /api/v1/auth/verify-email`.
4. Nếu truyền `--role admin`, chạy `docker compose ... exec -T api ./event_platform-cli task create_admin email:<email>` để nâng quyền quản trị trên DB Dev.

---

## 4. Kiểm tra Email (Mailpit) & Storage (MinIO)

### Mailpit

- **SMTP nội bộ**: `api`/`worker` gửi về `mailpit:1025` (`MAILER_HOST=mailpit`, `MAILER_PORT=1025`, `MAILER_TLS=none`, được cho phép trên Dev nhờ `ALLOW_INSECURE_LOCAL_TRANSPORT="true"` và `HOST=https://dev-page.awsfcaj.tech`).
- **Truy cập UI an toàn**: Mailpit chỉ bind `127.0.0.1:28025`. Quản trị viên mở qua SSH port forwarding từ máy cá nhân:

```bash
ssh -N -L 28025:127.0.0.1:28025 <user>@100.74.1.52
# Sau đó mở trình duyệt tại http://localhost:28025
```

### MinIO (`event-platform-dev-slides`)

- `minio-init` tự động tạo bucket `event-platform-dev-slides`, policy chỉ đọc các prefix công khai (`public/*`, `events/*/slides/*`, `events/*/banners/*`, `avatars/*`), giữ private cho `submissions/*`, `backups/*`.
- `STORAGE_ENDPOINT` trỏ `https://dev-page.awsfcaj.tech`; qua Nginx `proxy` trên `127.0.0.1:18443` / `19443`, đường dẫn public `/storage/event-platform-dev-slides/...` và presigned URL hoạt động tương thích ngược hoàn toàn với Production.

---

## 5. Phụ thuộc hạ tầng ngoài phạm vi code (Chờ phê duyệt riêng)

Các hạng mục sau **chưa được thực thi** theo nguyên tắc giữ nguyên hạ tầng hiện có và bảo vệ Production:

1. **Cloudflare Tunnel & DNS**: cần thêm Public Hostname `dev-page.awsfcaj.tech` trong Cloudflare Zero Trust Dashboard trỏ về service `https://127.0.0.1:18443` (hoặc `http://127.0.0.1:18080` tùy chế độ origin TLS hiện hành của `dn.awsfcaj.tech`), bật `noTLSVerify` tương tự Production nếu dùng chứng chỉ self-signed của `proxy-certs`.
2. **Self-hosted GitHub Actions Runner (`dev`)**: chạy dưới user không đặc quyền `devci` kèm **Docker Rootless** (`DOCKER_HOST=unix:///run/user/<DEV_UID>/docker.sock`) và giới hạn tài nguyên cgroup slice (`MemoryHigh=2560M`, `MemoryMax=3G`, `CPUQuota=200%`), không thuộc `sudo`/`docker`/`adm` và không có quyền đọc `/opt/fcajdn-page` hay `/run/docker.sock` của Production.
3. **GitHub Environment `dev` Secrets**: nhập 11 giá trị `DEV_*` trong mục [Env Vars Reference](file:///C:/cmd-folder/fcajdn-page/docs/environments/env-vars-reference.md).
