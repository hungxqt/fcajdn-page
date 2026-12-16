# Kiến trúc CI/CD và Vận hành Hai Môi trường (Dev & Production)

Tài liệu này mô tả pipeline CI/CD thực tế của repository `hungxqt/fcajdn-page` với mô hình **ba self-hosted runner** (`fcajdn-ci`, `fcajdn-dev`, `fcajdn-production`) vận hành tách biệt hai môi trường **Development** và **Production**.

---

## 1. Tổng quan kiến trúc & Luồng phân phối

| Thành phần | CI / Build (`ci`) | Development (`dev`) | Production (`production`) |
|---|---|---|---|
| Domain công khai | — | `https://dev-page.awsfcaj.tech` | `https://dn.awsfcaj.tech` |
| Nhánh Git | PR (`ci.yaml`), `main`/`develop` (`cache-warm`) | `develop` | `main` |
| GitHub Environment | **Không gắn** | `dev` (chỉ job `deploy`) | `production` (chỉ job `deploy`) |
| Runner labels | `["self-hosted", "linux", "ci"]` (PR ngoài/Dependabot -> `ubuntu-latest`) | `["self-hosted", "linux", "dev"]` | `["self-hosted", "linux", "production"]` |
| Concurrency group | Theo PR/workflow (`ci.yaml`, `cache-warm.yml`, `cache-cleanup.yml`) | `deploy-dev` (`cancel-in-progress: false`) | `deploy-production` (`cancel-in-progress: false`) |
| Compose project / Thư mục | Không truy cập `/opt/fcajdn-page*` | `event-platform-dev` (`/opt/fcajdn-page-dev`) | `event-platform-prod` (`/opt/fcajdn-page`) |
| Compose files | — | `deploy/docker-compose.dev.yml,docker-compose.dev.secrets.yml` (standalone Dev) | `docker-compose.local.yml` (hoặc cấu hình `PROD_DEPLOY_COMPOSE_FILES`) |
| External `.env` / `env_file` | — | **Không sử dụng** | **Không sử dụng** |
| Deployment state | — | `/opt/fcajdn-page-dev/.deploy-state/dev.json` (`0600`) | `/opt/fcajdn-page/.deploy-state/production.json` (`0600`) |
| Image tag & Buildx cache | CI scan `scope=event-platform-ci` | `:dev-<sha12>@sha256:...` (`scope=event-platform-dev`), tag `:dev-verified-<hash16>` sau smoke | `:<sha12>@sha256:...` (`scope=event-platform-prod`), promote từ `:dev-verified-*` hoặc build |
| Cập nhật Docker `:latest` | **Không bao giờ** | **Không bao giờ** (`publish_latest: false`) | **Chỉ sau khi deploy & smoke test thành công** |

### Sơ đồ tổng thể Git Workflow & CI/CD

```mermaid
flowchart LR
    F["Nhánh feature/*"] -->|"PR nội bộ -> fcajdn-ci (fork/dependabot -> ubuntu-latest)"| D["Nhánh develop"]
    D -->|"Push / workflow_dispatch (.github/workflows/deploy-dev.yml)"| DEV_PLAN["Plan (runner: dev)"]
    DEV_PLAN -->|"deploy=true"| DEV_BUILD["Build & Push :dev-<sha12>@sha256 (runner: ci, cache: dev)"]
    DEV_BUILD --> DEV_DEPLOY["Deploy Dev (runner: dev / Docker rootless + env flock + smoke + Mailpit)"]
    DEV_DEPLOY -->|"smoke pass"| DEV_VERIFIED["publish_verified (runner: ci) -> :dev-verified-<hash16>"]

    D -->|"Release PR + Full CI"| M["Nhánh main"]
    M -->|"Push / workflow_dispatch (.github/workflows/deploy.yml)"| PROD_PLAN["Plan (runner: production)"]
    DEV_VERIFIED -.->|"Promote digest nếu deployable_hash khớp"| PROD_BUILD
    PROD_PLAN -->|"deploy=true"| PROD_BUILD["Promote digest hoặc Build :<sha12>@sha256 (runner: ci)"]
    PROD_BUILD --> PROD_DEPLOY["Deploy Prod (runner: production + env flock + smoke)"]
    PROD_DEPLOY -->|"Chỉ khi forward deploy=success"| LATEST["Publish :latest tag (runner: ci)"]
```

---

## 2. Cấu trúc GitHub Actions Workflows

```text
.github/workflows/
├── ci.yaml               # CI cho mọi Pull Request (bao gồm PR vào develop và main)
├── cache-warm.yml        # Làm ấm Rust/Buildx/Cargo cache trên push [main, develop] và cron hàng tuần
├── cache-cleanup.yml     # Dọn GitHub Actions cache khi PR đóng
├── reusable-deploy.yml   # Workflow dùng chung: plan -> build -> deploy -> publish_latest
├── deploy-dev.yml        # Caller cho môi trường Development (branch develop)
└── deploy.yml            # Caller cho môi trường Production (branch main)
```

### 2.1. Continuous Integration (`.github/workflows/ci.yaml`)

- Chỉ kích hoạt trên `pull_request` (cả PR nhắm vào `develop` và `main`). Không chạy lại trên push trực tiếp đã merge.
- Định tuyến runner theo độ tin cậy và flag `vars.CI_RUNNER_MODE` *(hiện tại repository đang đặt `CI_RUNNER_MODE=github-hosted` nên CI, cache và `build`/`publish_*` chạy tạm trên `ubuntu-latest`, trong khi `plan` và `deploy` vẫn giữ nguyên trên `fcajdn-dev` / `fcajdn-production`)*:
  - Khi `vars.CI_RUNNER_MODE` khác `github-hosted` (mặc định YAML `self-hosted`), PR nội bộ cùng repository (`head.repo.full_name == github.repository` và không phải `dependabot[bot]`) chạy trên **`fcajdn-ci`** (`["self-hosted", "linux", "ci"]` — user `gh-ci` + rootless Docker riêng, `CARGO_BUILD_JOBS="2"`, kiểm tra dung lượng đĩa trước khi build/test).
  - PR từ fork ngoài, `dependabot[bot]`, hoặc khi đặt `CI_RUNNER_MODE=github-hosted` chạy trên **`ubuntu-latest`**, tuyệt đối không thực thi mã PR không tin cậy trên VM Production/Dev.
- Sử dụng [deploy/ci/ci-paths.sh](../deploy/ci/ci-paths.sh) (`deploy/ci/test-ci-paths.sh`) để phân loại thay đổi:
  - PR vào `develop` và `main` cùng chạy đầy đủ: Rust fmt/clippy/deny/audit, `test-requests`, `test-mod-rest`, `test-lib-e2e`, `frontend` lint/test/build, `container-security` (Trivy), và `e2e-browser` (Playwright).
  - PR vào nhánh phụ ngoài `main`/`develop` chạy `unit-tests` nhanh.
  - Thay đổi chỉ liên quan tài liệu (`docs/*`, `*.md`) hoặc workflow CD (`deploy-dev.yml`, `reusable-deploy.yml`, `cache-cleanup.yml`) bỏ qua các job build nặng một cách an toàn.

### 2.2. Reusable CD Workflow (`.github/workflows/reusable-deploy.yml`)

Chia làm 5 job tách bạch đặc quyền (chi tiết runner `fcajdn-ci` xem [ci-runner-guide.md](environments/ci-runner-guide.md)):

1. **`plan` (self-hosted runner theo nhãn môi trường)**
   - Thực thi [deploy/ci/deploy-plan.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/deploy-plan.sh).
   - Kiểm tra commit mục tiêu thuộc nhánh `target_branch` (`origin/develop` hoặc `origin/main`).
   - Đọc trạng thái triển khai trước đó từ `state_file` (hoặc khôi phục từ label `org.opencontainers.image.revision` trên container `api` đang chạy).
   - Tính `deployable_hash` (SHA-256 quyết định trên toàn bộ tập file ảnh hưởng runtime Docker image qua `deploy/ci/deploy-paths.sh --tree-hash <sha>`).
   - Quy tắc bỏ qua an toàn: nếu không có file runtime (`src/*`, `migration/*`, `frontend/src/*`, `Dockerfile`, `config/production.yaml`, ...) thay đổi và `force=false`, pipeline dừng ở `plan`.
   - Phát hiện rollback (commit mục tiêu là tổ tiên của commit đang chạy hoặc không phải hậu duệ khi chạy `workflow_dispatch`), đánh dấu `is_rollback=true` và khóa `publish_latest=false`.
   - Kiểm tra thay đổi `deploy/nginx` (`update_nginx`) và `deploy/postgres` (`update_postgres`).
   - Đặt `tag=dev-<sha12>` cho `dev` và `tag=<sha12>` cho `production` (không đọc chéo state hay promote giữa các nhánh).

2. **`build` (self-hosted `fcajdn-ci`, labels `["self-hosted", "linux", "ci"]`, không gắn GitHub Environment)**
   - Chỉ chạy trên nhánh tin cậy (`push` hoặc `workflow_dispatch` trên `refs/heads/<target_branch>`), yêu cầu `permissions: packages: write`, đăng nhập `ghcr.io` bằng `secrets.GITHUB_TOKEN` (không cần lưu token push tĩnh).
   - Thực hiện tuần tự 3 đường dẫn bất biến (Build Once, Deploy Many qua GHCR, **không chia sẻ file trên VM** giữa Dev và Production):
     1. **Tái sử dụng immutable tag**: nếu `${IMAGE_REPOSITORY}:${TAG}` đã có trên GHCR và khớp `dev.fcajdn.deployable-hash == $DEPLOYABLE_HASH` + `org.opencontainers.image.revision == $SHA`, dùng lại digest hiện có (hỗ trợ rollback/re-run không cần compile lại).
     2. **Promote digest từ Dev (khi `enable_promote: true` trên Production)**: kiểm tra `promote_digest` truyền tay hoặc tag `${DEV_IMAGE_REPOSITORY}:dev-verified-${DEPLOYABLE_HASH:0:16}` (chỉ được tạo sau khi Dev smoke test pass), xác minh `dev.fcajdn.deployable-hash == $DEPLOYABLE_HASH` và `org.opencontainers.image.revision` thuộc lịch sử `origin/develop`/`origin/main`, sau đó copy manifest sang `${IMAGE_REPOSITORY}:${TAG}` bằng `docker buildx imagetools create` mà không rebuild.
     3. **Build từ nguồn (fallback)**: chạy `check-disk-space.sh` (`>= 12 GiB`), dùng builder riêng `fcajdn-release-<env>` và Buildx cache scope tách biệt (`event-platform-dev` / `event-platform-prod`) với `CARGO_BUILD_JOBS=2`.
   - Xuất `image_tag`, `image_digest` và `expected_image_revision` cho `deploy`; **chưa cập nhật `:latest` ở bước này**.

3. **`deploy` (self-hosted runner `dev` hoặc `production`, gắn GitHub Environment tương ứng)**
   - Checkout đúng commit `needs.plan.outputs.sha` và thực thi [deploy/ci/run-deploy.sh](../deploy/ci/run-deploy.sh).
   - Chỉ yêu cầu `permissions: packages: read` kèm token ngắn hạn `GITHUB_TOKEN` (tùy chọn `REGISTRY_PULL_*`) và `DEV_*` (chỉ khi chạy trên Environment `dev`); **tuyệt đối không cấp `packages: write` hay push token xuống runner deploy**, và **không bao giờ build image trên runner `dev` / `production`**.
   - Runner `dev` chạy dưới tài khoản tách biệt `devci` + **Docker Rootless**, không chia sẻ socket hay thư mục với `production` hay `gh-ci`.
   - Chi tiết bên trong `run-deploy.sh`:
     1. Nếu là `dev`: đồng bộ các file `deploy/` cần thiết cho Dev (`docker-compose.dev.yml`, `nginx/`, `postgres/`, scripts) sang `/opt/fcajdn-page-dev/deploy` và sinh `/opt/fcajdn-page-dev/docker-compose.dev.secrets.yml` (quyền `0600`) qua [deploy/ci/render-dev-secrets.sh](../deploy/ci/render-dev-secrets.sh).
     2. Chiếm khóa `flock` **theo từng môi trường** tại `${DEPLOY_DIR}/.deploy-state/.deploy.lock` (`chmod 700` thư mục `.deploy-state`, `umask 077`, mode `0600`).
     3. Đăng nhập `ghcr.io` bằng `REGISTRY_PULL_*` / `GITHUB_TOKEN` (read-only), pull `<IMAGE_REPOSITORY>@<digest>`, xác minh `RepoDigests` + khớp chặt `org.opencontainers.image.revision == ${EXPECTED_IMAGE_REVISION:-$SHA}` và `dev.fcajdn.deployable-hash == $DEPLOYABLE_HASH`, kiểm tra `docker compose config --format json` khớp 100% `${IMAGE_REPOSITORY}...@<digest>` trên `migrate`, `doctor`, `api`, `worker`, `scheduler`.
     4. Đảm bảo hạ tầng phụ trợ (`postgres`, `minio` + `minio-init`, `mailpit` trên Dev) sẵn sàng mà không khởi động lại khi đang khỏe; dựng lại `proxy_img` trước khi chạy idempotent `proxy-certs` trên mọi lần deploy (nếu chứng chỉ vừa gia hạn, `PROXY_CERTS_REGENERATED=true` sẽ ép tái tạo các proxy sau khi rollover app).
     5. Kiểm tra pending non-backward-compatible migration (fail-closed trừ khi `maintenance=true`), kiểm tra rollback incompatible migration, chạy M5 gate nếu cần.
     6. Backup & Drain: nếu `maintenance=true`, dừng app clean -> đợi `0` kết nối DB `app_runtime`/`app_queue`. Khi `public.events` tồn tại và (`maintenance=true` hoặc `BACKUP_BEFORE_DEPLOY` khác `false`, mặc định trên Prod là `true`), backup `pg_dump -Fc` + kiểm tra TOC + ghi bảng `public.backup_runs`.
     7. Chạy `migrate` -> khởi tạo schema `loco_queue` nếu DB mới -> `db-grants` + `harden.sql` -> `doctor`.
     8. Rollout `worker`, `scheduler`, `api`, reload/tái tạo `proxy` / `minio-proxy` (tái tạo khi `UPDATE_NGINX=true`, chứng chỉ vừa gia hạn, hoặc proxy chưa chạy).
     9. Kiểm tra `/_readiness` nội bộ (`api` + `proxy`) và chạy [deploy/smoke.sh](../deploy/smoke.sh) (fail-closed nếu `DEPLOY_BASE_URL` trống trên Dev, không fallback sang `https://localhost:443`; trên Dev có kiểm tra Mailpit qua `http://127.0.0.1:28025`, Production để `off`).
     10. Ghi state file (`.deploy-state/dev.json` hoặc `.deploy-state/production.json`, quyền `0600`).
     11. Dọn Docker image cũ **theo namespace môi trường**: chỉ xóa tag/digest thuộc đúng namespace (`dev-*` cho Dev, `<sha12>` cho Production), luôn bảo vệ `:latest`, toàn bộ container đang tồn tại, và tối thiểu 3 bản gần nhất trong state hiện tại mà không đụng Docker volumes.

4. **`publish_verified` (`fcajdn-ci`, chỉ cho Dev forward deploy sau khi `deploy` & `smoke.sh` pass)**
   - Gắn tag `ghcr.io/hungxqt/fcajdn-page-dev:dev-verified-${DEPLOYABLE_HASH:0:16}` vào digest vừa qua smoke test Dev để Production có thể promote lại mà không cần compile lại.

5. **`publish_latest` (`fcajdn-ci`, chỉ cho Production forward deploy sau khi `deploy` & `smoke.sh` pass)**
   - Chỉ chạy khi `inputs.publish_latest == true`, `needs.plan.outputs.publish_latest == 'true'` (forward deploy không rollback trên `main`), và `needs.deploy.result == 'success'`.
   - Gắn `ghcr.io/hungxqt/fcajdn-page:latest` trỏ vào `@sha256:<digest>` vừa vượt qua smoke test Production.

---

## 3. Tách biệt Package GHCR, Promotion qua Registry & Cache Scope

Mỗi môi trường sử dụng một package GHCR riêng biệt (liên kết vào repo `hungxqt/fcajdn-page` với quyền `packages: write` trên `fcajdn-ci` và `packages: read` khi `deploy` trên `fcajdn-dev`/`fcajdn-production`):

1. **Tách package & namespace cleanup**: Dev đẩy vào `ghcr.io/hungxqt/fcajdn-page-dev` (`dev-<sha12>` và `dev-verified-<hash16>`), Production đẩy vào `ghcr.io/hungxqt/fcajdn-page` (`<sha12>` và `:latest` chỉ cập nhật bởi `publish_latest`). Bước cleanup trên từng deploy runner chỉ thao tác trên `IMAGE_REPOSITORY` và namespace tag của chính môi trường đó.
2. **Build Once, Deploy Many không chạm filesystem chéo môi trường**: Dev runner (`devci`) và Production runner (`hungqt`) không đọc file của nhau trên VM. Việc promote digest từ Dev sang Production diễn ra hoàn toàn qua GHCR và luôn đối chiếu `dev.fcajdn.deployable-hash` + `org.opencontainers.image.revision`.
3. **Cache Buildx tách riêng**: `scope=event-platform-ci` (read-only trên PR), `scope=event-platform-dev` và `scope=event-platform-prod` tránh cache poisoning giữa PR, `develop` và `main`.

---

## 4. Bộ tài liệu vận hành chi tiết

Các tài liệu chuyên sâu được tổ chức trong thư mục [docs/environments/](file:///C:/cmd-folder/fcajdn-page/docs/environments/README.md):

- [Tổng quan kiến trúc & sơ đồ hệ thống](file:///C:/cmd-folder/fcajdn-page/docs/environments/README.md)
- [Hướng dẫn môi trường Development (`dev-page.awsfcaj.tech`)](file:///C:/cmd-folder/fcajdn-page/docs/environments/development-guide.md)
- [Hướng dẫn triển khai Production (`dn.awsfcaj.tech`)](file:///C:/cmd-folder/fcajdn-page/docs/environments/production-guide.md)
- [Hướng dẫn Deployment, Rollback, Runner Management & Troubleshooting](file:///C:/cmd-folder/fcajdn-page/docs/environments/deployment-and-rollback-guide.md)
- [Hướng dẫn Backup & Restore (PostgreSQL + MinIO)](file:///C:/cmd-folder/fcajdn-page/docs/environments/backup-and-restore-guide.md)
- [Tham chiếu Biến môi trường & GitHub Secrets/Variables](file:///C:/cmd-folder/fcajdn-page/docs/environments/env-vars-reference.md)
- [Hướng dẫn Self-Hosted CI Runner (`fcajdn-ci`), Cgroups & Di chuyển VM](environments/ci-runner-guide.md)
- [Checklist nghiệm thu & danh mục phê duyệt hạ tầng VM/Cloudflare](environments/acceptance-checklist.md)
