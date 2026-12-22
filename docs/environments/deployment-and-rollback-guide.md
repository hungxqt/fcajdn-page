# Hướng dẫn Deployment, Rollback, Runner Management & Troubleshooting

## 1. Quy trình Deployment chuẩn & Khóa theo Môi trường

Cả Dev (`deploy-dev.yml`) và Production (`deploy.yml`) đều sử dụng [reusable-deploy.yml](file:///C:/cmd-folder/fcajdn-page/.github/workflows/reusable-deploy.yml) và [run-deploy.sh](file:///C:/cmd-folder/fcajdn-page/deploy/ci/run-deploy.sh):

1. **GitHub Concurrency riêng từng môi trường**: `deploy-dev` và `deploy-production` đều đặt `cancel-in-progress: false` để không cắt ngang một bản triển khai đang migration.
2. **Per-Environment Lock (`flock`)**: trước khi `docker pull` cho tới khi hoàn tất cleanup image, `run-deploy.sh` giữ khóa độc quyền trong thư mục riêng của từng môi trường tại `${DEPLOY_DIR}/.deploy-state/.deploy.lock` (`umask 077`, mode `0600`, timeout mặc định `900s`). Hai môi trường chạy trên daemon tách biệt (rootless `devci` vs rootful `hungqt`) và không dùng lock chung trong `/tmp`.
3. **Dọn Image an toàn theo Namespace**: khi dọn dẹp image cũ, script chỉ thao tác trong namespace tag của chính môi trường (`dev-*` cho Dev, `<sha12>` cho Production), luôn bảo vệ `:latest`, toàn bộ container đang tồn tại trong Docker context hiện tại, và tối thiểu 3 bản gần nhất trong state hiện tại (`KEEP_IMAGES >= 3`, `image_ref`, `previous_image_ref`, `retained_images`).

4. **Checklist trước khi release: khung giờ check-in**: chỉ deploy (và rollback) ngoài khung giờ check-in của mọi sự kiện, tức từ lúc mở check-in (2 giờ trước `starts_at`) đến hạn đồng bộ offline (24 giờ sau `ends_at`). Bản cập nhật có thể chuyển dữ liệu offline cũ sang kho mới và tải lại danh sách người tham dự; làm việc đó ngay tại địa điểm trước khi mất mạng sẽ khiến bàn check-in mất khả năng xác minh offline cho đến khi tải lại. Nếu không tránh được, yêu cầu nhân viên check-in đồng bộ (Sync) trên mọi thiết bị trước khi tải lại trang (ADR-056, `docs/runbooks/ticket-check-in.md` mục 5.2).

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
   - Job `build` luôn build lại image từ commit mục tiêu (Cách B, không dùng lại tag cũ trên GHCR), nên lượt rollback mất thêm thời gian build như một lượt deploy thường.
   - Quét các migration đã apply trong `public.seaql_migrations` nhưng chưa có ở commit mục tiêu:
     - Nếu là migration chỉ thêm bảng/cột an toàn (`additive`), hệ thống cảnh báo schema giữ forward-only và tiếp tục rollout image cũ.
     - **Nếu vướng migration breaking** (`m20261301_*` .. `m20261122_*`), `run-deploy.sh` **chặn ngay từ đầu** (`Rollback blocked`) vì việc hạ phiên bản image không thể tự đảo ngược cấu trúc database.

### 2.2. Rollback khi đã chạy Migration không tương thích ngược

> **Cảnh báo:** Đổi tag image về bản cũ **không** làm database quay ngược schema. Phải khôi phục database từ bản pre-migration backup trước khi đưa container bản cũ lên.

1. Xác định bản dump trước khi nâng cấp trong `deploy/backups/pre-migrate-*.dump` (hoặc bản backup gần nhất theo [backup-and-restore-guide.md](file:///C:/cmd-folder/fcajdn-page/docs/environments/backup-and-restore-guide.md)).
2. Kiểm tra chéo SHA-256 (`sha256sum -c <file>.dump.sha256`).
3. Dừng ứng dụng của **đúng môi trường gặp sự cố** (`api`, `worker`, `scheduler`), **không dừng môi trường còn lại**:
   ```bash
   # Ví dụ trên Dev (chạy dưới user devci):
   cd /opt/fcajdn-page-dev
   docker compose -f deploy/docker-compose.dev.yml -f docker-compose.dev.secrets.yml \
     stop -t 45 api worker scheduler
   ```
4. Thực hiện restore có kiểm chứng vào DB đích (xem hướng dẫn chi tiết ở mục 3 của `backup-and-restore-guide.md`).
5. Sau khi restore DB khớp với schema của commit cũ, chạy lại workflow **Deploy** / **Deploy Dev** với `ref=<commit_sha_cũ>` và `force=true`.
6. Kiểm tra lại `.deploy-state/<env>.json` đã cập nhật `commit_sha`, `image_digest`, `smoke_passed: true`.

### 2.3. Tắt giao diện Ink (kill switch, không cần rollback image)

Dùng khi giao diện Ink gặp lỗi hiển thị trên Production. Không có migration và không đụng dữ liệu người dùng.

1. Trên VM Production, thêm `INK_THEME_ENABLED=false` vào `deploy/.env.prod` (Compose truyền biến vào `api` qua `x-app-env`, mặc định `true`). `deploy/docker-compose.dev.yml` không truyền biến này, nên Dev luôn bật Ink.
2. Khởi động lại riêng `api` (worker và scheduler không đọc cờ này):
   ```bash
   cd /opt/fcajdn-page
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod up -d --no-deps api
   ```
3. Kiểm tra: `curl -s https://dn.awsfcaj.tech/theme-init.js | grep "@server-flag"` phải in `var inkTheme = 'disabled';`.
4. Mỗi trình duyệt chuyển về Light ở lần tải trang đầy đủ kế tiếp (tab đang mở giữ giao diện cũ cho tới khi reload). Mọi nút chọn theme bị ẩn; lựa chọn `fcaj:theme` trong `localStorage` được giữ nguyên.
5. Bật lại: xóa dòng (hoặc đặt `INK_THEME_ENABLED=true`), lặp lại bước 2 và 3 (kỳ vọng `'enabled'`). Người dùng đã chọn Ink sẽ thấy lại Ink.

### 2.4. Multi-account Switch (`multi_account_enabled`): bật, kill switch và rollback

Migration `m20261218_061301_add_account_session_groups` chỉ thêm (3 bảng mới, nới CHECK, cột `event_check_ins.synced_at`, dòng cờ `multi_account_enabled = false`), nên rollback image được phép với cảnh báo "schema forward-only".

1. **Bật**: deploy với cờ tắt. Ít nhất một ngày sau (để bundle cũ đã được tải lại), Admin bật ở **Admin → Settings → Multiple accounts per browser** (`PATCH /api/v1/admin/settings/multi-account`, ghi audit `policy.multi_account_updated`). Theo dõi `event_platform_auth_account_context_mismatch_total` sau deploy và `event_platform_auth_account_ops_total` theo `outcome`/`reason` sau khi bật.
2. **Kill switch (không cần rollback image)**: tắt cùng công tắc đó. Có hiệu lực ngay vì mọi thao tác đọc dòng cờ trong transaction. Không đăng xuất hàng loạt: tài khoản đang dùng vẫn làm việc; nhóm tài khoản của mỗi trình duyệt bị đóng băng và được giải thể ở lần đăng nhập hoặc đăng xuất kế tiếp của trình duyệt đó. Check-in offline chưa đồng bộ không bị ảnh hưởng.
3. **Rollback image** (theo 2.1): mọi người vẫn đăng nhập bằng tài khoản đang hoạt động; cookie nhóm bị bỏ qua; các tài khoản khác trong nhóm không còn truy cập được từ trình duyệt đó nhưng phiên của chúng vẫn hợp lệ đến khi hết hạn (tối đa 24 giờ không hoạt động, 7 ngày tuyệt đối) và hiện trong Active sessions của chủ tài khoản. Check-in offline chưa đồng bộ nằm trong kho `eventhub-offline-check-in-v2` mà bản cũ không đọc; chúng được đồng bộ sau khi roll-forward nếu còn trong hạn (24 giờ sau sự kiện). Vì vậy không rollback trong khung giờ check-in; nếu buộc phải làm, cho nhân viên đồng bộ trước.
4. **Bước tùy chọn của operator sau rollback** (chỉ khi phải hủy ngay mọi phiên thuộc nhóm; lệnh này cũng đăng xuất tài khoản đang hoạt động của mỗi trình duyệt có nhiều tài khoản, không thuộc kế hoạch mặc định):
   ```sql
   UPDATE user_sessions SET revoked_at = now(), revoked_reason = 'multi_account_rollback'
    WHERE revoked_at IS NULL
      AND id IN (SELECT session_id FROM account_session_group_members WHERE session_id IS NOT NULL);
   ```
5. **Roll-forward lại**: các thành viên có phiên bị bản cũ thu hồi hiện "Sign in again"; phiên đang hoạt động do bản cũ tạo xuất hiện với `"id": null` và được nhận vào nhóm ở thao tác nhóm kế tiếp.
6. Chỉ restore từ bản dump trước migration (2.2) khi chính migration làm hỏng dữ liệu (không dự kiến với DDL chỉ thêm).

---

## 3. Quản lý Self-Hosted Runners (`ci`, `dev` & `production`)

Trên VM `100.74.1.52`, ba runner tách biệt user, thư mục cài đặt, Docker daemon và nhãn (labels) rõ ràng (chi tiết cài đặt và cgroup cho `fcajdn-ci` xem [ci-runner-guide.md](ci-runner-guide.md)):

| Thuộc tính | Runner Production | Runner Dev | Runner CI (`fcajdn-ci`) |
|---|---|---|---|
| User & Docker daemon | User vận hành Prod + Docker rootful | User `devci` + **Docker Rootless** (`unix:///run/user/<DEV_UID>/docker.sock`) | User `gh-ci` + **Docker Rootless** (`unix:///run/user/<CI_UID>/docker.sock`) |
| Labels bắt buộc | `self-hosted`, `linux`, `production` | `self-hosted`, `linux`, `dev` | `self-hosted`, `linux`, `ci` |
| Phạm vi công việc | Chỉ `plan`, `deploy` Production | Chỉ `plan`, `deploy` Dev | CI, cache warm/cleanup, CD `build`, `publish_latest` |
| Giới hạn tài nguyên cgroup | Ưu tiên host (`CPUWeight=500`, `IOWeight=500`) | `user-<DEV_UID>.slice` (`MemoryHigh=2560M`, `MemoryMax=3G`, `CPUQuota=200%`, `TasksMax=2048`) | `user-<CI_UID>.slice` (công thức theo baseline trên 16 GiB RAM / 4 GiB swap; `CPUWeight=50`, `IOWeight=50`, `CPUQuota=200%`) |
| Thư mục sở hữu | `/opt/fcajdn-page` | `/opt/fcajdn-page-dev` (`0750`, thuộc riêng `devci`) | Chỉ `/home/gh-ci` (không truy cập `/opt/fcajdn-page*`) |
| Cô lập trạng thái `.deploy-state` | Mode `0700` / `0600` (không chia sẻ sang Dev/CI) | Mode `0700` / `0600` (không đọc được Prod hay CI) | Không có trạng thái deploy |
| Khóa đồng bộ (`flock`) | `/opt/fcajdn-page/.deploy-state/.deploy.lock` (`0600`) | `/opt/fcajdn-page-dev/.deploy-state/.deploy.lock` (`0600`) | 1 runner instance duy nhất (tuần tự hóa job CI/build) |

### Lệnh kiểm tra nhanh trên VM (chỉ đọc)

```bash
# Xem danh sách systemd services của GitHub Actions runners
systemctl list-units 'actions.runner*' --all

# Xem log live của runner cụ thể
sudo journalctl -u actions.runner.<org>-<repo>.<runner-name>.service -n 100 --no-pager

# Kiểm tra các container và Compose projects đang chạy (từng daemon riêng biệt)
docker ps --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}'
sudo -u devci XDG_RUNTIME_DIR=/run/user/$(id -u devci) DOCKER_HOST=unix:///run/user/$(id -u devci)/docker.sock docker ps --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}'
sudo -u gh-ci XDG_RUNTIME_DIR=/run/user/$(id -u gh-ci) DOCKER_HOST=unix:///run/user/$(id -u gh-ci)/docker.sock docker ps --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}'
docker compose ls
```

---

## 4. Troubleshooting (Xử lý sự cố thường gặp)

### Lỗi: `Timed out waiting for environment deployment lock .../.deploy-state/.deploy.lock`
- **Nguyên nhân:** Một lượt deploy trước của chính môi trường đó đang thực hiện pull/migrate kéo dài quá 15 phút, hoặc một tiến trình trước đó bị treo giữ FD lock.
- **Kiểm tra:** `lsof <DEPLOY_DIR>/.deploy-state/.deploy.lock` hoặc `fuser <DEPLOY_DIR>/.deploy-state/.deploy.lock`, đối chiếu các run GitHub Actions đang chạy của cùng workflow.

### Lỗi: `Incomplete GitHub Environment 'dev' secrets` hoặc `docker-compose.dev.secrets.yml does not exist`
- **Nguyên nhân:** Chưa khai báo đủ 11 secrets `DEV_*` trong GitHub Environment `dev`.
- **Khắc phục:** Kiểm tra lại tên chính xác từng secret trong [env-vars-reference.md](file:///C:/cmd-folder/fcajdn-page/docs/environments/env-vars-reference.md).

### Lỗi: `FAILED CLOSED: non-backward-compatible migration(s) pending`
- **Nguyên nhân:** Có migration breaking nhưng workflow được trigger bằng `push` thường (`maintenance=false`).
- **Khắc phục:** Chạy lại qua **Actions -> workflow_dispatch** với `maintenance=true`.

### Lỗi: `DEPLOY_BASE_URL must be configured for dev` hoặc runner Dev không kết nối được Docker Rootless
- **Kiểm tra:**
  1. Biến `DEV_DEPLOY_BASE_URL` / input `base_url` không được để trống trên Dev (pipeline fail-closed, từ chối fallback `https://localhost:443`).
  2. Dịch vụ `actions.runner.hungxqt-fcajdn-page.fcajdn-dev.service` có drop-in `DOCKER_HOST=unix:///run/user/<DEV_UID>/docker.sock`, `XDG_RUNTIME_DIR=/run/user/<DEV_UID>` và `user@<DEV_UID>.service` (lingering) đang chạy hay không.

### Lỗi: Dev gửi email nhưng không thấy trong Mailpit
- Kiểm tra `docker compose ... logs -n 50 worker mailpit`.
- Xác nhận từ `docker compose ... config`: `MAILER_HOST=mailpit`, `MAILER_PORT=1025`, `MAILER_TLS=none`, `ALLOW_INSECURE_LOCAL_TRANSPORT=true`.
- Mở SSH tunnel tới `127.0.0.1:28025` để xem Mailpit UI.
