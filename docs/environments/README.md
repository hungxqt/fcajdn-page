# Kiến trúc Hai Môi trường Development & Production (`fcajdn-page`)

## 1. Mục tiêu và nguyên tắc cô lập

Hệ thống vận hành **Production** (`https://dn.awsfcaj.tech`) và **Development** (`https://dev-page.awsfcaj.tech`) cùng runner **CI/Build** (`fcajdn-ci`) trên VM `100.74.1.52` (Ubuntu 24.04.5 LTS; cấu hình mục tiêu khi chạy chung CI: **4 vCPU, 16 GiB RAM, 4 GiB swap**, khuyến nghị nâng đĩa từ **78 GB** lên **120–150 GB**; xem chi tiết tại [ci-runner-guide.md](ci-runner-guide.md)) thông qua **ba Unix user và Docker daemon tách biệt hoàn toàn**:

- **Production:** Compose project `event-platform-prod` tại `/opt/fcajdn-page`
- **Development:** Compose project `event-platform-dev` tại `/opt/fcajdn-page-dev`
- **CI & Build (`fcajdn-ci`):** user `gh-ci` + Docker Rootless riêng, chỉ chạy CI/cache/build/publish image, không giữ Dev/Prod runtime secrets và không truy cập `/opt/fcajdn-page*`

Cả hai môi trường chia sẻ cùng `Dockerfile`, `LOCO_ENV=production`, Tailscale và Cloudflare Tunnel hiện tại trên host, nhưng **tuyệt đối tách rời cả ở tầng Docker daemon lẫn OS user**:

1. **Tách user & Docker daemon**: Production chạy với runner `fcajdn-production` và Docker rootful hệ thống; Development chạy dưới user `devci` kèm **Docker Rootless** riêng (`user-<DEV_UID>.slice`); CI/Build chạy dưới user `gh-ci` kèm **Docker Rootless** riêng (`user-<CI_UID>.slice`).
2. **Thư mục vận hành & file cấu hình**: `/opt/fcajdn-page/` (Production) vs `/opt/fcajdn-page-dev/` (chế độ `0750`, thuộc riêng `devci`, chứa `.deploy-state/` mode `0700`).
3. **Docker Compose project & bridge network**: file [deploy/docker-compose.dev.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.yml) đứng độc lập (`name: event-platform-dev`) tách khỏi [deploy/docker-compose.prod.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.prod.yml) (`name: event-platform-prod`, giữ nguyên kiểm tra biến bắt buộc `${VAR:?...}`).
4. **Dữ liệu PostgreSQL & MinIO**: database, volume Postgres (`pg_data`), volume MinIO (`minio_data`), thông tin đăng nhập DB và khóa S3/MinIO độc lập hoàn toàn.
5. **Cấu hình inline Docker Compose — không dùng `.env`**: toàn bộ biến môi trường và secrets được khai báo trong thuộc tính `environment` của Compose (trên Dev gồm [deploy/docker-compose.dev.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.yml) kết hợp cùng file `docker-compose.dev.secrets.yml` quyền `0600` chỉ nằm trên VM).
6. **Xác thực Dev không dùng Google OAuth**: `GOOGLE_OAUTH_ENABLED="false"` trên Dev; đăng nhập qua tài khoản nội bộ được cấp riêng.
7. **Email cô lập**: Dev định tuyến SMTP về **Mailpit** (`mailpit:1025`, Web UI chỉ mở loopback `127.0.0.1:28025`), không gửi email thật; Production giữ **Brevo**.
8. **Port mapping không xung đột**: chỉ bind các port Dev trên `127.0.0.1` ở dải `18080/18443/19443/28025` để không chạm `80/443/9443` của Production.

---

## 2. Architecture Diagram

```mermaid
flowchart TB
    Internet["Người dùng / Nhóm kiểm thử"] --> CF["Cloudflare Edge + Cloudflare Tunnel (hạ tầng hiện có)"]

    subgraph VM["Host VM 100.74.1.52 (Ubuntu 24.04.5 LTS - Tách rời Docker Engine)"]
        CF -->|"dn.awsfcaj.tech -> 127.0.0.1:443 / 80"| PROD_PROXY
        CF -->|"dev-page.awsfcaj.tech -> 127.0.0.1:18443"| DEV_PROXY

        subgraph PROD["Production: Rootful Docker Daemon + /opt/fcajdn-page"]
            PROD_PROXY["proxy (80, 443)"] --> PROD_API["api"]
            PROD_MPXY["minio-proxy (9443)"] --> PROD_MINIO["minio (tùy provider s3/minio)"]
            PROD_API --> PROD_PG[("postgres prod volume")]
            PROD_WRK["worker"] --> PROD_PG
            PROD_WRK -->|"SMTP TLS (Brevo)"| BREVO["Brevo SMTP"]
            PROD_SCH["scheduler"] --> PROD_PG
            PROD_STATE[".deploy-state/production.json (0600)"]
        end

        subgraph DEV["Development: User devci + Docker Rootless (cgroup slice) + /opt/fcajdn-page-dev"]
            DEV_PROXY["proxy (127.0.0.1:18080, 127.0.0.1:18443)"] --> DEV_API["api (512M)"]
            DEV_MPXY["minio-proxy (127.0.0.1:19443)"] --> DEV_MINIO["minio (256M, bucket: event-platform-dev-slides)"]
            DEV_API --> DEV_PG[("postgres dev volume event_platform_dev")]
            DEV_API --> DEV_MINIO
            DEV_WRK["worker (256M)"] --> DEV_PG
            DEV_WRK --> DEV_MINIO
            DEV_WRK -->|"SMTP nội bộ port 1025"| DEV_MAILPIT["mailpit (128M, UI: 127.0.0.1:28025)"]
            DEV_SCH["scheduler (128M)"] --> DEV_PG
            DEV_STATE[".deploy-state/dev.json (0600)"]
        end
    end
```

---

## 3. Port Mapping

| Dịch vụ / Cổng | Production (`event-platform-prod`) | Development (`event-platform-dev`) | Phạm vi bind trên host |
|---|---:|---:|---|
| Nginx HTTP | `80` (theo cấu hình Prod) | `18080` | Dev chỉ bind `127.0.0.1:18080:80` |
| Nginx HTTPS | `443` (theo cấu hình Prod) | `18443` | Dev chỉ bind `127.0.0.1:18443:443` |
| MinIO Reverse Proxy HTTPS | `9443` | `19443` | Dev chỉ bind `127.0.0.1:19443:9443` |
| Mailpit Web UI | Không bật | `28025` | Dev chỉ bind `127.0.0.1:28025:8025` |
| Mailpit SMTP | Không bật | Chỉ nội bộ Compose network (`mailpit:1025`) | Không expose ra host |
| PostgreSQL (`5432`) | Chỉ nội bộ Compose network | Chỉ nội bộ Compose network | Không expose ra host |

---

## 4. Giới hạn tài nguyên Dev trên VM hiện có

Với VM còn ~4.8 GiB RAM trống:

| Service | Container memory limit (Dev) | Ghi chú |
|---|---:|---|
| `api` | `512m` | Rust binary `event_platform-cli`, SSE + HTTP API |
| `worker` | `256m` | Queue jobs (`loco_queue`) & email worker |
| `scheduler` | `128m` | Cron tasks (nhắc lịch, dọn dữ liệu, sweeps) |
| `postgres` | `512m` | Shared buffers 128MB, tối đa 150 connections |
| `minio` | `256m` | S3-compatible object storage cho dev |
| `proxy` | `128m` | Nginx reverse proxy + rate limiting |
| `minio-proxy` | `64m` | Nginx TLS proxy cho public/presigned object URL |
| `mailpit` | `128m` | SMTP sink + web UI kiểm tra email nội bộ |
| **Tổng giới hạn tối đa Dev** | **1,984 MiB (~1.94 GiB)** | Chưa tính burst từ one-shot containers (`migrate`, `doctor`) — an toàn trong ngưỡng ~4.8 GiB trống của VM |

---

## 5. Chỉ mục tài liệu

| Tài liệu | Nội dung chính |
|---|---|
| [docs/CI_CD_PIPELINE.md](file:///C:/cmd-folder/fcajdn-page/docs/CI_CD_PIPELINE.md) | Kiến trúc CI/CD tổng thể, `ci.yaml`, `reusable-deploy.yml`, tách tag/cache & cô lập môi trường |
| [development-guide.md](file:///C:/cmd-folder/fcajdn-page/docs/environments/development-guide.md) | Cấu hình & vận hành Dev stack (Docker Rootless `devci`), Mailpit, MinIO, cấp phát tài khoản không có OAuth |
| [production-guide.md](file:///C:/cmd-folder/fcajdn-page/docs/environments/production-guide.md) | Vận hành Production, nâng cấp có bảo vệ, quy trình release qua `develop -> main` |
| [deployment-and-rollback-guide.md](deployment-and-rollback-guide.md) | Quy trình deploy, rollback app + DB, quản lý runner & xử lý sự cố |
| [ci-runner-guide.md](ci-runner-guide.md) | Cài đặt, cô lập cgroup/rootless Docker, quản lý cache/dung lượng, tách VM và rollback runner `fcajdn-ci` |
| [backup-and-restore-guide.md](backup-and-restore-guide.md) | Chiến lược sao lưu & khôi phục Postgres + MinIO không cần `.env` |
| [env-vars-reference.md](file:///C:/cmd-folder/fcajdn-page/docs/environments/env-vars-reference.md) | Ma trận đầy đủ biến môi trường, secrets & GitHub variables |
| [acceptance-checklist.md](file:///C:/cmd-folder/fcajdn-page/docs/environments/acceptance-checklist.md) | Checklist nghiệm thu & danh sách đầu việc hạ tầng chờ phê duyệt |
