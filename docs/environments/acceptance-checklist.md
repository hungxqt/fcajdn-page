# Checklist Nghiệm thu & Danh mục Phê duyệt Hạ tầng

Tài liệu này phân tách rõ ràng giữa:
- **Phần A:** Các thay đổi đã hoàn thiện và xác minh trên repository.
- **Phần B:** Các thao tác trên VM thực tế (`100.74.1.52`), GitHub Settings và Cloudflare Dashboard đang **ngoài phạm vi được phê duyệt** — cần phê duyệt riêng trước khi thực hiện Giai đoạn 6 và Giai đoạn 7 thực địa.

---

## Phần A — Nghiệm thu Cấu hình Repository (Đã triển khai)

| # | Hạng mục | Tệp / Thay đổi | Trạng thái |
|---|---|---|---|
| A1 | Kiến trúc phân tách Compose không dùng `.env` | [deploy/docker-compose.prod.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.prod.yml) (`${VAR:?...}` fail-closed), standalone [deploy/docker-compose.dev.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.yml), [deploy/docker-compose.dev.secrets.example.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.secrets.example.yml) | Đã viết & kiểm tra `docker compose config` |
| A2 | Render secrets nguyên tử `0600` không `.env` | [deploy/ci/render-dev-secrets.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/render-dev-secrets.sh), [.gitignore](file:///C:/cmd-folder/fcajdn-page/.gitignore) | Đã viết (`bash -n` xác minh) |
| A3 | Tắt Google OAuth & dùng Mailpit trên Dev | [deploy/docker-compose.dev.yml](file:///C:/cmd-folder/fcajdn-page/deploy/docker-compose.dev.yml) (`GOOGLE_OAUTH_ENABLED="false"`, `ALLOW_INSECURE_LOCAL_TRANSPORT="true"`, `mailpit:1025`, `127.0.0.1:28025`) | Đã kiểm chứng qua `docker compose config --format json` |
| A4 | Công cụ cấp phát tài khoản Dev an toàn | [deploy/provision-dev-account.sh](file:///C:/cmd-folder/fcajdn-page/deploy/provision-dev-account.sh) | Không hardcode mật khẩu |
| A5 | Reusable CD workflow + tách Dev/Prod | [reusable-deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/reusable-deploy.yml), [deploy-dev.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/deploy-dev.yml), [deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/deploy.yml) | Đã viết đầy đủ |
| A6 | CI & cache parity cho nhánh `develop` | [ci.yaml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/ci.yaml), [cache-warm.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/cache-warm.yml), [ci-paths.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/ci-paths.sh), [test-ci-paths.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/test-ci-paths.sh) | Đã chạy `test-ci-paths.sh` pass |
| A7 | Tách build, tag (`dev-<sha12>` vs `<sha12>`) & cache scope (Cách B) | [reusable-deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/reusable-deploy.yml), [deploy-plan.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/deploy-plan.sh), [run-deploy.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/run-deploy.sh) | Cô lập tag/cache, `publish_latest` gắn `environment: production` |
| A8 | Khóa theo môi trường, dọn image theo namespace & fail-closed smoke URL | [run-deploy.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/run-deploy.sh) (`.deploy-state/.deploy.lock`, `dev-*` vs `<sha12>`, `DEPLOY_BASE_URL` bắt buộc trên Dev) | Đã cài đặt |
| A9 | Cập nhật scripts vận hành hỗ trợ không `.env` | [smoke.sh](file:///C:/cmd-folder/fcajdn-page/deploy/smoke.sh), [backup.sh](file:///C:/cmd-folder/fcajdn-page/deploy/backup.sh), [backup-app.sh](file:///C:/cmd-folder/fcajdn-page/deploy/backup-app.sh), [restore.sh](file:///C:/cmd-folder/fcajdn-page/deploy/restore.sh), [m5_gate.sh](file:///C:/cmd-folder/fcajdn-page/deploy/m5_gate.sh) | Đã kiểm tra `bash -n` |
| A10 | Cập nhật tài liệu vận hành tiếng Việt | [docs/CI_CD_PIPELINE.md](file:///C:/cmd-folder/fcajdn-page/docs/CI_CD_PIPELINE.md) & `docs/environments/*` | Hoàn chỉnh |

---

## Phần B — Kế hoạch Khởi tạo & Nghiệm thu Thực địa (Chờ phê duyệt riêng)

### B.1. Giai đoạn chuẩn bị trên GitHub & Cloudflare (Không chạm Production app)

- [ ] Tạo nhánh `develop` từ commit `main` đã tích hợp thay đổi Dev (và bật branch protection cho cả `develop` và `main` yêu cầu CI `ci.yaml`).
- [ ] Tạo GitHub Environment `dev` và khai báo đủ 11 secrets `DEV_*` (sinh ngẫu nhiên, hoàn toàn khác Production).
- [ ] Đảm bảo GitHub Environment `production` sẵn sàng (chỉ nhận deploy từ `main`).
- [ ] Trên Cloudflare Tunnel hiện có: thêm Public Hostname `dev-page.awsfcaj.tech` trỏ về `https://127.0.0.1:18443` (hoặc `http://127.0.0.1:18080` đồng nhất cấu hình hiện tại của `dn.awsfcaj.tech`), **không bật Cloudflare Access**, **không thay đổi rule của `dn.awsfcaj.tech`**.

### B.2. Giai đoạn 6 — Khởi tạo `/opt/fcajdn-page-dev` & Runner `dev` trên VM (`100.74.1.52`)

- [ ] Tạo user không đặc quyền `devci` + Docker Rootless (bật cgroup v2 delegation & `user-<DEV_UID>.slice`), cấp quyền `/opt/fcajdn-page-dev` riêng cho `devci` (`0750`, `.deploy-state` `0700`) mà không chia sẻ group hay quyền đọc sang `/opt/fcajdn-page`.
- [ ] Đăng ký self-hosted GitHub Actions runner nhãn `self-hosted, linux, dev` chạy dưới `devci` với systemd drop-in `DOCKER_HOST=unix:///run/user/<DEV_UID>/docker.sock`.
- [ ] Kiểm tra trước khi deploy Dev: Production stack `event-platform-prod` đang chạy bình thường (`docker ps`), các port `18080`, `18443`, `19443`, `28025` đang rỗi (`ss -tulpn`).
- [ ] Kích hoạt pipeline `Deploy Dev` lần đầu trên nhánh `develop`: kiểm tra build/pull image, Postgres init (`event_platform_dev`), MinIO bucket `event-platform-dev-slides`, migrations, smoke test + Mailpit và tạo `/opt/fcajdn-page-dev/.deploy-state/dev.json`.
- [ ] Tạo bộ tài khoản QA Dev bằng `deploy/provision-dev-account.sh` (không dùng tài khoản/hash Production).

### B.3. Giai đoạn 7 — Checklist Kiểm thử Thực địa sau khi bật Dev

#### Ứng dụng trên `https://dev-page.awsfcaj.tech`
- [ ] Đăng ký người dùng mới + xác minh email qua Mailpit (`127.0.0.1:28025`).
- [ ] Đăng nhập / đăng xuất / session cookie / phân quyền bằng tài khoản QA được cấp.
- [ ] Đặt lại mật khẩu (forgot/reset password) nhận email trên Mailpit.
- [ ] Luồng sự kiện đầy đủ: tạo & publish event, đăng ký diễn giả, đăng ký tham dự, duyệt/từ chối hồ sơ, sinh QR ticket, nhắc lịch (worker + scheduler), cập nhật SSE realtime, upload/download slide/banner/avatar qua MinIO (`https://dev-page.awsfcaj.tech/storage/event-platform-dev-slides/...`).
- [ ] Xác nhận Google OAuth bị vô hiệu trên Dev (không phụ thuộc callback OAuth).

#### Hạ tầng & Cô lập Dev / Production
- [ ] Restart & recreate toàn bộ container `event-platform-dev` -> dữ liệu PostgreSQL & MinIO Dev còn nguyên, `event-platform-prod` không bị gián đoạn (uptime không đổi).
- [ ] Kiểm tra tiêu thụ RAM/CPU thực tế (`docker stats --no-stream`) nằm gọn trong headroom còn trống của VM.
- [ ] Kiểm tra log rotation & disk usage (`docker system df`, `df -h`).
- [ ] Kiểm tra Production container logs, MinIO buckets, Nginx ports (`80/443/9443`), `.deploy-state/production.json` hoàn toàn không bị Dev chạm vào.

#### CI/CD & Backup/Restore
- [ ] PR vào `develop` chạy full `ci.yaml`; merge vào `develop` tự deploy Dev (`dev.json`) từ package `ghcr.io/hungxqt/fcajdn-page-dev`; tag `:latest` trên package Production (`ghcr.io/hungxqt/fcajdn-page`) không bị Dev chạm tới.
- [ ] Release PR `develop -> main` build & deploy Production `:<sha12>@sha256:...` từ commit `main` (cache scope `event-platform-prod`, `publish_latest` trong `environment: production`) mà không đọc chéo Dev state.
- [ ] Thử rollback độc lập trên Dev (`workflow_dispatch` với `ref=<sha_cũ>`) -> Production không bị ảnh hưởng.
- [ ] Kiểm tra cô lập runner `devci`: không truy cập được `/run/docker.sock`, `docker ps` chỉ thấy container Dev, memory cgroup khớp Compose limits.
- [ ] Chạy `deploy/backup.sh`, `deploy/backup-app.sh` và `deploy/restore.sh` (restore drill) trên Dev mà không có bất kỳ file `.env` nào.
