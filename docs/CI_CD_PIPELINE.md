# Kiến trúc CI/CD và Vận hành Hai Môi trường (Dev & Production)

Tài liệu này mô tả pipeline CI/CD thực tế của repository `hungxqt/fcajdn-page` sau khi bổ sung môi trường **Development** song song với **Production** trên cùng VM (`100.74.1.52`).

---

## 1. Tổng quan kiến trúc & Luồng phân phối

| Thành phần | Development (`dev`) | Production (`production`) |
|---|---|---|
| Domain công khai | `https://dev-page.awsfcaj.tech` | `https://dn.awsfcaj.tech` |
| Nhánh Git triển khai | `develop` | `main` |
| GitHub Environment | `dev` | `production` |
| Runner labels | `["self-hosted", "linux", "dev"]` | `["self-hosted", "linux", "production"]` |
| Concurrency group | `deploy-dev` (`cancel-in-progress: false`) | `deploy-production` (`cancel-in-progress: false`) |
| Compose project | `event-platform-dev` | `event-platform-prod` |
| Thư mục triển khai | `/opt/fcajdn-page-dev` | `/opt/fcajdn-page` |
| Compose files | `deploy/docker-compose.prod.yml,deploy/docker-compose.dev.yml,docker-compose.dev.secrets.yml` | `docker-compose.local.yml` (hoặc cấu hình `PROD_DEPLOY_COMPOSE_FILES`) |
| External `.env` / `env_file` | **Không sử dụng** | **Không sử dụng** |
| Deployment state | `/opt/fcajdn-page-dev/.deploy-state/dev.json` | `/opt/fcajdn-page/.deploy-state/production.json` |
| Release manifest (promotion) | `/opt/fcajdn-page-dev/.deploy-state/releases/<deployable_hash>.json` | Tự đọc manifest của Dev khi promote |
| Cập nhật Docker `:latest` | **Không bao giờ** (`publish_latest: false`) | **Chỉ sau khi deploy & smoke test thành công** |

### Sơ đồ tổng thể Git Workflow & CI/CD

```mermaid
flowchart LR
    F["Nhánh feature/*"] -->|"Pull Request + CI (.github/workflows/ci.yaml)"| D["Nhánh develop"]
    D -->|"Push / workflow_dispatch (.github/workflows/deploy-dev.yml)"| DEV_PLAN["Plan (runner: dev)"]
    DEV_PLAN -->|"deploy=true"| DEV_BUILD["Build & Push :<sha12> + tree-hash label (ubuntu-latest)"]
    DEV_BUILD --> DEV_DEPLOY["Deploy Dev (runner: dev + flock lock + smoke + Mailpit)"]
    DEV_DEPLOY --> MANIFEST[("Release Manifest .deploy-state/releases/<tree_hash>.json")]

    D -->|"Release PR + Full CI"| M["Nhánh main"]
    M -->|"Push / workflow_dispatch (.github/workflows/deploy.yml)"| PROD_PLAN["Plan (runner: production)"]
    MANIFEST -.->|"Tái sử dụng digest nếu deployable_hash khớp & smoke_passed=true"| PROD_PLAN
    PROD_PLAN -->|"deploy=true"| PROD_BUILD["Promote digest hoặc Build (ubuntu-latest)"]
    PROD_BUILD --> PROD_DEPLOY["Deploy Prod (runner: production + flock lock + smoke)"]
    PROD_DEPLOY -->|"Chỉ khi deploy=success"| LATEST["Publish :latest tag (ubuntu-latest)"]
```

---

## 2. Cấu trúc GitHub Actions Workflows

```text
.github/workflows/
├── ci.yaml               # CI cho mọi Pull Request (bao gồm PR vào develop và main)
├── cache-warm.yml        # Làm ấm Rust/Buildx/Cargo cache trên push [main, develop] và cron hàng tuần
├── cache-cleanup.yml     # Dọn GitHub Actions cache khi PR đóng
├── reusable-deploy.yml   # Workflow dùng chung: plan -> build/promote -> deploy -> publish_latest
├── deploy-dev.yml        # Caller cho môi trường Development (branch develop)
└── deploy.yml            # Caller cho môi trường Production (branch main)
```

### 2.1. Continuous Integration (`.github/workflows/ci.yaml`)

- Chỉ kích hoạt trên `pull_request` (cả PR nhắm vào `develop` và `main`). Không chạy lại trên push trực tiếp đã merge, đồng thời **không bao giờ chạy mã nguồn PR trên self-hosted runner**.
- Sử dụng [deploy/ci/ci-paths.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/ci-paths.sh) (`deploy/ci/test-ci-paths.sh`) để phân loại thay đổi:
  - PR vào `develop` và `main` cùng chạy đầy đủ: Rust fmt/clippy/deny/audit, `test-requests`, `test-mod-rest`, `test-lib-e2e`, `frontend` lint/test/build, `container-security` (Trivy), và `e2e-browser` (Playwright).
  - PR vào nhánh phụ ngoài `main`/`develop` chạy `unit-tests` nhanh.
  - Thay đổi chỉ liên quan tài liệu (`docs/*`, `*.md`) hoặc workflow CD (`deploy-dev.yml`, `reusable-deploy.yml`, `cache-cleanup.yml`) bỏ qua các job build nặng một cách an toàn.

### 2.2. Reusable CD Workflow (`.github/workflows/reusable-deploy.yml`)

Chia làm 4 job tách bạch đặc quyền:

1. **`plan` (self-hosted runner theo nhãn môi trường)**
   - Thực thi [deploy/ci/deploy-plan.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/deploy-plan.sh).
   - Kiểm tra commit mục tiêu thuộc nhánh `target_branch` (`origin/develop` hoặc `origin/main`).
   - Đọc trạng thái triển khai trước đó từ `state_file` (hoặc khôi phục từ label `org.opencontainers.image.revision` trên container `api` đang chạy).
   - Tính `deployable_hash` (SHA-256 quyết định trên toàn bộ tập file ảnh hưởng runtime Docker image qua `deploy/ci/deploy-paths.sh --tree-hash <sha>`).
   - Quy tắc bỏ qua an toàn: nếu không có file runtime (`src/*`, `migration/*`, `frontend/src/*`, `Dockerfile`, `config/production.yaml`, ...) thay đổi và `force=false`, pipeline dừng ở `plan`.
   - Phát hiện rollback (commit mục tiêu là tổ tiên của commit đang chạy hoặc không phải hậu duệ khi chạy `workflow_dispatch`), đánh dấu `is_rollback=true` và khóa `publish_latest=false`.
   - Kiểm tra thay đổi `deploy/nginx` (`update_nginx`) và `deploy/postgres` (`update_postgres`).
   - Trên Production (`enable_promote=true`, không rollback): tự động kiểm tra `promote_digest` (tham số truyền tay) hoặc đọc release manifest của Dev tại `/opt/fcajdn-page-dev/.deploy-state/releases/<deployable_hash>.json` (chỉ chấp nhận nếu `deployable_hash` khớp và `smoke_passed == true`).

2. **`build` (GitHub-hosted `ubuntu-latest`)**
   - Chỉ job này (và `publish_latest`) giữ secret push Docker Hub (`DOCKERHUB_USERNAME`, `DOCKERHUB_TOKEN`).
   - **Nếu có `promote_digest` hợp lệ**: pull image `@sha256:...` trên `ubuntu-latest`, đối chiếu label `dev.fcajdn.deployable-hash` (hoặc `org.opencontainers.image.revision` với image cũ), sau đó gắn thêm tag `${DOCKERHUB_REPOSITORY}:<sha12>` bằng `docker buildx imagetools create` mà **không biên dịch lại Rust/Frontend**.
   - **Nếu không có `promote_digest`**: kiểm tra `tqhung0105/fcajdn-page:<sha12>` trên Docker Hub; nếu chưa có thì build với Buildx, gắn nhãn:
     - `org.opencontainers.image.revision=<sha40>`
     - `org.opencontainers.image.source=<repo_url>`
     - `dev.fcajdn.deployable-hash=<sha256_tree_hash>`
   - Chỉ đẩy tag `<sha12>`; **chưa cập nhật `:latest` ở bước này**.

3. **`deploy` (self-hosted runner với GitHub Environment `dev` hoặc `production`)**
   - Thực thi [deploy/ci/run-deploy.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/run-deploy.sh).
   - Chỉ nhận `DOCKERHUB_PULL_*` (tùy chọn read-only) và `DEV_*` (chỉ khi chạy trên Environment `dev`); **tuyệt đối không truyền push token `DOCKERHUB_TOKEN` xuống self-hosted runner**.
   - Chi tiết bên trong `run-deploy.sh`:
     1. Nếu là `dev`: đồng bộ các file `deploy/` cần thiết sang `/opt/fcajdn-page-dev/deploy` và sinh `/opt/fcajdn-page-dev/docker-compose.dev.secrets.yml` (quyền `0600`) qua [deploy/ci/render-dev-secrets.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/render-dev-secrets.sh).
     2. Chiếm khóa host-level Docker deployment bằng `flock` trên `/tmp/fcajdn-docker-deploy.lock` để Dev và Production không pull/build/recreate/cleanup chồng chéo trên cùng Docker daemon.
     3. Pull `tqhung0105/fcajdn-page@<digest>`, xác minh `RepoDigests` + label revision/tree-hash, kiểm tra `docker compose config --format json` khớp 100% digest trên `migrate`, `doctor`, `api`, `worker`, `scheduler`.
     4. Đảm bảo hạ tầng phụ trợ (`postgres`, `minio` + `minio-init`, `mailpit` trên Dev) sẵn sàng mà không khởi động lại khi đang khỏe; dựng lại `proxy_img` trước khi chạy idempotent `proxy-certs` trên mọi lần deploy (nếu chứng chỉ vừa gia hạn, `PROXY_CERTS_REGENERATED=true` sẽ ép tái tạo các proxy sau khi rollover app).
     5. Kiểm tra pending non-backward-compatible migration (fail-closed trừ khi `maintenance=true`), kiểm tra rollback incompatible migration, chạy M5 gate nếu cần.
     6. Backup & Drain: nếu `maintenance=true`, dừng app clean -> đợi `0` kết nối DB `app_runtime`/`app_queue`. Khi `public.events` tồn tại và (`maintenance=true` hoặc `BACKUP_BEFORE_DEPLOY` khác `false`, mặc định trên Prod là `true`), backup `pg_dump -Fc` + kiểm tra TOC + ghi bảng `public.backup_runs`.
     7. Chạy `migrate` -> khởi tạo schema `loco_queue` nếu DB mới -> `db-grants` + `harden.sql` -> `doctor`.
     8. Rollout `worker`, `scheduler`, `api`, reload/tái tạo `proxy` / `minio-proxy` (tái tạo khi `UPDATE_NGINX=true`, chứng chỉ vừa gia hạn, hoặc proxy chưa chạy).
     9. Kiểm tra `/_readiness` nội bộ (`api` + `proxy`) và chạy [deploy/smoke.sh](file:///C:/cmd-folder/fcajdn-page/deploy/smoke.sh) (trên Dev có kiểm tra Mailpit qua `http://127.0.0.1:28025`, Production để `off`).
     10. Ghi state file (`.deploy-state/dev.json` hoặc `.deploy-state/production.json`) và release manifest (`.deploy-state/releases/<deployable_hash>.json`).
     11. Dọn Docker image cũ có **bảo vệ chéo hai môi trường**: đọc container đang tồn tại trên toàn daemon + `image_ref` / `previous_image_ref` / `retained_images` từ **cả state file của môi trường hiện tại lẫn peer state file** (`peer_state_file`), đồng thời luôn giữ tối thiểu 3 bản gần nhất và không bao giờ động tới Docker volumes.

4. **`publish_latest` (`ubuntu-latest`, sau khi `deploy` thành công)**
   - Chỉ chạy khi `inputs.publish_latest == true`, `needs.plan.outputs.publish_latest == 'true'` (forward deploy không rollback trên `main`), và `needs.deploy.result == 'success'`.
   - Gắn `tqhung0105/fcajdn-page:latest` trỏ vào `@sha256:<digest>` vừa vượt qua smoke test Production.

---

## 3. cơ chế Build Once, Deploy Many

Khi squash merge hoặc rebase merge PR từ `develop` vào `main`, SHA commit trên `main` khác với SHA trên `develop`. Để tránh rebuild không cần thiết và đảm bảo chạy đúng artifact đã kiểm thử trên Dev:

1. `deploy-paths.sh --tree-hash <sha>` tính hash SHA-256 trên toàn bộ danh sách file `is_deployable` (nội dung blob/mode/path, độc lập với commit metadata hay message).
2. Khi Dev deploy và smoke test thành công, Dev lưu `.deploy-state/releases/<deployable_hash>.json` (chứa `image_digest`, `source_commit_sha`, `smoke_passed: true`, không chứa secrets).
3. Khi `main` chạy `plan`, `deploy-plan.sh` tự đối chiếu `deployable_hash` của commit `main` với `/opt/fcajdn-page-dev/.deploy-state/releases/<deployable_hash>.json`. Nếu khớp hoàn toàn và Dev chạy bằng cùng `DOCKER_BUILD` inputs (`src/`, `frontend/`, `Dockerfile`, `config/production.yaml`, ...), Production sẽ promote chính xác `@sha256:...` đó.
4. Người vận hành cũng có thể chỉ định thủ công qua input `promote_digest` trên `workflow_dispatch` của [deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/deploy.yml) — pipeline vẫn đối chiếu lại hash/revision an toàn trước khi promote.

---

## 4. Bộ tài liệu vận hành chi tiết

Các tài liệu chuyên sâu được tổ chức trong thư mục [docs/environments/](file:///C:/cmd-folder/fcajdn-page/docs/environments/README.md):

- [Tổng quan kiến trúc & sơ đồ hệ thống](file:///C:/cmd-folder/fcajdn-page/docs/environments/README.md)
- [Hướng dẫn môi trường Development (`dev-page.awsfcaj.tech`)](file:///C:/cmd-folder/fcajdn-page/docs/environments/development-guide.md)
- [Hướng dẫn triển khai Production (`dn.awsfcaj.tech`)](file:///C:/cmd-folder/fcajdn-page/docs/environments/production-guide.md)
- [Hướng dẫn Deployment, Rollback, Runner Management & Troubleshooting](file:///C:/cmd-folder/fcajdn-page/docs/environments/deployment-and-rollback-guide.md)
- [Hướng dẫn Backup & Restore (PostgreSQL + MinIO)](file:///C:/cmd-folder/fcajdn-page/docs/environments/backup-and-restore-guide.md)
- [Tham chiếu Biến môi trường & GitHub Secrets/Variables](file:///C:/cmd-folder/fcajdn-page/docs/environments/env-vars-reference.md)
- [Checklist nghiệm thu & danh mục phê duyệt hạ tầng VM/Cloudflare](file:///C:/cmd-folder/fcajdn-page/docs/environments/acceptance-checklist.md)
