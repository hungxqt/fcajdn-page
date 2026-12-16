# Hướng dẫn Triển khai & Vận hành Self-Hosted CI Runner (`fcajdn-ci`)

Tài liệu này mô tả kiến trúc **ba self-hosted runner** (`fcajdn-ci`, `fcajdn-dev`, `fcajdn-production`), cách cài đặt và cách ly tài nguyên trên VM `100.74.1.52`, quản lý cache/dung lượng, xử lý sự cố, lộ trình tách sang VM riêng và quy trình rollback.

---

## 1. Kiến trúc Ba Runner & Phân tách Trách nhiệm

| Thuộc tính | `fcajdn-ci` (Mới) | `fcajdn-dev` | `fcajdn-production` |
|---|---|---|---|
| **Labels** | `self-hosted`, `linux`, `ci` | `self-hosted`, `linux`, `dev` | `self-hosted`, `linux`, `production` |
| **Vai trò workflow** | `ci.yaml`, `cache-warm.yml`, `cache-cleanup.yml`, và `build` / `publish_verified` / `publish_latest` trong `reusable-deploy.yml` | Chỉ `plan`, `deploy` (+ health/smoke check) cho `develop` | Chỉ `plan`, `deploy` (+ health/smoke check) cho `main` |
| **Build Docker image?** | **Có** (CI Trivy build + CD `build`) | **Không** | **Không** |
| **Unix user** | `gh-ci` (không `sudo`, không `docker` group) | `devci` (không `sudo`, không `docker` group) | User vận hành Prod (`hungqt`) |
| **Docker daemon** | **Docker Rootless riêng** (`/run/user/<CI_UID>/docker.sock`) | **Docker Rootless riêng** (`/run/user/<DEV_UID>/docker.sock`) | Docker Rootful (`/run/docker.sock`) |
| **Thư mục được chạm** | Home của `gh-ci` (`actions-runner-ci`, `~/.cargo`, `~/.cache`) | `/opt/fcajdn-page-dev` | `/opt/fcajdn-page` |
| **GitHub Environment** | **Không gắn** (không nhận `DEV_*` hay Prod secrets) | `dev` (chỉ ở job `deploy`) | `production` (chỉ ở job `deploy`) |
| **Quyền GHCR (`GITHUB_TOKEN`)** | `packages: write` (build/promote/tag) | `packages: read` (chỉ pull digest) | `packages: read` (chỉ pull digest) |
| **Số instance đồng thời** | **1 instance duy nhất** (xếp hàng tuần tự) | 1 instance | 1 instance |

```mermaid
flowchart LR
    PR["PR cùng repo (trusted)"] -->|"ci.yaml"| CI["fcajdn-ci (gh-ci + rootless Docker)"]
    FORK["PR từ fork / dependabot[bot]"] -->|"ci.yaml fallback"| GH["ubuntu-latest (ephemeral)"]

    DEV_PUSH["Push develop"] --> DEV_PLAN["plan (fcajdn-dev)"]
    DEV_PLAN -->|"deploy=true"| DEV_BUILD["build (fcajdn-ci) -> :dev-<sha12>@sha256"]
    DEV_BUILD --> DEV_DEPLOY["deploy (fcajdn-dev) + smoke"]
    DEV_DEPLOY -->|"success"| DEV_TAG["publish_verified (fcajdn-ci) -> :dev-verified-<hash16>"]

    MAIN_PUSH["Push main"] --> PROD_PLAN["plan (fcajdn-production)"]
    PROD_PLAN -->|"deploy=true"| PROD_BUILD["build/promote (fcajdn-ci) -> :<sha12>@sha256"]
    PROD_BUILD --> PROD_DEPLOY["deploy (fcajdn-production) + smoke"]
    PROD_DEPLOY -->|"forward deploy success"| PROD_LATEST["publish_latest (fcajdn-ci) -> :latest"]
```

---

## 2. Đo Baseline Tài nguyên Thực tế Trước Khi Cấu hình

Mục tiêu phần cứng của VM `100.74.1.52` cho cấu hình chạy chung là **4 vCPU, 16 GiB RAM, 4 GiB swap** (đĩa hiện tại **78 GB**, khuyến nghị nâng lên **120–150 GB** ở Mục 6). **Không áp dụng máy móc ngưỡng cgroup** — hãy đo thực tế trên VM khi Production và Dev đang chạy bình thường:

```bash
# 1. Bộ nhớ vật lý, swap và dung lượng các phân vùng
free -h
swapon --show
df -hT

# 2. Mức tiêu thụ RAM/CPU thực tế của Production (rootful) và Dev (rootless)
docker stats --no-stream --format 'table {{.Name}}\t{{.MemUsage}}\t{{.CPUPerc}}'
sudo -u devci XDG_RUNTIME_DIR=/run/user/$(id -u devci) \
  DOCKER_HOST=unix:///run/user/$(id -u devci)/docker.sock \
  docker stats --no-stream --format 'table {{.Name}}\t{{.MemUsage}}\t{{.CPUPerc}}'

# 3. Dung lượng Docker hiện chiếm trên đĩa
docker system df
sudo -u devci XDG_RUNTIME_DIR=/run/user/$(id -u devci) \
  DOCKER_HOST=unix:///run/user/$(id -u devci)/docker.sock docker system df

# 4. Kiểm tra systemd slices đang hoạt động
systemd-cgtop -n 1 --depth=3
```

### Nguyên tắc tính ngưỡng cgroup từ số liệu đo được

Giả sử sau khi nâng lên **16 GiB RAM + 4 GiB swap**, bạn đo được:
- `RAM_PROD_DEV_OS` = tổng RSS của Production + Dev + OS kernel/services (thường khoảng `3.5–5.5 GiB` khi tải bình thường, tối đa ~`6.5 GiB` nếu Dev đang burst `1.94 GiB`).
- Phần RAM trống khả dụng cho CI = `16 GiB - RAM_PROD_DEV_OS_PEAK` (khoảng `9.5–10.5 GiB`).
- Khi đó chọn trần cho slice CI (`user-<CI_UID>.slice`):
  - `MemoryHigh` = khoảng **60–65% phần trống** (ví dụ `6G`), để systemd gây áp lực reclaim/throttle nhẹ trước khi chạm trần cứng.
  - `MemoryMax` = khoảng **75–80% phần trống** (ví dụ `8G`), chừa tối thiểu `1.5–2 GiB` đệm cho OS và spike traffic Production.
  - `MemorySwapMax` = `4G` (chỉ dùng cho các bước link Rust/Cargo peak ngắn, không cho ăn hết swap hệ thống).
  - `CPUQuota` = `200%` (giới hạn workload CI tối đa tương đương **2/4 vCPU**, kết hợp `CARGO_BUILD_JOBS="2"` trong workflow).

---

## 3. Cài đặt & Đăng ký Runner `fcajdn-ci` trên VM `100.74.1.52`

> **Lưu ý an toàn:** Toàn bộ thao tác cài đặt runner mới phải thực hiện cẩn thận, **không khởi động lại Docker daemon Production** (`docker.service`), **không sửa `/opt/fcajdn-page` hay `/opt/fcajdn-page-dev`**.

### 3.1. Tạo Unix user `gh-ci` tách biệt hoàn toàn

```bash
# Tạo user hệ thống cho CI (không có quyền sudo, không thuộc group docker)
sudo useradd --create-home --shell /bin/bash gh-ci
sudo passwd -l gh-ci

# Xác nhận gh-ci KHÔNG thuộc group sudo hoặc docker
id gh-ci

# Bật systemd user session lingering để rootless Docker chạy liên tục không cần login
sudo loginctl enable-linger gh-ci
CI_UID="$(id -u gh-ci)"
echo "CI_UID=${CI_UID}"
```

### 3.2. Cài đặt gói phụ thuộc cấp host (chạy 1 lần bởi admin)

Để user `gh-ci` chạy được Playwright Chromium, Buildx, Rust và `cache-cleanup.yml` **mà không cần `sudo` trong job CI**:

```bash
# 1. Công cụ build & CLI
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
  build-essential pkg-config libssl-dev cmake curl git jq uidmap dbus-user-session slirp4netns fuse-overlayfs

# 2. GitHub CLI (cho cache-cleanup.yml và ci.yaml job changes)
# (Nếu VM chưa cài gh, cài theo hướng dẫn chính thức của GitHub CLI apt repo)
command -v gh

# 3. Cài đặt 1 lần các thư viện hệ thống cho Playwright Chromium (bằng quyền admin)
# Để bước CI trong ci.yaml chỉ cần chạy `npx playwright install chromium` không cần --with-deps/sudo
sudo npx --yes playwright@latest install-deps chromium
```

*(Kiểm tra kernel hỗ trợ rootless `newuidmap`/`newgidmap`: `grep "^gh-ci:" /etc/subuid /etc/subgid` phải có dải >= 65536 ID cho `gh-ci`.)*

### 3.3. Cài đặt Rootless Docker & Rust toolchain dưới user `gh-ci`

Mở shell đăng nhập đúng user `gh-ci` (hoặc `machinectl shell gh-ci@`) để `XDG_RUNTIME_DIR` và `DBUS_SESSION_BUS_ADDRESS` trỏ đúng vào session của `gh-ci`:

```bash
sudo machinectl shell gh-ci@

# Inside gh-ci session:
export XDG_RUNTIME_DIR="/run/user/$(id -u)"

# 1. Cài Docker Rootless riêng cho gh-ci (tách hoàn toàn khỏi /run/docker.sock và devci)
dockerd-rootless-setuptool.sh install

# Kiểm tra rootless daemon riêng đã chạy
export DOCKER_HOST="unix://${XDG_RUNTIME_DIR}/docker.sock"
docker info --format 'Rootless={{.SecurityOptions}} DockerRootDir={{.DockerRootDir}}'

# Bật auto-start user service
systemctl --user enable --now docker.service

# 2. Cấu hình log rotation cho containers của gh-ci
mkdir -p ~/.config/docker ~/.config/buildkit
cat > ~/.config/docker/daemon.json <<'EOF'
{
  "log-driver": "json-file",
  "log-opts": {
    "max-size": "20m",
    "max-file": "3"
  }
}
EOF
systemctl --user restart docker.service

# 3. Cấu hình BuildKit Garbage Collection (dùng cho buildkitd nếu bật persistent state)
cat > ~/.config/buildkit/buildkitd.toml <<'EOF'
[worker.oci]
  gc = true
  gckeepstorage = 12000000000 # ~12 GB (chỉ tính cache của gh-ci; điều chỉnh theo dung lượng trống)

[[worker.oci.gcpolicy]]
  keepDuration = "168h"
  keepBytes = 8000000000
  filters = [ "type==source.local", "type==exec.cachemount", "type==source.git.checkout" ]

[[worker.oci.gcpolicy]]
  all = true
  keepDuration = "336h"
  keepBytes = 12000000000
EOF

# 4. Cài Rustup + toolchain 1.95.0 mặc định (dtolnay/rust-toolchain trong CI cũng sẽ dùng được ngay)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain 1.95.0 --component clippy,rustfmt
```

### 3.4. Đăng ký đúng **1 instance** GitHub Actions Runner (`fcajdn-ci`)

Trên GitHub UI: **Repo `hungxqt/fcajdn-page` -> Settings -> Actions -> Runners -> New self-hosted runner** (Linux x64).

Dưới user `gh-ci`:

```bash
mkdir -p ~/actions-runner && cd ~/actions-runner
# Tải gói runner cùng phiên bản với fcajdn-dev / fcajdn-production (ví dụ v2.338.2 hoặc bản mới nhất trên UI)
# Verify SHA256 theo hướng dẫn trên GitHub UI trước khi giải nén

./config.sh \
  --url https://github.com/hungxqt/fcajdn-page \
  --token "<REGISTRATION_TOKEN>" \
  --name "fcajdn-ci" \
  --labels "self-hosted,linux,ci" \
  --work "_work" \
  --replace
```

> **Quan trọng:** Chỉ chạy **đúng 1 instance** `fcajdn-ci` tại giai đoạn hiện tại. Vì 1 runner chỉ nhận 1 job tại một thời điểm, toàn bộ job của `ci.yaml` (bao gồm 4 job có `services:` bind port `5432`, `9000`, `1025`, `8025` lên loopback) và `build`/`publish_*` sẽ chạy **tuần tự**, triệt tiêu xung đột port và không bùng RAM.

Thoát shell `gh-ci` về tài khoản admin để cài service systemd:

```bash
cd /home/gh-ci/actions-runner
sudo ./svc.sh install gh-ci
```

---

## 4. Thiết kế Systemd Slice & Cgroups v2 (Ưu tiên Production)

### 4.1. Gom toàn bộ workload CI vào một cgroup slice thống nhất

Với Docker Rootless, các container CI (`postgres`, `minio`, `mailpit`, BuildKit, `docker build`) chạy bên trong **`user@<CI_UID>.service`** (nằm trong **`user-<CI_UID>.slice`**), còn bản thân process GitHub runner service mặc định nằm trong **`system.slice`**.

Để **toàn bộ workload CI** (cả runner, Cargo/Node chạy trực tiếp trên host lẫn Docker Rootless + BuildKit + containers) bị giới hạn chung bởi **một trần tài nguyên**, cấu hình:
1. Drop-in đặt `actions.runner.hungxqt-fcajdn-page.fcajdn-ci.service` vào `Slice=user-<CI_UID>.slice` và export `DOCKER_HOST` / `CARGO_BUILD_JOBS`.
2. Drop-in trên `user-<CI_UID>.slice` đặt các ngưỡng `MemoryHigh`, `MemoryMax`, `MemorySwapMax`, `CPUQuota`, `CPUWeight`, `IOWeight`.
3. Drop-in tăng `CPUWeight` / `IOWeight` cho Docker Production (`docker.service` hoặc `system-docker.slice`).

> Thay `<CI_UID>` bằng giá trị `id -u gh-ci` thực tế (và điều chỉnh các con số RAM sau khi đo baseline ở Mục 2).

```bash
CI_UID="$(id -u gh-ci)"
DEV_UID="$(id -u devci)"

# 1. Đảm bảo systemd delegate controllers cgroup v2 cho user slice (bắt buộc cho rootless Docker)
sudo mkdir -p "/etc/systemd/system/user@.service.d"
sudo tee "/etc/systemd/system/user@.service.d/delegate.conf" >/dev/null <<'EOF'
[Service]
Delegate=cpu cpuset io memory pids
EOF

# 2. Giới hạn toàn bộ user-<CI_UID>.slice (runner + rootless dockerd + BuildKit + CI containers)
sudo mkdir -p "/etc/systemd/system/user-${CI_UID}.slice.d"
sudo tee "/etc/systemd/system/user-${CI_UID}.slice.d/limits.conf" >/dev/null <<'EOF'
[Slice]
# Hiệu chỉnh theo baseline thực tế trên VM 16 GiB RAM + 4 GiB swap:
MemoryAccounting=true
MemoryHigh=6G
MemoryMax=8G
MemorySwapMax=4G

CPUAccounting=true
CPUWeight=50
CPUQuota=200%

IOAccounting=true
IOWeight=50

TasksMax=4096
EOF

# 3. Đưa runner service vào đúng user-<CI_UID>.slice và gắn biến môi trường rootless Docker
sudo mkdir -p "/etc/systemd/system/actions.runner.hungxqt-fcajdn-page.fcajdn-ci.service.d"
sudo tee "/etc/systemd/system/actions.runner.hungxqt-fcajdn-page.fcajdn-ci.service.d/override.conf" >/dev/null <<EOF
[Unit]
After=user@${CI_UID}.service
Requires=user@${CI_UID}.service

[Service]
Slice=user-${CI_UID}.slice
Environment=XDG_RUNTIME_DIR=/run/user/${CI_UID}
Environment=DOCKER_HOST=unix:///run/user/${CI_UID}/docker.sock
Environment=PATH=/home/gh-ci/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
Environment=CARGO_BUILD_JOBS=2
Environment=NODE_OPTIONS=--max-old-space-size=2048
EOF

# 4. Ưu tiên CPU và Disk I/O cho Production (chỉ áp dụng nếu chưa cấu hình; không restart docker.service khi Prod đang chạy)
sudo mkdir -p /etc/systemd/system/docker.service.d
sudo tee /etc/systemd/system/docker.service.d/priority.conf >/dev/null <<'EOF'
[Service]
CPUWeight=500
IOWeight=500
EOF

sudo systemctl daemon-reload
sudo systemctl enable --now actions.runner.hungxqt-fcajdn-page.fcajdn-ci.service
```

*(Lưu ý: Thay đổi `priority.conf` trên `docker.service` sẽ có hiệu lực sau `daemon-reload` đối với các thuộc tính runtime hỗ trợ live-update hoặc ở lần restart bảo trì kế tiếp; **không** chạy `systemctl restart docker` trong giờ cao điểm Production.)*

---

## 5. Kiểm tra Tương thích Rootless Docker cho CI

Trước khi chuyển PR thực tế hoặc ngay sau khi mở runner `fcajdn-ci`, kiểm tra 5 điểm sau dưới user `gh-ci`:

1. **Docker socket & `services:` loopback binding (`5432`, `9000`, `1025`, `8025`):**
   - Rootless Docker bind port >= `1024` không cần quyền root (`5432`, `9000`, `1025`, `8025` đều > `1024` nên hợp lệ mặc định).
   - Kiểm tra nhanh bằng lệnh dưới `gh-ci`:
     ```bash
     docker run --rm -d --name rootless-smoke -p 127.0.0.1:5432:5432 -e POSTGRES_PASSWORD=loco postgres:17
     docker exec -e PGPASSWORD=loco rootless-smoke psql -U postgres -c "SELECT 1;"
     docker rm -f rootless-smoke
     ```
2. **`docker exec` & `--network "container:<id>"`:**
   - Trong `ci.yaml`, bước tạo DB queue dùng `docker exec ... "${{ job.services.postgres.id }}" psql ...` và bước tạo MinIO bucket dùng `docker run --rm --network "container:${{ job.services.minio.id }}" ...` thay cho `--network host` (vốn hay lỗi loopback trong user namespace của rootless Docker).
3. **Buildx (`docker-container` driver):**
   - Kiểm tra `docker buildx version` và tạo thử builder:
     ```bash
     docker buildx create --name test-ci-builder --driver docker-container --bootstrap
     docker buildx rm test-ci-builder
     ```
4. **Playwright Chromium không cần `sudo`:**
   - Vì admin đã chạy `playwright install-deps chromium` 1 lần ở Mục 3.2, trong workflow `ci.yaml` step `Build SPA assets and install Playwright Chromium` sẽ tự chọn `npx playwright install chromium` (chỉ tải binary vào cache của `gh-ci`, không gọi `sudo`).
5. **Tắt rootless Docker cho `gh-ci` không đụng Dev/Prod:**
   - Kiểm tra `docker ps` dưới `gh-ci`, `devci`, và `root` để xác nhận danh sách container tách biệt 100%.

---

## 6. Quản lý Cache, Dung lượng Đĩa (`78 GB` vs `120–150 GB`) & Log Rotation

### 6.1. Cơ chế bảo vệ đọc-chỉ trong workflow

- Script [deploy/ci/check-disk-space.sh](../../deploy/ci/check-disk-space.sh) chạy trước các job nặng (`clippy`, `unit-tests`, các test shard, `container-security`, `e2e-browser`, và CD `build`).
- **Ngưỡng mặc định phù hợp với ổ đĩa `78 GB` hiện tại:**
  - `MIN_FREE_DISK_GB="10"` (cảnh báo khi `< 15 GiB`) cho job Rust test / clippy.
  - `MIN_FREE_DISK_GB="12"` + `CHECK_DOCKER_ROOT="true"` (cảnh báo khi `< 17 GiB`) cho `container-security`, `e2e-browser`, và CD `build`.
  - Script **chỉ đọc (`df -Pk`) và fail-fast nếu dưới ngưỡng**; tuyệt đối không tự ý chạy `docker prune` trong lúc job khác có thể đang dùng hoặc chạm tới dữ liệu Dev/Prod.

### 6.2. Đánh giá nhu cầu nâng dung lượng ổ đĩa từ `78 GB` lên `120–150 GB`

Ước tính mức chiếm dụng thực tế trên VM `100.74.1.52`:

| Thành phần trên VM `100.74.1.52` | Ước tính thực tế |
|---|---:|
| OS + logs + swapfile `4 GiB` | ~8–12 GB |
| Production (`/opt/fcajdn-page`, Postgres/MinIO data, >= 3 app images, backups) | ~12–22 GB |
| Dev (`/opt/fcajdn-page-dev`, `devci` rootless Docker, >= 3 images, Postgres/MinIO dev) | ~8–14 GB |
| `gh-ci`: runner `_work` + Cargo registry + Rust `target/` + Playwright Chromium | ~8–15 GB |
| `gh-ci`: Rootless Docker images (`postgres`, `minio`, `mailpit`, `trivy`, base `rust`/`debian`) + BuildKit cache | ~12–22 GB |
| **Tổng cộng khi hoạt động ổn định** | **~48–85 GB** |

**Kết luận:** Với ổ `78 GB`, hệ thống vẫn chạy được nếu giữ ngưỡng `check-disk-space.sh` (`10–12 GiB`) và chạy timer dọn dẹp hàng tuần cho `gh-ci`, nhưng **biên an toàn rất mỏng** khi Production DB/backups tăng hoặc nhiều nhánh build liên tiếp. **Khuyến nghị nâng ổ đĩa VM lên `120–150 GB`** sau khi đo `df -h` và `docker system df` thực tế trong 1–2 tuần đầu vận hành.

### 6.3. Dọn dẹp định kỳ an toàn (CHỈ phạm vi `gh-ci`)

Tạo user systemd timer dưới user `gh-ci` để dọn cache quá hạn **chỉ trong Docker daemon rootless và workspace của `gh-ci`** (không bao giờ chạy với `root` hay `devci`):

```bash
# Chạy dưới user gh-ci:
mkdir -p ~/.config/systemd/user

cat > ~/.config/systemd/user/ci-housekeeping.service <<'EOF'
[Unit]
Description=Clean stale CI Buildx/Docker caches for gh-ci only

[Service]
Type=oneshot
Environment=XDG_RUNTIME_DIR=%t
Environment=DOCKER_HOST=unix://%t/docker.sock
ExecStart=/usr/bin/docker builder prune --force --filter "until=168h"
ExecStart=/usr/bin/docker image prune --force --filter "until=168h"
ExecStart=/bin/sh -c 'find "%h/actions-runner/_work/_temp" -mindepth 1 -mtime +3 -delete 2>/dev/null || true'
EOF

cat > ~/.config/systemd/user/ci-housekeeping.timer <<'EOF'
[Unit]
Description=Weekly housekeeping for gh-ci runner

[Timer]
OnCalendar=Sun *-*-* 04:00:00
Persistent=true

[Install]
WantedBy=timers.target
EOF

systemctl --user daemon-reload
systemctl --user enable --now ci-housekeeping.timer
```

Giới hạn dung lượng journald hệ thống (tránh log systemd chiếm đầy `/var/log/journal`):

```bash
sudo mkdir -p /etc/systemd/journald.conf.d
sudo tee /etc/systemd/journald.conf.d/size-limit.conf >/dev/null <<'EOF'
[Journal]
SystemMaxUse=500M
MaxRetentionSec=14day
EOF
sudo systemctl restart systemd-journald
```

---

## 7. Bảo mật & Giới hạn Gói GitHub Pro Cá nhân

* **Không có Runner Groups:** Repo `hungxqt/fcajdn-page` thuộc tài khoản cá nhân (GitHub Pro), không nằm trong GitHub Organization/Enterprise nên không có tính năng Runner Groups.
* **Biện pháp thay thế nhiều lớp:**
  1. **Giữ repo ở trạng thái `private`** và tắt forking nếu không cần cộng tác viên ngoài.
  2. **Định tuyến PR không đáng tin cậy ra khỏi `fcajdn-ci`:** Trong [ci.yaml](../../.github/workflows/ci.yaml), mọi PR có `head.repo.full_name != github.repository` hoặc tác nhân `dependabot[bot]` đều bị đẩy sang `ubuntu-latest` (ephemeral), không bao giờ chạy trên VM `100.74.1.52`.
  3. **Tách GitHub Environments & Secrets:** Chỉ job `deploy` (chạy trên `fcajdn-dev` hoặc `fcajdn-production`) gắn `environment: dev` / `environment: production`. Các job trên `fcajdn-ci` (`ci.yaml`, `build`, `publish_verified`, `publish_latest`) **không gắn Environment**, nên secrets `DEV_*` hay secrets Production không bao giờ đi vào `gh-ci`.
  4. **Branch Policy & Required Reviewers:**
     - `dev` Environment giới hạn branch `develop`; `production` Environment giới hạn branch `main` (khuyến nghị bật thêm *Required reviewers* trên Environment `production` tại **Settings -> Environments -> production**).
     - Trên **Settings -> Branches**, cấu hình branch protection cho `main` (và `develop`) yêu cầu các status check CI bắt buộc (`Format`, `Clippy`, `Frontend`, `Test`, `Dependency audit`, `Container security scan`, `Browser E2E (Playwright)`) và review trước khi merge.
  5. **Tách cache & builder giữa CI và Release:**
     - `container-security` dùng builder `fcajdn-ci-builder` và đọc-chỉ `scope=event-platform-ci`.
     - CD `build` dùng builder `fcajdn-release-dev` / `fcajdn-release-prod` và cache `scope=event-platform-dev` / `scope=event-platform-prod`, đồng thời chỉ chạy khi `github.event_name` là `push`/`workflow_dispatch` trên đúng `refs/heads/<target_branch>`.
     - *Ghi chú minh bạch:* Khi chạy chung 1 instance `gh-ci`, mọi PR cùng repo (từ nhánh nội bộ đáng tin cậy) và job CD `build` dùng chung 1 daemon Docker rootless của `gh-ci`. Khi tách sang máy/runner riêng trong tương lai, bạn có thể tách hẳn `fcajdn-ci` (PR) và `fcajdn-builder` (release) nếu cần.

---

## 8. Giám sát & Xử lý Sự cố

### Lệnh kiểm tra nhanh trên VM

```bash
# Trạng thái 3 runner services
systemctl status 'actions.runner*' --no-pager

# Log live của fcajdn-ci
sudo journalctl -u actions.runner.hungxqt-fcajdn-page.fcajdn-ci.service -f

# Tài nguyên realtime theo slice (so sánh system/prod vs devci vs gh-ci)
systemd-cgtop --depth=2

# Kiểm tra memory pressure / OOM events của slice CI
CI_UID="$(id -u gh-ci)"
cat "/sys/fs/cgroup/user.slice/user-${CI_UID}.slice/memory.events"

# Kiểm tra container trong rootless Docker của gh-ci
sudo -u gh-ci XDG_RUNTIME_DIR=/run/user/${CI_UID} \
  DOCKER_HOST=unix:///run/user/${CI_UID}/docker.sock docker ps -a
```

### Sự cố thường gặp

| Triệu chứng | Nguyên nhân & Cách khắc phục |
|---|---|
| `check-disk-space.sh` fail với `Insufficient free disk space` | Dung lượng trống dưới `10 GiB` (hoặc `12 GiB` cho Docker build). Chạy `ci-housekeeping.service` dưới user `gh-ci`, kiểm tra `df -h`, hoặc mở rộng ổ đĩa lên 120–150 GB. |
| `Cannot connect to the Docker daemon` trên `fcajdn-ci` | Kiểm tra `loginctl show-user gh-ci -p Linger` (`Linger=yes`), kiểm tra `user@${CI_UID}.service` và `DOCKER_HOST` trong systemd override. |
| `services:` Postgres/MinIO/Mailpit báo cổng đang bận | Có 2 job đang chạy song song hoặc container cũ sót lại từ lần runner bị kill ngang. Đảm bảo chỉ có **1** runner `fcajdn-ci` đăng ký, và xóa container mồ côi trong rootless Docker của `gh-ci`. |
| Playwright báo thiếu thư viện hệ thống (`libnss3`, `libgbm1`, ...) | Chạy lại 1 lần `sudo npx --yes playwright@latest install-deps chromium` bằng tài khoản admin trên VM. |
| Job CI bị kill (exit code `137`) | Chạm `MemoryMax` của `user-${CI_UID}.slice`. Kiểm tra `memory.events` (`oom_kill`), tăng RAM VM hoặc giảm `CARGO_BUILD_JOBS` / `NODE_OPTIONS` nếu cần. |

---

## 9. Chuyển `fcajdn-ci` sang VM Riêng hoặc Ephemeral Runner Trong Tương lai

Toàn bộ job trong [ci.yaml](../../.github/workflows/ci.yaml), [cache-warm.yml](../../.github/workflows/cache-warm.yml), [cache-cleanup.yml](../../.github/workflows/cache-cleanup.yml) và job `build` / `publish_*` trong [reusable-deploy.yml](../../.github/workflows/reusable-deploy.yml) **không phụ thuộc IP, hostname hay đường dẫn riêng của VM `100.74.1.52`**.

Để chuyển sang VM mới mà **không cần sửa workflow**:

1. Dựng VM CI mới (khuyến nghị >= 4 vCPU, 16 GiB RAM, 100+ GB SSD), cài Docker, `gh`, `rustup` 1.95.0, Playwright system deps theo Mục 3.
2. Đăng ký runner mới với labels `self-hosted,linux,ci` (tên ví dụ `fcajdn-ci-vm2`).
3. Trên VM cũ `100.74.1.52`, dừng service runner cũ (`sudo systemctl disable --now actions.runner.hungxqt-fcajdn-page.fcajdn-ci.service`) — không dừng ngay trước khi runner mới online nếu cần liên tục.
4. Chạy thử 1 PR test + 1 deploy Dev để xác nhận runner mới nhận job và pass toàn bộ.
5. Sau khi ổn định, deregister runner cũ trên GitHub UI và dọn thư mục `/home/gh-ci` trên VM `100.74.1.52`.

---

## 10. Trạng thái Hiện hành, Chuyển đổi (`CI_RUNNER_MODE`) & Rollback

### 10.1. Trạng thái đang vận hành & kết quả thử nghiệm thực tế trên VM `5.8 GiB`

* **Chế độ đang kích hoạt trên repo `hungxqt/fcajdn-page`:** `CI_RUNNER_MODE=github-hosted` (các job CI, cache và CD `build` / `publish_verified` / `publish_latest` đang chạy tạm trên `ubuntu-latest`; `plan` và `deploy` vẫn chạy trên `fcajdn-dev` và `fcajdn-production`).
* **Runner `fcajdn-ci` đã được cài đặt sẵn sàng trên VM `100.74.1.52`:**
  * User `gh-ci` (`UID 1004`), thư mục `/home/gh-ci/actions-runner`, Rootless Docker `29.10.1` + Buildx `v0.39.1`, Rust `1.95.0`, `gh 2.107.0`, Playwright OS dependencies.
  * Slice `/etc/systemd/system/user-1004.slice.d/limits.conf` hiện hiệu chỉnh an toàn theo **5.8 GiB RAM thực đo hiện tại**: `MemoryHigh=2560M`, `MemoryMax=3584M`, `MemorySwapMax=3G`, `CPUWeight=50`, `CPUQuota=200%`, `IOWeight=50`, `TasksMax=4096`.
* **Kết quả chạy thử PR `#105` (run `49725570341`) ở mức 5.8 GiB RAM:**
  * **Hoạt động đúng:** `Detect changed areas` pass trong `17s`; Rootless Docker `services:` (`postgres`, `minio`, `mailpit`), MinIO `--network container`, `check-disk-space.sh`, Playwright Chromium không cần `sudo` đều khởi chạy đúng; `oom_kill=0` và cả 7 container Production giữ nguyên trạng thái `healthy`.
  * **Giới hạn RAM 5.8 GiB:** Dưới trần `MemoryHigh=2560M` / `MemoryMax=3584M`, compile lạnh toàn bộ Rust test targets phải swap (dùng ~2.1 GiB swap) nên `Test (other integration tests)` chạm ngưỡng `30m` và `Browser E2E (Playwright)` fail.
* **Các bước bật lại `fcajdn-ci` sau khi nâng cấp VM lên `16 GiB RAM`:**
  1. Nâng RAM VM lên `16 GiB` (giữ `4 GiB` swap).
  2. Cập nhật `/etc/systemd/system/user-1004.slice.d/limits.conf` lên `MemoryHigh=6G`, `MemoryMax=8G`, `MemorySwapMax=4G` rồi chạy `sudo systemctl daemon-reload`.
  3. Chuyển flag về `self-hosted` bằng lệnh `gh variable set CI_RUNNER_MODE --repo hungxqt/fcajdn-page --body self-hosted`.

### 10.2. Bật/tắt giữa `fcajdn-ci` và GitHub-hosted (`ubuntu-latest`) không cần sửa code

Workflow hỗ trợ GitHub Repository Variable **`CI_RUNNER_MODE`** trên [ci.yaml](../../.github/workflows/ci.yaml), [cache-warm.yml](../../.github/workflows/cache-warm.yml), [cache-cleanup.yml](../../.github/workflows/cache-cleanup.yml), [deploy.yml](../../.github/workflows/deploy.yml) và [deploy-dev.yml](../../.github/workflows/deploy-dev.yml):

* **Chưa đặt biến hoặc `CI_RUNNER_MODE=self-hosted` (mặc định trong YAML):** Toàn bộ CI/cache và CD `build` / `publish_*` chạy trên `["self-hosted", "linux", "ci"]` (trừ PR từ fork ngoài / `dependabot[bot]` luôn chạy trên `ubuntu-latest`).
* **`CI_RUNNER_MODE=github-hosted` (giá trị đang đặt trên repository):** Chuyển toàn bộ các workload CI/cache và CD `build` / `publish_*` sang `ubuntu-latest` ngay từ lần run tiếp theo (`plan` và `deploy` vẫn giữ nguyên trên `fcajdn-dev` / `fcajdn-production`).

```bash
# Chuyển ngay sang GitHub-hosted runner (cần tài khoản GitHub có phút Actions khả dụng)
gh variable set CI_RUNNER_MODE --repo hungxqt/fcajdn-page --body github-hosted

# Chuyển lại sang self-hosted fcajdn-ci
gh variable set CI_RUNNER_MODE --repo hungxqt/fcajdn-page --body self-hosted
```

*(Hoặc chỉnh trực tiếp tại **Settings -> Secrets and variables -> Actions -> Variables** trên GitHub UI.)*

### 10.3. Quy trình Rollback Khi Chuyển Đổi Runner Gặp Sự Cố

1. **Chuyển nhanh toàn bộ job CI/Build về `ubuntu-latest`:** Đặt `CI_RUNNER_MODE=github-hosted` theo Mục 10.2 (có hiệu lực ngay lập tức mà không cần tạo PR).
2. **Tạm ngưng nhận job trên `fcajdn-ci` (không chạm Prod/Dev):**
   ```bash
   sudo systemctl stop actions.runner.hungxqt-fcajdn-page.fcajdn-ci.service
   ```
   *(Lưu ý: nếu `CI_RUNNER_MODE` vẫn là `self-hosted` trong khi `fcajdn-ci` dừng, các workflow mới sẽ ở trạng thái queued cho tới khi bật lại runner hoặc đổi `CI_RUNNER_MODE=github-hosted`.)*
3. **Rollback hoàn toàn cấu hình workflow (nếu cần):** Thực hiện `git revert <commit_merge_PR>` qua một PR vào `main`.
4. **Production & Dev đang chạy trên VM hoàn toàn không bị ảnh hưởng** trong suốt quá trình chuyển flag hay dừng/gỡ `fcajdn-ci` vì khác Unix user, khác systemd slice và khác Docker daemon.
