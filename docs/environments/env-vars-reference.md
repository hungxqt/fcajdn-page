# Tham chiếu Biến Môi trường & GitHub Secrets / Variables

Tài liệu này tổng hợp các biến thực tế được đọc bởi [config/production.yaml](file:///C:/cmd-folder/fcajdn-page/config/production.yaml), [deploy/docker-compose.prod.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.prod.yml), [deploy/docker-compose.dev.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.yml), [deploy/docker-compose.dev.secrets.example.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.secrets.example.yml) và [reusable-deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/reusable-deploy.yml).

> **Lưu ý quan trọng:** Ứng dụng sử dụng cơ chế session cookie HttpOnly opaque lưu trong DB cùng `CSRF_SECRET`, `UNSUBSCRIBE_TOKEN_SECRET`, `MFA_ENCRYPTION_KEY`. Ứng dụng **không sử dụng `JWT_SECRET`** và **không sử dụng file `.env` / `.env.dev` / `.env.prod` hay `env_file:`**.

---

## 1. Biến cấu hình Ứng dụng & Hạ tầng (Docker Compose `environment`)

### 1.1. Nhóm biến Application (`x-dev-app-env` / `x-app-env`)

| Biến | Dev (`dev-page.awsfcaj.tech`) | Production (`dn.awsfcaj.tech`) | Nguồn khai báo |
|---|---|---|---|
| `LOCO_ENV` | `production` | `production` | `Dockerfile` & `docker-compose.prod.yml` |
| `BINDING` / `PORT` | `0.0.0.0` / `5150` (`api`) | `0.0.0.0` / `5150` (`api`) | `docker-compose.prod.yml` / `docker-compose.dev.yml` |
| `HOST` | `https://dev-page.awsfcaj.tech` | `https://dn.awsfcaj.tech` | `docker-compose.dev.yml` / Prod Compose |
| `FRONTEND_URL` | `https://dev-page.awsfcaj.tech` | `https://dn.awsfcaj.tech` | `docker-compose.dev.yml` / Prod Compose |
| `ALLOW_INSECURE_LOCAL_TRANSPORT` | `"true"` (chỉ cho Mailpit nội bộ) | `"false"` | `docker-compose.dev.yml` / Prod Compose |
| `BACKUP_FRESHNESS_REQUIRED` | `"false"` | `"true"` (khi kiểm tra backup heartbeat) | `docker-compose.dev.yml` / Prod Compose |
| `CHATOPS_ENABLED` / `CHATOPS_ENCRYPTION_KEY` | `"false"` / `""` | Tùy cấu hình Production | `docker-compose.dev.yml` / Prod Compose |
| `CORS_ENABLED` / `CORS_ALLOW_ORIGINS` | `"false"` / `""` | `"false"` / `""` | `docker-compose.dev.yml` / Prod Compose |
| `INK_THEME_ENABLED` | Không đặt (mặc định `true` trong `config/*.yaml`) | `${INK_THEME_ENABLED:-true}` | `config/*.yaml` (`settings.theme.ink_theme_enabled`) / Prod Compose `x-app-env`. Chỉ là giá trị khởi tạo của công tắc "Ink theme" trên `/admin/settings` (ADR-056) |
| `COMMUNITY_LEADERBOARD_ENABLED` | Không đặt (mặc định `true` ở development/test, `false` ở production) | `${COMMUNITY_LEADERBOARD_ENABLED:-false}` | `config/*.yaml` (`settings.contributions.leaderboard_public_enabled`) / Prod Compose `x-app-env`. Chỉ là giá trị khởi tạo của công tắc "Community leaderboard" trên `/admin/settings` (ADR-056; runbook `docs/runbooks/community-leaderboard-rollout.md`) |
| `DATABASE_URL` | `postgres://app_runtime:<pw>@postgres:5432/event_platform_dev?sslmode=require` (hoặc `app_owner` cho `migrate`/`doctor`) | `...@postgres:5432/event_platform?sslmode=require` | `docker-compose.dev.secrets.yml` (`0600`) / Prod Compose |
| `QUEUE_URL` | `postgres://app_queue:<pw>@postgres:5432/event_platform_dev?sslmode=require` | `...@postgres:5432/event_platform?sslmode=require` | `docker-compose.dev.secrets.yml` (`0600`) / Prod Compose |
| `DB_MAX_CONNECTIONS` | `api: 10`, `worker: 5`, `scheduler: 2` | Theo cấu hình Prod | `docker-compose.dev.yml` / Prod Compose |
| `QUEUE_MAX_CONNECTIONS` / `QUEUE_NUM_WORKERS` | `api/scheduler: 2`, `worker: 3` / `1` worker | Theo cấu hình Prod | `docker-compose.dev.yml` / Prod Compose |
| `CSRF_SECRET` | Secret ngẫu nhiên >= 32 bytes | Secret Production riêng | `DEV_CSRF_SECRET` -> `docker-compose.dev.secrets.yml` |
| `UNSUBSCRIBE_TOKEN_SECRET` | Secret ngẫu nhiên >= 32 bytes | Secret Production riêng | `DEV_UNSUBSCRIBE_TOKEN_SECRET` -> `docker-compose.dev.secrets.yml` |
| `MFA_ENCRYPTION_KEY` | Chuỗi Base64 hợp lệ decode ra đúng 32 bytes (`openssl rand -base64 32`) | Secret Production riêng | `DEV_MFA_ENCRYPTION_KEY` -> `docker-compose.dev.secrets.yml` |
| `SSL_CERT_FILE` / `SSL_CERT_DIR` | `/etc/ssl/certs/ca-certificates.crt` / `/etc/ssl/proxy-certs` | Cùng chuẩn Prod | `docker-compose.prod.yml` / `docker-compose.dev.yml` |

### 1.2. Nhóm biến Mailer & Google OAuth

| Biến | Dev (`Mailpit` / tắt OAuth) | Production (`Brevo` / bật OAuth) |
|---|---|---|
| `MAILER_HOST` | `mailpit` | `smtp-relay.brevo.com` |
| `MAILER_PORT` | `"1025"` | `"587"` |
| `MAILER_TLS` | `none` | `starttls` |
| `MAILER_USER` / `MAILER_PASSWORD` | `dev` / `dev` (Mailpit `MP_SMTP_AUTH_ACCEPT_ANY=1`) | Credential Brevo Production |
| `MAIL_FROM` | `"FCAJ Da Nang Dev <no-reply@dev-page.awsfcaj.tech>"` | Địa chỉ gửi Production |
| `MAIL_DOMAIN` | `dev-page.awsfcaj.tech` | `dn.awsfcaj.tech` |
| `MAIL_WEBHOOK_ENABLED` / `MAIL_WEBHOOK_SECRET` | `"false"` / `""` | Cấu hình Brevo webhook Prod |
| `GOOGLE_OAUTH_ENABLED` | `"false"` | `"true"` |
| `GOOGLE_OAUTH_CLIENT_ID` | `""` | Client ID Production |
| `GOOGLE_OAUTH_CLIENT_SECRET` | `""` | Client Secret Production |
| `GOOGLE_OAUTH_REDIRECT_URI` | `""` | Callback URI Production |
| `GOOGLE_OAUTH_STATE_ENCRYPTION_KEY` | `""` | Key mã hóa state OAuth Production |

### 1.3. Nhóm biến Storage (MinIO), Postgres & Nginx Proxy

| Biến | Dev | Production |
|---|---|---|
| `STORAGE_BUCKET` | `event-platform-dev-slides` | `event-platform-slides` (hoặc S3 Prod) |
| `STORAGE_REGION` | `us-east-1` | `us-east-1` / region Prod |
| `STORAGE_ENDPOINT` | `https://dev-page.awsfcaj.tech` | `https://dn.awsfcaj.tech` |
| `STORAGE_PUBLIC_ORIGIN` | `https://dev-page.awsfcaj.tech` | `https://dn.awsfcaj.tech` |
| `STORAGE_MISSING_OBJECT_AS_404` | `"true"` | `"true"` |
| `STORAGE_ACCESS_KEY_ID` / `STORAGE_SECRET_ACCESS_KEY` | Service account riêng từ `DEV_STORAGE_*` | Credential Production riêng |
| `MINIO_ROOT_USER` / `MINIO_ROOT_PASSWORD` | Root riêng từ `DEV_MINIO_ROOT_*` | Credential Production riêng |
| `POSTGRES_USER` / `POSTGRES_DB` | `db_admin` / `event_platform_dev` | `db_admin` / `event_platform` |
| `POSTGRES_PASSWORD` / `APP_*_PASSWORD` | Secret riêng từ `DEV_*` trong `docker-compose.dev.secrets.yml` | Secret Production riêng |
| `PGHOST` / `PGPORT` / `PGUSER` / `PGDATABASE` / `PGSSLMODE` | `postgres` / `5432` / `app_owner` / `event_platform_dev` / `require` (`db-grants`) | `postgres` / `5432` / `app_owner` / `event_platform` / `require` |
| `PROXY_ROLE` / `PROXY_HTTPS_PORT` | `app` / `"443"` | `app` / `"443"` |
| `PROXY_MINIO_PATH_BUCKET` / `PROXY_MINIO_SERVER_NAME` | `event-platform-dev-slides` / `""` | `event-platform-slides` / theo Compose Prod |
| `PROXY_TLS_SAN` | `DNS:dev-page.awsfcaj.tech,DNS:localhost,DNS:minio-proxy,IP:127.0.0.1` | SAN Production |
| `PROXY_TLS_DAYS` / `PROXY_TLS_RENEW_BEFORE_DAYS` | `30` / `7` | `30` / `7` (tái sinh khi còn <= 7 ngày) |
| `PROXY_REAL_IP_FROM` / `PROXY_REAL_IP_HEADER` | `""` / `CF-Connecting-IP` | Cấu hình tin cậy IP proxy tunnel (xem `docs/runbooks/cloudflare-tunnel.md`) |
| `DEV_INFRA_TAG` | `dev` (tách image `event-platform-postgres:dev`, `event-platform-proxy:dev`) | Không dùng (`:1`) |

---

## 2. GitHub Secrets & Variables

### 2.1. GitHub Container Registry (`ghcr.io`) & Permissions (Không cần static registry secret)

- Workflow sử dụng `secrets.GITHUB_TOKEN` (ngắn hạn, tự cấp phát theo từng run) thay vì static username/token dài hạn:
  - Job `build` & `publish_latest` (`fcajdn-ci`, không gắn GitHub Environment): `packages: write`.
  - Job `deploy` (`fcajdn-dev` / `fcajdn-production`): `packages: read` — tuyệt đối **không** có quyền push lên registry.
- Tùy chọn override khi dùng registry khác hoặc mirror nội bộ: `REGISTRY_PULL_USERNAME`, `REGISTRY_PULL_TOKEN` (secrets), `DEV_IMAGE_REPOSITORY` / `DEV_CONTAINER_REGISTRY`, `PROD_IMAGE_REPOSITORY` / `PROD_CONTAINER_REGISTRY` (variables).

### 2.2. GitHub Environment `dev` Secrets (11 biến bắt buộc)

- `DEV_POSTGRES_PASSWORD`
- `DEV_APP_OWNER_PASSWORD`
- `DEV_APP_RUNTIME_PASSWORD`
- `DEV_APP_QUEUE_PASSWORD`
- `DEV_CSRF_SECRET` (khác Production, tối thiểu 32 ký tự ngẫu nhiên)
- `DEV_UNSUBSCRIBE_TOKEN_SECRET` (khác Production, tối thiểu 32 ký tự ngẫu nhiên)
- `DEV_MFA_ENCRYPTION_KEY` (chuỗi Base64 hợp lệ decode ra đúng 32 bytes, ví dụ sinh bằng `openssl rand -base64 32`)
- `DEV_MINIO_ROOT_USER` (tối thiểu 3 ký tự)
- `DEV_MINIO_ROOT_PASSWORD` (tối thiểu 8 ký tự)
- `DEV_STORAGE_ACCESS_KEY_ID`
- `DEV_STORAGE_SECRET_ACCESS_KEY`

### 2.3. GitHub Repository Variables (Tất cả đều có giá trị mặc định an toàn)

| Variable | Mặc định khi không thiết lập | Mục đích |
|---|---|---|
| `CI_RUNNER_MODE` | `self-hosted` (hiện đang đặt **`github-hosted`** trên repo) | Chuyển qua lại giữa `fcajdn-ci` (`self-hosted`) và `ubuntu-latest` (`github-hosted`) cho CI, cache và CD `build`/`publish_*` (`plan`/`deploy` giữ nguyên self-hosted môi trường) |
| `DEV_DEPLOY_DIR` | `/opt/fcajdn-page-dev` | Thư mục triển khai Dev trên VM |
| `DEV_DEPLOY_BASE_URL` | `https://dev-page.awsfcaj.tech` | URL `Origin`/proxy để `smoke.sh` kiểm tra Dev (kèm `--connect-to` về `127.0.0.1:18443`) |
| `DEV_SMOKE_CURL_OPTS` | `-k --connect-to dev-page.awsfcaj.tech:443:127.0.0.1:18443` | Tham số `curl` giúp kiểm tra HTTPS cục bộ giữ nguyên `Origin` hợp lệ cho CSRF |
| `DEV_SMOKE_MAILPIT_URL` | `http://127.0.0.1:28025` | Bật smoke test đăng ký & xác minh email qua Mailpit (`off` để tắt) |
| `DEV_SMOKE_RUN_STORAGE_PROBE` | `0` | Đặt `1` để chạy `submission_file_cleanup` probe sau deploy Dev |
| `DEV_DEPLOY_KEEP_IMAGES` | `3` | Số bản image giữ lại tối thiểu |
| `PROD_DEPLOY_DIR` / `DEPLOY_DIR` | `/opt/fcajdn-page` | Thư mục triển khai Production trên VM |
| `PROD_DEPLOY_COMPOSE_FILES` / `DEPLOY_COMPOSE_FILE` | `docker-compose.local.yml` | File Compose Production |
| `PROD_DEPLOY_STATE_FILE` / `DEPLOY_STATE_FILE` | `.deploy-state/production.json` | Đường dẫn state Production |
| `PROD_DEPLOY_KEEP_IMAGES` / `DEPLOY_KEEP_IMAGES` | `3` | Số bản image app tối thiểu giữ lại (tối thiểu 3) |
