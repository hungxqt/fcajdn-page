# Hướng dẫn Triển khai Production (`https://dn.awsfcaj.tech`)

## 1. Nguyên tắc an toàn Production

Pipeline Production trong [.github/workflows/deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/deploy.yml) gọi [reusable-deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/reusable-deploy.yml) với các cấu hình mặc định tương thích ngược hoàn toàn với hệ thống hiện tại tại `/opt/fcajdn-page`:

- Compose project: `event-platform-prod`
- Runner labels: `["self-hosted", "linux", "production"]`
- Thư mục mặc định: `vars.PROD_DEPLOY_DIR || vars.DEPLOY_DIR || '/opt/fcajdn-page'`
- Compose files mặc định: `vars.PROD_DEPLOY_COMPOSE_FILES || vars.DEPLOY_COMPOSE_FILE || 'docker-compose.local.yml'`
- Deployment state: `.deploy-state/production.json`
- Khóa đồng bộ host-level: chia sẻ `/tmp/fcajdn-docker-deploy.lock` với Dev để hai runner không thực thi Docker command xung đột trên cùng Docker daemon.
- `SMOKE_MAILPIT_URL` luôn cố định là `off` trên Production (tránh gửi email kiểm thử ra domain thật).

---

## 2. Quy trình phát hành chuẩn (Develop -> Main)

1. Nhóm phát triển tạo nhánh `feature/*`, mở PR vào `develop`.
   - `ci.yaml` chạy full test suite (`lint`, `test-requests`, `test-mod-rest`, `test-lib-e2e`, `frontend`, `container-security`, `e2e-browser`).
2. Sau khi review & merge vào `develop`, `deploy-dev.yml` tự động build image, triển khai lên Dev, kiểm tra migration, chạy smoke test (có Mailpit) và ghi `/opt/fcajdn-page-dev/.deploy-state/releases/<deployable_hash>.json`.
3. Kiểm thử chức năng và tích hợp trên `https://dev-page.awsfcaj.tech`.
4. Tạo **Release PR** từ `develop` vào `main`.
   - `ci.yaml` kiểm chứng lại toàn bộ CI trên nhánh PR.
5. Merge vào `main`:
   - `plan` (trên runner `production`) tính `deployable_hash` của commit `main`.
   - Nếu Dev đã smoke-pass cùng `deployable_hash`, `plan` xuất `promote_digest=sha256:...`.
   - `build` kiểm chứng label trên Docker Hub digest đó và gắn tag `<sha12_main>` mà **không biên dịch lại**.
   - `deploy` chạy migrate, `db-grants`, `harden.sql`, `doctor`, cập nhật `worker`/`scheduler`/`api`, reload `proxy` và chạy smoke test.
   - Chỉ khi `deploy` thành công, job `publish_latest` (trên `ubuntu-latest`) mới di chuyển tag `tqhung0105/fcajdn-page:latest` sang digest mới.

---

## 3. Triển khai thủ công / Maintenance Release (`workflow_dispatch`)

Vào GitHub **Actions -> Deploy -> Run workflow** (trên nhánh `main`):

| Tham số | Kiểu | Ý nghĩa & Khuyến cáo sử dụng |
|---|---|---|
| `ref` | String | Commit SHA cần triển khai (để trống = `main` hiện tại; điền SHA cũ = rollback có kiểm soát) |
| `maintenance` | Boolean | Bắt buộc bật (`true`) khi bản phát hành có migration không tương thích ngược (`maintenance=true` dừng `api`/`worker`/`scheduler`, chờ `0` kết nối DB, dump backup có xác minh TOC rồi mới migrate) |
| `force` | Boolean | Buộc deploy lại ngay cả khi `deploy-paths.sh` thấy không đổi code runtime (ví dụ ép đồng bộ proxy hoặc khởi động lại theo đúng digest) |
| `promote_digest` | String | Chỉ định thủ công `sha256:...` đã kiểm thử để promote (nếu bỏ trống, pipeline tự tìm từ manifest Dev) |

### Quy tắc fail-closed trước migration trên Production

`run-deploy.sh` luôn kiểm tra trước danh sách non-backward-compatible migrations trong DB:
- Nếu `maintenance=false` mà còn migration breaking chưa chạy, deployment **tự động hủy trước khi chạm container đang chạy** và báo lỗi yêu cầu bật `maintenance=true`.
- Khi `maintenance=true` hoặc `PROD_BACKUP_BEFORE_DEPLOY` (hoặc `BACKUP_BEFORE_DEPLOY`) khác `false` (mặc định bật `true` trên Production; đặt chính xác `false` để bỏ qua khi deploy thường), script tự dump `pg_dump -Fc` vào `/opt/fcajdn-page/deploy/backups/pre-migrate-<ts>-<sha12>.dump`, kiểm tra TOC có `TABLE public events`, tính `.sha256`, và ghi log vào bảng `public.backup_runs`.
