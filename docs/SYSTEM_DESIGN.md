# Event Management Platform — System Design

> Tài liệu thiết kế kỹ thuật cho giai đoạn MVP. Backend sử dụng Rust Loco Framework.
> Đây là căn cứ triển khai cho backend, database, API, frontend integration, kiểm thử, security review và deployment.

| Thuộc tính | Giá trị |
|---|---|
| Trạng thái | **Implemented & Verified (v1.3 + P6-R + Phase 6, 2026-11-15).** v1.3 thay mô hình Speaker toàn cục của v1.2 bằng mô hình event do Admin quản lý, trong đó Attendee và Speaker là loại tham gia theo từng event; thêm đơn trình bày, duyệt đơn, chương trình công khai và tệp trình bày trên object storage riêng tư; giữ nguyên xác thực, outbox, retry, lease và fencing của v1.2; hoàn tất lộ trình chuyển đổi M1–M5, Vite SPA cùng origin, P6-R và tích hợp Phase 6 trên nhánh `main`. Chi tiết ở "Lịch sử phiên bản" bên dưới |
| Ngày | 2026-11-15 (bản thiết kế v1.3 ngày 2026-11-14; hiện thực & kiểm chứng hoàn tất 2026-11-15) |
| Phạm vi | MVP |
| Đường cơ sở hiện thực | `main` (2026-11-15): **Đã hiện thực và kiểm chứng đầy đủ** mô hình v1.3 (Milestones M1–M5), Vite + React SPA cùng origin, P6-R và tích hợp Phase 6 trên nền đường cơ sở lịch sử v1.2 (`3a495eb`, Phase 1–5) |
| Phiên bản Loco tham chiếu | `loco-rs` 1.3.1 (phát hành 2026-11-05). Hành vi queue/mailer/storage đối chiếu với mã nguồn tại tag `v1.3.1` (commit `3ddc279`) của https://github.com/loco-rs/loco. Bản v1.0 tham chiếu `master` tại commit `0fce092`; các file liên quan không khác về hành vi đã dùng. |
| Thành phần đi kèm Loco 1.3.1 | SeaORM 2.0, Axum 0.8, sqlx 0.9, lettre 0.11, OpenDAL (`storage_aws_s3`), Rust MSRV 1.94 (dự án dùng 1.95.0) |

**Lịch sử phiên bản**

| Phiên bản | Ngày | Trạng thái | Thay đổi chính |
|---|---|---|---|
| v1.0 | 2026-11-12 | Đã review | Thiết kế MVP ban đầu: Speaker toàn cục, event do Speaker sở hữu, transactional outbox, fan-out email |
| v1.1 | 2026-11-12 | Đã review | Sửa fan-out, retry/lease, email xác thực, race thu hồi Speaker |
| v1.2 | 2026-11-12 (kết quả Phase 1–5 ghi bổ sung tới 2026-11-14 ở 0.4–0.8) | Đã hiện thực ở Phase 1–5 (lịch sử cơ sở) | Email worker không tiêu lease khi chờ rate limiter, chặn job email xác thực lỗi thời bằng request generation, làm rõ ngữ nghĩa `fanout_upper_bound`, tách rõ phạm vi test `ForegroundBlocking` và `BackgroundQueue` |
| v1.3 | 2026-11-14 (hiện thực & kiểm chứng hoàn tất 2026-11-15) | **Implemented & Verified** | Chỉ Admin quản lý event; vai trò nền tảng chỉ còn `user`, `admin`; Speaker và Attendee là loại tham gia theo event (`event_participations`, `speaker_submissions`, `speaker_submission_files`); nhiều Speaker đã duyệt mỗi event, giới hạn Speaker tùy chọn; tệp trình bày PDF/PPTX qua URL ký trước; Vite SPA cùng origin do Loco phục vụ, bỏ giả định frontend khác origin và CORS của API; hoàn tất chuyển đổi M1–M5, P6-R và tích hợp Phase 6; ADR-017 đến ADR-024; Q31 đến Q46, V18 đến V26 đã xác minh |

**Quy ước trong tài liệu**

- **[Loco]**: tính năng framework cung cấp sẵn, đã được kiểm tra trong tài liệu hoặc mã nguồn Loco 1.3.1.
- **[App]**: thành phần ứng dụng phải tự phát triển.
- **[Verify]**: điểm cần xác minh bằng spike hoặc test trước khi chốt triển khai (V1–V26 đều đã xác minh tính đến 2026-11-15; xem 18.3).
- **[Target]**: mục tiêu thiết kế định lượng, chưa phải cam kết, cần được Product/Ops xác nhận.
- **Hiện trạng v1.2**: phần mô tả những gì đã hiện thực trên `main` tại thời điểm trước chuyển đổi (`3a495eb`, Phase 1–5, mô hình Speaker toàn cục). Đây là lịch sử và đường cơ sở chuyển đổi.
- **Đích v1.3**: thiết kế mục tiêu của v1.3, **nay đã được hiện thực và kiểm chứng đầy đủ trên `main` (2026-11-15)** qua các Phase M1–M5, P6-R và Phase 6. Các đoạn văn lịch sử trong thân tài liệu viết ở thời điểm thiết kế (2026-11-14) được giữ nguyên để bảo toàn ngữ cảnh đối chiếu với Hiện trạng v1.2.
- **Chuyển đổi**: thay đổi để đi từ hiện trạng v1.2 tới đích v1.3, theo các Phase M1–M5 ở 16.4 và kế hoạch đầy đủ ở 16.3 (đã hoàn thành 2026-11-15).
- Mọi route trong tài liệu (trừ `/_ping`, `/_health`, `/_readiness`) là route của ứng dụng, không phải route mặc định của Loco. Route ở danh mục 8.2 (API-01 đến API-48) là route đích; route v1.2 được đánh số `#1` đến `#45` và chỉ xuất hiện trong ngữ cảnh Hiện trạng v1.2 hoặc Chuyển đổi.

---

## Mục lục

0. [Kết quả kiểm tra framework và repository](#0-kết-quả-kiểm-tra-framework-và-repository)
1. [System Overview](#1-system-overview)
2. [Functional Requirements](#2-functional-requirements)
3. [Non-Functional Requirements](#3-non-functional-requirements)
4. [System Architecture](#4-system-architecture)
5. [Backend Architecture](#5-backend-architecture)
6. [Database Design](#6-database-design)
7. [Authentication & Authorization](#7-authentication--authorization)
8. [REST API Design](#8-rest-api-design)
9. [Business Workflows](#9-business-workflows)
10. [Background Jobs & Email Architecture](#10-background-jobs--email-architecture)
11. [Security Architecture](#11-security-architecture)
12. [Error Handling & Reliability](#12-error-handling--reliability)
13. [Configuration & Environment](#13-configuration--environment)
14. [Deployment Architecture](#14-deployment-architecture)
15. [Testing Strategy](#15-testing-strategy)
16. [Development Roadmap](#16-development-roadmap)
17. [Architecture Decision Records](#17-architecture-decision-records)
18. [Assumptions & Open Questions](#18-assumptions--open-questions)
19. [Phụ lục](#19-phụ-lục)

---

## 0. Kết quả kiểm tra framework và repository

Mục này ghi lại hiện trạng của repository và các sự thật về Loco mà thiết kế dựa vào. 0.1, 0.9 và 0.10 mô tả đường cơ sở thực tế mà v1.3 phải tôn trọng. 0.4 đến 0.8 là **Hiện trạng v1.2** dưới dạng lịch sử kết quả Phase 1–5: các dòng nói về Speaker toàn cục, `speaker_applications`, `speaker_profiles`, `events.speaker_id`, `event_registrations` hay `revoke-speaker` mô tả những gì đã hiện thực trên `main`, không phải thiết kế đích; cách thay chúng nằm ở 16.3.

### 0.1. Repository hiện tại

**Trạng thái hiện thực v1.3 trên `main` (2026-11-15 — Implemented & Verified).** Toàn bộ lộ trình chuyển đổi v1.3 (Milestones M1–M5), ứng dụng frontend Vite + React SPA cùng origin, bước đánh giá lại P6-R và tích hợp Phase 6 đã được hiện thực và kiểm chứng đầy đủ trên nhánh `main`:

| Thành phần | Hiện trạng đã hiện thực & kiểm chứng trên `main` (v1.3 + P6-R + Phase 6, 2026-11-15) | Đường cơ sở lịch sử v1.2 trước chuyển đổi (commit `3a495eb`, 2026-11-14) |
|---|---|---|
| Workspace Cargo | `event_platform`, `migration` và `tests_e2e`; `loco-rs = "=1.3.1"` với `auth`, `cli`, `with-db`, `cache_inmem`, `worker`, `db-postgres`, `compression`, `generators`, `mailer`, **`storage_aws_s3`** (OpenDAL, tổng 526 crate trong `Cargo.lock`, `cargo audit` và `cargo deny check` sạch); `rust-toolchain.toml` ghim Rust 1.95.0 | `event_platform` và `migration`; chưa bật `storage_aws_s3` (471 crate) |
| Migration | **11 file** theo thứ tự forward-only: 6 file cơ sở v1.2 (`m20220101_000001_users` đến `m20261230_000001_notifications`) cộng 5 file chuyển đổi v1.3: `m20261301_000001_event_participations` (M1), `m20261302_000001_backfill_speakers` (M2), `m20261303_000001_transition_user_roles` (M3), `m20261304_000001_speaker_submission_files` (M4), `m20261305_000001_contract_legacy_speaker` (M5) | 6 file (`m20220101_000001_users`, `m20261201_000001_extend_users`, `m20261215_000001_speakers`, `m20261220_000001_events`, `m20261225_000001_event_registrations`, `m20261230_000001_notifications`) |
| Mã ứng dụng | 10 controller (`auth`, `me`, `events`, `registrations`, `speaker_submissions`, `notification_preferences`, `admin_events`, `admin_speaker_submissions`, `admin_users`, `admin_notifications`) + `api_fallback_routes()` (`/api` và `/api/{*rest}` trả JSON `404`); các service v1.3 (`events`, `registrations`, `speaker_submissions`, `submission_files`, `identity`, `outbox`, `email_notifications`, `ops`, ...); 3 worker (`AuthEmailWorker`, `OutboxDispatchWorker`, `SendEmailNotificationWorker`); **8 task** (thêm `submission_file_cleanup`); `authz` với `Role { User, Admin }` và các policy tham gia theo event | 12 controller, 14 service, 3 worker, 7 task, `authz` với `Role { User, Speaker, Admin }` và các controller/service miền Speaker toàn cục (`speakers`, `speaker_applications`, `admin_speaker_applications`, `me_events`) |
| API | **48 endpoint** của danh mục đích v1.3 (`API-01` đến `API-48`, mục 8.2) kèm các alias tương thích tệp trình bày, cộng `/api/{*rest}` JSON 404 fallback và `/_ping`, `/_health`, `/_readiness` | 45 endpoint của danh mục v1.2 (`#1` đến `#45`, ánh xạ sang v1.3 ở 16.3.5) cộng `/_ping`, `/_health`, `/_readiness` |
| Test | **147 unit test** (`src/lib.rs`, 1 `ignore`), **404 integration test** (`tests/mod.rs`, gồm **7 test MinIO thật** tại `tests/requests/submission_files.rs` chạy với service container `minio` ở `.github/workflows/ci.yaml`), và **312 E2E test** (`tests_e2e/main.rs`, gồm kiểm thử storage/MinIO tại `f15_to_f19_storage.rs` & `b15_to_b19_storage.rs`) — 0 cảnh báo (`clippy -D warnings`) | 133 unit test (1 `ignore`) và 465 integration test trên mô hình v1.2 |
| Triển khai | `Dockerfile` multi-stage (Node 22 build SPA `frontend/dist` + Rust 1.95.0 build `--locked`), `docker-compose.yml` (dev: Postgres, Mailpit, MinIO + `minio-init`), `.github/workflows/ci.yaml` (`test` job có service `postgres`, `mailpit`, `minio` tạo bucket `event-platform-test`), `deploy/` (compose production tách mạng `edge`/`backend`, biến `STORAGE_*`, nginx cùng origin, `harden.sql` bảo vệ bảng v1.3 và đóng băng bảng v1.2, `release.sh`, `smoke.sh` kiểm tra 1–11, `backup.sh`, `restore.sh`, bộ k6 load test v1.3 5 kịch bản gồm `contended_speaker_approval.js` & `file_upload_lifecycle.js`, `queries.sql` Queries 1–8) | `Dockerfile` chưa có bước build SPA và storage; `deploy/` mã hóa một số bảng và route v1.2 |
| Tài liệu | `docs/SYSTEM_DESIGN.md` (tài liệu này), `docs/SYSTEM_DESIGN_v1.3_REVIEW.md`, `docs/UI_DESIGN/`, `docs/security-review.md` (kèm mục rà soát chênh lệch v1.3 + P6-R), `docs/load-test-report.md`, `docs/runbooks/*` (`db-restore.md`, `go-live-checklist.md`, ...) | `docs/SYSTEM_DESIGN.md`, `docs/UI_DESIGN/`, `docs/security-review.md`, `docs/load-test-report.md`, `docs/runbooks/*` (mức v1.2) |
| Frontend | **Đã hiện thực:** Vite + React + TypeScript SPA tại `frontend/`, được build vào `frontend/dist` và phục vụ cùng origin bởi middleware `static` của Loco (`ADR-024`); API tắt hoàn toàn CORS ở production (`config/production.yaml`); CSP nghiêm ngặt cho phép `connect-src 'self' <STORAGE_PUBLIC_ORIGIN>` | **Chưa có mã frontend**; cấu hình còn CORS cho `FRONTEND_ORIGIN` và chưa bật middleware `static` |

Bản v1.2 của mục này từng ghi rằng workspace trống; từ v1.3, mọi thay đổi đã đi qua kế hoạch chuyển đổi từ hệ thống đang chạy (16.3), migration chỉ tiến và không xóa dữ liệu đã lưu khi chưa có chiến lược chuyển dữ liệu (ADR-023). Đường cơ sở v1.2 tại `3a495eb` được giữ lại làm ngữ cảnh lịch sử ở 0.4–0.8.

### 0.2. Các sự thật về Loco 1.3.1 mà thiết kế dựa vào

| # | Sự thật | Nguồn kiểm tra | Hệ quả thiết kế |
|---|---|---|---|
| F1 | Postgres queue (`queue.kind: Postgres`) lưu job trong bảng `pg_loco_queue`, bảng này được Loco tự tạo và tự nâng cấp khi boot. | `docs/how-to/choose-queue-backend`, `src/bgworker/pg.rs` | Không viết migration cho bảng queue. |
| F2 | Queue dùng **pool sqlx riêng** (`queue.uri`), tách khỏi connection SeaORM. Không có API enqueue trong cùng transaction SeaORM. | `src/bgworker/pg.rs`, `src/bgworker/sql.rs` | Rủi ro dual-write là có thật. Cần transactional outbox (xem 10.3). |
| F3 | Từ 1.3.0, worker có `max_retries()` và `retry_backoff()` (mặc định `0` và 5 s). Khi `perform` trả `Err` và worker có policy, Postgres/SQLite queue tăng `pg_loco_queue.attempts`; nếu `attempts <= max_retries` thì đặt lại `queued` với `run_at = now + backoff · 2^(attempts−1)` (tối đa 1 giờ), ngược lại đánh dấu `failed`. Tổng số lần chạy tối đa là `max_retries + 1`. `Queue::register_with_retry_policy` đặt policy lúc runtime. Retry chỉ áp dụng ở `BackgroundQueue`. | `CHANGELOG.md` mục 1.3.0; `src/bgworker/sql.rs` (`handle_failure`), `src/bgworker/pg.rs` (`record_attempt`, `retry_job`), `src/bgworker/mod.rs` (`RetryPolicy::delay`) | Chỉ `AuthEmailWorker` dùng retry của Loco. Worker có bảng trạng thái riêng (outbox, email thông báo) đặt `max_retries = 0`; lịch retry do database quản lý (10.4, ADR-013). |
| F4 | `perform_later_unique(ctx, args, key)` chống trùng job **chỉ khi job cùng key còn ở trạng thái `queued`** (partial unique index `WHERE status = 'queued'`). Job đang `processing` không chặn job mới. `perform_later_unique` luôn enqueue với priority mặc định (truyền `None`); muốn đặt priority cho unique job phải gọi `Queue::enqueue_unique(class, queue, args, tags, priority, key)` qua `ctx.queue_provider`. | `src/bgworker/pg.rs` (`enqueue_unique`), `src/bgworker/mod.rs` (`perform_later_unique`, `Queue::enqueue_unique`) | Unique job chỉ giảm trùng ở tầng queue. Idempotency thật nằm ở bảng ứng dụng. |
| F5 | `queue.reaper` (opt-in) requeue job ở `processing` có `pg_loco_queue.updated_at` cũ hơn `age_minutes`. Khi reaper bật, job đang chạy gửi heartbeat mỗi `age_minutes / 4`, heartbeat **chỉ** cập nhật `pg_loco_queue.updated_at`, không biết gì về bảng của app. Requeue bởi reaper không tăng `attempts`. `queue.retention` (opt-in) xóa job đã xong. | `docs/how-to/choose-queue-backend`; `src/bgworker/sql.rs` (`heartbeat_every`, `run_with_heartbeat`), `src/bgworker/pg.rs` (`heartbeat`) | Bật cả hai. Lease của `outbox_events`/`email_notifications` là cơ chế riêng của app, không dựa vào heartbeat của Loco. |
| F6 | Mailer chỉ hỗ trợ SMTP (lettre). `Mailer::mail*` enqueue `MailerWorker` với payload là toàn bộ `Email` đã render (`subject`, `text`, `html`), lưu ở `pg_loco_queue.task_data`. `MailerWorker` được Loco tự đăng ký, **không có retry**. Có `Mailer::deliver_now` để gửi đồng bộ. | `src/mailer/mod.rs`, `src/boot.rs` | Không dùng `Mailer::mail*` cho email chứa token: nội dung có link chứa token plaintext sẽ nằm trong bảng queue tới khi retention xóa. Mọi email của app gửi bằng `deliver_now` bên trong worker của app. SES dùng qua SMTP interface. |
| F7 | `mailer.smtp.tls`: `starttls` / `implicit` / `none`. `mailer.stub: true` ghi nhận email thay vì gửi. | `docs/reference/configuration#mailer` | Dev dùng Mailpit, test dùng stub, prod dùng SES SMTP. |
| F8 | `EmailHeaders` chỉ hỗ trợ `References`, `In-Reply-To`, `Message-ID`. | `src/mailer/mod.rs`, `email_sender.rs` | Không đặt được header `List-Unsubscribe` qua Loco mailer. Link hủy đăng ký nằm trong nội dung email. |
| F9 | JWT: HS512 mặc định, `auth.jwt.secret` phải là base64, `expiration` tính bằng giây. Claims gồm `pid`, `exp` và map custom claims. Không có refresh token, không có `iat`. Extractor `auth::JWT` và `auth::JWTWithUser<T>`. Vị trí token: `Bearer` / `Query` / `Cookie`. | `docs/how-to/jwt-auth`, `src/auth/jwt.rs` | Thêm custom claim `tv` (token version) để thu hồi token. |
| F10 | Password hashing: `loco_rs::hash::hash_password` / `verify_password` dùng Argon2id. | `docs/how-to/hash-passwords` | Dùng nguyên. |
| F11 | Starter auth (`src/controllers/auth.rs`) có route `/api/auth/register`, `/verify/{token}`, `/login`, `/forgot`, `/reset`, `/current`, `/magic-link`, `/resend-verification-mail`. Login của starter **không** chặn tài khoản chưa xác minh email. Token xác minh và reset được lưu **plaintext**. Token xác minh email không có hạn. | `loco-new/base_template/src/controllers/auth.rs`, `src/models/users.rs` | Giữ model, sửa controller/route và quy tắc (xem mục 7). |
| F12 | Bảng `users` của starter: `id` (BIGINT), `pid` (UUID, **không unique**), `email` (unique), `password`, `api_key` (unique), `name`, `reset_token`, `reset_sent_at`, `email_verification_token`, `email_verification_sent_at`, `email_verified_at`, `magic_link_token`, `magic_link_expiration`, `created_at`, `updated_at`. | `loco-new/base_template/migration/src/m20220101_000001_users.rs` | Tái sử dụng, chỉ bổ sung cột. |
| F13 | Không có middleware rate limiting tích hợp. Có `cors`, `limit_payload`, `timeout_request`, `secure_headers`, `request_id`, `logger`, `catch_panic`, `remote_ip`, `etag`, `compression`, `static`, `fallback`. | `docs/reference/middleware` | Rate limit đặt ở reverse proxy + giới hạn trong DB cho từng tài khoản. |
| F14 | Lỗi `loco_rs::Error` map ra HTTP với body `ErrorDetail { error, description, errors }`. `Error::CustomError(StatusCode, ErrorDetail)` cho status tùy biến. | `docs/reference/errors` | Chuẩn hóa error response theo đúng shape `ErrorDetail`. |
| F15 | Pagination: `PaginationQuery { page (1-based, mặc định 1), page_size (mặc định 25) }`, `PagerMeta { page, page_size, total_pages, total_items }`. Loco không giới hạn `page_size` tối đa. | `docs/reference/query-pagination` | App tự giới hạn `page_size <= 100`. |
| F16 | Health route có sẵn: `/_ping`, `/_health`, `/_readiness`. | `src/controller/monitoring.rs` | Dùng cho load balancer. |
| F17 | Scheduler: chạy task hoặc shell command theo cron (UTC) hoặc cú pháp tiếng Anh; mỗi lần chạy tạo **subprocess**. Chạy bằng `cargo loco scheduler` hoặc `start --worker --scheduler`. | `docs/how-to/schedule-jobs`, `docs/reference/cli` | Dùng cho sweep outbox, đánh dấu event `completed`. Tần suất tối thiểu hợp lý là theo phút. |
| F18 | `cargo loco start --worker` chạy worker riêng; `--server-and-worker` chạy chung. Test config mặc định dùng `workers.mode: ForegroundBlocking`. | `docs/how-to/add-worker` | Production tách process API và worker. |
| F19 | `database.auto_migrate` có trong config; template production mặc định `DB_AUTO_MIGRATE=true`. | `loco-new/base_template/config/production.yaml.t` | Production đặt `DB_AUTO_MIGRATE=false`, migrate như một bước release. |
| F20 | `ColType::PkAuto` tạo PK `BIGINT` auto-increment; `create_table` tự thêm `created_at`, `updated_at` kiểu `timestamptz` mặc định `now()`. DSL không có CHECK constraint hay partial index. | `docs/reference/schema-dsl`, `src/schema.rs` | CHECK, partial index, FK action viết bằng SQL thô trong migration. |
| F21 | API enqueue công khai (`perform_later*`, `QueueProvider::enqueue`, `Queue::enqueue_unique`) **không có tham số `run_at`**: job luôn chạy ngay khi được dequeue. Dequeue lấy `status = 'queued' AND run_at <= NOW()` theo `priority DESC, run_at, id`, `FOR UPDATE SKIP LOCKED`. | `src/bgworker/mod.rs`, `src/bgworker/pg.rs` (`dequeue`) | App không hẹn giờ job được qua API của Loco. Thời điểm retry của bảng app được thực thi bằng cột `available_at` + scheduler sweep. |
| F22 | Ở `ForegroundBlocking`, `perform_later*` gọi `perform` ngay và trả lỗi của nó cho người gọi; `perform_later_unique` rơi về `perform_later`. `AppContext.queue_provider` là `Option<Arc<Queue>>` công khai. | `src/bgworker/mod.rs` (`perform_later_with_priority`, `perform_later_unique`), `src/app.rs` | Service phải nuốt lỗi enqueue sau commit (log `warn`) để test và production hành xử giống nhau. |
| F23 | SeaORM `QuerySelect` có `lock_exclusive()` (`FOR UPDATE`), `lock_shared()` (`FOR SHARE`), `lock_with_behavior(...)`. | docs.rs `sea_orm::query::QuerySelect` | Khóa dòng `users` khi kiểm tra quyền trong transaction (7.10). |
| F24 | `loco_rs::hash::random_string(n)` lấy ký tự chữ số từ `rand::rng()` (`rand` 0.9). | `src/hash.rs`, `Cargo.toml` | Token xác thực dùng `OsRng` trực tiếp để không phụ thuộc vào đặc tính của `rand::rng()` (7.5). |
| F25 | Khi retry (`retry_job`) hoặc reaper đưa job về `queued`, Postgres queue dùng `requeue_unless_twin`: nếu đã có job `queued` cùng tên và cùng `unique_key`, job đang xét chuyển sang `cancelled` thay vì `queued`. | `src/bgworker/pg.rs` (`retry_job`, `requeue_unless_twin`, `QUEUED_TWIN`) | Unique key của `AuthEmailWorker` chứa thế hệ yêu cầu, nên job của hai thế hệ không gộp và không huỷ lẫn nhau (10.4.6). |
| F26 | `Storage` của Loco 1.3.1 có `presign_put(path, expire, PresignPutOptions { content_type })` (chỉ `Content-Type` được ký, không có tùy chọn độ dài nội dung), `presign_get(path, expire)` (không có tùy chọn response header), `stat` (trả `content_length`, `etag`), `download_stream`, `delete`. Driver S3 qua feature `storage_aws_s3` (OpenDAL), endpoint tùy biến được (tương thích MinIO). **Không có API POST policy.** Driver bộ nhớ (`mem`) luôn được biên dịch. | `src/storage/mod.rs`, `src/storage/drivers/mod.rs`, `src/storage/drivers/aws.rs` | Tệp trình bày dùng presigned PUT/GET qua `ctx.storage` (4.5, ADR-021); app chưa bật feature storage nào (bật ở M4). Hành vi thực tế với MinIO và S3 là [Verify] V18, V19, V20, V23. |
| F27 | Khối `storage:` trong YAML được deserialize thành `StorageConfig` gắn tag theo `kind` (`Aws` khi có feature `storage_aws_s3`, `Gcp`, `Azure`, `Local`, `Null`; mặc định `Null`); secret bị che trong `Debug`. | `src/config/storage.rs` | Cấu hình storage nằm trong `config/*.yaml` với `get_env` (13.4); dạng YAML chính xác là [Verify] V22. |
| F28 | Middleware `static` (`StaticAssets { enable, must_exist, folder { uri, path }, fallback, precompressed, cache_control }`) mặc định tắt; với `folder.uri: "/"` nó được gắn làm `fallback_service` của router. Middleware `cors` không có trong config thì bị tắt. Middleware `fallback` là middleware riêng. | `src/controller/middleware/static_assets.rs`, `src/controller/middleware/mod.rs`, `src/controller/middleware/fallback.rs` | SPA Vite phục vụ cùng origin bởi `static` (ADR-024, 13.4.3); API không cần CORS. Việc fallback SPA không che 404 JSON của `/api/*` và route health là [Verify] V21. |

### 0.3. Mâu thuẫn trong tài liệu chính thức

- `docs/reference/cli.md` (mục `jobs retry`) vẫn ghi "There is no automatic retry or backoff in any queue driver". Điều này mâu thuẫn với CHANGELOG 1.3.0 và mã nguồn tag `v1.3.1` (`handle_failure` trong `src/bgworker/sql.rs`). Thiết kế tin theo **mã nguồn**. Hành vi đã được xác minh bằng đọc mã nguồn **và** (từ Phase 1, 2026-11-13) bằng integration test trên `BackgroundQueue` thật với PostgreSQL 17: `queue::retry::tc_queue_retry_01_*` và `tc_authmail_01_*` (V1, mục 0.4). Từ v1.1 của tài liệu, chỉ `AuthEmailWorker` phụ thuộc vào cơ chế này.
- `docs/reference/cli.md` ghi `loco new` sinh `version = "1.1"`. Thiết kế yêu cầu **`loco-rs >= 1.3.0, < 1.4`** vì cần retry (cho `AuthEmailWorker`), unique job và heartbeat/reaper như mô tả ở F3–F5. Sau khi `loco new`, phải kiểm tra và sửa `Cargo.toml`. **Đã xác minh ở Phase 1 (V2):** `loco new` 1.3.1 sinh `loco-rs = { version = "1.3", ... }`; dự án ghim `=1.3.1` (mục 0.4).

### 0.4. Kết quả xác minh Phase 1 (2026-11-13)

> **Hiện trạng v1.2.** Kết quả lịch sử của Phase 1 trên mô hình v1.2. Các dòng về Speaker toàn cục, `events.speaker_id` hay `event_registrations` mô tả hiện thực trên `main`; cách thay chúng ở 16.3.

Các mục dưới đây được xác minh bằng mã nguồn `loco-rs` 1.3.1 (tag `v1.3.1`), bằng test tích hợp chạy trên PostgreSQL 17 + Mailpit thật, hoặc bằng chạy server thật. Bằng chứng chi tiết: `.agents/tasks/phase1/verification-notes.md` và `.agents/tasks/phase1/REPORT.md`.

| Mục | Kết quả | Sai khác so với thiết kế và cách xử lý |
|---|---|---|
| Toolchain | Rust 1.95.0, host `x86_64-pc-windows-msvc` build và test được với `loco-rs` 1.3.1 (MSRV 1.94). | `rust-toolchain.toml` chỉ ghi `channel = "1.95.0"`; host triple ghi trong comment để CI Linux dùng được. |
| V2 | `loco new --db postgres --bg queue-postgres --assets none` bỏ qua wizard hoàn toàn: `wizard::start` trả về `Selections` ngay khi đủ 3 cờ, trước câu hỏi template. 3 lựa chọn này chính là template "Rest API (with DB and user auth)". | Wizard **không** hỏi template khi đủ cờ (thiết kế 16 giả định có thể hỏi). `Cargo.toml` sinh ra có `loco-rs` `"1.3"`, không phải `"1.3.1"`; đã sửa thành `=1.3.1`. Generator chỉ ghi vào `<path>/<name>` mới nên kết quả được copy vào repo. |
| V1 | Retry đúng như F3: 4 lần chạy (`max_retries 3`), độ trễ `backoff · 2^(n−1)`, `attempts` đếm lần lỗi, trạng thái cuối `failed`. Đo với backoff 1 s: `run_at` còn 0,99 s / 1,90 s / 3,88 s (kỳ vọng 1 / 2 / 4 s ±0,5 s). | Dòng `failed` còn có khóa `error` trong `task_data` (do Loco gộp vào); chỉ đường thành công có đúng 3 khóa `user_id`, `kind`, `generation`. Giá trị `error` của app là mã cố định (`auth_email_retry:smtp_transient`), không chứa địa chỉ hay token. |
| V3 | Loco và SeaORM **không** tự cập nhật `updated_at`: `timestamps_tz` chỉ đặt `DEFAULT CURRENT_TIMESTAMP`, không có trigger. | App đặt `updated_at` trong `ActiveModelBehavior::before_save` (chỉ khi update) và trong mọi câu SQL thô trên `users`. `update_many` và SQL thô phải tự đặt `updated_at`. |
| V12 | Mọi lỗi JSON, query và validation đi qua `ValidJson`/`ValidQuery` đều trả shape `ErrorDetail` (`invalid_request` 400, `validation_failed` 400, quá cỡ body 413). | Các đường vẫn **không** ở shape `ErrorDetail`: route không tồn tại (404, trang HTML của middleware `fallback`), sai method (405, body rỗng), `timeout_request` (408, body rỗng), JWT hỏng/hết hạn (401, body của Loco `{"error":"unauthorized","description":"You do not have permission to access this resource"}`, vẫn đúng shape `error` + `description`). Axum `Json` mặc định trả 422/415; `ValidJson` gộp về 400 `invalid_request`. Client phân nhánh theo status với 404/405/408. |
| V13 | `Queue::enqueue_unique` gọi qua `ctx.queue_provider` với `AuthEmailWorker::class_name()` được worker đã đăng ký nhận; dòng queue có `name = AuthEmailWorker`, `priority = 100`, `unique_key = auth:<kind>:<user_id>:<generation>`. | `BackgroundWorker::perform_later_unique` truyền priority `None` (lưu `0`), nên `enqueue_auth_email` gọi `Queue::enqueue_unique` trực tiếp (đúng F4). |
| V16 | Retry và reaper dùng `requeue_unless_twin`: chỉ huỷ job khi có job `queued` cùng `name` và cùng `unique_key`. Job của hai thế hệ khác nhau không huỷ lẫn nhau. Requeue của reaper không tăng `attempts`. | Không có sai khác. |
| V5 | `Tera::default()` chỉ autoescape tên file `.html/.htm/.xml`; `html.t` **không** được autoescape. | Mọi giá trị do người dùng nhập trong `html.t` phải dùng `\| escape_html` tường minh (đã làm và có unit test). |
| V6 | `lettre` 0.11.23 có `is_transient`, `is_permanent`, `is_timeout`, `is_tls`; Loco gói lỗi SMTP thành `Error::Smtp`. `Mailer::deliver_now` tự log mọi lỗi gửi ở mức `error` kèm nội dung lỗi (dòng trả lời của server SMTP). | Ứng dụng không chặn được dòng log này; log của chính `AuthEmailWorker` không chứa địa chỉ, link hay token. Server SMTP thật có thể lặp lại địa chỉ người nhận trong dòng trả lời. |
| V8 | `get_env` trong phần tử list YAML hoạt động (CORS `allow_origins` trong `production.yaml`); thiếu biến bắt buộc dừng khởi động và nêu tên biến. Cú pháp scheduler `run every 1 minute` chưa kiểm tra (Phase 5). | — |
| V9 | `secure_headers` (preset `github`) và CORS cùng hoạt động, kể cả preflight `OPTIONS /api/v1/auth/login`. | Ở development, route không tồn tại trả HTML 404 không có header CORS. |
| V10 | `AppContext::into_builder().mailer(EmailSender::smtp(..))` thay mailer cho test được. | `AppContext` là `#[non_exhaustive]`, không dùng được struct-update syntax. |
| `mailer::template` | `loco_rs::mailer::template` là `pub(crate)`; `Template::new_with_shared` (5.8, 10.6) không gọi được từ ứng dụng. | `src/mailers/auth.rs` tự render `subject.t`/`text.t`/`html.t` bằng `tera` 2.x (cùng major với `loco-rs`) và gửi bằng `deliver_now`. Không có lời gọi `Mailer::mail*` nào trong `src/`. |
| Khác | `loco-rs` 1.3.1 tự cài JWT (HMAC trên `hmac` + `sha2`, không có `jsonwebtoken`); claim `tv` nằm trong `claims.claims`. Giới hạn độ dài mật khẩu (12–128) và tên (2–100) là hằng số trong `src/models/users.rs`, không phải `settings` (khác 13.4). `subscribe_event_announcements` được nhận và kiểm tra nhưng chưa lưu (bảng `notification_preferences` thuộc Phase 5). `register` băm mật khẩu trước khi tra email nên email mới và email đã tồn tại tốn thời gian như nhau. | — |

### 0.5. Kết quả Phase 2 (2026-11-13)

> **Hiện trạng v1.2.** Kết quả lịch sử của Phase 2 trên mô hình v1.2. Các dòng về Speaker toàn cục, `events.speaker_id` hay `event_registrations` mô tả hiện thực trên `main`; cách thay chúng ở 16.3.

Bằng chứng chi tiết: `.agents/tasks/phase2/verification-notes.md`, `.agents/tasks/phase2/review-{a,b,c,d}.md` và `.agents/tasks/phase2/REPORT.md`.

| Mục | Kết quả | Sai khác so với thiết kế và cách xử lý |
|---|---|---|
| Kiểu cột mảng | `text[]` cần feature `postgres-array` của SeaORM 2.0.4 (loco-rs chỉ bật `macros` + `runtime-tokio-rustls`). Entity sinh ra: `expertise: Vec<String>`, `links: Json`. | Thêm `postgres-array` vào `sea-orm` trong `Cargo.toml`. |
| Ràng buộc | Vi phạm partial unique index `uq_speaker_applications_one_pending` trả SQLSTATE `23505` với tên constraint là tên index; `CONSTRAINT_ERRORS` ánh xạ sang `409 application_already_pending`. | — |
| `truncate_table` | Loco 1.3.1 cài bằng `delete_many()`, nên `App::truncate` xóa theo thứ tự FK: `speaker_profiles` → `speaker_applications` → `users`. | — |
| Query string | `#[serde(flatten)]` + `serde_urlencoded` không parse được số (`invalid type: string "2", expected u64`). `PageParams` dùng deserializer `lenient_u64` (nhận số hoặc chuỗi số, số âm thành 0 để trả `validation_failed`). | Lỗi `#[validate(nested)]` được gom về tên trường lá (`page_size`), lỗi phần tử list về tên trường cha (`links`, `expertise`). |
| ILIKE | `Expr::col(..).ilike(LikeExpr::new(p).escape('\\'))` của sea-query 1.0.2 sinh `ILIKE ('%ab%' ESCAPE E'\\')`, PostgreSQL từ chối (`42601`). | Dùng SQL hằng `"users"."email" ILIKE $1 ESCAPE chr(92)` qua `Expr::cust_with_values`, giá trị luôn bind; đã kiểm tra số thứ tự placeholder khi kết hợp `role`, `status`, phân trang. |
| Body tùy chọn | `ValidJson` từ chối body rỗng, nên `approve` dùng `OptionalValidJson<T>` mới: body rỗng → giá trị mặc định; body khác rỗng phải là JSON; lỗi 413 giữ shape `ErrorDetail`. | — |
| Thứ tự khóa | Duyệt/từ chối: đơn `FOR UPDATE` → user `FOR UPDATE` → upsert `speaker_profiles`. Gửi đơn và sửa hồ sơ Speaker: user `FOR SHARE` → ghi `speaker_applications` / `speaker_profiles` (bổ sung ở 5.6). | Không có deadlock (TC-SPK-02, approve vs suspend, revoke vs suspend chạy song song nhiều vòng, không có `40P01`). |
| Test | 49 unit + 173 integration pass (3 lần liên tiếp, không flaky), gồm TC-SPK-01, TC-SPK-02, TC-AZ-09, TC-SPK-CON-01 (b), lock timeout → `503` + `Retry-After: 1`. Smoke test end-to-end trên server thật + Mailpit pass. | Phần event của TC-SPK-CON-01 (a), (c) thuộc Phase 3. |
| Phạm vi hoãn | Lý do thu hồi Speaker không được lưu (chưa có cột; chỉ log `reason_len`), xem Q30. `GET /admin/users/{id}` chưa có số đăng ký và số event phụ trách (Phase 3/4). `GET /speakers/{user_id}` chỉ trả `200` khi user hiện là speaker; điều kiện "từng là speaker của event không ở `draft`" thêm ở Phase 3. | Thêm trường vào response sau này không phá tương thích (8.1). Đã bổ sung ở Phase 3 (0.6): `managed_event_count`, điều kiện event không ở `draft`. |

### 0.6. Kết quả Phase 3 (2026-11-13)

> **Hiện trạng v1.2.** Kết quả lịch sử của Phase 3 trên mô hình v1.2. Các dòng về Speaker toàn cục, `events.speaker_id` hay `event_registrations` mô tả hiện thực trên `main`; cách thay chúng ở 16.3.

Bằng chứng chi tiết: `.agents/tasks/phase3/verification-notes.md`, `.agents/tasks/phase3/review-{a,b,c,d}.md` và `.agents/tasks/phase3/REPORT.md`.

| Mục | Kết quả | Sai khác so với thiết kế và cách xử lý |
|---|---|---|
| Schema | Migration `m20261220_000001_events` đúng DDL 19.2 (9 CHECK, `uq_events_pid`, 2 FK RESTRICT, 4 index kể cả partial index). Mọi CHECK được test bằng insert trực tiếp (SQLSTATE `23514` + tên constraint). | — |
| Publish | `events::publish_in_tx` + `after_publish_commit` (không làm gì, chỗ để Phase 5 enqueue `OutboxDispatchWorker`). Chưa có `outbox_events`. | Theo roadmap 16. |
| Khóa | Ghi event: event `FOR UPDATE` → `users` `FOR SHARE` theo `id` tăng dần (actor, speaker hiện tại, speaker mới). Tạo event chỉ khóa `users`. `FOR SHARE` được chứng minh không phải `FOR KEY SHARE` (`FOR NO KEY UPDATE NOWAIT` từ connection khác trả `55P03`). | Test bỏ khóa thủ công: bỏ `FOR UPDATE` của event làm hỏng 2 test, bỏ `FOR SHARE` của users làm hỏng 4 test. |
| TC-SPK-CON-01 | (a) publish bị chặn (chứng minh bằng `pg_blocking_pids`) rồi trả `403`, event vẫn `draft`. (c) 50 vòng publish vs revoke chạy chồng lấn thật, cả hai thứ tự đều xảy ra (khoảng 17/33), luôn là trạng thái tuần tự hợp lệ, không có `40P01`. | Phần "không có outbox" kiểm tra ở Phase 5. |
| TC-PUB-CON-01 | 10 publish đồng thời: mọi response `200`, cùng `published_at`. | Phần outbox/email ở Phase 5. |
| Speaker bị thu hồi trên draft của mình | Thao tác ghi (sửa, xóa, publish, hủy) trả `403`, không phải `404`, khi `events.speaker_id` vẫn là actor (8.6.6, TC-SPK-CON-01 (a)). `GET` trả `404` vì người đó không còn là Owner (2.4, 7.10). | Bổ sung vào 7.10. |
| Lỗi validation | Giá trị không parse được theo kiểu của trường (RFC 3339 sai, `capacity` là số thực hoặc chuỗi, thiếu `location.type`) trả `invalid_request`. `location.type` lạ trả `validation_failed`, `errors.type[0].code = "invalid_location_type"`. Trường location không áp dụng cho `type` bị bỏ qua, không kiểm tra, lưu NULL (8.6.3). | Làm rõ quy tắc chung ở 8.5.3. |
| PATCH | Thiếu trường = giữ nguyên; `null` tường minh = xóa trường có thể NULL. `location` thay cả object. `starts_at > now` chỉ kiểm tra khi `starts_at` thực sự đổi giá trị. | — |
| Danh sách | Sắp xếp `published_at` dùng `NULLS LAST` ở cả hai chiều (draft ở cuối trong `/me/events`, `/admin/events`). `/me/events` trả `403` cho người không phải speaker, kể cả Admin (FR-EVT-09). Tìm `q` dùng SQL hằng `ILIKE $1 ESCAPE chr(92)` như Phase 2. | — |
| Hồ sơ Speaker công khai | `200` khi có hồ sơ **và** (hiện là speaker **hoặc** là `speaker_id` của ít nhất một event không ở `draft`). `is_active_speaker = role = speaker AND status = active`. | Bổ sung vào 8.5.2. |
| Admin | `GET /admin/users/{id}` có thêm `managed_event_count` (mọi trạng thái). Số đăng ký thêm ở Phase 4. | — |
| `complete_past_events` | Một câu `UPDATE`, idempotent; chạy trên dev DB: event `published` đã kết thúc → `completed` (1, rồi 0 ở lần chạy lại). `cargo loco scheduler --list` liệt kê job với `run every 10 minutes`. Scheduler chạy bằng `cargo loco scheduler` hoặc `start --all` (không chạy với `--server-and-worker`). | V8: cú pháp scheduler được chấp nhận; chưa quan sát một lần chạy theo lịch. |
| Test | 58 unit + 266 integration pass. CI GitHub Actions (lần đầu, Linux) pass: format, clippy, audit, test. Smoke test end-to-end trên server thật pass. | — |

### 0.7. Kết quả Phase 4 (2026-11-14)

> **Hiện trạng v1.2.** Kết quả lịch sử của Phase 4 trên mô hình v1.2. Các dòng về Speaker toàn cục, `events.speaker_id` hay `event_registrations` mô tả hiện thực trên `main`; cách thay chúng ở 16.3.

Bằng chứng chi tiết: `.agents/tasks/phase4/verification-notes.md`, `.agents/tasks/phase4/review-{a,b,c,d}.md` và `.agents/tasks/phase4/REPORT.md`.

| Mục | Kết quả | Sai khác so với thiết kế và cách xử lý |
|---|---|---|
| Schema | Migration `m20261225_000001_event_registrations` đúng DDL 19.2. Mọi CHECK, unique, khóa được test. | — |
| V4 | `OnConflict::action_and_where` của sea-query 1.0.2 biểu diễn được `ON CONFLICT (event_id, user_id) DO UPDATE SET ... WHERE event_registrations.status = 'cancelled'`; không cần SQL thô. Đăng ký kích hoạt lại giữ nguyên `pid`. | Điều kiện `WHERE` viết bằng `Expr::cust` với tên bảng đầy đủ (tránh nhập nhằng với `EXCLUDED`); `Insert` không chạy `before_save` nên app tự đặt `pid`. |
| Đăng ký / hủy | Đúng trình tự 6.11, 9.6, 9.7: khóa event `FOR UPDATE` → kiểm tra trạng thái và hạn → khóa registration → `already_registered` (kèm `registration_id`) → `event_full` → upsert → `registered_count + 1` bằng biểu thức SQL. Hủy: đọc trước theo `pid` **và** `user_id`, rồi khóa event, registration, kiểm tra lại chủ sở hữu. | Trạng thái event được kiểm tra trước hạn đăng ký (event đã hủy trả `reason = cancelled` kể cả khi hạn đã qua). Hủy đăng ký đã hủy trả `200` trước mọi kiểm tra khác. |
| Bộ đếm | Giảm bằng `UPDATE ... WHERE registered_count > 0`; 0 dòng → `500` (log `error`), không ghi gì, để lộ lệch bộ đếm thay vì trả `event_full` sai. Vi phạm `ck_events_registered_count_range` khi tăng vẫn là `event_full` (lưới an toàn). Task `check_registration_counters` chạy truy vấn 19.3, in pid và số lượng, trả lỗi (exit khác 0) khi có lệch. | `CONSTRAINT_ERRORS` giờ so khớp cả SQLSTATE và tên constraint. |
| Đọc | #14 lọc `status`, `time`, sắp xếp có `id` phụ; #15 chỉ của mình (404 dùng chung); #31 Owner/Admin, `attendee.email` chỉ Admin, quyết định nằm trong service (7.10). `effective_status` có trong mọi response đăng ký. | — |
| Chỗ chờ Phase 4 | `viewer.registration_id/status` ở `GET /events/{id}`; người có đăng ký `registered` thấy `online_url` (TC-AZ-08 đầy đủ); `GET /admin/users/{id}` có `registration_count` (đăng ký `registered`). Response ghi event (#26–30) vẫn để `viewer.registration_*` là `null`. | — |
| Concurrency | TC-CON-01 (1 thành công, 49 `event_full`), TC-CON-02 (đúng 100/200), TC-CON-03 (1 thành công, 19 `already_registered` cùng `registration_id` của người thắng), TC-CON-04, TC-CON-05, đăng ký/hủy so với hủy event, đăng ký so với `complete_past_events`. Không có `40P01`; bất biến 19.3 sau mọi kịch bản. Chứng minh khóa bằng `pg_blocking_pids`; bỏ khóa event thủ công làm test `blocked_then` và TC-CON-03 thất bại. | TC-CON-02 giới hạn 20 request đang chạy (dưới pool 25) để kết quả không phụ thuộc tốc độ máy; vẫn tranh chấp thật trên khóa event. Event mà `complete_past_events` hoàn tất luôn đã đóng đăng ký (CHECK `registration_closes_at <= starts_at < ends_at`). |
| Ổn định | File concurrency chạy 20 lần liên tiếp không flaky; TC-AZ-07 20/20; toàn bộ suite 66 unit + 332 integration pass nhiều lần (~240 s). | — |
| Smoke test | Đăng ký, đăng ký trùng, đầy chỗ, `online_url` sau đăng ký, danh sách người tham dự (Owner không thấy email, Admin thấy, user `403`), hủy, hủy của người khác `404`, đăng ký lại, hủy sau khi event hủy `409 reason=cancelled`, `effective_status = event_cancelled`, `registration_count`; bộ đếm khớp. | — |

### 0.8. Kết quả Phase 5 (2026-11-14)

> **Hiện trạng v1.2.** Kết quả lịch sử của Phase 5 trên mô hình v1.2. Các dòng về Speaker toàn cục, `events.speaker_id` hay `event_registrations` mô tả hiện thực trên `main`; cách thay chúng ở 16.3.

Bằng chứng chi tiết: `.agents/tasks/phase5/verification-notes.md`, `.agents/tasks/phase5/review-{a,b,c,d,e}.md`, `.agents/tasks/phase5/PROGRESS.md` và `.agents/tasks/phase5/REPORT.md`.

| Mục | Kết quả | Sai khác so với thiết kế và cách xử lý |
|---|---|---|
| Schema | Một migration `m20261230_000001_notifications` cho 3 bảng, SQL `up` giống từng byte DDL 19.2. | Ràng buộc lease (`ck_*_lease`) cho phép `lease_token` khác NULL mà `lease_expires_at` NULL trên dòng không giữ lease; mọi câu lệnh hiện tại xóa cả hai cột cùng lúc nên không xảy ra. Có thể thêm `(lease_token IS NULL) = (lease_expires_at IS NULL)` sau này. |
| SQL | Claim, gia hạn, checkpoint, hoàn tất, lỗi tạm thời/vĩnh viễn, sweep (10.4.4, 10.4.5), câu INSERT outbox lúc publish và CTE fan-out (10.5.2) đúng từng chữ (chỉ thêm ép kiểu tham số); reviewer đối chiếu từng câu. Mọi câu ghi sau claim có fencing `lease_token`; mọi lần trả lease xóa cả `lease_token` và `lease_expires_at`. | Câu (b) của email đồng thời ghi `message_id` (`<en-<pid>@<mail.domain>>`); lần thử sau dùng lại giá trị đã lưu. |
| V14, V15, V17 | V14: `make_interval(secs => $n::double precision)` và `power()` bind đúng; backoff đo được 60/120/240/300 s. V15: CTE ghi dữ liệu chạy qua `query_one_raw`, `array_agg` đọc ra `Vec<i64>`. V17: token bucket tự viết trên `tokio::time` (không thêm crate), 26 permit ở 50/s mất 512 ms (lý tưởng 500 ms). | — |
| Retry | `OutboxDispatchWorker`, `SendEmailNotificationWorker` đăng ký bằng `queue.register` (`max_retries = 0`); lịch retry và số lần thử nằm trong DB. Wrapper ghi kết quả email: 1 lần + thử lại tối đa 3 lần (200 ms, 1 s, 5 s). | Sửa câu pseudocode 10.4.5 thành "thử lại tối đa 3 lần". `last_error` lưu mã ngắn, không lưu văn bản SMTP thô; `smtp_timeout` của lettre tính là `timeout` (kết quả không xác định). |
| Mail | Template `event_notifications/event_published/{subject,text,html}.t`, `escape_html` cho mọi giá trị người dùng, không có `online_url`, dùng email hiện tại của user, link hủy nhận ký HMAC. | `preferences_url = ${FRONTEND_URL}/settings/notifications` (lựa chọn của app). |
| Tùy chọn và admin | Đăng ký có opt-in ghi `notification_preferences` trong transaction đăng ký (email đã tồn tại không tạo hay đổi gì). `consented_at` chỉ đổi khi tắt → bật. Hủy nhận: token sai, pid lạ, loại lạ đều `400 invalid_token`, không tạo dòng cho user không tồn tại. #43: không có outbox thì các trường outbox (kể cả `recipients_created`) là `null`, số đếm là 0. #44: `event_id` không tồn tại trả trang rỗng, địa chỉ che dạng `l***@example.com`. | — |
| `purge_history` | Xóa `outbox_events` `processed` quá 30 ngày và `email_notifications` ở trạng thái kết thúc (`sent`, `failed`, `skipped`) quá 180 ngày, theo lô. | Không xóa dòng `pending`/`sending` dù quá hạn (6.12). |
| Scheduler (V8) | Scheduler chỉ chạy khi khởi động bằng `cargo loco start --all` (server + worker + scheduler) hoặc `cargo loco scheduler`; `--server-and-worker` không chạy sweep. Mỗi job chạy như subprocess `<exe> task <name>`. Đã quan sát lần chạy theo lịch: `outbox_sweep` lúc 05:15:00 UTC nhận dòng outbox `pending`, enqueue và worker xử lý xong; không gửi email trùng. | Dev chạy `start --all`. |
| Concurrency và chấp nhận | TC-PUB-CON-01 đầy đủ (10 publish → 1 outbox → mỗi người nhận 1 email `sent`), TC-SPK-CON-01 đầy đủ (403 → 0 outbox; 200 → 1), TC-RETRY-02 lặp 24 vòng, TC-EMAIL-LEASE-01..04, TC-FAN-01..04, TC-FAN-BOUND-01, TC-LEASE-01..03, TC-OBX-01..02, TC-MAIL-01..07, TC-WRK-01..04. Kill worker giữa fan-out (lô 1 đã commit, lô 2 bị chặn rồi kết thúc backend), chạy lại: mỗi người nhận trong phạm vi đúng một email `sent`, mỗi địa chỉ nhận đúng một lần, `attempts = 2`. | Thí nghiệm bỏ khóa/fencing thủ công: bỏ `lease_token` ở (d) làm TC-LEASE-02 thất bại; bỏ revalidate làm TC-EMAIL-LEASE-02 thất bại. |
| Bảo mật | Payload job chỉ có id; log TRACE của toàn luồng không có email đầy đủ, token, nội dung thư; #43–45 không lộ địa chỉ thật hay `message_id`; token hủy nhận không giả mạo được (lật từng bit). | — |
| Test | 113 unit + 450 integration pass (CI local 3 lần + lần cổng tích hợp); file concurrency thông báo chạy 10 lần liên tiếp không flaky. Chạy thật qua Mailpit với `start --all`: user opt-in nhận email (tiêu đề có HTML được escape, không có `online_url`), link hủy nhận hoạt động, user không opt-in không nhận; tổng hợp #43 `processed`, `sent = 1`. Các truy vấn đối soát 19.3 rỗng. | — |

### 0.9. Kết quả Phase 6 và P6-R (Đã hoàn thành & kiểm chứng, 2026-11-15)

**Ngữ cảnh lịch sử v1.2 (2026-11-14).** Ở đường cơ sở v1.2 (commit `3a495eb`), Phase 6 (Production Readiness) đã hoàn thành các workstream WS-A đến WS-D nhưng tạm dừng ngày 2026-11-14 cho tới khi mô hình miền v1.3 được hiện thực (M1–M5) và được đánh giá lại ở P6-R (16.5). Bằng chứng lịch sử: `.agents/tasks/phase6/verification-notes.md`, `review-{a,b,c}.md`, `docs/security-review.md`.

**Kết quả v1.3 + P6-R + Tích hợp Phase 6 trên `main` (2026-11-15 — Implemented & Verified).** Sau khi hoàn tất toàn bộ các phase chuyển đổi M1–M5 và xây dựng ứng dụng frontend Vite + React SPA cùng origin, toàn bộ sản phẩm của Phase 6 đã được rà soát, cập nhật ở P6-R (mục 16.5) và hoàn tất tích hợp Phase 6 trên nhánh `main`:

| Workstream | Nội dung | Trạng thái trên `main` (2026-11-15) |
|---|---|---|
| WS-A | `Dockerfile` (multi-stage Node 22 SPA + Rust 1.95.0 OpenDAL), nginx cùng origin, `deploy/docker-compose.prod.yml` (`STORAGE_*`, tách mạng `edge`/`backend`), vai trò DB (`roles.sql`, `harden.sql` cho bảng v1.3 & bảng v1.2 đóng băng), `release.sh`, `smoke.sh` | **Đã hiện thực & kiểm chứng** (cơ sở `f27fefc`, `b72b283`, `a2d2e07`; cập nhật v1.3 ở P6-R) |
| WS-B | Sao lưu và diễn tập khôi phục (`backup.sh`, `restore.sh` kiểm tra `speaker_count_drift`), task `ops_report` (`src/services/ops.rs`), truy vấn giám sát `deploy/monitoring/queries.sql` (Queries 1–8), runbook (`db-restore.md`, `go-live-checklist.md`) | **Đã hiện thực & kiểm chứng** (cơ sở `83029f2`, `800e0ec`, `1bfef14`; cập nhật v1.3 ở P6-R) |
| WS-C | Load test k6 5 kịch bản v1.3 (`deploy/loadtest/{seed.sql,reads.js,contended_registration.js,contended_speaker_approval.js,file_upload_lifecycle.js,publish_fanout.js,run.sh}`), V11 (Argon2), `cargo audit`/`deny` trên 526 crate có OpenDAL (V25), kiểm tra proxy/CSP/CORS | **Đã hoàn tất & chạy lại trên v1.3 (2026-11-15)** (cơ sở `df4b2e0`, `49badaa`, `a8f00ce`; 5/5 kịch bản k6 chạy qua đạt `25\|25\|5\|5\|60\|0\|0\|0` & `ops_report` `healthy: true`, đã ghi vào `docs/load-test-report.md`; `cargo audit`/`deny` xanh trên 526 crate) |
| WS-D | Security review gốc (`034f89f`) + bản sửa (`b822cf2`, `3a495eb`) + **v1.3 + P6-R Security Delta Review (2026-11-15)** trong `docs/security-review.md` (0 HIGH, 0 MEDIUM còn mở) | **Đã sửa & đã review chênh lệch v1.3 (APPROVED)** |
| P6-R | Đánh giá lại và cập nhật toàn bộ sản phẩm Phase 6 theo kiến trúc v1.3 (bảng kết luận chi tiết ở 16.5) | **Hoàn thành (2026-11-15)** |
| Tích hợp Phase 6 | Gate code/test (unit, integration gồm 7 test MinIO thật `tests/requests/submission_files.rs`, E2E), CI `minio` service (`.github/workflows/ci.yaml`), Docker prod stack `release.sh --local`, 10-check `smoke.sh`, kiểm tra quyền `app_runtime` trực tiếp, `backup.sh`/`restore.sh` (`0\|0\|0\|0`), k6 v1.3 (`docs/load-test-report.md`), tài liệu & runbook go-live | **Hoàn thành (2026-11-15)** |

Nhánh `wip/phase6-ws-a-review-fixes` không còn tồn tại dưới dạng ref (chỉ có `main` và `origin/main`). Các bản sửa WS-A từng nằm trên nhánh WIP ở commit `bd4ac63` đã được hoàn thiện trên `main` ở `b72b283` (đầy đủ hơn `bd4ac63`) và duyệt ở `a2d2e07`. Ghi chú lịch sử về `.agents/HANDOFF.md` và `.agents/tasks/phase6/PROGRESS.md` (vốn dừng ở thời điểm trước `b72b283` / `3a495eb`) được bảo toàn làm ngữ cảnh; trạng thái chuẩn hiện hành của repository được phản ánh trực tiếp trong tài liệu này (mục 0.1, 0.9, 16.2, 16.4, 16.5, 18.2, 18.3) và `docs/security-review.md`.

### 0.10. Đường cơ sở v1.2 và phạm vi v1.3

Bảng này là bản đồ đối chiếu nhanh giữa đường cơ sở lịch sử v1.2 (`3a495eb`) và kiến trúc đích v1.3 **đã được hiện thực và kiểm chứng trên `main` (2026-11-15)**:

| Chủ đề | Hiện trạng v1.2 (đường cơ sở lịch sử tại `3a495eb`) | Đích v1.3 (Đã hiện thực & kiểm chứng trên `main`, 2026-11-15) | Chuyển đổi & Trạng thái |
|---|---|---|---|
| Vai trò nền tảng | `users.role` ∈ `user`, `speaker`, `admin` (`ck_users_role`) | `user`, `admin`; Speaker là loại tham gia theo event (ADR-017) | **Hoàn thành ở M3** (`m20261303_000001_transition_user_roles`) |
| Quản lý event | Speaker sở hữu event qua `events.speaker_id` hoặc Admin; route `/api/v1/events` | Chỉ Admin, route `/api/v1/admin/events` (API-30 đến API-36); publish không cần Speaker (ADR-019) | **Hoàn thành ở M1 & M2** (bỏ `ck_events_speaker_required`, chuyển route và policy `can_manage_events`) |
| Speaker | Đơn Speaker toàn cục (`speaker_applications`), hồ sơ (`speaker_profiles`), thu hồi bằng `revoke-speaker` | Đơn trình bày theo event (`event_participations` loại `speaker` + `speaker_submissions`), duyệt theo event, chương trình công khai (API-16) | **Hoàn thành ở M3 & M5**; hai bảng v1.2 đóng băng (`REVOKE INSERT, UPDATE, DELETE` trong `harden.sql`), cổng kiểm chứng M5 đã áp dụng, xóa vật lý chờ Q39 |
| Số Speaker mỗi event | Đúng một (`events.speaker_id`) | Từ 0 đến nhiều Speaker đã duyệt; giới hạn tùy chọn `max_speakers` + `approved_speaker_count` (ADR-020) | **Hoàn thành ở M1 (cột), M2 (backfill), M3 (duyệt/rút)** |
| Đăng ký tham dự | `event_registrations`, khóa dòng event + `registered_count` + CHECK | Cùng cơ chế trên `event_participations` loại `attendee` (ADR-011, ADR-018) | **Hoàn thành ở M1** (`m20261301_000001_event_participations`, đổi tên tại chỗ, giữ mọi dòng) |
| Tệp trình bày | Không có | PDF/PPTX trên object storage riêng tư (`speaker_submission_files`), presigned PUT/GET, kiểm tra chữ ký `%PDF-`/`PK\x03\x04` và kích thước, task `submission_file_cleanup` (ADR-021, ADR-022) | **Hoàn thành ở M4** (`m20261304_000001_speaker_submission_files`, kiểm chứng cả trên MinIO thật) |
| Frontend | Chưa có mã; cấu hình còn CORS cho origin riêng | Vite + React SPA (`frontend/`) cùng origin do `static` middleware phục vụ, API tắt CORS, `/api/{*rest}` trả JSON 404 (ADR-024, V21) | **Hoàn thành** (SPA trong `frontend/`, build vào `Dockerfile`, CSP & CORS bucket ở M4/P6-R) |
| Xác thực, outbox, retry, lease, fan-out, sức chứa | Đã hiện thực và kiểm chứng (Phase 1, 4, 5) | **Giữ nguyên** (mục 7, 10, 6.11; ADR-011 đến ADR-016) | **Hoàn thành** (bảo toàn qua M1–M5, 100% test hồi quy xanh) |
| Phase 6 | Đã làm WS-A đến WS-D, tạm dừng ngày 2026-11-14 | Đánh giá lại ở P6-R và hoàn tất tích hợp Phase 6 trên mô hình v1.3 | **Hoàn thành (2026-11-15)** (mục 16.2, 16.5) |

---

## 1. System Overview

**Hiện trạng v1.2.** Hệ thống đang chạy trên `main` cho phép Speaker toàn cục (vai trò `speaker`, được Admin duyệt qua đơn Speaker) tự tạo, sửa và publish event của mình; mỗi event có đúng một Speaker (`events.speaker_id`). **Đích v1.3.** Chỉ Admin quản lý event; người dùng tham gia từng event với tư cách Người tham dự (Attendee) hoặc Speaker, và Speaker được duyệt theo từng event. **Chuyển đổi** ở 16.3 và 16.4. Mục này mô tả đích v1.3.

### 1.1. Mục tiêu

Xây dựng nền tảng cho phép Admin tổ chức event (offline, online, hybrid), cho người dùng đăng ký tham dự hoặc nộp đơn trình bày cho từng event, cho Admin duyệt Speaker và chủ đề trình bày, công bố chương trình gồm các Speaker đã duyệt, và tự động thông báo qua email khi có event mới. MVP ưu tiên tính đúng đắn của dữ liệu (không vượt sức chứa, không vượt giới hạn Speaker, không có hai tham gia đang hoạt động của cùng người ở cùng event, không bỏ sót thông báo), bảo mật (tệp trình bày riêng tư, không lộ đơn chưa duyệt) và chi phí vận hành thấp.

### 1.2. Phạm vi MVP

| Trong phạm vi | Ngoài phạm vi MVP |
|---|---|
| Đăng ký, đăng nhập email + mật khẩu, xác minh email, quên mật khẩu | OAuth/SSO, magic link, 2FA/MFA |
| Hồ sơ cá nhân (xem, sửa tên, đổi mật khẩu) | Đổi email, xóa tài khoản theo yêu cầu (GDPR), avatar |
| Admin tạo, sửa, xóa draft, publish, hủy event; cấu hình sức chứa, các hạn đăng ký và nộp đơn, giới hạn Speaker; tự động `completed` | Vé có phí, thanh toán, mã giảm giá, waitlist, check-in, recurring event, đồng tổ chức |
| Đăng ký/hủy đăng ký tham dự (Attendee), kiểm soát sức chứa | Đăng ký hộ, đăng ký nhóm, câu hỏi tùy biến khi đăng ký |
| Đơn trình bày theo event (chủ đề, mô tả, tiểu sử, tag, thời lượng, ghi chú gửi Admin), sửa khi chờ duyệt, rút đơn; Admin duyệt/từ chối có ghi chú; nhiều Speaker đã duyệt mỗi event; chương trình công khai | Nhiều chủ đề cho một Speaker trong một event (Q33), trạng thái yêu cầu chỉnh sửa riêng, Admin gỡ Speaker đã duyệt (Q42), xếp lịch phiên trình bày |
| Tệp trình bày PDF/PPTX tùy chọn, riêng tư (chủ đơn và Admin), tải lên và tải xuống bằng URL ký trước, thay tệp, dọn dẹp và thời hạn giữ | Tệp công khai (Q37), quét mã độc bắt buộc (hoãn, ADR-022), xem trước nhúng trong trang, nền tảng media chung |
| Email thông báo khi event được publish, tùy chọn nhận email, theo dõi trạng thái gửi, retry | Email xác nhận đăng ký, nhắc lịch, thông báo thay đổi/hủy; email kết quả duyệt đơn là tính năng bổ sung tùy chọn (Q36, 10.13.1) |
| Admin: quản lý user, mọi event, hàng đợi duyệt đơn, email lỗi | Dashboard analytics, audit log riêng, đa ngôn ngữ email |
| REST JSON API `/api/v1` cho Vite + React SPA phục vụ cùng origin | GraphQL, WebSocket, mobile push, frontend host riêng |

### 1.3. Nhóm người dùng

Vai trò nền tảng (`users.role`) chỉ có `user` và `admin`. Attendee và Speaker là **loại tham gia** gắn với một event, không phải vai trò (2.3, ADR-017).

| Actor | Mô tả |
|---|---|
| **Guest** | Chưa đăng nhập. Xem danh sách, chi tiết event đã publish và chương trình công khai; đăng ký tài khoản. |
| **User** (`role = user`) | Đã đăng nhập và xác minh email. Quản lý hồ sơ, tùy chọn email; đăng ký tham dự hoặc nộp đơn trình bày cho từng event; quản lý đăng ký, đơn và tệp của chính mình. |
| **Speaker của event** | User có bản ghi tham gia loại `speaker` ở trạng thái `approved` tại một event. Xem chủ đề đã duyệt, quản lý tệp trình bày của mình trong hạn, xem thông tin tham gia được phép (kể cả `online_url`) của event đó. Không tạo, sửa, publish, hủy event; không quản lý Speaker hay Attendee khác; không có quyền Admin. Không lưu ở `users`. |
| **Admin** (`role = admin`) | Vận hành hệ thống: quản lý mọi event, duyệt đơn trình bày, xem người tham dự, quản lý user, xử lý email lỗi. Có thể tham gia như User nhưng không tự duyệt đơn của mình (Q41). Chỉ cấp qua CLI (A6). |
| **System** | Worker, scheduler: fan-out thông báo, gửi email, đánh dấu event kết thúc, dọn tệp trình bày. |

**Hiện trạng v1.2.** Có thêm vai trò nền tảng **Speaker** (`role = speaker`) được Admin duyệt qua đơn Speaker toàn cục, có quyền tạo và quản lý event mình phụ trách. **Chuyển đổi (M3).** Tài khoản `speaker` chuyển về `user` và `ck_users_role` chỉ còn `user`, `admin` (16.3.4).

### 1.4. Ranh giới hệ thống

- **Bên trong**: Loco API server (phục vụ cả REST API `/api/v1` và SPA tĩnh trên cùng origin), Loco worker/scheduler, PostgreSQL (dữ liệu nghiệp vụ, metadata tệp và job queue).
- **Bên ngoài**: trình duyệt chạy Vite + React SPA (do chính Loco phục vụ, 4.2, ADR-024), object storage S3-compatible riêng tư (MinIO ở phát triển, S3 hoặc dịch vụ tương thích ở production; không cố định tài khoản, Region hay nhà cung cấp), SMTP provider hoặc Amazon SES (qua SMTP interface), reverse proxy, DNS/TLS.
- Backend không render HTML phía server cho người dùng cuối (trừ HTML email); SPA là tệp tĩnh. Link trong email trỏ tới route của SPA trên cùng origin (`FRONTEND_URL`, bằng origin công khai của ứng dụng).
- Trình duyệt chỉ gửi và nhận nội dung tệp trình bày trực tiếp với origin của object storage, qua URL ký trước ngắn hạn do API cấp sau khi kiểm tra quyền; credential của storage không bao giờ tới trình duyệt (4.5, 11.18).

**Hiện trạng v1.2.** Bản trước giả định frontend React/Next.js triển khai độc lập ở origin khác và gọi API qua CORS. Giả định này **đã bỏ**: không Next.js, không host frontend riêng, API không cần CORS (ADR-024).

### 1.5. Giả định nghiệp vụ chính

Danh sách đầy đủ ở [mục 18](#18-assumptions--open-questions). Các quyết định đã xác nhận ở 18.0; các quyết định sản phẩm mới Q31 đến Q46 có mặc định đề xuất, chưa được xác nhận (18.2.2). Các giả định ảnh hưởng nhiều nhất:

- A1. Đăng nhập yêu cầu email đã xác minh.
- Chỉ Admin quản lý event (quyết định của người dùng ngày 2026-11-14, ADR-019). Event được publish mà không cần Speaker nào. Giả định A2 của v1.2 ("mỗi event có một speaker phụ trách, Speaker tự publish", Q2) **đã bị thay thế**.
- A3. Event chỉ publish **một lần**. Không có "unpublish". Event đã publish chỉ có thể cancel hoặc completed.
- A4. Chỉ gửi thông báo cho người dùng **đã đồng ý** nhận loại email tương ứng: preference `event_published` dạng opt-in, mặc định tắt. Cách thu thập đồng ý chờ Product (Q27).
- A5. Hủy đăng ký tham dự được phép tới `cancellation_deadline` của event, mặc định là `starts_at`.
- A6. Quyền Admin chỉ cấp qua CLI task, không cấp qua API.
- Mỗi user có tối đa **một** tham gia đang hoạt động cho mỗi event, bất kể loại (Q32); mỗi Speaker có một đơn đang hoạt động cho mỗi event (Q33); duyệt Speaker là bắt buộc (Q31); Speaker không tính vào sức chứa Attendee (Q35); tệp trình bày là tùy chọn khi nộp đơn (Q34) và luôn riêng tư (Q37).
- A16. Phạm vi người nhận của một lần publish được giới hạn theo **ID**: user có `id <= fanout_upper_bound`, với `fanout_upper_bound` là `max(users.id)` mà transaction publish nhìn thấy. Đây là giới hạn ID, **không** phải ranh giới "đã commit trước publish". Điều kiện nhận được đánh giá khi fan-out xét tới user và kiểm tra lại ngay trước khi gửi (10.5.1, Q28, Q29).

### 1.6. Quyết định kiến trúc quan trọng

| Quyết định | Tóm tắt | ADR |
|---|---|---|
| Framework | Loco 1.3.x trên Axum, theo convention Loco | ADR-001 |
| Kiến trúc | Modular monolith, một binary, hai loại process (API kiêm phục vụ SPA, worker+scheduler) | ADR-002 |
| Database | PostgreSQL là nguồn sự thật duy nhất, cũng là job queue | ADR-003, ADR-005 |
| ORM | SeaORM 2.0 (đi kèm Loco) | ADR-004 |
| Email | Gửi bất đồng bộ qua worker; SMTP/SES qua Loco mailer | ADR-006 |
| Vai trò và tham gia | Vai trò nền tảng `user`/`admin`; Attendee và Speaker là loại tham gia theo event | ADR-017 (thay ADR-007) |
| Quản lý event | Chỉ Admin; policy thuần kiểm tra trên dữ liệu đã khóa trong transaction | ADR-019 (thay ADR-007 và quyết định Q2) |
| Mô hình tham gia | Bảng hợp nhất `event_participations` + `speaker_submissions` (phương án A); partial unique index giữ "một tham gia đang hoạt động mỗi user mỗi event" | ADR-018 |
| Nhất quán publish và thông báo | Transactional outbox trong PostgreSQL | ADR-008 |
| Lịch retry, số lần thử, lease | Database (bảng app) là nguồn thẩm quyền; Loco queue chỉ thực thi job; scheduler sweep enqueue việc đến hạn | ADR-013 |
| Fan-out | Keyset pagination theo `user_id`, checkpoint bền vững, lease có fencing token | ADR-015 |
| Email xác minh / reset | `AuthEmailWorker` của app: phát hành token khi gửi, chặn job lỗi thời bằng request generation, không đưa token vào payload job, retry của Loco | ADR-014 |
| Email thông báo | Chờ hạn mức trước claim, revalidate lease trước SMTP | ADR-016 |
| Capacity | Khóa dòng event (`SELECT ... FOR UPDATE`) + bộ đếm + CHECK constraint | ADR-011 |
| Giới hạn Speaker | Cùng mẫu với capacity: khóa dòng event + `approved_speaker_count` + CHECK | ADR-020 |
| Tệp trình bày | Object storage riêng tư, metadata trong PostgreSQL, presigned PUT/GET qua `ctx.storage` của Loco; quét mã độc hoãn ở MVP với rủi ro tồn dư ghi nhận | ADR-021, ADR-022 |
| Chuyển đổi | Forward-only, expand/contract, đổi tên `event_registrations` tại chỗ, đóng băng bảng v1.2 | ADR-023 |
| Frontend | Vite + React SPA cùng origin, phục vụ bởi `static` middleware của Loco; API không CORS | ADR-024 |
| Token | JWT Bearer, kiểm tra user trong DB mỗi request, thu hồi bằng `token_version` | ADR-012 |
| Không dùng | Redis, Kafka, RabbitMQ, Kubernetes, microservices trong MVP | ADR-009, ADR-010 |

---

## 2. Functional Requirements

Mỗi yêu cầu có mã `FR-<MODULE>-<số>` để truy vết sang API (mục 8), workflow (mục 9) và test (mục 15). Mã lỗi (`error`) được định nghĩa ở [mục 12.2](#122-danh-mục-mã-lỗi). Mã API (`API-nn`) lấy từ danh mục ở 8.2.

Các nhãn **Hiện trạng v1.2**, **Đích v1.3** và **Chuyển đổi** dùng theo quy ước ở đầu tài liệu.

Mọi yêu cầu bên dưới (trừ khi ghi rõ là Hiện trạng v1.2) là yêu cầu của đích v1.3. Các thay đổi v1.3 trong 2.3–2.8 (event chỉ do Admin quản lý, Speaker theo từng event, bản ghi tham gia hợp nhất, tệp trình bày) **chưa được hiện thực**; chúng chỉ có hiệu lực sau các Phase M1–M4 tương ứng. Các yêu cầu ở 2.1 và 2.2 đã hiện thực ở v1.2 và giữ nguyên.

### 2.1. Authentication

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-AUTH-01 | Đăng ký tài khoản | Guest | `email`, `password`, `name`, `subscribe_event_announcements` (tùy chọn) | Email được trim + lowercase. Mật khẩu 12–128 ký tự. Tên 2–100 ký tự. Nếu email đã tồn tại: không tạo mới, không tiết lộ. Tạo user `role=user`, `status=active`, chưa xác minh. Nếu `subscribe_event_announcements=true`, tạo preference `event_published` bật. User mới có `email_verification_generation = 1`. | `202` với thông điệp chung. Job `AuthEmailWorker { kind: verification, generation: 1 }` được enqueue sau commit; token được phát hành khi worker gửi (7.2). | `validation_failed`, `too_many_requests` (proxy) |
| FR-AUTH-02 | Xác minh email | Guest | `token` | Token khớp hash đã lưu, chưa quá 24 giờ kể từ `email_verification_sent_at` (thời điểm worker phát hành token). Dùng một lần. Chỉ token của thế hệ yêu cầu hiện hành có hiệu lực. | `email_verified_at = now`, xóa token. `200`. | `invalid_token` |
| FR-AUTH-03 | Gửi lại email xác minh | Guest | `email` | Luôn trả cùng phản hồi. Chỉ chấp nhận nếu user tồn tại, `active`, chưa xác minh, và `email_verification_requested_at` cách ít nhất 60 giây. Khi chấp nhận: tăng `email_verification_generation`, xóa token cũ (link cũ mất hiệu lực ngay), đặt `email_verification_requested_at`, rồi enqueue job cho thế hệ mới. | `202` | `validation_failed` |
| FR-AUTH-04 | Đăng nhập | Guest | `email`, `password` | Tài khoản bị khóa tạm (`locked_until > now`) trả lỗi giống sai mật khẩu. Sai mật khẩu tăng `failed_login_attempts`; đạt 5 lần thì khóa 15 phút. Chỉ sau khi mật khẩu đúng mới kiểm tra: đã xác minh email, `status=active`. Thành công thì reset bộ đếm, cập nhật `last_login_at`. | `200` + JWT + thông tin user | `invalid_credentials`, `email_not_verified`, `account_suspended` |
| FR-AUTH-05 | Quên mật khẩu | Guest | `email` | Luôn trả cùng phản hồi. Chỉ chấp nhận nếu user tồn tại, `status=active`, và `reset_requested_at` cách ít nhất 60 giây. Khi chấp nhận: tăng `password_reset_generation`, xóa reset token cũ, đặt `reset_requested_at`, rồi enqueue job cho thế hệ mới. Token phát hành khi worker gửi, hết hạn sau 30 phút kể từ lúc phát hành. | `202` | `validation_failed` |
| FR-AUTH-06 | Đặt lại mật khẩu | Guest | `token`, `password` | Token hợp lệ, chưa hết hạn, dùng một lần. Sau khi đặt lại: tăng `token_version` (mọi JWT cũ mất hiệu lực), tăng `password_reset_generation` (mọi job reset còn chờ trở thành lỗi thời), reset bộ đếm khóa. Nếu chưa xác minh email thì đánh dấu đã xác minh (người dùng đã chứng minh sở hữu hộp thư). | `200` | `invalid_token`, `validation_failed` |
| FR-AUTH-07 | Đăng xuất mọi thiết bị | User | JWT | Tăng `token_version`. | `204` | `unauthorized` |

Ghi chú: đăng xuất trên một thiết bị là việc của client (xóa token). Không có server-side session.

Truy vết API: FR-AUTH-01..07 ↔ API-01..07. Mô hình xác thực (JWT HS512, claims `pid`, `exp`, `tv`; vai trò, trạng thái và `token_version` đọc từ DB ở mỗi request) **không đổi** ở v1.3 (ADR-012, ADR-014).

### 2.2. User Management

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-USER-01 | Xem hồ sơ của mình | User | JWT | — | Thông tin user, vai trò nền tảng (`user` hoặc `admin`), trạng thái | `unauthorized` |
| FR-USER-02 | Cập nhật hồ sơ | User | `name` | Chỉ sửa `name`. Email không đổi trong MVP. | `200` | `validation_failed` |
| FR-USER-03 | Đổi mật khẩu | User | `current_password`, `new_password` | `current_password` đúng. Mật khẩu mới khác mật khẩu cũ. Trong transaction khóa user: tăng `token_version`, tăng `password_reset_generation` và xóa reset token đang có (yêu cầu reset cũ bị thu hồi), cấp JWT mới. | `200` + JWT mới | `invalid_credentials`, `validation_failed` |
| FR-USER-04 | Xem/cập nhật tùy chọn email | User | Danh sách `{type, email_enabled}` | Chỉ các loại trong danh mục. Ghi `consented_at` khi bật. | `200` | `validation_failed` |
| FR-USER-05 | Hủy nhận email qua link | Guest | `token` trong link email | Token HMAC hợp lệ, xác định user và loại thông báo. Idempotent. | `200` | `invalid_token` |
| FR-USER-06 | Xem lịch sử đăng ký tham dự | User | Bộ lọc, phân trang | Chỉ bản ghi tham gia loại `attendee` của chính mình. Đơn trình bày xem ở FR-SUB-02. | Danh sách có phân trang | — |

Truy vết API: FR-USER-01 ↔ API-08; FR-USER-02 ↔ API-09; FR-USER-03 ↔ API-10; FR-USER-04 ↔ API-11, API-12; FR-USER-05 ↔ API-13; FR-USER-06 ↔ API-18, API-19.

**Hiện trạng v1.2.** `GET /me` (#8) và đăng nhập trả `role` ∈ `user`, `speaker`, `admin`; FR-USER-06 liệt kê mọi dòng `event_registrations` của user. **Chuyển đổi.** Từ M3, `role` chỉ còn `user` hoặc `admin` (mục 2.3.7); từ M1, FR-USER-06 đọc từ `event_participations` với `participation_type = 'attendee'`.

### 2.3. Mô hình miền: vai trò nền tảng và tham gia event

Mục này là nền tảng khái niệm cho 2.4–2.8. Nó tách ba lớp: **hiện trạng v1.2** (Speaker là vai trò toàn cục, event thuộc về Speaker), **đích v1.3** (chỉ Admin quản lý event; Attendee và Speaker là loại tham gia theo từng event) và **chuyển đổi** giữa hai lớp đó.

**Thuật ngữ.** **Đơn trình bày** là đơn của một user xin làm Speaker ở **một event** cụ thể (bảng `speaker_submissions` cùng bản ghi tham gia loại `speaker`); đây là thuật ngữ đích dùng trong toàn tài liệu. **Đơn Speaker (v1.2)** hoặc **đơn Speaker toàn cục** chỉ dùng cho đơn xin vai trò Speaker toàn cục của v1.2 (bảng `speaker_applications`). Văn bản dùng "event" thay cho "sự kiện" để khớp tên trong mã, API và tài liệu v1.2; "sự kiện" chỉ còn trong chuỗi giao diện tiếng Việt, tiêu đề email và các nghĩa khác (sự kiện audit, sự kiện của trình duyệt).

#### 2.3.1. Hiện trạng v1.2: Speaker toàn cục

**Hiện trạng v1.2.** Speaker là một vai trò nền tảng. Một user gửi một đơn Speaker (v1.2) không gắn với event nào (`speaker_applications`), Admin duyệt, và trong cùng transaction `users.role` chuyển từ `user` sang `speaker` kèm một dòng `speaker_profiles`. Từ đó Speaker tự tạo, sửa, publish và hủy event của mình. Event giữ đúng một Speaker qua `events.speaker_id`, và `ck_events_speaker_required` bắt buộc event không ở `draft` phải có Speaker. Mô hình này đã hiện thực trong Phase 2–3 (migration `m20261215_000001_speakers`, `m20261220_000001_events`) với các endpoint #18–23, #26–30, #33–36 và #41.

| Khái niệm v1.2 | Lưu ở đâu | Giá trị |
|---|---|---|
| Trạng thái đơn Speaker (v1.2) | `speaker_applications.status` | `pending`, `approved`, `rejected` |
| Quyền Speaker toàn cục | `users.role` (`ck_users_role`) | `user`, `speaker`, `admin` |
| Hồ sơ Speaker công khai | `speaker_profiles` | Một dòng mỗi user, giữ lại kể cả khi quyền bị thu hồi |
| Chủ sở hữu event | `events.speaker_id` | `NULL` chỉ khi event ở `draft` |
| Đăng ký tham dự | `event_registrations` | Một dòng mỗi cặp (`event_id`, `user_id`), `uq_event_registrations_event_user` |

Các giả định của v1.2 không còn đúng ở v1.3: quyền Speaker mang tính toàn cục và vĩnh viễn cho đến khi bị thu hồi; Speaker sở hữu và tự publish event; event phải có đúng một Speaker mới được công khai; một đơn Speaker duyệt một lần cho mọi event. Bảng đối chiếu từng yêu cầu v1.2 nằm ở 2.3.7.

#### 2.3.2. Đích v1.3: nguyên tắc miền

Đích v1.3 thiết lập các quy tắc sau (ADR-017, ADR-019):

1. Chỉ Admin tạo, sửa, xóa draft, publish, hủy và cấu hình event.
2. Người dùng thường đăng ký event với tư cách **Người tham dự (Attendee)** hoặc nộp đơn với tư cách **Speaker**. Cả hai là **loại tham gia** (`participation_type`) gắn với **một event**, không phải vai trò nền tảng.
3. **Vai trò nền tảng** (`users.role`) chỉ có `user` và `admin`. Không có giá trị `speaker`, không có vai trò toàn cục nào khác mang quyền của Speaker, và không có cơ chế tự động nâng quyền.
4. Một user có thể là Speaker của event A và Attendee của event B mà không đổi quyền tài khoản.
5. Một event có thể có nhiều Speaker đã duyệt và nhiều chủ đề trình bày, hoặc không có Speaker nào. Event không cần Speaker để được tạo hoặc publish.
6. Speaker đã duyệt chỉ là Speaker **của event đó**: xem chủ đề đã duyệt của mình, tải lên/thay/xóa tệp trình bày trong hạn, xem thông tin tham gia được phép (chi tiết event kể cả `online_url`, chương trình công khai). Speaker đã duyệt **không** tạo, sửa, publish, hủy event; không quản lý Speaker hay Attendee khác; không có quyền Admin.
7. Admin được tham gia như mọi người dùng (đăng ký Attendee, nộp đơn trình bày) nhưng **không bao giờ duyệt đơn của chính mình** (Q41).
8. Cơ chế đăng ký Attendee an toàn đồng thời của v1.2 (khóa dòng event, bộ đếm `registered_count`, CHECK) được giữ nguyên; xác thực, transactional outbox, retry thông báo và lease/fencing không thay đổi.

Các actor ở đích v1.3 (ma trận quyền chi tiết ở 7.13):

| Actor | Định nghĩa | Làm được |
|---|---|---|
| Guest | Chưa đăng nhập | Xem event đã publish, chương trình công khai, đăng ký/đăng nhập |
| User | `users.role = user`, `active`, đã xác minh email | Mọi việc của Guest; đăng ký Attendee; nộp đơn trình bày; quản lý đơn và tệp **của mình** |
| Speaker của event | User có bản ghi tham gia `speaker` ở trạng thái `approved` cho event đó | Như User, cộng quyền xem thông tin tham gia của event đó và tệp của mình; không phải một vai trò, không lưu ở `users` |
| Admin | `users.role = admin`, `active` | Quản lý mọi event, duyệt đơn trình bày, xem người tham dự, quản lý user và email; vẫn tham gia như User |

#### 2.3.3. Thực thể và quan hệ

```mermaid
erDiagram
    users ||--o{ events : created_by
    users ||--o{ event_participations : user_id
    events ||--o{ event_participations : event_id
    event_participations ||--o| speaker_submissions : participation_id
    speaker_submissions ||--o{ speaker_submission_files : submission_id
    users ||--o{ speaker_submissions : reviewed_by
    users ||--o{ speaker_submission_files : uploaded_by
```

| Thực thể | Vai trò trong miền | Chi tiết |
|---|---|---|
| `events` | Event do Admin quản lý; mang sức chứa Attendee, các hạn, giới hạn Speaker và hai bộ đếm | 6.4 |
| `event_participations` | Bản ghi tham gia: ai tham gia event nào, loại gì, trạng thái gì (`attendee` hoặc `speaker`) | 6.5 |
| `speaker_submissions` | Đơn trình bày, quan hệ 1:1 với một bản ghi tham gia `speaker`; chứa chủ đề, ghi chú duyệt | 6.6 |
| `speaker_submission_files` | Metadata và quyền sở hữu tệp trình bày (PDF/PPTX); nội dung nằm ở object storage riêng tư | 6.7, 4.5 |

Trạng thái của đơn trình bày **chỉ** lưu ở `event_participations.status`; `speaker_submissions` không có cột `status`, nên không có hai nguồn sự thật cho cùng một trạng thái. Tên Speaker được suy ra từ `users.name` của người nộp, không lưu lại.

#### 2.3.4. Lựa chọn mô hình tham gia

Hai phương án được so sánh theo các tiêu chí của yêu cầu (độ đơn giản, toàn vẹn tham chiếu, ràng buộc duy nhất, vòng đời, sức chứa, chuyển loại tham gia, hiệu quả truy vấn, khả năng mở rộng); bảng so sánh đầy đủ nằm ở 6.5. Phương án A là `event_participations` + `speaker_submissions`; phương án B là `event_registrations` + một bảng đơn trình bày theo event + một cơ chế liên bảng (trigger, bảng chốt hoặc kiểm tra ở ứng dụng) cho quy tắc "không đồng thời là Attendee và Speaker".

**Chọn phương án A.** Đây là phương án duy nhất mà bất biến cốt lõi (một tham gia đang hoạt động mỗi user mỗi event, xuyên loại) do PostgreSQL ràng buộc chứ không chỉ do ứng dụng kiểm tra, đồng thời giữ cơ chế Attendee đã kiểm chứng (khóa dòng event + bộ đếm + CHECK, ADR-011). Phương án A được hiện thực bằng cách **đổi tên và mở rộng `event_registrations` tại chỗ** nên id, pid, trạng thái, mốc thời gian và `registered_count` hiện có được giữ nguyên mà không cần sao chép dữ liệu (ADR-018, ADR-023).

#### 2.3.5. Vòng đời tham gia

**Event** (Admin là actor duy nhất; trạng thái không đổi so với v1.2): `draft → published → completed | cancelled`; `draft → [xóa]` (hard delete). Publish được phép khi chưa có Speaker nào được duyệt. `published → completed` do task `complete_past_events`.

**Attendee.** Trạng thái `registered` ("đã đăng ký", xác nhận ngay) ⇄ `cancelled` ("đã hủy đăng ký"). Đăng ký lại dùng lại dòng `cancelled` gần nhất của cùng event và user (giữ nguyên `pid`).

```mermaid
stateDiagram-v2
    [*] --> registered: đăng ký (API-17)
    registered --> cancelled: hủy đăng ký (API-20)
    cancelled --> registered: đăng ký lại, dùng lại bản ghi
```

**Speaker** (trạng thái của đơn = `event_participations.status` của bản ghi `speaker`). Không có trạng thái `draft` và không có `revision_requested`.

```mermaid
stateDiagram-v2
    [*] --> pending: nộp đơn (API-21)
    pending --> pending: sửa đơn (API-24)
    pending --> approved: Admin duyệt (API-40)
    pending --> rejected: Admin từ chối (API-41)
    pending --> withdrawn: rút đơn (API-25)
    approved --> withdrawn: rút đơn (API-25)
    rejected --> [*]
    withdrawn --> [*]
```

| Từ | Đến | Actor, hành động | Điều kiện |
|---|---|---|---|
| — | `pending` | Chủ đơn, nộp đơn (API-21) | Event `published`; `speaker_applications_enabled`; `now < coalesce(speaker_application_closes_at, starts_at)`; actor `active`; chưa có tham gia đang hoạt động cho (event, user) |
| `pending` | `pending` | Chủ đơn, sửa đơn (API-24) | Cùng cửa sổ với nộp đơn |
| `pending` | `approved` | Admin, duyệt (API-40) | Event `published`; `starts_at > now`; `approved_speaker_count < max_speakers` (nếu đặt); người nộp `active`; Admin khác người nộp |
| `pending` | `rejected` | Admin, từ chối (API-41), `review_note` 1–1000 ký tự bắt buộc | Event `published`; Admin khác người nộp |
| `pending` | `withdrawn` | Chủ đơn, rút đơn (API-25) | Event `published`; `now < starts_at` |
| `approved` | `withdrawn` | Chủ đơn, rút đơn (API-25) | Event `published`; `now < starts_at`; `approved_speaker_count` giảm 1 |
| `rejected`, `withdrawn` | — | Trạng thái cuối | Được nộp đơn mới (bản ghi tham gia mới) khi cửa sổ nộp đơn còn mở |

Quy tắc lặp lại và đối nghịch: duyệt đơn đã `approved` trả `200`, từ chối đơn đã `rejected` trả `200` (ghi chú giữ nguyên), rút đơn đã `withdrawn` trả `200`. Duyệt đơn đã `rejected` hoặc từ chối đơn đã `approved` trả `409 submission_not_pending`.

**Trạng thái hiệu lực** (suy ra, không lưu): `event_cancelled` và `event_completed` lấy từ `events.status`, áp dụng cho cả Attendee và đơn trình bày. Event `cancelled` hoặc `completed` không cho chuyển trạng thái tham gia nào; các bản ghi giữ nguyên trạng thái đã lưu.

**Yêu cầu chỉnh sửa không có trạng thái riêng.** Đơn `pending` vẫn sửa được bởi chủ đơn đến hết hạn nộp đơn; Admin ghi phản hồi vào `review_note` khi quyết định; sau khi bị từ chối, người nộp có thể nộp đơn mới nếu cửa sổ còn mở. Admin không mở lại đơn đã từ chối (Q38). Đơn đã `approved` không sửa nội dung được: muốn đổi chủ đề, Speaker rút đơn và nộp lại để được duyệt lại; tệp trình bày vẫn thay được trong hạn cập nhật tệp. Việc Admin gỡ một Speaker đã duyệt không thuộc MVP; Speaker tự rút đơn (Q42).

**Chuyển loại tham gia.** Không có thao tác chuyển đổi nguyên tử trong MVP; người dùng kết thúc tham gia hiện tại rồi bắt đầu tham gia mới, mỗi bước là một transaction có khóa dòng event:

| Tham gia đang hoạt động | Hành động mới | Kết quả |
|---|---|---|
| Attendee `registered` | Nộp đơn trình bày | `409 participation_conflict` (hủy đăng ký trước) |
| Speaker `pending` hoặc `approved` | Đăng ký Attendee | `409 participation_conflict` (rút đơn trước) |
| Speaker `rejected` hoặc `withdrawn` | Đăng ký Attendee | Cho phép nếu event còn mở đăng ký và còn chỗ |
| Attendee `cancelled` | Nộp đơn trình bày | Cho phép nếu cửa sổ nộp đơn còn mở |
| Speaker `rejected` hoặc `withdrawn` | Nộp đơn mới | Cho phép nếu cửa sổ nộp đơn còn mở; tạo bản ghi tham gia mới, bản cũ giữ làm lịch sử |

Speaker bị từ chối chuyển sang Attendee phải an toàn khi tranh chấp chỗ cuối: bước đăng ký lấy `events FOR UPDATE` như mọi lần đăng ký, nên không có chỗ nào được giữ trước cho người đó và kết quả là `event_full` nếu người khác đã lấy chỗ trước (kiểm thử TC-PART-nn, mục 15.3).

#### 2.3.6. Bất biến và nơi thực thi

Mỗi bất biến quan trọng có một tầng chịu trách nhiệm chính; tầng ứng dụng không phải là hàng rào duy nhất cho bất biến nào có thể do DB giữ.

| Bất biến | Tầng thực thi | Cơ chế | Lý do |
|---|---|---|---|
| Một tham gia đang hoạt động mỗi (event, user), xuyên loại | DB | `uq_event_participations_active` | Không thể biểu diễn bằng kiểm tra ứng dụng an toàn dưới đồng thời nếu thiếu ràng buộc |
| Loại và trạng thái hợp lệ theo cặp; `cancelled_at` khớp trạng thái | DB | `ck_event_participations_status`, `ck_event_participations_cancel` | Chặn dữ liệu sai do lỗi code |
| Một đơn trình bày cho mỗi bản ghi tham gia `speaker` | DB | `uq_speaker_submissions_participation` | Quan hệ 1:1 là cấu trúc |
| Đơn trình bày chỉ trỏ vào bản ghi tham gia loại `speaker` | DB | Khóa ngoại ghép `fk_speaker_submissions_participation (participation_id, participation_type)` tới `uq_event_participations_id_type`; `ck_speaker_submissions_type` | Không để lỗi code gắn đơn vào bản ghi `attendee` |
| Tổng Attendee `registered` không vượt `capacity` | Service + DB | `events FOR UPDATE` → kiểm tra → ghi → bộ đếm bằng biểu thức SQL; `ck_events_registered_count_range` | Giữ nguyên ADR-011 |
| Speaker đã duyệt không vượt `max_speakers` | Service + DB | `events FOR UPDATE` → kiểm tra → `approved_speaker_count + 1`; `ck_events_approved_speaker_count_range` | Duyệt đồng thời không vượt giới hạn (ADR-020) |
| Bộ đếm khớp số dòng thực | Đối soát | Truy vấn đối soát 19.3, task `check_registration_counters` | Phát hiện lệch do lỗi, không thay thế khóa |
| Mọi hạn không sau `starts_at` | DB | `ck_events_deadlines` | Dữ liệu cấu hình luôn nhất quán |
| Tham gia chỉ tồn tại ở event không phải `draft` | Service | Đăng ký và nộp đơn trả `404` cho draft; backfill M2 tuân thủ | Cho phép hard delete draft không chạm FK |
| Duyệt/từ chối có `reviewed_at`; từ chối có `review_note` | Service + đối soát | `ck_speaker_submissions_review` chỉ chặn một phần; đối soát 19.3 | Liên bảng, DB không biểu diễn đủ |
| Admin không duyệt đơn của chính mình | Service | Policy `can_review_submission` → `403 forbidden` | Phụ thuộc danh tính actor, không phải dữ liệu |
| Chỉ Admin quản lý event | Route + service | `RequireAdmin` ở `/api/v1/admin/*`; service gọi `can_manage_events` trên dữ liệu đã khóa | Phòng thủ nhiều lớp (7.10) |
| `users.role` thuộc `user`, `admin` | DB (sau M3) | `ck_users_role` | Loại bỏ giá trị `speaker` khỏi dữ liệu |
| Mỗi đơn có tối đa một tệp `active` và một tệp `pending` | DB | `uq_speaker_submission_files_one_active`, `uq_speaker_submission_files_one_pending` | Tải lên đồng thời không tạo hai tệp hiện hành |
| Chương trình công khai không lộ dữ liệu riêng tư | Service (DTO) | Chỉ trường trong danh sách cho phép; chỉ `approved` | `notes_to_admin`, `review_note`, tệp không bao giờ ra public |

#### 2.3.7. Chuyển đổi từ mô hình v1.2

Chuyển đổi dùng nguyên tắc mở rộng/thu hẹp (expand/contract), migration chỉ tiến, không xóa bảng hay cột có dữ liệu trước khi có chiến lược chuyển dữ liệu và kiểm chứng. Hiện chưa có triển khai production, nên mỗi Phase M là một lần phát hành. Bảng dưới là phần chuyển đổi **của miền nghiệp vụ**; chi tiết DDL, thứ tự phát hành, rollback và các phụ thuộc trước Phase 6 ở 16.3 và 16.4.

| Đối tượng v1.2 | Xử lý | Phase |
|---|---|---|
| `event_registrations` | Đổi tên tại chỗ thành `event_participations`; thêm `participation_type` (điền `attendee`); thay `uq_event_registrations_event_user` bằng `uq_event_participations_active`; mở rộng CHECK trạng thái. Giữ nguyên mọi dòng, id, pid, trạng thái, mốc thời gian | M1 |
| `events.registered_count` | Giữ cột và trường API; nghĩa là số bản ghi `attendee` ở trạng thái `registered`; giá trị không đổi | M1 |
| `ck_events_speaker_required` | Bỏ để Admin publish được khi chưa có Speaker | M1 |
| `events.speaker_id` | Backfill cho event **không phải `draft`** thành bản ghi tham gia `speaker`/`approved` kèm `speaker_submissions` (tiêu đề = `left(title, 200)`, `speaker_bio` lấy từ `speaker_profiles`, `review_note = 'Chuyển đổi tự động từ events.speaker_id (v1.2)'`), đặt `approved_speaker_count = 1`; bỏ qua và báo cáo nếu user đó đã có đăng ký Attendee đang hoạt động ở event. Event `draft` không backfill, đưa vào báo cáo chuyển đổi (Q40). Cột bị đóng băng (không ghi) từ M2; xóa cùng FK và `ix_events_speaker_starts_at` ở M5 sau khi truy vấn kiểm chứng rỗng | M2, M5 |
| `users.role = 'speaker'` | `UPDATE ... SET role = 'user', token_version = token_version + 1` rồi thay `ck_users_role` bằng (`user`, `admin`). Không mất năng lực nào vì quyền Speaker nay theo từng event; mọi JWT cũ của các tài khoản này mất hiệu lực nên họ đăng nhập lại | M3 |
| `speaker_applications` | Đóng băng chỉ đọc từ M3 (không còn endpoint, không code đích nào đọc); xuất (CSV hoặc `pg_dump -t`) trước khi xóa; giữ đến M5; chỉ xóa khi Product duyệt (Q39). Không ánh xạ được sang đơn theo event vì không có tham chiếu event | M3, M5 |
| `speaker_profiles` | Đóng băng chỉ đọc từ M3; `bio` được dùng một lần ở backfill M2 làm `speaker_submissions.speaker_bio` (cắt 2000 ký tự); cùng quy tắc xuất và xóa như trên (Q39) | M2, M3, M5 |
| Enum `Role::Speaker` và các policy quyền sở hữu event | Bỏ khỏi code; thay bằng policy mục 7.10 | M2, M3 |

Đối chiếu từng yêu cầu chức năng v1.2 sang v1.3:

| Yêu cầu v1.2 | Hành vi v1.2 (đã hiện thực) | Đích v1.3 | Phase |
|---|---|---|---|
| FR-SPK-01 | Gửi đơn Speaker toàn cục (#18) | FR-SUB-01 (API-21), theo từng event | M3 |
| FR-SPK-02 | Xem đơn của mình (#19, #20) | FR-SUB-02 (API-22, API-23) | M3 |
| FR-SPK-03 | Admin liệt kê đơn chờ duyệt (#33, #34) | FR-SUB-05, FR-SUB-06 (API-38, API-39) | M3 |
| FR-SPK-04 | Duyệt đơn: đổi `role` thành `speaker` và tạo hồ sơ (#35) | FR-SUB-07 (API-40): chỉ đổi trạng thái bản ghi tham gia của event đó; không đổi `users.role`, không tạo hồ sơ | M3 |
| FR-SPK-05 | Từ chối đơn (#36) | FR-SUB-08 (API-41) | M3 |
| FR-SPK-06 | Thu hồi quyền Speaker (#41) | Bỏ (không còn quyền toàn cục để thu hồi). Speaker tự rút đơn (FR-SUB-04). Gỡ Speaker đã duyệt không thuộc MVP (Q42) | M3 |
| FR-SPK-07 | Xem/sửa hồ sơ Speaker (#21, #22) | Bỏ. `speaker_bio` nằm trong đơn trình bày (FR-SUB-01, FR-SUB-03) | M3 |
| FR-SPK-08 | Hồ sơ Speaker công khai (#23) | FR-PRG-01 (API-16): Speaker đã duyệt theo từng event | M3 |
| FR-EVT-01, 04, 05, 06, 07 | Speaker (chủ sở hữu) hoặc Admin | Chỉ Admin, qua `/api/v1/admin/events` (API-31..35) | M2 |
| FR-EVT-06 | Publish yêu cầu có Speaker đủ điều kiện | Publish không cần Speaker | M1, M2 |
| FR-EVT-09 | Danh sách event của tôi (#17) | Bỏ; mã không dùng lại. Thay bằng FR-EVT-11 cho Admin | M2 |
| FR-EVT-10 | Owner (không email) và Admin (có email) | Chỉ Admin | M2 |
| FR-ADM-04 | Admin quản lý event như owner, gán lại Speaker | Gộp vào FR-EVT-01..07, FR-EVT-10, FR-EVT-11 (chỉ Admin quản lý); không có gán Speaker | M2 |
| FR-REG-01..03 | `event_registrations`, một dòng mỗi cặp, `ON CONFLICT` để kích hoạt lại | `event_participations`, thêm xung đột liên loại (`participation_conflict`) | M1 |

**Giai đoạn chuyển tiếp.** Giữa M2 và M3, đơn Speaker (v1.2) và vai trò `speaker` vẫn tồn tại trong DB và trong các endpoint v1.2 chưa gỡ, nhưng không còn trao quyền quản lý event. Không chức năng mới nào của Speaker (nộp đơn theo event, chương trình công khai, tệp trình bày) được mở ra công khai trước khi các bất biến của nó được DB thực thi ở M3 và M4.

**Tác động đến event hiện có.** Event do Speaker v1.2 tạo giữ nguyên dữ liệu; từ M2 chỉ Admin quản lý chúng, `created_by` còn lại để audit. Draft có `speaker_id` vẫn là draft do Admin quản lý; Speaker cũ không tự động gắn vào, và nếu Product muốn họ trình bày, họ nộp đơn sau khi event được publish.

#### 2.3.8. Quyết định sản phẩm ảnh hưởng đến yêu cầu

Các điểm sau chưa được Product xác nhận; thiết kế dùng giá trị mặc định khuyến nghị và ghi lại phương án thay thế ở 18.2. Đổi một quyết định chỉ thay đổi các FR được nêu.

| Mã | Câu hỏi | Mặc định dùng trong mục 2 | FR bị ảnh hưởng |
|---|---|---|---|
| Q31 | Duyệt Speaker có bắt buộc? | Có (Admin duyệt) | FR-SUB-07, FR-SUB-08, FR-PRG-01 |
| Q32 | Một user vừa Speaker vừa Attendee của cùng event? | Không: một loại tham gia đang hoạt động | FR-REG-01, FR-SUB-01 |
| Q33 | Nhiều chủ đề mỗi Speaker mỗi event? | Không: một đơn đang hoạt động | FR-SUB-01 |
| Q34 | Bắt buộc có tệp ngay khi nộp đơn? | Không: tùy chọn, tải lên/thay đến `speaker_materials_closes_at` | FR-SUB-01, FR-FILE-01 |
| Q35 | Speaker đã duyệt có tính vào sức chứa Attendee? | Không | FR-REG-01, FR-SUB-07 |
| Q36 | Duyệt/từ chối có gửi email giao dịch? | Mặc định MVP lõi: không; khuyến nghị bổ sung sau như tính năng riêng | FR-NOTI-09 |
| Q37 | Tệp đã duyệt có công khai tải xuống? | Không: riêng tư (chủ đơn và Admin) | FR-FILE-04, FR-PRG-02 |
| Q38 | Admin có mở lại đơn bị từ chối? | Không; người nộp nộp đơn mới | FR-SUB-08 |
| Q41 | Admin nộp đơn trình bày và ai duyệt? | Được nộp; không tự duyệt (403) | FR-SUB-01, FR-SUB-07 |
| Q42 | Admin gỡ Speaker đã duyệt? | Không trong MVP; Speaker tự rút | FR-SUB-04 |
| Q43 | Thời hạn giữ tệp | 30 ngày sau từ chối, rút đơn hoặc hủy event; giữ tệp đã duyệt của event `completed` | FR-FILE-06 |

### 2.4. Quản lý event (chỉ Admin)

**Hiện trạng v1.2.** Event do Speaker (chủ sở hữu qua `events.speaker_id`) hoặc Admin quản lý; Speaker gửi `speaker_id` là chính mình; event không thể publish nếu thiếu Speaker đủ điều kiện (`ck_events_speaker_required`); Speaker publish event của mình không qua duyệt (Q2, A2). Các endpoint #26–31 nằm dưới `/api/v1/events`. **Đích v1.3.** Chỉ Admin quản lý event (ADR-019, thay thế quyết định Q2); event không cần Speaker; các endpoint nằm dưới `/api/v1/admin/events` (API-30..36). **Chuyển đổi.** M1 bỏ `ck_events_speaker_required`; M2 chuyển API và policy (2.3.7).

#### 2.4.1. Create Event và Publish Event là hai use case tách biệt

| | Create Event (FR-EVT-01) | Publish Event (FR-EVT-06) |
|---|---|---|
| Kết quả | Event `draft`, chỉ Admin thấy | Event `published`, công khai, nhận đăng ký tham dự và đơn trình bày theo cấu hình |
| Ghi outbox | Không | Có, trong cùng transaction với đổi trạng thái |
| Gửi email | **Không** | Có, bất đồng bộ qua outbox |
| Lặp lại | Mỗi lần tạo một event mới | Lần thứ hai trở đi trả `200`, không có tác dụng phụ |

Lý do không gửi email khi tạo draft:

1. Draft thường chưa đủ thông tin (chưa chốt địa điểm, sức chứa, cấu hình hạn nộp đơn trình bày); email gửi đi không thu hồi được.
2. Draft không công khai và không nhận tham gia: link trong email sẽ trả `404` cho người nhận.
3. Draft có thể bị xóa (FR-EVT-05); thông báo cho một event không tồn tại là sai.
4. Yêu cầu gốc cấm gửi email khi event đang ở trạng thái nháp.

**Bước kích hoạt thông báo** là commit của transaction publish: transaction đó vừa đổi `events.status` sang `published` vừa ghi đúng một dòng `outbox_events` (`dedupe_key = 'event.published:<event_id>'`). Mọi email về sau đều bắt nguồn từ dòng outbox này. Event được publish khi chưa có Speaker nào; email thông báo không chứa thông tin Speaker và không bao giờ nêu đơn `pending`, `rejected` hay `withdrawn` (10.6).

**Publish thành công nhưng enqueue thất bại**: transaction đã commit nên event ở trạng thái `published`, dòng outbox ở `pending`, API trả `200`. Việc enqueue job sau commit chỉ là đường nhanh; `outbox_sweep` sẽ enqueue dòng outbox trong vòng một chu kỳ scheduler (10.4). Không có trạng thái event trung gian kiểu "published nhưng chưa thông báo"; tiến độ thông báo xem qua `notification-summary` (API-37).

Duyệt một Speaker **không** kích hoạt thêm thông báo toàn event nào (FR-NOTI-08).

Cách thu thập đồng ý nhận email vẫn do Product quyết định, thiết kế chỉ chọn phương án mặc định: yêu cầu gốc bắt buộc có đồng ý; mặc định là opt-in tường minh (A4, Q27).

#### 2.4.2. Vòng đời event

```mermaid
stateDiagram-v2
    [*] --> draft: create (Admin)
    draft --> published: publish (Admin)
    draft --> [*]: delete (hard delete)
    published --> cancelled: cancel (Admin)
    published --> completed: scheduler khi ends_at < now
    cancelled --> [*]
    completed --> [*]
```

#### 2.4.3. Các mốc thời gian của event

Bốn mốc cấu hình, tất cả phải không sau `starts_at` (`ck_events_deadlines`). `NULL` nghĩa là mốc rơi về `starts_at`.

| Mốc | Cột | Chặn hành động nào | Mặc định khi `NULL` |
|---|---|---|---|
| Hạn đăng ký tham dự | `registration_closes_at` | Đăng ký Attendee mới (FR-REG-01) | `starts_at` |
| Hạn hủy đăng ký | `cancellation_deadline` | Attendee hủy đăng ký (FR-REG-02) | `starts_at` |
| Hạn nộp đơn trình bày | `speaker_application_closes_at` | Nộp đơn mới và sửa đơn `pending` (FR-SUB-01, FR-SUB-03) | `starts_at` |
| Hạn cập nhật tệp trình bày | `speaker_materials_closes_at` | Khởi tạo tải lên, hoàn tất, xóa tệp (FR-FILE-01..03) | `starts_at` |

Ngoài ra `speaker_applications_enabled` (mặc định `true`) cho phép Admin tắt hẳn việc nhận đơn. Rút đơn (FR-SUB-04) và duyệt (FR-SUB-07) có điều kiện theo `starts_at` như bảng ở 2.3.5, không theo hạn nộp đơn.

#### 2.4.4. Các yêu cầu

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-EVT-01 | Tạo event (API-31) | Admin | `title`, `description`, `starts_at`, `ends_at`, `timezone`, `location`, `capacity`, `registration_closes_at?`, `cancellation_deadline?`, `speaker_applications_enabled?`, `speaker_application_closes_at?`, `speaker_materials_closes_at?`, `max_speakers?` | Vai trò và trạng thái của actor được kiểm tra **trong transaction insert**, trên dòng `users` khóa `FOR SHARE` (5.6). `starts_at > now`, `ends_at > starts_at`. `capacity` 1–100000. `max_speakers` nếu có 1–1000. Bốn mốc ở 2.4.3 nếu có phải `<= starts_at`. Location hợp lệ theo `type`. `speaker_applications_enabled` mặc định `true`. `created_by` là Admin tạo. Không có trường chỉ định Speaker. Không ghi outbox, không gửi email. | `201`, event `draft` | `forbidden`, `validation_failed` |
| FR-EVT-02 | Xem danh sách event công khai (API-14) | Guest | Lọc, sắp xếp, phân trang | Không bao giờ trả `draft`. Mặc định `status=published` và `starts_at >= now`. Không có bộ lọc hay trường theo Speaker. | Danh sách | `validation_failed` |
| FR-EVT-03 | Xem chi tiết event (API-15) | Guest | `event_id` | `draft` chỉ hiện với Admin, người khác nhận `404`. `online_url` chỉ hiện với Admin, người có bản ghi Attendee `registered` của event và Speaker có bản ghi `approved` của event. Kèm trạng thái cửa sổ nộp đơn (đối tượng `speaker_application_window` với `enabled`, `closes_at`, `is_open` trong `EventView`, không phải bảng), `max_speakers`, `approved_speaker_count` và `viewer.participation` của người xem. | Chi tiết | `not_found` |
| FR-EVT-04 | Cập nhật event (API-32) | Admin | Các trường được phép, kể cả `speaker_applications_enabled`, `speaker_application_closes_at`, `speaker_materials_closes_at`, `max_speakers` | `draft`: sửa mọi trường. `published`: sửa nội dung, thời gian, địa điểm, `capacity` (không thấp hơn `registered_count`), các mốc thời hạn, `speaker_applications_enabled` và `max_speakers` (không thấp hơn `approved_speaker_count`). Tắt `speaker_applications_enabled` chặn nộp đơn mới và sửa đơn `pending`; duyệt, từ chối và rút đơn vẫn hoạt động. `cancelled`/`completed`: không sửa. Giá trị sau khi gộp phải thỏa các ràng buộc như FR-EVT-01; chỉ khi `starts_at` thật sự đổi mới yêu cầu nó ở tương lai. Khóa event `FOR UPDATE` rồi khóa actor `FOR SHARE` và kiểm tra quyền trong transaction (7.10). | `200` | `forbidden`, `not_found`, `invalid_state_transition`, `capacity_below_registrations`, `speaker_limit_below_approved`, `validation_failed` |
| FR-EVT-05 | Xóa event (API-33) | Admin | `event_id` | Chỉ `draft` (draft không thể có bản ghi tham gia). Hard delete. Kiểm tra quyền trong transaction như FR-EVT-04. | `204` | `invalid_state_transition` |
| FR-EVT-06 | Publish event (API-34) | Admin | `event_id` | Từ `draft`. **Không cần Speaker**; publish được khi chưa có đơn nào. Quyền actor được kiểm tra **sau khi** khóa event `FOR UPDATE` và khóa actor `FOR SHARE` trong cùng transaction. `starts_at > now`. Mốc đóng đăng ký tham dự (nếu có) `> now`. Trong **cùng transaction**: cập nhật trạng thái và ghi `outbox_events` (`event.published`, kèm `fanout_upper_bound`). Publish lại event đã `published` trả `200`, không ghi outbox mới. Enqueue sau commit lỗi không đổi kết quả (2.4.1). Sau publish, đăng ký tham dự và nộp đơn trình bày mở theo cấu hình. | `200` | `forbidden`, `invalid_state_transition`, `validation_failed` |
| FR-EVT-07 | Hủy event (API-35) | Admin | `reason` (1–1000 ký tự) | Từ `published`. Hủy lại event đã `cancelled` trả `200`. Bản ghi tham gia (Attendee và Speaker) giữ nguyên trạng thái; trạng thái hiệu lực suy ra từ event. Event `cancelled` chặn đăng ký tham dự mới và đơn trình bày mới. Tệp của đơn thuộc event đã hủy được xóa sau thời hạn giữ (FR-FILE-06). Kiểm tra quyền trong transaction như FR-EVT-04. | `200` | `invalid_state_transition` |
| FR-EVT-08 | Tự động hoàn tất | System | — | `published` và `ends_at < now` → `completed`. | — | — |
| FR-EVT-10 | Danh sách người tham dự (API-36) | Admin | Phân trang | Chỉ bản ghi tham gia `attendee`. Admin thấy tên, email và thời điểm đăng ký. Speaker đã duyệt và Attendee không có endpoint này; họ chỉ thấy số chỗ công khai (`registered_count`, `seats_remaining`). | Danh sách | `forbidden`, `not_found` |
| FR-EVT-11 | Danh sách mọi event, kể cả draft (API-30) | Admin | Lọc `status`, thời gian, phân trang | Không có bộ lọc theo Speaker. Kèm `registered_count` và `approved_speaker_count`. | Danh sách | `forbidden`, `validation_failed` |

Mã FR-EVT-09 của v1.2 (danh sách event của Speaker) bị bỏ và không dùng lại.

**Hiện trạng v1.2** của FR-EVT-01..07 cho "Owner" là Speaker có `events.speaker_id = actor.id` và hiện đang `role=speaker`; Admin quản lý mọi event. Ở đích v1.3 không còn khái niệm Owner. **Chuyển đổi:** M2 (2.3.7).

### 2.5. Đăng ký tham dự (Attendee)

**Hiện trạng v1.2.** Bảng `event_registrations` (một dòng mỗi cặp event, user; `uq_event_registrations_event_user`), kích hoạt lại bằng `ON CONFLICT ... DO UPDATE ... WHERE status='cancelled'` trong `src/models/event_registrations.rs`; mọi vai trò đăng ký được. **Đích v1.3.** Bản ghi tham gia `participation_type = 'attendee'` trong `event_participations`; cơ chế khóa và bộ đếm giữ nguyên; thêm kiểm tra xung đột với đơn trình bày. **Chuyển đổi.** M1.

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-REG-01 | Đăng ký tham dự (API-17) | User (đã xác minh, `active`; Admin cũng được) | `event_id` | Event `published`. `now < coalesce(registration_closes_at, starts_at)`. Chưa có tham gia đang hoạt động của cùng event: Attendee `registered` thì `already_registered`; Speaker `pending` hoặc `approved` thì `participation_conflict`. `registered_count < capacity`. Nếu có bản ghi Attendee `cancelled`, bản gần nhất được kích hoạt lại (cùng `pid`); nếu không thì tạo dòng mới. Bản ghi Speaker `rejected` hoặc `withdrawn` không cản đăng ký. Toàn bộ kiểm tra và ghi nằm trong một transaction có khóa dòng event rồi khóa các dòng tham gia của (event, user). Speaker không tính vào sức chứa. | `201` + registration | `not_found` (draft hoặc không tồn tại), `event_not_open_for_registration`, `already_registered`, `participation_conflict`, `event_full`, `service_unavailable` (lock timeout) |
| FR-REG-02 | Hủy đăng ký (API-20) | Chủ đăng ký | `registration_id` | Đăng ký thuộc về actor (nếu không: `404`). Event `published`. `now < coalesce(cancellation_deadline, starts_at)`. Đã hủy rồi thì trả `200`. Giảm `registered_count` trong cùng transaction. | `200` | `not_found`, `cancellation_window_closed`, `event_not_open_for_registration` |
| FR-REG-03 | Lịch sử đăng ký (API-18, API-19) | User | `status`, `time` (`upcoming` / `past` / `all`), phân trang | Chỉ bản ghi Attendee của chính mình. Kèm trạng thái event. | Danh sách, chi tiết | `not_found` |
| FR-REG-04 | Chuyển từ Speaker sang Attendee | User | `event_id` | Không có thao tác riêng: người dùng rút đơn (FR-SUB-04) hoặc bị từ chối, rồi đăng ký bằng FR-REG-01. Mỗi bước là một transaction độc lập. Quy tắc chuyển loại ở 2.3.5. | Như FR-REG-01 | Như FR-REG-01 |
| FR-REG-05 | Xem số chỗ | Guest | `event_id` | `capacity`, `registered_count` và `seats_remaining` là công khai trên event đã publish. Danh tính Attendee không bao giờ công khai. | Trong chi tiết event | — |

Bản ghi Attendee `registered` là tham gia đã xác nhận ngay; không có trạng thái chờ duyệt.

### 2.6. Đơn trình bày và tệp trình bày

Mục mới của v1.3, **chưa hiện thực**; hiện thực ở Phase M3 (đơn, duyệt, chương trình công khai) và M4 (tệp). **Hiện trạng v1.2** chỉ có đơn Speaker toàn cục (2.3.1), không có chủ đề, không có tệp và không có chương trình công khai theo event.

Mỗi đơn thuộc đúng một event và một user. Nội dung đơn gồm: `topic_title` (bắt buộc, 3–200 ký tự); `topic_description` (tùy chọn, tối đa 5000); `speaker_bio` (tùy chọn, tối đa 2000, công khai sau khi duyệt); `tags` (tùy chọn, tối đa 10, mỗi tag 2–50 ký tự); `estimated_duration_minutes` (tùy chọn, 5–480); `notes_to_admin` (tùy chọn, tối đa 2000, riêng tư). Tên Speaker lấy từ `users.name`, không nhập tay.

#### 2.6.1. Đơn trình bày

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-SUB-01 | Nộp đơn (API-21) | User (đã xác minh, `active`; Admin cũng được) | `topic_title`, các trường tùy chọn ở trên | Event `published`, `speaker_applications_enabled`, `now < coalesce(speaker_application_closes_at, starts_at)`. Chưa có tham gia đang hoạt động của (event, user): Attendee `registered` hoặc đơn `pending`/`approved` thì `participation_conflict`. Tệp không bắt buộc; tải lên sau khi đơn được tạo (FR-FILE-01). Tạo trong **một transaction** bản ghi tham gia `speaker`/`pending` và `speaker_submissions`. Bản ghi `rejected`/`withdrawn` trước đó không cản; đơn mới là bản ghi mới. Không ảnh hưởng sức chứa Attendee. | `201`, đơn `pending` | `not_found` (draft hoặc không tồn tại), `event_not_open_for_speaker_applications`, `participation_conflict`, `validation_failed`, `service_unavailable` |
| FR-SUB-02 | Xem đơn của mình (API-22, API-23) | Chủ đơn | `status`, phân trang; `submission_id` | Chỉ đơn của chính mình (người khác nhận `404`). Trả trạng thái, trạng thái hiệu lực (`event_cancelled`, `event_completed`), `review_note` (phản hồi của Admin), `notes_to_admin` của mình, tệp hiện hành, cờ `can_edit` và `can_manage_files`. | Danh sách/chi tiết | `not_found` |
| FR-SUB-03 | Sửa đơn chờ duyệt (API-24) | Chủ đơn | Các trường nội dung (PATCH) | Chủ đơn mới thấy đơn (người khác nhận `404`). Chỉ sửa khi đơn `pending` và cùng cửa sổ với FR-SUB-01; đơn đã `approved`, `rejected` hoặc `withdrawn` trả `409 submission_not_pending` (trạng thái không cho phép, 7.10). Đơn `approved` không sửa nội dung (2.3.5). Khóa event `FOR SHARE`, bản ghi tham gia `FOR SHARE`, đơn `FOR UPDATE` (5.6). Sửa không làm đổi trạng thái hay thời điểm nộp. | `200` | `not_found`, `submission_not_pending` (đơn không ở `pending`), `event_not_open_for_speaker_applications`, `validation_failed`, `service_unavailable` |
| FR-SUB-04 | Rút đơn (API-25) | Chủ đơn | `submission_id` | Từ `pending` hoặc `approved`. Event `published` và `now < starts_at`. Rút đơn `approved` giảm `approved_speaker_count` (guarded) trong cùng transaction. Đã `withdrawn` thì trả `200`. Tệp `active` của đơn được xóa sau thời hạn giữ (FR-FILE-06). | `200` | `not_found`, `submission_not_pending` (đơn đã `rejected`), `event_not_open_for_speaker_applications` (`reason`: `cancelled`, `completed`), `withdrawal_window_closed` (đã tới `starts_at`), `service_unavailable` |
| FR-SUB-05 | Hàng đợi duyệt (API-38) | Admin | `event_id`, `status` (mặc định `pending`), phân trang | Xếp theo `submitted_at` tăng dần. Lọc `status=approved` theo `event_id` cho ra danh sách Speaker đã duyệt của event. | Danh sách | `forbidden`, `validation_failed` |
| FR-SUB-06 | Chi tiết đơn để duyệt (API-39) | Admin | `submission_id` | Trả nội dung đầy đủ gồm `notes_to_admin`, thông tin người nộp (tên, email), tệp hiện hành, người duyệt. | Chi tiết | `forbidden`, `not_found` |
| FR-SUB-07 | Duyệt đơn (API-40) | Admin | `review_note` (tùy chọn) | Đơn `pending`. Event `published` và `starts_at > now`. Người nộp `active` và **khác Admin đang duyệt**. `approved_speaker_count < max_speakers` nếu đặt. Trong **một transaction**: bản ghi tham gia → `approved`, ghi `reviewed_by`, `reviewed_at` và `review_note` trên đơn, `approved_speaker_count + 1` bằng biểu thức SQL. Duyệt lại đơn `approved` trả `200`. Đơn `rejected` thì `submission_not_pending`. Không đổi `users.role`, không tạo hồ sơ, không gửi thông báo toàn event. | `200` | `forbidden` (tự duyệt), `not_found`, `submission_not_pending`, `speaker_limit_reached`, `applicant_not_active`, `event_not_open_for_speaker_applications` (`reason`: `cancelled`, `completed`, `closed`), `service_unavailable` |
| FR-SUB-08 | Từ chối đơn (API-41) | Admin | `review_note` (bắt buộc, 1–1000 ký tự) | Đơn `pending`. Event `published`. Admin khác người nộp. Bản ghi tham gia → `rejected`, ghi `reviewed_by`, `reviewed_at`, `review_note` (là phản hồi hiển thị cho chủ đơn). Từ chối lại đơn `rejected` trả `200`, ghi chú giữ nguyên. Đơn `approved` thì `submission_not_pending`. Admin không mở lại đơn đã từ chối (Q38). | `200` | `forbidden` (tự duyệt), `not_found`, `submission_not_pending`, `validation_failed` |

Hai Admin duyệt cùng một đơn đồng thời cho ra một kết quả nhất quán: giao dịch đến sau thấy trạng thái đã đổi (lặp lại thì `200`, đối nghịch thì `submission_not_pending`). Duyệt đồng thời nhiều đơn của cùng event không vượt `max_speakers` nhờ khóa `events FOR UPDATE` và `ck_events_approved_speaker_count_range` làm lưới an toàn (ADR-020).

Nếu chỉ có một Admin và chính Admin đó nộp đơn thì đơn ở `pending` cho đến khi có Admin thứ hai hoặc người nộp rút đơn; đây là hệ quả có chủ ý của quy tắc không tự duyệt (Q41).

#### 2.6.2. Tệp trình bày

Tệp trình bày là PDF hoặc PPTX, lưu ở object storage riêng tư (S3-compatible), PostgreSQL chỉ giữ metadata và quyền sở hữu (`speaker_submission_files`). Mỗi đơn có tối đa một tệp `active` (tệp hiện hành) và một tệp `pending`. Kiến trúc lưu trữ ở 4.5, cấu hình ở 13, bảo mật truy cập ở 11.18.

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-FILE-01 | Khởi tạo tải lên (API-26) | Chủ đơn | `filename`, `content_type`, `size_bytes` | Đơn `pending` hoặc `approved`; event `published`; `now < coalesce(speaker_materials_closes_at, starts_at)`. Phần mở rộng `.pdf` hoặc `.pptx` (không phân biệt hoa thường); `content_type` khớp loại; `size_bytes` từ 1 đến `max_size_bytes` (mặc định 25 MB, trần cứng 100 MB). Tạo dòng `pending` **trước**, rồi mới cấp URL ký trước (presigned PUT, TTL 600 giây); object key là `submission-files/<file_pid>`, không lấy từ đầu vào. Mỗi đơn có tối đa một tệp `pending`: nếu đã có, tệp `pending` cũ chuyển `deleted` trong cùng transaction rồi dòng mới được tạo (chủ đơn bắt đầu lại). Mỗi đơn được khởi tạo tối đa `max_upload_inits_per_hour` (mặc định 5) lần trong 60 phút, đếm dưới khóa `speaker_submissions FOR UPDATE`; thêm giới hạn tần suất ở edge. | `201` + URL tải lên | `not_found`, `submission_not_pending` (đơn `rejected` hoặc `withdrawn`), `event_not_open_for_speaker_applications` (`reason`: `cancelled`, `completed`), `materials_window_closed`, `validation_failed`, `upload_limit_reached`, `upload_not_pending` (chỉ khi race vượt qua khóa, lưới an toàn), `service_unavailable` (lock timeout), `internal_server_error` (lỗi ký URL hoặc cấu hình storage cục bộ; 4.5.9) |
| FR-FILE-02 | Hoàn tất và kiểm tra tệp (API-27) | Chủ đơn | — | Tệp phải đang `pending` và `now() < upload_expires_at + pending_upload_grace_seconds` (4.5.3); hai điều kiện này được kiểm tra **trước** khi gọi storage. Ngoài transaction DB: `stat` kích thước phải bằng `declared_size_bytes` và không quá giới hạn; chỉ khi `stat` trả NotFound mới gán `file_missing` (`403` không bao giờ được coi là object không tồn tại, 4.5.9); đọc vài byte đầu để kiểm chữ ký (`%PDF-` cho PDF, `PK\x03\x04` cho PPTX). Sau đó transaction DB đặt tệp `active` (tệp `active` trước đó thành `superseded` cùng transaction) hoặc `rejected` kèm `rejection_reason` (`file_too_large`, `file_size_mismatch`, `file_signature_mismatch`, `file_missing`). Gọi lại `complete` cho tệp đã `active` trả `200` với tệp hiện hành (idempotent). | `200` tệp `active` | `validation_failed` (tệp bị `rejected`), `upload_expired`, `upload_not_pending` (tệp `rejected`, `expired`, `superseded`, `deleted`), `submission_not_pending`, `materials_window_closed`, `event_not_open_for_speaker_applications`, `service_unavailable` (storage lỗi tạm thời hoặc trả `403`, dòng giữ `pending`; 4.5.9), `internal_server_error` (`stat` thiếu `content_length` hoặc lỗi storage không phân loại được, dòng giữ `pending`; 4.5.9) |
| FR-FILE-03 | Xóa tệp (API-28) | Chủ đơn | `file_id` | Tệp `pending` hoặc `active` chuyển `deleted` trong hạn cập nhật tệp. Xóa lại tệp đã `deleted` trả `204`. Object được dọn bởi task nền, không xóa đồng bộ trong transaction. | `204` | `not_found`, `upload_not_pending` (tệp `superseded`, `rejected`, `expired`), `materials_window_closed` |
| FR-FILE-04 | Tải xuống tệp (API-29, API-42) | Chủ đơn (API-29), Admin (API-42) | `file_id` | Chỉ cấp URL tải xuống ký trước (TTL 300 giây) **sau khi** kiểm tra quyền, và chỉ cho tệp `active`. Tệp `superseded`, `rejected`, `expired`, `deleted` không bao giờ tải được. Không có URL công khai. Người khác (kể cả Speaker khác) nhận `404`. | `200 { url, expires_at }` | `not_found`, `internal_server_error` (lỗi ký URL hoặc cấu hình storage cục bộ; 4.5.9) |
| FR-FILE-05 | Thay tệp | Chủ đơn | Như FR-FILE-01, FR-FILE-02 | Không có endpoint riêng: hoàn tất tải lên mới (FR-FILE-02) đặt tệp mới `active` và tệp cũ `superseded` trong cùng transaction. Tệp `superseded` không tải được và bị xóa object ở lần dọn tiếp theo. | Như FR-FILE-02 | Như FR-FILE-02 |
| FR-FILE-06 | Dọn dẹp và lưu giữ | System (task `submission_file_cleanup`, mỗi 10 phút) | — | (1) Tệp `pending` quá `upload_expires_at + pending_upload_grace_seconds` → `expired`. (2) Tệp `active` của đơn `rejected` hoặc `withdrawn`, hoặc của event `cancelled`, → `deleted` sau `ended_file_retention_days` (30 ngày). Tệp đã duyệt của event `completed` được giữ (Q43). (3) Với tệp `superseded`, `rejected`, `expired`, `deleted` chưa xóa object: xóa object (object không tồn tại coi là thành công) rồi đặt `object_deleted_at`. Idempotent. | — | — |
| FR-FILE-07 | Giới hạn loại và kích thước | System | — | Chỉ PDF và PPTX (không `.ppt`, `.pptm`). Kích thước cấu hình được. Chưa quét mã độc ở MVP (ADR-022); rủi ro tồn dư được ghi nhận ở 11.18. | — | — |

Tệp riêng tư với chủ đơn và Admin; chưa bao giờ công khai (Q37). Chủ đơn không tải lên, thay hoặc xóa được khi đơn đã `rejected` hoặc `withdrawn`.

#### 2.6.3. Chương trình công khai

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-PRG-01 | Xem chương trình công khai của event (API-16) | Guest | `event_id` | Chỉ event không ở `draft` (draft trả `404`). Chỉ đơn `approved`. Sắp theo `reviewed_at`, `id`. Mỗi mục: `submission_id`, `topic_title`, `topic_description`, `tags`, `estimated_duration_minutes`, và Speaker (`id` là pid user, `name`, `bio` là `speaker_bio`). | Danh sách | `not_found` |
| FR-PRG-02 | Dữ liệu riêng tư không lộ | System | — | Chương trình không bao giờ chứa `notes_to_admin`, `review_note`, tệp hay URL tệp, email người nộp, hay đơn `pending`, `rejected`, `withdrawn`. Thông báo email và thống kê công khai cũng không nêu các đơn này. | — | — |
| FR-PRG-03 | Số Speaker đã duyệt | Guest | `event_id` | `approved_speaker_count` và `max_speakers` hiện trong chi tiết event (FR-EVT-03). | Trong chi tiết event | — |

### 2.7. Email Notifications

**Hiện trạng v1.2.** Email `event.published` có dòng "Diễn giả: {{ speaker.name }}" lấy từ `users` qua `events.speaker_id` (`src/services/email_notifications.rs`, mẫu `src/mailers/event_notifications/event_published/{html,text}.t`). **Đích v1.3.** Mẫu không còn Speaker. **Chuyển đổi.** M2 (mẫu và truy vấn không còn `speaker_id`).

| Mã | Chức năng | Actor | Quy tắc nghiệp vụ |
|---|---|---|---|
| FR-NOTI-01 | Thông báo khi event được publish | System | Kích hoạt bởi `outbox_events` loại `event.published`, chỉ được ghi khi transaction publish commit. Không bao giờ gửi cho event `draft`. Event có thể được publish khi chưa có Speaker, nên mẫu email không giả định có Speaker và không chứa thông tin Speaker. |
| FR-NOTI-02 | Chọn người nhận | System | Phạm vi theo ID: user có `id <= fanout_upper_bound` (`max(users.id)` mà transaction publish nhìn thấy; là giới hạn ID, không phải snapshot theo thứ tự commit). Trong phạm vi đó, nhận nếu tại thời điểm fan-out xét tới user: `status=active`, đã xác minh email, preference `event_published` có `email_enabled=true` (A4, A16, 10.5.1). Loại tham gia không ảnh hưởng người nhận. |
| FR-NOTI-03 | Chống gửi trùng | System | Mỗi cặp (loại thông báo, event, user) có đúng một bản ghi `email_notifications` (unique `dedupe_key`). Worker chỉ gửi khi giành được lease hợp lệ của bản ghi. |
| FR-NOTI-04 | Kiểm tra lại trước khi gửi | System | Ngay trước khi gửi: event vẫn `published`, user vẫn `active` và vẫn bật preference. Nếu không: `skipped` kèm lý do. |
| FR-NOTI-05 | Retry | System | Lỗi tạm thời được thử lại theo exponential backoff có giới hạn, tối đa 5 lần thử tính cả lần đầu (cấu hình được). Lịch retry và số lần thử lưu trong DB (10.4). Lỗi vĩnh viễn không retry. |
| FR-NOTI-06 | Theo dõi và xử lý lỗi | Admin | Xem email `failed`, xem lý do, retry thủ công. Xem tổng hợp trạng thái theo event. |
| FR-NOTI-07 | Hủy nhận | User/Guest | Mỗi email có link hủy nhận loại thông báo đó. |
| FR-NOTI-08 | Không thông báo toàn event khi duyệt Speaker | System | Duyệt, từ chối hay rút đơn không ghi dòng outbox `event.published` và không kích hoạt email gửi cho toàn bộ người đăng ký nhận tin. Không email nào nêu chủ đề của đơn `pending`, `rejected` hoặc `withdrawn`. |
| FR-NOTI-09 | [Tùy chọn, Q36] Email kết quả duyệt gửi người nộp | System | Không thuộc MVP lõi; mặc định MVP chỉ hiển thị trạng thái và `review_note` ở "Đơn của tôi". Nếu Product chấp thuận làm tính năng bổ sung: email giao dịch (không bị chặn bởi preference tiếp thị) cho **một** người nhận là người nộp, đi qua cùng cơ chế outbox, lease và retry; thiết kế ở 10.13. Không gửi email khi nộp đơn. |

### 2.8. Administration

| Mã | Chức năng | Quy tắc nghiệp vụ |
|---|---|---|
| FR-ADM-01 | Danh sách/chi tiết user (API-43, API-44) | Lọc theo `role` (`user`, `admin`), `status`, tìm theo email/tên. Chi tiết kèm `registration_count` (số bản ghi Attendee) và `speaker_submission_count` (số đơn trình bày). |
| FR-ADM-02 | Khóa tài khoản (`suspend`, API-45) | Không áp dụng cho chính mình hoặc tài khoản `admin`. Ghi lý do. Tăng `token_version`, tăng `password_reset_generation` và xóa reset token (job reset còn chờ không được phát hành token, kể cả sau khi mở khóa). Khóa tài khoản không tự đổi trạng thái các bản ghi tham gia của user; đơn `pending` của user bị khóa không duyệt được cho đến khi mở khóa (`applicant_not_active`). |
| FR-ADM-03 | Mở khóa (`reactivate`, API-46) | Từ `suspended` về `active`. |
| FR-ADM-04 | Quản lý mọi event | Admin là actor duy nhất quản lý event: FR-EVT-01..07, FR-EVT-10, FR-EVT-11. Không có Owner và không có thao tác gán Speaker. |
| FR-ADM-05 | Quản lý email lỗi (API-47, API-48) | Xem danh sách, retry từng bản ghi `failed`. |
| FR-ADM-06 | Tạo Admin | Chỉ qua CLI task `create_admin` trên server, không có API. |
| FR-ADM-07 | Duyệt đơn trình bày | Hàng đợi, chi tiết, tải tệp (API-42), duyệt và từ chối: FR-SUB-05..08 và FR-FILE-04. Mọi route nằm dưới `/api/v1/admin/*` dùng `RequireAdmin`; service vẫn kiểm tra policy trên dữ liệu đã khóa. |

**Hiện trạng v1.2.** `POST /admin/users/{id}/revoke-speaker` (#41) đổi `role` về `user` và tăng `token_version`; chi tiết user có `managed_event_count` (số event có `speaker_id` là user đó); FR-ADM-04 cho phép gán lại Speaker. **Đích v1.3.** Các thao tác này bỏ cùng với Speaker toàn cục. **Chuyển đổi.** M2 bỏ `managed_event_count` và gán Speaker; M3 bỏ `revoke-speaker`.

---

## 3. Non-Functional Requirements

Các con số dưới đây là **[Target]**: mục tiêu thiết kế cần Product/Ops xác nhận, đặc biệt sau khi có ước lượng tải thực tế (xem Q1 mục 18). Các mục tiêu của v1.2 được giữ; v1.3 bổ sung yêu cầu cho đơn trình bày và tệp trình bày. Kết quả load test của Phase 6 WS-C (`docs/load-test-report.md`) đo trên mô hình v1.2 và phải chạy lại ở P6-R (16.5).

### 3.1. Security

- Mật khẩu băm Argon2id ([Loco] `hash_password`). Không lưu, không log plaintext.
- Token xác minh email, reset mật khẩu lưu dưới dạng SHA-256 hash; token gốc chỉ xuất hiện trong email.
- Mọi API trừ nhóm public yêu cầu JWT hợp lệ, user tồn tại, `status=active`, `token_version` khớp.
- Authorization kiểm tra ở service layer cho từng tài nguyên, chống BOLA; không có quyền Speaker toàn cục; chỉ Admin quản lý event (7.10, 7.13).
- Chương trình công khai chỉ chứa đơn `approved` và các trường công khai; `notes_to_admin`, `review_note`, tệp, email người nộp và đơn `pending`/`rejected`/`withdrawn` không bao giờ ra public (FR-PRG-02).
- Tệp trình bày: chỉ PDF/PPTX, kiểm tra phần mở rộng, `Content-Type`, chữ ký tệp và kích thước; object key không đoán được và không lấy từ đầu vào; bucket riêng tư, không ACL công khai; URL ký trước ngắn hạn chỉ cấp sau khi kiểm tra quyền; credential của storage không tới trình duyệt. Chưa quét mã độc ở MVP, rủi ro tồn dư ghi ở 11.18 và ADR-022.
- TLS bắt buộc ở mọi kết nối public, kể cả origin của object storage; kết nối DB và SMTP dùng TLS ở production.
- Secret chỉ đến từ biến môi trường hoặc secret manager.
- Chi tiết tại [mục 11](#11-security-architecture).

### 3.2. Performance

| Chỉ số | [Target] |
|---|---|
| p95 latency API đọc (danh sách, chi tiết event, chương trình công khai) | < 300 ms ở tải dự kiến |
| p95 latency đăng ký tham dự, nộp đơn trình bày | < 500 ms, kể cả khi tranh chấp trên một event |
| p95 latency duyệt/từ chối đơn | < 500 ms, kể cả khi nhiều Admin duyệt đồng thời trên một event |
| p95 latency cấp URL ký trước (khởi tạo tải lên, URL tải xuống) | < 300 ms; ký URL là phép tính cục bộ, không gọi storage |
| p95 latency hoàn tất tải lên (API-27) | < 2 giây với tệp 25 MB; chỉ `stat` và đọc vài byte đầu, không tải toàn bộ tệp (V23) |
| Thời gian từ publish đến khi job fan-out bắt đầu | < 5 giây khi enqueue tức thì thành công; < 2 phút khi phải nhờ `outbox_sweep` (chu kỳ 1 phút + thời gian khởi động subprocess của scheduler) |
| Độ trễ giữa hai lần thử lại | `backoff` tính theo 10.4 cộng tối đa một chu kỳ sweep (≤ 60 giây) |
| Tốc độ gửi email | Bị giới hạn bởi quota provider (SES sandbox/production) và `num_workers`; cấu hình được |

Các biện pháp: index theo truy vấn chính (mục 6), phân trang bắt buộc, transaction ngắn, không gọi mạng ngoài (SMTP, object storage) trong transaction. Byte của tệp trình bày không đi qua API: trình duyệt `PUT`/`GET` trực tiếp với storage, nên giới hạn body 1 MB của API và nginx giữ nguyên (4.5.4).

### 3.3. Scalability

- API stateless (JWT), có thể chạy nhiều instance sau load balancer; SPA là tệp tĩnh trong cùng image.
- Worker scale bằng `queue.num_workers` và số process; Postgres queue dùng `FOR UPDATE SKIP LOCKED` cho dequeue đồng thời [Loco].
- Giới hạn đã biết: (1) đăng ký tham dự, nộp đơn và duyệt đơn trên **một** event được tuần tự hóa bởi khóa dòng event; (2) PostgreSQL là điểm nghẽn chung cho dữ liệu và queue; (3) dung lượng object storage tăng theo số tệp được giữ (tệp đã duyệt của event `completed` được giữ, Q43). Ngưỡng cần chuyển hướng ghi trong ADR-009, ADR-010, ADR-011, ADR-020.

### 3.4. Reliability

- Không mất yêu cầu thông báo khi publish đã commit, với điều kiện database còn nguyên và worker/scheduler hoạt động trở lại (outbox + sweep).
- Không vượt sức chứa, không vượt giới hạn Speaker, không có hai tham gia đang hoạt động của cùng người ở cùng event (bảo đảm ở tầng DB bằng khóa, partial unique index, CHECK; 6.11).
- Email: **at-least-once** ở mức nỗ lực, có chống trùng ở tầng ứng dụng. Không cam kết exactly-once (xem 10.8).
- Mọi việc bất đồng bộ có trạng thái trong DB được phục hồi bằng lease hết hạn + scheduler sweep, không phụ thuộc vào retry hay reaper của Loco. Số lần thử có giới hạn, kể cả khi worker chết giữa chừng (10.4).
- Email xác minh/reset là best-effort có retry giới hạn; người dùng luôn có đường tự phục hồi ("gửi lại") (7.2, ADR-014).
- Tệp trình bày: theo quy tắc "dòng trước, URL sau", mọi object có thể tồn tại trong bucket đều có dòng metadata; lỗi storage không làm hỏng dữ liệu DB (dòng giữ `pending`, gọi lại được); task `submission_file_cleanup` idempotent dọn object của tệp đã thay, bị từ chối, hết hạn hoặc bị xóa (4.5.6, 10.1).

### 3.5. Availability

- [Target] 99.5% theo tháng cho API (chưa phải SLA).
- Graceful shutdown: Loco `serve` mặc định có graceful shutdown [Loco]; worker dừng nhận job mới khi nhận tín hiệu.
- Email provider lỗi không làm API lỗi, vì gửi email nằm ngoài request.
- Object storage lỗi chỉ ảnh hưởng các thao tác tệp (`503 service_unavailable` khi xác minh object ở API-27 gặp lỗi tạm thời; lỗi ký URL hoặc cấu hình cục bộ là `500`, 4.5.9); đăng ký tham dự, nộp đơn, duyệt và chương trình công khai vẫn hoạt động.
- Database là single point of failure trong MVP. Giảm thiểu bằng backup và PITR; nền tảng là máy ảo trung lập với docker-compose production (Q8 đã quyết, 14.1).

### 3.6. Maintainability

- Theo convention thư mục của Loco, thêm `services/` và `authz/` cho business logic.
- Không có repository layer chung; SeaORM entity + model method là đủ (ADR-004).
- Lint: `cargo clippy -D warnings`, `cargo fmt --check` trong CI.
- Migration chỉ tiến, có `down` cho môi trường dev; không sửa migration đã áp dụng (ADR-023).

### 3.7. Observability

- Log có cấu trúc qua `tracing` của Loco, format `json` ở production [Loco].
- `x-request-id` cho mỗi request [Loco `request_id`], xuất hiện trong log và được trả về client.
- Log worker kèm `job_id`, `email_notification_id`, `attempt`.
- Thao tác tệp log `file_pid`, `submission_pid`, `user_pid`, không bao giờ log URL ký trước, `object_key` hay credential (10.10, 11.13).
- Chỉ số vận hành MVP lấy từ DB (số email `failed`, tuổi của outbox `pending`, số job `queued` trong `pg_loco_queue`, số tệp `pending` quá hạn và số object chờ xóa) qua endpoint admin, task `ops_report` và truy vấn giám sát. Prometheus/OpenTelemetry để sau (không có sẵn trong Loco, cần thêm crate).

### 3.8. Data Integrity

- Ràng buộc nghiệp vụ quan trọng được bảo vệ ở **cả hai tầng**: service kiểm tra để trả lỗi rõ ràng; DB có FK, UNIQUE, partial unique index, CHECK để chặn trường hợp lọt (bảng bất biến ở 6.11.5).
- Trạng thái của đơn trình bày chỉ lưu ở một chỗ (`event_participations.status`); `speaker_submissions` không có cột trạng thái (6.2.3).
- Mọi timestamp là `timestamptz`, lưu UTC.
- Không xóa cứng dữ liệu có giá trị lịch sử (đăng ký, đơn trình bày, event đã publish; dữ liệu v1.2 chỉ xóa theo 16.3 và Q39). Dòng metadata tệp được giữ khi object bị dọn (Q46).

### 3.9. Backup and Recovery

| Mục | [Target] |
|---|---|
| RPO | ≤ 5 phút với PITR; ≤ 24 giờ nếu chỉ có snapshot hằng ngày. Object storage: ≤ 24 giờ (sao chép hoặc versioning hằng ngày, 14.7) |
| RTO | ≤ 4 giờ |
| Lưu giữ backup | 14 ngày |
| Diễn tập khôi phục | Mỗi quý, khôi phục DB **và** object storage ra môi trường tách biệt và chạy smoke test |

Job queue nằm trong cùng database nên được backup cùng lúc. Sau khi khôi phục về một thời điểm cũ, chạy sweep để enqueue lại outbox/email chưa hoàn tất (xem 12.5). Metadata tệp ở DB và object ở storage được sao lưu riêng; sau khi khôi phục, chạy truy vấn đối soát tệp (19.3.2) để phát hiện dòng `active` thiếu object và object không có dòng (4.5.10).

---

## 4. System Architecture

**Hiện trạng v1.2.** Sơ đồ của bản trước đặt frontend React/Next.js trên một static hosting/CDN riêng, gọi API khác origin qua CORS, và không có object storage. Backend thực tế trên `main` chưa phục vụ SPA nào (chưa có mã frontend) và chưa dùng storage. **Đích v1.3.** Một Docker image chứa backend và bản build của SPA; API process phục vụ SPA và `/api/v1` trên **cùng origin**; tệp trình bày nằm ở object storage riêng tư. **Chuyển đổi.** Storage ở M4; SPA và `static` middleware ở release đầu tiên đưa SPA vào image (16.3.10).

### 4.1. System Context Diagram

```mermaid
flowchart LR
    people["Guest / User / Speaker của event / Admin<br/>(trình duyệt chạy Vite SPA)"]
    sys["Event Management Platform<br/>Loco: SPA tĩnh + REST API cùng origin<br/>PostgreSQL"]
    obj["Object storage riêng tư<br/>S3-compatible<br/>(MinIO ở dev)"]
    mail["SMTP provider<br/>hoặc Amazon SES (SMTP interface)"]
    inbox["Hộp thư người nhận"]
    ops["Operator<br/>CLI: migrate, create_admin, jobs, task"]

    people -->|"HTTPS: SPA và /api/v1 cùng origin"| sys
    people -->|"HTTPS PUT/GET tệp bằng URL ký trước"| obj
    sys -->|"ký URL, stat, đọc vài byte đầu, delete"| obj
    sys -->|"SMTP qua TLS"| mail
    mail --> inbox
    inbox -->|"link xác minh, reset, event (route của SPA)"| sys
    ops -->|"SSH hoặc one-off container"| sys
```

| Hệ thống | Trách nhiệm | Giao tiếp |
|---|---|---|
| SPA (Vite + React, chạy trong trình duyệt) | UI, giữ JWT theo 11.2, gọi API cùng origin, xử lý link từ email (`/verify-email`, `/reset-password`, `/unsubscribe`), tải tệp trực tiếp với storage bằng URL ký trước | HTTPS, JSON, header `Authorization: Bearer`; tệp: `PUT`/`GET` tới URL ký trước, không có `Authorization` |
| Backend | Toàn bộ nghiệp vụ, phân quyền, lưu trữ dữ liệu và metadata tệp, gửi email, phục vụ tệp tĩnh của SPA | — |
| Object storage | Giữ byte của tệp trình bày trong bucket riêng tư | S3 API qua HTTPS (backend dùng credential; trình duyệt chỉ dùng URL ký trước) |
| Email provider | Nhận email qua SMTP và chuyển phát | SMTP + STARTTLS (587) hoặc implicit TLS (465) |
| Operator | Migrate DB, tạo admin, xử lý job thủ công, chạy task đối soát | Binary `event_platform-cli` |

### 4.2. Container Architecture Diagram

```mermaid
flowchart TB
    browser["Browser<br/>Vite SPA"]

    subgraph edge["Edge"]
        proxy["Reverse proxy (nginx)<br/>TLS termination, IP rate limit,<br/>client_max_body_size 1m"]
    end

    subgraph backend["Backend: một Docker image, một binary, kèm frontend/dist"]
        api["API process<br/>event_platform-cli start<br/>static middleware + /api/v1"]
        worker["Worker + Scheduler process<br/>event_platform-cli start --worker --scheduler"]
    end

    pg[("PostgreSQL<br/>bảng nghiệp vụ, metadata tệp,<br/>outbox_events, email_notifications, pg_loco_queue")]
    obj[("Object storage riêng tư<br/>submission-files/")]
    smtp["SMTP / Amazon SES"]

    browser -->|"HTTPS cùng origin: /, /assets/*, /api/v1"| proxy
    browser -->|"HTTPS PUT/GET URL ký trước"| obj
    proxy -->|"HTTP nội bộ"| api
    api -->|"SeaORM pool: đọc/ghi nghiệp vụ"| pg
    api -->|"sqlx queue pool: enqueue job"| pg
    api -.->|"ctx.storage: ký URL, stat, đọc đầu tệp"| obj
    worker -->|"sqlx queue pool: dequeue FOR UPDATE SKIP LOCKED"| pg
    worker -->|"SeaORM pool: đọc/ghi nghiệp vụ"| pg
    worker -.->|"ctx.storage: delete object khi dọn dẹp"| obj
    worker -->|"SMTP TLS"| smtp
```

| Container | Trách nhiệm | Ghi chú |
|---|---|---|
| Reverse proxy | TLS, chuyển tiếp mọi đường dẫn của origin ứng dụng tới API process, giới hạn tốc độ theo IP, giới hạn kích thước body, `Cache-Control` cho tài nguyên tĩnh | nginx của Phase 6 (`deploy/nginx`). Byte tệp không đi qua proxy nên `client_max_body_size 1m` giữ nguyên. |
| API process | Phục vụ tệp tĩnh của SPA (`static` middleware, route phía client rơi về `index.html`), nhận HTTP `/api/v1`, xác thực, phân quyền, chạy use case, ghi outbox, enqueue job sau commit, ký URL storage | Stateless, scale ngang. `/api/*` và route health không bị fallback SPA che (V21). |
| Worker + Scheduler process | Chạy job trong `pg_loco_queue`; scheduler chạy task định kỳ (sweep, complete event, dọn tệp) | Chạy **một** bản sao scheduler (xem 14.4). |
| PostgreSQL | Nguồn sự thật duy nhất, kiêm job queue | Postgres trong compose production của Phase 6 hoặc dịch vụ managed tương đương. |
| Object storage | Byte của tệp trình bày | Bucket riêng tư, CORS phía bucket chỉ cho origin ứng dụng (4.5.7). MinIO ở dev; S3 hoặc tương thích ở production. |
| SMTP/SES | Chuyển phát email | Hệ thống chỉ biết "provider đã chấp nhận" (SMTP 250). |

Không có container frontend riêng và không có CDN ở origin khác; giả định frontend React/Next.js khác origin của v1.2 đã bỏ (ADR-024).

### 4.3. Component Diagram (backend)

```mermaid
flowchart TB
    subgraph http["HTTP layer"]
        mw["Middleware [Loco]<br/>request_id, logger, limit_payload, timeout_request,<br/>catch_panic, secure_headers, remote_ip, static"]
        ext["Extractors [App]<br/>CurrentUser, OptionalUser, RequireAdmin, ValidJson, ValidQuery"]
        ctrl["controllers/* [App]<br/>auth, me, events, registrations, speaker_submissions,<br/>submission_files, notification_preferences,<br/>admin_events, admin_speaker_submissions, admin_users, admin_notifications"]
        views["views/* [App]<br/>response DTO"]
    end

    subgraph domain["Business layer [App]"]
        authz["authz<br/>Role, Actor, policies"]
        s_id["services::identity"]
        s_adm["services::admin_users"]
        s_evt["services::events"]
        s_reg["services::registrations"]
        s_sub["services::submissions"]
        s_file["services::submission_files"]
        s_noti["services::notifications"]
        s_out["services::outbox"]
    end

    subgraph persistence["Persistence"]
        models["models/* [App]<br/>finder, validation, ActiveModelBehavior"]
        entities["models/_entities/* [Loco generated]<br/>SeaORM entities"]
        storage["ctx.storage [Loco]<br/>presign_put, presign_get, stat,<br/>download_stream, delete"]
    end

    subgraph async["Async layer"]
        workers["workers/* [App]<br/>AuthEmailWorker, OutboxDispatchWorker,<br/>SendEmailNotificationWorker"]
        tasks["tasks/* [App]<br/>outbox_sweep, email_notification_sweep, complete_past_events,<br/>purge_history, submission_file_cleanup, check_registration_counters,<br/>ops_report, create_admin"]
        mailers["mailers/* [App trên Loco Mailer]<br/>AuthMailer, EventNotificationMailer"]
    end

    mw --> ext --> ctrl
    ctrl --> views
    ctrl --> s_id & s_adm & s_evt & s_reg & s_sub & s_file & s_noti
    s_id & s_adm & s_evt & s_reg & s_sub & s_file & s_noti --> authz
    s_id & s_adm & s_evt & s_reg & s_sub & s_file & s_noti & s_out --> models
    models --> entities
    s_file --> storage
    s_evt --> s_out
    s_reg --> s_evt
    s_sub --> s_evt
    s_file --> s_sub
    s_noti --> s_evt
    s_id --> mailers
    s_noti --> mailers
    workers --> s_out
    workers --> s_noti
    tasks --> s_out
    tasks --> s_noti
    tasks --> s_evt
    tasks --> s_file
```

`services::notifications` ở sơ đồ là tên gộp của `email_notifications.rs` và `notification_preferences.rs` trên `main`; các service phụ trợ (`auth_email`, `tokens`, `unsubscribe_tokens`, `rate_limiter`, `admin_notifications`, `ops`) không vẽ để sơ đồ gọn.

**Hiện trạng v1.2.** Có `services::speakers` (đơn Speaker toàn cục, duyệt, thu hồi, hồ sơ) và controller `speaker_applications`, `speakers`, `admin_speaker_applications`, `me_events`; middleware `cors` bật; không có `static`, `ctx.storage`, `services::submissions`, `services::submission_files` hay task `submission_file_cleanup`. **Chuyển đổi.** M2 gỡ `me_events` và chuyển các route ghi event sang `admin_events`; M3 gỡ `speakers` và các controller Speaker, thêm `submissions`; M4 thêm `submission_files`, `ctx.storage` và task dọn tệp (16.4).

### 4.4. Trách nhiệm và giao tiếp

| Thành phần | Trách nhiệm | Không được làm |
|---|---|---|
| Middleware | Cross-cutting: request id, log, giới hạn body, timeout, bắt panic, header bảo mật, phục vụ tệp tĩnh của SPA | Chứa logic nghiệp vụ; bật CORS cho API |
| Extractors | Parse JWT, nạp user, kiểm tra `status` và `token_version`, `RequireAdmin` cho `/api/v1/admin/*`, parse + validate JSON/query | Kiểm tra quyền trên tài nguyên cụ thể |
| Controllers | Ánh xạ HTTP ↔ use case: lấy actor, DTO đầu vào, gọi service, chọn status code, render view | Mở transaction, truy vấn DB trực tiếp, enqueue job, gọi storage |
| Services | Use case: phân quyền theo tài nguyên, quy tắc nghiệp vụ, transaction, ghi outbox, enqueue sau commit, gọi storage **ngoài** transaction | Phụ thuộc kiểu HTTP (Axum `Request`, `Json`); giữ transaction mở trong lúc gọi mạng |
| authz | Hàm thuần: `Actor` + tài nguyên → cho phép/từ chối | Truy vấn DB |
| Models | Truy vấn theo entity, validation cấp dòng, chuyển đổi trạng thái đơn giản | Gọi service khác, gửi email, gọi storage |
| Workers | Nhận job, gọi service tương ứng, phân loại lỗi để retry | Chứa quy tắc nghiệp vụ trùng lặp với service |
| Tasks | Entry point cho scheduler/CLI, gọi service | — |
| Mailers | Render template, tạo `Email` | Quyết định ai nhận email |
| `ctx.storage` | Ký URL, `stat`, đọc stream, xóa object | Là nguồn sự thật về quyền hay trạng thái tệp |

Giao tiếp giữa các module là **gọi hàm trong cùng process**. Không có event bus nội bộ. Giao tiếp bất đồng bộ duy nhất đi qua bảng `outbox_events` và `pg_loco_queue`; giao tiếp với object storage là lời gọi đồng bộ ngoài transaction từ service `submission_files` và task `submission_file_cleanup`.

### 4.5. Kiến trúc lưu trữ tệp trình bày

Mục này mô tả cách hệ thống lưu và phân phối tệp trình bày (PDF, PPTX) mà người nộp đơn trình bày đính kèm. Schema nằm ở 6.6 và 6.7, API ở 8.8 và 8.9, luồng nghiệp vụ ở 9.6 đến 9.8, kiểm soát truy cập ở 11.18, cấu hình ở 13.

**Hiện trạng v1.2.** Chưa có tệp nhị phân nào trong hệ thống. `Cargo.toml` không bật feature lưu trữ nào của `loco-rs` (`features = ["auth", "cli", "with-db", "cache_inmem", "worker", "db-postgres", "compression", "generators", "mailer"]`), `config/*.yaml` không có khối `storage:`, nginx giới hạn `client_max_body_size 1m` và Loco `limit_payload` là 1 MB.

**Đích v1.3.** Metadata và quyền sở hữu nằm trong PostgreSQL (`speaker_submission_files`); nội dung tệp nằm trong **object storage riêng tư** tương thích S3 (MinIO cho development, S3 hoặc dịch vụ tương thích cho production; thiết kế không cố định tài khoản AWS, Region hay nền tảng). Trình duyệt tải lên và tải xuống trực tiếp với object storage bằng **URL ký trước (presigned URL)** ngắn hạn do API cấp sau khi đã phân quyền. Thông tin xác thực của storage chỉ tồn tại trong tiến trình backend. Tích hợp nằm trong modular monolith hiện có: một service `submission_files`, một task `submission_file_cleanup`, và `ctx.storage` của Loco. Không xây nền tảng media tổng quát (không thumbnail, không chuyển đổi định dạng, không CDN).

**Chuyển đổi.** Thực hiện ở Phase M4 (16.4): bật feature `storage_aws_s3` của `loco-rs`, thêm khối `storage:` và `settings.submission_files` (13.4), tạo migration cho `speaker_submission_files`, thêm task `submission_file_cleanup`, cập nhật CSP và cấu hình CORS phía bucket. Các mục cần xác minh bằng chạy thật: V18, V19, V20, V22, V23, V25 (18.3).

#### 4.5.1. Thành phần và ranh giới

```mermaid
flowchart LR
    spa["SPA trong trình duyệt<br/>cùng origin với API"]
    api["API process<br/>service submission_files<br/>ctx.storage"]
    sched["Worker + Scheduler<br/>task submission_file_cleanup"]
    pg[("PostgreSQL<br/>speaker_submission_files<br/>metadata và quyền sở hữu")]
    obj[("Object storage riêng tư<br/>tương thích S3<br/>bucket không công khai")]

    spa -->|"API-26 init, API-27 complete,<br/>API-29 và API-42 lấy URL tải xuống"| api
    api -->|"transaction ngắn: tạo, kích hoạt, xóa dòng"| pg
    api -.->|"ký URL PUT và GET, stat, đọc vài byte đầu<br/>luôn ngoài transaction"| obj
    spa ==>|"PUT và GET trực tiếp bằng presigned URL<br/>CORS và CSP khai báo tường minh"| obj
    sched -->|"chuyển trạng thái, chọn lô cần xóa"| pg
    sched -.->|"delete object, ngoài transaction"| obj
```

| Thành phần | Trách nhiệm | Không được làm |
|---|---|---|
| `speaker_submission_files` (PostgreSQL) | Nguồn sự thật về tệp nào tồn tại, của ai, ở trạng thái nào, `object_key` nào | Chứa nội dung tệp |
| Object storage | Giữ byte của tệp dưới khóa mờ `submission-files/<file_pid>` | Là nguồn sự thật về quyền truy cập hay trạng thái; công khai bucket hoặc object |
| Service `submission_files` | Phân quyền theo tài nguyên đã nạp, kiểm tra cửa sổ thời gian, validate, đổi trạng thái trong transaction, gọi `ctx.storage` ngoài transaction | Giữ transaction mở trong lúc gọi storage; nhận byte tệp qua API |
| Task `submission_file_cleanup` | Hết hạn upload bỏ dở, áp dụng retention, xóa object của tệp đã kết thúc | Xóa dòng metadata; xóa object của tệp còn `pending` hoặc `active` |
| Trình duyệt (SPA) | Gửi `PUT` trực tiếp tới URL đã ký, hiển thị tiến độ, mở URL tải xuống bằng điều hướng | Giữ credential của storage; tự chọn `object_key` |

Nguyên tắc "**dòng trước, URL sau**": dòng `pending` được commit trước khi bất kỳ URL ký trước nào được cấp, nên mọi object có thể tồn tại trong bucket đều có một dòng metadata. Object mồ côi thật sự chỉ phát sinh từ bất thường phía storage và được phát hiện bằng đối soát tùy chọn ở 19.3.

#### 4.5.2. Định danh object và quy tắc xác thực đầu vào

`object_key = 'submission-files/' || <file_pid>` với `file_pid` là UUID v4 do server sinh. Khóa không chứa tên tệp, phần mở rộng, id người dùng hay id đơn, nên không va chạm, không có path traversal và không rò thông tin. `uq_speaker_submission_files_object_key` chặn trùng ở DB.

| Quy tắc | Nơi thực thi | Hành vi khi vi phạm |
|---|---|---|
| Phần mở rộng tên tệp `.pdf` hoặc `.pptx` (không phân biệt hoa thường); `.ppt`, `.pptm` bị từ chối | API-26 (service) | `400 validation_failed`, `errors.filename` |
| `content_type` khớp loại: `application/pdf` cho `pdf`, `application/vnd.openxmlformats-officedocument.presentationml.presentation` cho `pptx` | API-26 và `ck_speaker_submission_files_content_type` | `400 validation_failed`, `errors.content_type` |
| `size_bytes` từ 1 tới `settings.submission_files.max_size_bytes` (mặc định [Target] 25 MB = 26214400); trần cứng DB 100 MB | API-26; `ck_speaker_submission_files_sizes` là lưới an toàn | `400 validation_failed`, `errors.size_bytes` (`file_too_large`) |
| `Content-Type` được ký vào URL PUT; storage từ chối PUT nếu header khác | Storage (chữ ký) | Storage trả lỗi chữ ký; tệp không được tạo, dòng `pending` hết hạn |
| Kích thước thực tế bằng `declared_size_bytes` và không vượt mức tối đa (`stat`) | API-27 (ngoài transaction) | Dòng `rejected`, `rejection_reason` = `file_size_mismatch` hoặc `file_too_large`. Nếu `stat` thành công nhưng không trả kích thước (`content_length = None`): `500 internal_server_error`, dòng giữ `pending`, log `error` `storage_metadata_missing`; không complete được cho tới khi storage trả đủ metadata (4.5.9) |
| Chữ ký tệp: PDF bắt đầu bằng `%PDF-`; PPTX bắt đầu bằng `PK\x03\x04` (đọc vài byte đầu bằng `download_stream`, [Verify V23]) | API-27 (ngoài transaction) | Dòng `rejected`, `file_signature_mismatch` |
| Object phải tồn tại khi complete | API-27: chỉ khi `stat` trả NotFound (`404`). Theo tài liệu AWS, S3 chỉ trả `404` cho object không tồn tại khi caller có `s3:ListBucket` trên bucket; thiếu quyền đó thì trả `403` (11.18.5, V19). `403` (PermissionDenied) **không bao giờ** được coi là object không tồn tại (4.5.9) | NotFound: dòng `rejected`, `file_missing`. PermissionDenied: dòng giữ `pending`, `503` (4.5.9) |
| Tên hiển thị `original_filename`: bỏ dấu phân tách đường dẫn, ký tự điều khiển và NUL, chuẩn hóa Unicode NFC, tối đa 255 ký tự; chỉ để hiển thị, không bao giờ dùng làm khóa hay tên tệp trên storage | API-26 | Chuẩn hóa trước khi lưu; rỗng sau chuẩn hóa thì `400 validation_failed` |

Giới hạn của kiểm tra chữ ký: một tệp PPTX là tệp ZIP, và chữ ký `PK\x03\x04` cũng đúng với mọi ZIP khác. Kiểm tra cấu trúc OOXML (có `[Content_Types].xml`) cần đọc danh mục cuối tệp, mà API `download_stream` của Loco 1.3.1 chỉ đọc tuần tự từ đầu. MVP không làm; ghi nhận là rủi ro tồn dư R3 ở 4.5.8, cùng quyết định hoãn quét mã độc (ADR-022).

#### 4.5.3. Vòng đời của tệp

```mermaid
stateDiagram-v2
    [*] --> pending : API-26 init
    pending --> active : API-27 complete hợp lệ
    pending --> rejected : API-27 complete không hợp lệ
    pending --> expired : cleanup, quá hạn cộng grace
    pending --> deleted : API-26 thay thế, API-28 xóa
    active --> superseded : tệp mới thành active
    active --> deleted : API-28 xóa hoặc retention
    superseded --> [*]
    rejected --> [*]
    expired --> [*]
    deleted --> [*]
```

| Trạng thái | Ý nghĩa | Tải xuống được | Object trong storage |
|---|---|---|---|
| `pending` | Dòng đã tạo, URL PUT đã cấp, chưa complete | Không | Có thể chưa có, đang được tải lên, hoặc đã có |
| `active` | Đã kiểm tra, là tệp hiện hành duy nhất của đơn | **Có** (chỉ trạng thái này) | Có |
| `superseded` | Bị thay bởi tệp `active` mới hơn | Không | Bị xóa ở lần cleanup kế tiếp |
| `rejected` | Complete không đạt kiểm tra; có `rejection_reason` | Không | Bị xóa bởi cleanup |
| `expired` | `pending` không được complete trước `upload_expires_at` cộng `pending_upload_grace_seconds` (upload bỏ dở) | Không | Bị xóa bởi cleanup (nếu có) |
| `deleted` | Chủ đơn xóa, hoặc retention, hoặc bị thay bởi lần init mới khi còn `pending` | Không | Bị xóa bởi cleanup |

Mỗi đơn có tối đa một tệp `active` và một tệp `pending` (hai partial unique index ở 6.7). Cột trạng thái của tệp chỉ nằm ở `speaker_submission_files.status`; trạng thái đơn chỉ nằm ở `event_participations.status` (6.6), không lặp ở bảng nào khác.

**Quy tắc init khi đã có tệp `pending`.** Dưới khóa `speaker_submissions FOR UPDATE` (5.6), nếu đơn đang có tệp `pending` thì service chuyển nó sang `deleted` trong cùng transaction rồi tạo dòng mới (chủ đơn bắt đầu lại). URL cũ có thể còn hiệu lực tới `upload_expires_at`, nhưng lệnh complete của dòng cũ sẽ nhận `409 upload_not_pending`, và object của nó chỉ bị xóa sau `upload_expires_at` (xem điều kiện xóa object ở 4.5.6) nên một lần `PUT` muộn không để lại object mồ côi vĩnh viễn. Vi phạm `uq_speaker_submission_files_one_pending` (23505) chỉ còn là lưới an toàn và ánh xạ sang `upload_not_pending`.

**Giới hạn khởi tạo mỗi đơn.** Vì URL PUT của dòng `pending` bị thay hoặc bị xóa vẫn có hiệu lực tới `upload_expires_at`, ràng buộc "một dòng `pending`" không giới hạn số URL còn sống. Vẫn dưới khóa `speaker_submissions FOR UPDATE`, trước khi chuyển dòng cũ và tạo dòng mới, service đếm `SELECT count(*) FROM speaker_submission_files WHERE submission_id = $1 AND created_at > now() - interval '1 hour'` (dùng `ix_speaker_submission_files_submission_created`); nếu kết quả đã bằng `max_upload_inits_per_hour` (mặc định 5) thì trả `409 upload_limit_reached` và không tạo dòng. Vì `upload_url_ttl_seconds` không quá 3600, mọi URL PUT còn hiệu lực của một đơn đều được tạo trong 60 phút gần nhất, nên một đơn có tối đa 5 URL PUT còn sống cùng lúc. Một user có tối đa một đơn hoạt động mỗi event, nên số URL còn sống của một user không vượt 5 nhân số event mà user đang có đơn `pending` hoặc `approved`.

**Quy tắc complete.** Thứ tự kiểm tra cố định, khớp 4.5.9, 9.8 và TC-FILE-17 (c). (0) Xác thực và phân quyền (chủ đơn, 7.10). (1) Đọc dòng tệp không khóa để lấy `object_key`, `declared_size_bytes`, `file_kind`, `status`, `upload_expires_at`, rồi quyết định **trước khi gọi storage**: dòng đã `active` trả `200` (idempotent); dòng không `pending` trả `409 upload_not_pending`; `now() >= upload_expires_at + pending_upload_grace_seconds` trả `409 upload_expired`. Vì vậy một upload đã hết hạn không bao giờ chạm tới storage, và một `403` kéo dài không thể giữ cho upload đã hết hạn tiếp tục nhận `503`. (2) Chỉ với dòng `pending` còn trong hạn: gọi `stat` và đọc vài byte đầu, **ngoài** transaction, rồi phân loại kết quả theo 4.5.9 (`503`, `500` hoặc `400` đều trả ngay, không mở transaction). (3) Khi mọi kiểm tra ở (2) đạt: mở transaction, khóa theo thứ tự `events FOR SHARE` → `event_participations FOR SHARE` → `speaker_submissions FOR UPDATE` → `speaker_submission_files FOR UPDATE`, đọc lại trạng thái dòng tệp và đơn rồi quyết định (kiểm tra lại dưới khóa, cùng điều kiện như bước 1). Complete chấp nhận khi `status = 'pending'` và `now() < upload_expires_at + pending_upload_grace_seconds` (grace cho phép hoàn tất sau một lần PUT kéo dài), đơn ở `pending` hoặc `approved`, event `published`, và còn trong hạn `speaker_materials_closes_at`. Complete lặp lại trên tệp đã `active` là idempotent (`200`, cùng nội dung). Nếu đơn đã bị rút hoặc hết hạn cập nhật trong lúc kiểm tra, trả `409 materials_window_closed`; dòng tệp vẫn `pending` và sẽ hết hạn.

#### 4.5.4. Phương án tải lên

| Tiêu chí | Presigned PUT qua `ctx.storage` (**chọn**) | POST policy | Upload qua API |
|---|---|---|---|
| Giới hạn kích thước tại storage | Không (rủi ro R1) | Có (`content-length-range`) | Có (API đếm byte) |
| Hỗ trợ trong Loco 1.3.1 | Có: `Storage::presign_put(path, expire, PresignPutOptions { content_type })` | Không có API; phải thêm crate S3 riêng, trái nguyên tắc dùng thành phần có sẵn | Không cần storage |
| Gánh nặng cho API | Không có byte đi qua API | Không | Giữ body tới 25 MB trong tiến trình API |
| Thay đổi cấu hình hiện có | CORS bucket và `connect-src` | CORS bucket và `connect-src` | Ngoại lệ theo route cho nginx `client_max_body_size 1m`, Loco `limit_payload` 1 MB, `timeout_request` 10 s |
| Tiến độ upload cho UI | Có (XHR `upload.onprogress`) | Có | Có |

Quyết định: presigned PUT (ADR-021). Trình tự: init (API-26) → `PUT` trực tiếp tới storage → complete (API-27). Chi tiết hộp thoại, trạng thái và thông báo lỗi ở 8.11; sequence diagram ở 9.8.

Rủi ro tồn dư của phương án này và biện pháp giảm nhẹ nằm ở 4.5.8 (R1, R2).

#### 4.5.5. Tải xuống

API cấp URL tải xuống ký trước bằng `ctx.storage.presign_get` với TTL `download_url_ttl_seconds` ([Target] 300 giây), chỉ sau khi phân quyền trên dòng đã nạp từ DB: chủ đơn qua API-29 hoặc Admin qua API-42 (`can_download_submission_file`), và chỉ cho tệp `active`. Người không có quyền xem đơn nhận `404`; người xem được nhưng không đủ quyền nhận `403` (BOLA, 7.10). Không cấp URL cho tệp `superseded`, `rejected`, `expired`, `deleted`, và không cấp URL công khai cho chương trình công khai (Q37: tệp không công khai).

SPA mở URL bằng điều hướng (thẻ `<a>` hoặc cửa sổ mới), không dùng `fetch`, nên CSP `connect-src` không liên quan tới tải xuống. **[Verify V20]** Loco 1.3.1 không cho đặt `response-content-disposition` khi ký GET. Mặc định chấp nhận: PDF có thể hiển thị inline trên origin của storage, origin này không giữ credential của ứng dụng (JWT nằm trong `sessionStorage` của origin ứng dụng). Phương án dự phòng nếu không chấp nhận: endpoint tải xuống streaming qua API (cần ngoại lệ timeout và dung lượng).

Không có bản xem trước nhúng (iframe) trong MVP: `default-src 'self'` của CSP chặn `frame-src` tới origin storage. Xem trước nghĩa là mở tệp ở tab mới.

#### 4.5.6. Thay thế, xóa, retention và dọn dẹp

| Tình huống | Hành vi |
|---|---|
| Thay thế tệp | Complete của tệp mới đổi tệp `active` cũ sang `superseded` và tệp mới sang `active` trong **một** transaction; tệp cũ không còn tải xuống được ngay khi commit. Object cũ bị xóa ở lần cleanup kế tiếp, không giữ vô thời hạn |
| Chủ đơn xóa tệp (API-28) | `active` hoặc `pending` sang `deleted`, chỉ trong hạn `speaker_materials_closes_at` và khi đơn còn `pending` hoặc `approved` |
| Đơn bị từ chối hoặc rút | Tệp `active` giữ `ended_file_retention_days` ([Target] 30 ngày) tính từ `speaker_submissions.reviewed_at` (bị từ chối) hoặc `event_participations.cancelled_at` (đã rút), rồi sang `deleted`. Chủ đơn không còn quyền tải lên cho đơn đó |
| Event bị hủy | Tệp `active` của mọi đơn trong event sang `deleted` sau 30 ngày kể từ `events.cancelled_at` |
| Event `completed` | Tệp của đơn `approved` được giữ (Q43); tệp của đơn `rejected` hoặc `withdrawn` vẫn theo retention ở trên |
| Upload bỏ dở | `pending` quá `upload_expires_at + pending_upload_grace_seconds` sang `expired` |

Task `submission_file_cleanup` (scheduler, mỗi 10 phút [Target], chạy trong tiến trình worker, một bản sao như các task khác) thực hiện ba bước, mỗi bước idempotent:

1. **Hết hạn upload bỏ dở:** `UPDATE ... SET status = 'expired', ended_at = now()` cho dòng `pending` có `upload_expires_at + pending_upload_grace_seconds < now()`.
2. **Retention:** chuyển tệp `active` sang `deleted` theo bảng trên. Các điều kiện (đơn `rejected`, `withdrawn`, event `cancelled`) đều đơn điệu: đã đúng thì không bao giờ sai lại, nên bước này đọc bảng cha không cần khóa. Truy vấn tham chiếu:

```sql
-- Tham chiếu, không phải file migration. $days = settings.submission_files.ended_file_retention_days
UPDATE speaker_submission_files f
   SET status = 'deleted', ended_at = now(), updated_at = now()
  FROM speaker_submissions s
  JOIN event_participations p ON p.id = s.participation_id
  JOIN events e ON e.id = p.event_id
 WHERE f.submission_id = s.id AND f.status = 'active'
   AND ((p.status = 'rejected'  AND s.reviewed_at   < now() - make_interval(days => $days))
     OR (p.status = 'withdrawn' AND p.cancelled_at  < now() - make_interval(days => $days))
     OR (e.status = 'cancelled' AND e.cancelled_at  < now() - make_interval(days => $days)));
```

3. **Xóa object:** chọn tối đa `cleanup_batch_size` dòng thuộc `superseded`, `rejected`, `expired`, `deleted` có `object_deleted_at IS NULL` và `greatest(ended_at, upload_expires_at) <= now()` bằng `FOR UPDATE SKIP LOCKED`, commit; gọi `storage.delete(object_key)` **ngoài** transaction (object không tồn tại được coi là thành công); rồi một transaction ngắn đặt `object_deleted_at = now()` cho các dòng đã xử lý. Điều kiện `greatest(ended_at, upload_expires_at)` bảo đảm không xóa object trong khi URL PUT của dòng đó còn hiệu lực, tránh việc một lần `PUT` muộn tạo lại object sau khi đã dọn. Việc không giữ khóa trong lúc gọi storage nghĩa là hai lần chạy chồng nhau chỉ gây `delete` lặp, vô hại.

Lỗi: `storage.delete` thất bại (lỗi mạng, 5xx) thì dòng giữ `object_deleted_at IS NULL`, log mức `warn` kèm số lượng và mã lỗi (không ghi URL hay credential), lần chạy sau thử lại; task không trả lỗi cho scheduler. Dòng có `object_deleted_at IS NULL` và `ended_at` quá 24 giờ là tín hiệu cảnh báo, kiểm tra bằng truy vấn ở 19.3 và có thể đưa vào `ops_report`. Cleanup không bao giờ xóa dòng metadata (giữ lịch sử, 6.12).

#### 4.5.7. Cấu hình phía storage (không phải CORS của API)

API không cần CORS vì SPA và API cùng origin (ADR-024). Việc `PUT` và `GET` tới origin của storage là hành vi cross-origin của trình duyệt, nên cấu hình nằm ở **bucket** và **CSP**:

| Hạng mục | Giá trị |
|---|---|
| Truy cập bucket | Riêng tư; chặn public access và ACL công khai; không có bucket policy cho `*`. Bucket dành riêng cho tệp trình bày, không chứa dữ liệu khác (điều kiện để cấp `s3:ListBucket` theo phương án A ở 11.18.5) |
| CORS của bucket | `AllowedOrigins` = origin ứng dụng duy nhất (`FRONTEND_URL`); `AllowedMethods` = `PUT` (thêm `GET` chỉ nếu sau này có xem trước bằng `fetch`); `AllowedHeaders` = `content-type`; `ExposeHeaders` = `ETag`; `MaxAgeSeconds` = 600 |
| CSP production (SEC-01) | `connect-src 'self' <STORAGE_PUBLIC_ORIGIN>` để XHR `PUT` được phép. Các directive khác giữ nguyên; không thêm `https:` trần |
| Origin trong URL ký | Phải là host mà **trình duyệt** truy cập được và là host đã dùng khi ký. Chữ ký S3 gắn với `Host`, nên `storage.endpoint` (13.3) không thể là tên nội bộ kiểu `minio:9000` nếu trình duyệt không phân giải được. **[Verify V18]** |
| Mã hóa at rest | Bật mã hóa phía server của nền tảng storage khi có hỗ trợ |
| Versioning, lifecycle | Không bật versioning (tránh giữ bản cũ ngoài kiểm soát retention). Có thể thêm lifecycle rule xóa object quá hạn như lớp phòng thủ thứ hai, không thay cho cleanup |
| Dev | MinIO bind `localhost`, bucket riêng của dev, CORS cho `http://localhost:5173` hoặc origin dev của SPA |

#### 4.5.8. Rủi ro tồn dư và quyết định hoãn quét mã độc

| Mã | Rủi ro | Biện pháp hiện có | Rủi ro còn lại |
|---|---|---|---|
| R1 | Presigned PUT không giới hạn kích thước ở storage: người giữ URL hợp lệ tải được object lớn hơn khai báo trong TTL | TTL 600 giây; mỗi đơn tối đa `max_upload_inits_per_hour` (5) lần khởi tạo trong 60 phút, nên tối đa 5 URL PUT còn hiệu lực cùng lúc mỗi đơn (URL của dòng bị thay hoặc bị xóa vẫn sống tới `upload_expires_at`); giới hạn tốc độ ở edge cho API-26; `stat` ở complete từ chối kích thước khác `declared_size_bytes`; object quá cỡ bị `rejected` rồi xóa | Chi phí lưu trữ tạm thời của tối đa 5 object mỗi đơn (5 nhân số đơn hoạt động của một user) trong TTL cộng chu kỳ cleanup; người nộp là người dùng đã đăng nhập |
| R2 | Sau complete, URL PUT còn hiệu lực tới hết TTL: chủ đơn ghi đè object đã kiểm tra bằng nội dung khác | TTL ngắn; chỉ chủ đơn có URL; chỉ Admin và chủ đơn tải xuống được | Tệp đã `active` có thể bị thay trong tối đa 600 giây mà không qua kiểm tra. Giảm nhẹ đề xuất, chưa nằm trong schema đích: lưu `etag` và `content_length` từ `stat` lúc complete rồi so lại bằng `stat` khi cấp URL tải xuống (API-29, API-42), lệch thì không cấp URL. Khả thi kỹ thuật theo dõi ở V26; quyết định áp dụng ở P6-R |
| R3 | Tệp độc hại (PDF hoặc PPTX khai thác trình xem) | Quét mã độc **không bắt buộc** trước khi tệp khả dụng ở MVP (ADR-022); allowlist PDF/PPTX, kiểm tra chữ ký và kích thước; tệp riêng tư (chủ đơn và Admin), không phân phối công khai | Admin hoặc chủ đơn có thể tải một tệp độc hại. Giảm nhẹ: trình xem luôn cập nhật, hướng dẫn mở trong môi trường cô lập. Đánh giá lại ở P6-R trước go-live (Q44). Điểm mở rộng: thêm trạng thái `scanning` giữa `pending` và `active` |
| R4 | PDF hiển thị inline trên origin của storage (V20) | Origin storage không chứa credential ứng dụng; JWT trong `sessionStorage` của origin ứng dụng | Mã script trong PDF chạy trên origin storage; chấp nhận hoặc chuyển sang tải xuống qua API |
| R5 | Rò rỉ URL ký trước qua log, header `Referer`, lịch sử trình duyệt | TTL ngắn; không ghi query string của URL vào log (chỉ ghi `file_pid`); `Referrer-Policy: no-referrer` đã có trong header bảo mật của production | URL có hiệu lực tới hết TTL |
| R6 | Storage không khả dụng | Chỉ API-26 đến API-29 và API-42 phụ thuộc storage; phần còn lại của hệ thống không bị ảnh hưởng; mục 4.5.9 | Tính năng tệp tạm thời lỗi, đơn vẫn nộp và duyệt được |

#### 4.5.9. Xử lý lỗi storage

| Thao tác | Điều kiện lỗi | Phục hồi được? | Người gọi nhận | Log |
|---|---|---|---|---|
| API-26 ký URL | Cấu hình storage sai, thiếu credential (ký không gọi mạng) | Không (lỗi vận hành) | `500 internal_server_error` | `error` |
| API-26 ký URL | Ký thất bại sau khi dòng `pending` đã commit | Có | `500 internal_server_error`; dòng `pending` hết hạn và bị dọn; lần init sau thay thế dòng đó | `error` |
| API-27 `stat` hoặc đọc byte đầu | Timeout, lỗi mạng, 5xx của storage | Có (thử lại) | `503 service_unavailable` kèm `Retry-After: 1`; dòng giữ `pending` | `warn` |
| API-27 `stat` | Storage trả NotFound (`404`): object không tồn tại | Có (PUT lại sau init mới) | `400 validation_failed`, `errors.file[0].code = file_missing`; dòng `rejected`. Đây là **đường duy nhất** dẫn tới `file_missing` | `info` |
| API-27 `stat` hoặc đọc byte đầu | Storage trả PermissionDenied (`403 AccessDenied`). Không xác định: object có thể chưa có (khi `ListBucket` không có hiệu lực) hoặc khóa thật sự thiếu quyền | Có giới hạn (xem dưới bảng) | `503 service_unavailable` kèm `Retry-After: 5`; dòng giữ `pending`, **không** bị gán `file_missing`; hạn `upload_expires_at + pending_upload_grace_seconds` không được kéo dài | `error` hoặc `warn` theo `operation` và `missing_object_reported_as_not_found` (13.4.1; quy tắc dưới bảng). Sự kiện `storage_permission_denied` |
| API-27 `stat` hoặc đọc byte đầu | Lỗi storage khác không phân loại được (cấu hình sai, phản hồi không mong đợi) | Không (lỗi vận hành) | `500 internal_server_error`; dòng giữ `pending` | `error` |
| API-27 `stat` | `stat` thành công nhưng thiếu kích thước (`content_length = None`) | Không tự hết (lỗi vận hành hoặc driver) | `500 internal_server_error`; dòng giữ `pending`; không complete được cho tới khi storage trả đủ metadata; hạn của dòng không được kéo dài | `error`, sự kiện `storage_metadata_missing` |
| API-27 | Kích thước hoặc chữ ký sai | Có (init lại với tệp đúng) | `400 validation_failed` kèm mã tương ứng; dòng `rejected` | `info` |
| API-27 | `now() >= upload_expires_at + grace` | Có (init lại) | `409 upload_expired` | `info` |
| API-27, API-28 | Dòng không còn `pending` | Có | `409 upload_not_pending` | `info` |
| API-29, API-42 ký URL tải xuống | Cấu hình storage sai, thiếu credential hoặc ký thất bại (ký không gọi mạng) | Không (lỗi vận hành) | `500 internal_server_error` | `error` |
| Cleanup xóa object | Lỗi mạng hoặc 5xx | Có (lần chạy sau) | Không áp dụng | `warn` |
| Cleanup xóa object | PermissionDenied (`403`) | Không tự hết (lỗi vận hành) | Không áp dụng; dòng giữ `object_deleted_at IS NULL`, lần chạy sau thử lại | `error`, sự kiện `storage_permission_denied` |
| Cleanup, kiểm tra quyền storage (probe, dưới bảng) | Probe không đạt | Không tự hết (lỗi vận hành) | Không áp dụng; task vẫn chạy các bước DB | `error`, sự kiện `storage_probe_failed` |
| Cleanup cập nhật DB | Lỗi DB | Có | Task trả lỗi cho scheduler | `error` |

**Quy tắc `500` và `503`.** Ký URL (`presign_put` ở API-26, `presign_get` ở API-29 và API-42) là phép tính cục bộ, không gọi mạng. Mọi lỗi ký cục bộ, credential ký không hợp lệ, thiếu cấu hình ký và các lỗi cấu hình cục bộ khác là lỗi xác định, không phải "storage tạm thời không sẵn sàng", nên luôn trả `500 internal_server_error` (thông điệp chung, không lộ chi tiết, log `error`). `503 service_unavailable` chỉ dành cho: lỗi tạm thời khi xác minh object ở API-27 (timeout, lỗi mạng, `5xx`, và `403` không xác định) theo chính sách thử lại có giới hạn dưới đây; và các lỗi DB tạm thời có thể thử lại đã có từ v1.2 (lock timeout `55P03`, `40001`, `40P01`, mất kết nối DB; 5.7). Lỗi liên quan tới storage không có nhánh `503` nào khác.

**Phân loại kết quả `stat` ở API-27.** `Storage::stat` của Loco 1.3.1 trả lỗi dạng `StorageError::Store(opendal::Error)` (`src/storage/mod.rs`); service phân loại theo `kind()` của lỗi OpenDAL. Việc driver S3 của OpenDAL ánh xạ HTTP `404` thành `NotFound` và `403` thành `PermissionDenied`, cả trên S3 lẫn MinIO, chưa được xác minh và thuộc V19.

| Kết quả storage | Ý nghĩa | API-27 |
|---|---|---|
| Thành công | Object tồn tại | Kiểm tra kích thước và chữ ký như 4.5.2 |
| Thành công nhưng `content_length = None` | Object tồn tại nhưng thiếu metadata bắt buộc (Loco 1.3.1 khai báo `ListEntry.content_length: Option<u64>`) | `500 internal_server_error`; dòng giữ `pending`; log `error` `storage_metadata_missing` |
| NotFound (`404`) | Object không tồn tại. Chỉ tin được khi khóa có `s3:ListBucket` có hiệu lực (11.18.5) | `400 validation_failed`, `file_missing`; dòng `rejected` |
| PermissionDenied (`403`) | Không xác định: object chưa có, hoặc khóa thật sự thiếu quyền (thiếu `GetObject`, chính sách bucket, khóa KMS) | `503 service_unavailable`, `Retry-After: 5`; dòng giữ `pending` |
| Timeout, lỗi mạng, `5xx` | Storage tạm thời không sẵn sàng | `503 service_unavailable`, `Retry-After: 1`; dòng giữ `pending` |
| Lỗi khác | Không phân loại được | `500 internal_server_error`; dòng giữ `pending` |

**Thử lại có giới hạn khi gặp `403`.** Server không thử lại trong một request: mỗi lời gọi API-27 gọi `stat` đúng một lần, và chỉ gọi sau khi đã kiểm tra hạn của dòng (4.5.3, bước 1). SPA tự gọi lại API-27 tối đa 3 lần sau `503`, chờ theo `Retry-After` (tối đa 10 giây mỗi lần); sau đó hiển thị thông báo của 8.11.2 và chỉ gọi lại khi người dùng bấm "Thử lại". `403` không kéo dài hạn của dòng: khi `now() >= upload_expires_at + pending_upload_grace_seconds`, API-27 trả `409 upload_expired` và cleanup chuyển dòng sang `expired` (`rejection_reason` NULL). Vì vậy một lỗi quyền kéo dài chỉ giữ dòng `pending` tối đa `upload_url_ttl_seconds + pending_upload_grace_seconds` (mặc định 600 + 3600 giây), không bao giờ thành `file_missing` và không có vòng thử lại vô hạn.

**Log có cấu trúc.** Mỗi `403` từ storage (API-27, cleanup) ghi một dòng log sự kiện `storage_permission_denied` với `operation` (`stat`, `read_head`, `delete`), `file_pid`, `request_id` (nếu có), `storage_status = 403` và giá trị `missing_object_reported_as_not_found`; không ghi `object_key`, URL ký trước hay credential (11.13). Mức log: `error` khi `operation` là `read_head` hoặc `delete` (object đã được `stat` thấy, hoặc thao tác không phụ thuộc `ListBucket`), và khi `operation = stat` với `missing_object_reported_as_not_found = true` (lúc đó `403` không bao giờ là trạng thái bình thường); `warn` khi `operation = stat` với giá trị `false` (lúc đó `403` cũng xuất hiện khi object chưa có).

**Kiểm tra quyền storage (probe) và leo thang.** Để một cấu hình IAM sai vĩnh viễn không bị hiểu nhầm là "tải lên chậm", service `submission_files` có hàm probe, chạy ở đầu mỗi lần `submission_file_cleanup` (10 phút một lần) và khi người vận hành chạy task này bằng tay ngay sau mỗi release từ M4 (14.6):

1. `stat("submission-files/_probe/sentinel")`. Nếu không thành công, `upload` một object nhỏ vào khóa đó rồi `stat` lại. Lần `stat` thứ hai không thành công nghĩa là khóa thiếu `GetObject` hoặc `PutObject`: probe không đạt (`check = read_write`).
2. Chỉ khi `missing_object_reported_as_not_found = true`: `stat("submission-files/_probe/absent-<uuid v4 mới>")` phải trả NotFound. PermissionDenied nghĩa là `ListBucket` thiếu hoặc không có hiệu lực, nên `file_missing` không còn phát hiện được: probe không đạt (`check = not_found_semantics`).
3. Lỗi tạm thời (timeout, `5xx`) trong probe ghi `warn` `storage_probe_unavailable` và không tính là không đạt.

Probe không đạt ghi `error` `storage_probe_failed` kèm `check`. Ngưỡng cảnh báo ở 10.10: một lần `storage_probe_failed` là cảnh báo cho người vận hành; với `missing_object_reported_as_not_found = true`, mọi `storage_permission_denied` cũng là cảnh báo. Khóa `submission-files/_probe/*` không phải UUID của tệp nên không bao giờ trùng `object_key`, cleanup không xóa nó (cleanup chỉ xóa `object_key` lấy từ DB), và đối soát liệt kê ở 19.3 bỏ qua tiền tố này.

**Phương án dự phòng nếu V19 không đạt.** Nếu với chính sách đã chọn ở 11.18.5, `stat` trên khóa không tồn tại vẫn trả PermissionDenied (ở S3, MinIO, hoặc cả hai), môi trường đó đặt `missing_object_reported_as_not_found = false` và bỏ `s3:ListBucket` khỏi khóa ứng dụng, vì quyền này không còn đem lại gì. Hệ quả: trên môi trường đó `file_missing` không bao giờ được gán từ một `403`; lời gọi complete khi chưa `PUT` nhận `503` rồi hết hạn thành `expired`; probe chỉ chạy bước 1, nên khóa thiếu `GetObject` hoặc `PutObject` vẫn bị phát hiện. Kích thước sai, chữ ký sai và object thật sự bị trả `404` vẫn xử lý như bảng trên. Giá trị này đặt riêng cho từng môi trường (MinIO ở dev và CI, S3 ở production) theo kết quả V19 của chính môi trường đó.

Hậu quả của mọi lỗi storage không làm sai trạng thái đơn hay bộ đếm: tệp chỉ thành `active` sau khi kiểm tra thành công và commit.

#### 4.5.10. Sao lưu và khôi phục

Object storage là một kho dữ liệu thứ hai ngoài PostgreSQL. Sao lưu và khôi phục DB (Phase 6 WS-B) chưa bao gồm bucket (Hiện trạng v1.2: chưa có bucket); P6-R phải mở rộng phạm vi (16.5). Sau khôi phục:

- Dòng `active` nhưng object mất: truy vấn đối soát ở 19.3 liệt kê; xử lý là chuyển dòng sang `deleted` và yêu cầu chủ đơn tải lên lại (chủ đơn thấy `file: null` và `can_manage_files = true` nếu còn trong hạn).
- Object tồn tại nhưng DB khôi phục về thời điểm trước đó (không có dòng): object mồ côi, vô hại vì không URL nào tham chiếu; phát hiện bằng đối soát liệt kê `submission-files/` (tùy chọn).
- Bucket nên bật replication hoặc sao lưu theo năng lực của nền tảng; thiết kế không cố định công cụ.

#### 4.5.11. Khả năng kiểm thử

| Mức | Nội dung |
|---|---|
| Unit | Chuẩn hóa tên tệp, bảng quy tắc ở 4.5.2, kiểm tra chữ ký trên mảng byte, tính điều kiện xóa object, policy (`can_manage_own_submission_files`, `can_download_submission_file`) |
| Service, DB thật | Chuyển trạng thái tệp dưới khóa (thay thế trong một transaction, hai complete đồng thời, init thay `pending`, retention), các CHECK và partial unique index (6.7). Dùng một `StoreDriver` giả trong bộ nhớ (trait của Loco cho phép driver tùy biến) để không cần mạng |
| Integration với MinIO | Ký và `PUT` thật, `stat`, URL hết hạn không dùng được, xóa object, CORS bucket. Chạy trong CI bằng container MinIO tạm. Phần ký URL không cần mạng nên có thể kiểm chứng riêng bằng driver S3 trỏ tới endpoint giả |
| Bảo mật | BOLA tải xuống và sửa tệp của người khác, upload trái phép, loại và kích thước sai, URL hết hạn (nhóm TC-FILE-nn, 15.3) |

---

## 5. Backend Architecture

### 5.1. Cấu trúc thư mục

**Hiện trạng v1.2.** Dự án được khởi tạo bằng `loco new` với template "Rest API (with DB and user auth)", DB `postgres`, background `queue-postgres`, assets `none` (0.4). Cây dưới đây là cấu trúc thực tế trên `main` (rút gọn), kèm chú thích về thay đổi của v1.3. Bản v1.1 của mục này liệt kê kế hoạch 8 file migration `m20261201_00000{2..8}_*`; kế hoạch đó không được dùng, repo có 6 file migration như dưới. Đánh dấu: `[v1.2]` đã có và giữ (có thể sửa nội dung), `[v1.2, gỡ ở Mx]` đã có và sẽ bị gỡ, `[v1.3, Mx]` file mới của đích v1.3 (tên đề xuất, chưa tồn tại).

```text
web-source/
├── Cargo.toml                          # [v1.2] workspace; M4 bật feature storage_aws_s3 của loco-rs
├── Dockerfile                          # [v1.2] Phase 6 WS-A; thêm bước build SPA (16.5)
├── docker-compose.yml                  # [v1.2] Postgres, Mailpit cho dev; M4 thêm MinIO
├── config/
│   ├── development.yaml, test.yaml, test_queue.yaml, production.yaml   # [v1.2]; v1.3: bỏ cors, thêm static, storage (13)
├── migration/src/
│   ├── lib.rs
│   ├── m20220101_000001_users.rs                 # [v1.2] starter
│   ├── m20261201_000001_extend_users.rs          # [v1.2]
│   ├── m20261215_000001_speakers.rs              # [v1.2] speaker_applications, speaker_profiles (đóng băng từ M3)
│   ├── m20261220_000001_events.rs                # [v1.2] events, kể cả speaker_id (gỡ ở M5)
│   ├── m20261225_000001_event_registrations.rs   # [v1.2] event_registrations (đổi tên ở M1)
│   ├── m20261230_000001_notifications.rs         # [v1.2] notification_preferences, outbox_events, email_notifications
│   └── (migration mới cho M1, M2, M3, M4, M5)    # [v1.3] forward-only, 16.3.3 và 19.2.2
├── src/
│   ├── app.rs                 # Hooks: routes, connect_workers, register_tasks, truncate
│   ├── settings.rs            # [v1.2] AppSettings; M4 thêm submission_files
│   ├── errors.rs              # [v1.2] AppError, CONSTRAINT_ERRORS; mã lỗi đổi theo 12.2
│   ├── authz/{mod.rs, policies.rs}   # [v1.2] Role, Actor, policy; v1.3: Role { User, Admin }, policy 7.10
│   ├── extractors/            # [v1.2] current_user.rs (CurrentUser, OptionalUser, RequireAdmin), valid_json.rs, listing.rs
│   ├── controllers/
│   │   ├── auth.rs, me.rs, notification_preferences.rs, admin_users.rs, admin_notifications.rs   # [v1.2]
│   │   ├── events.rs                  # [v1.2] v1.3 chỉ còn route đọc công khai và chương trình (API-14..16)
│   │   ├── admin_events.rs            # [v1.2] v1.3 thêm route ghi event (API-30..36), M2
│   │   ├── registrations.rs           # [v1.2] API-17..20 trên event_participations
│   │   ├── me_events.rs               # [v1.2, gỡ ở M2] #17
│   │   ├── speaker_applications.rs, speakers.rs, admin_speaker_applications.rs   # [v1.2, gỡ ở M3]
│   │   ├── speaker_submissions.rs, admin_speaker_submissions.rs   # [v1.3, M3] API-21..25, API-38..41
│   │   └── submission_files.rs        # [v1.3, M4] API-26..29, API-42
│   ├── views/                 # [v1.2] admin, auth, common, events, notifications, registrations, users; speakers.rs gỡ ở M3; submissions.rs [v1.3, M3]
│   ├── dtos/                  # [v1.2] DTO dùng chung
│   ├── models/
│   │   ├── _entities/         # sinh bởi `cargo loco db entities`, không sửa tay (sinh lại ở M1, M3, M4, M5, V24)
│   │   ├── users.rs, events.rs, notification_preferences.rs, outbox_events.rs, email_notifications.rs   # [v1.2]
│   │   ├── event_registrations.rs     # [v1.2] đổi thành event_participations.rs ở M1
│   │   ├── speaker_applications.rs, speaker_profiles.rs   # [v1.2, gỡ ở M3 hoặc M5]
│   │   ├── speaker_submissions.rs     # [v1.3, M1/M3]
│   │   └── speaker_submission_files.rs   # [v1.3, M4]
│   ├── services/
│   │   ├── identity.rs, auth_email.rs, tokens.rs, unsubscribe_tokens.rs, rate_limiter.rs   # [v1.2] giữ
│   │   ├── admin_users.rs, admin_notifications.rs, notification_preferences.rs              # [v1.2]
│   │   ├── email_notifications.rs, outbox.rs, ops.rs   # [v1.2] cơ chế giữ; render bỏ Speaker ở M2, ops bỏ bất biến Speaker
│   │   ├── events.rs              # [v1.2] v1.3: chỉ Admin, bỏ resolve_speaker, speaker_of, load_speakers (M2)
│   │   ├── registrations.rs       # [v1.2] Attendee trên event_participations (M1)
│   │   ├── speakers.rs            # [v1.2, gỡ ở M3]
│   │   ├── submissions.rs         # [v1.3, M3] nộp, sửa, rút, duyệt, chương trình công khai
│   │   └── submission_files.rs    # [v1.3, M4] init, complete, delete, URL tải xuống, dọn dẹp
│   ├── workers/{auth_email.rs, outbox_dispatch.rs, send_email_notification.rs}   # [v1.2] giữ nguyên
│   ├── mailers/               # [v1.2] auth/, event_notifications/event_published/ (bỏ dòng Speaker ở M2)
│   ├── tasks/
│   │   ├── create_admin.rs, complete_past_events.rs, outbox_sweep.rs, email_notification_sweep.rs, purge_history.rs, ops_report.rs   # [v1.2]
│   │   ├── check_registration_counters.rs   # [v1.2] thêm đối soát approved_speaker_count (M2)
│   │   └── submission_file_cleanup.rs       # [v1.3, M4]
│   ├── client_ip.rs, request_log.rs, transport.rs   # [v1.2] Phase 6
│   └── fixtures/
├── frontend/                  # [v1.3] dự án Vite + React (chưa có); bản build frontend/dist được static middleware phục vụ
├── deploy/                    # [v1.2] Phase 6: compose production, nginx, postgres, release/backup/restore, loadtest, monitoring
├── docs/                      # SYSTEM_DESIGN.md, UI_DESIGN/, security-review.md, load-test-report.md, runbooks/
└── tests/
    ├── requests/, security/, services/, models/, workers/, queue/, tasks/, support/   # [v1.2]; ánh xạ sang v1.3 ở 15.7
```

`magic_link` routes của starter **bị gỡ** khỏi router trong MVP (ngoài phạm vi). Cột liên quan trong `users` được giữ để không phải viết migration xóa.

### 5.2. Trách nhiệm từng lớp

| Lớp | Vị trí | Nội dung | Loco cung cấp gì |
|---|---|---|---|
| Controllers | `src/controllers` | Handler Axum, `Routes::new().prefix(...)` | `Routes`, `format::json`, extractors, `debug_handler` |
| Request DTO | Cùng file controller hoặc `src/dtos` | Struct `Deserialize + Validate` | Re-export `validator::Validate` qua prelude, `JsonValidate*` |
| Response DTO | `src/views` | Struct `Serialize`, không lộ `id` nội bộ, không lộ hash/token, `object_key` hay URL ký trước ngoài API-26, API-29, API-42 | Convention thư mục `views` |
| Entities | `src/models/_entities` | Sinh từ schema | `cargo loco db entities` |
| Models | `src/models/*.rs` | Finder, `Validatable`, `ActiveModelBehavior::before_save` (validate, sinh `pid`, cập nhật `updated_at`) | Pattern starter `users.rs` |
| Services | `src/services` | Use case + transaction | Không có, [App] |
| Repositories | Không tạo | SeaORM `Entity::find()` + model method đã đóng vai trò này. Thêm repository trait chỉ khi cần thay DB hoặc mock ở unit test, hiện không có nhu cầu. | — |
| Workers | `src/workers` | `impl BackgroundWorker<Args>` | `BackgroundWorker`, `perform_later*`, retry policy |
| Mailers | `src/mailers` | `impl Mailer`, template Tera `subject.t/html.t/text.t` | `Mailer`, `deliver_now` |
| Authentication middleware | `src/extractors/current_user.rs` | Bọc `auth::JWTWithUser<users::Model>` và kiểm tra thêm | `auth::JWT`, `auth::JWTWithUser`, `Authenticable` |
| Authorization | `src/authz` | Policy thuần | Không có, [App] |
| Validators | DTO (`validator` derive) + model (`Validatable`) + service (quy tắc liên trường, phụ thuộc DB) | — | `validator` re-export, `ModelValidationErrors` |
| Object storage | `ctx.storage`, gọi từ `services::submission_files` | Ký URL PUT/GET, `stat`, đọc vài byte đầu, xóa object | `Storage`, driver S3 (feature `storage_aws_s3`), cấu hình `storage:` (F26, F27) |
| Tệp tĩnh SPA | Middleware `static` | Phục vụ `frontend/dist`, fallback `index.html` cho route phía client | `StaticAssets` (F28) |
| Configuration | `config/*.yaml`, `src/settings.rs` | Config chuẩn Loco + `settings:` của app | Loader YAML + `get_env`, `ctx.config.settings` |
| Error handling | `src/errors.rs` | `AppError` → `Error::CustomError` | `Error`, `ErrorDetail`, `IntoResponse` |
| Migrations | `migration/src` | Loco schema DSL + SQL thô cho CHECK/partial index | `loco_rs::schema::*`, `cargo loco db migrate` |

### 5.3. Luồng xử lý một request

```mermaid
sequenceDiagram
    autonumber
    participant FE as SPA (cùng origin)
    participant MW as Middleware (Loco)
    participant EX as Extractors (App)
    participant C as Controller
    participant S as Service
    participant AZ as authz
    participant DB as PostgreSQL
    participant Q as pg_loco_queue

    FE->>MW: HTTPS request /api/v1/... + Bearer JWT
    MW->>EX: request_id, log, body limit, timeout, secure headers
    EX->>DB: nạp user theo pid (JWTWithUser)
    EX-->>EX: kiểm tra status, token_version, parse + validate DTO
    EX->>C: Actor + DTO
    C->>S: gọi use case(ctx, actor, dto)
    S->>DB: BEGIN, SELECT ... FOR UPDATE theo thứ tự khóa 5.6
    S->>AZ: kiểm tra quyền trên tài nguyên đã khóa
    S->>DB: INSERT/UPDATE + INSERT outbox nếu cần
    S->>DB: COMMIT
    S-)Q: enqueue job sau commit (best-effort)
    S-->>C: kết quả hoặc AppError
    C-->>FE: JSON + status code
```

Request không thuộc `/api/v1` hay route health (ví dụ `/`, `/events/<id>`, `/assets/*`) do middleware `static` trả tệp của SPA hoặc `index.html`; chúng không đi qua extractor hay service.

### 5.4. Tổ chức business logic

- Mỗi module nghiệp vụ là một file trong `services/` với các hàm `pub async fn` nhận `&AppContext`, `&Actor` (nếu có), và tham số đã validate. Ví dụ chữ ký (đích v1.3):

```rust
// services/registrations.rs (minh họa chữ ký, không phải implementation)
pub async fn register(ctx: &AppContext, actor: &Actor, event_pid: Uuid)
    -> Result<event_participations::Model, AppError>;

pub async fn cancel(ctx: &AppContext, actor: &Actor, registration_pid: Uuid)
    -> Result<event_participations::Model, AppError>;

// services/submissions.rs
pub async fn approve(ctx: &AppContext, actor: &Actor, submission_pid: Uuid, review_note: Option<String>)
    -> Result<SubmissionWithParticipation, AppError>;
```

- `Actor` là struct nhỏ `{ id, pid, role, status }` dựng từ `users::Model` trong extractor. Service nhận `Actor` thay vì `users::Model` để tách khỏi entity và dễ dựng trong test. Loại tham gia **không** nằm trong `Actor`: nó là thuộc tính của từng cặp (event, user) và được đọc trong transaction.
- Quy tắc phụ thuộc trạng thái DB (sức chứa, giới hạn Speaker, trạng thái event, trạng thái đơn, quyền sở hữu) chỉ kiểm tra **sau khi khóa dòng** trong transaction, không kiểm tra trước rồi mới mở transaction.
- Model function nhận `&C where C: ConnectionTrait` để dùng được với cả `DatabaseConnection` và `DatabaseTransaction`.
- Lời gọi object storage (`presign_put`, `presign_get`, `stat`, `download_stream`, `delete`) không bao giờ nằm trong transaction đang giữ khóa (4.5, 9.8).

### 5.5. Dependency direction

```text
controllers ──► services ──► models ──► _entities
     │             │  ├────► authz (thuần, không phụ thuộc gì)
     │             │  └────► ctx.storage (chỉ submission_files)
     │             └───────► mailers (chỉ render + gửi)
     └──► views
workers, tasks ──► services
```

Quy tắc:

1. Không lớp nào phụ thuộc ngược lên `controllers` hoặc `views`.
2. `services` không import kiểu của Axum.
3. Giữa các service: `registrations → events` (đọc), `submissions → events` (đọc, khóa dòng event), `submission_files → submissions` (đọc đơn đã khóa), `notifications → events` (đọc), `events → outbox` (ghi). **Cấm** `events → notifications`, `outbox → notifications`, `events → submissions` và `submissions → registrations` để tránh vòng; quy tắc liên loại tham gia nằm ở model dùng chung `event_participations` (tìm bản ghi đang hoạt động của cặp event, user dưới khóa). Việc "outbox loại X thì gọi handler Y" nằm ở `workers/outbox_dispatch.rs`, là lớp ngoài cùng.
4. `authz` là hàm thuần, không truy vấn DB, không phụ thuộc service. Service nạp và khóa dữ liệu cần thiết (event, bản ghi tham gia, user) rồi mới gọi policy.

**Hiện trạng v1.2.** Có thêm phụ thuộc `speakers → identity` (duyệt đơn Speaker đổi role); phụ thuộc này biến mất ở M3.

### 5.6. Transaction boundaries

**Hiện trạng v1.2.** Thứ tự khóa toàn cục đang hiện thực trong `src/services/events.rs` (comment đầu file), `speakers.rs`, `registrations.rs` và `admin_users.rs` là `speaker_applications` → `events` → `users` (nhiều dòng theo `id` tăng dần) → `event_registrations`; `speaker_profiles` luôn khóa sau `users`. Thứ tự này gắn với mô hình Speaker toàn cục và không còn dùng trong đích v1.3 (xem khối **Chuyển đổi** cuối mục).

**Đích v1.3.** Bảng dưới là danh sách transaction của hệ thống sau khi chuyển đổi. Các use case về đơn trình bày và tệp là thiết kế mới, chưa có mã.

| Use case | Transaction | Khóa (theo đúng thứ tự) | Việc làm **sau** commit |
|---|---|---|---|
| Đăng ký user | 1 tx: insert user, preference (không sinh token) | — | Enqueue `AuthEmailWorker` (verification) |
| Gửi email xác minh / reset (`AuthEmailWorker`) | tx: sinh token, lưu hash + `*_sent_at`. Gửi SMTP **ngoài** tx | `FOR UPDATE` user | — |
| Khóa / mở khóa tài khoản, đổi mật khẩu, `create_admin` | 1 tx: đổi `status`, `token_version + 1` | `users` `FOR UPDATE` (chỉ bảng này) | — |
| Tạo event (Admin) | 1 tx: kiểm tra policy, insert event | `users` (actor) `FOR SHARE` → `INSERT events` | — |
| Sửa / xóa draft / hủy event (Admin) | 1 tx | `events` `FOR UPDATE` → `users` (actor) `FOR SHARE` | — |
| Publish event (Admin) | 1 tx: kiểm tra quyền, event → published, insert outbox (kèm `fanout_upper_bound`). Cho phép khi chưa có Speaker nào được duyệt | `events` `FOR UPDATE` → `users` (actor) `FOR SHARE` | Enqueue `OutboxDispatchWorker` (unique key), lỗi chỉ log |
| Đăng ký tham dự / hủy đăng ký | 1 tx: kiểm tra xung đột loại tham gia, insert hoặc kích hoạt lại bản ghi `attendee`, tăng / giảm `registered_count` | `events` `FOR UPDATE` → `event_participations` (các dòng của event + user, theo `id`) `FOR UPDATE` | — |
| Nộp đơn trình bày | 1 tx: kiểm tra xung đột, insert `event_participations` (`speaker`, `pending`) và `speaker_submissions` | `events` `FOR UPDATE` → `event_participations` (event + user) `FOR UPDATE` → insert hai bảng | — |
| Rút đơn | 1 tx: bản ghi → `withdrawn`; nếu đang `approved` thì `approved_speaker_count - 1` (có điều kiện `> 0`) | `events` `FOR UPDATE` → `event_participations` `FOR UPDATE` | — |
| Duyệt / từ chối đơn (Admin) | 1 tx: bản ghi → `approved` hoặc `rejected`, ghi quyết định vào `speaker_submissions`; duyệt thì `approved_speaker_count + 1` | `events` `FOR UPDATE` → `event_participations` `FOR UPDATE` → `speaker_submissions` `FOR UPDATE` → `users` (actor và người nộp, `id` tăng dần) `FOR SHARE` | — |
| Sửa nội dung đơn đang chờ duyệt | 1 tx: cập nhật `speaker_submissions` | `events` `FOR SHARE` → `event_participations` `FOR SHARE` → `speaker_submissions` `FOR UPDATE` | — |
| Khởi tạo / hoàn tất / xóa tệp trình bày | 1 tx ngắn thay đổi `speaker_submission_files`. Mọi lời gọi storage nằm **ngoài** tx | `events` `FOR SHARE` → `event_participations` `FOR SHARE` → `speaker_submissions` `FOR UPDATE` → `speaker_submission_files` `FOR UPDATE` | — |
| Task `submission_file_cleanup` | tx ngắn cho từng bước (hết hạn, retention, đánh dấu đã xóa object). `storage.delete` **ngoài** tx | `speaker_submission_files` `FOR UPDATE SKIP LOCKED` (chỉ bảng này) | — |
| `complete_past_events` | 1 câu `UPDATE events` | Khóa dòng ngầm định của `UPDATE` | — |
| Claim outbox | 1 tx: một câu `UPDATE` có điều kiện | Khóa dòng outbox ngầm định của `UPDATE` | — |
| Một lô fan-out | 1 tx: gia hạn lease (fenced) → chọn lô → insert → checkpoint | Dòng outbox (do `UPDATE` gia hạn, giữ tới commit) | Enqueue `SendEmailNotificationWorker` cho bản ghi mới |
| Gửi một email | tx 1: claim (`pending → sending`, cấp lease). Gửi SMTP **ngoài** tx. tx 2: ghi kết quả có fencing | Update có điều kiện | — |

Các use case duyệt, rút đơn và đăng ký tham dự đều đi qua khóa dòng `events`, nên mọi thay đổi trạng thái tham gia của **một event** được tuần tự hóa. Đây là điều kiện để đếm Attendee, đếm Speaker đã duyệt và kiểm tra "một loại tham gia đang hoạt động" đúng dưới `READ COMMITTED` (6.11).

**Thứ tự khóa toàn cục** (mọi transaction lấy khóa theo thứ tự này, bỏ qua bậc không cần, không bao giờ khóa bậc trước sau khi đã giữ bậc sau):

`events` → `event_participations` → `speaker_submissions` → `speaker_submission_files` → `users` (nhiều dòng thì theo `id` tăng dần).

Giải thích từng quyết định:

- **`users` ở cuối.** Duyệt đơn cần kiểm tra người nộp còn `active` (`409 applicant_not_active`) và Admin còn `active`, nên khóa `users` `FOR SHARE` sau cùng. Việc này tuần tự hóa với khóa tài khoản (`users` `FOR UPDATE`): hoặc duyệt thấy tài khoản đã khóa và từ chối, hoặc khóa tài khoản đợi duyệt commit xong. Khóa tài khoản, đổi mật khẩu, `AuthEmailWorker` và `create_admin` chỉ khóa `users` nên không thể tạo chu trình chờ với các bậc phía trước.
- **Đăng ký tham dự và nộp đơn không khóa `users`.** Extractor `CurrentUser` đã bảo đảm tài khoản `active` và đã xác minh, như đăng ký tham dự ở v1.2. Kiểm tra khóa ngoại khi `INSERT` lấy khóa `KEY SHARE` trên `users` và `events`; chiều chờ này (sau khi đã giữ `events`) trùng thứ tự toàn cục, nên không đảo ngược.
- **Tạo event khóa `users` rồi mới `INSERT events`.** Đây không vi phạm thứ tự vì dòng `events` mới chưa hiển thị với transaction khác, không ai có thể khóa hay chờ nó trước khi commit.
- **`FOR SHARE` cho sửa nội dung và thao tác tệp.** Các thao tác này chỉ cần trạng thái event và đơn ổn định, không đổi chúng. Mọi thao tác đổi trạng thái (duyệt, từ chối, rút, hủy event) giữ `events` `FOR UPDATE`, xung đột với `FOR SHARE`, nên trạng thái đọc dưới `events FOR SHARE` không thể bị đổi giữa chừng. Trong một transaction, không bao giờ nâng `FOR SHARE` lên `FOR UPDATE` trên cùng một dòng, nên không có deadlock do nâng khóa.
- **Dòng tham gia khóa theo `id` tăng dần.** Câu `SELECT ... WHERE event_id = $1 AND user_id = $2 ORDER BY id FOR UPDATE` có thể trả nhiều dòng của cùng cặp (event, user) (ví dụ một dòng `attendee` đã hủy và một dòng `speaker` đã từ chối). Vì khóa `events` đã tuần tự hóa các transaction cùng event, thứ tự theo `id` chỉ là biện pháp phòng thủ.
- **Đọc trước không khóa để lấy id bất biến.** Các thao tác nhận `submission_id` hoặc `registration_id` (pid) đọc trước một lần không khóa để lấy `event_id` của dòng, rồi khóa `events` trước. `event_id` của một bản ghi tham gia không bao giờ đổi, và mọi **trạng thái** được đọc lại sau khi đã khóa. Đây là cách `registrations::cancel` đang làm ở v1.2.
- **`outbox_events` và `email_notifications`** chỉ bị khóa trong transaction riêng của worker, không cùng transaction với các bảng trên, nên không tham gia chu trình chờ. Không transaction nào khóa `users` rồi mới khóa `events`, nên publish và sửa event (events → users) và khóa tài khoản (chỉ users) không thể deadlock.
- **Chuỗi nhiều bảng luôn đi từ cha tới con** theo FK: `events` → `event_participations` → `speaker_submissions` → `speaker_submission_files`. `speaker_submission_files` không bao giờ được khóa trước `speaker_submissions`.
- **Cleanup khóa duy nhất bảng tệp** bằng `SKIP LOCKED`, nên không chờ transaction nghiệp vụ và không tham gia chu trình chờ.
- **Nếu sau này bật email quyết định duyệt (Q36)**, việc ghi dòng `outbox_events` diễn ra trong cùng transaction duyệt, sau mọi khóa ở trên, nên không đổi thứ tự.

Quy tắc bắt buộc:

- Không gọi `perform_later*` bên trong transaction SeaORM (queue dùng pool khác, job có thể chạy trước khi tx commit hoặc tồn tại dù tx rollback).
- Không gọi mạng ngoài (SMTP) bên trong transaction. Quy tắc này áp dụng cả cho object storage: `stat`, đọc byte đầu, ký URL, `delete` đều nằm ngoài transaction.
- Transaction có khóa đặt `SET LOCAL lock_timeout = '3s'` để không treo request khi tranh chấp cao; hết hạn chờ khóa trả `503 service_unavailable` kèm `Retry-After: 1`.
- Isolation mặc định `READ COMMITTED`; tính đúng đắn dựa vào khóa dòng và constraint, không dựa vào `SERIALIZABLE`.
- Use case có bước enqueue sau commit được tách thành hai hàm: phần transaction (ví dụ `events::publish_in_tx`) và phần enqueue best-effort. Hàm công khai `events::publish` gọi lần lượt hai phần. Cách tách này cho phép test kịch bản "commit thành công nhưng enqueue lỗi" (TC-OBX-01) mà không cần mock queue.
- Mọi service đọc lại trạng thái của dòng **sau khi giữ khóa** rồi mới quyết định; không dùng trạng thái từ lần đọc trước khóa.
- **Chuyển đổi:** hai bảng v1.2 (`speaker_applications`, `speaker_profiles`) không bị transaction đích nào đọc hay khóa từ M3 (6.13); riêng backfill ở M2 đọc `speaker_profiles` một lần.

**Chuyển đổi.** Thứ tự cũ và mới cùng tồn tại trong thời gian ngắn:

| Giai đoạn | Mã chạy | Thứ tự khóa áp dụng | Lý do không có chu trình |
|---|---|---|---|
| Trước M1 (Hiện trạng v1.2) | v1.2 | `speaker_applications` → `events` → `users` → `event_registrations` | Đã phân tích ở v1.2 (xem khối dưới) |
| M1 đến M2 | Mã v1.2 còn xử lý đơn Speaker và hồ sơ; mã mới xử lý `event_participations` | Mã v1.2 giữ thứ tự cũ; mã mới theo thứ tự đích. Đăng ký tham dự giữ nguyên thứ tự `events` → bảng đăng ký, chỉ khác tên bảng sau khi M1 đổi tên `event_registrations` thành `event_participations` | Mã v1.2 không khóa bảng mới (`speaker_submissions`, `speaker_submission_files`) và mã mới không khóa bảng cũ. Các cạnh chờ mới (`events` → `event_participations` → ...) không nối vào `speaker_applications` hay `speaker_profiles` |
| M2 (backfill từ `events.speaker_id`) | Migration | Theo thứ tự đích: `events` `FOR UPDATE` (theo `id`) → insert `event_participations` → insert `speaker_submissions` | Migration tuân thủ cùng thứ tự toàn cục |
| Từ M3 | Mã mới | Chỉ thứ tự đích | Endpoint của v1.2 đã bị gỡ; hai bảng v1.2 bị đóng băng (không ai ghi) |

Hai bảng v1.2 còn lại trong M1 đến M5 chỉ để lưu trữ; từ M3 chúng không còn trong bất kỳ transaction nào.

> **Hiện trạng v1.2: phân tích thứ tự khóa cũ (giữ làm lịch sử).** `speaker_profiles` luôn khóa **sau** `users`. Hai use case của Phase 2 khóa `users` trước rồi mới ghi bảng speaker: gửi đơn (`users` `FOR SHARE` → `INSERT speaker_applications`, partial unique index bảo đảm một đơn `pending`) và sửa hồ sơ Speaker (`users` `FOR SHARE` → `speaker_profiles` `FOR UPDATE`). Không deadlock với duyệt, từ chối, thu hồi, khóa tài khoản: `INSERT` chỉ chờ một transaction chưa commit đang ghi dòng `pending` xung đột, mà duyệt chỉ ghi dòng đó sau khi đã giữ user `FOR UPDATE` (xung đột với `FOR SHARE` của ta); từ chối không khóa user; thu hồi và khóa tài khoản chỉ khóa `users`; `KEY SHARE` của kiểm tra FK tương thích với `FOR SHARE`. Phân tích này chỉ còn giá trị cho giai đoạn M1 đến M2.

### 5.7. Error propagation

```text
DbErr / sqlx / lettre / storage ─┐
ModelError ──────────────────────┼─► AppError (services) ─► loco_rs::Error::CustomError ─► HTTP JSON
Validation errors ───────────────┘                                (controllers trả Result<Response>)
```

- `services` trả `Result<T, AppError>`. `AppError` là enum có mã lỗi ổn định (mục 12.2).
- `impl From<AppError> for loco_rs::Error` tạo `Error::CustomError(status, ErrorDetail { error, description, errors })`. Nhờ vậy body lỗi trùng shape với lỗi Loco tự sinh (ví dụ `401` từ extractor JWT).
- `DbErr` được phân loại theo SQLSTATE và tên constraint hoặc index (bảng `CONSTRAINT_ERRORS`, 12.2):
  - `23505` unique violation trên constraint hoặc partial unique index đã biết → lỗi nghiệp vụ tương ứng (ví dụ `uq_event_participations_active` → `participation_conflict`). Đây là lưới an toàn khi kiểm tra ở service bị lọt.
  - `23514` check violation trên `ck_events_registered_count_range` → `event_full`; trên `ck_events_approved_speaker_count_range` → `speaker_limit_reached`.
  - `55P03` lock not available, `40001` serialization failure, `40P01` deadlock → `service_unavailable` (`503`, có `Retry-After`).
  - Còn lại → `internal_server_error` (`500`), log đầy đủ ở mức `error`, body không chứa chi tiết.
- Lỗi của object storage ở API-27 (`stat`, đọc đầu tệp) khi timeout, lỗi kết nối, `5xx` hoặc `403` PermissionDenied → `503 service_unavailable`; dòng tệp giữ `pending` để client gọi lại trong giới hạn của 4.5.9. `stat` thành công nhưng thiếu kích thước (`content_length = None`) hoặc lỗi storage không phân loại được → `500 internal_server_error`, dòng giữ `pending`. Lỗi ký URL cục bộ, credential ký không hợp lệ hoặc thiếu cấu hình ký (API-26, API-29, API-42; ký không gọi mạng) → `500 internal_server_error`, không bao giờ `503` (quy tắc `500` và `503` ở 4.5.9). Chỉ NotFound (`404`) mới là "object không tồn tại": tệp chuyển `rejected` với `file_missing` (`400 validation_failed`); `403` không bao giờ được hiểu là object không tồn tại. (`404`) mới là "object không tồn tại": tệp chuyển `rejected` với `file_missing` (`400 validation_failed`); `403` không bao giờ được hiểu là object không tồn tại.
- Worker có bảng trạng thái (`OutboxDispatchWorker`, `SendEmailNotificationWorker`) ghi kết quả và lịch retry vào DB rồi trả `Ok(())`; chỉ trả `Err` khi không ghi được trạng thái vào DB (10.4). `AuthEmailWorker` trả `Err` cho lỗi tạm thời để retry của Loco xử lý (10.4.6).
- **Hiện trạng v1.2** (`src/errors.rs`, Phase 1): `From<DbErr>` ánh xạ SQLSTATE `55P03`, `40001`, `40P01` và lỗi kết nối sang `503 service_unavailable` (kèm `Retry-After: 1` qua `map_response` trong `after_routes`); giải `DbErr::Custom(<json>)` do hook `before_save` ghi thành `validation_failed`; với lỗi do database báo chỉ giữ SQLSTATE và tên constraint trong log vì nội dung lỗi của driver chứa giá trị dòng (ví dụ email). Các hàng `CONSTRAINT_ERRORS` hiện có (`uq_speaker_applications_one_pending`, `uq_event_registrations_event_user`, `ck_events_registered_count_range`) được thay theo 12.2 ở M1 và M3.

### 5.8. Dùng thành phần Loco mà không phá convention

| Nhu cầu | Cách làm |
|---|---|
| Xác thực | Dùng `auth::JWTWithUser<users::Model>` làm nền; `CurrentUser` là extractor bọc ngoài, không viết lại JWT. |
| Thêm cột hoặc đổi tên bảng | Migration mới, không sửa migration đã áp dụng. Chạy `cargo loco db entities` để sinh lại entity (V24 cho đổi tên `event_registrations`). |
| Validation | `validator` derive trên DTO; lỗi ánh xạ về `validation_failed`. Không dùng trực tiếp `JsonValidateWithMessage` vì body lỗi thiếu trường `error`; thay bằng `ValidJson<T>` mỏng gọi `validate()` rồi trả `AppError`. |
| Phân trang | Dùng `query::PaginationQuery`, `query::fetch_page`, `PagerMeta`; app tự kẹp `page_size` ≤ 100. |
| Job | `BackgroundWorker` đăng ký trong `Hooks::connect_workers`. `queue.register(...)` (không retry) cho `OutboxDispatchWorker`, `SendEmailNotificationWorker`; `queue.register_with_retry_policy(...)` cho `AuthEmailWorker`. |
| Task | `Task` trait, đăng ký trong `Hooks::register_tasks`, chạy bởi scheduler hoặc `cargo loco task <name>` (kể cả `submission_file_cleanup` từ M4). |
| Email | `Mailer` trait, template trong `src/mailers/<mailer>/<email>/`. App chỉ gửi bằng `deliver_now` bên trong worker; không dùng `Mailer::mail*` (F6). Vì `loco_rs::mailer::template` là `pub(crate)` (0.4), app tự render `subject.t`/`text.t`/`html.t` bằng `tera` 2.x rồi dựng `Email` và gọi `deliver_now`. |
| Object storage | `ctx.storage` của Loco với driver S3 (feature `storage_aws_s3`, cấu hình `storage:` ở 13.4); không thêm crate S3 riêng (F26, ADR-021). Test dùng driver bộ nhớ hoặc `StoreDriver` tùy biến cho logic, MinIO cho hành vi URL ký trước (15.1). |
| Phục vụ SPA | Middleware `static` của Loco trỏ tới `frontend/dist` với fallback `index.html`; không thêm web server riêng (F28, ADR-024). |
| Config ứng dụng | Khối `settings:` trong YAML, deserialize vào `AppSettings` một lần (ví dụ trong `after_context` lưu vào `shared_store`). |
| Health check | Dùng `/_ping`, `/_readiness` có sẵn. |
| Sinh code | `cargo loco generate` với `model`, `migration`, `controller`, `worker`, `mailer`, `task` để có khung, sau đó chỉnh. Không dùng `scaffold` vì handler sinh ra không có phân quyền theo tài nguyên. |

---

## 6. Database Design

Mục này mô tả schema theo ba lớp, đúng quy ước của tài liệu:

- **Hiện trạng v1.2**: schema đang chạy trên `main` sau sáu migration `m20220101_000001_users` → `m20261201_000001_extend_users` → `m20261215_000001_speakers` → `m20261220_000001_events` → `m20261225_000001_event_registrations` → `m20261230_000001_notifications`, với Speaker là vai trò toàn cục.
- **Đích v1.3**: schema của mô hình Admin quản lý event, Speaker và Attendee là loại tham gia theo từng event. Văn bản không gắn nhãn trong mục này mô tả đích v1.3. Chưa có dòng mã hay migration nào của đích v1.3.
- **Chuyển đổi**: các thay đổi cần thiết để đi từ v1.2 sang v1.3 theo cách forward-only, expand/contract, không mất dữ liệu. Tóm tắt ở 6.13; kế hoạch tổng thể ở 16.3; DDL tham chiếu ở 19.2.

### 6.1. Quy ước chung

| Quy ước | Quy định |
|---|---|
| Khóa chính | `id BIGINT` auto-increment (`ColType::PkAuto`), chỉ dùng nội bộ và cho FK. |
| ID công khai | `pid UUID` unique, sinh trong `before_save` (giống starter `users`). API chỉ lộ `pid`, dưới tên trường `id`. |
| Timestamp | `timestamptz`, ghi UTC. `created_at`, `updated_at` do `create_table` tạo [Loco]; `updated_at` được app cập nhật trong `before_save` khi update. **Đã xác minh (V3, Phase 1):** Loco và SeaORM không tự cập nhật `updated_at` và không có trigger; `update_many` và SQL thô phải tự đặt `updated_at = now()`. |
| Enum | `VARCHAR(n)` + `CHECK (col IN (...))` thay vì Postgres native enum. Lý do: thêm giá trị chỉ cần sửa CHECK trong migration, không vướng giới hạn `ALTER TYPE`. Phía Rust dùng enum `DeriveActiveEnum` dạng string. Cột trạng thái phụ thuộc loại (như `event_participations.status`) dùng một CHECK ghép cặp (6.5). |
| Tên constraint | `uq_<table>_<cols>`, `ck_<table>_<rule>`, `fk_<table>_<col>`, `ix_<table>_<cols>`. Tên ổn định vì `AppError` ánh xạ theo tên constraint (12.2). Khi đổi tên bảng (`event_registrations` thành `event_participations`), đổi tên mọi constraint và index theo quy ước trong cùng migration. |
| FK | Mặc định `ON DELETE RESTRICT`. Ngoại lệ ghi rõ ở từng bảng. |
| Giá trị mặc định | Cột `participation_type` và `status` của `event_participations` **không có** default ở schema đích, để mỗi code path phải chọn tường minh. Migration M1 dùng default `'attendee'` chỉ để điền dữ liệu rồi bỏ nó. |
| Nguồn sự thật của trạng thái | Mỗi trạng thái nghiệp vụ có đúng một cột có thẩm quyền; trạng thái hiệu lực (ví dụ `event_cancelled`) được suy ra khi đọc, không lưu trùng (6.5, 6.6). |
| Migration | DSL `create_table` / `add_column` của Loco cho cột; CHECK, partial index, FK action viết bằng SQL thô (`execute_unprepared`) trong cùng migration. Mọi migration của v1.3 là forward-only (ADR-023). |
| Bảng do Loco quản lý | `pg_loco_queue` (job queue; trong triển khai Phase 6 nằm ở schema `loco_queue`, thuộc `app_queue`), `seaql_migrations` (lịch sử migration của SeaORM). App không tạo, không sửa schema các bảng này. |

### 6.2. Entity Relationship Diagram

#### 6.2.1. Rà soát từng bảng: giữ, sửa, thay thế, bỏ

| Bảng | Hiện trạng v1.2 | Quyết định | Đích v1.3 | Pha |
|---|---|---|---|---|
| `users` | `role` ∈ `user`, `speaker`, `admin` (`ck_users_role`) | **Sửa** | Giữ toàn bộ schema xác thực. `role` ∈ `user`, `admin`. Không có giá trị Speaker toàn cục dưới bất kỳ tên nào | M3 |
| `speaker_applications` | Đơn Speaker toàn cục, không tham chiếu event; tối đa một đơn `pending` mỗi user | **Thay thế** bằng `event_participations` (loại `speaker`) + `speaker_submissions` | Đóng băng chỉ đọc từ M3; xuất dữ liệu trước mọi thao tác xóa; chỉ drop ở M5 khi Product chấp thuận (Q39) | M3, M5 |
| `speaker_profiles` | Hồ sơ công khai toàn cục của Speaker | **Bỏ** | Đọc đúng một lần ở M2 để điền `speaker_submissions.speaker_bio`; đóng băng từ M3; drop ở M5 theo Q39 | M2, M3, M5 |
| `events` | `speaker_id` (FK, bắt buộc khi khác `draft`), `ck_events_speaker_required`, `ix_events_speaker_starts_at` | **Sửa** | Bỏ `speaker_id` và ràng buộc liên quan; thêm cấu hình hạn Speaker, `max_speakers`, `approved_speaker_count`; giữ vòng đời, bộ đếm `registered_count` và sức chứa | M1, M2, M5 |
| `event_registrations` | Một dòng mỗi (event, user); chỉ Attendee | **Thay thế tại chỗ** | Đổi tên thành `event_participations`, thêm `participation_type`, mở rộng `status`, thay unique toàn phần bằng partial unique "một loại tham gia hoạt động". Giữ nguyên `id`, `pid`, trạng thái, timestamp | M1 |
| `speaker_submissions` | Không có | **Mới** | Nội dung đơn trình bày, 1:1 với bản ghi tham gia loại `speaker`. Không có cột trạng thái | M1 (tạo bảng), M2 (backfill), M3 (dùng) |
| `speaker_submission_files` | Không có | **Mới** | Metadata và quyền sở hữu của tệp trình bày; nhị phân ở object storage (4.5) | M4 |
| `notification_preferences` | Có (`event_published`) | **Giữ** | Không đổi | — |
| `outbox_events` | Có (`event.published`) | **Giữ** | Không đổi ở lõi. Mở rộng tùy chọn cho Q36 ở 6.10 | — |
| `email_notifications` | Có (`event_published`) | **Giữ** | Không đổi ở lõi. Mở rộng tùy chọn cho Q36 ở 6.10 | — |
| `pg_loco_queue`, `seaql_migrations` | Do Loco quản lý | **Giữ** | Không đổi | — |

Không có bảng nào bị xóa trước khi dữ liệu của nó được xuất, đối chiếu và Product chấp thuận (6.13).

#### 6.2.2. ERD đích v1.3

```mermaid
erDiagram
    users ||--o{ events : "tạo (created_by, Admin)"
    events ||--o{ event_participations : "có"
    users ||--o{ event_participations : "tham gia"
    event_participations ||--o| speaker_submissions : "nội dung đơn, chỉ loại speaker"
    users ||--o{ speaker_submissions : "duyệt (reviewed_by)"
    speaker_submissions ||--o{ speaker_submission_files : "có tệp"
    users ||--o{ speaker_submission_files : "tải lên (uploaded_by)"
    users ||--o{ notification_preferences : "thiết lập"
    users ||--o{ email_notifications : "nhận"
    events ||--o{ email_notifications : "liên quan"
    outbox_events ||--o{ email_notifications : "sinh ra"

    users {
        bigint id PK
        uuid pid UK
        varchar email UK
        varchar password
        varchar name
        varchar role "user, admin"
        varchar status "active, suspended"
        integer token_version
        integer failed_login_attempts
        timestamptz locked_until
        timestamptz email_verified_at
        integer email_verification_generation
        integer password_reset_generation
    }
    events {
        bigint id PK
        uuid pid UK
        varchar title
        timestamptz starts_at
        timestamptz ends_at
        varchar location_type "in_person, online, hybrid"
        integer capacity
        integer registered_count "attendee registered"
        timestamptz registration_closes_at
        timestamptz cancellation_deadline
        boolean speaker_applications_enabled
        timestamptz speaker_application_closes_at
        timestamptz speaker_materials_closes_at
        integer max_speakers "NULL là không giới hạn"
        integer approved_speaker_count
        bigint created_by FK
        varchar status "draft, published, cancelled, completed"
        timestamptz published_at
    }
    event_participations {
        bigint id PK
        uuid pid UK
        bigint event_id FK
        bigint user_id FK
        varchar participation_type "attendee, speaker"
        varchar status "attendee: registered, cancelled. speaker: pending, approved, rejected, withdrawn"
        timestamptz registered_at
        timestamptz cancelled_at
    }
    speaker_submissions {
        bigint id PK
        uuid pid UK
        bigint participation_id FK, UK
        varchar participation_type FK "luôn speaker"
        varchar topic_title
        text topic_description
        text speaker_bio
        text_array tags
        integer estimated_duration_minutes
        text notes_to_admin
        timestamptz submitted_at
        bigint reviewed_by FK
        timestamptz reviewed_at
        text review_note
    }
    speaker_submission_files {
        bigint id PK
        uuid pid UK
        bigint submission_id FK
        bigint uploaded_by FK
        varchar object_key UK
        varchar original_filename
        varchar file_kind "pdf, pptx"
        varchar status "pending, active, superseded, rejected, expired, deleted"
        bigint size_bytes
        timestamptz upload_expires_at
        timestamptz completed_at
        timestamptz ended_at
        timestamptz object_deleted_at
    }
    notification_preferences {
        bigint id PK
        bigint user_id FK
        varchar notification_type
        boolean email_enabled
        timestamptz consented_at
    }
    outbox_events {
        bigint id PK
        varchar event_type
        bigint aggregate_id
        varchar dedupe_key UK
        jsonb payload
        varchar status "pending, processing, processed, failed"
        integer attempts
        timestamptz available_at
        uuid lease_token
        timestamptz lease_expires_at
        bigint fanout_upper_bound
        bigint fanout_cursor
    }
    email_notifications {
        bigint id PK
        uuid pid UK
        varchar notification_type
        bigint user_id FK
        bigint event_id FK
        bigint outbox_event_id FK
        varchar dedupe_key UK
        varchar status "pending, sending, sent, failed, skipped"
        integer attempts
        timestamptz available_at
        uuid lease_token
        timestamptz lease_expires_at
        timestamptz sent_at
    }
```

Hai bảng của v1.2 `speaker_applications` và `speaker_profiles` không có trong ERD đích; sơ đồ hiện trạng nằm ở 6.13.1. Quan hệ "nội dung đơn, chỉ loại speaker" (`||--o|`) được DB giữ bằng khóa ngoại ghép `fk_speaker_submissions_participation (participation_id, participation_type)` tới `uq_event_participations_id_type`, với `speaker_submissions.participation_type` luôn là `speaker` (6.6); một `speaker_submissions` không thể trỏ vào bản ghi `attendee`.

#### 6.2.3. Nguồn sự thật của từng trạng thái

| Trạng thái | Cột có thẩm quyền | Được suy ra, không lưu |
|---|---|---|
| Trạng thái event | `events.status` | `effective_status` của đăng ký và đơn: `event_cancelled`, `event_completed` |
| Đăng ký tham dự (`registered`, `cancelled`) | `event_participations.status` với `participation_type = 'attendee'` | Số chỗ còn lại = `capacity - registered_count` |
| Đơn trình bày (`pending`, `approved`, `rejected`, `withdrawn`) | `event_participations.status` với `participation_type = 'speaker'` | Không có cột trạng thái trong `speaker_submissions` |
| Quyết định duyệt (ai, khi nào, ghi chú) | `speaker_submissions.reviewed_by`, `reviewed_at`, `review_note` | — |
| Tệp trình bày | `speaker_submission_files.status` | "Đơn có tệp hay không" = tồn tại dòng `active` |
| Gửi email | `email_notifications.status`, `outbox_events.status` | — |

Hai bộ đếm `events.registered_count` và `events.approved_speaker_count` là dữ liệu phi chuẩn hóa có chủ đích (để khóa và CHECK được ở một dòng); bất biến của chúng ở 6.4 và 19.3.

### 6.3. Bảng `users` (starter Loco + bổ sung)

**Hiện trạng v1.2.** Không tạo bảng user riêng. Tái sử dụng toàn bộ cột của starter (F12) và thêm cột bằng migration `m20261201_000001_extend_users`. `ck_users_role` cho phép `user`, `speaker`, `admin`, và enum Rust `Role { User, Speaker, Admin }`.

**Đích v1.3.** Schema xác thực không đổi. Chỉ mô hình vai trò đổi: vai trò nền tảng (`users.role`) chỉ gồm `user` và `admin`. Speaker và Attendee không phải vai trò nền tảng mà là loại tham gia theo từng event (6.5); không có tự động nâng cấp lên vai trò Speaker toàn cục, và không có vai trò Speaker toàn cục dưới tên khác.

| Cột | Kiểu | Null | Default | Nguồn | Ghi chú |
|---|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | starter | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | starter | Thêm `uq_users_pid` (starter chưa có unique) |
| `email` | `varchar` | NOT NULL | — | starter | Unique (starter). Thêm `ck_users_email_lowercase` |
| `password` | `varchar` | NOT NULL | — | starter | Argon2id PHC string |
| `api_key` | `varchar` | NOT NULL | sinh bởi app | starter | Unique. Không dùng trong MVP, không lộ qua API |
| `name` | `varchar` | NOT NULL | — | starter | 2–100 ký tự (validate ở app). Là tên Speaker hiển thị trong chương trình công khai (không lưu lại ở `speaker_submissions`) |
| `reset_token` | `varchar` | NULL | — | starter | **Đổi cách dùng**: lưu SHA-256 hex của token |
| `reset_sent_at` | `timestamptz` | NULL | — | starter | **Nghĩa v1.2**: thời điểm worker **phát hành** reset token hiện hành; hạn 30 phút tính từ đây |
| `email_verification_token` | `varchar` | NULL | — | starter | **Đổi cách dùng**: lưu SHA-256 hex |
| `email_verification_sent_at` | `timestamptz` | NULL | — | starter | **Nghĩa v1.2**: thời điểm worker phát hành token xác minh hiện hành; hạn 24 giờ tính từ đây. Không dùng cho cooldown |
| `email_verified_at` | `timestamptz` | NULL | — | starter | |
| `magic_link_token`, `magic_link_expiration` | — | NULL | — | starter | Không dùng trong MVP |
| `role` | `varchar(16)` | NOT NULL | `'user'` | **mới** | `ck_users_role`: `user`, `admin` (đích). Hiện trạng v1.2: `user`, `speaker`, `admin` |
| `status` | `varchar(16)` | NOT NULL | `'active'` | **mới** | `ck_users_status`: `active`, `suspended` |
| `status_reason` | `text` | NULL | — | **mới** | Bắt buộc khi `suspended` |
| `status_changed_at` | `timestamptz` | NULL | — | **mới** | |
| `status_changed_by` | `bigint` | NULL | — | **mới** | FK `users(id)` `ON DELETE SET NULL` |
| `token_version` | `integer` | NOT NULL | `0` | **mới** | So với claim `tv` của JWT |
| `failed_login_attempts` | `integer` | NOT NULL | `0` | **mới** | |
| `locked_until` | `timestamptz` | NULL | — | **mới** | Khóa tạm do sai mật khẩu |
| `last_login_at` | `timestamptz` | NULL | — | **mới** | |
| `email_verification_generation` | `integer` | NOT NULL | `0` | **mới** | Thế hệ yêu cầu gửi email xác minh. Tăng 1 mỗi lần API chấp nhận một yêu cầu (đăng ký, gửi lại). Job mang theo giá trị này (7.5, 10.4.6) |
| `email_verification_requested_at` | `timestamptz` | NULL | — | **mới** | Thời điểm API chấp nhận yêu cầu gửi email xác minh gần nhất; dùng cho cooldown |
| `password_reset_generation` | `integer` | NOT NULL | `0` | **mới** | Thế hệ yêu cầu reset. Tăng 1 khi API chấp nhận "quên mật khẩu", khi reset thành công, khi đổi mật khẩu, khi khóa tài khoản: mọi job reset mang thế hệ cũ trở thành lỗi thời |
| `reset_requested_at` | `timestamptz` | NULL | — | **mới** | Thời điểm API chấp nhận yêu cầu "quên mật khẩu" gần nhất; dùng cho cooldown |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | starter | |

Constraints và index bổ sung:

- `uq_users_pid UNIQUE (pid)`
- `ck_users_email_lowercase CHECK (email = lower(email))`
- `ck_users_role CHECK (role IN ('user','admin'))` (đích; hiện trạng v1.2: `('user','speaker','admin')`)
- `ck_users_status CHECK (status IN ('active','suspended'))`
- `ck_users_status_reason CHECK (status = 'active' OR status_reason IS NOT NULL)`
- `ck_users_counters CHECK (token_version >= 0 AND failed_login_attempts >= 0 AND email_verification_generation >= 0 AND password_reset_generation >= 0)`
- `ix_users_role_status (role, status)` cho trang admin (lọc theo vai trò và trạng thái)

Bất biến của token xác thực: nếu `reset_token` (hoặc `email_verification_token`) khác NULL thì nó được phát hành cho **thế hệ hiện hành**. Bảo đảm bằng hai quy tắc, cả hai chạy trong transaction có `SELECT ... FOR UPDATE` trên dòng user: (1) mọi thao tác tăng thế hệ đồng thời xóa token và `*_sent_at`; (2) worker chỉ ghi token khi thế hệ trong job bằng thế hệ hiện hành (10.4.6).

JWT không chứa vai trò (claim chỉ có `pid`, `exp`, `tv`); vai trò, trạng thái và `token_version` được đọc từ DB ở mỗi request. Vì vậy việc đổi vai trò dữ liệu ở M3 có hiệu lực ngay, không cần phát hành lại token.

**Chuyển đổi (M3).** Dòng `users.role = 'speaker'` được chuyển về `user` trước khi thay `ck_users_role` (chi tiết ở 6.13.3):

1. Đếm số dòng `role = 'speaker'` trước khi chạy và ghi vào báo cáo migration.
2. Trong **một** transaction: `UPDATE users SET role = 'user', token_version = token_version + 1, updated_at = now() WHERE role = 'speaker'`, rồi `ALTER TABLE users DROP CONSTRAINT ck_users_role, ADD CONSTRAINT ck_users_role CHECK (role IN ('user','admin'))`.
3. Kiểm tra sau: không còn dòng `speaker`; số dòng đã đổi bằng số đếm ban đầu.

Không mất năng lực nào: quyền của Speaker toàn cục không được thay bằng quyền toàn cục khác; năng lực trình bày nay thuộc từng event (6.5). `token_version + 1` buộc người từng là Speaker đăng nhập lại. Nếu một transaction duyệt đơn của v1.2 chen vào giữa bước 2, câu `ADD CONSTRAINT` thất bại và cả transaction rollback (an toàn, chạy lại được); để tránh hẳn, release M3 dừng API và worker trong lúc chạy migration (16.3.8, 14.6).

**Ghi chú lịch sử (v1.2).** Bốn cột `email_verification_generation`, `email_verification_requested_at`, `password_reset_generation`, `reset_requested_at` và CHECK mở rộng được thêm thẳng vào migration `m20261201_000001_extend_users` vì khi đó chưa có migration nào được triển khai. Nếu migration đó đã chạy ở môi trường nào, phải thêm migration mới: `ADD COLUMN` (hai bộ đếm `NOT NULL DEFAULT 0`, hai timestamp NULL), rồi `UPDATE users SET reset_token = NULL, reset_sent_at = NULL, email_verification_token = NULL, email_verification_sent_at = NULL` để token phát hành trước khi có thế hệ không còn hiệu lực (người dùng yêu cầu lại), rồi thay `ck_users_counters`. Job `AuthEmailWorker` còn trong queue với payload cũ (không có `generation`) sẽ deserialize lỗi và `failed`; chạy `cargo loco jobs cancel --name AuthEmailWorker` trước khi deploy.

### 6.4. Bảng `events`

**Hiện trạng v1.2.** Bảng `events` (migration `m20261220_000001_events`) có cột `speaker_id bigint REFERENCES users(id) ON DELETE RESTRICT` (nullable, nhưng `ck_events_speaker_required CHECK (status = 'draft' OR speaker_id IS NOT NULL)` bắt buộc khi khác `draft`), index `ix_events_speaker_starts_at (speaker_id, starts_at DESC)`. Mô hình ngầm định "Speaker sở hữu event": `can_manage_event` so `events.speaker_id` với người gọi.

**Đích v1.3.** Chỉ Admin tạo, sửa, xóa draft, publish và hủy event. Event không cần Speaker để tạo hay publish. Nhiều Speaker đã duyệt, mỗi người một đơn, thuộc cùng event qua `event_participations` (6.5, 6.6).

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | `uq_events_pid` |
| `title` | `varchar(200)` | NOT NULL | — | 3–200 ký tự (app) |
| `description` | `text` | NOT NULL | — | 1–20000 ký tự, plain text hoặc Markdown (frontend render an toàn) |
| `starts_at` | `timestamptz` | NOT NULL | — | |
| `ends_at` | `timestamptz` | NOT NULL | — | |
| `timezone` | `varchar(64)` | NOT NULL | `'UTC'` | Tên IANA, chỉ để hiển thị |
| `location_type` | `varchar(16)` | NOT NULL | — | `in_person`, `online`, `hybrid` |
| `venue_name` | `varchar(200)` | NULL | — | Bắt buộc với `in_person`, `hybrid` |
| `venue_address` | `varchar(500)` | NULL | — | |
| `online_url` | `varchar(2048)` | NULL | — | Bắt buộc với `online`, `hybrid`; chỉ `https` |
| `capacity` | `integer` | NOT NULL | — | 1–100000. Sức chứa **người tham dự** (`attendee`); Speaker không tính vào |
| `registered_count` | `integer` | NOT NULL | `0` | Bộ đếm bản ghi `attendee` ở trạng thái `registered` |
| `registration_closes_at` | `timestamptz` | NULL | — | Hạn đăng ký tham dự. NULL nghĩa là đóng tại `starts_at` |
| `cancellation_deadline` | `timestamptz` | NULL | — | Hạn hủy đăng ký tham dự. NULL nghĩa là được hủy tới `starts_at` |
| `speaker_applications_enabled` | `boolean` | NOT NULL | `true` | Admin tắt để không nhận đơn trình bày |
| `speaker_application_closes_at` | `timestamptz` | NULL | — | Hạn nộp đơn trình bày (tạo và sửa đơn). NULL nghĩa là đóng tại `starts_at` |
| `speaker_materials_closes_at` | `timestamptz` | NULL | — | Hạn cập nhật tệp trình bày (tải lên, thay, xóa). NULL nghĩa là đóng tại `starts_at` |
| `max_speakers` | `integer` | NULL | — | Giới hạn Speaker đã duyệt. NULL nghĩa là không giới hạn |
| `approved_speaker_count` | `integer` | NOT NULL | `0` | Bộ đếm bản ghi `speaker` ở trạng thái `approved` |
| `created_by` | `bigint` | NOT NULL | — | FK `users(id)` RESTRICT. Admin đã tạo event; chỉ để kiểm toán, không cấp quyền. Dòng của v1.2 giữ giá trị lịch sử (có thể là user từng là Speaker) |
| `status` | `varchar(16)` | NOT NULL | `'draft'` | `draft`, `published`, `cancelled`, `completed` |
| `published_at` | `timestamptz` | NULL | — | |
| `cancelled_at` | `timestamptz` | NULL | — | |
| `cancellation_reason` | `text` | NULL | — | |
| `completed_at` | `timestamptz` | NULL | — | |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

Constraints:

- `ck_events_status CHECK (status IN ('draft','published','cancelled','completed'))`
- `ck_events_location_type CHECK (location_type IN ('in_person','online','hybrid'))`
- `ck_events_time_range CHECK (ends_at > starts_at)`
- `ck_events_capacity CHECK (capacity BETWEEN 1 AND 100000)`
- `ck_events_registered_count_range CHECK (registered_count >= 0 AND registered_count <= capacity)`: lưới an toàn cuối cùng chống vượt sức chứa.
- `ck_events_location_fields CHECK ((location_type = 'online' OR venue_name IS NOT NULL) AND (location_type = 'in_person' OR online_url IS NOT NULL))`
- `ck_events_deadlines CHECK ((registration_closes_at IS NULL OR registration_closes_at <= starts_at) AND (cancellation_deadline IS NULL OR cancellation_deadline <= starts_at) AND (speaker_application_closes_at IS NULL OR speaker_application_closes_at <= starts_at) AND (speaker_materials_closes_at IS NULL OR speaker_materials_closes_at <= starts_at))` (thay định nghĩa v1.2, vốn chỉ có hai hạn đầu)
- `ck_events_speaker_limit CHECK (max_speakers IS NULL OR max_speakers BETWEEN 1 AND 1000)`
- `ck_events_approved_speaker_count_range CHECK (approved_speaker_count >= 0 AND (max_speakers IS NULL OR approved_speaker_count <= max_speakers))`: lưới an toàn cuối cùng chống vượt giới hạn Speaker.
- `ck_events_status_timestamps CHECK ((status = 'draft' AND published_at IS NULL) OR (status = 'published' AND published_at IS NOT NULL) OR (status = 'cancelled' AND published_at IS NOT NULL AND cancelled_at IS NOT NULL AND cancellation_reason IS NOT NULL) OR (status = 'completed' AND published_at IS NOT NULL AND completed_at IS NOT NULL))`

Bỏ khỏi v1.2: `ck_events_speaker_required` (gỡ ở M1 để Admin publish được khi chưa có Speaker), cột `speaker_id`, FK của nó và `ix_events_speaker_starts_at` (gỡ ở M5).

Index:

- `ix_events_status_starts_at (status, starts_at)`: danh sách công khai mặc định và lọc theo trạng thái
- `ix_events_created_by (created_by)`
- `ix_events_published_ends_at (ends_at) WHERE status = 'published'`: task `complete_past_events`
- Tìm kiếm `q` theo tiêu đề dùng `ILIKE` trong MVP (quét tuần tự trên tập đã lọc theo status). Thêm `pg_trgm` khi số event đủ lớn (Q10).

Các quy tắc phụ thuộc thời gian hiện tại (`starts_at > now` khi tạo hoặc publish) không đặt được trong CHECK; chúng nằm ở service.

**Quy tắc thời gian của từng hạn** (service, dùng đồng hồ ứng dụng; không có cột riêng cho hạn rút đơn):

| Hành động | Điều kiện về thời gian | Cột liên quan |
|---|---|---|
| Đăng ký tham dự | `now < coalesce(registration_closes_at, starts_at)` | `registration_closes_at` |
| Hủy đăng ký tham dự | `now < coalesce(cancellation_deadline, starts_at)` | `cancellation_deadline` |
| Tạo và sửa đơn trình bày | `speaker_applications_enabled` và `now < coalesce(speaker_application_closes_at, starts_at)` | `speaker_application_closes_at` |
| Tải lên, thay, xóa tệp trình bày | `now < coalesce(speaker_materials_closes_at, starts_at)` | `speaker_materials_closes_at` |
| Rút đơn (kể cả đơn đã duyệt) | `now < starts_at` | `starts_at` |
| Duyệt đơn | `starts_at > now`; có thể sau hạn nộp đơn | `starts_at` |

**Bất biến của hai bộ đếm.** `events.registered_count = COUNT(*) FROM event_participations WHERE event_id = events.id AND participation_type = 'attendee' AND status = 'registered'` và `events.approved_speaker_count = COUNT(*) ... WHERE participation_type = 'speaker' AND status = 'approved'`. Chỉ service `registrations` đổi bộ đếm thứ nhất và chỉ service `submissions` đổi bộ đếm thứ hai, luôn trong cùng transaction với thay đổi dòng tham gia, bằng biểu thức SQL. Admin không sửa trực tiếp hai cột này qua API (mass assignment bị chặn, 7.12). Đối soát ở 19.3.

**Chuyển đổi (cột `speaker_id`).** Các bước xếp theo expand/contract, mỗi bước không mất dữ liệu (chi tiết 6.13.3):

| Bước | Pha | Nội dung |
|---|---|---|
| Expand | M1 | Thêm năm cột mới với default an toàn (`speaker_applications_enabled = true`, hai hạn NULL, `max_speakers` NULL, `approved_speaker_count = 0`); thay `ck_events_deadlines`; thêm hai CHECK mới; **gỡ** `ck_events_speaker_required` |
| Backfill | M2 | Với mọi event **không phải `draft`** có `speaker_id`: tạo bản ghi tham gia `speaker` + `approved` và một dòng `speaker_submissions`, đặt `approved_speaker_count = 1`. Event `draft` không backfill, được liệt kê trong báo cáo migration (Q40) |
| Freeze | M2 | Không còn code nào ghi `speaker_id`; cột chỉ còn để đối chiếu |
| Contract | M5 | Drop `ix_events_speaker_starts_at`, FK và cột `speaker_id`, chỉ khi truy vấn kiểm chứng ở 19.3 trả rỗng, cột đã được xuất ra tệp kèm số dòng và checksum, và mỗi ca bỏ qua hoặc draft có quyết định ký duyệt (16.3.3) |

### 6.5. Bảng `event_participations`

**Hiện trạng v1.2.** Bảng `event_registrations` (migration `m20261225_000001_event_registrations`) chỉ biểu diễn đăng ký Attendee, có `uq_event_registrations_event_user UNIQUE (event_id, user_id)` (mỗi user đúng một dòng mỗi event, đăng ký lại sau khi hủy dùng `INSERT ... ON CONFLICT ... DO UPDATE ... WHERE status = 'cancelled'`, hàm `upsert_registered`).

**Đích v1.3.** Một bảng duy nhất cho "ai tham gia event nào, theo cách nào, ở trạng thái nào", gồm cả Attendee và Speaker. Dữ liệu riêng của Speaker (chủ đề, quyết định duyệt) nằm ở bảng liên quan `speaker_submissions` (6.6).

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | `uq_event_participations_pid`. Là `registration_id` của API đăng ký tham dự (bản ghi `attendee`). Đơn trình bày dùng `speaker_submissions.pid` làm `submission_id` (6.6), không lộ pid của bản ghi tham gia loại `speaker` |
| `event_id` | `bigint` | NOT NULL | — | FK `events(id)` RESTRICT |
| `user_id` | `bigint` | NOT NULL | — | FK `users(id)` RESTRICT |
| `participation_type` | `varchar(16)` | NOT NULL | — (không default) | `attendee`, `speaker` |
| `status` | `varchar(16)` | NOT NULL | — (không default) | `attendee`: `registered`, `cancelled`. `speaker`: `pending`, `approved`, `rejected`, `withdrawn` |
| `registered_at` | `timestamptz` | NOT NULL | `now()` | Thời điểm bản ghi trở thành hoạt động: đăng ký hoặc kích hoạt lại (Attendee), nộp đơn (Speaker) |
| `cancelled_at` | `timestamptz` | NULL | — | Đặt khi `status` thành `cancelled` hoặc `withdrawn` |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

Constraints:

- `uq_event_participations_pid UNIQUE (pid)`
- `ck_event_participations_type CHECK (participation_type IN ('attendee','speaker'))`
- `ck_event_participations_status CHECK ((participation_type = 'attendee' AND status IN ('registered','cancelled')) OR (participation_type = 'speaker' AND status IN ('pending','approved','rejected','withdrawn')))`: ghép cặp loại với trạng thái hợp lệ.
- `ck_event_participations_cancel CHECK ((status IN ('cancelled','withdrawn')) = (cancelled_at IS NOT NULL))`
- `uq_event_participations_id_type UNIQUE (id, participation_type)`: đích của khóa ngoại ghép `fk_speaker_submissions_participation` (6.6), để DB chặn một đơn trình bày trỏ vào bản ghi `attendee`. Vì `id` đã duy nhất, ràng buộc này không bao giờ bị vi phạm khi chèn; hệ quả là `participation_type` của bản ghi đã có đơn không đổi được (FK `NO ACTION` khi cập nhật).

Index:

- `uq_event_participations_active UNIQUE (event_id, user_id) WHERE status IN ('registered','pending','approved')`: **một loại tham gia hoạt động mỗi user mỗi event**, tức không thể vừa là Attendee vừa là Speaker đang hoạt động, và không thể có hai đơn trình bày đang hoạt động, kể cả khi hai request chạy đồng thời.
- `ix_event_participations_user_registered (user_id, registered_at DESC)`: "tham gia của tôi"
- `ix_event_participations_event_type_status (event_id, participation_type, status, registered_at)`: danh sách người tham dự, hàng đợi duyệt, chương trình công khai

Trạng thái "hoạt động" là `registered`, `pending`, `approved`. Trạng thái kết thúc là `cancelled`, `rejected`, `withdrawn`; một bản ghi kết thúc không bao giờ quay về hoạt động, ngoại lệ duy nhất là **kích hoạt lại đăng ký Attendee** (bên dưới).

**Quy tắc kích hoạt lại (giữ hành vi v1.2).** Trong transaction đăng ký, sau khi khóa event và khóa các dòng của (event, user): nếu user có dòng `attendee` ở `cancelled` cho event này thì dòng đó được kích hoạt lại (cùng `pid`, `registered_at = now()`, `cancelled_at = NULL`); nếu không thì chèn dòng mới. Không dùng `ON CONFLICT` (chỉ mục unique nay là partial); partial unique index là lưới an toàn. Mỗi (event, user) có tối đa một dòng `attendee`. Dòng `speaker` thì sinh dòng mới cho mỗi lần nộp đơn sau khi dòng trước đã `rejected` hoặc `withdrawn`.

**Chỉ tồn tại với event không phải `draft`** (quy tắc service, M2 cũng tuân theo): nhờ vậy xóa cứng event `draft` không bao giờ vướng FK.

**So sánh hai phương án mô hình tham gia**

| Tiêu chí | Phương án A: `event_participations` + `speaker_submissions` (**chọn**) | Phương án B: `event_registrations` + bảng đơn trình bày riêng theo event + cơ chế liên bảng |
|---|---|---|
| Đơn giản | Một bảng cho "ai tham gia event nào, trạng thái gì"; một bảng thêm cho nội dung chủ đề | Hai vòng đời song song, cộng thêm cơ chế thứ ba (trigger, bảng khóa phụ hoặc kiểm tra ở ứng dụng) cho quy tắc khác loại |
| Toàn vẹn tham chiếu | Đơn → bản ghi tham gia → event / người dùng, mọi FK `RESTRICT`; khóa ngoại ghép `(participation_id, participation_type)` bảo đảm đơn chỉ trỏ vào bản ghi `speaker` | Hai chuỗi FK; quy tắc khác loại không biểu diễn được bằng FK hay UNIQUE |
| Ràng buộc duy nhất | Một partial unique index `uq_event_participations_active` bảo đảm cả "một loại tham gia hoạt động mỗi user mỗi event" lẫn "một đơn hoạt động" ngay tại DB | Mỗi bảng tự có unique; "không đồng thời hoạt động ở cả hai" cần trigger hoặc chỉ kiểm tra ở ứng dụng dưới khóa event |
| Vòng đời | Trạng thái theo loại trong một cột `status`, ghép cặp bằng `ck_event_participations_status` | Enum riêng, đơn giản hơn ở từng bảng |
| Sức chứa | Chỉ `attendee` + `registered` được đếm; cùng bộ đếm `events.registered_count` | Như nhau |
| Chuyển loại | Dòng mới của loại kia sau khi dòng cũ rời trạng thái hoạt động; partial unique index cộng khóa dòng event làm việc này không có race | Chạm hai bảng trong một transaction; tính đúng phụ thuộc mọi code path đều kiểm tra bảng kia |
| Hiệu quả truy vấn | "Tham gia của tôi", danh sách người tham dự, hàng đợi duyệt: một bảng có index | Phải `UNION` hai bảng cho "tham gia của tôi" |
| Mở rộng | Loại tham gia mới (ví dụ tình nguyện viên) chỉ cần sửa CHECK | Mỗi loại một bảng mới |

Quyết định: phương án A (ADR-018). Đây là phương án duy nhất để bất biến lõi (một tham gia hoạt động mỗi user mỗi event, xuyên loại) do ràng buộc của PostgreSQL bảo đảm thay vì chỉ do kiểm tra ở ứng dụng, đồng thời giữ nguyên cơ chế Attendee đã được kiểm chứng (khóa dòng event + counter + CHECK, ADR-011). Phương án A được hiện thực bằng cách **đổi tên và mở rộng `event_registrations` tại chỗ**, nên `id`, `pid`, trạng thái, timestamp và `registered_count` hiện có được giữ nguyên mà không phải sao chép dữ liệu. Phương án "tạo bảng mới, backfill, đọc kép, rồi drop" bị loại ở ADR-023: nhiều bước hơn, có rủi ro lệch dữ liệu, không có lợi ích khi chưa có triển khai production.

**Trạng thái hiệu lực** (suy ra khi đọc, không lưu):

| `participation_type` | `status` | `events.status` | Hiển thị cho người dùng |
|---|---|---|---|
| `attendee` | `registered` | `published` | Đã đăng ký |
| `attendee` | `registered` | `cancelled` | Event đã hủy (`event_cancelled`) |
| `attendee` | `registered` | `completed` | Đã kết thúc (`event_completed`) |
| `attendee` | `cancelled` | bất kỳ | Đã hủy đăng ký |
| `speaker` | `pending`, `approved` | `published` | Chờ duyệt, Đã duyệt |
| `speaker` | `pending`, `approved` | `cancelled` | Event đã hủy (`event_cancelled`) |
| `speaker` | `pending`, `approved` | `completed` | Đã kết thúc (`event_completed`) |
| `speaker` | `rejected`, `withdrawn` | bất kỳ | Bị từ chối, Đã rút |

Hủy hoặc hoàn thành event **không** sửa các dòng tham gia và không đổi hai bộ đếm; chỉ trạng thái hiệu lực đổi.

**Chuyển đổi (M1).** Đổi tên tại chỗ, dừng API và worker trong lúc chạy `db migrate` (đổi tên không tương thích ngược). Trình tự và ánh xạ tên:

| Đối tượng v1.2 | Đối tượng đích v1.3 | Thao tác |
|---|---|---|
| Bảng `event_registrations` | `event_participations` | `RENAME TO` |
| (chưa có) `participation_type` | `participation_type varchar(16) NOT NULL` | `ADD COLUMN ... DEFAULT 'attendee'` để điền, rồi `DROP DEFAULT` |
| `status DEFAULT 'registered'` | `status` không default | `DROP DEFAULT` |
| `uq_event_registrations_pid` | `uq_event_participations_pid` | Đổi tên |
| `ck_event_registrations_status` | `ck_event_participations_status` (ghép cặp loại) | Drop và tạo lại; mọi dòng hiện có là `attendee` + `registered`/`cancelled` nên hợp lệ |
| `ck_event_registrations_cancel` | `ck_event_participations_cancel` (thêm `withdrawn`) | Drop và tạo lại; tương đương trên dữ liệu hiện có |
| (chưa có) | `ck_event_participations_type` | Tạo mới |
| (chưa có) | `uq_event_participations_id_type` | Tạo mới, trước khi tạo `speaker_submissions` (đích của FK ghép); luôn hợp lệ vì `id` đã duy nhất |
| `uq_event_registrations_event_user` | `uq_event_participations_active` (partial) | Tạo index mới **trước**, rồi drop unique cũ, trong cùng transaction |
| `ix_event_registrations_user_registered` | `ix_event_participations_user_registered` | Đổi tên |
| `ix_event_registrations_event_status` | `ix_event_participations_event_type_status` | Tạo mới, drop index cũ |
| Tên khóa chính và FK sinh tự động (`event_registrations_pkey`, ...) | Tên theo quy ước 6.1 | Đổi tên cho nhất quán (không ảnh hưởng `AppError`) |

Kiểm chứng ngay sau M1 (19.3): số dòng, `pid` và `id` không đổi; `registered_count` của từng event vẫn bằng số dòng `attendee` ở `registered`. Sau M1, `deploy/postgres/harden.sql` phải đổi `event_registrations` thành `event_participations` (câu `REVOKE DELETE` hiện tại sẽ lỗi vì bảng cũ không còn), và áp dụng cùng `REVOKE DELETE` cho các bảng mới không bao giờ bị xóa (6.12).

### 6.6. Bảng `speaker_submissions`

**Hiện trạng v1.2.** Không có. Thứ gần nhất là `speaker_applications` (đơn toàn cục xin trở thành Speaker, không gắn event, không có chủ đề). Hai thứ không ánh xạ được với nhau, vì đơn v1.2 không biết event nào (6.13.2).

**Đích v1.3.** Mỗi đơn trình bày thuộc **đúng một event và một người dùng** thông qua bản ghi tham gia 1:1 của nó. Bảng này chỉ giữ nội dung và quyết định duyệt; **không có cột trạng thái** (trạng thái là `event_participations.status`, 6.2.3). Tên Speaker lấy từ `users.name` của người nộp, không lưu lại.

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | `uq_speaker_submissions_pid`; là `submission_id` của API (7.10, 8.8) |
| `participation_id` | `bigint` | NOT NULL | — | Cùng `participation_type` tạo FK ghép `fk_speaker_submissions_participation` tới `event_participations (id, participation_type)` RESTRICT; `uq_speaker_submissions_participation` |
| `participation_type` | `varchar(16)` | NOT NULL | `'speaker'` | Luôn `speaker` (`ck_speaker_submissions_type`); chỉ tồn tại để FK ghép bắt DB từ chối đơn trỏ vào bản ghi `attendee`. Không lộ ra API |
| `topic_title` | `varchar(200)` | NOT NULL | — | Bắt buộc, 3–200 ký tự. Công khai khi đã duyệt |
| `topic_description` | `text` | NULL | — | Tối đa 5000 ký tự. Công khai khi đã duyệt |
| `speaker_bio` | `text` | NULL | — | Tối đa 2000 ký tự. Công khai khi đã duyệt |
| `tags` | `text[]` | NOT NULL | `'{}'` | Danh mục hoặc thẻ, tối đa 10; mỗi thẻ 2–50 ký tự (app). Công khai khi đã duyệt |
| `estimated_duration_minutes` | `integer` | NULL | — | 5–480. Công khai khi đã duyệt |
| `notes_to_admin` | `text` | NULL | — | Tối đa 2000 ký tự. **Riêng tư**: chủ đơn và Admin |
| `submitted_at` | `timestamptz` | NOT NULL | `now()` | Thời điểm nộp đơn |
| `reviewed_by` | `bigint` | NULL | — | FK `users(id)` RESTRICT. Admin ra quyết định; NULL với dòng backfill ở M2 |
| `reviewed_at` | `timestamptz` | NULL | — | Thời điểm duyệt hoặc từ chối |
| `review_note` | `text` | NULL | — | 1–1000 ký tự. Bắt buộc khi từ chối; chủ đơn xem được như phản hồi |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

Constraints:

- `uq_speaker_submissions_pid UNIQUE (pid)`
- `uq_speaker_submissions_participation UNIQUE (participation_id)`: một đơn cho mỗi bản ghi tham gia. Cùng với `uq_event_participations_active`, MVP có đúng **một đơn hoạt động mỗi user mỗi event**.
- `ck_speaker_submissions_type CHECK (participation_type = 'speaker')`
- `fk_speaker_submissions_participation FOREIGN KEY (participation_id, participation_type) REFERENCES event_participations (id, participation_type) ON DELETE RESTRICT`: khóa ngoại ghép thay cho FK một cột; DB từ chối (SQLSTATE `23503`) mọi đơn trỏ vào bản ghi `attendee` và mọi lệnh đổi `participation_type` của bản ghi đã có đơn.
- `ck_speaker_submissions_lengths CHECK (char_length(topic_title) BETWEEN 3 AND 200 AND (topic_description IS NULL OR char_length(topic_description) <= 5000) AND (speaker_bio IS NULL OR char_length(speaker_bio) <= 2000) AND (notes_to_admin IS NULL OR char_length(notes_to_admin) <= 2000) AND (review_note IS NULL OR char_length(review_note) BETWEEN 1 AND 1000) AND cardinality(tags) <= 10)`
- `ck_speaker_submissions_duration CHECK (estimated_duration_minutes IS NULL OR estimated_duration_minutes BETWEEN 5 AND 480)`
- `ck_speaker_submissions_review CHECK (reviewed_by IS NULL OR reviewed_at IS NOT NULL)`: có người duyệt thì phải có thời điểm; thời điểm không kèm người duyệt chỉ hợp lệ với dòng backfill của M2.

Không thêm index ngoài hai unique trên: hàng đợi duyệt và chương trình công khai đi qua `ix_event_participations_event_type_status` rồi nối theo `uq_speaker_submissions_participation`; `reviewed_by` không cần index vì `users` không bị xóa.

**Quy tắc chéo bảng.** Do DB giữ: mọi `speaker_submissions` trỏ tới dòng tham gia loại `speaker` (FK ghép `fk_speaker_submissions_participation`). Do service giữ và 19.3 đối soát (không biểu diễn được bằng CHECK hay FK): dòng tham gia `approved` hoặc `rejected` ⇒ `reviewed_at IS NOT NULL`; `rejected` ⇒ `review_note IS NOT NULL`; mọi dòng tham gia `speaker` có đúng một dòng `speaker_submissions` (chiều này cần ràng buộc trì hoãn hoặc trigger, không dùng ở MVP); `speaker_submissions` chỉ tạo cùng transaction với dòng tham gia của nó.

**Dữ liệu công khai và riêng tư:**

| Trường | Chương trình công khai (API-16) | Chủ đơn | Admin |
|---|---|---|---|
| `topic_title`, `topic_description`, `tags`, `estimated_duration_minutes`, `speaker_bio`, tên Speaker (`users.name`), `users.pid` | Chỉ khi bản ghi tham gia `approved` và event không phải `draft` | Có | Có |
| `notes_to_admin`, `review_note`, `reviewed_by`, `reviewed_at`, trạng thái, tệp | Không bao giờ | Có | Có |
| Email người nộp | Không bao giờ | Có (của chính mình) | Có |

Truy vấn tham chiếu cho chương trình công khai (không khóa):

```sql
SELECT s.pid AS submission_id, s.topic_title, s.topic_description, s.tags,
       s.estimated_duration_minutes, u.pid AS speaker_pid, u.name, s.speaker_bio
  FROM event_participations p
  JOIN speaker_submissions s ON s.participation_id = p.id
  JOIN users u ON u.id = p.user_id
 WHERE p.event_id = $1 AND p.participation_type = 'speaker' AND p.status = 'approved'
 ORDER BY s.reviewed_at, s.id;
```

**Nhiều chủ đề cho một Speaker (không làm trong MVP).** Khi Product chấp thuận (Q33), chỉ cần: bỏ `uq_speaker_submissions_participation`, thêm cột trạng thái duyệt cho từng đơn, và coi trạng thái của bản ghi tham gia là giá trị tổng hợp. Không thêm gì từ bây giờ.

**Chuyển đổi: tương ứng khái niệm giữa `speaker_applications` (Hiện trạng v1.2) và `speaker_submissions` (không migrate dữ liệu):**

| `speaker_applications` (Hiện trạng v1.2) | `speaker_submissions` (Đích v1.3) |
|---|---|
| `headline`, `motivation` | Không có tương ứng trực tiếp; `topic_title` và `notes_to_admin` phục vụ mục đích gần nhất |
| `bio` | `speaker_bio` (tối đa 2000 ký tự, tùy chọn) |
| `expertise` | `tags` (tối đa 10 thẻ, tùy chọn) |
| `links` | Bỏ, không có tương ứng |
| `status`, `reviewed_by`, `reviewed_at`, `review_note` | Trạng thái nằm ở `event_participations.status`; ba cột còn lại giữ cùng tên |

### 6.7. Bảng `speaker_submission_files`

**Hiện trạng v1.2.** Không có.

**Đích v1.3.** Metadata và quyền sở hữu của tệp trình bày. Nhị phân nằm ở object storage riêng tư (4.5). Mỗi đơn có tối đa một tệp `active` (tệp hiện hành) và tối đa một tệp `pending` (đang tải lên). Tạo ở Phase M4.

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | `uq_speaker_submission_files_pid`; là `file_id` của API và cũng là phần cuối của `object_key` |
| `submission_id` | `bigint` | NOT NULL | — | FK `speaker_submissions(id)` RESTRICT |
| `uploaded_by` | `bigint` | NOT NULL | — | FK `users(id)` RESTRICT. Chủ đơn (service bảo đảm bằng chủ của bản ghi tham gia) |
| `object_key` | `varchar(255)` | NOT NULL | — | `submission-files/<file_pid>`, `uq_speaker_submission_files_object_key` |
| `original_filename` | `varchar(255)` | NOT NULL | — | Tên đã chuẩn hóa, chỉ để hiển thị |
| `file_kind` | `varchar(8)` | NOT NULL | — | `pdf`, `pptx` |
| `content_type` | `varchar(127)` | NOT NULL | — | Khớp `file_kind` |
| `declared_size_bytes` | `bigint` | NOT NULL | — | Kích thước người dùng khai báo ở bước init |
| `size_bytes` | `bigint` | NULL | — | Kích thước đã xác minh bằng `stat` ở bước complete |
| `status` | `varchar(16)` | NOT NULL | — | `pending`, `active`, `superseded`, `rejected`, `expired`, `deleted` |
| `upload_expires_at` | `timestamptz` | NOT NULL | — | Hết hạn của URL PUT (`created_at + upload_url_ttl_seconds`) |
| `completed_at` | `timestamptz` | NULL | — | Thời điểm chuyển `active` |
| `ended_at` | `timestamptz` | NULL | — | Thời điểm rời `pending` / `active` |
| `rejection_reason` | `varchar(64)` | NULL | — | `file_too_large`, `file_size_mismatch`, `file_signature_mismatch`, `file_missing` |
| `object_deleted_at` | `timestamptz` | NULL | — | Thời điểm cleanup đã xóa object khỏi storage |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

Constraints:

- `uq_speaker_submission_files_pid UNIQUE (pid)`
- `uq_speaker_submission_files_object_key UNIQUE (object_key)`
- `ck_speaker_submission_files_kind CHECK (file_kind IN ('pdf','pptx'))`
- `ck_speaker_submission_files_content_type CHECK ((file_kind = 'pdf' AND content_type = 'application/pdf') OR (file_kind = 'pptx' AND content_type = 'application/vnd.openxmlformats-officedocument.presentationml.presentation'))`
- `ck_speaker_submission_files_status CHECK (status IN ('pending','active','superseded','rejected','expired','deleted'))`
- `ck_speaker_submission_files_sizes CHECK (declared_size_bytes BETWEEN 1 AND 104857600 AND (size_bytes IS NULL OR size_bytes BETWEEN 1 AND 104857600))`: trần cứng 100 MB; giới hạn cấu hình thấp hơn nằm ở `settings.submission_files.max_size_bytes` (13.4).
- `ck_speaker_submission_files_active CHECK (status <> 'active' OR (completed_at IS NOT NULL AND size_bytes IS NOT NULL))`
- `ck_speaker_submission_files_ended CHECK ((status IN ('pending','active')) = (ended_at IS NULL))`
- `ck_speaker_submission_files_rejection CHECK (status <> 'rejected' OR rejection_reason IS NOT NULL)`

Index:

- `uq_speaker_submission_files_one_active UNIQUE (submission_id) WHERE status = 'active'`: tối đa một tệp hiện hành mỗi đơn.
- `uq_speaker_submission_files_one_pending UNIQUE (submission_id) WHERE status = 'pending'`: tối đa một lần tải lên đang chờ mỗi đơn.
- `ix_speaker_submission_files_pending_expiry (upload_expires_at) WHERE status = 'pending'`: task cleanup hết hạn upload bỏ dở.
- `ix_speaker_submission_files_submission_created (submission_id, created_at)`: đếm số lần khởi tạo của một đơn trong 60 phút (`max_upload_inits_per_hour`, 4.5.3); cũng là index cho FK `submission_id`.
- `ix_speaker_submission_files_cleanup (ended_at) WHERE object_deleted_at IS NULL AND status IN ('superseded','rejected','expired','deleted')`: task cleanup chọn lô cần xóa object. Điều kiện xóa đầy đủ còn kèm `greatest(ended_at, upload_expires_at) <= now()` (4.5.6).

Bất biến và quyền sở hữu:

- Dòng được tạo (`pending`) và commit **trước** khi URL ký trước được cấp ("dòng trước, URL sau"); mọi object có thể tồn tại trong bucket đều có dòng.
- Chỉ chủ đơn tạo, hoàn tất, xóa tệp của đơn mình (`can_manage_own_submission_files`). Admin không tải lên thay, chỉ tải xuống tệp `active` (API-42).
- Chuyển trạng thái hợp lệ: `pending → active | rejected | expired | deleted`; `active → superseded | deleted`; trạng thái còn lại là kết thúc (4.5.3). Thay tệp (một `active` mới) và đổi `active` cũ sang `superseded` diễn ra trong một transaction nên không bao giờ có hai `active`; `uq_speaker_submission_files_one_active` là lưới an toàn (`23505` ánh xạ `upload_not_pending`).
- Dòng metadata không bị xóa khi object bị xóa; chỉ `object_deleted_at` được đặt (6.12).

**Chuyển đổi.** Bảng được tạo bằng migration riêng của Phase M4 (sau khi `speaker_submissions` đã có ở M1). Không có dữ liệu v1.2 nào phải chuyển vào bảng này.

### 6.8. Bảng `notification_preferences`

**Hiện trạng v1.2 và đích v1.3: không đổi.** Quyết định ở 10.13 và Q36: email quyết định duyệt (nếu được duyệt như một cải tiến riêng) sẽ là loại giao dịch không phụ thuộc bảng này; bảng này vẫn chỉ điều khiển thông báo tiếp thị `event_published`.

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `user_id` | `bigint` | NOT NULL | — | FK `users(id)` `ON DELETE CASCADE` |
| `notification_type` | `varchar(64)` | NOT NULL | — | MVP: `event_published` |
| `email_enabled` | `boolean` | NOT NULL | `false` | |
| `consented_at` | `timestamptz` | NULL | — | Thời điểm bật gần nhất |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

- `uq_notification_preferences_user_type UNIQUE (user_id, notification_type)`
- `ck_notification_preferences_type CHECK (notification_type IN ('event_published'))`. Thêm loại mới (`registration_confirmation`, `event_reminder`, `event_updated`, `event_cancelled`) bằng migration sửa CHECK.
- `ix_notification_preferences_recipients (notification_type, user_id) WHERE email_enabled = true`: chọn người nhận khi fan-out
- Không có dòng nghĩa là **chưa đồng ý** (opt-in). Email giao dịch (xác minh, reset mật khẩu) không phụ thuộc bảng này.

### 6.9. Bảng `outbox_events`

**Hiện trạng v1.2 và đích v1.3: không đổi** (cơ chế transactional outbox, lease có fencing token, fan-out theo keyset giữ nguyên, 10.3 đến 10.5).

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `event_type` | `varchar(64)` | NOT NULL | — | MVP: `event.published` |
| `aggregate_type` | `varchar(64)` | NOT NULL | — | `event` |
| `aggregate_id` | `bigint` | NOT NULL | — | Không đặt FK (đa hình) |
| `dedupe_key` | `varchar(255)` | NOT NULL | — | `event.published:<event_id>` |
| `payload` | `jsonb` | NOT NULL | `'{}'` | Tối thiểu (`event_pid`); worker đọc lại dữ liệu mới nhất từ DB |
| `status` | `varchar(16)` | NOT NULL | `'pending'` | `pending`, `processing`, `processed`, `failed` |
| `attempts` | `integer` | NOT NULL | `0` | Số lần **claim** thành công (kể cả lần claim lại sau khi lease hết hạn). Có thẩm quyền về giới hạn số lần thử |
| `available_at` | `timestamptz` | NOT NULL | `now()` | Thời điểm sớm nhất được claim khi `pending`. Đặt theo backoff khi lỗi tạm thời |
| `queued_at` | `timestamptz` | NULL | — | Lần gần nhất sweep đã enqueue job cho dòng này; dùng để không enqueue lặp mỗi chu kỳ |
| `lease_token` | `uuid` | NULL | — | Fencing token, sinh mới mỗi lần claim. Chỉ worker giữ token khớp mới được ghi |
| `lease_expires_at` | `timestamptz` | NULL | — | Lease hết hạn lúc này; được gia hạn ở đầu mỗi lô fan-out |
| `fanout_upper_bound` | `bigint` | NULL | — | `max(users.id)` mà transaction publish nhìn thấy. **Giới hạn ID** cố định của phạm vi duyệt, bảo đảm fan-out kết thúc; không phải ranh giới commit (10.5.1). NULL với loại outbox không fan-out |
| `fanout_cursor` | `bigint` | NOT NULL | `0` | `user_id` lớn nhất đã được duyệt trong các lô **đã commit** (checkpoint) |
| `recipients_created` | `integer` | NOT NULL | `0` | Số bản ghi `email_notifications` đã tạo (quan sát tiến độ) |
| `processed_at` | `timestamptz` | NULL | — | |
| `failed_at` | `timestamptz` | NULL | — | |
| `last_error` | `text` | NULL | — | Đã làm sạch, cắt 1000 ký tự |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

- `uq_outbox_events_dedupe_key UNIQUE (dedupe_key)`: publish hai lần không tạo hai yêu cầu thông báo.
- `ck_outbox_events_status CHECK (status IN ('pending','processing','processed','failed'))`
- `ck_outbox_events_type CHECK (event_type IN ('event.published'))`
- `ck_outbox_events_fanout_bound CHECK (event_type <> 'event.published' OR fanout_upper_bound IS NOT NULL)`
- `ck_outbox_events_lease CHECK ((status = 'processing') = (lease_token IS NOT NULL AND lease_expires_at IS NOT NULL))`: chỉ dòng `processing` có lease, và dòng `processing` luôn có lease.
- `ck_outbox_events_terminal CHECK ((status <> 'processed' OR processed_at IS NOT NULL) AND (status <> 'failed' OR failed_at IS NOT NULL))`
- `ck_outbox_events_counters CHECK (attempts >= 0 AND fanout_cursor >= 0 AND recipients_created >= 0)`
- `ix_outbox_events_pending_due (available_at) WHERE status = 'pending'`: sweep tìm việc đến hạn
- `ix_outbox_events_lease (lease_expires_at) WHERE status = 'processing'`: sweep tìm lease hết hạn

Vòng đời và ý nghĩa từng cột trong mục 10.4. Event được publish khi chưa có Speaker nào vẫn ghi đúng một dòng outbox (`dedupe_key = event.published:<event_id>`).

### 6.10. Bảng `email_notifications`

**Hiện trạng v1.2 và đích v1.3: không đổi ở lõi.** Mỗi dòng là một email cho một người nhận. Bảng vừa là sổ theo dõi trạng thái, vừa là khóa idempotency, vừa là nơi giữ lịch retry.

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `pid` | `uuid` | NOT NULL | `gen_random_uuid()` khi fan-out | `uq_email_notifications_pid` |
| `notification_type` | `varchar(64)` | NOT NULL | — | `event_published` |
| `user_id` | `bigint` | NOT NULL | — | FK `users(id)` RESTRICT |
| `event_id` | `bigint` | NULL | — | FK `events(id)` RESTRICT |
| `outbox_event_id` | `bigint` | NULL | — | FK `outbox_events(id)` `ON DELETE SET NULL` |
| `recipient_email` | `varchar(320)` | NOT NULL | — | Snapshot tại lúc fan-out; worker dùng email hiện tại của user khi gửi |
| `dedupe_key` | `varchar(255)` | NOT NULL | — | `event_published:<event_id>:<user_id>` |
| `status` | `varchar(16)` | NOT NULL | `'pending'` | `pending`, `sending`, `sent`, `failed`, `skipped` |
| `attempts` | `integer` | NOT NULL | `0` | Số lần claim thành công; có thẩm quyền về giới hạn số lần thử |
| `available_at` | `timestamptz` | NOT NULL | `now()` | Thời điểm sớm nhất được claim khi `pending`; đặt theo backoff khi lỗi tạm thời |
| `queued_at` | `timestamptz` | NULL | — | Lần enqueue job gần nhất (fan-out hoặc sweep). NULL nghĩa là cần sweep enqueue khi đến hạn |
| `lease_token` | `uuid` | NULL | — | Fencing token của lần claim hiện tại |
| `lease_expires_at` | `timestamptz` | NULL | — | Lease hết hạn lúc này |
| `send_started_at` | `timestamptz` | NULL | — | Đặt khi revalidate ngay trước SMTP; xóa khi kết quả SMTP đã biết (lỗi xác định). Còn giá trị trên một dòng chưa `sent` nghĩa là kết quả lần gửi trước **không xác định** (crash hoặc timeout), lần gửi kế có thể trùng (10.8) |
| `sent_at` | `timestamptz` | NULL | — | Provider đã chấp nhận (SMTP 250) |
| `failed_at` | `timestamptz` | NULL | — | |
| `skipped_reason` | `varchar(64)` | NULL | — | `opted_out`, `user_inactive`, `event_not_published` |
| `last_error_code` | `varchar(64)` | NULL | — | `smtp_transient`, `smtp_permanent`, `timeout`, `invalid_address`, `render_error`, `prepare_timeout`, `lease_expired`, `outcome_unknown` |
| `last_error` | `text` | NULL | — | Đã làm sạch, cắt 1000 ký tự, không chứa credential |
| `message_id` | `varchar(255)` | NULL | — | `Message-ID` do app sinh, ổn định qua các lần thử |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

- `uq_email_notifications_dedupe_key UNIQUE (dedupe_key)`
- `ck_email_notifications_status CHECK (status IN ('pending','sending','sent','failed','skipped'))`
- `ck_email_notifications_type CHECK (notification_type IN ('event_published'))`
- `ck_email_notifications_lease CHECK ((status = 'sending') = (lease_token IS NOT NULL AND lease_expires_at IS NOT NULL))`
- `ck_email_notifications_fields CHECK ((status <> 'sent' OR sent_at IS NOT NULL) AND (status <> 'failed' OR failed_at IS NOT NULL) AND (status <> 'skipped' OR skipped_reason IS NOT NULL) AND attempts >= 0)`
- `ix_email_notifications_pending_due (available_at) WHERE status = 'pending'`: sweep tìm việc đến hạn
- `ix_email_notifications_lease (lease_expires_at) WHERE status = 'sending'`: sweep tìm lease hết hạn
- `ix_email_notifications_event_status (event_id, status)`: thống kê theo event
- `ix_email_notifications_failed (failed_at DESC) WHERE status = 'failed'`: trang admin
- `ix_email_notifications_user_created (user_id, created_at DESC)`

Email xác minh và reset mật khẩu **không** ghi vào bảng này; chúng đi qua `AuthEmailWorker` (10.4.6), trạng thái nằm ở `pg_loco_queue` và log (Q12).

**Mở rộng tùy chọn cho Q36 (không thuộc DDL lõi, chỉ khi Product duyệt email quyết định).** Một migration riêng mở rộng `ck_outbox_events_type` thêm `speaker_submission.reviewed`, `ck_email_notifications_type` thêm `speaker_submission_reviewed`; `dedupe_key` có dạng `speaker_submission_reviewed:<submission_id>:<status>`; người nhận duy nhất là người nộp đơn, không fan-out nên `fanout_upper_bound` NULL (được `ck_outbox_events_fanout_bound` cho phép với loại khác `event.published`). Không thêm cột nào.

**Ghi chú lịch sử.** Thiết kế v1.1 dự định thay nội dung hai migration dự kiến `m20261201_000007_outbox_events` và `m20261201_000008_email_notifications`. **Hiện trạng v1.2:** cả ba bảng thông báo nằm trong một migration `m20261230_000001_notifications`, không có cột `locked_at`, và đã có các cột lease, `queued_at`, `available_at`, `send_started_at`, `fanout_upper_bound`, `fanout_cursor`, `recipients_created`, `failed_at` cùng các CHECK và index ở trên. Không có việc gì phải làm cho các bảng này trong v1.3.

### 6.11. Phân tích đồng thời: sức chứa, loại tham gia và giới hạn Speaker

#### 6.11.1. Đăng ký tham dự và kiểm soát sức chứa (giữ nguyên, ADR-011)

**Vấn đề.** Cách làm "đếm, so với capacity, rồi insert" sai dưới `READ COMMITTED`: hai transaction cùng đọc `count = capacity - 1`, cùng insert, và event vượt sức chứa. Unique constraint chỉ chặn trùng người, không chặn vượt số lượng.

**Phương án đã so sánh**

| Phương án | Cách làm | Ưu | Nhược |
|---|---|---|---|
| A. Khóa dòng event (**chọn**) | `SELECT ... FROM events WHERE id = $1 FOR UPDATE`, kiểm tra trong Rust, insert, tăng counter | Đúng, dễ đọc, trả được mã lỗi cụ thể (full, closed, cancelled), cùng một khóa phục vụ cả hủy đăng ký và sửa capacity | Tuần tự hóa đăng ký trên cùng event |
| B. Update có điều kiện | `UPDATE events SET registered_count = registered_count + 1 WHERE id = $1 AND status = 'published' AND registered_count < capacity RETURNING ...` | Một câu lệnh, ít round-trip | Khi trả 0 dòng phải truy vấn thêm để biết lý do; vẫn khóa dòng như A |
| C. `SERIALIZABLE` + retry | Đếm và insert trong tx serializable | Không cần counter | Phải retry `40001`, khó dự đoán khi tải cao |
| D. Advisory lock theo event | `pg_advisory_xact_lock(event_id)` | Linh hoạt | Dễ quên ở một code path, khóa không gắn với dữ liệu |

**Thiết kế chọn: A + counter + CHECK.** Chỉ bản ghi `attendee` ở `registered` tiêu thụ `events.capacity`. Bản ghi `speaker` (`pending` hay `approved`) không tiêu thụ sức chứa (Q35, mặc định không). Trình tự trong một transaction (Đích v1.3):

```sql
BEGIN;
SET LOCAL lock_timeout = '3s';

-- 1. Khóa event (luôn khóa event TRƯỚC mọi bảng con ở mọi code path)
SELECT id, status, capacity, registered_count, starts_at, registration_closes_at
FROM events WHERE pid = $event_pid FOR UPDATE;
-- service: status = 'published'? now < coalesce(registration_closes_at, starts_at)?

-- 2. Khóa các dòng tham gia hiện có của (event, user)
SELECT id, participation_type, status FROM event_participations
WHERE event_id = $event_id AND user_id = $user_id ORDER BY id FOR UPDATE;
-- service: có dòng attendee 'registered'          -> already_registered
--          có dòng speaker 'pending' hoặc 'approved' -> participation_conflict
--          registered_count >= capacity               -> event_full

-- 3a. Có dòng attendee 'cancelled': kích hoạt lại (giữ pid)
UPDATE event_participations
   SET status = 'registered', registered_at = now(), cancelled_at = NULL, updated_at = now()
 WHERE id = $cancelled_attendee_id;
-- 3b. Chưa có dòng attendee: tạo mới
INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at)
VALUES ($pid, $event_id, $user_id, 'attendee', 'registered', now());
-- vi phạm uq_event_participations_active (23505) -> participation_conflict (lưới an toàn)

-- 4. Tăng bộ đếm bằng biểu thức SQL, không ghi đè giá trị đọc được
UPDATE events SET registered_count = registered_count + 1, updated_at = now()
WHERE id = $event_id;   -- vi phạm ck_events_registered_count_range -> event_full

COMMIT;
```

Hủy đăng ký dùng cùng thứ tự khóa (`events` rồi dòng tham gia), đổi dòng sang `cancelled` và giảm bộ đếm bằng `UPDATE ... SET registered_count = registered_count - 1 ... WHERE registered_count > 0`; 0 dòng bị ảnh hưởng nghĩa là bộ đếm đã lệch và trả `internal_server_error`, không phải `event_full`.

Vì sao đúng:

- **Nhiều người tranh suất cuối**: khóa dòng event buộc các transaction xếp hàng. Transaction sau đọc `registered_count` đã được transaction trước commit, nên thấy hết chỗ.
- **Một người gửi nhiều request đồng thời**: cũng xếp hàng trên khóa event. Request sau thấy dòng `registered` và trả `already_registered`. Nếu logic service bị lỗi, `uq_event_participations_active` vẫn chặn (trả `participation_conflict`).
- **Hủy đăng ký đồng thời với đăng ký**: hủy cũng khóa event trước rồi mới khóa dòng tham gia, nên thứ tự khóa đồng nhất và không deadlock.
- **Sửa capacity**: `PATCH` khóa event `FOR UPDATE`, từ chối nếu capacity mới `< registered_count`. Update chỉ ghi các cột đã thay đổi (ActiveModel với `Set`), **không bao giờ** ghi `registered_count` từ giá trị đọc trước đó.
- **Lưới an toàn**: `ck_events_registered_count_range` làm transaction thất bại nếu có code path nào bỏ qua kiểm tra.

Chi phí: mọi đăng ký vào cùng một event bị tuần tự hóa, mỗi transaction gồm vài câu lệnh ngắn. `lock_timeout = 3s` ngăn request treo; vượt ngưỡng trả `503 service_unavailable` kèm `Retry-After: 1`. **[Verify]** bằng load test ở Phase 6 với số người tranh suất dự kiến (Q1). Nếu không đạt, chuyển sang phương án B cho đường "còn chỗ" (cùng bất biến, ít round-trip hơn) trước khi nghĩ tới hàng đợi đăng ký. Vì các thao tác tham gia khác (nộp đơn, duyệt, rút đơn) cũng khóa `events`, chúng chia sẻ cùng chi phí tuần tự hóa; số lượng của chúng nhỏ hơn đăng ký tham dự nhiều lần nên không đổi kết luận này.

Bằng SeaORM: khóa dòng dùng `QuerySelect::lock_exclusive()` (`FOR UPDATE`) trên `Entity::find()` trong `DatabaseTransaction`; câu `UPDATE ... SET registered_count = registered_count + 1` dùng `sea_query` (`Expr::col(...).add(1)`) hoặc `Statement` thô.

**Hiện trạng v1.2.** `registrations::register` khóa `events` rồi `event_registrations` (`find_for_update`), rồi gọi `event_registrations::Model::upsert_registered` (`INSERT ... ON CONFLICT (event_id, user_id) DO UPDATE ... WHERE status = 'cancelled'`, dựng bằng `OnConflict` của SeaORM), rồi tăng bộ đếm bằng `Expr`. `cancel` dùng `lock_exclusive()` trên `events`. **Chuyển đổi (M1):** thêm bước kiểm tra xung đột loại tham gia, thay `upsert_registered` bằng "kích hoạt lại hoặc chèn" như trên, và đổi tên bảng.

#### 6.11.2. Một loại tham gia hoạt động mỗi user mỗi event

Mặc định sản phẩm (Q32): một user không thể đồng thời là Attendee và Speaker hoạt động ở cùng một event, và không thể có hai đơn trình bày hoạt động. Ba lớp bảo vệ:

| Lớp | Cơ chế | Vai trò |
|---|---|---|
| Khóa event | Mọi use case tạo bản ghi tham gia (đăng ký, nộp đơn) và mọi use case đổi trạng thái (hủy, rút, duyệt, từ chối) khóa `events` `FOR UPDATE` trước | Tuần tự hóa mọi thay đổi tham gia của **một** event; kiểm tra "có bản ghi hoạt động khác loại không" nhìn thấy kết quả đã commit của transaction trước |
| Kiểm tra ở service | Sau khi khóa dòng (event, user) và trước khi ghi: có bản ghi hoạt động khác loại thì trả `409 participation_conflict` (kèm `participation_type`, `registration_id` hoặc `submission_id`) | Trả mã lỗi cụ thể cho người dùng |
| `uq_event_participations_active` | Partial unique index (6.5) | Lưới an toàn ở DB; vi phạm (`23505`) ánh xạ `participation_conflict` |

Chuyển loại được thực hiện bằng hai thao tác tuần tự, mỗi thao tác một transaction: kết thúc bản ghi hiện tại (Attendee: hủy đăng ký; Speaker: rút đơn), rồi tạo bản ghi loại kia. Không có API chuyển loại nguyên tử trong MVP. Giữa hai thao tác không có bản ghi hoạt động nào, nên không có trạng thái sai; điểm cần lưu ý cho giao diện là sau khi hủy đăng ký, suất đã được trả và người khác có thể lấy trước khi người dùng nộp đơn (9.9, 8.11). Dòng `speaker` đã `rejected` hoặc `withdrawn` không chặn đăng ký Attendee và ngược lại dòng `attendee` đã `cancelled` không chặn nộp đơn.

#### 6.11.3. Giới hạn Speaker và duyệt đơn đồng thời (ADR-020)

Giới hạn tùy chọn `events.max_speakers` (NULL nghĩa là không giới hạn) được bảo vệ bằng cùng mẫu với sức chứa: khóa dòng event, kiểm tra, tăng bộ đếm bằng biểu thức SQL, và CHECK là lưới an toàn. Chỉ bản ghi `speaker` ở `approved` được đếm vào `approved_speaker_count`; đơn `pending` không tiêu thụ chỗ. Trình tự duyệt (Đích v1.3):

```sql
BEGIN;
SET LOCAL lock_timeout = '3s';
-- Đã đọc trước (không khóa) chỉ để biết event_id và participation_id từ pid của đơn.

-- 1-3. Khóa theo thứ tự toàn cục
SELECT id, status, starts_at, max_speakers, approved_speaker_count
  FROM events WHERE id = $event_id FOR UPDATE;
SELECT id, user_id, participation_type, status
  FROM event_participations WHERE id = $participation_id FOR UPDATE;
SELECT id FROM speaker_submissions WHERE participation_id = $participation_id FOR UPDATE;
-- 4. Người nộp và Admin, theo id tăng dần
SELECT id, status FROM users WHERE id IN ($admin_id, $applicant_id) ORDER BY id FOR SHARE;
-- service (đọc LẠI sau khi khóa), theo thứ tự quyền -> trạng thái -> quy tắc nghiệp vụ của 7.10:
--   admin_id <> applicant_id                                    else forbidden (trước mọi kiểm tra trạng thái,
--                                                               kể cả nhánh idempotent 200)
--   status = 'pending'                                          approved lặp -> 200; reject một đơn approved -> submission_not_pending
--   event 'published' và starts_at > now                        else event_not_open_for_speaker_applications (reason)
--   applicant 'active'                                          else applicant_not_active
--   max_speakers IS NULL OR approved_speaker_count < max_speakers   else speaker_limit_reached
-- (cùng thứ tự với bảng "Xử lý lỗi" của 9.7)

UPDATE event_participations SET status = 'approved', updated_at = now() WHERE id = $participation_id;
UPDATE speaker_submissions
   SET reviewed_by = $admin_id, reviewed_at = now(), review_note = $note, updated_at = now()
 WHERE participation_id = $participation_id;
UPDATE events SET approved_speaker_count = approved_speaker_count + 1, updated_at = now()
 WHERE id = $event_id;      -- vi phạm ck_events_approved_speaker_count_range (23514) -> speaker_limit_reached
COMMIT;
```

Từ chối dùng cùng chuỗi khóa nhưng không đổi bộ đếm và bắt buộc `review_note` (1–1000 ký tự). Rút đơn của một Speaker đã duyệt giảm `approved_speaker_count` bằng `... WHERE approved_speaker_count > 0` (0 dòng bị ảnh hưởng ⇒ `internal_server_error`). Admin hạ `max_speakers` xuống dưới `approved_speaker_count` bị từ chối ở service (`409 speaker_limit_below_approved`), tương tự `capacity_below_registrations` của sức chứa.

Vì sao đúng:

- **Hai Admin duyệt hai đơn khác nhau khi chỉ còn một chỗ**: tuần tự trên khóa event; người sau đọc `approved_speaker_count` đã tăng và nhận `speaker_limit_reached`.
- **Hai Admin duyệt hoặc từ chối cùng một đơn**: tuần tự trên khóa event và dòng tham gia; trạng thái được đọc lại sau khóa, nên kết quả duy nhất và nhất quán. Lặp lại cùng quyết định trả `200` không đổi gì; quyết định ngược lại trả `409 submission_not_pending`.
- **Duyệt đồng thời với người nộp bị khóa tài khoản**: duyệt giữ `users` `FOR SHARE` của người nộp, xung đột với `FOR UPDATE` của khóa tài khoản; thứ tự thắng quyết định kết quả (duyệt xong rồi mới khóa, hoặc khóa trước rồi duyệt nhận `applicant_not_active`).
- **Duyệt đồng thời với người nộp rút đơn hoặc sửa đơn**: tất cả khóa `events` (rút: `FOR UPDATE`, sửa: `FOR SHARE`), nên không đan xen; kết quả là một trong hai thứ tự tuần tự.
- **Lưới an toàn**: `ck_events_approved_speaker_count_range` làm transaction thất bại nếu có code path nào bỏ qua kiểm tra.
- **Admin không tự duyệt đơn của mình**: kiểm tra `admin_id <> applicant_id` ở service dưới khóa, trước mọi kiểm tra trạng thái (7.10); trả `403 forbidden` (Q41), kể cả khi đơn đã ở trạng thái mà một Admin khác sẽ nhận `200` idempotent.

#### 6.11.4. Chuyển an toàn từ Speaker bị từ chối sang Attendee

Một user có đơn `rejected` (hoặc `withdrawn`) có thể đăng ký tham dự nếu event còn mở và còn chỗ. Việc này an toàn dưới đồng thời vì kiểm tra "còn bản ghi hoạt động khác loại không", kiểm tra sức chứa và ghi đều chạy dưới một khóa `events`, và bản ghi `rejected` không phải trạng thái hoạt động nên không xung đột với `uq_event_participations_active`.

| Kịch bản đồng thời | Kết quả được bảo đảm | Cơ chế |
|---|---|---|
| Hai người tranh suất cuối, một người là Speaker đã bị từ chối | Đúng một người thành công, người kia nhận `event_full`; `registered_count <= capacity` | Khóa event, `ck_events_registered_count_range` |
| Cùng người gửi `register` hai lần | Một thành công, một `already_registered` | Khóa event rồi khóa dòng (event, user) |
| Người dùng có đơn `pending` đăng ký Attendee đúng lúc Admin từ chối | Hoặc từ chối commit trước và đăng ký thành công, hoặc đăng ký đến trước và nhận `participation_conflict` (409), người dùng thử lại sau | Cùng khóa event tuần tự hóa hai thao tác |
| `register` và `apply` của cùng người dùng đồng thời | Một thành công, một `participation_conflict` | Khóa event; `uq_event_participations_active` là lưới an toàn |
| Admin hạ `capacity` đồng thời với đăng ký | Không bao giờ để `capacity < registered_count` | Cả hai khóa event; `capacity_below_registrations` |
| Hủy event đồng thời với đăng ký, nộp đơn hoặc duyệt | Sau khi hủy commit, thao tác còn lại nhận `event_not_open_for_registration` (hoặc `..._speaker_applications`) | Hủy giữ `events` `FOR UPDATE`; trạng thái đọc lại sau khóa |
| Duyệt đồng thời với rút đơn | Một trong hai thứ tự tuần tự: duyệt rồi rút (bộ đếm +1 rồi -1), hoặc rút rồi duyệt nhận `submission_not_pending` | Khóa event và dòng tham gia |
| Hoàn tất tải tệp đồng thời với rút đơn hoặc từ chối | Tệp chỉ thành `active` khi đơn còn `pending` hoặc `approved` ở thời điểm commit; ngược lại nhận `materials_window_closed` | `events FOR SHARE` xung đột với `FOR UPDATE` của rút/duyệt/từ chối (4.5.3) |
| Hai lần hoàn tất cùng một tệp | Một kích hoạt, lần còn lại trả `200` idempotent | Khóa `speaker_submissions` rồi `speaker_submission_files` |

Các kịch bản này có test tương ứng ở nhóm TC-PART-nn, TC-REV-nn, TC-FILE-nn và TC-CON-01..05 (15.3), mỗi test có kiểm chứng ở mức DB (bộ đếm khớp, không có hai bản ghi hoạt động cho cùng (event, user)).

#### 6.11.5. Bảng bất biến và tầng chịu trách nhiệm

| Bất biến | Tầng thực thi chính | Lưới an toàn / đối soát | Lý do |
|---|---|---|---|
| Không vượt `capacity` | Service dưới khóa `events` | `ck_events_registered_count_range`; 19.3 | Không biểu diễn "đếm dòng con" bằng CHECK nên cần bộ đếm cộng khóa |
| Không vượt `max_speakers` | Service dưới khóa `events` | `ck_events_approved_speaker_count_range`; 19.3 | Như trên |
| Một loại tham gia hoạt động mỗi (event, user) | **DB**: `uq_event_participations_active` | Service trả mã lỗi cụ thể; 19.3 | Là bất biến lõi của mô hình, phải do PostgreSQL giữ |
| Trạng thái hợp lệ theo loại | **DB**: `ck_event_participations_status` | — | Biểu diễn được bằng CHECK một dòng |
| `cancelled_at` khớp `cancelled` / `withdrawn` | **DB**: `ck_event_participations_cancel` | — | Như trên |
| Một tệp `active`, một tệp `pending` mỗi đơn | **DB**: hai partial unique index ở 6.7 | Service đổi trạng thái trong một transaction | Bảo đảm không có hai tệp hiện hành |
| `approved` / `rejected` có `reviewed_at`; `rejected` có `review_note` | Service | 19.3 | Là quan hệ giữa hai bảng, CHECK một bảng không biểu diễn được |
| Mỗi `speaker_submissions` trỏ tới bản ghi loại `speaker` | **DB**: FK ghép `fk_speaker_submissions_participation` cộng `ck_speaker_submissions_type` | 19.3 (phòng thủ nhiều lớp) | Biểu diễn được bằng FK tới `uq_event_participations_id_type` |
| Mỗi bản ghi `speaker` có một đơn | Service (cùng transaction) | 19.3 | Chiều "cha phải có con" cần ràng buộc trì hoãn hoặc trigger |
| Bản ghi tham gia chỉ cho event không phải `draft` | Service | 19.3 | Phụ thuộc trạng thái bảng khác |
| Admin không tự duyệt đơn của mình | Service (policy `can_review_submission`) | Test TC-REV-nn | Phụ thuộc người gọi |
| Chỉ chủ đơn tải lên và sửa; chỉ chủ đơn hoặc Admin tải xuống | Service (policy) | Test BOLA | Phụ thuộc người gọi |
| Một trạng thái chỉ lưu ở một nơi | Thiết kế (6.2.3) | Review schema | Tránh lệch |

#### 6.11.6. Đối soát bộ đếm

Hai bộ đếm được đối soát bởi task `check_registration_counters` (tên giữ nguyên) và truy vấn ở 19.3: `registered_count` so với số dòng `attendee` ở `registered`; `approved_speaker_count` so với số dòng `speaker` ở `approved`.

#### 6.11.7. Đối soát các quan hệ chéo bảng

Truy vấn ở 19.3 kiểm tra các bất biến "Service" trong 6.11.5 (bản ghi `speaker` thiếu đơn, `approved` thiếu `reviewed_at`, tệp `active` thiếu object, v.v.). Chiều ngược lại (đơn trỏ vào bản ghi không phải `speaker`) đã do khóa ngoại ghép `fk_speaker_submissions_participation` chặn ở DB (6.6); truy vấn 19.3 tương ứng được giữ làm phòng thủ nhiều lớp và luôn phải rỗng.

### 6.12. Chính sách xóa và cập nhật trạng thái

| Dữ liệu | Cơ chế | Lý do |
|---|---|---|
| `users` | Không xóa. Khóa bằng `status = suspended`. | FK từ đăng ký, event, đơn. Xóa theo yêu cầu (ẩn danh hóa) là phạm vi sau MVP (Q4). |
| `speaker_applications` (Hiện trạng v1.2) | Không xóa, không sửa; đóng băng chỉ đọc từ M3 | Lịch sử duyệt; chỉ drop ở M5 sau khi xuất dữ liệu và Product chấp thuận (Q39) |
| `speaker_profiles` (Hiện trạng v1.2) | Không xóa, không sửa; đóng băng từ M3 | Như trên |
| `events` `draft` | **Hard delete** (chỉ Admin) | Chưa ai thấy, không có bản ghi tham gia (service chỉ tạo bản ghi cho event không phải `draft`) |
| `events` khác `draft` | Không xóa, chỉ đổi trạng thái `cancelled` / `completed` | Người dùng đã tham gia, có email đã gửi |
| `event_participations` | Không xóa. Kết thúc bằng `status` (`cancelled`, `rejected`, `withdrawn`) | Lịch sử, đối soát hai bộ đếm |
| `speaker_submissions` | Không xóa. Nội dung sửa được khi đơn còn `pending` và trong hạn; sau khi có quyết định thì không sửa | Lịch sử duyệt |
| `speaker_submission_files` | Dòng không xóa; object bị xóa khỏi storage theo retention (30 ngày sau từ chối, rút hoặc hủy event [Target]) và khi bị thay thế, hết hạn, hoặc chủ đơn xóa; `object_deleted_at` ghi lại | Lịch sử và truy vết; chi tiết 4.5.6. Hiện chưa có chính sách xóa dòng metadata (open issue) |
| `notification_preferences` | Cập nhật tại chỗ | — |
| `outbox_events` `processed` | Hard delete sau 30 ngày [Target] bởi task `purge_history` | Dữ liệu kỹ thuật |
| `email_notifications` | Hard delete sau 180 ngày [Target] bởi task `purge_history`, chỉ dòng ở trạng thái kết thúc (`sent`, `failed`, `skipped`) | Dữ liệu kỹ thuật, có email người nhận (Q11). Dòng `pending`/`sending` không bị xóa để không cắt ngang worker |
| `pg_loco_queue` | `queue.retention` của Loco: completed 7 ngày, failed 30 ngày | [Loco] |

Không dùng cột `deleted_at` (soft delete) ở bảng nào. Các trường hợp cần giữ lịch sử đã được biểu diễn bằng cột trạng thái có ý nghĩa nghiệp vụ, nên không cần thêm điều kiện `deleted_at IS NULL` vào mọi truy vấn.

**Quyền `DELETE` của role `app_runtime`** (`deploy/postgres/roles.sql`, `harden.sql`, 11.15). Default privileges trong `roles.sql` cấp `SELECT, INSERT, UPDATE, DELETE` cho `app_runtime` trên mọi bảng do `app_owner` tạo; `harden.sql` chỉ thu hồi trên một danh sách bảng. **Hiện trạng v1.2:** thu hồi `DELETE` trên `users`, `speaker_applications`, `event_registrations` (và `INSERT, UPDATE, DELETE` trên `seaql_migrations`), nên role vẫn còn `DELETE` trên `events`, `speaker_profiles`, `notification_preferences`, `outbox_events`, `email_notifications`. **Đích v1.3** (khối M1, M3, M4 của 19.2.2): thu hồi `DELETE` trên `users`, `event_participations`, `speaker_submissions`, `speaker_submission_files`, và `INSERT, UPDATE, DELETE` trên `speaker_applications`, `speaker_profiles` từ M3 (thu hồi trên `seaql_migrations` giữ như v1.2); role còn `DELETE` trên `events`, `notification_preferences`, `outbox_events`, `email_notifications`. App chỉ xóa dòng ở `events` (draft), `outbox_events` và `email_notifications` (purge); app không xóa dòng ở bảng nào khác, kể cả `notification_preferences` dù role còn quyền.

**Thay đổi trạng thái do event:**

| Event | Dòng bị ghi | Dòng không bị ghi |
|---|---|---|
| Admin hủy event | `events` (`status`, `cancelled_at`, `cancellation_reason`) | `event_participations`, hai bộ đếm (trạng thái hiệu lực được suy ra); tệp được xử lý bởi retention sau 30 ngày |
| `complete_past_events` | `events` (`status`, `completed_at`) | Mọi bảng con |
| Attendee hủy đăng ký | `event_participations`, `events.registered_count - 1` | `speaker_submissions` |
| Speaker rút đơn | `event_participations`, `events.approved_speaker_count - 1` nếu đang `approved` | Tệp (giữ theo retention), `speaker_submissions` |
| Admin duyệt hoặc từ chối | `event_participations`, `speaker_submissions` (quyết định), `events.approved_speaker_count + 1` khi duyệt | Tệp |

### 6.13. Bảng và cột v1.2 bị thay thế

Mục này gom các phần của schema v1.2 không còn trong đích v1.3 và cách chuyển chúng. Kế hoạch triển khai, kiểm thử và rollback tổng thể ở 16.3; DDL tham chiếu ở 19.2; truy vấn kiểm chứng ở 19.3.

#### 6.13.1. Sơ đồ ERD hiện trạng v1.2

```mermaid
erDiagram
    users ||--o{ speaker_applications : "nộp đơn"
    users ||--o{ speaker_applications : "duyệt (reviewed_by)"
    users ||--o| speaker_profiles : "có hồ sơ"
    speaker_applications ||--o| speaker_profiles : "nguồn dữ liệu"
    users ||--o{ events : "phụ trách (speaker_id)"
    users ||--o{ events : "tạo (created_by)"
    events ||--o{ event_registrations : "có"
    users ||--o{ event_registrations : "đăng ký"

    users {
        bigint id PK
        uuid pid UK
        varchar role "user, speaker, admin"
        varchar status "active, suspended"
        integer token_version
    }
    speaker_applications {
        bigint id PK
        uuid pid UK
        bigint user_id FK
        varchar headline
        text bio
        text_array expertise
        jsonb links
        varchar status "pending, approved, rejected"
        bigint reviewed_by FK
        timestamptz reviewed_at
        text review_note
    }
    speaker_profiles {
        bigint id PK
        bigint user_id FK, UK
        varchar headline
        text bio
        text_array expertise
        jsonb links
        bigint source_application_id FK
    }
    events {
        bigint id PK
        uuid pid UK
        integer capacity
        integer registered_count
        bigint speaker_id FK
        bigint created_by FK
        varchar status "draft, published, cancelled, completed"
    }
    event_registrations {
        bigint id PK
        uuid pid UK
        bigint event_id FK
        bigint user_id FK
        varchar status "registered, cancelled"
        timestamptz registered_at
        timestamptz cancelled_at
    }
```

Sơ đồ chỉ liệt kê các bảng và cột liên quan tới việc chuyển đổi; ba bảng thông báo và các cột xác thực khác của `users` không đổi (6.2.2).

#### 6.13.2. Ánh xạ từng đối tượng v1.2

| Đối tượng v1.2 | Số phận | Pha | Ghi chú |
|---|---|---|---|
| `users.role = 'speaker'` | Chuyển thành `user`, `token_version + 1`; `ck_users_role` còn `('user','admin')` | M3 | Dữ liệu trước, ràng buộc sau, cùng transaction (6.3) |
| `speaker_applications` | Đóng băng chỉ đọc từ M3, giữ tới M5, drop chỉ khi Product chấp thuận | M3, M5 | Không ánh xạ được sang đơn theo event (không có tham chiếu event), nên **không migrate** vào `speaker_submissions` |
| `speaker_profiles` | `bio` dùng một lần ở M2 (cắt còn 2000 ký tự) cho `speaker_submissions.speaker_bio`; đóng băng từ M3 | M2, M3, M5 | Không giữ làm hồ sơ cấp user (YAGNI, tránh nguồn thứ hai của tiểu sử công khai) |
| `events.speaker_id` | Backfill thành bản ghi tham gia `speaker` + `approved` cho event không phải `draft`; đóng băng từ M2; drop ở M5 | M2, M5 | 6.13.3 |
| `ck_events_speaker_required` | Drop | M1 | Để Admin publish không cần Speaker |
| `ix_events_speaker_starts_at` | Drop cùng cột `speaker_id` | M5 | |
| `event_registrations` | Đổi tên tại chỗ thành `event_participations`, thêm `participation_type` | M1 | 6.5 |
| `uq_event_registrations_event_user`, `ix_event_registrations_event_status` | Thay bằng `uq_event_participations_active` và `ix_event_participations_event_type_status` | M1 | 6.5 |
| `events.registered_count` | Giữ cột và trường API; nghĩa thành "số `attendee` ở `registered`"; giá trị không đổi | M1 | Đổi tên thành `attendee_count` bị loại (đổi tên không đổi hành vi) |
| `events.created_by` | Giữ; chỉ để kiểm toán | — | Dòng cũ có thể trỏ tới user từng là Speaker; không cấp quyền gì |

#### 6.13.3. Chuyển đổi dữ liệu

**M1: đổi tên đăng ký.** Mọi dòng `event_registrations` trở thành dòng `attendee` của `event_participations`, giữ nguyên `id`, `pid`, `status`, `registered_at`, `cancelled_at`, timestamp. Kiểm chứng: số dòng bằng nhau trước và sau; tổng hợp `md5(string_agg(pid::text || status, ',' ORDER BY id))` trước và sau bằng nhau; `registered_count` khớp (19.3).

**M2: backfill từ `events.speaker_id`.** Chạy trong migration, tuân thủ thứ tự khóa toàn cục (5.6): khóa `events` theo `id` rồi chèn `event_participations` rồi `speaker_submissions`. Với mỗi event **không phải `draft`** có `speaker_id IS NOT NULL`:

1. Bỏ qua và ghi vào báo cáo nếu user đó đã có bản ghi hoạt động ở event này (một đăng ký Attendee `registered`), vì `uq_event_participations_active` không cho phép (đăng ký tham dự được bảo toàn).
2. Chèn `event_participations`: `participation_type = 'speaker'`, `status = 'approved'`, `registered_at = coalesce(published_at, created_at)`, `pid` mới.
3. Chèn `speaker_submissions`: `topic_title = left(title, 200)` (nếu tiêu đề dưới 3 ký tự thì dùng giá trị thay thế cố định để thỏa `ck_speaker_submissions_lengths`), `speaker_bio = left(speaker_profiles.bio, 2000)` hoặc NULL, `submitted_at = events.created_at`, `reviewed_at` = thời điểm migration, `reviewed_by = NULL`, `review_note = 'Chuyển đổi tự động từ events.speaker_id (v1.2)'`.
4. Đặt `approved_speaker_count = 1` cho event.

Tính idempotent: bước 2 có điều kiện `NOT EXISTS` bản ghi `speaker` của (event, user), nên chạy lại không nhân đôi. Event `draft` có `speaker_id` **không** được backfill (giữ bất biến "bản ghi tham gia chỉ cho event không phải `draft`" và cho phép xóa cứng draft); chúng được liệt kê trong báo cáo để Admin chỉ định lại Speaker bằng luồng mới sau khi publish (Q40). Event `cancelled` và `completed` có `speaker_id` vẫn được backfill để giữ lịch sử ai đã trình bày.

Kiểm chứng sau M2 (19.3): mọi event không phải `draft` có `speaker_id` hoặc có đúng một bản ghi `speaker` + `approved` của user đó, hoặc nằm trong danh sách đã bỏ qua có lý do; `approved_speaker_count` khớp.

**M3: chuyển vai trò và đóng băng.** Chuyển `role = 'speaker'` thành `user` (6.3); gỡ endpoint đơn Speaker toàn cục, hồ sơ Speaker, thu hồi Speaker và `Role::Speaker`. Khuyến nghị: thu hồi quyền ghi của `app_runtime` trên `speaker_applications` và `speaker_profiles` (cập nhật `deploy/postgres/harden.sql`, 11.15) để đóng băng được thực thi bằng DB chứ không chỉ bằng mã.

**M5: thu hẹp.** Drop `events.speaker_id`, FK, `ix_events_speaker_starts_at`; drop hai bảng v1.2 **chỉ khi** đã xuất dữ liệu (CSV hoặc `pg_dump -t`), kiểm chứng của 19.3 rỗng và Product phê duyệt rõ ràng (Q39).

#### 6.13.4. Trình tự thay đổi schema theo pha

| Pha | Thay đổi schema | Tương thích với mã đang chạy | Dừng dịch vụ | Phục hồi nếu lỗi |
|---|---|---|---|---|
| M1 | Cột mới của `events`, CHECK mới, gỡ `ck_events_speaker_required`; đổi tên và mở rộng `event_registrations`; tạo `speaker_submissions` | Không tương thích ngược (đổi tên bảng) | **Có**: dừng API và worker trong lúc `db migrate` | Snapshot hoặc `pg_dump` trước M1; khôi phục snapshot và dùng image cũ. `down` chỉ cho dev |
| M2 | Backfill dữ liệu từ `events.speaker_id`; đóng băng cột | Mở rộng về schema, nhưng binary M1 còn ghi `events.speaker_id` (Speaker publish draft, Admin đổi Speaker, Speaker tạo event) nên không được chạy song song với backfill | **Có**, ngắn: dừng API và worker trong lúc migrate và backfill (16.3.8) | Dữ liệu thêm vào có thể xóa theo `review_note` đánh dấu; hoặc khôi phục snapshot |
| M3 | Chuyển `role`, thay `ck_users_role`, đóng băng hai bảng v1.2 | Mở rộng, nhưng không được chạy song song với luồng duyệt đơn Speaker v1.2 (6.3) | **Có**, ngắn (16.3.8) | Snapshot trước M3; bảng v1.2 vẫn còn nên có thể khôi phục vai trò từ snapshot |
| M4 | Tạo `speaker_submission_files` | Mở rộng, tương thích | Không | Bảng mới chưa có dữ liệu, có thể bỏ; object trong bucket xóa theo tiền tố |
| M5 | Drop `speaker_id`, FK, index; tùy chọn drop hai bảng v1.2 | Không tương thích ngược | **Có** | Snapshot và bản xuất dữ liệu trước M5; bảng bị drop chỉ khôi phục từ bản xuất |

Chưa có triển khai production nên mỗi pha là một release. Mọi migration là forward-only: không sửa migration đã áp dụng và không xóa dữ liệu trước khi kiểm chứng.

#### 6.13.5. Quyết định chờ Product

| Hạng mục | Mặc định đề xuất | Phương án khác (không chọn) |
|---|---|---|
| Số phận `speaker_applications` và `speaker_profiles` (Q39) | Đóng băng, xuất, giữ tới M5, chỉ drop khi được phê duyệt | Drop ngay ở M5 sau khi xuất |
| Backfill `events.speaker_id` (Q40) | Có, cho event không phải `draft`; draft được báo cáo | Không backfill (mất thông tin ai từng trình bày); backfill cả draft (phá bất biến bản ghi tham gia chỉ cho event không phải `draft`) |
| Tài khoản `role = 'speaker'` | Chuyển về `user` ở M3 | Giữ `speaker` là giá trị chết tới M5 (bị loại: giữ nhánh chết trong `Role` và CHECK) |

---

## 7. Authentication & Authorization

> **Phạm vi v1.3.** Mục này giữ nguyên mô hình xác thực đã được kiểm chứng ở v1.2 (JWT HS512, `token_version`, request generation cho email xác minh và reset mật khẩu, ADR-012, ADR-014) và thay mô hình phân quyền. **Hiện trạng v1.2** (đã hiện thực trên `main`): ba vai trò nền tảng `user`, `speaker`, `admin`; Speaker là vai trò toàn cục, sở hữu event qua `events.speaker_id`. **Đích v1.3** (thiết kế, chưa hiện thực): hai vai trò nền tảng `user`, `admin`; Speaker và Attendee là loại tham gia theo từng event (`event_participations.participation_type`); chỉ Admin quản lý event. **Chuyển đổi**: Phase M3 (vai trò, policy, endpoint), chi tiết ở 16.3.

### 7.1. Phân biệt authentication và authorization

| | Authentication | Authorization |
|---|---|---|
| Câu hỏi | "Request này của ai?" | "Người đó có được làm việc này trên tài nguyên này không?" |
| Thực hiện ở | Extractor `CurrentUser` | Extractor `RequireAdmin` (thô) + `authz` policy trong service (chi tiết) |
| Đầu vào | JWT, bản ghi `users` | `Actor`, tài nguyên đã nạp (event, bản ghi tham gia, đơn trình bày, tệp trình bày) |
| Lỗi | `401 unauthorized` | `403 forbidden` hoặc `404 not_found` |

Một JWT hợp lệ chỉ chứng minh danh tính. Nó **không** cho quyền truy cập tài nguyên. Mọi use case đọc/ghi tài nguyên cụ thể phải gọi policy với tài nguyên đã nạp từ DB.

**Hai trục phân quyền (đích v1.3).**

| Trục | Nguồn dữ liệu | Giá trị | Quyết định điều gì | Cấp bằng cách nào |
|---|---|---|---|---|
| Vai trò nền tảng | `users.role` | `user`, `admin` | Truy cập chức năng quản trị: quản lý event, duyệt đơn, quản lý user, xem email người tham dự | Mặc định `user`; `admin` chỉ qua CLI (7.9) |
| Loại tham gia | `event_participations.participation_type` và `status` của từng bản ghi | `attendee`, `speaker` (theo từng event) | Quyền của chính bản ghi tham gia đó và dữ liệu gắn với nó: xem/hủy đăng ký, sửa đơn, quản lý tệp, xuất hiện trong chương trình công khai | Tự đăng ký (Attendee) hoặc nộp đơn rồi Admin duyệt (Speaker); **không** đổi `users` |

Loại tham gia không bao giờ là vai trò: một user là Speaker của event A và Attendee của event B mà không có thay đổi nào ở tài khoản, và việc được duyệt làm Speaker không cấp thêm quyền nào ngoài chính đơn và chủ đề của event đó. Không có vai trò Speaker toàn cục dưới bất kỳ tên nào, và không có cơ chế tự động nâng vai trò.

### 7.2. Đăng ký tài khoản

1. `ValidJson<RegisterParams>` kiểm tra định dạng. Email được trim và chuyển lowercase **trước** mọi truy vấn.
2. Service `identity::register` mở transaction:
   - Nếu email đã tồn tại: commit rỗng, không gửi gì, trả cùng phản hồi `202`. (Starter Loco cũng không tiết lộ email tồn tại.)
   - Nếu chưa: `hash_password` (Argon2id), insert user `role=user`, `status=active`, `email_verification_token = NULL`, `email_verification_generation = 1`, `email_verification_requested_at = now()`; nếu `subscribe_event_announcements = true` thì insert preference `event_published` bật (`consented_at = now`). Transaction **không** phát hành token.
3. Sau commit: `enqueue_auth_email(ctx, AuthEmailArgs { user_id, kind: verification, generation: 1 })` (10.4.6). Payload chỉ có `user_id`, `kind`, `generation`; không có giá trị bí mật.
4. Nếu enqueue lỗi: log `warn` (kèm `user_pid`, không kèm email), vẫn trả `202`. Không có cơ chế tự phục hồi cho trường hợp này: process chết hoặc queue lỗi giữa commit và enqueue làm user không nhận được email. Đường phục hồi là người dùng: đăng nhập trả `403 email_not_verified`, SPA hiển thị nút "gửi lại email xác minh" (FR-AUTH-03). Thiết kế **không** cam kết email xác minh chắc chắn được gửi (ADR-014).

### 7.3. Đăng nhập và cấp JWT

Trình tự `identity::login`:

1. Tìm user theo email đã chuẩn hóa. Không có: chạy một lần `verify_password` với một hash giả cố định (cân bằng thời gian phản hồi), trả `401 invalid_credentials`.
2. `locked_until > now`: trả `401 invalid_credentials` (không tiết lộ tài khoản bị khóa tạm).
3. `verify_password` sai: tăng `failed_login_attempts` bằng `UPDATE ... SET failed_login_attempts = failed_login_attempts + 1`; nếu đạt `login_max_failed_attempts` (5) thì đặt `locked_until = now + login_lockout_minutes` (15) và reset bộ đếm. Trả `401 invalid_credentials`.
4. Mật khẩu đúng nhưng `email_verified_at IS NULL`: `403 email_not_verified`.
5. Mật khẩu đúng nhưng `status = suspended`: `403 account_suspended`.
6. Thành công: reset `failed_login_attempts`, `locked_until = NULL`, `last_login_at = now`. Cấp JWT.

JWT [Loco `auth::jwt::JWT::generate_token`]:

| Thuộc tính | Giá trị |
|---|---|
| Thuật toán | HS512 (mặc định Loco) |
| Secret | `auth.jwt.secret` từ `JWT_SECRET`, base64, tối thiểu 64 byte ngẫu nhiên (`openssl rand -base64 64`) |
| `pid` | `users.pid` (claim chuẩn của Loco) |
| `exp` | `now + auth.jwt.expiration`. [Target] 86400 giây (24 giờ) |
| Custom claim `tv` | `users.token_version` tại thời điểm cấp |
| Không đưa vào token | vai trò nền tảng, loại tham gia, email, status (luôn đọc từ DB) |
| Vị trí | `Authorization: Bearer <token>` (`auth.jwt.location` mặc định `Bearer`) |

Response trả `access_token`, `token_type`, `expires_in` và thông tin user (`user.role` ∈ `user`, `admin` ở đích v1.3). Không có refresh token trong MVP (Loco không có sẵn; xem Q3). Khi token hết hạn, SPA chuyển về trang đăng nhập (8.11).

### 7.4. Kiểm tra JWT ở mỗi request

Extractor `CurrentUser` [App], bọc `auth::JWTWithUser<users::Model>` [Loco]:

1. Loco kiểm tra chữ ký, `exp`, và nạp user bằng `Authenticable::find_by_claims_key` (theo `pid`). Thiếu/sai/hết hạn hoặc không có user → `401 unauthorized` (Loco tự trả).
2. App đọc claim `tv`. Thiếu hoặc khác `users.token_version` → `401 unauthorized`.
3. `users.status = suspended` → `403 account_suspended`.
4. Dựng `Actor { id, pid, role, status }` cho controller.

`OptionalUser` dùng cho route public cần biết người xem (chi tiết event, chương trình công khai): không có header thì là guest; có header nhưng sai thì vẫn trả `401` (không âm thầm hạ xuống guest). `RequireAdmin` dùng cho mọi route `/api/v1/admin/*`: như `CurrentUser` và thêm `role = admin`, nếu không → `403 forbidden`.

Chi phí: một truy vấn `users` theo `pid` mỗi request đã xác thực. Chấp nhận được với MVP; đổi lại, đổi role và khóa tài khoản có hiệu lực ngay (ADR-012). Trục "loại tham gia" **không** được nạp ở bước xác thực: chỉ service nào cần mới đọc `event_participations` của chính actor và event đang xử lý, nên đường xác thực không tăng thêm truy vấn.

> **Hiện trạng v1.2.** `src/authz/mod.rs` có `enum Role { User, Speaker, Admin }`; `Role::from_str` trả `AppError::Internal` với giá trị lạ trong DB. **Chuyển đổi (M3).** `Role` còn hai giá trị. Hệ quả vận hành: sau khi bỏ biến thể `Speaker`, một dòng `users.role = 'speaker'` còn sót sẽ gây `500` ở mọi request của user đó, nên dữ liệu phải được chuyển trước hoặc cùng release với image mới (7.9, 16.3).

### 7.5. Email verification

- Token: 32 byte từ CSPRNG của hệ điều hành (`rand::rngs::OsRng`, qua `getrandom`), mã hóa base64url không padding (43 ký tự), **phát hành bên trong `AuthEmailWorker` ngay trước khi gửi**, lưu SHA-256 hex vào `email_verification_token` cùng `email_verification_sent_at = now()`. Tra cứu bằng hash. (`loco_rs::hash::random_string` ở `v1.3.1` dùng `rand::rng()` (F24); thiết kế không dựa vào đặc tính của generator đó và dùng `OsRng` trực tiếp.)
- Token plaintext chỉ tồn tại trong bộ nhớ của worker và trong email. Nó không nằm trong payload job (`pg_loco_queue.task_data`), không nằm trong DB, không được log hay đưa vào span tracing.
- Hạn: 24 giờ từ `email_verification_sent_at` (thời điểm phát hành). Vì token phát hành lúc gửi, thời gian job chờ trong queue không làm token hết hạn trước khi tới tay người dùng.
- Một lần: verify thành công thì xóa token (starter đã làm).
- **Request generation**: mỗi yêu cầu được API chấp nhận (đăng ký, gửi lại) tăng `email_verification_generation` và xóa token hiện có trong cùng transaction có khóa user. Job mang theo thế hệ của yêu cầu; worker chỉ phát hành token khi thế hệ trong job bằng thế hệ hiện hành (10.4.6). Hệ quả: link trong email cũ hết hiệu lực ngay khi có yêu cầu mới; job cũ còn trong queue kết thúc mà không gửi.
- Endpoint là `POST /api/v1/auth/verify-email` (thay cho `GET /api/auth/verify/{token}` của starter) để trình quét link trong hộp thư không vô tình dùng hết token và token không nằm trong access log của URL.
- Gửi lại: cooldown 60 giây theo `email_verification_requested_at` (thời điểm **yêu cầu**), tách khỏi `email_verification_sent_at` (thời điểm **phát hành**). Trong cooldown, API trả `202` nhưng không tăng thế hệ và không enqueue.

### 7.6. Password hashing

- `loco_rs::hash::hash_password` (Argon2id, salt ngẫu nhiên mỗi lần) và `verify_password` (trả `false` với hash hỏng) [Loco].
- Độ dài mật khẩu 12–128 ký tự (giới hạn trên chống DoS do băm chuỗi quá dài). Không bắt buộc tổ hợp ký tự. Kiểm tra mật khẩu bị lộ (breached password) để sau MVP.
- **[Verify]** tham số Argon2 mặc định của Loco và đo thời gian băm trên phần cứng production; mục tiêu 100–500 ms mỗi lần.

### 7.7. Password reset

1. `POST /auth/forgot-password`: luôn `202`. Trong transaction khóa user `FOR UPDATE`: nếu user tồn tại, `active`, và `reset_requested_at` NULL hoặc cách hơn 60 giây thì tăng `password_reset_generation` (gọi giá trị mới là `G`), xóa `reset_token`/`reset_sent_at`, đặt `reset_requested_at = now()`, commit; sau commit enqueue `AuthEmailArgs { user_id, kind: password_reset, generation: G }`. API không phát hành token.
2. Worker khóa user, kiểm tra `G = password_reset_generation` và `status = active`, phát hành token, lưu hash vào `reset_token`, đặt `reset_sent_at = now()`, commit, rồi gửi email có link `${FRONTEND_URL}/reset-password?token=<raw>` (10.4.6). `FRONTEND_URL` ở đích v1.3 chính là origin công khai của ứng dụng (SPA và API cùng origin, 8.11). Nếu thế hệ không khớp: job lỗi thời, kết thúc không gửi.
3. `POST /auth/reset-password`: token khớp hash và `reset_sent_at + 30 phút >= now` (`password_reset_ttl_minutes`). Trong một transaction: khóa user `FOR UPDATE`, kiểm tra lại token trên dòng đã khóa, đặt mật khẩu mới, xóa `reset_token`/`reset_sent_at`, tăng `token_version`, **tăng `password_reset_generation`**, reset `failed_login_attempts`/`locked_until`, đặt `email_verified_at` nếu đang NULL.
4. Token sai/hết hạn/đã bị thay thế hoặc thu hồi: `400 invalid_token` (token ngẫu nhiên 256 bit nên trả lỗi rõ không giúp kẻ tấn công dò tài khoản).
5. Các thao tác khác cũng thu hồi yêu cầu reset bằng cách tăng `password_reset_generation` và xóa reset token trong transaction có khóa user: đổi mật khẩu (FR-USER-03), khóa tài khoản (FR-ADM-02).

Các thao tác thay đổi thế hệ và worker phát hành token đều khóa `users` `FOR UPDATE`, nên chúng tuần tự hóa với nhau. Bất biến ở 6.3 ("token hiện có luôn thuộc thế hệ hiện hành") giữ được dưới mọi thứ tự chạy.

### 7.8. Trạng thái tài khoản

| Trạng thái | Đăng nhập | Request với JWT cũ | Nhận email thông báo | Ai đổi |
|---|---|---|---|---|
| `active` + đã xác minh | Được | Được | Theo preference | — |
| `active` + chưa xác minh | `403 email_not_verified` | Không có token | Không | User tự xác minh |
| `suspended` | `403 account_suspended` | `403 account_suspended` (và token đã bị thu hồi) | Không | Admin |

Khóa tài khoản **không** tự đổi trạng thái các bản ghi tham gia của user đó. Hệ quả ở đích v1.3:

- Đăng ký tham dự `registered` giữ nguyên và vẫn tính vào `registered_count` cho tới khi Admin xử lý theo quy trình riêng (ngoài MVP). Người bị khóa không gọi được API nên không tự hủy.
- Đơn trình bày `pending` của user bị khóa không duyệt được: `409 applicant_not_active` (kiểm tra trên dòng `users` đã khóa `FOR SHARE`, 7.10.1).
- Đơn `approved` của user bị khóa vẫn nằm trong chương trình công khai và Admin không có thao tác gỡ trong MVP (Q42). Đây là giới hạn đã biết, ghi ở 18.
- Khóa không tự hủy event: event do Admin quản lý, không gắn với tài khoản Speaker nào.

> **Hiện trạng v1.2.** "Đăng ký tham dự và đơn Speaker của user bị khóa được giữ nguyên. Event của speaker bị khóa không tự hủy." Hai câu này mô tả mô hình `events.speaker_id`; ở đích v1.3 chúng được thay bằng danh sách trên.

### 7.9. Cấp và thu hồi quyền

#### 7.9.1. Vai trò nền tảng

| Hành động | Ai | Thay đổi | Ghi chú |
|---|---|---|---|
| Cấp Admin | Operator | `role: user → admin` | Chỉ qua `cargo loco task create_admin email:<email>` (hoặc `<app>-cli task ...` ở production). Không có API |
| Thu hồi Admin | Operator | `role: admin → user`, `token_version + 1` | Không có API. **Hiện trạng v1.2:** repo chỉ có task `create_admin` (cấp); chưa có task thu hồi, nên thao tác này hiện là SQL có kiểm soát của operator. Task thu hồi nếu cần là hạng mục riêng, ngoài phạm vi v1.3 (ghi ở 18) |
| Khóa / mở khóa | Admin | `status`, `token_version + 1` khi khóa | Không áp dụng cho chính mình hoặc tài khoản `admin` (`can_change_user_status`) |

#### 7.9.2. Tham gia event không phải là cấp quyền

| Hành động | Ai | Thay đổi | Ảnh hưởng tới `users` |
|---|---|---|---|
| Đăng ký tham dự | Chính user | Bản ghi `event_participations` (`attendee`, `registered`) | Không |
| Nộp đơn trình bày | Chính user | Bản ghi `event_participations` (`speaker`, `pending`) + `speaker_submissions` | Không |
| Duyệt đơn | Admin | `event_participations.status: pending → approved` (đơn của event đó) | Không đổi `role`, không đổi `token_version`; hiệu lực ngay |
| Từ chối đơn | Admin | `pending → rejected` | Không |
| Rút đơn / hủy đăng ký | Chính user | `withdrawn` / `cancelled` | Không |

Vì vậy bảng "Cấp và thu hồi quyền" của v1.2 (duyệt đơn đổi `role: user → speaker`, thu hồi đổi ngược lại) **không còn ở đích v1.3**.

> **Hiện trạng v1.2.** Duyệt đơn Speaker (`speaker_applications`) đổi `users.role: user → speaker` cùng transaction với đơn `approved` và `speaker_profiles`; thu hồi Speaker (`POST /admin/users/{id}/revoke-speaker`) đổi `speaker → user` và `token_version + 1`. Cả hai endpoint, cùng `is_eligible_speaker` và `can_assign_speaker`, bị loại ở Phase M3.
>
> **Chuyển đổi (M3).** Theo bảng disposition ở 16.3: `UPDATE users SET role = 'user', token_version = token_version + 1, updated_at = now() WHERE role = 'speaker'` (ghi số dòng trước/sau vào báo cáo migration), sau đó thay `ck_users_role` bằng `CHECK (role IN ('user','admin'))`. Không mất năng lực nào vì quyền Speaker nay thuộc từng event. Thứ tự release M3: dừng API và worker ngắn hạn, chạy `db migrate`, triển khai image bỏ `Role::Speaker`, để không có request nào đọc dòng `speaker` bằng code mới và không có endpoint duyệt cũ nào còn tạo `speaker` mới sau bước chuyển đổi dữ liệu. Vì vậy M3 là release cần dừng API ngắn hạn, như M1, M2 và M5; chỉ M4 không cần dừng (16.3.8).

### 7.10. Authorization ở controller và service

Hai lớp, lớp trong là lớp quyết định:

1. **Controller/extractor (thô)**: route `/api/v1/admin/*` dùng `RequireAdmin`; route cần đăng nhập dùng `CurrentUser`. Lớp này chặn sớm và làm route table dễ review.
2. **Service (chi tiết, bắt buộc)**: mỗi use case nhận `&Actor`, nạp tài nguyên, gọi policy. Service không giả định controller đã kiểm tra. Với thao tác ghi phụ thuộc role/status (quản lý event, duyệt đơn, quản lý user), service đọc lại role/status của các user liên quan **trong transaction, trên dòng đã khóa** (7.10.1) và dùng giá trị đó cho policy, không dùng `Actor.role` đọc từ extractor. Worker và task gọi service với `Actor::system()` cho các thao tác hệ thống.

Policy trong `authz/policies.rs` (hàm thuần, đích v1.3):

| Policy | Quy tắc | Dùng ở | Thay thế |
|---|---|---|---|
| `can_manage_events(role, status)` | `role = admin` và `status = active` | API-30..35, API-37 | `can_create_event`, `can_manage_event`, `can_assign_speaker` |
| `can_view_event(event_status, is_admin)` | `event_status <> draft` hoặc `is_admin` | API-14, API-15 | Đổi tham số (không còn "owner") |
| `can_view_online_url(is_admin, viewer_participation)` | Admin, hoặc bản ghi tham gia của chính viewer là `attendee` + `registered`, hoặc `speaker` + `approved` | API-15 | Đổi tham số |
| `can_register_as_attendee(actor_status)` | `active` (trạng thái event, hạn, sức chứa là quy tắc của service) | API-17 | Mới |
| `can_apply_as_speaker(actor_status)` | `active` | API-21 | `can_apply_speaker` |
| `can_view_participation(actor_id, role, owner_id)` | Chủ bản ghi hoặc Admin; ngược lại `404` | API-18, 19, 22, 23 | `can_view_registration` |
| `can_cancel_own_participation(actor_id, owner_id)` | Chỉ chủ bản ghi (Attendee hủy, Speaker rút đơn) | API-20, API-25 | Mới |
| `can_edit_own_submission(actor_id, owner_id, participation_status, window_open)` | Chủ, `pending`, hạn nộp đơn còn mở | API-24 | Mới |
| `can_manage_own_submission_files(actor_id, owner_id, participation_status, materials_window_open)` | Chủ, `pending` hoặc `approved`, hạn cập nhật tệp còn mở | API-26, 27, 28 | Mới |
| `can_review_submissions(role)` | Admin (hàng đợi, chi tiết) | API-38, API-39 | `can_review_application` |
| `can_review_submission(actor, applicant_id)` | Admin **và** `actor.id <> applicant_id` (tự duyệt → `403`) | API-40, API-41 | Mới |
| `can_download_submission_file(actor_id, role, owner_id)` | Chủ hoặc Admin; tệp phải `active` (service kiểm tra) | API-29, API-42 | Mới |
| `is_public_program_entry(event_status, participation_status)` | `event_status <> draft` và `participation_status = approved` | API-16 | Mới |
| `can_view_attendees(role)` | Admin. Speaker đã duyệt chỉ thấy số đếm công khai (`registered_count`) | API-36 | Đổi (gộp `can_view_attendee_email`) |
| `can_change_user_status(actor, target_id, target_role)` | `actor.role = admin` và `target.id ≠ actor.id` và `target.role ≠ admin` | API-45, API-46 | Giữ nguyên |

Đã loại khỏi đích v1.3: `can_apply_speaker`, `can_review_application`, `can_edit_own_speaker_profile`, `can_create_event`, `can_manage_event`, `can_assign_speaker`, `is_eligible_speaker`, `can_view_registration` (đổi tên), `can_view_attendee_email` (gộp vào `can_view_attendees`). Không còn khái niệm "Owner của event".

> **Hiện trạng v1.2.** `src/authz/policies.rs` có đúng các hàm đã loại ở trên cộng `can_view_event(event_status, can_manage)`, `can_view_online_url(can_manage, has_registered_registration)`, `can_view_attendees(can_manage)` và `can_change_user_status`; trong đó `can_create_event(role, status)` cho `speaker` và `admin`, `can_manage_event(actor_id, actor_role, actor_status, event_speaker_id)` cho Admin hoặc Speaker có `events.speaker_id = actor.id`, và `services/registrations.rs` gọi `can_manage_event(..., event.speaker_id)` cho danh sách người tham dự. **Chuyển đổi.** M2 thay các lời gọi quản lý event bằng `can_manage_events`; M3 xóa các policy còn lại cùng unit test của chúng và thêm unit test bảng chân trị cho policy mới (15.7).

**Cách chọn mã lỗi** (áp dụng thống nhất cho mọi endpoint ở mục 8):

| Tình huống | Mã |
|---|---|
| Actor không có quyền **xem** tài nguyên (event `draft` với non-Admin, bản ghi tham gia, đơn hoặc tệp của người khác, tệp không thuộc đơn trong path) | `404 not_found`, để không xác nhận tài nguyên tồn tại |
| Route thuộc nhóm `/admin/*` mà actor không phải Admin | `403 forbidden` (từ `RequireAdmin`, trước khi tra tài nguyên; route đã công khai là route quản trị nên không lộ gì) |
| Actor xem được nhưng thiếu quyền thực hiện vì **vai trò/quan hệ** (Admin tự duyệt đơn của chính mình) | `403 forbidden` |
| Actor có quyền nhưng **trạng thái hoặc thời hạn** không cho phép (đơn không còn `pending`, hết hạn nộp đơn hoặc cập nhật tệp, event đã hủy) | `409` với mã cụ thể (8.1, 12.2) |

Thứ tự kiểm tra trong service: validation body (`400`, ở extractor, không phụ thuộc tài nguyên nên không lộ sự tồn tại) → nạp và khóa tài nguyên → quyền (`404`/`403`) → trạng thái và thời hạn (`409`) → quy tắc nghiệp vụ liên trường (`400 validation_failed`, `409`) → ghi.

> **Hiện trạng v1.2.** Có một ngoại lệ (Phase 3): thao tác **ghi** trên event `draft` mà `events.speaker_id` vẫn là actor nhưng actor đã mất quyền Speaker trả `403 forbidden` thay vì `404` (8.6.6, TC-SPK-CON-01 (a)). Ngoại lệ này biến mất ở đích v1.3 vì không còn sở hữu event.

#### 7.10.1. Kiểm tra quyền trong transaction và các race của đích v1.3

**Vấn đề (không đổi về bản chất).** `Actor.role` và `Actor.status` được extractor đọc **trước** khi service mở transaction. Nếu service dựa vào giá trị đó, một thao tác ghi có thể commit dựa trên quyền đã bị thu hồi giữa chừng.

**Bất biến đích v1.3.**

| # | Bất biến | Thực thi bởi |
|---|---|---|
| I1 | Thao tác ghi lên event (tạo, sửa, xóa draft, publish, hủy) chỉ commit nếu tại thời điểm giữ khóa, actor vẫn `role = admin` và `status = active` | Service: `users` (actor) `FOR SHARE` sau khi khóa `events`, policy chạy trên giá trị vừa đọc |
| I2 | Duyệt đơn chỉ commit nếu actor vẫn là Admin `active`, **không phải người nộp đơn**, và người nộp đơn vẫn `active` | Service: `users` (actor, applicant) `FOR SHARE` theo `id` tăng dần; `can_review_submission` |
| I3 | Một user có tối đa **một** bản ghi tham gia hoạt động (`registered`, `pending`, `approved`) cho mỗi event, bất kể loại | PostgreSQL: `uq_event_participations_active`; service: khóa `events FOR UPDATE` trước khi quyết định |
| I4 | `registered_count <= capacity` và `approved_speaker_count <= max_speakers` (nếu đặt) | Khóa `events FOR UPDATE` + cập nhật bằng biểu thức SQL + CHECK (`ck_events_registered_count_range`, `ck_events_approved_speaker_count_range`) |
| I5 | Mỗi chuyển trạng thái của đơn chỉ xảy ra từ trạng thái hợp lệ, đã đọc lại trên dòng đã khóa | Service: `event_participations FOR UPDATE` (và `speaker_submissions FOR UPDATE` khi sửa nội dung) |

**Cơ chế** (isolation `READ COMMITTED`, không dùng `SERIALIZABLE`; thứ tự khóa toàn cục ở 5.6):

`events → event_participations → speaker_submissions → speaker_submission_files → users` (nhiều dòng `users` theo `id` tăng dần). Bỏ qua tầng không cần; không bao giờ khóa tầng trước sau tầng sau. Bảng use case → chuỗi khóa nằm ở 5.6 và không nhắc lại ở đây; riêng phần liên quan tới phân quyền:

| Transaction | Khóa liên quan tới quyền |
|---|---|
| Tạo event | `users` (actor) `FOR SHARE` → `INSERT events` |
| Sửa / xóa draft / publish / hủy event | `events FOR UPDATE` → `users` (actor) `FOR SHARE` → policy → ghi |
| Duyệt / từ chối đơn | `events FOR UPDATE` → `event_participations FOR UPDATE` → `speaker_submissions FOR UPDATE` → `users` (actor, applicant, `id` tăng dần) `FOR SHARE` |
| Khóa / mở khóa user, `create_admin`, đổi mật khẩu, `AuthEmailWorker` | `users FOR UPDATE` |
| Đăng ký tham dự, nộp đơn | Không khóa `users`: `status = active` do `CurrentUser` kiểm tra (như đăng ký tham dự ở v1.2) |

`FOR SHARE` xung đột với `FOR UPDATE` và với `UPDATE` trên cùng dòng, nhưng không xung đột với `FOR SHARE` khác. Dưới `READ COMMITTED`, câu lệnh khóa chờ xong luôn đọc phiên bản mới nhất đã commit của dòng. Không dùng `FOR KEY SHARE` vì khóa này không chặn `UPDATE` cột không phải khóa như `role` hay `status`. `lock_timeout = 3s`; vượt ngưỡng trả `503 service_unavailable` kèm `Retry-After: 1`. Bằng SeaORM: `users::Entity::find().filter(...).order_by_asc(Id).lock_shared()` [F23] trong cùng `DatabaseTransaction`.

**Các race và kết quả** (mỗi dòng tương ứng một thứ tự tuần tự hợp lệ; test ở 15.3 theo họ TC-REV, TC-PART, TC-EVT):

| # | Race | Kết quả |
|---|---|---|
| R1 | Admin A publish đồng thời với việc operator thu hồi vai trò Admin của A | Publish khóa trước: event published hợp lệ, A mất quyền sau đó. Thu hồi commit trước: `FOR SHARE` đọc `role = user`, publish trả `403`, không có dòng outbox |
| R2 | Admin duyệt đơn đồng thời với Admin khóa người nộp | Duyệt khóa `users` (applicant) `FOR SHARE` trước: duyệt thành công, khóa chờ. Khóa tài khoản commit trước: duyệt trả `409 applicant_not_active`, đơn vẫn `pending`, `approved_speaker_count` không đổi |
| R3 | Hai Admin duyệt cùng một đơn | Khóa `events` tuần tự hóa; người thứ hai đọc `approved` và trả `200` (idempotent), một lần tăng `approved_speaker_count`, một `reviewed_by` |
| R4 | Admin duyệt và Admin khác từ chối cùng một đơn | Người đến sau nhận `409 submission_not_pending`; kết quả cuối khớp một thứ tự tuần tự |
| R5 | Duyệt đồng thời với việc Speaker rút đơn | Khóa `events` tuần tự hóa. Rút trước: duyệt trả `409 submission_not_pending`. Duyệt trước: rút giảm `approved_speaker_count` (guarded) |
| R6 | Nhiều Admin duyệt đồng thời khi còn 1 suất `max_speakers` | Khóa `events` + kiểm tra `approved_speaker_count < max_speakers`; đúng một đơn `approved`, các đơn còn lại `409 speaker_limit_reached`. `ck_events_approved_speaker_count_range` là lưới an toàn |
| R7 | Admin hạ `max_speakers` đồng thời với duyệt | Cả hai khóa `events FOR UPDATE`; hạ xuống dưới `approved_speaker_count` trả `409 speaker_limit_below_approved` |
| R8 | Cùng user đăng ký Attendee và nộp đơn trình bày đồng thời cho một event | Khóa `events` + `uq_event_participations_active`: đúng một thành công, bên kia `409 participation_conflict` |
| R9 | Speaker bị từ chối đăng ký Attendee trong lúc người khác lấy suất cuối | Khóa `events` tuần tự hóa: người đến trước lấy suất, người sau `409 event_full`. Không ghi nửa chừng |

Sơ đồ trình tự của R2 nằm ở 9.7. Với R1 trở đi, "trước/sau" nghĩa là thứ tự giành khóa dòng `events` (hoặc `users` ở R2), không phải thứ tự request đến server.

> **Hiện trạng v1.2.** Bất biến cũ chỉ về Speaker: thao tác ghi lên event chỉ commit nếu user vẫn `role = speaker` và `active`; publish thêm điều kiện `speaker_id` còn hợp lệ. Cơ chế dùng thứ tự `speaker_applications → events → users` với `FOR SHARE`/`FOR UPDATE` trên `users` (thu hồi Speaker, khóa tài khoản, duyệt đơn), kèm kịch bản "thu hồi Speaker đồng thời với publish" (9.8 của v1.2, TC-SPK-CON-01). Các đường code này vẫn chạy nguyên trạng cho tới M3 và không khóa các bảng mới, nên không có chu trình khóa trong giai đoạn chuyển tiếp (5.6). Từ M3 chúng bị loại cùng endpoint tương ứng; test TC-SPK-CON-01 được thay bằng họ TC-REV (15.7).

### 7.11. JWT khi vai trò hoặc trạng thái thay đổi

| Sự kiện | `token_version` | Hiệu lực với token đang dùng |
|---|---|---|
| Duyệt, từ chối, rút đơn trình bày; đăng ký, hủy đăng ký tham dự | Không đổi | Ngay lập tức, vì quyền trên bản ghi tham gia đọc từ DB mỗi lần; token không mang loại tham gia |
| Cấp Admin (`create_admin`) | Không đổi | Ngay lập tức, vì role đọc từ DB mỗi request |
| Thu hồi Admin | +1 | Token cũ bị từ chối (`401`); đăng nhập lại để nhận token mới |
| Khóa tài khoản | +1 | Token cũ bị từ chối; dù sao status cũng được kiểm tra mỗi request |
| Reset mật khẩu, đổi mật khẩu | +1 | Mọi phiên khác bị đăng xuất. Đổi mật khẩu trả token mới cho phiên hiện tại |
| Đăng xuất mọi thiết bị | +1 | Mọi token bị từ chối |
| **Chuyển đổi (M3):** `users.role = 'speaker'` → `'user'` | +1 cho từng tài khoản bị chuyển | Token cũ bị từ chối một lần; SPA đăng nhập lại và tải lại `GET /me` nên không còn hiển thị chức năng Speaker toàn cục |

**Kết luận rà soát xử lý role trong JWT.** Giữ nguyên: token không mang role hay loại tham gia, role luôn đọc từ `users` mỗi request. Lý do: (1) role đổi hoặc tài khoản bị khóa có hiệu lực ngay mà không cần danh sách thu hồi (ADR-012); (2) loại tham gia là thuộc tính của từng cặp (event, user) và đổi theo từng thao tác nên không thể nằm trong một token sống 24 giờ; (3) đưa role vào token sẽ buộc quyết định quyền dựa trên dữ liệu có thể cũ, đúng lớp lỗi mà 7.10.1 loại bỏ. Việc tăng `token_version` khi thu hồi vai trò không phải cơ chế an toàn chính: an toàn đến từ kiểm tra trên dòng `users` đã khóa trong transaction. Nó chỉ buộc SPA tải lại trạng thái để không hiện chức năng quản trị cho người đã mất quyền.

> **Hiện trạng v1.2.** Bảng v1.2 liệt kê "Duyệt Speaker (`user → speaker`): `token_version` không đổi" và "Thu hồi Speaker: +1". Cả hai dòng được thay bằng hai dòng đầu và dòng M3 ở trên.

### 7.12. Least privilege

- Không có quyền Speaker toàn cục. Speaker đã duyệt của một event không tạo, sửa, publish, hủy event, không quản lý Speaker hay Attendee khác, không xem email người tham dự, không có quyền Admin nào.
- Speaker chỉ chạm tới đơn và tệp của chính mình, ở event của đơn đó, và chỉ trong cửa sổ thời hạn của event (hạn nộp đơn, hạn cập nhật tệp).
- Admin không có API để tạo Admin khác hay khóa Admin khác; Admin không thể duyệt đơn của chính mình.
- Response DTO không chứa `password`, `api_key`, token, `failed_login_attempts`, `locked_until`, `object_key`, URL ký trước ngoài hai endpoint cấp URL (API-29, API-42).
- Email người tham dự và email người nộp đơn chỉ hiện với Admin. Chương trình công khai không chứa `notes_to_admin`, `review_note`, tệp, email, đơn `pending`/`rejected`/`withdrawn`.
- Kết nối DB runtime dùng role chỉ có quyền DML trên bảng ứng dụng, các bảng v1.2 bị đóng băng chỉ còn `SELECT` (mục 11.15). Khóa truy cập object storage chỉ có quyền trên tiền tố `submission-files/` (11.18).

### 7.13. Ma trận phân quyền

Ký hiệu: ✅ được phép, ❌ không, **Own** chỉ dữ liệu của chính mình. Trục vai trò nền tảng chỉ có `user` và `admin`; quyền theo loại tham gia nằm ở bảng 7.13.2.

#### 7.13.1. Theo vai trò nền tảng

| Thao tác | Guest | User | Admin |
|---|---|---|---|
| Đăng ký tài khoản, đăng nhập, quên mật khẩu | ✅ | — | — |
| Xem/sửa hồ sơ, đổi mật khẩu | ❌ | Own | Own |
| Xem/sửa tùy chọn email | ❌ | Own | Own |
| Xem danh sách, chi tiết event không phải `draft` | ✅ | ✅ | ✅ |
| Xem chương trình công khai của event không phải `draft` | ✅ | ✅ | ✅ |
| Xem event `draft` | ❌ | ❌ | ✅ |
| Xem `online_url` | ❌ | Nếu có bản ghi tham gia hợp lệ (7.13.2) | ✅ |
| Tạo, sửa, xóa draft, publish, hủy event; cấu hình hạn và giới hạn | ❌ | ❌ | ✅ |
| Xem danh sách người tham dự (có email) | ❌ | ❌ | ✅ |
| Đăng ký tham dự (Attendee) | ❌ | ✅ | ✅ |
| Xem, hủy đăng ký của mình | ❌ | Own | Own |
| Nộp đơn trình bày (Speaker) | ❌ | ✅ | ✅ (Admin có thể tự nộp) |
| Xem, rút đơn của mình; sửa đơn khi `pending` và còn hạn | ❌ | Own | Own |
| Tải lên, thay, xóa tệp trình bày của đơn mình | ❌ | Own (đơn `pending` hoặc `approved`, trong hạn cập nhật tệp) | Own (như User) |
| Tải xuống tệp trình bày | ❌ | Own | ✅ (mọi tệp `active`) |
| Xem hàng đợi và chi tiết đơn của người khác | ❌ | ❌ | ✅ |
| Duyệt / từ chối đơn | ❌ | ❌ | ✅ (trừ đơn của chính mình → `403`) |
| Quản lý user (xem, khóa, mở khóa) | ❌ | ❌ | ✅ (trừ Admin, trừ chính mình) |
| Xem thống kê email, xem / retry email lỗi | ❌ | ❌ | ✅ |
| Cấp / thu hồi Admin | ❌ | ❌ | ❌ (chỉ CLI) |

#### 7.13.2. Theo quan hệ với một event (loại tham gia)

Cột là quan hệ của **chính actor** với event đó, độc lập với vai trò nền tảng. "Người khác" là user không có bản ghi tham gia hoạt động ở event.

| Thao tác trên event E | Attendee `registered` | Speaker `pending` | Speaker `approved` | Đã `rejected`/`withdrawn`/`cancelled` | Người khác |
|---|---|---|---|---|---|
| Xem `online_url` | ✅ | ❌ | ✅ | ❌ | ❌ |
| Xem đơn của mình, `review_note` | — | ✅ | ✅ | ✅ (đơn `rejected` hiện `review_note`) | — |
| Sửa nội dung đơn | — | ✅ (trong hạn nộp đơn) | ❌ | ❌ | ❌ |
| Tải lên, thay, xóa tệp | — | ✅ (trong hạn cập nhật tệp) | ✅ (trong hạn cập nhật tệp) | ❌ | ❌ |
| Rút đơn / hủy đăng ký | ✅ (trong hạn hủy) | ✅ (trước `starts_at`) | ✅ (trước `starts_at`) | — | — |
| Xuất hiện trong chương trình công khai | — | ❌ | ✅ | ❌ | — |
| Xem danh sách người tham dự, email người khác | ❌ | ❌ | ❌ | ❌ | ❌ |
| Sửa, publish, hủy event; duyệt đơn | ❌ | ❌ | ❌ | ❌ | ❌ |

Mọi ô "sửa, publish, hủy, duyệt, xem danh sách" chỉ thuộc về Admin (7.13.1). Người đã bị từ chối hoặc đã rút có thể đăng ký Attendee hoặc nộp đơn mới nếu event còn mở (9.9.3).

> **Hiện trạng v1.2** (đã hiện thực, thay thế bởi 7.13.1 và 7.13.2). Ma trận có cột Speaker: Speaker xem được event `draft` của mình ("Owner"), xem `online_url` nếu là Owner, tạo event với `speaker = mình`, sửa/xóa draft/publish/hủy event mình phụ trách, xem danh sách người tham dự không có email; User gửi đơn Speaker, Admin duyệt/từ chối đơn và thu hồi quyền Speaker, Speaker sửa hồ sơ Speaker của mình; Admin chọn và đổi `speaker_id`. Mọi dòng này thuộc mô hình vai trò Speaker toàn cục và bị loại ở M3 (và M2 cho phần quản lý event).

---

## 8. REST API Design

Toàn bộ route dưới đây là **thiết kế** của ứng dụng. Route duy nhất Loco cung cấp sẵn là `/_ping`, `/_health`, `/_readiness`. Route auth của starter (`/api/auth/*`) được đổi prefix và chỉnh hành vi như mô tả.

> **Hiện trạng v1.2 / Đích v1.3 / Chuyển đổi.** Trên `main`, 45 endpoint của danh mục v1.2 đã được hiện thực (Phase 1–5) trên mô hình Speaker toàn cục. Danh mục ở 8.2 là **đích v1.3** (48 endpoint, đánh số `API-01`..`API-48`), chưa hiện thực. Mỗi endpoint của v1.2 có một trong các số phận: giữ nguyên, sửa, bỏ không thay thế, hoặc bỏ và thay bằng tài nguyên khác không tương thích. **Không có endpoint nào "deprecated" và không có cặp cũ/mới cùng hợp lệ**: không tồn tại client bên ngoài (SPA chưa được xây dựng), nên endpoint lỗi thời bị xóa ngay ở phase thay thế nó thay vì chạy song song. Bảng đối chiếu đầy đủ 45 endpoint v1.2 và phase thực hiện nằm ở 16.3; cột "v1.2" ở 8.2 chỉ để đối chiếu nhanh.

### 8.1. Quy ước chung

| Chủ đề | Quy ước |
|---|---|
| Base path | `/api/v1`. SPA và API cùng origin (8.11) nên SPA gọi đường dẫn tương đối. Thay đổi không tương thích ngược sẽ ra `/api/v2`; thêm trường mới vào response không tính là phá vỡ. |
| Định dạng | `Content-Type: application/json; charset=utf-8`. Tên trường `snake_case`. |
| Xác thực | `Authorization: Bearer <access_token>` |
| ID | Trường `id` trong JSON và `{..._id}` trong path là UUID (`pid`). ID số nội bộ không bao giờ xuất hiện. Với bản ghi tham gia, `registration_id` và `submission_id` là `pid` của `event_participations` và `speaker_submissions` tương ứng. |
| Thời gian | RFC 3339, UTC, có hậu tố `Z`, ví dụ `2026-12-20T02:00:00Z`. Đầu vào có offset khác được chuyển về UTC. |
| Request id | Response luôn có header `x-request-id` [Loco]. Client nên gửi kèm khi báo lỗi. |
| Body tối đa | 1 MB (`limit_payload`). **Tệp trình bày không đi qua API**: trình duyệt tải trực tiếp lên object storage bằng URL ký trước (8.8, 11.18), nên giới hạn 1 MB, `timeout_request` 10 giây và `client_max_body_size 1m` của nginx không đổi. |
| Timeout | 10 giây (`timeout_request`), quá hạn trả `408` [Loco] |
| Lỗi ngoài `ErrorDetail` | Đã xác minh ở Phase 1 (V12): JSON, query và validation luôn trả `ErrorDetail` qua `ValidJson`/`ValidQuery`. Ba đường không qua ứng dụng nên không có shape này: route không tồn tại (`404`, trang HTML của middleware `fallback`), sai method (`405`, body rỗng), `408` (body rỗng). Client phân nhánh theo status. |
| Null | Trường không có giá trị trả `null`, không bỏ trường. |
| Trường lạ trong body | Bị bỏ qua. DTO không có trường `status`, `participation_type`, `reviewed_by`, `reviewed_at`, `approved_speaker_count`, `registered_count`, nên không thể ghi các giá trị đó qua body (chống mass assignment, test ở `tests/security`). |
| Chuỗi tùy chọn | Trường chuỗi tùy chọn rỗng sau khi trim được lưu `NULL`. Trường bắt buộc rỗng sau trim là `validation_failed`. |

#### Pagination

- Tham số `page` (≥ 1, mặc định 1) và `page_size` (1–100, mặc định 25). Dựa trên `PaginationQuery` của Loco; app kẹp `page_size` tối đa 100, giá trị ngoài khoảng trả `validation_failed`.
- Response danh sách (`ListResponse { data, meta }`, dùng cho mọi endpoint danh sách):

```json
{
  "data": [ { "...": "..." } ],
  "meta": { "page": 1, "page_size": 25, "total_pages": 4, "total_items": 87 }
}
```

`meta` dùng đúng tên trường của `PagerMeta` [Loco]. Offset pagination đủ cho MVP; nếu danh sách lớn và người dùng duyệt sâu, chuyển sang keyset (Q10).

#### Filtering và sorting

- Chỉ chấp nhận tham số lọc được liệt kê ở từng endpoint; tham số lạ bị bỏ qua.
- `sort=<field>` tăng dần, `sort=-<field>` giảm dần. Mỗi endpoint có danh sách trường được phép; giá trị khác trả `validation_failed`. Luôn thêm `id` làm tiêu chí phụ để thứ tự ổn định giữa các trang.
- Tìm kiếm `q`: 2–100 ký tự, so khớp `ILIKE` với `%`, `_`, `\` trong chuỗi người dùng đã được escape. Truyền qua tham số bind, không nối chuỗi SQL.

#### Error response chuẩn

Cùng shape với `ErrorDetail` của Loco nên lỗi do app sinh và lỗi do framework sinh (ví dụ `401` từ extractor JWT) giống nhau:

```json
{
  "error": "event_full",
  "description": "Sự kiện đã đủ số lượng người tham gia."
}
```

```json
{
  "error": "validation_failed",
  "description": "Dữ liệu không hợp lệ.",
  "errors": {
    "ends_at": [ { "code": "after_starts_at", "message": "ends_at phải sau starts_at" } ],
    "capacity": [ { "code": "range", "message": "capacity phải từ 1 đến 100000", "params": { "min": 1, "max": 100000 } } ]
  }
}
```

- `error`: mã máy đọc, ổn định, `snake_case`. SPA rẽ nhánh theo trường này.
- `description`: thông điệp cho người đọc, có thể đổi nội dung.
- `errors`: chi tiết theo trường (validation) hoặc ngữ cảnh (ví dụ `{"reason": "registration_closed"}`).
- Trường không có giá trị bị **bỏ khỏi** body lỗi (`ErrorDetail` của Loco dùng `skip_serializing_if`). Quy ước "trả `null`, không bỏ trường" ở bảng trên chỉ áp dụng cho response thành công.
- Khi Loco tự từ chối JSON hỏng trước khi tới extractor của app, body có thể chỉ là `{"error": "Bad Request"}`. SPA xử lý mọi `400` không có mã đã biết như `invalid_request`. `ValidJson<T>` của app bắt lỗi parse để trả `invalid_request` trong đa số trường hợp. **[Verify]** các đường rejection còn lọt.

Danh mục mã lỗi ở [mục 12.2](#122-danh-mục-mã-lỗi).

**Quy tắc validation chung** (đã áp dụng từ Phase 1, giữ nguyên ở đích v1.3): thiếu trường bắt buộc hoặc trường bắt buộc là `null` trả `400 invalid_request` (lỗi parse của serde); giá trị có nhưng vi phạm quy tắc (rỗng, quá dài, sai định dạng như email, URL không phải `https`, tên timezone lạ, giá trị enum lạ, ký tự NUL) trả `400 validation_failed` kèm `errors`. Giá trị không parse được theo kiểu của trường (chuỗi thời gian không phải RFC 3339, số thực hoặc chuỗi ở trường số nguyên) là lỗi kiểu nên trả `400 invalid_request`. Lỗi của object lồng nhau báo theo tên trường lá (`type`, `page_size`), lỗi phần tử list báo theo tên trường cha (`tags`). Ví dụ với `reject`: `{}` → `invalid_request`; `{"review_note": ""}` → `validation_failed`, `errors.review_note[0].code = "length"`. `approve` chấp nhận body rỗng.

#### HTTP semantics

| Status | Dùng khi |
|---|---|
| `200 OK` | Đọc thành công; cập nhật hoặc chuyển trạng thái thành công (trả tài nguyên sau thay đổi); lặp lại một chuyển trạng thái đã xảy ra |
| `201 Created` | Tạo tài nguyên mới; kèm header `Location` (trừ khởi tạo tải lên, API-26) |
| `202 Accepted` | Yêu cầu được nhận, phần việc còn lại chạy nền (gửi email) |
| `204 No Content` | Xóa thành công, đăng xuất mọi thiết bị |
| `400` | Request sai định dạng hoặc dữ liệu không hợp lệ (`invalid_request`, `validation_failed`, `invalid_token`) |
| `401` | Chưa xác thực, token sai/hết hạn/bị thu hồi, sai thông tin đăng nhập |
| `403` | Đã xác thực nhưng không đủ quyền, chưa xác minh email, bị khóa, Admin tự duyệt đơn của mình |
| `404` | Không tồn tại hoặc không được phép biết là tồn tại (7.10) |
| `408` | Request quá thời gian [Loco `timeout_request`] |
| `409` | Xung đột với trạng thái hoặc thời hạn hiện tại (đầy chỗ, đã đăng ký, xung đột loại tham gia, đơn không còn `pending`, hết hạn, giới hạn Speaker) |
| `429` | Vượt giới hạn tần suất; kèm `Retry-After` |
| `500` | Lỗi không mong đợi |
| `503` | Tạm thời không xử lý được (lock timeout, DB không sẵn sàng, object storage tạm thời lỗi khi xác minh object ở API-27); kèm `Retry-After`. Lỗi ký URL hoặc cấu hình storage là `500` |

Không dùng `PUT` cho cập nhật một phần; dùng `PATCH` với body chỉ chứa trường cần đổi. Chuyển trạng thái (publish, cancel, approve, reject, withdraw, suspend) là `POST` tới sub-resource hành động vì chúng có quy tắc và tác dụng phụ riêng.

#### Idempotency

| Thao tác | Hành vi khi lặp lại |
|---|---|
| Publish event đã `published` (API-34) | `200`, trả event, không ghi outbox mới (thêm `uq_outbox_events_dedupe_key` làm lưới an toàn) |
| Cancel event đã `cancelled` (API-35) | `200`, không thay đổi |
| Approve đơn đã `approved` / reject đơn đã `rejected` (API-40, API-41) | `200`, không thay đổi, `review_note` giữ nguyên. Chuyển ngược (approve đơn đã `rejected`, reject đơn đã `approved`) trả `409 submission_not_pending` |
| Rút đơn đã `withdrawn` (API-25) | `200`, không thay đổi |
| Đăng ký tham dự khi đã đăng ký (API-17) | `409 already_registered`, `errors.registration_id` chứa id hiện có. An toàn để client retry: không bao giờ tạo bản ghi thứ hai |
| Đăng ký tham dự hoặc nộp đơn khi đang có bản ghi tham gia hoạt động loại khác, hoặc nộp đơn khi đã có đơn hoạt động (API-17, API-21) | `409 participation_conflict`, `errors.participation_type` và `errors.registration_id` hoặc `errors.submission_id` chỉ tới bản ghi hiện có |
| Hủy đăng ký đã hủy (API-20) | `200`, trả bản ghi hiện tại |
| Khởi tạo tải lên khi đang có tệp `pending` (API-26) | Không idempotent theo nghĩa trả lại cùng URL: tệp `pending` cũ chuyển `deleted` (đối tượng của nó được dọn sau) và tạo tệp `pending` mới. Không bao giờ có hai tệp `pending` cho một đơn |
| Hoàn tất tải lên tệp đã `active` (API-27) | `200`, trả tệp hiện tại, không đổi gì |
| Xóa tệp đã `deleted` (API-28) | `204` |
| `PUT /me/notification-preferences` (API-12) | Idempotent theo định nghĩa |
| `POST /auth/register`, `forgot-password`, `resend-verification` | Luôn `202`; lặp lại không tạo user thứ hai, email bị giới hạn bởi cooldown |

Header `Idempotency-Key` tổng quát không có trong MVP (Q9): các thao tác có tác dụng phụ quan trọng đã idempotent tự nhiên nhờ trạng thái và unique constraint (đặc biệt `uq_event_participations_active`).

### 8.2. Danh mục endpoint

Cột "v1.2" là số thứ tự của endpoint tương ứng ở danh mục v1.2 (— là mới hoàn toàn); xem 16.3 cho số phận từng endpoint.

| ID | Method | Path | Mục đích | Quyền / policy | Thành công | v1.2 |
|---|---|---|---|---|---|---|
| API-01 | POST | `/api/v1/auth/register` | Đăng ký tài khoản | Guest | 202 | 1 |
| API-02 | POST | `/api/v1/auth/verify-email` | Xác minh email | Guest | 200 | 2 |
| API-03 | POST | `/api/v1/auth/resend-verification` | Gửi lại email xác minh | Guest | 202 | 3 |
| API-04 | POST | `/api/v1/auth/login` | Đăng nhập | Guest | 200 | 4 |
| API-05 | POST | `/api/v1/auth/forgot-password` | Yêu cầu reset | Guest | 202 | 5 |
| API-06 | POST | `/api/v1/auth/reset-password` | Đặt lại mật khẩu | Guest | 200 | 6 |
| API-07 | POST | `/api/v1/auth/logout-all` | Thu hồi mọi token | `CurrentUser` | 204 | 7 |
| API-08 | GET | `/api/v1/me` | Hồ sơ của tôi | `CurrentUser` | 200 | 8 |
| API-09 | PATCH | `/api/v1/me` | Sửa hồ sơ | `CurrentUser` | 200 | 9 |
| API-10 | POST | `/api/v1/me/password` | Đổi mật khẩu | `CurrentUser` | 200 | 10 |
| API-11 | GET | `/api/v1/me/notification-preferences` | Xem tùy chọn email | `CurrentUser` | 200 | 11 |
| API-12 | PUT | `/api/v1/me/notification-preferences` | Cập nhật tùy chọn email | `CurrentUser` | 200 | 12 |
| API-13 | POST | `/api/v1/notification-preferences/unsubscribe` | Hủy nhận qua link email | Guest + token | 200 | 13 |
| API-14 | GET | `/api/v1/events` | Danh sách event công khai | `can_view_event` | 200 | 24 |
| API-15 | GET | `/api/v1/events/{event_id}` | Chi tiết event | `can_view_event`, `can_view_online_url` | 200 | 25 |
| API-16 | GET | `/api/v1/events/{event_id}/program` | Chương trình công khai (Speaker đã duyệt và chủ đề) | `is_public_program_entry` | 200 | — |
| API-17 | POST | `/api/v1/events/{event_id}/registrations` | Đăng ký tham dự | `can_register_as_attendee` | 201 | 32 |
| API-18 | GET | `/api/v1/me/registrations` | Đăng ký tham dự của tôi | `can_view_participation` | 200 | 14 |
| API-19 | GET | `/api/v1/me/registrations/{registration_id}` | Chi tiết đăng ký | `can_view_participation` | 200 | 15 |
| API-20 | POST | `/api/v1/me/registrations/{registration_id}/cancel` | Hủy đăng ký | `can_cancel_own_participation` | 200 | 16 |
| API-21 | POST | `/api/v1/events/{event_id}/speaker-submissions` | Nộp đơn trình bày | `can_apply_as_speaker` | 201 | — |
| API-22 | GET | `/api/v1/me/speaker-submissions` | Đơn của tôi | `can_view_participation` | 200 | — |
| API-23 | GET | `/api/v1/me/speaker-submissions/{submission_id}` | Chi tiết đơn, phản hồi duyệt, tệp | `can_view_participation` | 200 | — |
| API-24 | PATCH | `/api/v1/me/speaker-submissions/{submission_id}` | Sửa đơn đang chờ duyệt | `can_edit_own_submission` | 200 | — |
| API-25 | POST | `/api/v1/me/speaker-submissions/{submission_id}/withdraw` | Rút đơn | `can_cancel_own_participation` | 200 | — |
| API-26 | POST | `/api/v1/me/speaker-submissions/{submission_id}/files` | Khởi tạo tải lên (presigned PUT) | `can_manage_own_submission_files` | 201 | — |
| API-27 | POST | `/api/v1/me/speaker-submissions/{submission_id}/files/{file_id}/complete` | Hoàn tất và kiểm tra tệp | `can_manage_own_submission_files` | 200 | — |
| API-28 | DELETE | `/api/v1/me/speaker-submissions/{submission_id}/files/{file_id}` | Xóa tệp | `can_manage_own_submission_files` | 204 | — |
| API-29 | GET | `/api/v1/me/speaker-submissions/{submission_id}/files/{file_id}/download-url` | URL tải xuống (presigned GET) | `can_download_submission_file` | 200 | — |
| API-30 | GET | `/api/v1/admin/events` | Mọi event, kể cả draft | `can_manage_events` | 200 | 42 |
| API-31 | POST | `/api/v1/admin/events` | Tạo event | `can_manage_events` | 201 | 26 |
| API-32 | PATCH | `/api/v1/admin/events/{event_id}` | Sửa event, cấu hình hạn và giới hạn | `can_manage_events` | 200 | 27 |
| API-33 | DELETE | `/api/v1/admin/events/{event_id}` | Xóa event draft | `can_manage_events` | 204 | 28 |
| API-34 | POST | `/api/v1/admin/events/{event_id}/publish` | Publish | `can_manage_events` | 200 | 29 |
| API-35 | POST | `/api/v1/admin/events/{event_id}/cancel` | Hủy event | `can_manage_events` | 200 | 30 |
| API-36 | GET | `/api/v1/admin/events/{event_id}/registrations` | Danh sách người tham dự (có email) | `can_view_attendees` | 200 | 31 |
| API-37 | GET | `/api/v1/admin/events/{event_id}/notification-summary` | Thống kê email của event | `can_manage_events` | 200 | 43 |
| API-38 | GET | `/api/v1/admin/speaker-submissions` | Hàng đợi duyệt (lọc `event_id`, `status`) | `can_review_submissions` | 200 | — |
| API-39 | GET | `/api/v1/admin/speaker-submissions/{submission_id}` | Chi tiết đơn, tệp, người nộp | `can_review_submissions` | 200 | — |
| API-40 | POST | `/api/v1/admin/speaker-submissions/{submission_id}/approve` | Duyệt | `can_review_submission` | 200 | — |
| API-41 | POST | `/api/v1/admin/speaker-submissions/{submission_id}/reject` | Từ chối (bắt buộc ghi chú) | `can_review_submission` | 200 | — |
| API-42 | GET | `/api/v1/admin/speaker-submissions/{submission_id}/files/{file_id}/download-url` | URL tải xuống cho Admin | `can_download_submission_file` | 200 | — |
| API-43 | GET | `/api/v1/admin/users` | Danh sách user | `RequireAdmin` | 200 | 37 |
| API-44 | GET | `/api/v1/admin/users/{user_id}` | Chi tiết user | `RequireAdmin` | 200 | 38 |
| API-45 | POST | `/api/v1/admin/users/{user_id}/suspend` | Khóa tài khoản | `can_change_user_status` | 200 | 39 |
| API-46 | POST | `/api/v1/admin/users/{user_id}/reactivate` | Mở khóa | `can_change_user_status` | 200 | 40 |
| API-47 | GET | `/api/v1/admin/email-notifications` | Danh sách email (lọc `failed`) | `RequireAdmin` | 200 | 44 |
| API-48 | POST | `/api/v1/admin/email-notifications/{notification_id}/retry` | Gửi lại email lỗi | `RequireAdmin` | 202 | 45 |
| — | GET | `/_ping`, `/_health`, `/_readiness` | Health check [Loco] | Public (chỉ mở trong mạng nội bộ/LB) | 200 / 503 | — |

Mọi route `/api/v1/admin/*` dùng `RequireAdmin` ở controller; service vẫn gọi policy trên dữ liệu đã khóa (7.10). Route `GET /api/v1/events/...`, `.../program` dùng `OptionalUser`.

> **Chuyển đổi.** Endpoint v1.2 bị xóa không có thay thế: #17 `GET /me/events`, #21 và #22 `/me/speaker-profile`, #23 `GET /speakers/{user_id}`, #41 `POST /admin/users/{id}/revoke-speaker`. Endpoint bị xóa và thay bằng tài nguyên khác, **không tương thích**: #18–#20 (`/me/speaker-applications`, đơn toàn cục) → API-21..API-23 (đơn theo event); #33–#36 (`/admin/speaker-applications`) → API-38..API-41. Endpoint đổi path, cùng ngữ nghĩa trừ quyền sở hữu Speaker: #26–#31 từ `/api/v1/events...` sang `/api/v1/admin/events...` (API-31..API-36). Phase thực hiện: M2 (quản lý event Admin), M3 (đơn trình bày, duyệt, chương trình công khai), M4 (tệp); xem 16.4.

### 8.3. Authentication API

API-01..API-07 giữ nguyên hành vi v1.2 (Phase 1). Chỉ shape `user.role` đổi miền giá trị thành `user` hoặc `admin`.

#### 8.3.1. `POST /api/v1/auth/register` (API-01)

| Mục | Nội dung |
|---|---|
| Body | `email` (string, email hợp lệ, ≤ 254), `password` (12–128), `name` (2–100), `subscribe_event_announcements` (bool, mặc định `false`) |
| Response | `202 {"message": "..."}`, giống nhau dù email đã tồn tại |
| Lỗi | `400 validation_failed`, `429` (proxy) |

```http
POST /api/v1/auth/register
Content-Type: application/json

{
  "email": "lan.nguyen@example.com",
  "password": "correct horse battery staple",
  "name": "Nguyễn Lan",
  "subscribe_event_announcements": true
}
```

```json
{ "message": "Nếu email hợp lệ, chúng tôi đã gửi hướng dẫn xác minh tới hộp thư của bạn." }
```

#### 8.3.2. `POST /api/v1/auth/verify-email` (API-02)

Body `{"token": "<43 ký tự base64url>"}`. `200 {"message": "email_verified"}`. Lỗi `400 invalid_token` (sai, hết hạn, đã dùng).

#### 8.3.3. `POST /api/v1/auth/resend-verification` (API-03) và `POST /api/v1/auth/forgot-password` (API-05)

Body `{"email": "..."}`. Luôn `202` với thông điệp chung. Cooldown 60 giây (theo `email_verification_requested_at` / `reset_requested_at`, tức thời điểm yêu cầu trước được chấp nhận) được áp dụng âm thầm (không trả `429` để không lộ tài khoản tồn tại). Yêu cầu được chấp nhận tăng thế hệ và xóa token cũ, nên link trong email trước đó hết hiệu lực ngay. Email được gửi bởi `AuthEmailWorker` sau khi response đã trả về (10.4.6).

#### 8.3.4. `POST /api/v1/auth/login` (API-04)

```http
POST /api/v1/auth/login
Content-Type: application/json

{ "email": "lan.nguyen@example.com", "password": "correct horse battery staple" }
```

```json
{
  "access_token": "eyJ0eXAiOiJKV1QiLCJhbGciOiJIUzUxMiJ9...",
  "token_type": "Bearer",
  "expires_in": 86400,
  "user": {
    "id": "3f9a1c2e-6a7b-4c1d-9e1f-2b3c4d5e6f70",
    "email": "lan.nguyen@example.com",
    "name": "Nguyễn Lan",
    "role": "user",
    "status": "active",
    "email_verified": true,
    "created_at": "2026-12-01T03:15:00Z"
  }
}
```

`user.role` ∈ `user`, `admin`. Loại tham gia **không** nằm trong `user`; SPA lấy từ `viewer.participation` của từng event (8.5.2) và từ danh sách "của tôi" (API-18, API-22).

| Status | `error` | Khi nào |
|---|---|---|
| 401 | `invalid_credentials` | Sai email/mật khẩu, hoặc đang bị khóa tạm |
| 403 | `email_not_verified` | Mật khẩu đúng, chưa xác minh |
| 403 | `account_suspended` | Mật khẩu đúng, tài khoản bị khóa |
| 400 | `validation_failed` | Thiếu trường |

> **Hiện trạng v1.2.** `user.role` ∈ `user`, `speaker`, `admin`. **Chuyển đổi (M3).** Miền giá trị thu về hai giá trị; SPA chưa tồn tại nên không có client cần tương thích.

#### 8.3.5. `POST /api/v1/auth/reset-password` (API-06)

Body `{"token": "...", "password": "..."}`. `200 {"message": "password_reset"}`. Lỗi `400 invalid_token`, `400 validation_failed`.

#### 8.3.6. `POST /api/v1/auth/logout-all` (API-07)

Không body. `204`. Tăng `token_version`.

### 8.4. User profile và notification preferences

| Endpoint | Body / Params | Response | Lỗi |
|---|---|---|---|
| `GET /me` (API-08) | — | `UserView` (như `user` trong login) | `401`, `403 account_suspended` |
| `PATCH /me` (API-09) | `{"name": "..."}` | `UserView` | `400 validation_failed` |
| `POST /me/password` (API-10) | `{"current_password", "new_password"}` | `200` + cùng shape với login (token mới) | `401 invalid_credentials`, `400 validation_failed` (mật khẩu mới trùng mật khẩu cũ: code `same_as_current`) |
| `GET /me/notification-preferences` (API-11) | — | Danh sách mọi loại trong danh mục, kể cả loại chưa có dòng (trả `email_enabled: false`) | — |
| `PUT /me/notification-preferences` (API-12) | `{"preferences": [{"type": "event_published", "email_enabled": true}]}` | Danh sách sau cập nhật | `400 validation_failed` (loại không tồn tại, trùng loại) |
| `POST /notification-preferences/unsubscribe` (API-13) | `{"token": "..."}` | `200 {"type": "event_published", "email_enabled": false}` | `400 invalid_token` |

```json
{
  "data": [
    { "type": "event_published", "email_enabled": true, "consented_at": "2026-12-01T03:15:00Z" }
  ]
}
```

Tên hiển thị `name` của `UserView` cũng là tên Speaker hiển thị trong chương trình công khai (8.5.3): đổi tên ở `PATCH /me` có hiệu lực ngay ở mọi chương trình.

### 8.5. Event công khai và chương trình công khai

#### 8.5.1. `EventView`

```json
{
  "id": "c1d2e3f4-a5b6-4c7d-8e9f-0a1b2c3d4e5f",
  "title": "Rust trong Production: bài học sau 3 năm",
  "description": "Chia sẻ về vận hành dịch vụ Rust ...",
  "status": "published",
  "starts_at": "2026-12-20T02:00:00Z",
  "ends_at": "2026-12-20T04:00:00Z",
  "timezone": "Asia/Ho_Chi_Minh",
  "location": {
    "type": "hybrid",
    "venue_name": "Toà nhà ABC, phòng 301",
    "venue_address": "123 Đường XYZ, Quận 1, TP.HCM",
    "online_url": null
  },
  "capacity": 100,
  "registered_count": 42,
  "seats_remaining": 58,
  "registration_closes_at": "2026-12-19T17:00:00Z",
  "cancellation_deadline": null,
  "speaker_application_window": { "enabled": true, "closes_at": "2026-12-10T17:00:00Z", "is_open": true },
  "speaker_materials_closes_at": null,
  "max_speakers": 5,
  "approved_speaker_count": 2,
  "published_at": "2026-12-05T09:00:00Z",
  "cancelled_at": null,
  "cancellation_reason": null,
  "created_at": "2026-12-03T07:00:00Z",
  "updated_at": "2026-12-05T09:00:00Z",
  "viewer": {
    "participation": { "type": "attendee", "status": "registered", "registration_id": "f0e1d2c3-b4a5-4968-8776-655443322110", "submission_id": null },
    "can_manage": false
  }
}
```

- So với v1.2: bỏ `speaker`; thêm `speaker_application_window`, `speaker_materials_closes_at`, `max_speakers`, `approved_speaker_count`; `viewer` đổi từ `registration_id`/`registration_status` sang `participation`.
- `online_url` là `null` nếu người xem không thỏa `can_view_online_url`.
- `speaker_application_window.closes_at` và `speaker_materials_closes_at` là giá trị lưu trong DB; `null` nghĩa là "đến `starts_at`" (cùng quy ước như `registration_closes_at`, `cancellation_deadline`). `is_open` do server tính: event `published`, `enabled`, và `now < coalesce(closes_at, starts_at)`. SPA dựa vào `is_open` để hiện nút "Nộp đơn trình bày", không tự so sánh thời gian.
- `max_speakers = null` nghĩa là không giới hạn. `approved_speaker_count` là số đơn `approved` (cũng là số mục của chương trình công khai).
- `viewer` chỉ có khi request có JWT hợp lệ; với guest là `null`. `viewer.participation` mô tả bản ghi tham gia **hoạt động** (`registered`, `pending`, `approved`) của chính viewer ở event này, hoặc `null`. `registration_id` có giá trị khi `type = attendee`, `submission_id` khi `type = speaker`. `viewer.can_manage` chỉ `true` với Admin `active`.
- Danh sách trả bản rút gọn: bỏ `description`, `viewer`.

#### 8.5.2. `GET /api/v1/events` (API-14)

| Tham số | Kiểu | Mặc định | Ghi chú |
|---|---|---|---|
| `status` | `published` / `completed` / `cancelled` | `published` | `draft` không được chấp nhận ở endpoint public |
| `from`, `to` | RFC 3339 | `from = now` khi `status = published` | Lọc theo `starts_at` (`from` bao gồm, `to` không bao gồm) |
| `location_type` | `in_person` / `online` / `hybrid` | — | |
| `q` | string 2–100 | — | Tìm trong `title` |
| `sort` | `starts_at`, `-starts_at`, `published_at`, `-published_at` | `starts_at` | |
| `page`, `page_size` | | 1, 25 | |

Lỗi: `400 validation_failed`. Mã lỗi tham số: `invalid_status`, `invalid_datetime`, `invalid_location_type`, `invalid_sort`, `length` (`q`), `range` (phân trang).

`GET /api/v1/admin/events` (API-30) nhận cùng tham số, `status` chấp nhận thêm `draft`, mặc định không lọc trạng thái và không đặt `from`. Sắp xếp theo `published_at` dùng `NULLS LAST` ở cả hai chiều.

> **Hiện trạng v1.2.** Danh sách nhận thêm tham số `speaker_id` (mã lỗi `invalid_speaker_id`) và `GET /api/v1/me/events` (#17, chỉ `role = speaker`) trả event do Speaker phụ trách. **Chuyển đổi (M2/M3).** Tham số `speaker_id`, mã `invalid_speaker_id` và endpoint #17 bị xóa; không có khái niệm "event của tôi" theo Speaker, danh sách tham gia của user nằm ở API-18 và API-22.

#### 8.5.3. `GET /api/v1/events/{event_id}` (API-15)

`200 EventView`. `404 not_found` nếu không tồn tại hoặc là `draft` mà người xem không phải Admin. Xác thực tùy chọn (`OptionalUser`): có header sai → `401`.

#### 8.5.4. `GET /api/v1/events/{event_id}/program` (API-16)

Chương trình công khai: chỉ Speaker đã duyệt của event và chủ đề của họ. Không cần đăng nhập (`OptionalUser`). Event không tồn tại hoặc `draft` (với non-Admin): `404`. Với event `published`, `completed` hoặc `cancelled`, trả các đơn `approved`.

| Tham số | Giá trị | Mặc định |
|---|---|---|
| `page`, `page_size` | | 1, 25 |

Thứ tự cố định: `reviewed_at` tăng dần, `id` làm tiêu chí phụ (ổn định giữa các trang; không có tham số `sort`).

```json
{
  "data": [
    {
      "submission_id": "8d2f4b6a-1c3e-4f5a-9b7c-0d1e2f3a4b5c",
      "topic_title": "Vận hành Rust trong production",
      "topic_description": "Bài học về observability, rollout và on-call ...",
      "tags": ["rust", "operations"],
      "estimated_duration_minutes": 45,
      "speaker": { "id": "3f9a1c2e-6a7b-4c1d-9e1f-2b3c4d5e6f70", "name": "Nguyễn Lan", "bio": "Backend engineer, 8 năm với Rust và PostgreSQL" }
    }
  ],
  "meta": { "page": 1, "page_size": 25, "total_pages": 1, "total_items": 1 }
}
```

- Điều kiện hiển thị: `is_public_program_entry(event_status, participation_status)`: event không phải `draft` và `event_participations.status = 'approved'`.
- **Không bao giờ** có trong response: đơn `pending`, `rejected`, `withdrawn`; `notes_to_admin`; `review_note`; tệp trình bày hoặc URL tệp; email người nộp; `reviewed_by`. Test dạng "quét secret/field" ở họ TC-PRG (15.3).
- `speaker.id` là `pid` của user; `speaker.name` lấy từ `users.name`; `speaker.bio` lấy từ `speaker_submissions.speaker_bio` (có thể `null`). Cả hai là dữ liệu công khai sau khi duyệt.
- Event `cancelled`: chương trình vẫn trả các đơn đã duyệt và SPA hiển thị cùng nhãn "Sự kiện đã hủy" lấy từ `EventView.status`.
- Lỗi: `404`, `400 validation_failed` (phân trang).

> **Hiện trạng v1.2.** Hồ sơ Speaker công khai (#23 `GET /speakers/{user_id}`) là hồ sơ toàn cục từ `speaker_profiles`. Không có "chương trình" theo event. **Chuyển đổi (M3).** #23 bị xóa; thông tin Speaker công khai chỉ xuất hiện theo event qua API-16.

### 8.6. Admin: quản lý event

Mọi endpoint ở mục này dùng `RequireAdmin` ở controller và `can_manage_events` trong service. Non-Admin nhận `403 forbidden` (route quản trị, không lộ tài nguyên). Path `/api/v1/events` không còn có `POST`, `PATCH`, `DELETE`, `publish`, `cancel` hay danh sách người tham dự.

#### 8.6.1. `POST /api/v1/admin/events` (API-31)

| Trường | Ràng buộc |
|---|---|
| `title` | 3–200 ký tự |
| `description` | 1–20000 ký tự |
| `starts_at` | RFC 3339, `> now` |
| `ends_at` | `> starts_at` |
| `timezone` | Tên IANA hợp lệ, mặc định `UTC` |
| `location.type` | `in_person` / `online` / `hybrid` |
| `location.venue_name` | Bắt buộc với `in_person`, `hybrid`; ≤ 200 |
| `location.venue_address` | ≤ 500, tùy chọn |
| `location.online_url` | Bắt buộc với `online`, `hybrid`; URL `https`, ≤ 2048 |
| `capacity` | Số nguyên 1–100000 (sức chứa Attendee) |
| `registration_closes_at` | Tùy chọn, `<= starts_at` (hạn đăng ký tham dự) |
| `cancellation_deadline` | Tùy chọn, `<= starts_at` (hạn hủy đăng ký) |
| `speaker_applications_enabled` | Tùy chọn, boolean, mặc định `true` |
| `speaker_application_closes_at` | Tùy chọn, `null` = đến `starts_at`; nếu có `<= starts_at` (hạn nộp đơn trình bày) |
| `speaker_materials_closes_at` | Tùy chọn, `null` = đến `starts_at`; nếu có `<= starts_at` (hạn cập nhật tệp trình bày) |
| `max_speakers` | Tùy chọn, `null` = không giới hạn; nếu có 1–1000 (giới hạn Speaker) |

Không có trường Speaker: event không cần Speaker để được tạo hay publish. Trường không thuộc `location.type` được bỏ qua và lưu NULL (ví dụ `online_url` khi `in_person`). `created_by` là Admin gọi API (chỉ audit).

```http
POST /api/v1/admin/events
Authorization: Bearer <token>
Content-Type: application/json

{
  "title": "Rust trong Production: bài học sau 3 năm",
  "description": "Chia sẻ về vận hành dịch vụ Rust ...",
  "starts_at": "2026-12-20T09:00:00+07:00",
  "ends_at": "2026-12-20T11:00:00+07:00",
  "timezone": "Asia/Ho_Chi_Minh",
  "location": {
    "type": "hybrid",
    "venue_name": "Toà nhà ABC, phòng 301",
    "venue_address": "123 Đường XYZ, Quận 1, TP.HCM",
    "online_url": "https://meet.example.com/rust-prod"
  },
  "capacity": 100,
  "registration_closes_at": "2026-12-20T00:00:00+07:00",
  "speaker_applications_enabled": true,
  "speaker_application_closes_at": "2026-12-10T17:00:00+07:00",
  "max_speakers": 5
}
```

Response `201`, `Location: /api/v1/admin/events/{id}` (SPA dùng `id` để gọi các endpoint sau), `EventView` với `status: "draft"`, `registered_count = 0`, `approved_speaker_count = 0`.

Lỗi: `403 forbidden` (không phải Admin), `400 validation_failed` (mã: `after_starts_at`, `deadline_after_start`, `required_for_location_type`, `starts_in_past`, `range`, `length`). Validation thời gian kiểm tra trên giá trị đã chuẩn hóa UTC; các mốc `speaker_*_closes_at` dùng cùng mã `deadline_after_start`.

> **Hiện trạng v1.2.** `POST /api/v1/events` (#26) cho Speaker và Admin, có trường `speaker_id` (mã lỗi `speaker_not_eligible`). **Chuyển đổi (M2).** Endpoint chuyển sang `/api/v1/admin/events`; trường `speaker_id` và mã `speaker_not_eligible`, `speaker_required`, `invalid_speaker_id` bị bỏ.

#### 8.6.2. `PATCH /api/v1/admin/events/{event_id}` (API-32)

Body: tập con các trường của `POST` (trường nullable gửi `null` để xóa giá trị). Quy tắc theo trạng thái ở FR-EVT-04:

- `draft`: sửa mọi trường.
- `published`: sửa nội dung, thời gian, địa điểm, `capacity`, các mốc thời hạn, `speaker_applications_enabled`, `max_speakers`.
- `cancelled`, `completed`: không sửa → `409 invalid_state_transition`.
- Đổi `starts_at`, `ends_at` hoặc bất kỳ mốc thời hạn: kiểm tra lại toàn bộ ràng buộc thời gian trên giá trị sau khi gộp.
- `capacity < registered_count`: `409 capacity_below_registrations`.
- `max_speakers < approved_speaker_count`: `409 speaker_limit_below_approved`, `errors: {"approved_speaker_count": n, "max_speakers": m}`.
- Tắt `speaker_applications_enabled` hoặc dời `speaker_application_closes_at` về quá khứ: không đụng tới đơn `pending` đang có (Admin vẫn duyệt được), nhưng chặn nộp đơn mới và chặn chủ đơn sửa nội dung (cùng cửa sổ với tạo đơn, 9.6).
- Lỗi khác: `404`, `403`, `400 validation_failed`.
- Transaction: `events FOR UPDATE` → `users` (actor) `FOR SHARE` → kiểm tra → ghi (7.10.1).

#### 8.6.3. `DELETE /api/v1/admin/events/{event_id}` (API-33)

`204`. Chỉ `draft`; trạng thái khác `409 invalid_state_transition`. Draft không có bản ghi tham gia (bản ghi tham gia chỉ tồn tại ở event không phải `draft`) nên xóa cứng không vướng FK.

#### 8.6.4. `POST /api/v1/admin/events/{event_id}/publish` (API-34)

Không body. `200 EventView` với `status: "published"`. **Không yêu cầu Speaker**: publish được khi chưa có đơn nào, hoặc chưa có Speaker được duyệt.

| Status | `error` | Khi nào |
|---|---|---|
| 409 | `invalid_state_transition` | Event `cancelled` hoặc `completed` (`errors: {"from": "cancelled", "to": "published"}`) |
| 400 | `validation_failed` | `starts_at` đã qua (`starts_in_past`), mốc đóng đăng ký đã qua (`registration_closes_in_past`) |
| 403 | `forbidden` | Actor không phải Admin `active`, kể cả khi quyền Admin bị thu hồi đồng thời và commit trước (7.10.1, R1) |
| 404 | `not_found` | Event không tồn tại |

Event đã `published`: `200`, không có tác dụng phụ (không ghi outbox mới, không enqueue). Transaction ghi đúng một dòng `outbox_events` (`event.published`) cùng lúc đổi trạng thái. Nếu enqueue sau commit lỗi, response vẫn là `200` với `status: "published"`; thông báo được `outbox_sweep` tiếp tục (2.4.1). Nội dung email không nhắc Speaker (10.6).

> **Hiện trạng v1.2.** `POST /events/{id}/publish` (#29) từ chối khi thiếu Speaker (`speaker_required`) hoặc Speaker không còn hợp lệ (`speaker_not_eligible`) và có ràng buộc DB `ck_events_speaker_required`. **Chuyển đổi.** Ràng buộc bị bỏ ở M1 (để Admin publish không cần Speaker); các mã lỗi trên bị bỏ ở M2.

#### 8.6.5. `POST /api/v1/admin/events/{event_id}/cancel` (API-35)

Body `{"reason": "..."}` (1–1000). `200 EventView`. `409 invalid_state_transition` với `draft` (dùng DELETE) hoặc `completed`. Đã `cancelled`: `200`.

Tác động lên người tham gia (không đổi hàng loạt trạng thái bản ghi; trạng thái hiệu lực suy ra từ event): đăng ký tham dự và đơn trình bày giữ nguyên `status`, `effective_status` thành `event_cancelled`; không nhận đăng ký, đơn mới, sửa đơn, tải tệp mới, duyệt hay từ chối; tệp trình bày được lên lịch xóa theo `ended_file_retention_days` kể từ `events.cancelled_at` (11.18).

#### 8.6.6. `GET /api/v1/admin/events/{event_id}/registrations` (API-36)

Chỉ Admin (`can_view_attendees`). Danh sách **Attendee** của event (`participation_type = 'attendee'`). Tham số `status` (`registered` / `cancelled`, mặc định `registered`), `sort` (`registered_at`, `-registered_at`), phân trang.

```json
{
  "data": [
    { "id": "f0e1d2c3-...", "status": "registered", "registered_at": "2026-12-06T10:00:00Z",
      "attendee": { "id": "9a8b7c6d-...", "name": "Trần Minh", "email": "minh.tran@example.com" } }
  ],
  "meta": { "page": 1, "page_size": 25, "total_pages": 2, "total_items": 42 }
}
```

Speaker không dùng endpoint này; số lượng người tham dự công khai là `registered_count` và `seats_remaining` trong `EventView`. Danh sách Speaker của một event dành cho Admin là API-38 với `event_id`.

> **Hiện trạng v1.2.** `GET /events/{id}/registrations` (#31) cho Owner (không có email) và Admin (có email). **Chuyển đổi (M2).** Chuyển sang `/admin/events/{id}/registrations`, Admin-only, luôn có email.

#### 8.6.7. `GET /api/v1/admin/events/{event_id}/notification-summary` (API-37)

Giữ nguyên v1.2. Response `{"event_id", "outbox_status", "outbox_attempts", "fanout_cursor", "fanout_upper_bound", "recipients_created", "total", "pending", "sending", "sent", "failed", "skipped"}`. `404` nếu event không có dòng outbox hoặc không tồn tại.

### 8.7. Đăng ký tham dự (Attendee)

#### 8.7.1. `POST /api/v1/events/{event_id}/registrations` (API-17)

Không body. Actor phải `active` (đã xác minh vì đã đăng nhập được); policy `can_register_as_attendee`. Bất kỳ user nào, kể cả Admin, đăng ký được.

```json
{
  "id": "f0e1d2c3-b4a5-4968-8776-655443322110",
  "status": "registered",
  "effective_status": "registered",
  "registered_at": "2026-12-06T10:00:00Z",
  "cancelled_at": null,
  "can_cancel_until": "2026-12-20T02:00:00Z",
  "event": { "id": "c1d2e3f4-...", "title": "Rust trong Production ...", "status": "published",
             "starts_at": "2026-12-20T02:00:00Z", "ends_at": "2026-12-20T04:00:00Z" }
}
```

| Status | `error` | `errors` | Khi nào |
|---|---|---|---|
| 201 | — | — | Tạo mới hoặc kích hoạt lại đăng ký đã hủy gần nhất (cùng `id`); `Location: /api/v1/me/registrations/{id}` |
| 404 | `not_found` | — | Event không tồn tại hoặc `draft` |
| 409 | `event_not_open_for_registration` | `{"reason": "cancelled"}`, `"completed"`, `"registration_closed"` | Event không nhận đăng ký |
| 409 | `already_registered` | `{"registration_id": "<uuid>"}` | Đã có đăng ký `registered` |
| 409 | `participation_conflict` | `{"participation_type": "speaker", "submission_id": "<uuid>"}` | Đang có đơn trình bày hoạt động (`pending`/`approved`) ở event này; phải rút đơn trước (9.9) |
| 409 | `event_full` | — | Hết chỗ |
| 503 | `service_unavailable` | — | Lock timeout, kèm `Retry-After: 1` |

Người đã `rejected` hoặc `withdrawn` với đơn trình bày, hoặc đã `cancelled` đăng ký, không bị chặn: nếu event còn mở và còn chỗ thì đăng ký thành công. Sức chứa chỉ đếm Attendee `registered`; Speaker `pending` và `approved` không chiếm chỗ (Q35).

> **Hiện trạng v1.2.** #32 trả `409 already_registered` khi đã đăng ký và dựa vào `uq_event_registrations_event_user` + `ON CONFLICT ... DO UPDATE` để kích hoạt lại; không có khái niệm xung đột loại. **Chuyển đổi (M1).** `uq_event_participations_active` thay ràng buộc cũ; kích hoạt lại thực hiện bằng `UPDATE` có điều kiện trong transaction sau khi khóa event (6.5, 9.5).

#### 8.7.2. `POST /api/v1/me/registrations/{registration_id}/cancel` (API-20)

Không body. `200` registration với `status: "cancelled"`. Chỉ áp dụng cho bản ghi `participation_type = 'attendee'`; `registration_id` của đơn trình bày trả `404`.

| Status | `error` | Khi nào |
|---|---|---|
| 404 | `not_found` | Không tồn tại hoặc không phải của mình |
| 409 | `cancellation_window_closed` | `now >= coalesce(cancellation_deadline, starts_at)` |
| 409 | `event_not_open_for_registration` | Event đã `cancelled` hoặc `completed` (`errors.reason`) |
| 503 | `service_unavailable` | Lock timeout |

Đã hủy trước đó: `200`. Giảm `registered_count` trong cùng transaction (9.9.1).

#### 8.7.3. `GET /api/v1/me/registrations` (API-18) và `GET /api/v1/me/registrations/{registration_id}` (API-19)

| Tham số | Giá trị | Mặc định |
|---|---|---|
| `status` | `registered` / `cancelled` | không lọc |
| `time` | `upcoming` (`event.starts_at >= now`) / `past` / `all` | `all` |
| `sort` | `registered_at`, `-registered_at`, `event_starts_at`, `-event_starts_at` | `-registered_at` |
| `page`, `page_size` | | 1, 25 |

Chỉ bản ghi `attendee` của chính actor. Mỗi phần tử có `effective_status` theo bảng ở 6.5 (`registered`, `cancelled`, `event_cancelled`, `event_completed`). Chi tiết của bản ghi người khác: `404`. Đơn trình bày của user nằm ở API-22.

### 8.8. Đơn trình bày (Speaker) và tệp trình bày

> **Hiện trạng v1.2.** Đơn Speaker là đơn toàn cục (`speaker_applications`, #18–#20) kèm hồ sơ (`speaker_profiles`, #21–#23), không gắn với event nào. **Đích v1.3.** đơn trình bày gắn với **một event và một user** (`event_participations` loại `speaker` + `speaker_submissions`), có chủ đề, tệp tùy chọn và duyệt theo event. Chưa có gì ở mục này được hiện thực.

#### 8.8.1. Shape dữ liệu

`SpeakerSubmissionView` (dành cho chủ đơn):

```json
{
  "id": "8d2f4b6a-1c3e-4f5a-9b7c-0d1e2f3a4b5c",
  "event": { "id": "c1d2e3f4-a5b6-4c7d-8e9f-0a1b2c3d4e5f", "title": "Rust trong Production: bài học sau 3 năm", "status": "published", "starts_at": "2026-12-20T02:00:00Z" },
  "status": "pending",
  "effective_status": "pending",
  "topic_title": "Vận hành Rust trong production",
  "topic_description": "Bài học về observability, rollout và on-call ...",
  "speaker_bio": "Backend engineer, 8 năm với Rust và PostgreSQL",
  "tags": ["rust", "operations"],
  "estimated_duration_minutes": 45,
  "notes_to_admin": "Cần máy chiếu HDMI.",
  "submitted_at": "2026-12-02T08:00:00Z",
  "reviewed_at": null,
  "review_note": null,
  "file": null,
  "can_edit": true,
  "can_manage_files": true,
  "created_at": "2026-12-02T08:00:00Z",
  "updated_at": "2026-12-02T08:00:00Z"
}
```

- `status` là giá trị `event_participations.status` của bản ghi liên kết (nguồn sự thật duy nhất): `pending`, `approved`, `rejected`, `withdrawn`. `effective_status` là giá trị suy ra: `event_cancelled` hoặc `event_completed` khi `status ∈ {pending, approved}` và event đã `cancelled`/`completed`; các trường hợp còn lại bằng `status`.
- `review_note` hiện cho chủ đơn là phản hồi của Admin (bắt buộc khi `rejected`, tùy chọn khi `approved`). `notes_to_admin` chỉ chủ đơn và Admin thấy.
- `file`: `SubmissionFileView` của tệp `active` hoặc `null`. `can_edit` = `can_edit_own_submission` (đơn `pending` và hạn nộp đơn còn mở). `can_manage_files` = `can_manage_own_submission_files` (đơn `pending` hoặc `approved`, hạn cập nhật tệp còn mở). SPA dùng hai cờ này để bật/tắt nút; server vẫn kiểm tra lại.
- Tên Speaker không lưu: lấy từ `users.name` của người nộp.
- Phiên bản Admin (`API-39`) thêm `applicant {id, name, email}` và `reviewed_by {id, name}` (hoặc `null`) và bỏ `can_edit`, `can_manage_files`.

`SubmissionFileView`:

```json
{
  "id": "a1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d",
  "status": "active",
  "original_filename": "rust-prod.pdf",
  "file_kind": "pdf",
  "content_type": "application/pdf",
  "size_bytes": 4821033,
  "completed_at": "2026-12-02T08:05:00Z"
}
```

`original_filename` chỉ để hiển thị (đã làm sạch, 11.18); `object_key` không bao giờ xuất hiện trong response.

#### 8.8.2. `POST /api/v1/events/{event_id}/speaker-submissions` (API-21)

| Trường | Ràng buộc |
|---|---|
| `topic_title` | Bắt buộc, 3–200 ký tự sau trim |
| `topic_description` | Tùy chọn, ≤ 5000 |
| `speaker_bio` | Tùy chọn, ≤ 2000 (công khai sau khi được duyệt) |
| `tags` | Tùy chọn, tối đa 10 phần tử, mỗi phần tử 2–50 ký tự; trùng không phân biệt hoa thường bị loại, giữ thứ tự |
| `estimated_duration_minutes` | Tùy chọn, số nguyên 5–480 |
| `notes_to_admin` | Tùy chọn, ≤ 2000 (riêng tư) |

Tên Speaker lấy từ tài khoản, không có trường nào khác là bắt buộc. Không có trường tệp: tệp tải lên sau khi đơn đã tạo (API-26, 9.6). Ký tự NUL bị từ chối; ký tự điều khiển (trừ xuống dòng trong `topic_description`, `speaker_bio`, `notes_to_admin`) bị loại (11.5).

Response `201`, `Location: /api/v1/me/speaker-submissions/{id}`, `SpeakerSubmissionView` với `status: "pending"`, `file: null`.

| Status | `error` | `errors` | Khi nào |
|---|---|---|---|
| 400 | `invalid_request` / `validation_failed` | | Thiếu `topic_title`; trường vi phạm quy tắc |
| 404 | `not_found` | | Event không tồn tại hoặc `draft` |
| 409 | `event_not_open_for_speaker_applications` | `{"reason": "cancelled"}`, `"completed"`, `"disabled"`, `"closed"` | Event không nhận đơn: `cancelled`/`completed` theo trạng thái event; `disabled` khi `speaker_applications_enabled = false`; `closed` khi `now >= coalesce(speaker_application_closes_at, starts_at)` |
| 409 | `participation_conflict` | `{"participation_type": "attendee" \| "speaker", "registration_id" \| "submission_id": "<uuid>"}` | Đã có bản ghi tham gia hoạt động ở event này (đăng ký Attendee `registered`, hoặc đơn trình bày `pending`/`approved`) |
| 503 | `service_unavailable` | | Lock timeout, kèm `Retry-After: 1` |

Thứ tự đánh giá lý do `event_not_open_for_speaker_applications`: `cancelled`, `completed`, `disabled`, `closed`. Actor `suspended` bị chặn từ extractor (`403 account_suspended`). Hai request đồng thời của cùng user: khóa `events` tuần tự hóa, request sau nhận `409 participation_conflict` kèm `submission_id` của đơn vừa tạo (SPA điều hướng tới đơn đó).

#### 8.8.3. Đơn của tôi: `GET /api/v1/me/speaker-submissions` (API-22) và `GET /api/v1/me/speaker-submissions/{submission_id}` (API-23)

Danh sách: `ListResponse<SpeakerSubmissionView>` (không có `file`, `notes_to_admin`, `speaker_bio`, `topic_description` để gọn). Tham số: `status` (`pending`/`approved`/`rejected`/`withdrawn`, mặc định không lọc), `event_id` (UUID), `sort` (`submitted_at`, `-submitted_at`; mặc định `-submitted_at`), phân trang. Chi tiết trả `SpeakerSubmissionView` đầy đủ. Đơn của người khác: `404` (cả hai endpoint). Chủ đơn thấy cả đơn `rejected` và `withdrawn` của mình (lịch sử); chỉ phần tệp bị dọn theo chính sách lưu trữ (11.18).

#### 8.8.4. `PATCH /api/v1/me/speaker-submissions/{submission_id}` (API-24)

Chỉ sửa nội dung khi đơn `pending` và hạn nộp đơn còn mở. Body: tập con các trường của API-21 (trường nullable gửi `null` để xóa; `topic_title` không được `null`). Trả `200 SpeakerSubmissionView`.

| Status | `error` | Khi nào |
|---|---|---|
| 404 | `not_found` | Không phải đơn của mình |
| 409 | `submission_not_pending` | `errors.status` = trạng thái hiện tại (đơn đã `approved`, `rejected`, `withdrawn`) |
| 409 | `event_not_open_for_speaker_applications` | Cùng cửa sổ với tạo đơn: event `cancelled`/`completed`, `disabled`, hoặc `closed` |
| 400 | `validation_failed` | Như API-21 |
| 503 | `service_unavailable` | Lock timeout |

Sửa đơn giữ `submitted_at`, cập nhật `updated_at`; không đổi trạng thái. Đơn đã `approved` không sửa nội dung được: thay đổi chủ đề sau duyệt đi qua rút đơn và nộp lại (nếu còn hạn). Khóa: `events FOR SHARE` → `event_participations FOR SHARE` → `speaker_submissions FOR UPDATE` (5.6).

#### 8.8.5. `POST /api/v1/me/speaker-submissions/{submission_id}/withdraw` (API-25)

Không body. Chủ đơn rút đơn `pending` hoặc `approved`. `200 SpeakerSubmissionView` với `status: "withdrawn"`. Đơn đã `withdrawn`: `200` (idempotent).

| Status | `error` | Khi nào |
|---|---|---|
| 404 | `not_found` | Không phải đơn của mình |
| 409 | `submission_not_pending` | Đơn đã `rejected` (trạng thái cuối); `errors.status = "rejected"` |
| 409 | `event_not_open_for_speaker_applications` | Event `cancelled` hoặc `completed` (`errors.reason`) |
| 409 | `withdrawal_window_closed` | `now >= starts_at` |
| 503 | `service_unavailable` | Lock timeout |

Rút đơn `approved` giảm `approved_speaker_count` (guarded) trong cùng transaction và đưa Speaker ra khỏi chương trình công khai. Tệp của đơn đã rút được lên lịch xóa sau `ended_file_retention_days` (11.18).

#### 8.8.6. `POST /api/v1/me/speaker-submissions/{submission_id}/files` (API-26): khởi tạo tải lên

Dùng cho cả tải lần đầu và thay thế. Body:

| Trường | Ràng buộc |
|---|---|
| `filename` | 1–255 ký tự; phần mở rộng `.pdf` hoặc `.pptx` (không phân biệt hoa thường); không chứa ký tự điều khiển |
| `content_type` | Đúng một trong `application/pdf` (với `.pdf`) hoặc `application/vnd.openxmlformats-officedocument.presentationml.presentation` (với `.pptx`) |
| `size_bytes` | Số nguyên 1..`settings.submission_files.max_size_bytes` (mặc định 26214400) |

Response `201`:

```json
{
  "file": { "id": "a1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d", "status": "pending", "original_filename": "rust-prod.pdf", "file_kind": "pdf", "content_type": "application/pdf", "size_bytes": null, "completed_at": null },
  "upload": {
    "method": "PUT",
    "url": "https://storage.example.com/<bucket>/submission-files/a1b2c3d4-...?X-Amz-Signature=...",
    "headers": { "Content-Type": "application/pdf" },
    "expires_at": "2026-12-02T08:15:00Z"
  }
}
```

| Status | `error` | `errors` | Khi nào |
|---|---|---|---|
| 400 | `validation_failed` | `filename[0].code = extension_not_allowed`; `content_type[0].code = content_type_mismatch`; `size_bytes[0].code = range` (`params.min`, `params.max`) | Tệp không đạt metadata |
| 404 | `not_found` | | Không phải đơn của mình |
| 409 | `submission_not_pending` | `{"status": "<trạng thái>"}` | Đơn `rejected` hoặc `withdrawn` (không còn quản lý tệp) |
| 409 | `event_not_open_for_speaker_applications` | `{"reason": "cancelled" \| "completed"}` | Event đã hủy hoặc kết thúc |
| 409 | `materials_window_closed` | `{"reason": "closed"}` | `now >= coalesce(speaker_materials_closes_at, starts_at)` |
| 409 | `upload_not_pending` | | Vi phạm `uq_speaker_submission_files_one_pending` do race (lưới an toàn) |
| 409 | `upload_limit_reached` | `{"limit": 5, "window_seconds": 3600}` | Đơn đã có `max_upload_inits_per_hour` dòng `speaker_submission_files` tạo trong 60 phút gần nhất (đếm dưới khóa `speaker_submissions FOR UPDATE`, 4.5.3) |
| 503 | `service_unavailable` | | Lock timeout, kèm `Retry-After: 1` |
| 500 | `internal_server_error` | | Lỗi ký URL cục bộ, credential ký không hợp lệ hoặc thiếu cấu hình storage (ký không gọi mạng, nên không bao giờ là `503`). Nếu lỗi xảy ra sau khi dòng `pending` đã commit, dòng đó hết hạn và bị dọn; lần init sau thay thế dòng đó (4.5.9) |

Server tạo dòng `speaker_submission_files` (`pending`, `object_key = submission-files/<file_pid>`, `upload_expires_at = now + upload_url_ttl_seconds`) **trước**, rồi mới ký URL (quy tắc "row first, URL second"). Nếu đơn đang có tệp `pending` khác, tệp đó chuyển `deleted` trong cùng transaction (đối tượng của nó được `submission_file_cleanup` xóa). Chỉ `Content-Type` được ký; storage không giới hạn kích thước một PUT, nên kích thước được kiểm tra ở API-27 (rủi ro tồn dư, 11.18). Mỗi đơn chỉ được khởi tạo tối đa `max_upload_inits_per_hour` lần trong 60 phút (`409 upload_limit_reached`), vì URL của dòng `pending` bị thay vẫn còn hiệu lực tới `upload_expires_at`; ngoài ra có giới hạn tần suất ở edge (11.10).

#### 8.8.7. `POST /api/v1/me/speaker-submissions/{submission_id}/files/{file_id}/complete` (API-27): hoàn tất và kiểm tra

Không body. Gọi sau khi trình duyệt `PUT` xong. Thứ tự xử lý (4.5.3): (1) xác thực và phân quyền; (2) nạp dòng tệp và kiểm tra trạng thái (`active` trả `200`, không `pending` trả `409 upload_not_pending`); (3) kiểm tra hạn `upload_expires_at + pending_upload_grace_seconds` và (4) trả `409 upload_expired` nếu đã quá hạn, **trước khi gọi storage**; (5) chỉ với dòng `pending` còn hạn, server (ngoài transaction DB) gọi `storage.stat` (kích thước thực phải bằng `declared_size_bytes` và không vượt tối đa) và đọc vài byte đầu bằng `download_stream` (PDF bắt đầu `%PDF-`, PPTX bắt đầu `PK\x03\x04`); (6) phân loại kết quả storage theo 4.5.9; (7) chỉ khi mọi kiểm tra đạt, transaction kiểm tra lại dưới khóa rồi đưa tệp lên `active` và chuyển tệp `active` trước đó thành `superseded`.

| Status | `error` | `errors` | Khi nào |
|---|---|---|---|
| 200 | — | | `SubmissionFileView` với `status: "active"` (kể cả khi đã `active` từ lần gọi trước) |
| 400 | `validation_failed` | `file[0].code` ∈ `file_too_large`, `file_size_mismatch`, `file_signature_mismatch`, `file_missing` | Tệp không đạt kiểm tra; dòng chuyển `rejected` với `rejection_reason` tương ứng, đối tượng bị xóa ở lần dọn tiếp theo |
| 404 | `not_found` | | `submission_id` không phải của mình, hoặc `file_id` không thuộc đơn đó |
| 409 | `upload_expired` | `{"reason": "expired"}` | `now >= upload_expires_at + pending_upload_grace_seconds`, kiểm tra trước khi gọi storage nên không phụ thuộc kết quả `stat` (dòng chuyển `expired` ở lần dọn tiếp theo). Trong khoảng grace, complete vẫn được chấp nhận (4.5.3) |
| 409 | `upload_not_pending` | | Tệp không `pending` (đã `rejected`, `expired`, `superseded`, `deleted`, hoặc bị khởi tạo lại thay thế) |
| 409 | `submission_not_pending` / `materials_window_closed` / `event_not_open_for_speaker_applications` | Như 8.8.6 (`status`, `reason = closed`, `reason`) | Trạng thái đơn, cửa sổ hoặc event không còn cho phép tại thời điểm commit |
| 503 | `service_unavailable` | | Storage không sẵn sàng khi `stat` hoặc đọc đầu tệp (timeout, lỗi mạng, `5xx`), kèm `Retry-After: 1`. Dòng giữ `pending`; client gọi lại được |
| 503 | `service_unavailable` | | Storage trả `403` PermissionDenied khi `stat` hoặc đọc đầu tệp, kèm `Retry-After: 5`. Không xác định được object thiếu hay khóa thiếu quyền, nên **không** gán `file_missing`; dòng giữ `pending`, hạn không được kéo dài; SPA gọi lại tối đa 3 lần; log `storage_permission_denied` và cảnh báo vận hành theo 4.5.9 |
| 500 | `internal_server_error` | | Lỗi storage không phân loại được (cấu hình sai, phản hồi không mong đợi); dòng giữ `pending` |
| 500 | `internal_server_error` | | `stat` thành công nhưng không trả kích thước (`content_length = None`): dòng giữ `pending`, log `error` `storage_metadata_missing`; không complete được cho tới khi storage trả đủ metadata (hạn của dòng không được kéo dài) |
| 503 | `service_unavailable` | | Lock timeout khi transaction cuối khóa dòng, kèm `Retry-After: 1` |

Chỉ `stat` trả NotFound mới dẫn tới `file_missing` (4.5.9). Chi tiết trình tự và race ở 9.8. Quy tắc ghi chung: không bao giờ giữ transaction DB trong lúc gọi storage.

#### 8.8.8. `DELETE /api/v1/me/speaker-submissions/{submission_id}/files/{file_id}` (API-28)

`204`. Tệp `active` hoặc `pending` chuyển `deleted` trong cửa sổ cập nhật tệp; tệp đã `deleted`: `204` (idempotent). Tệp ở trạng thái `superseded`, `rejected`, `expired`: `409 upload_not_pending`. Đơn không phải của mình hoặc `file_id` không thuộc đơn: `404`. Ngoài cửa sổ: `409 materials_window_closed` với `errors.reason = closed` (cùng body như 8.8.6). Đối tượng được xóa bởi `submission_file_cleanup`, không xóa đồng bộ trong request.

#### 8.8.9. `GET /api/v1/me/speaker-submissions/{submission_id}/files/{file_id}/download-url` (API-29)

Chủ đơn nhận URL tải xuống ký trước cho tệp `active` của đơn mình. `200 {"url": "https://.../submission-files/<file_pid>?X-Amz-...", "expires_at": "2026-12-02T08:20:00Z"}`, TTL `download_url_ttl_seconds` (300 giây). Response có `Cache-Control: no-store`.

| Status | `error` | Khi nào |
|---|---|---|
| 404 | `not_found` | Đơn không phải của mình, tệp không thuộc đơn, hoặc tệp không `active` (đã thay thế, xóa, bị từ chối, chưa hoàn tất) |
| 500 | `internal_server_error` | Lỗi ký URL cục bộ, credential ký không hợp lệ hoặc thiếu cấu hình storage (ký không gọi mạng, 4.5.9) |

SPA mở URL bằng điều hướng (thẻ `<a>` hoặc cửa sổ mới), không bằng `fetch` (8.11.3). Mỗi lần cấp URL được ghi log mức `info` kèm `file_pid` và `user_pid`, không kèm URL (11.13).

### 8.9. Admin: duyệt đơn trình bày

Mọi endpoint ở mục này dùng `RequireAdmin`.

| Endpoint | Params / Body | Response | Lỗi |
|---|---|---|---|
| `GET /admin/speaker-submissions` (API-38) | `event_id` (UUID), `status` (`pending` / `approved` / `rejected` / `withdrawn`, mặc định `pending`), `sort` (`submitted_at`, `-submitted_at`; mặc định `submitted_at`), phân trang | `ListResponse` các phần tử tóm tắt (bên dưới) | `400 validation_failed`, `403` |
| `GET /admin/speaker-submissions/{submission_id}` (API-39) | — | `SpeakerSubmissionView` bản Admin (kèm `applicant`, `reviewed_by`, `file`) | `404` |
| `POST /admin/speaker-submissions/{submission_id}/approve` (API-40) | `{"review_note": "..."}` tùy chọn (1–1000) | `200` đơn sau duyệt | `403 forbidden` (đơn của chính mình), `404`, `409 submission_not_pending`, `409 speaker_limit_reached`, `409 applicant_not_active`, `409 event_not_open_for_speaker_applications`, `503` |
| `POST /admin/speaker-submissions/{submission_id}/reject` (API-41) | `{"review_note": "..."}` bắt buộc (1–1000) | `200` đơn sau từ chối | `403 forbidden`, `404`, `409 submission_not_pending`, `409 event_not_open_for_speaker_applications`, `400 validation_failed`, `503` |
| `GET /admin/speaker-submissions/{submission_id}/files/{file_id}/download-url` (API-42) | — | `200 {"url", "expires_at"}` (như API-29) | `404` (tệp không thuộc đơn hoặc không `active`), `500 internal_server_error` (lỗi ký URL hoặc cấu hình storage, 4.5.9) |

Phần tử tóm tắt của API-38:

```json
{
  "id": "8d2f4b6a-1c3e-4f5a-9b7c-0d1e2f3a4b5c",
  "event": { "id": "c1d2e3f4-a5b6-4c7d-8e9f-0a1b2c3d4e5f", "title": "Rust trong Production ...", "status": "published", "starts_at": "2026-12-20T02:00:00Z" },
  "status": "pending",
  "topic_title": "Vận hành Rust trong production",
  "tags": ["rust", "operations"],
  "has_file": true,
  "applicant": { "id": "3f9a1c2e-...", "name": "Nguyễn Lan", "email": "lan.nguyen@example.com" },
  "submitted_at": "2026-12-02T08:00:00Z",
  "reviewed_at": null
}
```

Quy tắc duyệt (chi tiết trình tự và khóa ở 9.7):

- **Approve** từ `pending` khi: event `published`, `starts_at > now`, `approved_speaker_count < max_speakers` (nếu đặt), người nộp `active`, Admin khác người nộp. Cùng transaction: `status = approved`, `reviewed_by`, `reviewed_at`, `review_note` (nếu có), `approved_speaker_count + 1`. Đơn đã `approved`: `200` (không đổi). Đơn `rejected` hoặc `withdrawn`: `409 submission_not_pending`.
- **Reject** từ `pending`: `status = rejected`, `reviewed_by`, `reviewed_at`, `review_note` bắt buộc. Không đổi bộ đếm. Đơn đã `rejected`: `200` (ghi chú giữ nguyên). Đơn `approved` hoặc `withdrawn`: `409 submission_not_pending`.
- Event không `published` (`cancelled`, `completed`) hoặc đã qua `starts_at` khi duyệt: `409 event_not_open_for_speaker_applications` với `reason` `cancelled`, `completed` hoặc `closed`.
- Admin không thể duyệt hoặc từ chối đơn của chính mình: `403 forbidden` (kiểm tra trước các kiểm tra trạng thái, 7.10).
- `speaker_limit_reached`: `errors: {"max_speakers": n}`.
- Admin không thể mở lại đơn `rejected` (Q38) và không thể gỡ một Speaker đã `approved` trong MVP (Q42): Speaker tự rút đơn.
- Danh sách Speaker và chủ đề đã duyệt của một event: API-38 với `event_id` và `status=approved`; bản công khai là API-16.
- Duyệt hoặc từ chối **không** phát thông báo event-wide. Email quyết định tới người nộp là tính năng bổ sung tùy chọn (Q36, 10.13); lõi MVP hiển thị trạng thái và `review_note` ở "Đơn của tôi".

> **Hiện trạng v1.2.** #33–#36 duyệt đơn Speaker toàn cục: approve đổi `users.role` và upsert `speaker_profiles`; body dùng trường `note`; lỗi `application_not_pending`. **Chuyển đổi (M3).** Bốn endpoint bị xóa; API-38..API-41 thay thế với `review_note` và `submission_not_pending`.

### 8.10. Admin API khác

| Endpoint | Params / Body | Response | Lỗi |
|---|---|---|---|
| `GET /admin/users` (API-43) | `role` (`user` / `admin`), `status`, `q` (email hoặc tên), `sort` (`created_at`, `-created_at`, `email`), phân trang | `AdminUserView` (thêm `status_reason`, `last_login_at`, `email_verified_at`) | `400 validation_failed` (kể cả giá trị `speaker` của v1.2) |
| `GET /admin/users/{user_id}` (API-44) | — | `AdminUserView` + `registration_count` (số bản ghi tham gia loại `attendee`, mọi trạng thái), `speaker_submission_count` (số bản ghi loại `speaker`, mọi trạng thái) | `404` |
| `POST /admin/users/{user_id}/suspend` (API-45) | `{"reason": "1–1000 ký tự"}` | `200 AdminUserView` | `403 forbidden` (Admin hoặc chính mình); đã `suspended` → `200` |
| `POST /admin/users/{user_id}/reactivate` (API-46) | — | `200` | đã `active` → `200` |
| `GET /admin/email-notifications` (API-47) | `status` (mặc định `failed`), `event_id`, `sort` (`-created_at`, `-failed_at`), phân trang | Danh sách có `recipient_email` đã che một phần, `attempts`, `last_error_code`, `last_error` | — |
| `POST /admin/email-notifications/{notification_id}/retry` (API-48) | — | `202` bản ghi với `status: "pending"`. Một `UPDATE ... WHERE status = 'failed'`: `attempts = 0`, `available_at = now()`, `queued_at = now()`, xóa lỗi; sau commit enqueue unique `email:<id>` (nếu lỗi, sweep enqueue sau `requeue_after`) | `409 invalid_state_transition` nếu không phải `failed` |

Khóa tài khoản (API-45) tăng `token_version` và thu hồi yêu cầu reset (7.7), nhưng không đổi trạng thái bản ghi tham gia của user (7.8).

> **Hiện trạng v1.2.** `GET /admin/users/{id}` (#38) trả thêm `managed_event_count` (event có `speaker_id = user`) và `POST /admin/users/{id}/revoke-speaker` (#41, body `{"reason"}`, `409 invalid_state_transition` nếu không phải Speaker) tồn tại. **Chuyển đổi (M2/M3).** `managed_event_count` bị bỏ (M2, khi `speaker_id` đóng băng) và `revoke-speaker` bị xóa (M3).

### 8.11. Hợp đồng tích hợp SPA và UX

Mục này mô tả hợp đồng giữa SPA Vite + React và API, cùng các màn hình, trạng thái giao diện và ràng buộc truy cập. Không có mã. Nguồn phong cách thị giác: `docs/UI_DESIGN/` (tokens, theme).

> **Hiện trạng v1.2.** Kiến trúc đã được chốt: Vite + React SPA do `static` middleware của Loco phục vụ cùng origin. **Repo chưa có mã frontend** (không có dự án Vite). Cấu hình hiện hành còn dấu vết của giả định frontend khác origin: `config/development.yaml` có CORS `allow_origins: ["http://localhost:3000"]`, `config/production.yaml` có CORS `allow_origins: [FRONTEND_ORIGIN]` và `allow_credentials: false`, và chưa có `static` middleware; CSP production là `default-src 'self'; script-src 'self'; connect-src 'self'; ... frame-ancestors 'none'` (SEC-01). **Đích v1.3.** Giả định khác origin bị bỏ hoàn toàn (không Next.js, không host frontend riêng, không CDN origin khác, không CORS cho API). **Chuyển đổi.** Gỡ `FRONTEND_ORIGIN` và `server.middlewares.cors`, thêm `static` middleware và cấu hình CSP/CORS của bucket cùng release đưa SPA vào image (13, 14, 16.4; CORS bucket và `connect-src` ở M4).

#### 8.11.1. Kiến trúc cùng origin

```mermaid
flowchart LR
    B[Trình duyệt<br/>SPA Vite + React] -->|1. GET /, /assets/*<br/>route client fallback index.html| L[Loco static middleware]
    B -->|2. fetch /api/v1/*<br/>Authorization Bearer, cùng origin| A[Loco API]
    B -->|3. PUT một lần<br/>URL ký trước, không có Authorization| S[(Object storage riêng tư<br/>origin riêng)]
    B -->|4. Điều hướng GET<br/>URL tải xuống ký trước| S
    A -->|presign, stat, download_stream, delete<br/>khóa truy cập chỉ ở server| S
    A --> D[(PostgreSQL)]
```

| Chủ đề | Hợp đồng đích v1.3 |
|---|---|
| Phục vụ SPA | Bản build (`vite build`) nằm trong cùng Docker image; `static` middleware của Loco phục vụ `index.html` và `assets/` ở cùng origin với `/api/v1`. Route phía client (ví dụ `/events/<id>`) được trả `index.html` (fallback) |
| Không nuốt API | Fallback không bao giờ áp dụng cho `/api/*`, `/_ping`, `/_health`, `/_readiness`: route API không tồn tại phải trả `404` của API, không phải `index.html`. [Verify V21] |
| Không gian route | Route client không bắt đầu bằng `/api/` hoặc `/_`. SPA gọi API bằng đường dẫn tương đối `/api/v1/...` |
| Dev | Vite dev server proxy `/api` tới `localhost:5150` nên dev cũng cùng origin; không cần CORS |
| CORS của API | Không có: tắt hoàn toàn. `FRONTEND_URL` giữ lại cho link trong email và bằng origin công khai của ứng dụng |
| Lưu JWT | `sessionStorage` kèm CSP chặt (11.2); không `localStorage`, không cookie xác thực (do đó không CSRF, 11.8) |
| Gắn `Authorization` | Chỉ qua một wrapper `fetch` duy nhất, chỉ cho URL cùng origin bắt đầu `/api/`. **Không bao giờ** gắn vào URL object storage: header này làm hỏng chữ ký URL ký trước và làm lộ JWT cho origin khác |
| Thời gian hiển thị | API trả UTC; SPA định dạng theo `event.timezone` của từng event, kèm múi giờ |
| Khóa lưu trữ phía client | Chỉ `access_token` và `expires_at`; thông tin user (`GET /me`) giữ trong bộ nhớ và nạp lại sau khi tải trang |

#### 8.11.2. Hợp đồng gọi API và xử lý lỗi

- `401` (`unauthorized`, `invalid_token`) ở route không phải đăng nhập: xóa token, chuyển tới `/login?next=<đường dẫn hiện tại>`. `401 invalid_credentials` ở màn hình đăng nhập chỉ hiện lỗi.
- `403 account_suspended`: màn hình khóa tài khoản (không có thao tác nào khác ngoài đăng xuất). `403 forbidden`: trang "Bạn không có quyền thực hiện thao tác này"; `404` cho tài nguyên người dùng không được thấy hiển thị như "không tìm thấy".
- `408`, `503`, lỗi mạng: banner "Hệ thống bận, thử lại"; với `503` có `Retry-After`, nút "Thử lại" bị vô hiệu cho tới hết thời gian đó. Thao tác ghi chỉ được tự thử lại khi idempotent (8.1) hoặc người dùng bấm lại.
- `429`: thông báo kèm `Retry-After`.
- Mọi lỗi giữ `x-request-id` để người dùng báo cáo.
- Chặn gửi hai lần: nút hành động bị vô hiệu trong khi request đang chạy; vì server idempotent, gửi trùng cũng an toàn.

| `error` (và `reason`) | Thông điệp gợi ý cho người dùng | Hành vi SPA |
|---|---|---|
| `event_full` | "Sự kiện đã đủ người tham dự." | Làm mới `EventView`, ẩn nút đăng ký |
| `event_not_open_for_registration` (`registration_closed`, `cancelled`, `completed`) | "Sự kiện không còn nhận đăng ký." | Làm mới `EventView` |
| `already_registered` | "Bạn đã đăng ký sự kiện này." | Mở đăng ký hiện có (`registration_id`) |
| `participation_conflict` (`participation_type`) | "Bạn đang tham gia sự kiện này với tư cách khác. Hãy hủy hoặc rút trước khi chuyển." | Hiện liên kết tới bản ghi hiện có (`registration_id` hoặc `submission_id`) |
| `event_not_open_for_speaker_applications` (`disabled`, `closed`, `cancelled`, `completed`) | "Sự kiện không nhận đơn trình bày (hoặc đã hết hạn)." | Làm mới `EventView`, ẩn form |
| `submission_not_pending` | "Đơn không còn ở trạng thái chờ duyệt." | Tải lại đơn |
| `materials_window_closed` | "Đã hết hạn cập nhật tệp trình bày." | Vô hiệu bộ tải lên |
| `withdrawal_window_closed` | "Không thể rút đơn sau thời điểm bắt đầu sự kiện." | Ẩn nút rút |
| `cancellation_window_closed` | "Đã quá hạn hủy đăng ký." | Ẩn nút hủy |
| `speaker_limit_reached` (Admin) | "Sự kiện đã đủ số Speaker được duyệt." | Vô hiệu nút Duyệt |
| `speaker_limit_below_approved` (Admin) | "Giới hạn Speaker không được thấp hơn số Speaker đã duyệt." | Lỗi tại trường `max_speakers` |
| `capacity_below_registrations` (Admin) | "Sức chứa không được thấp hơn số người đã đăng ký." | Lỗi tại trường `capacity` |
| `applicant_not_active` (Admin) | "Tài khoản người nộp đang bị khóa." | Vô hiệu nút Duyệt |
| `upload_expired` | "Phiên tải lên đã hết hạn. Hãy chọn tệp và thử lại." | Quay về bước chọn tệp (khởi tạo lại) |
| `upload_limit_reached` | "Bạn đã khởi tạo tải lên quá nhiều lần. Hãy thử lại sau." | Vô hiệu nút tải lên trong `window_seconds`, giữ tệp hiện hành |
| `upload_not_pending` | "Lượt tải lên này không còn hiệu lực." | Quay về bước chọn tệp |
| `validation_failed` (`file_too_large`, `file_size_mismatch`, `file_signature_mismatch`, `file_missing`) | "Tệp không hợp lệ: quá lớn, sai định dạng hoặc chưa tải lên đầy đủ." | Quay về bước chọn tệp |
| `service_unavailable` ở API-27 | "Chưa xác nhận được tệp vừa tải lên. Hãy thử lại sau ít phút." | Tự gọi lại API-27 tối đa 3 lần theo `Retry-After` (tối đa 10 giây mỗi lần), rồi chỉ gọi lại khi người dùng bấm "Thử lại"; không khởi tạo lại tự động (4.5.9) |
| `internal_server_error` ở API-26, API-27, API-29, API-42 | "Hệ thống chưa xử lý được tệp. Hãy thử lại sau hoặc báo quản trị kèm mã yêu cầu." | Không tự gọi lại (lỗi cấu hình hoặc thiếu metadata, 4.5.9); hiện `x-request-id`; người dùng có thể bấm "Thử lại" |
| `forbidden` (Admin tự duyệt) | "Bạn không thể duyệt đơn của chính mình." | Ẩn hành động duyệt cho đơn của mình |

#### 8.11.3. Hợp đồng tải tệp: trình duyệt ↔ object storage

```mermaid
sequenceDiagram
    autonumber
    actor U as Speaker
    participant SPA as SPA
    participant API as API Loco
    participant ST as Object storage

    U->>SPA: Chọn tệp PDF hoặc PPTX
    SPA->>SPA: Kiểm tra sơ bộ phần mở rộng, content type, dung lượng
    SPA->>API: POST /api/v1/me/speaker-submissions/{id}/files {filename, content_type, size_bytes}
    API-->>SPA: 201 {file, upload {url, headers, expires_at}}
    SPA->>ST: PUT url, header Content-Type đúng giá trị đã ký, không Authorization
    ST-->>SPA: 200 (tiến độ qua sự kiện upload của XMLHttpRequest)
    SPA->>API: POST .../files/{file_id}/complete
    alt Hợp lệ
        API-->>SPA: 200 SubmissionFileView active
    else Không hợp lệ
        API-->>SPA: 400 validation_failed (file_too_large, file_size_mismatch, file_signature_mismatch, file_missing)
    else Storage tạm thời lỗi hoặc trả 403
        API-->>SPA: 503 service_unavailable, Retry-After, tệp giữ pending
        SPA->>API: Gọi lại complete tối đa 3 lần, sau đó chờ người dùng bấm Thử lại
    else Thiếu metadata kích thước hoặc lỗi storage không phân loại được
        API-->>SPA: 500 internal_server_error, tệp giữ pending, không tự gọi lại
    else Quá hạn URL hoặc lượt đã bị thay
        API-->>SPA: 409 upload_expired hoặc upload_not_pending
    end
```

- **Tiến độ**: dùng `XMLHttpRequest` (hoặc API tương đương có sự kiện tiến độ tải lên) cho bước `PUT`, vì `fetch` không cung cấp tiến độ gửi. Người dùng hủy được trong lúc tải (`abort`); hủy không cần gọi API, lượt `pending` tự hết hạn và được dọn.
- **Header của PUT**: đúng một header `Content-Type` bằng giá trị server đã ký (lấy nguyên từ `upload.headers`). Thiếu hoặc sai làm storage từ chối (`403`).
- **PUT bị từ chối** (`403` từ storage vì hết hạn hoặc chữ ký): SPA coi như `upload_expired`, khởi tạo lại từ đầu bằng API-26.
- **Tải xuống**: SPA gọi API-29 (hoặc API-42 cho Admin) rồi mở URL bằng điều hướng (`<a href target="_blank" rel="noopener">`), không dùng `fetch`/XHR, nên `connect-src` không liên quan tới tải xuống. Không nhúng tệp vào `<iframe>`/`<object>` trong MVP: xem trước PDF là mở tab mới bằng trình xem của trình duyệt; PPTX chỉ tải xuống.
- **Kiểm tra sơ bộ phía client** chỉ để phản hồi nhanh, không phải biện pháp bảo mật; server kiểm tra lại ở API-26 và API-27. Giới hạn dung lượng hiển thị cho người dùng lấy từ hằng số build `VITE_UPLOAD_MAX_MB` đồng bộ với `settings.submission_files.max_size_bytes` (hoặc từ `errors.size_bytes[0].params.max` khi bị từ chối).
- **Sau khi tải lại trang giữa chừng**: lượt `pending` không còn được SPA theo dõi; người dùng chọn lại tệp (API-26 thay lượt cũ).

#### 8.11.4. CORS và CSP phía bucket

API không cần CORS (cùng origin). Chỉ bucket cần, vì trình duyệt `PUT` thẳng tới origin của storage:

| Hạng mục | Giá trị |
|---|---|
| Bucket CORS `AllowedOrigins` | Đúng origin ứng dụng (production: origin công khai của app; dev: `http://localhost:5173` của Vite). Không dùng `*` |
| `AllowedMethods` | `PUT` (thêm `GET` chỉ nếu sau này có xem trước bằng `fetch`) |
| `AllowedHeaders` | `content-type` |
| `ExposeHeaders` | `ETag` |
| `MaxAgeSeconds` | 600 |
| CSP production | `connect-src 'self' <STORAGE_PUBLIC_ORIGIN>` (thêm vào chính sách hiện có, giữ `script-src 'self'`, `frame-ancestors 'none'`); không thêm `frame-src`/`object-src` cho storage ở MVP |
| Bucket | Riêng tư, chặn public access, không ACL công khai, không public URL cho tệp trình bày |

`STORAGE_PUBLIC_ORIGIN` là origin mà **trình duyệt** truy cập được và phải trùng host trong chữ ký URL (chú ý MinIO path-style và host công khai, [Verify V18]). Chi tiết bảo mật ở 11.18; cấu hình ở 13.

#### 8.11.5. Bản đồ màn hình

```mermaid
flowchart TD
    subgraph Public[Công khai]
        H[Trang chủ / Khám phá event] --> D[Chi tiết event]
        D --> P[Chương trình và danh sách Speaker]
    end
    subgraph User[Đã đăng nhập]
        D --> T[Chọn loại tham gia]
        T --> R[Xác nhận đăng ký Attendee]
        T --> F[Form chủ đề Speaker]
        F --> U[Tải tệp trình bày]
        M[Tham gia của tôi] --> S[Đơn của tôi / Chi tiết đơn và phản hồi]
        S --> U
    end
    subgraph Admin[Admin]
        AE[Danh sách event] --> AF[Tạo / sửa event, hạn và giới hạn]
        AE --> AS[Thống kê đăng ký và Speaker]
        AS --> Q[Hàng đợi duyệt]
        Q --> AD[Chi tiết đơn, xem trước/tải tệp, duyệt hoặc từ chối]
        AS --> AP[Speaker và chủ đề đã duyệt]
    end
```

**Màn hình cho người dùng và khách.**

| Màn hình | Route client | API | Trạng thái chính | Truy cập |
|---|---|---|---|---|
| Khám phá event | `/events` | API-14 | Tải (skeleton), rỗng ("Chưa có sự kiện phù hợp"), lỗi (thử lại); lọc, tìm `q`, phân trang | Công khai |
| Chi tiết event | `/events/<id>` | API-15, API-16 | Tải, `404`; nút theo `viewer.participation` và `is_open` (xem bảng dưới); `online_url` chỉ khi API trả | Công khai; nút cần đăng nhập → `/login?next=` |
| Chọn loại tham gia | Hộp thoại trên chi tiết event | — | Hai lựa chọn "Tham dự" và "Trình bày"; lựa chọn bị vô hiệu kèm lý do khi event không mở | Đăng nhập |
| Xác nhận đăng ký Attendee | Hộp thoại | API-17 | Đang gửi, thành công ("Bạn đã đăng ký, đã xác nhận ngay"), `event_full`, `already_registered`, `participation_conflict` | Đăng nhập |
| Form chủ đề Speaker | `/events/<id>/apply` | API-21 | Trường theo 8.8.2, lỗi từng trường, đang gửi; chặn khi `speaker_application_window.is_open = false` | Đăng nhập |
| Bộ tải tệp (sau khi đơn đã tạo) | Trong chi tiết đơn | API-26, 27, 28, 29 | Máy trạng thái bên dưới | Chủ đơn, `can_manage_files` |
| Tham gia của tôi | `/me/participations` | API-18, API-22 | Hai phần "Đăng ký tham dự" và "Đơn trình bày", lọc `upcoming`/`past`; rỗng, lỗi | Đăng nhập |
| Đơn của tôi / chi tiết đơn và phản hồi | `/me/submissions/<id>` | API-23, 24, 25 | Huy hiệu trạng thái, `review_note` khi đã duyệt hoặc từ chối, nút Sửa (`can_edit`), Rút, tệp hiện tại | Chủ đơn |
| Chương trình và Speaker đã duyệt | Tab trong chi tiết event | API-16 | Rỗng ("Chương trình sẽ được cập nhật"), danh sách chủ đề và Speaker, phân trang | Công khai |
| Tài khoản | `/login`, `/register`, `/verify-email`, `/forgot-password`, `/reset-password`, `/me` | API-01..13 | Như hợp đồng 7.2–7.7 | Theo từng trang |

Nút trên chi tiết event theo `viewer.participation`:

| `viewer.participation` | Event nhận đăng ký / đơn | Nút hiển thị |
|---|---|---|
| `null`, đăng nhập | `published` | "Đăng ký tham dự" (nếu còn mở) và "Nộp đơn trình bày" (nếu `speaker_application_window.is_open`) |
| `attendee` + `registered` | | "Hủy đăng ký" (khi còn trong hạn hủy); "Nộp đơn trình bày" bị vô hiệu kèm chú thích phải hủy trước |
| `speaker` + `pending` | | "Xem đơn của tôi", "Rút đơn"; "Đăng ký tham dự" bị vô hiệu kèm chú thích phải rút trước |
| `speaker` + `approved` | | "Xem đơn của tôi", "Cập nhật tệp" (khi `can_manage_files`), "Rút đơn" |
| `null`, khách | | Cả hai nút dẫn tới đăng nhập |

**Màn hình cho Admin** (route `/admin/*`, chỉ hiển thị khi `user.role = admin`; mọi truy cập sai quyền cuối cùng do API từ chối bằng `403`).

| Màn hình | Route client | API | Trạng thái chính |
|---|---|---|---|
| Danh sách event | `/admin/events` | API-30 | Lọc `status` (kể cả `draft`), rỗng, lỗi |
| Tạo / sửa event | `/admin/events/new`, `/admin/events/<id>/edit` | API-31, API-32, API-33 | Form các trường 8.6.1, lỗi từng trường (`capacity_below_registrations`, `speaker_limit_below_approved`), nút Xóa chỉ khi `draft`, Publish và Hủy (hộp thoại xác nhận, Hủy yêu cầu `reason`) |
| Publish | Nút trong chi tiết event | API-34 | Hộp thoại xác nhận nêu rõ sẽ gửi thông báo; kết quả `200` hiển thị `published`; lặp lại vẫn thành công. Không yêu cầu Speaker |
| Thống kê đăng ký và Speaker | `/admin/events/<id>` | API-30, API-36, API-38 | `registered_count`/`capacity`, `seats_remaining`, `approved_speaker_count`/`max_speakers`, số đơn `pending` (từ `meta.total_items` của API-38 với `status=pending`), danh sách người tham dự có email |
| Hàng đợi duyệt | `/admin/review?event_id=<id>` | API-38 | Lọc `status`, sắp xếp, rỗng ("Không có đơn chờ duyệt"), phân trang |
| Chi tiết đơn, xem trước và tải tệp | `/admin/submissions/<id>` | API-39, API-42, API-40, API-41 | Nội dung đơn, người nộp, tệp (nút "Mở/Tải" gọi API-42), nút Duyệt (ghi chú tùy chọn) và Từ chối (ghi chú bắt buộc, kiểm tra trước khi gửi); vô hiệu và nêu lý do khi `speaker_limit_reached`, `applicant_not_active`, đơn của chính mình; `409` tự làm mới |
| Speaker và chủ đề đã duyệt | Tab trong `/admin/events/<id>` | API-38 (`status=approved`) | Danh sách; không có thao tác gỡ trong MVP (Q42) |
| User, email lỗi | `/admin/users`, `/admin/notifications` | API-43..API-48 | Như v1.2 |

**Máy trạng thái của bộ tải tệp.**

```mermaid
stateDiagram-v2
    [*] --> idle
    idle --> selected: chọn tệp, kiểm tra sơ bộ đạt
    idle --> idle: kiểm tra sơ bộ lỗi, hiện thông báo
    selected --> initializing: bấm Tải lên, gọi API-26
    initializing --> uploading: 201, bắt đầu PUT
    initializing --> error: 4xx, 500 hoặc 503
    uploading --> verifying: PUT thành công, gọi API-27
    uploading --> idle: người dùng hủy
    uploading --> error: PUT lỗi hoặc 403 từ storage
    verifying --> done: 200 active
    verifying --> error: 400, 409, 500 hoặc 503
    error --> selected: thử lại với cùng tệp
    error --> idle: chọn tệp khác
    done --> [*]
```

| Trạng thái | Giao diện |
|---|---|
| `selected` | Tên tệp, loại, dung lượng; nút "Tải lên" |
| `initializing`, `verifying` | Vòng quay, nút bị vô hiệu |
| `uploading` | Thanh tiến độ phần trăm (`aria-live="polite"`), nút "Hủy" |
| `done` | Tên tệp, dung lượng, thời điểm; nút "Thay tệp", "Xóa", "Tải xuống" |
| `error` | Thông điệp theo bảng 8.11.2; nút "Thử lại" hoặc "Chọn tệp khác"; `503` hiện thời gian chờ |
| Hết hạn cập nhật tệp | Bộ tải bị vô hiệu kèm chú thích hạn `speaker_materials_closes_at` |

**Thông điệp kiểm tra form (tiếng Việt, ánh xạ từ mã `errors`).**

| Trường | Quy tắc | Thông điệp |
|---|---|---|
| `topic_title` | 3–200 | "Tiêu đề chủ đề cần từ 3 đến 200 ký tự." |
| `topic_description` | ≤ 5000 | "Mô tả tối đa 5000 ký tự." |
| `speaker_bio` | ≤ 2000 | "Giới thiệu bản thân tối đa 2000 ký tự." |
| `tags` | ≤ 10 thẻ, mỗi thẻ 2–50 | "Tối đa 10 thẻ, mỗi thẻ từ 2 đến 50 ký tự." |
| `estimated_duration_minutes` | 5–480 | "Thời lượng dự kiến từ 5 đến 480 phút." |
| `notes_to_admin` | ≤ 2000 | "Ghi chú gửi Admin tối đa 2000 ký tự." |
| Tệp: phần mở rộng | `.pdf`, `.pptx` | "Chỉ hỗ trợ tệp PDF hoặc PPTX." |
| Tệp: dung lượng | ≤ giới hạn | "Tệp vượt quá dung lượng tối đa cho phép." |
| `review_note` (Admin từ chối) | 1–1000 | "Vui lòng nhập lý do từ chối (tối đa 1000 ký tự)." |

**Trạng thái đơn hiển thị** (từ `effective_status`): `pending` "Chờ duyệt"; `approved` "Đã duyệt"; `rejected` "Bị từ chối"; `withdrawn` "Đã rút"; `event_cancelled` "Sự kiện đã hủy"; `event_completed` "Sự kiện đã kết thúc".

**Hạn chế truy cập giao diện**: ẩn mục điều hướng và nút theo `user.role` và các cờ `can_edit`, `can_manage_files`, `viewer.can_manage` chỉ để dễ dùng; **quyết định quyền luôn ở server** (7.10). SPA không giả định quyền từ dữ liệu cũ và luôn xử lý `403`/`404` từ API.

**Khả năng tiếp cận**: điều khiển bàn phím cho mọi hành động, nhãn cho trường biểu mẫu, thông báo tiến độ tải lên và lỗi qua vùng `aria-live`, độ tương phản theo tokens ở `docs/UI_DESIGN/`.

---

## 9. Business Workflows

Quy ước trong sơ đồ: khối nền màu là **một transaction DB**; mũi tên `-)` là gọi bất đồng bộ (enqueue). Job trong `pg_loco_queue` được ghi qua pool riêng nên **không** thuộc transaction nghiệp vụ. Mọi lời gọi tới object storage nằm **ngoài** transaction DB. Thứ tự khóa trong sơ đồ tuân theo thứ tự khóa toàn cục ở 5.6 (`events → event_participations → speaker_submissions → speaker_submission_files → users`).

> **Hiện trạng v1.2 / Đích v1.3 / Chuyển đổi.** Trên `main`, các luồng v1.2 đã hiện thực là đăng ký tài khoản (9.1), đăng nhập (9.2), đơn Speaker toàn cục và duyệt (v1.2 9.3), tạo và publish event do Speaker/Admin (v1.2 9.4), thông báo sau publish (v1.2 9.5), đăng ký tham dự (v1.2 9.6), hủy đăng ký (v1.2 9.7) và race thu hồi Speaker với publish (v1.2 9.8). Các sơ đồ dưới đây là **đích v1.3**: sáu luồng nghiệp vụ A–F cho mô hình event do Admin quản lý với tham gia theo event, cộng 9.1, 9.2 và 9.4 được giữ. Không luồng nào ở 9.3 và 9.5–9.9 đã được hiện thực. Phase thực hiện ở 16.4.

| v1.2 | Đích v1.3 | Ghi chú |
|---|---|---|
| 9.1 Đăng ký và xác minh email | 9.1 | Giữ nguyên (frontend → SPA) |
| 9.2 Đăng nhập | 9.2 | Giữ nguyên |
| 9.3 Đơn Speaker và duyệt | 9.6 (Luồng C), 9.7 (Luồng D) | Đơn gắn với event; không đổi `users.role`; v1.2 9.3 bị bỏ |
| 9.4 Tạo và publish event (Speaker) | 9.3 (Luồng A) | Admin-only, không cần Speaker |
| 9.5 Publish và thông báo email | 9.4 | Cơ chế giữ nguyên; thêm ghi chú về nội dung |
| 9.6 Đăng ký tham dự | 9.5 (Luồng B) | Thêm xung đột loại tham gia |
| 9.7 Hủy đăng ký | 9.9.1 (Luồng F) | |
| — | 9.8 (Luồng E) | Cập nhật tệp trình bày |
| — | 9.9.2, 9.9.3 (Luồng F) | Rút đơn, chuyển loại tham gia |
| 9.8 Thu hồi Speaker đồng thời với publish | 7.10.1 (R1–R9), 9.7.1 | Bị bỏ cùng revoke-speaker (M3) |

### 9.1. User Registration & Email Verification

Giữ nguyên v1.2 (Phase 1, đã hiện thực). Link xác minh trỏ tới `FRONTEND_URL`, nay là origin công khai của ứng dụng (SPA cùng origin, 8.11).

```mermaid
sequenceDiagram
    autonumber
    actor U as Guest
    participant FE as SPA
    participant C as AuthController
    participant S as identity service
    participant DB as PostgreSQL
    participant Q as pg_loco_queue
    participant W as AuthEmailWorker
    participant M as SMTP/SES

    U->>FE: Điền form đăng ký
    FE->>C: POST /api/v1/auth/register
    C->>C: ValidJson: định dạng email, độ dài mật khẩu
    alt Dữ liệu không hợp lệ
        C-->>FE: 400 validation_failed
    end
    C->>S: register(params)
    rect rgb(230, 242, 255)
        S->>DB: BEGIN
        S->>DB: SELECT users WHERE email = lower(email)
        alt Email đã tồn tại
            S->>DB: COMMIT (không thay đổi)
            S-->>C: Ok (im lặng)
            C-->>FE: 202 thông điệp chung
        else Email mới
            S->>S: hash_password (Argon2id)
            S->>DB: INSERT users (email_verification_generation = 1, requested_at = now, chưa có token), INSERT notification_preferences nếu opt-in
            S->>DB: COMMIT
        end
    end
    Note over S,DB: User đã commit. Job chỉ chứa user_id, kind, generation, không chứa token.
    S-)Q: enqueue_unique AuthEmailWorker {user_id, verification, generation 1}, key auth:verification:user_id:1, priority 100
    alt Enqueue lỗi
        S->>S: log warn. Không tự phục hồi, user dùng resend-verification
    end
    C-->>FE: 202 thông điệp chung
    Q->>W: dequeue job
    rect rgb(230, 242, 255)
        W->>DB: SELECT users WHERE id FOR UPDATE
        alt Thế hệ trong job khác thế hệ hiện hành, đã xác minh, bị khóa hoặc yêu cầu quá cũ
            W->>DB: COMMIT, không gửi
        else Cần gửi
            W->>W: phát hành token mới (OsRng 32 byte), tính SHA-256
            W->>DB: UPDATE email_verification_token = hash, email_verification_sent_at = now
            W->>DB: COMMIT
        end
    end
    W->>M: deliver_now với link FRONTEND_URL/verify-email?token=raw (timeout)
    alt Lỗi tạm thời
        W-->>Q: Err, Loco retry với backoff. Lần sau kiểm tra lại thế hệ rồi mới phát hành token mới
    else Lỗi vĩnh viễn
        W-->>Q: Ok, log warn
    else SMTP 250
        W-->>Q: Ok
    end

    U->>FE: Bấm link trong email
    FE->>C: POST /api/v1/auth/verify-email {token}
    C->>S: verify_email(token)
    rect rgb(230, 242, 255)
        S->>DB: SELECT users WHERE email_verification_token = sha256(token)
        alt Không có, đã bị thay thế hoặc quá 24 giờ
            S-->>C: AppError invalid_token
            C-->>FE: 400 invalid_token
        else Hợp lệ
            S->>DB: UPDATE users SET email_verified_at = now, token = NULL
            S->>DB: COMMIT
            C-->>FE: 200 email_verified
        end
    end
```

### 9.2. User Login

Giữ nguyên v1.2 (Phase 1, đã hiện thực). `user.role` trong response ∈ `user`, `admin` ở đích v1.3.

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant FE as SPA
    participant C as AuthController
    participant S as identity service
    participant DB as PostgreSQL

    U->>FE: Nhập email, mật khẩu
    FE->>C: POST /api/v1/auth/login
    C->>S: login(email, password)
    S->>DB: SELECT users WHERE email = lower(email)
    alt Không tồn tại
        S->>S: verify_password với hash giả (cân bằng thời gian)
        S-->>C: invalid_credentials
        C-->>FE: 401 invalid_credentials
    else Đang bị khóa tạm (locked_until chưa qua)
        S-->>C: invalid_credentials
        C-->>FE: 401 invalid_credentials
    else Sai mật khẩu
        rect rgb(230, 242, 255)
            S->>DB: UPDATE failed_login_attempts + 1, đặt locked_until nếu đạt ngưỡng
        end
        C-->>FE: 401 invalid_credentials
    else Đúng mật khẩu, chưa xác minh
        C-->>FE: 403 email_not_verified
    else Đúng mật khẩu, bị khóa
        C-->>FE: 403 account_suspended
    else Thành công
        rect rgb(230, 242, 255)
            S->>DB: UPDATE failed_login_attempts = 0, locked_until = NULL, last_login_at = now
        end
        S->>S: JWT::generate_token(exp, pid, {tv: token_version})
        C-->>FE: 200 access_token, expires_in, user
    end
    Note over FE: SPA giữ token trong sessionStorage theo 11.2, gửi Authorization Bearer ở các request /api sau
```

### 9.3. Luồng A: Admin tạo, sửa và publish event

**Mục tiêu.** Admin tạo draft, chỉnh sửa, cấu hình hạn và giới hạn, rồi publish. Publish mở đăng ký Attendee và nhận đơn trình bày theo cấu hình, đồng thời kích hoạt thông báo qua outbox. Event **không cần Speaker** để được tạo hay publish.

> **Hiện trạng v1.2.** Speaker hoặc Admin tạo event qua `POST /api/v1/events`; publish bị từ chối khi thiếu Speaker hợp lệ (`speaker_required`) và có `ck_events_speaker_required`; quyền được kiểm tra bằng `can_create_event`/`can_manage_event` trên dòng `users` khóa `FOR SHARE` (v1.2 9.4, 7.10.1). **Chuyển đổi.** M1 bỏ `ck_events_speaker_required`; M2 chuyển sang `/api/v1/admin/events`, `can_manage_events`, và đóng băng rồi bỏ `events.speaker_id` (16.3).

```mermaid
sequenceDiagram
    autonumber
    actor A as Admin
    participant FE as SPA
    participant C as AdminEventsController
    participant S as events service
    participant AZ as authz
    participant DB as PostgreSQL
    participant Q as pg_loco_queue

    A->>FE: Tạo event
    FE->>C: POST /api/v1/admin/events
    C->>C: RequireAdmin + ValidJson
    C->>S: create_event(actor, params)
    S->>S: Kiểm tra thời gian, location, capacity, các hạn, max_speakers
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT users WHERE id = actor FOR SHARE
        S->>AZ: can_manage_events với role và status vừa đọc
        alt Actor không còn là admin active
            S->>DB: ROLLBACK
            C-->>FE: 403 forbidden
        else OK
            S->>DB: INSERT events (status = draft, created_by = actor)
            S->>DB: COMMIT
            C-->>FE: 201 EventView draft
        end
    end
    Note over S,DB: Tạo draft không ghi outbox và không gửi email

    A->>FE: Sửa event hoặc cấu hình hạn và giới hạn
    FE->>C: PATCH /api/v1/admin/events/{id}
    C->>S: update_event(actor, id, patch)
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE pid FOR UPDATE
        S->>DB: SELECT users WHERE id = actor FOR SHARE
        S->>AZ: can_manage_events
        alt Không tồn tại
            S->>DB: ROLLBACK
            C-->>FE: 404 not_found
        else Actor không còn admin active
            S->>DB: ROLLBACK
            C-->>FE: 403 forbidden
        else Event cancelled hoặc completed
            S->>DB: ROLLBACK
            C-->>FE: 409 invalid_state_transition
        else capacity thấp hơn registered_count
            S->>DB: ROLLBACK
            C-->>FE: 409 capacity_below_registrations
        else max_speakers thấp hơn approved_speaker_count
            S->>DB: ROLLBACK
            C-->>FE: 409 speaker_limit_below_approved
        else Giá trị sau khi gộp vi phạm ràng buộc thời gian
            S->>DB: ROLLBACK
            C-->>FE: 400 validation_failed
        else Hợp lệ
            S->>DB: UPDATE events SET các trường đã đổi
            S->>DB: COMMIT
            C-->>FE: 200 EventView
        end
    end

    A->>FE: Bấm Publish
    FE->>C: POST /api/v1/admin/events/{id}/publish
    C->>S: publish_event(actor, id)
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE pid FOR UPDATE
        S->>DB: SELECT users WHERE id = actor FOR SHARE
        S->>AZ: can_manage_events với role và status vừa đọc
        alt Không tồn tại
            S->>DB: ROLLBACK
            C-->>FE: 404 not_found
        else Actor không còn admin active
            S->>DB: ROLLBACK
            C-->>FE: 403 forbidden
        else status = published
            S->>DB: COMMIT (không thay đổi)
            C-->>FE: 200 EventView (idempotent)
        else status cancelled hoặc completed
            S->>DB: ROLLBACK
            C-->>FE: 409 invalid_state_transition
        else draft nhưng starts_at hoặc hạn đăng ký đã qua
            S->>DB: ROLLBACK
            C-->>FE: 400 validation_failed
        else draft hợp lệ (không cần Speaker)
            S->>DB: UPDATE events SET status = published, published_at = now
            S->>DB: INSERT outbox_events (event.published, dedupe_key, fanout_upper_bound = max users.id) ON CONFLICT DO NOTHING
            S->>DB: COMMIT
        end
    end
    Note over S,DB: Trạng thái published và yêu cầu thông báo được commit nguyên tử
    S-)Q: OutboxDispatchWorker::perform_later_unique(key = outbox:id)
    alt Enqueue lỗi
        S->>S: log warn. Outbox vẫn pending, outbox_sweep sẽ enqueue trong chu kỳ kế tiếp
    end
    C-->>FE: 200 EventView published
```

Xóa draft (`DELETE /api/v1/admin/events/{id}`, API-33) và hủy event (API-35) đi cùng khuôn: khóa `events FOR UPDATE` → khóa `users` (actor) `FOR SHARE` → policy → kiểm tra trạng thái → ghi. Xóa chỉ cho `draft` (`409 invalid_state_transition` với trạng thái khác); hủy chỉ cho `published` (`draft` → `409`, đã `cancelled` → `200`) và đặt `cancelled_at`, `cancellation_reason`.

| Khía cạnh | Xử lý |
|---|---|
| Xử lý lỗi | Validation (`400`) ở extractor trước khi tra event. Trong transaction: `404`, `403`, rồi `409`, rồi `400` theo quy tắc liên trường (7.10). Lock timeout 3 giây → `503 service_unavailable`, `Retry-After: 1`. Enqueue sau commit lỗi không đổi kết quả: outbox đã `pending`, `outbox_sweep` tiếp tục trong một chu kỳ (2.4.1). Lỗi DB khác → `500`, rollback toàn bộ (không có dòng outbox mồ côi) |
| Idempotency | Publish lặp lại: `200`, không ghi outbox mới; `uq_outbox_events_dedupe_key` (`event.published:<event_id>`) là lưới an toàn. Hủy lặp lại: `200`. Tạo event không idempotent (mỗi lần một event mới); SPA vô hiệu nút trong khi gửi |
| Đồng thời | `events FOR UPDATE` tuần tự hóa mọi thao tác ghi lên cùng event, kể cả đăng ký và duyệt đơn. Hai Admin publish cùng lúc: một thực hiện, một nhận `200` idempotent. Sửa `capacity` đồng thời với đăng ký: đăng ký giữ khóa trước thì `registered_count` đã tăng và PATCH kiểm tra trên giá trị mới. Lỗi tạo hai dòng outbox bị chặn bởi `dedupe_key` |
| Phân quyền | `RequireAdmin` ở controller; `can_manage_events` trong service trên dòng `users` đã khóa `FOR SHARE` (I1, 7.10.1). User thường và Speaker đã duyệt nhận `403` ở mọi route `/admin/events`. Admin bị thu hồi vai trò đồng thời: hoặc publish hoàn tất hợp lệ trước, hoặc `403` và không có dòng outbox (R1) |

### 9.4. Thông báo sau publish (Event Publication & Email Notification)

Cơ chế giữ nguyên v1.2 (Phase 5, đã hiện thực): transactional outbox, fan-out keyset theo `fanout_cursor`/`fanout_upper_bound`, lease + fencing token, retry do DB điều khiển (10.3–10.5, ADR-013, ADR-015, ADR-016). Lịch retry và lease do database quản lý (10.4); Loco chỉ chạy job đã được enqueue (`max_retries = 0`).

```mermaid
sequenceDiagram
    autonumber
    participant SCH as Scheduler (sweep mỗi phút)
    participant Q as pg_loco_queue
    participant W1 as OutboxDispatchWorker
    participant N as notifications service
    participant DB as PostgreSQL
    participant W2 as SendEmailNotificationWorker
    participant M as SMTP/SES

    SCH->>DB: UPDATE outbox_events SET queued_at = now WHERE đến hạn hoặc lease hết hạn, chưa enqueue gần đây RETURNING id
    SCH-)Q: perform_later_unique(OutboxDispatchWorker, key = outbox:id)
    Q->>W1: dequeue (FOR UPDATE SKIP LOCKED)
    rect rgb(230, 242, 255)
        W1->>DB: UPDATE outbox_events SET processing, lease_token mới, lease_expires_at, attempts + 1 WHERE đến hạn hoặc lease hết hạn, attempts dưới giới hạn RETURNING
        alt Không có dòng (chưa đến hạn, đang có lease hợp lệ, đã xong)
            W1-->>Q: Ok (no-op)
        end
    end
    loop Mỗi lô cho tới khi lô rỗng
        rect rgb(230, 242, 255)
            W1->>N: fan_out_batch(outbox_id, lease_token)
            N->>DB: UPDATE outbox_events SET lease_expires_at gia hạn WHERE lease_token khớp RETURNING fanout_cursor, fanout_upper_bound
            alt 0 dòng (mất lease)
                N->>DB: ROLLBACK
                W1-->>Q: Ok (dừng, worker khác đang giữ lease)
            end
            N->>DB: SELECT events.status
            alt Event không còn published
                N->>DB: UPDATE outbox_events SET processed WHERE lease_token khớp
                N->>DB: COMMIT
                W1-->>Q: Ok
            end
            N->>DB: CTE chọn lô theo user_id lớn hơn cursor, không vượt upper_bound, LIMIT, rồi INSERT ON CONFLICT DO NOTHING
            N->>DB: UPDATE outbox_events SET fanout_cursor = max user_id của lô đã chọn
            N->>DB: COMMIT
        end
        N-)Q: perform_all_later(SendEmailNotificationWorker, id mới)
    end
    rect rgb(230, 242, 255)
        W1->>DB: UPDATE outbox_events SET processed, xóa lease WHERE lease_token khớp
    end
    alt Lỗi tạm thời giữa chừng
        W1->>DB: UPDATE outbox_events SET pending hoặc failed (hết lượt), available_at = now + backoff, xóa lease, queued_at = NULL WHERE lease_token khớp
        W1-->>Q: Ok (sweep sẽ enqueue khi đến hạn)
        Note over N,DB: Lần chạy sau bắt đầu từ fanout_cursor đã commit
    end

    Q->>W2: dequeue job {email_notification_id}
    W2->>W2: rate_limiter.acquire_within(5 s), chưa claim, không giữ connection
    alt Không có hạn mức
        W2->>DB: UPDATE email_notifications SET available_at lùi, queued_at = NULL (không claim, không tốn lượt)
        W2-->>Q: Ok (sweep enqueue lại khi đến hạn)
    end
    rect rgb(230, 242, 255)
        W2->>DB: UPDATE email_notifications SET sending, lease_token mới, lease 60 s, attempts + 1 WHERE đến hạn hoặc lease hết hạn RETURNING
        alt Không có dòng
            W2-->>Q: Ok (no-op, chống gửi trùng)
        end
    end
    W2->>DB: Kiểm tra lại: event published, user active, preference bật (không khóa)
    alt Không còn đủ điều kiện
        W2->>DB: UPDATE status = skipped WHERE lease_token khớp
        W2-->>Q: Ok
    end
    W2->>W2: render (trong email_prepare_timeout)
    rect rgb(230, 242, 255)
        W2->>DB: UPDATE lease_expires_at = now + 60 s, send_started_at = now WHERE lease_token khớp
        alt 0 dòng (mất lease)
            W2-->>Q: Ok, không gửi
        end
    end
    W2->>M: deliver_now (SMTP, timeout 30 s, không giữ connection DB)
    alt SMTP 250
        W2->>DB: UPDATE status = sent, sent_at WHERE lease_token khớp
    else Lỗi tạm thời
        W2->>DB: UPDATE status = pending hoặc failed (hết lượt), available_at = now + backoff WHERE lease_token khớp
    else Lỗi vĩnh viễn
        W2->>DB: UPDATE status = failed WHERE lease_token khớp
    end
    W2-->>Q: Ok
```

Thời điểm quan trọng:

- Email chỉ có thể bắt đầu sau khi transaction publish commit, vì mọi job đều bắt nguồn từ dòng `outbox_events` đã commit.
- Mỗi lô người nhận và checkpoint `fanout_cursor` commit cùng nhau, **trước** khi enqueue job cho lô đó. Bản ghi mới tạo có `queued_at = now()`; nếu enqueue lỗi, `email_notification_sweep` enqueue lại sau `requeue_after_seconds`.
- Worker chỉ trả `Err` khi không ghi được trạng thái vào DB; khi đó dòng vẫn mang lease và được phục hồi sau khi lease hết hạn.

Điểm khác biệt đích v1.3 so với v1.2 (chi tiết mẫu email ở 10.6): thông báo được gửi cho event có thể **chưa có Speaker nào**, nên mẫu không giả định Speaker; thông báo không bao giờ chứa chủ đề `pending` hoặc `rejected`. Duyệt hoặc từ chối đơn **không** tạo dòng outbox và không gửi thông báo toàn bộ người dùng (9.7). Email báo kết quả duyệt cho người nộp là tính năng bổ sung tách biệt (Q36, 10.13), không thuộc luồng này.

> **Hiện trạng v1.2.** `email_notifications` join `users sp ON sp.id = e.speaker_id` để truyền `speaker_name` vào mẫu `event_published` ("Diễn giả: {{ speaker.name }}"). **Chuyển đổi (M2).** Truy vấn và mẫu bỏ Speaker trước khi đóng băng `events.speaker_id`; test `tests/workers/*` về mẫu được cập nhật (15.7).

### 9.5. Luồng B: Người dùng đăng ký tham dự (Attendee)

**Mục tiêu.** Người dùng đã đăng nhập đăng ký tham dự event đã publish; được xác nhận ngay nếu thỏa điều kiện. Cơ chế an toàn sức chứa của v1.2 (khóa dòng `events`, bộ đếm `registered_count`, CHECK, ADR-011) được giữ nguyên.

> **Hiện trạng v1.2.** `services/registrations.rs`: `events FOR UPDATE` → `event_registrations FOR UPDATE` → `INSERT ... ON CONFLICT (event_id, user_id) DO UPDATE WHERE status = 'cancelled'` → `registered_count + 1` (v1.2 9.6). **Chuyển đổi (M1).** Bảng đổi tên thành `event_participations`; ràng buộc `uq_event_registrations_event_user` được thay bằng `uq_event_participations_active`; kích hoạt lại đăng ký đã hủy chuyển từ `ON CONFLICT` sang `UPDATE` trong transaction đã khóa; thêm kiểm tra xung đột loại tham gia (6.5, 16.3).

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant FE as SPA
    participant C as RegistrationsController
    participant S as registrations service
    participant DB as PostgreSQL

    U->>FE: Chọn Tham dự trên chi tiết event, xác nhận
    FE->>C: POST /api/v1/events/{event_id}/registrations
    C->>C: CurrentUser (active, token_version khớp)
    C->>S: register(actor, event_id)
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE pid FOR UPDATE
        alt Chờ khóa quá 3 giây
            DB-->>S: SQLSTATE 55P03
            S->>DB: ROLLBACK
            C-->>FE: 503 service_unavailable, Retry-After 1
        else Không tồn tại hoặc draft
            S->>DB: ROLLBACK
            C-->>FE: 404 not_found
        else cancelled, completed hoặc quá hạn đăng ký
            S->>DB: ROLLBACK
            C-->>FE: 409 event_not_open_for_registration
        end
        S->>DB: SELECT event_participations WHERE event_id AND user_id ORDER BY id FOR UPDATE
        alt Có bản ghi attendee registered
            S->>DB: ROLLBACK
            C-->>FE: 409 already_registered
        else Có bản ghi speaker pending hoặc approved
            S->>DB: ROLLBACK
            C-->>FE: 409 participation_conflict
        else registered_count ≥ capacity
            S->>DB: ROLLBACK
            C-->>FE: 409 event_full
        else Còn chỗ
            alt Có bản ghi attendee cancelled gần nhất
                S->>DB: UPDATE event_participations SET registered, registered_at = now, cancelled_at = NULL WHERE id AND status = cancelled
            else Chưa có
                S->>DB: INSERT event_participations (attendee, registered)
            end
            S->>DB: UPDATE events SET registered_count = registered_count + 1
            S->>DB: COMMIT
            C-->>FE: 201 registration (xác nhận ngay)
        end
    end
    Note over S,DB: Request đồng thời trên cùng event xếp hàng ở bước khóa event. Bản ghi speaker rejected hoặc withdrawn và attendee cancelled không chặn đăng ký
```

| Khía cạnh | Xử lý |
|---|---|
| Xử lý lỗi | `404` → `409 event_not_open_for_registration` (`reason`: `cancelled`, `completed`, `registration_closed`) → `409 already_registered` / `participation_conflict` → `409 event_full`. `503` khi lock timeout (có thể thử lại). Vi phạm `uq_event_participations_active` (`23505`) hoặc `ck_events_registered_count_range` (`23514`) chỉ là lưới an toàn, ánh xạ sang `participation_conflict` / `event_full` (`CONSTRAINT_ERRORS`, 12.2); khi đó transaction đã rollback nên không có ghi nửa chừng |
| Idempotency | Gửi lại khi đã đăng ký → `409 already_registered` kèm `registration_id`: an toàn, không bao giờ tạo bản ghi thứ hai. Đăng ký lại sau khi hủy dùng lại cùng dòng và cùng `id` |
| Đồng thời | Khóa `events FOR UPDATE` xếp hàng mọi đăng ký, hủy, nộp đơn, duyệt, rút đơn trên cùng event. Nhiều người giành suất cuối: đúng một người thành công, còn lại `event_full`. Cùng user mở hai tab: bản thứ hai `already_registered`. Đăng ký đồng thời với nộp đơn trình bày của cùng user: một thành công, một `participation_conflict` (R8) |
| Phân quyền | `CurrentUser` kiểm tra `active` và `token_version`; `can_register_as_attendee`. Mọi user active kể cả Admin đăng ký được. Không khóa `users` (như v1.2) |

### 9.6. Luồng C: Người dùng nộp đơn trình bày (Speaker)

**Mục tiêu.** Người dùng đã đăng nhập chọn "Trình bày" cho một event, điền form chủ đề, tùy chọn kèm tệp, và đơn được ghi `pending` cho đúng event và đúng user.

**Quyết định thiết kế.** Đơn được tạo **trước**, tệp tải lên **sau** (API-21 rồi API-26/27), vì tệp cần `submission_id` để định danh (quy tắc "row first, URL second") và vì tệp là tùy chọn ở lần nộp đầu (Q34). SPA trình bày như một wizard: nút "Gửi đơn" tạo đơn, rồi nếu người dùng đã chọn tệp thì chạy chuỗi tải lên ở 9.8. Nếu bước tải lên lỗi, đơn vẫn `pending` không kèm tệp; người dùng thử lại từ "Đơn của tôi". Không có trạng thái `draft` phía server: bản nháp chưa gửi chỉ nằm trong form của SPA.

> **Hiện trạng v1.2.** Chỉ có đơn Speaker toàn cục (`speaker_applications`, `uq_speaker_applications_one_pending (user_id)`), duyệt đổi `users.role` (v1.2 9.3). **Chuyển đổi (M3).** Đơn theo event thay thế, `speaker_applications` bị đóng băng chỉ đọc.

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant FE as SPA
    participant C as SubmissionsController
    participant S as submissions service
    participant AZ as authz
    participant DB as PostgreSQL

    U->>FE: Chọn Trình bày, điền form chủ đề, có thể chọn tệp
    FE->>C: POST /api/v1/events/{event_id}/speaker-submissions
    C->>C: CurrentUser + ValidJson (độ dài, tags, thời lượng)
    alt Dữ liệu không hợp lệ
        C-->>FE: 400 invalid_request hoặc validation_failed
    end
    C->>S: submit(actor, event_id, params)
    S->>AZ: can_apply_as_speaker(actor.status)
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE pid FOR UPDATE
        alt Chờ khóa quá 3 giây
            DB-->>S: SQLSTATE 55P03
            S->>DB: ROLLBACK
            C-->>FE: 503 service_unavailable, Retry-After 1
        else Không tồn tại hoặc draft
            S->>DB: ROLLBACK
            C-->>FE: 404 not_found
        else cancelled, completed, tắt nhận đơn hoặc quá hạn nộp đơn
            S->>DB: ROLLBACK
            C-->>FE: 409 event_not_open_for_speaker_applications
        end
        S->>DB: SELECT event_participations WHERE event_id AND user_id ORDER BY id FOR UPDATE
        alt Có bản ghi hoạt động (attendee registered, speaker pending hoặc approved)
            S->>DB: ROLLBACK
            C-->>FE: 409 participation_conflict
        else Không có
            S->>DB: INSERT event_participations (speaker, pending)
            S->>DB: INSERT speaker_submissions (topic và các trường tùy chọn)
            S->>DB: COMMIT
            C-->>FE: 201 SpeakerSubmissionView pending
        end
    end
    opt Người dùng đã chọn tệp
        Note over FE,C: Chuỗi API-26, PUT lên storage, API-27 như 9.8. Lỗi ở đây không hủy đơn
    end
    Note over S,DB: Không có outbox và không có email khi nộp đơn. Đơn không chiếm sức chứa Attendee và chưa xuất hiện ở chương trình công khai
```

| Khía cạnh | Xử lý |
|---|---|
| Xử lý lỗi | Validation `400` ở extractor. `404` → `409 event_not_open_for_speaker_applications` (`reason`: `cancelled`, `completed`, `disabled`, `closed`) → `409 participation_conflict`. `503` khi lock timeout. `23505 uq_event_participations_active` chỉ là lưới an toàn → `participation_conflict`. Lỗi giữa hai `INSERT` làm rollback cả hai: không có bản ghi tham gia thiếu `speaker_submissions` (quan hệ 1:1 tạo trong một transaction) |
| Idempotency | Không có `Idempotency-Key`. Bấm hai lần hoặc retry sau timeout: request thứ hai nhận `409 participation_conflict` kèm `submission_id` của đơn đã tạo; SPA điều hướng tới đơn đó, nên không có đơn thứ hai |
| Đồng thời | `events FOR UPDATE` rồi `event_participations ... FOR UPDATE` tuần tự hóa nộp đơn với đăng ký Attendee, rút đơn, duyệt (R8). Cùng user nộp đơn từ hai thiết bị: một đơn. Admin đổi `speaker_applications_enabled` hoặc hạn đồng thời: xác định theo thứ tự giành khóa `events` |
| Phân quyền | `CurrentUser` (active); `can_apply_as_speaker`. Mọi user active kể cả Admin nộp được; Admin **không** duyệt được đơn của mình (9.7). Tên Speaker lấy từ `users.name`, không nhận từ body. Body không có trường `status`, `participation_type`, `reviewed_*` |

### 9.7. Luồng D: Admin duyệt đơn trình bày

**Mục tiêu.** Admin mở hàng đợi, xem chủ đề và tệp, duyệt hoặc từ chối. Đơn được duyệt xuất hiện ngay trong chương trình công khai; đơn bị từ chối không bao giờ xuất hiện.

> **Hiện trạng v1.2.** Duyệt đơn Speaker: khóa đơn `FOR UPDATE` → khóa user `FOR UPDATE` → đổi `users.role` và upsert `speaker_profiles` (v1.2 9.3). **Chuyển đổi (M3).** Thay bằng duyệt theo event: không đổi `users`, tăng `approved_speaker_count`, kiểm tra `max_speakers`.

```mermaid
sequenceDiagram
    autonumber
    actor A as Admin
    participant FE as SPA
    participant C as AdminSubmissionsController
    participant S as submissions service
    participant AZ as authz
    participant DB as PostgreSQL
    participant ST as Object storage

    A->>FE: Mở hàng đợi duyệt của event
    FE->>C: GET /api/v1/admin/speaker-submissions?event_id=...&status=pending
    C->>C: RequireAdmin
    C-->>FE: 200 danh sách
    A->>FE: Mở chi tiết đơn, xem tệp
    FE->>C: GET /api/v1/admin/speaker-submissions/{id}
    C-->>FE: 200 SpeakerSubmissionView bản Admin
    FE->>C: GET /api/v1/admin/speaker-submissions/{id}/files/{file_id}/download-url
    C->>S: file_download_url(actor, id, file_id)
    S->>AZ: can_download_submission_file (Admin hoặc chủ), tệp phải active và thuộc đơn
    S->>S: presign_get (ký cục bộ, ngoài transaction)
    C-->>FE: 200 url, expires_at
    FE->>ST: Điều hướng GET url (mở tab mới)

    A->>FE: Bấm Duyệt
    FE->>C: POST /api/v1/admin/speaker-submissions/{id}/approve
    C->>C: RequireAdmin
    C->>S: approve(actor, id, review_note)
    S->>DB: SELECT participation và submission theo pid (không khóa, chỉ lấy event_id và applicant_id)
    alt Không có
        C-->>FE: 404 not_found
    end
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE id FOR UPDATE
        S->>DB: SELECT event_participations WHERE id FOR UPDATE
        S->>DB: SELECT speaker_submissions WHERE id FOR UPDATE
        S->>DB: SELECT users WHERE id IN (actor, applicant) ORDER BY id FOR SHARE
        S->>AZ: can_review_submission(actor, applicant_id) với role và status vừa đọc
        alt Actor không còn admin active hoặc actor là người nộp đơn
            S->>DB: ROLLBACK
            C-->>FE: 403 forbidden
        else status = approved
            S->>DB: COMMIT (không thay đổi)
            C-->>FE: 200 (idempotent)
        else status = rejected hoặc withdrawn
            S->>DB: ROLLBACK
            C-->>FE: 409 submission_not_pending
        else Event không published hoặc starts_at đã qua
            S->>DB: ROLLBACK
            C-->>FE: 409 event_not_open_for_speaker_applications
        else Người nộp không còn active
            S->>DB: ROLLBACK
            C-->>FE: 409 applicant_not_active
        else approved_speaker_count đã bằng max_speakers
            S->>DB: ROLLBACK
            C-->>FE: 409 speaker_limit_reached
        else pending hợp lệ
            S->>DB: UPDATE event_participations SET status = approved
            S->>DB: UPDATE speaker_submissions SET reviewed_by, reviewed_at = now, review_note
            S->>DB: UPDATE events SET approved_speaker_count = approved_speaker_count + 1
            S->>DB: COMMIT
            C-->>FE: 200 SpeakerSubmissionView approved
        end
    end
    Note over S,DB: Chương trình công khai đọc trực tiếp từ DB nên thấy Speaker ngay. Không outbox, không email toàn bộ người dùng

    A->>FE: Bấm Từ chối, nhập ghi chú
    FE->>C: POST /api/v1/admin/speaker-submissions/{id}/reject
    C->>C: RequireAdmin + ValidJson (review_note 1 đến 1000)
    C->>S: reject(actor, id, review_note)
    Note over S,DB: Cùng chuỗi khóa và cùng kiểm tra quyền như duyệt. pending hợp lệ thì UPDATE status = rejected, reviewed_by, reviewed_at, review_note, không đổi bộ đếm. Đã rejected thì 200. approved hoặc withdrawn thì 409 submission_not_pending
```

| Khía cạnh | Xử lý |
|---|---|
| Xử lý lỗi | `403` (không phải Admin active, hoặc tự duyệt) → `404` → idempotency (`200`) hoặc `409 submission_not_pending` → `409 event_not_open_for_speaker_applications` (`cancelled`, `completed`, `closed`) → `409 applicant_not_active` → `409 speaker_limit_reached`. Lock timeout → `503`. `23514 ck_events_approved_speaker_count_range` chỉ là lưới an toàn → `speaker_limit_reached`. Lỗi ký URL hoặc cấu hình storage khi cấp URL tệp (API-42) → `500 internal_server_error`, không ảnh hưởng duyệt |
| Idempotency | Approve đơn `approved` và reject đơn `rejected`: `200`, không đổi `reviewed_by`/`reviewed_at`/`review_note`, không tăng bộ đếm. Chuyển ngược → `409 submission_not_pending`. Bấm hai lần hoặc hai Admin duyệt cùng đơn: đúng một lần `approved_speaker_count + 1` (R3, R4) |
| Đồng thời | `events FOR UPDATE` tuần tự hóa duyệt với duyệt, rút đơn, đăng ký, sửa `max_speakers`, hủy event. Nhiều Admin duyệt khi còn một suất: một thành công, còn lại `speaker_limit_reached` (R6). Duyệt đồng thời với khóa tài khoản người nộp: xem 9.7.1 |
| Phân quyền | `RequireAdmin` + `can_review_submissions`/`can_review_submission` trên dòng `users` đã khóa `FOR SHARE`. Admin không duyệt đơn của chính mình (`403`) và vẫn thấy đơn đó trong hàng đợi. Tệp chỉ cấp URL khi `active`, thuộc đúng đơn trong path, và actor là Admin hoặc chủ đơn (11.18) |

#### 9.7.1. Race: duyệt đồng thời với khóa tài khoản người nộp

Đây là kịch bản thay thế cho race "thu hồi Speaker với publish" của v1.2 (R2 ở 7.10.1).

```mermaid
sequenceDiagram
    autonumber
    actor A as Admin duyệt
    actor B as Admin khóa
    participant P as Tx duyệt
    participant R as Tx khóa tài khoản
    participant DB as PostgreSQL

    A->>P: POST .../approve
    B->>R: POST /admin/users/{id}/suspend
    alt Duyệt lấy khóa trước
        P->>DB: SELECT events FOR UPDATE, participations, submissions FOR UPDATE
        P->>DB: SELECT users (admin, applicant) FOR SHARE
        R->>DB: SELECT users (applicant) FOR UPDATE (chờ)
        P->>DB: applicant đang active, UPDATE đơn approved, COMMIT
        DB-->>R: khóa được cấp
        R->>DB: UPDATE users SET status = suspended, token_version + 1, COMMIT
        Note over P,R: Kết quả: đơn approved hợp lệ, sau đó người nộp bị khóa
    else Khóa tài khoản lấy khóa trước
        R->>DB: SELECT users (applicant) FOR UPDATE
        P->>DB: SELECT events FOR UPDATE, participations, submissions FOR UPDATE
        P->>DB: SELECT users (admin, applicant) FOR SHARE (chờ)
        R->>DB: UPDATE users SET status = suspended, COMMIT
        DB-->>P: trả phiên bản đã commit, status = suspended
        P->>DB: ROLLBACK
        P-->>A: 409 applicant_not_active, đơn vẫn pending
    end
```

Hai nhánh tương ứng hai thứ tự tuần tự hợp lệ. Không có kết quả "duyệt thành công dựa trên trạng thái tài khoản đã bị khóa". Thứ tự khóa `events → event_participations → speaker_submissions → users` và `users` chỉ bị khóa riêng ở khóa tài khoản nên không có chu trình chờ. Test: TC-REV (15.3).

### 9.8. Luồng E: Speaker cập nhật tệp trình bày

**Mục tiêu.** Chủ đơn tải lên hoặc thay tệp trình bày (PDF, PPTX) cho đơn `pending` hoặc `approved` trong hạn cập nhật tệp, qua URL ký trước. Metadata và quyền sở hữu nằm ở PostgreSQL, nội dung ở object storage riêng tư (4.5, 11.18).

> **Hiện trạng v1.2.** Không có tải tệp, không có object storage; `Cargo.toml` chưa bật feature storage của Loco. **Chuyển đổi (M4).** Bật `storage_aws_s3`, cấu hình bucket, thêm bảng `speaker_submission_files`, task `submission_file_cleanup`, CSP và CORS bucket (16.4).

```mermaid
sequenceDiagram
    autonumber
    actor SP as Speaker
    participant FE as SPA
    participant C as SubmissionFilesController
    participant S as submission_files service
    participant AZ as authz
    participant DB as PostgreSQL
    participant ST as Object storage

    SP->>FE: Mở Đơn của tôi, chọn Tải lên hoặc Thay tệp
    FE->>C: POST /api/v1/me/speaker-submissions/{id}/files {filename, content_type, size_bytes}
    C->>C: CurrentUser + ValidJson (đuôi tệp, content_type, dung lượng)
    alt Metadata không hợp lệ
        C-->>FE: 400 validation_failed
    end
    C->>S: init_upload(actor, id, params)
    S->>DB: SELECT submission WHERE pid AND chủ = actor (không khóa, lấy event_id)
    alt Không có hoặc không phải của mình
        C-->>FE: 404 not_found
    end
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: events FOR SHARE, event_participations FOR SHARE, speaker_submissions FOR UPDATE, speaker_submission_files FOR UPDATE
        S->>AZ: can_manage_own_submission_files(actor, owner, status, materials_window_open)
        alt Event cancelled hoặc completed
            S->>DB: ROLLBACK
            C-->>FE: 409 event_not_open_for_speaker_applications
        else Đơn không pending hoặc approved
            S->>DB: ROLLBACK
            C-->>FE: 409 submission_not_pending
        else Hết hạn cập nhật tệp
            S->>DB: ROLLBACK
            C-->>FE: 409 materials_window_closed
        else Đã có max_upload_inits_per_hour dòng tệp tạo trong 60 phút
            S->>DB: ROLLBACK
            C-->>FE: 409 upload_limit_reached
        else Hợp lệ
            S->>DB: UPDATE tệp pending cũ nếu có SET deleted, ended_at = now
            S->>DB: INSERT speaker_submission_files (pending, object_key = submission-files/file_pid, upload_expires_at)
            S->>DB: COMMIT
        end
    end
    S->>S: presign_put(object_key, TTL, Content-Type) ký cục bộ, ngoài transaction
    alt Cấu hình storage sai hoặc lỗi ký cục bộ (không gọi mạng)
        C-->>FE: 500 internal_server_error (dòng pending hết hạn và bị dọn)
    end
    C-->>FE: 201 file pending, upload url, headers, expires_at
    FE->>ST: PUT url, Content-Type đã ký, không Authorization (có tiến độ)
    alt PUT thất bại (hết hạn, chữ ký, mạng)
        ST-->>FE: lỗi
        FE-->>SP: Báo lỗi, cho khởi tạo lại
    end
    ST-->>FE: 200
    FE->>C: POST /api/v1/me/speaker-submissions/{id}/files/{file_id}/complete
    C->>S: complete_upload(actor, id, file_id)
    S->>DB: SELECT file JOIN submission WHERE chủ = actor (không khóa)
    alt Không có hoặc file không thuộc đơn
        C-->>FE: 404 not_found
    else Tệp đã active
        C-->>FE: 200 SubmissionFileView (idempotent)
    else Tệp không pending
        C-->>FE: 409 upload_not_pending
    else Quá upload_expires_at + pending_upload_grace_seconds
        C-->>FE: 409 upload_expired
    end
    Note over S,ST: Chỉ dòng pending còn hạn mới tới bước gọi storage
    S->>ST: stat(object_key) ngoài transaction
    S->>ST: download_stream chỉ đọc vài byte đầu ngoài transaction
    alt Storage timeout, lỗi mạng, 5xx hoặc trả 403 PermissionDenied
        C-->>FE: 503 service_unavailable (tệp giữ pending, gọi lại được trong hạn, 403 không bao giờ là file_missing)
    else stat thành công nhưng content_length = None, hoặc lỗi storage không phân loại được
        C-->>FE: 500 internal_server_error (tệp giữ pending, log storage_metadata_missing nếu thiếu kích thước)
    else NotFound, sai kích thước, quá lớn hoặc sai chữ ký
        rect rgb(230, 242, 255)
            S->>DB: UPDATE speaker_submission_files SET rejected, rejection_reason, ended_at WHERE id AND status = pending
            S->>DB: COMMIT
        end
        C-->>FE: 400 validation_failed (file_missing, file_size_mismatch, file_too_large, file_signature_mismatch)
    else Hợp lệ
        rect rgb(230, 242, 255)
            S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
            S->>DB: events FOR SHARE, event_participations FOR SHARE, speaker_submissions FOR UPDATE, speaker_submission_files FOR UPDATE
            alt Tệp không còn pending hoặc đơn và cửa sổ không còn cho phép
                S->>DB: ROLLBACK
                C-->>FE: 409 upload_not_pending, submission_not_pending hoặc materials_window_closed
            else Còn hợp lệ
                S->>DB: UPDATE tệp active hiện tại SET superseded, ended_at = now
                S->>DB: UPDATE tệp này SET active, size_bytes, completed_at = now
                S->>DB: UPDATE speaker_submissions SET updated_at = now
                S->>DB: COMMIT
                C-->>FE: 200 SubmissionFileView active
            end
        end
    end
    Note over S,ST: submission_file_cleanup xóa đối tượng của tệp superseded, rejected, expired, deleted sau khi commit. Tệp superseded không bao giờ tải xuống được
```

Tải xuống (API-29, API-42) dùng cùng khuôn kiểm tra "đơn thuộc chủ, tệp thuộc đơn, tệp `active`" rồi `presign_get` ngoài transaction (xem 9.7 cho phía Admin). Xóa tệp (API-28) khóa `events FOR SHARE → event_participations FOR SHARE → speaker_submissions FOR UPDATE → speaker_submission_files FOR UPDATE` và chuyển `active` hoặc `pending` thành `deleted` (đối tượng do cleanup xóa).

| Khía cạnh | Xử lý |
|---|---|
| Xử lý lỗi | Metadata sai → `400` trước khi tạo dòng. Lỗi ký URL hoặc cấu hình storage cục bộ (API-26, API-29, API-42) → `500`, không bao giờ `503`. Ở complete, hạn của dòng được kiểm tra trước khi gọi storage (`409 upload_expired`). Kiểm tra nội dung thất bại → dòng `rejected` với `rejection_reason` rồi `400`. Storage lỗi tạm thời hoặc trả `403` khi `stat` → `503`, dòng giữ `pending` để gọi `complete` lại; `stat` thiếu `content_length` hoặc lỗi không phân loại được → `500`, dòng giữ `pending`; nếu không bao giờ hoàn tất, dòng `expired` sau `upload_expires_at + pending_upload_grace_seconds` (task `submission_file_cleanup`). Không gọi storage khi đang giữ transaction. Sau commit mà crash trước khi xóa đối tượng cũ: đối tượng được dọn ở lần chạy sau (`object_deleted_at IS NULL`) |
| Idempotency | `complete` trên tệp đã `active` → `200`. Khởi tạo lại khi đang có tệp `pending` thay tệp đó (`deleted`), không bao giờ có hai `pending`. Xóa tệp đã `deleted` → `204`. Hai `complete` đồng thời: lượt sau chờ `speaker_submission_files FOR UPDATE`, đọc `active` và trả `200` |
| Đồng thời | `speaker_submissions FOR UPDATE` tuần tự hóa khởi tạo, hoàn tất và xóa trên cùng đơn; `uq_speaker_submission_files_one_active` và `_one_pending` là lưới an toàn (`23505` → `upload_not_pending`). Duyệt, từ chối, rút đơn lấy `events FOR UPDATE` nên không chen giữa kiểm tra và ghi của hoàn tất (`events FOR SHARE` xung đột với `FOR UPDATE`). Hai thiết bị cùng thay tệp: lượt khởi tạo sau thay `pending` của lượt trước, `complete` của lượt trước nhận `upload_not_pending` |
| Phân quyền | Chỉ chủ đơn (`can_manage_own_submission_files`, kiểm tra sở hữu trong SQL), đơn `pending` hoặc `approved`, trong hạn `speaker_materials_closes_at`. `file_id` phải thuộc `submission_id` trong path (nếu không `404`). Admin không tải lên thay người khác. Khóa truy cập storage chỉ ở server; trình duyệt chỉ nhận URL ký trước ngắn hạn |

### 9.9. Luồng F: Rút đơn, hủy đăng ký và chuyển loại tham gia

Quy tắc mặc định (Q32, Q33): mỗi user có tối đa **một** bản ghi tham gia hoạt động (`registered`, `pending`, `approved`) cho mỗi event, bất kể loại. Chuyển loại tham gia là hai thao tác tách biệt: kết thúc bản ghi hiện tại, rồi tạo bản ghi mới. Không có endpoint "chuyển" nguyên tử trong MVP (YAGNI): giữa hai bước, người dùng có thể mất suất nếu event đã đầy. SPA cảnh báo điều này trước khi hủy.

> **Hiện trạng v1.2.** Chỉ có hủy đăng ký tham dự (v1.2 9.7); không có khái niệm rút đơn hay chuyển loại. **Chuyển đổi (M1, M3).** Hủy đăng ký chuyển sang `event_participations` ở M1; rút đơn và chuyển loại xuất hiện ở M3.

#### 9.9.1. Hủy đăng ký tham dự

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant FE as SPA
    participant C as RegistrationsController
    participant S as registrations service
    participant DB as PostgreSQL

    U->>FE: Bấm Hủy đăng ký
    FE->>C: POST /api/v1/me/registrations/{id}/cancel
    C->>S: cancel(actor, registration_id)
    S->>DB: SELECT event_participations WHERE pid AND user_id = actor AND participation_type = attendee (không khóa, chỉ lấy event_id)
    alt Không có
        C-->>FE: 404 not_found
    end
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE id FOR UPDATE
        S->>DB: SELECT event_participations WHERE id FOR UPDATE
        alt Đã cancelled
            S->>DB: COMMIT
            C-->>FE: 200 (idempotent)
        else Event cancelled hoặc completed
            S->>DB: ROLLBACK
            C-->>FE: 409 event_not_open_for_registration
        else now ≥ coalesce(cancellation_deadline, starts_at)
            S->>DB: ROLLBACK
            C-->>FE: 409 cancellation_window_closed
        else Hợp lệ
            S->>DB: UPDATE event_participations SET cancelled, cancelled_at = now WHERE status = registered
            S->>DB: UPDATE events SET registered_count = registered_count - 1 WHERE registered_count > 0
            S->>DB: COMMIT
            C-->>FE: 200 registration cancelled
        end
    end
    Note over S,DB: Thứ tự khóa event rồi participation giống luồng đăng ký, nên không deadlock. Giảm bộ đếm 0 dòng thì Internal và rollback
```

| Khía cạnh | Xử lý |
|---|---|
| Xử lý lỗi | `404` → idempotency `200` → `409 event_not_open_for_registration` → `409 cancellation_window_closed` → `503` lock timeout. Giảm bộ đếm khớp 0 dòng là bất biến bị vi phạm: `Internal`, rollback, log `error` (đối soát ở 19.3) |
| Idempotency | Hủy lặp lại: `200`, `registered_count` chỉ giảm một lần |
| Đồng thời | `events FOR UPDATE` → `event_participations FOR UPDATE`. Hủy đồng thời với đăng ký của người khác: tuần tự hóa, suất được giải phóng cho người đến sau. Hủy đồng thời với nộp đơn trình bày của chính user: một thứ tự tuần tự hợp lệ (nộp trước thì `participation_conflict`, hủy trước thì nộp thành công) |
| Phân quyền | Chỉ chủ (`can_cancel_own_participation`, điều kiện sở hữu trong SQL); của người khác hoặc không phải bản ghi `attendee` → `404` |

#### 9.9.2. Rút đơn trình bày

```mermaid
sequenceDiagram
    autonumber
    actor SP as Speaker
    participant FE as SPA
    participant C as SubmissionsController
    participant S as submissions service
    participant DB as PostgreSQL

    SP->>FE: Bấm Rút đơn
    FE->>C: POST /api/v1/me/speaker-submissions/{id}/withdraw
    C->>S: withdraw(actor, submission_id)
    S->>DB: SELECT participation JOIN submission WHERE pid AND user_id = actor (không khóa, lấy event_id)
    alt Không có
        C-->>FE: 404 not_found
    end
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE id FOR UPDATE
        S->>DB: SELECT event_participations WHERE id FOR UPDATE
        alt Đã withdrawn
            S->>DB: COMMIT
            C-->>FE: 200 (idempotent)
        else status = rejected
            S->>DB: ROLLBACK
            C-->>FE: 409 submission_not_pending
        else Event cancelled hoặc completed
            S->>DB: ROLLBACK
            C-->>FE: 409 event_not_open_for_speaker_applications
        else now ≥ starts_at
            S->>DB: ROLLBACK
            C-->>FE: 409 withdrawal_window_closed
        else pending hoặc approved
            S->>DB: UPDATE event_participations SET withdrawn, cancelled_at = now WHERE status IN pending, approved
            opt Đơn đã approved
                S->>DB: UPDATE events SET approved_speaker_count = approved_speaker_count - 1 WHERE approved_speaker_count > 0
            end
            S->>DB: COMMIT
            C-->>FE: 200 SpeakerSubmissionView withdrawn
        end
    end
    Note over S,DB: Đơn rút khỏi chương trình công khai ngay. Tệp được lên lịch xóa sau ended_file_retention_days. Dòng speaker_submissions giữ làm lịch sử
```

| Khía cạnh | Xử lý |
|---|---|
| Xử lý lỗi | `404` → `200` (đã rút) → `409 submission_not_pending` (đã `rejected`) → `409 event_not_open_for_speaker_applications` → `409 withdrawal_window_closed` → `503`. Giảm `approved_speaker_count` khớp 0 dòng: `Internal`, rollback |
| Idempotency | Rút lặp lại: `200`, bộ đếm chỉ giảm một lần |
| Đồng thời | `events FOR UPDATE` → `event_participations FOR UPDATE`: rút đồng thời với duyệt tuần tự hóa (R5): duyệt trước thì rút giảm bộ đếm; rút trước thì duyệt `409 submission_not_pending`. Rút đồng thời với đăng ký Attendee của chính user: đăng ký sau khi rút thành công, nếu trước đó thì `participation_conflict` |
| Phân quyền | Chỉ chủ đơn (`can_cancel_own_participation`); đơn của người khác `404`. Admin không rút thay (MVP, Q42) |

#### 9.9.3. Chuyển loại tham gia và tranh chấp suất

| Từ | Sang | Cách thực hiện | Điều kiện |
|---|---|---|---|
| Attendee `registered` | Speaker | Hủy đăng ký (9.9.1), rồi nộp đơn (9.6) | Còn trong hạn hủy; hạn nộp đơn còn mở |
| Speaker `pending` hoặc `approved` | Attendee | Rút đơn (9.9.2), rồi đăng ký (9.5) | Trước `starts_at`; event còn nhận đăng ký và còn chỗ |
| Speaker `rejected` | Attendee | Đăng ký trực tiếp | Không có bản ghi hoạt động; event còn nhận đăng ký và còn chỗ |
| Speaker `rejected` hoặc `withdrawn` | Speaker lần nữa | Nộp đơn mới (bản ghi và `speaker_submissions` mới); Admin không mở lại đơn cũ (Q38) | Hạn nộp đơn còn mở |
| Attendee `cancelled` | Attendee lần nữa | Kích hoạt lại bản ghi `cancelled` gần nhất (cùng `id`) | Event còn nhận đăng ký và còn chỗ |

Sơ đồ dưới minh họa tranh chấp: người dùng X (đơn cũ đã `rejected`) đăng ký Attendee trong khi người dùng Y cũng giành suất cuối, và X mở thêm một tab nộp đơn mới. Cả ba transaction xếp hàng ở khóa `events`.

```mermaid
sequenceDiagram
    autonumber
    participant T1 as Tx X đăng ký Attendee
    participant T2 as Tx Y đăng ký Attendee
    participant T3 as Tx X nộp đơn trình bày
    participant DB as PostgreSQL

    Note over DB: events còn 1 suất. X có bản ghi speaker rejected, không có bản ghi hoạt động
    T1->>DB: SELECT events FOR UPDATE
    T2->>DB: SELECT events FOR UPDATE (chờ)
    T3->>DB: SELECT events FOR UPDATE (chờ)
    alt T1 lấy khóa trước
        T1->>DB: participations của X không có bản ghi hoạt động, registered_count thấp hơn capacity
        T1->>DB: INSERT attendee registered, registered_count + 1, COMMIT
        DB-->>T2: khóa được cấp
        T2->>DB: registered_count bằng capacity, ROLLBACK, 409 event_full
        DB-->>T3: khóa được cấp
        T3->>DB: X đã có attendee registered, ROLLBACK, 409 participation_conflict
    else T3 lấy khóa trước
        T3->>DB: INSERT speaker pending, INSERT speaker_submissions, COMMIT
        DB-->>T1: khóa được cấp
        T1->>DB: X có speaker pending, ROLLBACK, 409 participation_conflict
        DB-->>T2: khóa được cấp
        T2->>DB: còn suất vì pending Speaker không chiếm chỗ, INSERT attendee, COMMIT
    end
```

| Khía cạnh | Xử lý |
|---|---|
| Xử lý lỗi | Mọi nhánh thua cuộc rollback toàn bộ và trả mã `409` cụ thể (`event_full`, `participation_conflict`); bản ghi `rejected` cũ không bị đổi. `uq_event_participations_active` bảo đảm dù có lỗi code vẫn không tạo hai bản ghi hoạt động |
| Idempotency | Mỗi bước (hủy, rút, đăng ký, nộp đơn) idempotent như ở 9.5, 9.6, 9.9.1, 9.9.2; chuỗi chuyển loại có thể thử lại từng bước |
| Đồng thời | Một khóa `events` duy nhất quyết định thứ tự; không có kết quả mà X vừa là Attendee vừa là Speaker hoạt động ở cùng event, và tổng Attendee không vượt `capacity` (TC-PART, TC-CON) |
| Phân quyền | Mỗi bước dùng policy của bước đó; không có đặc quyền nào để "chuyển": Admin cũng là một user tham gia như mọi người (Q41) |

---

## 10. Background Jobs & Email Architecture

Phạm vi thay đổi của v1.3 đối với mục này rất hẹp. Các cơ chế tin cậy dưới đây là **Hiện trạng v1.2** đã hiện thực ở Phase 5 (`src/services/{outbox,email_notifications,rate_limiter}.rs`, `src/workers/*`, `src/tasks/*`) và được giữ nguyên ở **Đích v1.3**: transactional outbox (10.3), retry do database điều khiển với lease và fencing token (10.4, ADR-013), fan-out keyset với `fanout_cursor` / `fanout_upper_bound` (10.5, ADR-015), quy tắc worker email thông báo (10.4.5, ADR-016), request generation của `AuthEmailWorker` (10.4.6, ADR-014), timeout SMTP và xử lý chuyển phát trùng (10.8), tùy chọn đồng ý nhận email (opt-in, 10.5, 10.6). Mục 10.4 (10.4.1 đến 10.4.8) không có thay đổi nào.

Những gì thay đổi, tất cả thuộc **Đích v1.3** và chưa được hiện thực:

| Thay đổi | Mục | Phase chuyển đổi (16.4) |
|---|---|---|
| Người publish luôn là Admin (API-34); publish không cần Speaker; transaction publish theo thứ tự khóa mới ở 5.6 | 10.2, 10.3 | M2 |
| Template email và truy vấn render bỏ hoàn toàn thông tin Speaker (không còn `events.speaker_id` để join) | 10.6 | M2 |
| Tác vụ mới `submission_file_cleanup` (dọn tệp trình bày, 4.5) | 10.1, 10.9, 10.10 | M4 |
| Phạm vi fan-out không có người nhận đặc biệt (Q14 sửa đổi) | 10.5.4 | M2 |
| Email quyết định duyệt hoặc từ chối đơn trình bày: thiết kế tùy chọn, không thuộc lõi (Q36) | 10.13.1 | Sau M3, cần Product duyệt |
| Tổng hợp Hiện trạng v1.2, Đích v1.3, Chuyển đổi và bất biến cần giữ | 10.14 | M1 đến M5 |

### 10.1. Thành phần

**Hiện trạng v1.2** (đã hiện thực, `src/app.rs` đăng ký 3 worker và 7 task). **Đích v1.3** thêm một task (dòng có nhãn [Đích v1.3]); không thêm worker nào ở lõi.

| Thành phần | Loại | Queue / lịch | Retry | Việc làm |
|---|---|---|---|---|
| `MailerWorker` | [Loco], tự đăng ký | — | Không | Không được app sử dụng: app không gọi `Mailer::mail*` (F6) |
| `AuthEmailWorker` | [App] `BackgroundWorker<AuthEmailArgs { user_id: i64, kind, generation: i32 }>`, `kind` là `verification` hoặc `password_reset` | Postgres queue, priority 100, unique key `auth:<kind>:<user_id>:<generation>` | **Retry của Loco**: `max_retries` 3, `retry_backoff` 30 s (tối đa 4 lần chạy) | Kiểm tra thế hệ yêu cầu, phát hành token khi gửi, lưu hash, gửi email xác minh/reset (10.4.6) |
| `OutboxDispatchWorker` | [App] `BackgroundWorker<OutboxDispatchArgs { outbox_event_id: i64 }>` | Postgres queue, priority 0, unique key `outbox:<id>` | **Không** dùng retry của Loco (`max_retries = 0`). Lịch retry trong `outbox_events` | Claim một dòng outbox, fan-out theo lô (10.5) |
| `SendEmailNotificationWorker` | [App] `BackgroundWorker<SendEmailArgs { email_notification_id: i64 }>` | Postgres queue, priority 0, unique key `email:<id>` | **Không** dùng retry của Loco. Lịch retry trong `email_notifications` | Gửi một email cho một người nhận |
| `outbox_sweep` | [App] Task | Scheduler, `run every 1 minute` | — | Enqueue outbox đến hạn hoặc có lease hết hạn; đóng dòng hết lượt |
| `email_notification_sweep` | [App] Task | Scheduler, `run every 1 minute` | — | Như trên cho `email_notifications` |
| `complete_past_events` | [App] Task | Scheduler, `run every 10 minutes` | — | `published` và `ends_at < now` → `completed` |
| `purge_history` | [App] Task | Scheduler, hằng ngày 03:00 UTC | — | Xóa outbox/email cũ theo chính sách 6.12 |
| `check_registration_counters` | [App] Task | Chạy theo yêu cầu (`cargo loco task`), không nằm trong scheduler | — | Đối soát bộ đếm (19.3), thoát với mã khác 0 nếu lệch. **Đích v1.3:** giữ tên task; kiểm tra thêm `approved_speaker_count` so với số bản ghi `speaker` ở trạng thái `approved` (6.11) |
| `submission_file_cleanup` [Đích v1.3] | [App] Task | Scheduler, `run every 10 minutes` [Target] | — | Đánh dấu `expired` cho tệp `pending` quá hạn, chuyển `deleted` theo retention, xóa object ở storage rồi đặt `object_deleted_at` (4.5, 6.7). Idempotent, không enqueue worker |

Đăng ký trong `Hooks::connect_workers`: `queue.register(OutboxDispatchWorker::build(ctx))`, `queue.register(SendEmailNotificationWorker::build(ctx))` (không override `max_retries`, nên mặc định 0); `queue.register_with_retry_policy(AuthEmailWorker::build(ctx), RetryPolicy { max_retries, backoff })` với giá trị từ `settings.auth_email` [Loco 1.3, F3].

Priority: `perform_later_unique` luôn enqueue với priority mặc định 0 (F4). `AuthEmailWorker` cần priority 100 để không phải chờ sau hàng nghìn job thông báo, nên enqueue qua helper `enqueue_auth_email(ctx, args)`: ở `BackgroundQueue` gọi `ctx.queue_provider` → `Queue::enqueue_unique(AuthEmailWorker::class_name(), None, args, None, Some(100), key)`; ở chế độ khác gọi `AuthEmailWorker::perform_later(ctx, args)` để test (`ForegroundBlocking`) vẫn chạy inline (F22). Outbox và email thông báo cùng priority 0, lấy theo `run_at` (gần đúng FIFO).

Payload job chỉ chứa ID nội bộ (và `kind`, `generation` với email xác thực). Worker luôn đọc lại dữ liệu mới nhất từ DB, không tin dữ liệu chụp lúc enqueue. Không payload nào chứa token, nội dung email hay địa chỉ email.

**Đích v1.3:** `submission_file_cleanup` do scheduler gọi trực tiếp (cùng cách với `complete_past_events`), không đi qua `pg_loco_queue`, không có payload. Lịch được khai báo trong block `scheduler` của config (mục 13) cùng cú pháp đã xác minh ở V8. Task chỉ làm việc trên bảng `speaker_submission_files` và storage, với thứ tự khóa ở 5.6 (`speaker_submission_files FOR UPDATE SKIP LOCKED`, gọi storage ngoài transaction). Nó không ghi `outbox_events` hay `email_notifications` và không đọc `users`.

### 10.2. Cơ chế enqueue

| Từ đâu | API | Thời điểm | Đánh dấu |
|---|---|---|---|
| Service `events::publish` (Admin gọi qua API-34; v1.2: `POST /events/{id}/publish`, #29) | `OutboxDispatchWorker::perform_later_unique(ctx, args, format!("outbox:{id}"))` | **Sau** commit; lỗi chỉ log `warn` | Không đổi `queued_at` (sweep có thể enqueue thêm, vô hại) |
| `OutboxDispatchWorker` (fan-out) | `SendEmailNotificationWorker::perform_all_later(ctx, Vec<args>)` cho bản ghi mới của lô | Sau commit của từng lô; lỗi chỉ log | Bản ghi được insert với `queued_at = now()` |
| Task `outbox_sweep`, `email_notification_sweep` | `perform_later_unique` với key tương ứng | Mỗi phút | `queued_at = now()` đặt **trước** khi enqueue, trong cùng câu lệnh chọn việc (10.4.4) |
| Admin retry email (API-48; v1.2: #45) | `SendEmailNotificationWorker::perform_later_unique` | Sau commit | `queued_at = now()` |
| `identity` service (register, resend, forgot) | `enqueue_auth_email` | Sau commit; lỗi chỉ log | — |
| Duyệt đơn trình bày, **tùy chọn** (10.13.1, Q36; không thuộc lõi) | `OutboxDispatchWorker::perform_later_unique` với key `outbox:<id>`, cùng đường nhanh như publish | Sau commit của transaction duyệt; lỗi chỉ log `warn` | Như publish: sweep là đường an toàn |

Quy ước "đánh dấu rồi mới enqueue": nếu enqueue lỗi sau khi đã đặt `queued_at`, dòng chỉ bị trễ thêm `requeue_after_seconds` rồi được sweep enqueue lại. Ngược lại, không bao giờ có dòng đang chờ mà sweep không nhìn thấy.

`perform_later_unique` chỉ gộp các job **đang chờ** cùng key [Loco, F4]. Nó giảm job thừa, nhưng không thay thế được claim có điều kiện trong worker.

### 10.3. Rủi ro dual-write và transactional outbox

Publish event cần hai việc: đổi trạng thái event (SeaORM pool) và tạo job (sqlx queue pool). Hai pool là hai kết nối khác nhau, không có transaction chung (F2).

| Cách làm | Sự cố | Hậu quả |
|---|---|---|
| Commit rồi mới enqueue | Process chết hoặc queue lỗi sau commit, trước enqueue | Event đã publish nhưng **không ai được thông báo**, không có dấu vết để phục hồi |
| Enqueue rồi mới commit | Commit thất bại hoặc rollback | Job thông báo cho event **vẫn là draft** (vi phạm yêu cầu) |
| Enqueue rồi mới commit | Worker chạy trước khi commit hiển thị | Worker đọc thấy `draft`, bỏ qua, thông báo bị mất |
| "Gọi `perform_later` trong transaction" | Giống dòng trên, vì queue không tham gia transaction | Như trên |

**Transactional outbox** giải quyết bằng cách biến "yêu cầu thông báo" thành dữ liệu nghiệp vụ:

1. Trong **cùng transaction** publish: `UPDATE events ... status = 'published'` và `INSERT INTO outbox_events (event_type = 'event.published', dedupe_key = 'event.published:<id>')`. Hoặc cả hai cùng commit, hoặc không có gì.
2. Sau commit, enqueue `OutboxDispatchWorker` ngay (đường nhanh, độ trễ vài giây).
3. `outbox_sweep` mỗi phút tìm dòng `pending` chưa được xử lý và enqueue lại (đường an toàn).
4. Worker claim dòng outbox bằng update có điều kiện (cấp lease có fencing token), fan-out theo lô có checkpoint, đánh dấu `processed`. Xử lý lặp lại an toàn nhờ `email_notifications.dedupe_key` (10.4, 10.5).

Kết quả: yêu cầu thông báo **không bị mất** nếu publish đã commit và database còn nguyên. Ngược lại, không thể có thông báo cho event chưa publish. Độ trễ xấu nhất khi đường nhanh lỗi là khoảng chu kỳ sweep cộng thời gian khởi động subprocess của scheduler.

**Đích v1.3 (Chuyển đổi ở M2, xem 16.3).** Cơ chế không đổi, chỉ đổi người gọi và thứ tự khóa:

| Khía cạnh | Hiện trạng v1.2 | Đích v1.3 |
|---|---|---|
| Người publish | Speaker phụ trách event hoặc Admin (`can_manage_event`) | Chỉ Admin (`can_manage_events`, API-34) |
| Điều kiện nghiệp vụ | `ck_events_speaker_required`: event không phải `draft` phải có `speaker_id`; publish trả `400 speaker_required` hoặc `speaker_not_eligible` nếu thiếu | Không cần Speaker: publish được khi có 0 Speaker đã duyệt; `ck_events_speaker_required` bị bỏ ở M1 |
| Khóa trong transaction publish | `events FOR UPDATE` → `users FOR SHARE` (actor, speaker, theo `id` tăng dần) | `events FOR UPDATE` → `users` (actor) `FOR SHARE` (5.6) |
| Ghi outbox | Cùng transaction: `UPDATE events` + `INSERT outbox_events` (`event.published:<id>`, `fanout_upper_bound`) | Giữ nguyên, từng chữ |
| Số dòng outbox cho một event | Đúng một, nhờ `uq_outbox_events_dedupe_key` | Giữ nguyên (TC-PUB-01, TC-PUB-CON-01) |

Duyệt hay từ chối đơn trình bày **không** ghi `event.published` và không kích hoạt thông báo gửi toàn bộ người dùng: dedupe key `event.published:<event_id>` bảo đảm mỗi event chỉ có đúng một thông báo công bố, và lõi không có loại outbox nào khác phát sinh từ việc duyệt (10.13.1 mô tả phương án tùy chọn gửi một email giao dịch cho người nộp đơn).

Phương án đã loại:

| Phương án | Lý do loại |
|---|---|
| Ghi thẳng vào `pg_loco_queue` trong transaction SeaORM (cùng database) | Gắn chặt vào schema nội bộ của Loco; bảng này đã đổi cột ở 1.3.0 (`attempts`, `unique_key`) và có thể đổi tiếp |
| `LISTEN/NOTIFY` | Không bền vững; mất thông báo khi không có listener |
| CDC (Debezium) + message broker | Thêm hạ tầng không cần thiết cho MVP |
| Chấp nhận mất thông báo, chỉ log | Vi phạm yêu cầu "đảm bảo tính nhất quán giữa việc xuất bản event và yêu cầu gửi thông báo" |

### 10.4. Hợp đồng retry, lease và phục hồi

**Hiện trạng v1.2 = Đích v1.3.** Toàn bộ 10.4.1 đến 10.4.8 (so sánh phương án, vòng đời, SQL tham chiếu, pseudocode, giá trị mặc định) đã được hiện thực ở Phase 5 (`src/services/outbox.rs`, `src/services/email_notifications.rs`, `src/workers/*`, `src/services/auth_email.rs`) và **không đổi** ở v1.3. Việc chuyển đổi miền nghiệp vụ (16.3) không được sửa các câu SQL (a) đến (i) hay thứ tự `Rate limiter → Claim → Recheck → Render → Revalidate → SMTP → Persist`; mọi thay đổi trong vùng này phải được so khớp với văn bản và chạy lại TC-RETRY-*, TC-LEASE-*, TC-EMAIL-LEASE-*, TC-AUTH-STALE-* (15.4, 15.4.1). Điểm duy nhất chạm tới vùng này là bước `recheck` và render của 10.4.5: ở v1.2 nó đọc dữ liệu Speaker của event, ở v1.3 không còn (10.6).

#### 10.4.1. So sánh phương án

| Phương án | Mô tả | Ưu | Nhược |
|---|---|---|---|
| A. Loco lên lịch retry, DB giữ trạng thái nghiệp vụ | Worker trả `Err` khi lỗi tạm thời; Loco requeue với `run_at` lùi dần; bảng app chỉ ghi `status`, `last_error` | Ít code; backoff có sẵn | Hai bộ đếm lệch nhau: `pg_loco_queue.attempts` thuộc từng job, trong khi job do sweep/admin tạo bắt đầu từ 0, và reaper requeue không tăng bộ đếm (F5), nên tổng số lần thử của một bản ghi không bị giới hạn. Lịch retry nằm trong bảng nội bộ của Loco, không truy vấn được theo bản ghi app. Khi Loco hết lượt mà bản ghi app vẫn cần xử lý thì vẫn phải có sweep. |
| **B. DB quản lý lịch retry, số lần thử, trạng thái; Loco chỉ thực thi** (chọn) | `max_retries = 0`. Worker ghi kết quả, `attempts`, `available_at` vào bảng app rồi trả `Ok`. Sweep enqueue các dòng đến hạn | Một nguồn sự thật; giới hạn số lần thử đúng cả khi worker chết (đếm ở claim); quan sát bằng SQL; không phụ thuộc chi tiết nội bộ của queue | Độ phân giải thời gian retry bằng chu kỳ sweep (1 phút); thêm task sweep; mỗi chu kỳ tốn một subprocess scheduler |
| C. Kết hợp | Loco lên lịch, DB ghi `available_at` cùng công thức, claim kiểm tra `available_at` | Retry đúng giờ hơn B | Hai công thức phải luôn khớp; job Loco chạy sớm hơn `available_at` một chút sẽ no-op rồi `completed`, việc chỉ được cứu nhờ sweep, tức vẫn cần toàn bộ máy móc của B; phức tạp nhất |

**Quyết định: B** cho `OutboxDispatchWorker` và `SendEmailNotificationWorker` (ADR-013). `AuthEmailWorker` không có bảng trạng thái riêng, nên dùng A (10.4.6); mỗi worker chỉ có **một** cơ chế lên lịch retry.

#### 10.4.2. Ai quyết định cái gì

| Quyết định | Nguồn thẩm quyền |
|---|---|
| Số lần thử | Cột `attempts`, tăng 1 mỗi lần **claim** thành công (kể cả claim lại sau khi lease hết hạn). Hoãn do rate limiter xảy ra trước claim nên không tính (10.4.5) |
| Thời điểm thử tiếp theo | `available_at` với dòng `pending`; `lease_expires_at` với dòng bị bỏ dở (`processing`/`sending`) |
| Trạng thái xử lý | Cột `status` + lease (`lease_token`, `lease_expires_at`) |
| Ngừng retry | Khi ghi kết quả lỗi tạm thời mà `attempts >= max_attempts`, hoặc khi sweep gặp lease hết hạn mà `attempts >= max_attempts` |
| Thất bại vĩnh viễn | Worker phân loại lỗi là vĩnh viễn (10.8) → `failed` ngay, bất kể `attempts` |
| Ai enqueue job | Đường nhanh (publish, fan-out, admin retry) và sweep. Worker không tự enqueue lại chính nó |
| Loco | Chỉ dequeue và chạy job; không retry các worker này; reaper chỉ dọn job kẹt trong `pg_loco_queue` |

Mọi so sánh thời gian dùng `now()` của PostgreSQL, không dùng đồng hồ của process, nên không có lệch giờ giữa các máy.

#### 10.4.3. Vòng đời `outbox_events`

```mermaid
stateDiagram-v2
    [*] --> pending: publish commit
    pending --> processing: claim (available_at đã tới, còn lượt), cấp lease_token mới
    processing --> processing: claim lại khi lease hết hạn (token mới, attempts + 1)
    processing --> processed: hoàn tất (ghi có fencing)
    processing --> pending: lỗi tạm thời, còn lượt (available_at = now + backoff)
    processing --> failed: lỗi vĩnh viễn hoặc hết lượt
    processing --> failed: sweep thấy lease hết hạn và hết lượt
    processed --> [*]
    failed --> [*]
```

**Lease ownership**: tại mọi thời điểm, chủ hợp lệ của một dòng `processing` là worker giữ `lease_token` bằng giá trị trong DB. Token chỉ đổi qua câu claim, và câu claim chỉ thành công khi lease đã hết hạn. Mọi câu ghi của worker (gia hạn, checkpoint, hoàn tất, ghi lỗi) có điều kiện `lease_token = $token`; worker cũ sau khi bị chiếm lease ghi 0 dòng và phải dừng.

#### 10.4.4. SQL tham chiếu cho `outbox_events`

`$lease` = `outbox_lease_seconds`, `$max` = `outbox_max_attempts`, `$base`/`$cap` = `outbox_retry_base_seconds`/`outbox_retry_max_seconds`.

```sql
-- (a) Claim. Token sinh mới ở worker (UUID v4).
UPDATE outbox_events
   SET status = 'processing',
       lease_token = $token,
       lease_expires_at = now() + make_interval(secs => $lease),
       attempts = attempts + 1,
       queued_at = NULL,
       updated_at = now()
 WHERE id = $id
   AND attempts < $max
   AND (   (status = 'pending'    AND available_at     <= now())
        OR (status = 'processing' AND lease_expires_at <= now()))
RETURNING id, event_type, aggregate_id, attempts, fanout_cursor, fanout_upper_bound;
-- 0 dòng: chưa đến hạn, đang có chủ hợp lệ, đã xong, hoặc hết lượt -> Ok(()) không làm gì

-- (b) Gia hạn lease + đọc checkpoint. Câu đầu tiên của MỌI transaction lô fan-out.
UPDATE outbox_events
   SET lease_expires_at = now() + make_interval(secs => $lease), updated_at = now()
 WHERE id = $id AND status = 'processing' AND lease_token = $token
RETURNING aggregate_id, fanout_cursor, fanout_upper_bound;
-- 0 dòng: đã mất lease -> ROLLBACK, dừng

-- (c) Checkpoint, cùng transaction với lô (xem 10.5)
UPDATE outbox_events
   SET fanout_cursor = $batch_last_user_id,
       recipients_created = recipients_created + $inserted_count,
       updated_at = now()
 WHERE id = $id AND lease_token = $token;

-- (d) Hoàn tất
UPDATE outbox_events
   SET status = 'processed', processed_at = now(),
       lease_token = NULL, lease_expires_at = NULL, last_error = NULL, updated_at = now()
 WHERE id = $id AND status = 'processing' AND lease_token = $token;

-- (e) Lỗi tạm thời (attempts đã được tăng ở claim)
UPDATE outbox_events
   SET status       = CASE WHEN attempts >= $max THEN 'failed' ELSE 'pending' END,
       failed_at    = CASE WHEN attempts >= $max THEN now() END,
       available_at = now() + make_interval(secs => LEAST($base * power(2, attempts - 1), $cap)),
       lease_token = NULL, lease_expires_at = NULL, queued_at = NULL,
       last_error = $error, updated_at = now()
 WHERE id = $id AND lease_token = $token;

-- (f) Lỗi vĩnh viễn (ví dụ event_type không biết)
UPDATE outbox_events
   SET status = 'failed', failed_at = now(),
       lease_token = NULL, lease_expires_at = NULL, last_error = $error, updated_at = now()
 WHERE id = $id AND lease_token = $token;

-- (g) Sweep, bước 1: đóng các dòng bị bỏ dở đã hết lượt
UPDATE outbox_events
   SET status = 'failed', failed_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error = 'lease_expired_after_max_attempts', updated_at = now()
 WHERE status = 'processing' AND lease_expires_at <= now() AND attempts >= $max;

-- (h) Sweep, bước 2: đánh dấu rồi trả về các dòng cần enqueue
UPDATE outbox_events SET queued_at = now(), updated_at = now()
 WHERE id IN (
     SELECT id FROM outbox_events
      WHERE attempts < $max
        AND (   (status = 'pending'    AND available_at     <= now())
             OR (status = 'processing' AND lease_expires_at <= now()))
        AND (queued_at IS NULL OR queued_at <= now() - make_interval(secs => $requeue_after))
      ORDER BY id
      LIMIT $sweep_batch
      FOR UPDATE SKIP LOCKED)
RETURNING id;
-- (i) với mỗi id: perform_later_unique(OutboxDispatchWorker, key = "outbox:<id>")
```

`fanout_upper_bound` được ghi trong transaction publish:

```sql
INSERT INTO outbox_events (event_type, aggregate_type, aggregate_id, dedupe_key, payload, fanout_upper_bound)
VALUES ('event.published', 'event', $event_id, 'event.published:' || $event_id::text,
        jsonb_build_object('event_pid', $event_pid),
        (SELECT COALESCE(max(id), 0) FROM users))
ON CONFLICT (dedupe_key) DO NOTHING;
```

Pseudocode worker:

```text
OutboxDispatchWorker.perform(outbox_event_id):
    token = uuid_v4()
    row = claim(outbox_event_id, token)                 -- (a)
    if row is None: return Ok(())
    result = match row.event_type:
        "event.published" -> fan_out_event_published(row.id, token)   -- 10.5
        other             -> Permanent("unknown_event_type")
    match result:
        Done           -> write(complete(row.id, token))              -- (d)
        LeaseLost      -> log warn "outbox_lease_lost"; return Ok(())
        Transient(e)   -> write(fail_transient(row.id, token, e))      -- (e)
        Permanent(e)   -> write(fail_permanent(row.id, token, e))      -- (f)
    return Ok(())

write(stmt):
    thử tối đa 3 lần với nghỉ 200 ms, 1 s
    vẫn lỗi DB -> log error; return Err   -- Loco đánh dấu job failed (không retry);
                                           -- dòng giữ lease, hết hạn rồi sweep (h) enqueue lại
    0 dòng     -> log warn "outbox_lease_lost"   -- worker khác đã chiếm, không ghi đè
```

Lỗi DB **trong** `fan_out_event_published` (mất kết nối, lock timeout) là `Transient`. Nếu chính việc ghi (e) cũng không được (DB sập), dòng vẫn ở `processing` với lease và được phục hồi khi lease hết hạn.

#### 10.4.5. SQL và pseudocode cho `email_notifications`

**Vòng đời một lần xử lý** (v1.2):

`Rate limiter (chờ có giới hạn, chưa claim) → Claim (lease ngắn) → Recheck → Render → Revalidate + gia hạn lease → SMTP (có timeout) → Ghi kết quả có fencing`

| Giai đoạn | Giữ lease? | Giữ transaction / connection? | Thời gian tối đa |
|---|---|---|---|
| Chờ rate limiter | Không (chưa claim) | Không | `rate_limit_max_wait_seconds` (5 s). Hết hạn → hoãn dòng (a0), không tốn lượt |
| Claim | Bắt đầu lease `email_claim_lease_seconds` (60 s) | Một câu `UPDATE` autocommit, connection trả về pool ngay | — |
| Recheck + render | Có | Vài câu `SELECT` autocommit, không khóa | `email_prepare_timeout_seconds` (10 s), bọc bằng `tokio::time::timeout` |
| Revalidate | Gia hạn lease tới `now() + send_timeout_seconds + email_persist_margin_seconds` (60 s) | Một câu `UPDATE` autocommit | — |
| SMTP | Có (cửa sổ đã gia hạn) | Không giữ connection DB | `send_timeout_seconds` (30 s) |
| Ghi kết quả | Có | Một câu `UPDATE` autocommit, thử lại tối đa 3 lần | Trong `email_persist_margin_seconds` (30 s) |

Tổng thời gian từ claim tới khi ghi kết quả bị chặn bởi `email_prepare_timeout_seconds + send_timeout_seconds + email_persist_margin_seconds` (70 s), và lease luôn bao phủ giai đoạn đang chạy với điều kiện process không bị treo (VM pause, `SIGSTOP`).

`$claim_lease` = `email_claim_lease_seconds`, `$send_window` = `send_timeout_seconds + email_persist_margin_seconds`, `$max` = `email_max_attempts`, `$base`/`$cap` = `email_retry_base_seconds`/`email_retry_max_seconds`, `$defer` = `rate_limit_defer_seconds`.

```sql
-- (a0) Hoãn khi không lấy được hạn mức gửi. Không claim, không tăng attempts.
UPDATE email_notifications
   SET available_at = CASE WHEN status = 'pending'
                           THEN GREATEST(available_at, now() + make_interval(secs => $defer))
                           ELSE available_at END,
       queued_at = NULL, updated_at = now()
 WHERE id = $id
   AND (status = 'pending' OR (status = 'sending' AND lease_expires_at <= now()));
-- 0 dòng: dòng đã có chủ hoặc đã kết thúc, không làm gì

-- (a) Claim
UPDATE email_notifications
   SET status = 'sending', lease_token = $token,
       lease_expires_at = now() + make_interval(secs => $claim_lease),
       attempts = attempts + 1, queued_at = NULL, updated_at = now()
 WHERE id = $id
   AND attempts < $max
   AND (   (status = 'pending' AND available_at     <= now())
        OR (status = 'sending' AND lease_expires_at <= now()))
RETURNING id, pid, user_id, event_id, attempts, message_id, send_started_at;
-- send_started_at khác NULL: lần xử lý trước đã bắt đầu SMTP mà không ghi được kết quả
-- (crash hoặc timeout) -> lần này có thể gửi trùng; log warn "email_outcome_unknown_resend"

-- (b) Revalidate ngay trước SMTP: xác nhận còn sở hữu lease, gia hạn đủ cho SMTP + ghi kết quả
UPDATE email_notifications
   SET lease_expires_at = now() + make_interval(secs => $send_window),
       send_started_at = now(), updated_at = now()
 WHERE id = $id AND status = 'sending' AND lease_token = $token
RETURNING lease_expires_at;
-- 0 dòng: đã mất lease -> KHÔNG gửi

-- (c) Gửi được (SMTP 250)
UPDATE email_notifications
   SET status = 'sent', sent_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error_code = NULL, last_error = NULL, updated_at = now()
 WHERE id = $id AND lease_token = $token;

-- (d) Không còn đủ điều kiện (trước SMTP)
UPDATE email_notifications
   SET status = 'skipped', skipped_reason = $reason, lease_token = NULL, lease_expires_at = NULL, updated_at = now()
 WHERE id = $id AND lease_token = $token;

-- (e) Lỗi tạm thời. $outcome_unknown = true khi SMTP timeout (provider có thể đã nhận email).
UPDATE email_notifications
   SET status          = CASE WHEN attempts >= $max THEN 'failed' ELSE 'pending' END,
       failed_at       = CASE WHEN attempts >= $max THEN now() END,
       available_at    = now() + make_interval(secs => LEAST($base * power(2, attempts - 1), $cap)),
       send_started_at = CASE WHEN $outcome_unknown THEN send_started_at ELSE NULL END,
       lease_token = NULL, lease_expires_at = NULL, queued_at = NULL,
       last_error_code = $code, last_error = $error, updated_at = now()
 WHERE id = $id AND lease_token = $token;

-- (f) Lỗi vĩnh viễn (SMTP 5xx, địa chỉ sai, render lỗi): kết quả đã biết
UPDATE email_notifications
   SET status = 'failed', failed_at = now(), send_started_at = NULL,
       lease_token = NULL, lease_expires_at = NULL,
       last_error_code = $code, last_error = $error, updated_at = now()
 WHERE id = $id AND lease_token = $token;

-- (g) Sweep bước 1: đóng dòng bị bỏ dở đã hết lượt
UPDATE email_notifications
   SET status = 'failed', failed_at = now(), lease_token = NULL, lease_expires_at = NULL,
       last_error_code = CASE WHEN send_started_at IS NOT NULL THEN 'outcome_unknown' ELSE 'lease_expired' END,
       last_error = 'lease expired after max attempts', updated_at = now()
 WHERE status = 'sending' AND lease_expires_at <= now() AND attempts >= $max;

-- (h) Sweep bước 2: giống 10.4.4 (h), thay bảng và 'sending' thay 'processing'.
```

```text
SendEmailNotificationWorker.perform(email_notification_id):
    # 1. Hạn mức gửi: chờ có giới hạn, chưa claim, không giữ transaction hay connection
    if not rate_limiter.acquire_within(rate_limit_max_wait):
        write(defer(id))                                  -- (a0)
        log info outcome = "deferred"; return Ok(())

    # 2. Claim với lease ngắn
    token = uuid_v4()
    row = claim(id, token)                                -- (a)
    if row is None: return Ok(())                         -- permit bị bỏ phí; chấp nhận
    if row.send_started_at is not None: log warn "email_outcome_unknown_resend"

    # 3. Recheck + render trong thời hạn
    prepared = timeout(email_prepare_timeout, async {
        reason = recheck(row)      -- event published? user active + verified? preference bật?
        if reason: return Skip(reason)
        return Ready(render(row))  -- lỗi render -> Permanent("render_error")
    })
    match prepared:
        Elapsed       -> write(fail_transient(id, token, "prepare_timeout", outcome_unknown = false)); return Ok
        Skip(r)       -> write(skip(id, token, r)); return Ok
        Permanent(c)  -> write(fail_permanent(id, token, c)); return Ok
        Ready(email)  -> continue

    # 4. Xác nhận lease ngay trước tác dụng phụ bên ngoài
    if revalidate(id, token) is None:                     -- (b), 0 dòng
        log warn "email_lease_lost_before_send"; return Ok(())     -- không gửi

    # 5. SMTP, bị chặn bởi send_timeout < send_window
    outcome = timeout(send_timeout, deliver_now(email))
    match classify(outcome):                              -- bảng 10.8
        Sent          -> write(mark_sent(id, token))                               -- (c)
        Timeout       -> write(fail_transient(id, token, "timeout", outcome_unknown = true))   -- (e)
        Transient(c)  -> write(fail_transient(id, token, c, outcome_unknown = false))
        Permanent(c)  -> write(fail_permanent(id, token, c))                       -- (f)
    return Ok(())

write(stmt):  1 lần, rồi thử lại tối đa 3 lần (200 ms, 1 s, 5 s), tổng trong email_persist_margin
              0 dòng sau SMTP -> log warn "email_lease_lost_after_send"
              vẫn lỗi DB      -> log error (kèm message_id); return Err
                                 (job Loco failed; dòng giữ lease tới hết cửa sổ, rồi sweep claim lại)
```

Không có bước hủy SMTP giữa chừng: một khi lệnh `DATA` đã gửi, việc hủy không thu hồi được email. Biện pháp là không bao giờ **bắt đầu** SMTP khi chưa revalidate thành công, và chặn thời lượng SMTP bằng `send_timeout` nhỏ hơn cửa sổ lease đã gia hạn.

**Kiểm soát concurrency**: số job chạy đồng thời trong một process bằng `queue.num_workers` [Loco]; bộ giới hạn hạn mức dùng chung trong process. Một job đang chờ hạn mức chiếm một slot tối đa `rate_limit_max_wait_seconds`. Với nhiều worker process, `max_sends_per_second` của mỗi process = quota provider dành cho email thông báo chia cho số process (10.11).

#### 10.4.6. `AuthEmailWorker` (email xác minh và reset mật khẩu)

So sánh hai phương án cho email xác thực (giữ nguyên từ v1.1):

| Tiêu chí | A. Giữ `MailerWorker` của Loco | B. `AuthEmailWorker` của app (chọn) |
|---|---|---|
| Độ phức tạp | Thấp nhất: dùng nguyên starter | Thêm một worker nhỏ, một helper enqueue và hai cặp cột thế hệ/thời điểm yêu cầu trong `users`; không thêm bảng |
| Retry lỗi tạm thời | Không (F6); chỉ có `cargo loco jobs retry` thủ công | Có, retry của Loco với backoff, giới hạn 4 lần chạy |
| Bảo mật | Payload job là email đã render, **chứa link có token plaintext**, lưu trong `pg_loco_queue.task_data` tới khi retention xóa | Payload chỉ có `user_id`, `kind`, `generation`. Token phát hành trong bộ nhớ worker ngay trước khi gửi, chỉ hash được lưu |
| Token hết hạn khi job còn chờ | Có thể | Không: hạn tính từ lúc phát hành |
| Yêu cầu cũ bị thay thế hoặc thu hồi | Job cũ vẫn gửi token cũ | Job mang thế hệ cũ kết thúc không gửi |
| Theo dõi trạng thái | `pg_loco_queue` | Như A, cộng log có cấu trúc theo `user_pid`, `kind`, `generation`, `outcome` |

**Nhận diện job lỗi thời (v1.2).** Bản v1.1 phát hành token ở bất kỳ job nào chạy khi user còn đủ điều kiện, nên một job reset cũ chạy sau khi người dùng đã đổi mật khẩu vẫn tạo được reset token mới. Các phương án:

| Phương án | Mô tả | Đánh giá |
|---|---|---|
| **Request generation + kiểm tra có điều kiện trong transaction khóa dòng** (chọn) | Mỗi loại email có một bộ đếm thế hệ trong `users`. API tăng thế hệ khi chấp nhận yêu cầu; các thao tác thu hồi (reset thành công, đổi mật khẩu, khóa tài khoản) cũng tăng thế hệ. Job mang thế hệ; worker khóa user `FOR UPDATE` và chỉ phát hành token khi thế hệ khớp | Một phép so sánh số nguyên, kiểm chứng được bằng database assertion; mọi thao tác liên quan tuần tự hóa trên một dòng |
| `token_version` + generation | Dùng chung `token_version` (JWT) làm điều kiện | Trộn hai ý nghĩa: đăng xuất mọi thiết bị sẽ vô hiệu hóa yêu cầu reset và ngược lại; không phân biệt được hai loại email |
| Timestamp yêu cầu | Job mang `requested_at`, worker so với `reset_requested_at` | Hai yêu cầu trong cùng một microsecond hoặc lệch đồng hồ giữa process làm so sánh mơ hồ; thu hồi phải "dời" timestamp, khó đọc |
| Request identifier (UUID) | Lưu id yêu cầu hiện hành | Tương đương generation nhưng không cho biết thứ tự; không rẻ hơn |
| Chỉ update có điều kiện, không có thế hệ | Worker chỉ kiểm tra trạng thái user | Không phân biệt được job cũ và job mới của cùng một user đang đủ điều kiện (lỗi của v1.1) |

**Quy tắc** (mọi bước đều trong transaction có `SELECT ... FROM users WHERE id = $1 FOR UPDATE`):

| Thao tác | `email_verification_*` | `password_reset_*` |
|---|---|---|
| Đăng ký | `generation = 1`, `requested_at = now()`, token NULL | — |
| Gửi lại xác minh (ngoài cooldown) | `generation + 1`, xóa token và `sent_at`, `requested_at = now()` | — |
| Quên mật khẩu (ngoài cooldown, user `active`) | — | `generation + 1`, xóa token và `sent_at`, `requested_at = now()` |
| Xác minh thành công | Xóa token | — |
| Reset thành công | Đặt `email_verified_at` nếu NULL | `generation + 1`, xóa token và `sent_at` |
| Đổi mật khẩu | — | `generation + 1`, xóa token và `sent_at` |
| Khóa tài khoản | — | `generation + 1`, xóa token và `sent_at` |
| Worker phát hành token | Chỉ khi `job.generation = generation` và chưa xác minh và `active` | Chỉ khi `job.generation = generation` và `active` |

Sau commit của thao tác tạo yêu cầu, API gọi `enqueue_auth_email(ctx, AuthEmailArgs { user_id, kind, generation })` với unique key **`auth:<kind>:<user_id>:<generation>`**. Key chứa thế hệ, nên `enqueue_unique` chỉ gộp các job của **cùng** một thế hệ (chỉ xảy ra khi enqueue lặp do lỗi), không bao giờ gộp yêu cầu mới vào job của yêu cầu cũ. Retry và reaper của Loco đưa job về `queued` qua `requeue_unless_twin` [Loco `v1.3.1`, `pg.rs`]: job chỉ bị chuyển sang `cancelled` khi có job `queued` cùng key, tức cùng thế hệ.

```text
AuthEmailWorker.perform({ user_id, kind, generation }):
    tx = begin(); SET LOCAL lock_timeout = '3s'
    u = SELECT ... FROM users WHERE id = $user_id FOR UPDATE
    current = (kind == verification) ? u.email_verification_generation : u.password_reset_generation
    requested_at = (kind == verification) ? u.email_verification_requested_at : u.reset_requested_at
    if u is None
       or generation != current                                     -- lỗi thời: đã bị thay thế hoặc thu hồi
       or u.status != 'active'
       or (kind == verification and u.email_verified_at IS NOT NULL)
       or now() - requested_at > auth_request_max_age:              -- yêu cầu quá cũ (60 phút)
        commit; log info outcome = "stale_or_ineligible"; return Ok(())
    raw = base64url(OsRng 32 byte)
    if kind == verification:
        UPDATE users SET email_verification_token = sha256_hex(raw), email_verification_sent_at = now() WHERE id = $user_id
    else:
        UPDATE users SET reset_token = sha256_hex(raw), reset_sent_at = now() WHERE id = $user_id
    commit                                                          -- khóa được nhả trước SMTP
    email = render(AuthMailer template, link = FRONTEND_URL + path + "?token=" + raw)
    outcome = timeout(send_timeout, deliver_now(email))
    drop(raw)                                                       -- không log, không lưu, không đưa vào span
    match classify(outcome):                                        -- bảng 10.8
        Sent         -> return Ok(())
        Transient(_) -> return Err(...)    -- Loco requeue sau 30 s, 60 s, 120 s; lần chạy sau kiểm tra lại thế hệ
        Permanent(_) -> log warn; return Ok(())
```

Hành vi trong các tình huống:

| # | Tình huống | Hành vi |
|---|---|---|
| 1 | Người dùng yêu cầu reset nhiều lần | Lần trong cooldown 60 s (theo `reset_requested_at`) bị bỏ qua âm thầm; lần ngoài cooldown tạo thế hệ mới |
| 2 | Yêu cầu mới thay thế yêu cầu cũ | Thế hệ tăng và token cũ bị xóa trong cùng transaction: link cũ hết hiệu lực ngay; job cũ khi chạy thấy thế hệ lệch, không gửi |
| 3 | Job cũ chạy sau job mới | Thế hệ lệch → không gửi, không chạm vào token của job mới |
| 4 | Đổi mật khẩu khi job reset đang chờ | Đổi mật khẩu tăng thế hệ → job không phát hành token |
| 5 | Reset thành công nhưng job cũ còn trong queue | Reset tăng thế hệ → job cũ không phát hành token |
| 6 | Retry sau khi trạng thái xác thực thay đổi | Mỗi lần chạy lại đều kiểm tra thế hệ dưới khóa; yêu cầu đã hoàn tất hoặc bị thu hồi không được kích hoạt lại |
| 7 | Worker bị terminate, reaper đưa job lại queue | Như 6. Nếu thế hệ vẫn hiện hành, job phát hành token mới và gửi lại; token của lần trước (nếu đã tới tay người dùng) hết hiệu lực |
| 8 | Hai worker xử lý yêu cầu của cùng tài khoản đồng thời | `FOR UPDATE` tuần tự hóa hai transaction. Job thế hệ cũ luôn thấy lệch và không ghi; hai job cùng thế hệ (enqueue lặp) đều có thể gửi, token của job commit sau là token hiệu lực. Không có lost update vì mỗi transaction ghi token và `sent_at` cùng lúc trên dòng đã khóa |
| — | Process chết sau khi tạo user, trước khi enqueue | Không có job. **Không tự phục hồi**; người dùng dùng "gửi lại" khi đăng nhập bị `403 email_not_verified` |
| — | SMTP đã chấp nhận nhưng process chết trước khi trả `Ok` | Như 7: có thể có email thứ hai, chỉ token mới nhất hiệu lực |

Giới hạn còn lại: reaper requeue không tăng `attempts` (F5), nên một job làm **process** chết lặp lại sẽ được chạy lại mỗi lần reaper quét, trong phạm vi `auth_request_max_age`. Sau thời hạn đó job kết thúc như yêu cầu quá cũ.

#### 10.4.7. Giá trị mặc định và giới hạn

| Worker | `max_attempts` | Backoff | Lease | Lịch thử (sau lần đầu lỗi) |
|---|---|---|---|---|
| `OutboxDispatchWorker` | 6 (`outbox_max_attempts`) | `min(60 s · 2^(n−1), 1800 s)` | 300 s, gia hạn mỗi lô | 1, 2, 4, 8, 16 phút, rồi `failed` |
| `SendEmailNotificationWorker` | 5 (`email_max_attempts`) | `min(60 s · 2^(n−1), 3600 s)` | 60 s khi claim; gia hạn 60 s tại revalidate | 1, 2, 4, 8 phút, rồi `failed` |
| `AuthEmailWorker` | 4 lần chạy (`max_retries` 3) | Loco: `30 s · 2^(n−1)`, tối đa 1 giờ | — (khóa dòng `users` trong transaction ngắn; reaper cho job kẹt) | 30 s, 60 s, 120 s, rồi `failed` trong `pg_loco_queue` |

`n` là số lần thử đã thực hiện. Với hai worker đầu, thời gian thực tế cộng thêm tối đa một chu kỳ sweep (60 s) và thời gian khởi động subprocess scheduler. Hoãn do rate limiter (10.4.5 (a0)) không tính là một lần thử. `requeue_after_seconds` = 300.

Ràng buộc (kiểm tra lúc boot, 13.4):

- `outbox_lease_seconds` (300) > 2 × `fanout_statement_timeout_seconds` (60).
- `email_claim_lease_seconds` (60) ≥ `email_prepare_timeout_seconds` (10) + 10.
- `email_persist_margin_seconds` (30) ≥ 10; cửa sổ sau revalidate = `send_timeout_seconds` + `email_persist_margin_seconds`.
- `rate_limit_max_wait_seconds` (5) ≤ 10, để một job chờ hạn mức không giữ slot worker lâu.

#### 10.4.8. Quan hệ giữa reaper, lease và retry của app

| Cơ chế | Phạm vi | Bảo vệ khỏi | Không làm |
|---|---|---|---|
| Reaper của Loco (`queue.reaper.age_minutes` 10) | Dòng `pg_loco_queue` ở `processing` không có heartbeat | Job Loco kẹt sau khi worker chết | Không biết lease của app; không tăng `attempts` |
| Heartbeat của Loco | `pg_loco_queue.updated_at` của job đang chạy | Reaper chiếm nhầm job còn sống | **Không** gia hạn `outbox_events.lease_expires_at` |
| Lease của app (`lease_token`, `lease_expires_at`) | Dòng outbox/email | Hai worker cùng làm một dòng; worker cũ ghi đè worker mới | Không tạo job |
| Retry của app (`attempts`, `available_at`) | Dòng outbox/email | Lỗi tạm thời; giới hạn số lần thử | Không tạo job |
| Sweep | Dòng đến hạn hoặc lease hết hạn | Job bị mất (enqueue lỗi, Loco job `failed`, worker chết) | Không tự xử lý nghiệp vụ |

Với outbox và email thông báo, reaper chỉ là vệ sinh queue: khi reaper requeue một job cũ, job đó chạy claim, thấy dòng đã có chủ hoặc đã xong, và kết thúc no-op. Tính đúng không phụ thuộc vào reaper.

### 10.5. Fan-out và chọn người nhận

#### 10.5.1. Phạm vi người nhận

**`fanout_upper_bound` là giới hạn ID, không phải snapshot.** `users.id` lấy từ sequence; sequence cấp số khi `INSERT` chạy, không theo thứ tự commit. Một transaction đăng ký có thể nhận `id = 100`, chưa commit, trong khi transaction khác nhận `id = 101` và commit trước. Transaction publish (chạy ở `READ COMMITTED`) đọc `max(id) = 101`, không thấy user 100. Khi user 100 commit sau đó, nó vẫn có `id <= fanout_upper_bound`. Vì vậy cần phân biệt bốn tập:

| Tập | Định nghĩa | Thiết kế dùng để làm gì |
|---|---|---|
| S1. Đã commit trước publish | User mà câu `SELECT max(id)` trong transaction publish nhìn thấy | Không dùng trực tiếp; không được lưu |
| S2. Trong giới hạn ID | User có `id <= fanout_upper_bound` | **Phạm vi duyệt** của fan-out. S1 ⊆ S2; S2 có thể thêm user commit sau publish nhưng có ID nhỏ hơn bound |
| S3. Đủ điều kiện lúc fan-out | Phần tử của S2 mà tại thời điểm lô chứa nó được chọn: `active`, đã xác minh, preference bật | Tập được **tạo bản ghi** `email_notifications` |
| S4. Vẫn đủ điều kiện trước khi gửi | Phần tử của S3 mà lúc worker recheck vẫn thỏa điều kiện | Tập thực sự được **gửi**; phần còn lại là `skipped` |

Hành vi theo phương án A (bounded keyset, chọn cho MVP):

| Câu hỏi | Quy tắc (A16, chờ Product xác nhận ở Q28, Q29) |
|---|---|
| Ai thuộc phạm vi duyệt? | S2. User có `id > fanout_upper_bound` (mọi user tạo sau khi transaction publish đọc bound, cộng với một số user tạo đồng thời) không thuộc phạm vi, nên tập cần duyệt hữu hạn và có điểm kết thúc |
| User có ID nhỏ hơn bound nhưng commit sau publish | Được xét nếu đã commit **trước khi** lô chứa ID đó được chọn; nếu lô đó đã qua thì không nhận. Kết quả phụ thuộc thời điểm, và điều này được chấp nhận |
| Điều kiện nhận đánh giá lúc nào? | Lúc lô chứa user đó được chọn (S3) |
| Bật preference sau khi lô của mình đã qua | Không nhận email của lần publish này |
| Tắt preference sau khi đã có bản ghi `pending` | Worker recheck và đánh dấu `skipped` (`opted_out`), không gửi |
| Bị khóa hoặc đổi trạng thái sau khi có bản ghi | `skipped` (`user_inactive`) |
| Event bị hủy giữa chừng | Fan-out dừng ở lô kế tiếp và đánh dấu outbox `processed`; bản ghi đã tạo bị `skipped` (`event_not_published`) khi gửi |

**Phương án B (snapshot chính xác), không chọn cho MVP.** Nếu Product yêu cầu "đúng những người đủ điều kiện và đã commit tại thời điểm publish":

- Cách duy nhất dựa hoàn toàn trên ngữ nghĩa PostgreSQL là chọn người nhận **trong một câu lệnh của chính transaction publish**: `INSERT INTO email_notifications ... SELECT ...` chạy sau `UPDATE events`. Dưới `READ COMMITTED`, câu lệnh đó thấy đúng các transaction đã commit trước khi nó bắt đầu, nên tập được ghi là một snapshot có định nghĩa rõ.
- Chi phí: request publish ghi O(N) dòng; transaction và khóa dòng `events` kéo dài theo N (đăng ký vào event đó bị chặn trong lúc chờ); WAL lớn; vượt `statement_timeout` thì publish thất bại. Fan-out theo lô và checkpoint không còn cần cho việc chọn người nhận, chỉ còn cho việc enqueue.
- Không dùng `created_at <= published_at` hay so sánh `id` với `max(id)`: cả hai đều không phản ánh thứ tự commit. Không dùng `pg_current_snapshot()` + `xmin`: `xmin` đổi khi dòng bị cập nhật và bị freeze theo thời gian.
- Kể cả với B, S4 vẫn khác S3 vì recheck trước khi gửi là yêu cầu bắt buộc (không gửi cho người đã opt-out).
#### 10.5.2. Thuật toán

Keyset pagination trên `notification_preferences.user_id` (bằng `users.id`), theo thứ tự tăng dần, cursor bền vững ở `outbox_events.fanout_cursor`. Cursor lấy từ tập **được chọn**, không từ tập được insert.

```sql
BEGIN;
SET LOCAL lock_timeout = '3s';
SET LOCAL statement_timeout = '60s';

-- 1. Gia hạn lease, đọc checkpoint (10.4.4 (b)). 0 dòng -> ROLLBACK, LeaseLost.

-- 2. SELECT status FROM events WHERE id = $event_id;
--    khác 'published' -> COMMIT, trả Done (outbox sẽ được đánh dấu processed).

-- 3. Chọn lô, insert, trả số liệu của lô đã CHỌN
WITH batch AS (
    SELECT p.user_id, u.email
      FROM notification_preferences p
      JOIN users u ON u.id = p.user_id
     WHERE p.notification_type = 'event_published'
       AND p.email_enabled
       AND u.status = 'active'
       AND u.email_verified_at IS NOT NULL
       AND p.user_id >  $cursor          -- fanout_cursor đọc ở bước 1
       AND p.user_id <= $upper_bound     -- fanout_upper_bound đọc ở bước 1
     ORDER BY p.user_id ASC
     LIMIT $batch_size
),
ins AS (
    INSERT INTO email_notifications
           (pid, notification_type, user_id, event_id, outbox_event_id,
            recipient_email, dedupe_key, status, available_at, queued_at)
    SELECT gen_random_uuid(), 'event_published', b.user_id, $event_id, $outbox_id,
           b.email, 'event_published:' || $event_id::text || ':' || b.user_id::text,
           'pending', now(), now()
      FROM batch b
    ON CONFLICT (dedupe_key) DO NOTHING
    RETURNING id
)
SELECT (SELECT count(*)     FROM batch) AS selected_count,
       (SELECT max(user_id) FROM batch) AS batch_last_user_id,
       (SELECT coalesce(array_agg(id), '{}') FROM ins) AS inserted_ids;

-- 4. selected_count = 0 -> COMMIT, trả Done.
--    Ngược lại: checkpoint (10.4.4 (c)) với batch_last_user_id và cardinality(inserted_ids).
COMMIT;

-- 5. Sau commit: perform_all_later(SendEmailNotificationWorker, inserted_ids). Lỗi chỉ log.
```

```text
fan_out_event_published(outbox_id, token):
    loop:
        tx = begin(); set lock_timeout, statement_timeout
        st = renew_lease(tx, outbox_id, token)            -- None -> rollback; return LeaseLost
        if event_status(tx, st.aggregate_id) != 'published':
            commit; return Done
        r = select_and_insert(tx, st.fanout_cursor, st.fanout_upper_bound)
        if r.selected_count == 0:
            commit; return Done
        checkpoint(tx, outbox_id, token, r.batch_last_user_id, len(r.inserted_ids))
        commit
        try perform_all_later(r.inserted_ids) else log warn   -- bản ghi đã có queued_at = now()
    on DbErr: rollback; return Transient(err)
```

Cả CTE `ins` và `batch` dùng chung snapshot của một câu lệnh, nên tập được insert là tập con của tập được chọn.

#### 10.5.3. Vì sao đúng

| Tính chất | Lập luận |
|---|---|
| Cursor luôn tiến | Mọi `user_id` trong `batch` đều `> $cursor`, nên khi lô không rỗng, `batch_last_user_id > $cursor`. Cursor được tính từ `batch` (đã chọn), không phụ thuộc bao nhiêu dòng được insert. Lô mà toàn bộ bản ghi đã tồn tại vẫn làm cursor tiến. |
| Kết thúc | `user_id` là số nguyên duy nhất, bị chặn bởi `fanout_upper_bound` cố định; cursor tăng ngặt sau mỗi lô không rỗng. Số lô tối đa là `ceil(E / batch_size) + 1`, với `E` là số user đủ điều kiện trong phạm vi. User mới đăng ký có `id` lớn hơn bound nên không kéo dài quá trình. |
| Không tạo trùng | `uq_email_notifications_dedupe_key` + `ON CONFLICT DO NOTHING`, kể cả khi hai worker (một cũ, một mới) cùng chạy một lô. |
| Không bỏ sót | Các khoảng `(cursor_k, cursor_{k+1}]` liên tiếp phủ kín `(0, upper_bound]`. Checkpoint commit **nguyên tử** với các insert của lô: nếu worker chết trước commit, cả lô rollback và được làm lại từ checkpoint cũ; nếu chết sau commit, checkpoint mới chỉ trỏ qua những user đã có bản ghi. User đủ điều kiện trong một khoảng luôn được chọn vì `LIMIT` cắt theo thứ tự tăng dần và cursor chỉ tiến tới `max` của tập đã chọn. |
| Không phụ thuộc lần chạy trước | Đầu vào của mỗi lô chỉ là `(fanout_cursor, fanout_upper_bound)` đọc từ DB dưới lease hợp lệ, và trạng thái hiện tại của `users`/`notification_preferences`. |
| Stale worker | Mọi lô bắt đầu bằng câu gia hạn có điều kiện `lease_token`, câu này khóa dòng outbox tới khi lô commit. Worker mất lease bị chặn ở câu này; worker đang giữ khóa thì commit xong mới tới lượt worker khác claim, và lúc đó lease vừa được gia hạn nên claim thất bại. Hai worker không bao giờ cùng ghi checkpoint. |
| Bản ghi đã tạo nhưng chưa enqueue | Có `queued_at = now()`; `email_notification_sweep` enqueue sau `requeue_after_seconds`. |

#### 10.5.4. Có cần checkpoint bền vững?

Không có checkpoint, chạy lại từ `cursor = 0` vẫn **đúng** (nhờ `dedupe_key`), nhưng mỗi lần thử lại phải quét lại toàn bộ phạm vi; với số người nhận lớn và lỗi lặp lại, chi phí là `O(N × attempts)` và không quan sát được tiến độ. Checkpoint chỉ tốn hai cột (`fanout_cursor`, `fanout_upper_bound`) và một câu `UPDATE` mỗi lô, cùng transaction. **Quyết định: dùng checkpoint bền vững.**

- Keyset pagination và lý do chọn phương án A không đổi so với v1.2. **Đích v1.3:** bước chọn người nhận chỉ đọc `notification_preferences` và `users` (các tập S1 đến S4 ở 10.5.1); nó **không** đọc `event_participations`, `speaker_submissions` hay `events.approved_speaker_count`. Hệ quả: số Speaker đã duyệt, số đơn đang chờ hay số người đã đăng ký không ảnh hưởng tập người nhận, và event publish khi chưa có Speaker nào đi qua đúng cùng đường mã.
- Không có người nhận đặc biệt. Admin tạo event, Speaker của event khác và cả người đã nộp đơn trình bày cho chính event này (đơn chỉ nộp được sau publish, nên với fan-out đang chạy đây là trường hợp có thể xảy ra) nhận email như mọi người dùng đã đồng ý và đủ điều kiện. Điều này thay câu trả lời của Q14 ở v1.2 (Speaker phụ trách và người tạo event nhận như mọi người), vì event không còn "Speaker phụ trách" (18.2, Q14 sửa đổi).
- `gen_random_uuid()` có sẵn từ PostgreSQL 13.
- Index phục vụ bước chọn: `ix_notification_preferences_recipients (notification_type, user_id) WHERE email_enabled` cho phép quét theo thứ tự `user_id`; join `users` theo PK.

### 10.6. Email templating

- Thư mục `src/mailers/event_notifications/event_published/` gồm `subject.t`, `html.t`, `text.t` [Loco: bắt buộc đủ 3 file]. Layout chung trong `src/mailers/shared/`. `Template::new_with_shared` không gọi được từ ứng dụng (`pub(crate)` trong `loco-rs` 1.3.1, mục 0.4), nên app tự render bằng `tera` 2.x (đã làm cho `AuthEmailWorker` trong `src/mailers/auth.rs`).
- Locals (**Đích v1.3**): `recipient_name`, `event.title`, `event.starts_at_local` (định dạng sẵn theo `event.timezone` trong Rust), `event.location_label` (nhãn hình thức tổ chức dựng sẵn trong Rust từ `event.location_type`), `event.venue_name`, `event_url = ${FRONTEND_URL}/events/<pid>`, `preferences_url = ${FRONTEND_URL}/settings/notifications`, `unsubscribe_url = ${FRONTEND_URL}/unsubscribe?token=<token>`. Không còn local `speaker.name`. `FRONTEND_URL` bằng origin công khai của ứng dụng (cùng origin với API, mục 14), nên các đường dẫn trên là route của SPA.
- **Không** đưa `online_url` vào email thông báo (chỉ người xem được theo `can_view_online_url`, 7.10: Admin, người đã đăng ký tham dự, Speaker đã duyệt của event).
- **Không** đưa vào email thông báo bất kỳ thông tin nào về đơn trình bày hay Speaker: không tên Speaker, không chủ đề, không số đơn, kể cả của Speaker đã duyệt. Lý do: (1) khi publish, event thường chưa có Speaker nào được duyệt (đơn chỉ nộp được sau publish); (2) bước render đọc dữ liệu hiện tại tại thời điểm gửi, nên nếu có phần Speaker thì nội dung email của cùng một đợt thông báo sẽ khác nhau theo thời điểm gửi; (3) tránh lộ đơn `pending` hoặc `rejected` qua một kênh không kiểm soát được. Danh sách Speaker và chủ đề đã duyệt chỉ có ở chương trình công khai (API-16), và email trỏ tới đó qua `event_url`.

**Hiện trạng v1.2, Đích v1.3 và Chuyển đổi cho template:**

| Hạng mục | Hiện trạng v1.2 | Đích v1.3 | Chuyển đổi |
|---|---|---|---|
| `html.t`, `text.t` | In dòng "Diễn giả: {{ speaker.name }}" khi `speaker.name` có giá trị (`src/mailers/event_notifications/event_published/{html,text}.t`) | Không có dòng Speaker; chỉ tiêu đề, thời gian, hình thức, địa điểm, link event, link tùy chọn và link hủy nhận | M2: xóa khối `{% if speaker.name %}` trong cả hai file |
| Truy vấn render (`recheck_and_render`, `src/services/email_notifications.rs`) | `LEFT JOIN users sp ON sp.id = e.speaker_id` và cột `speaker_name` | Không có join `users` thứ hai, không có cột Speaker | M2: xóa join và cột, trong cùng release đóng băng `events.speaker_id` (16.4) |
| `EventPublishedMail` (`src/mailers/event_notifications.rs`) | Có trường `speaker_name: Option<&str>` và local `speaker` | Không có trường và local này | M2: xóa trường; unit test hiện dùng `speaker_name: Some("Minh")` được viết lại (TC-NOTI-01) |
| `subject.t` | "Sự kiện mới: {{ event.title }}" | Không đổi | Không |
| Trong M1 | Không đổi so với v1.2 | Không áp dụng | `events.speaker_id` còn được dùng nên template giữ nguyên tới M2 |
- Escaping: Loco dựng Tera bằng `Tera::default()`, và tên file mẫu là `html.t`. Autoescape của Tera dựa trên phần mở rộng tên file, nên **không áp dụng** cho `html.t`. **Đã xác minh (V5, Phase 1):** test `mailers::auth::tests::user_supplied_name_is_escaped_in_html_only` render tên `<script>`. Mọi giá trị do người dùng nhập trong `html.t` phải dùng filter `| escape_html` tường minh (filter của Tera 2.x). Quy tắc này áp dụng cho `event.title`, `event.venue_name` và, nếu 10.13.1 được duyệt, cho `topic_title`.
- Unsubscribe token: `base64url(user_pid ":" notification_type) "." base64url(HMAC-SHA256(UNSUBSCRIBE_TOKEN_SECRET, payload))`. Không hết hạn (link hủy nhận phải dùng được lâu dài); vô hiệu hóa hàng loạt bằng cách xoay secret.
- `Message-ID: <en-<email_notification_pid>@<MAIL_DOMAIN>>` qua `EmailHeaders.message_id` [Loco], giữ nguyên qua mọi lần thử.
- Header `List-Unsubscribe` không đặt được qua `EmailHeaders` của Loco (F8). Nếu cần cho yêu cầu bulk sender của nhà cung cấp hộp thư, phải gửi qua `lettre` trực tiếp (Q15).

### 10.7. SMTP / Amazon SES

Loco mailer chỉ có SMTP (F6). Amazon SES được dùng qua **SES SMTP interface**, không cần SDK.

| Môi trường | `mailer` config |
|---|---|
| Local | Mailpit/MailHog: `host: localhost`, `port: 1025`, `tls: none` |
| Test | `stub: true` (không gửi, ghi nhận để assert) |
| Production SES | `host: email-smtp.<region>.amazonaws.com`, `port: 587`, `tls: starttls` (hoặc `465` + `tls: implicit`), `auth.user`/`auth.password` là **SMTP credentials** của SES (sinh từ IAM, khác access key) |
| Production SMTP khác | Theo tài liệu provider; `tls` bắt buộc khác `none` |

SES hỗ trợ STARTTLS trên cổng 25, 587, 2587 và TLS Wrapper trên 465, 2465 ([AWS: Connecting to an Amazon SES SMTP endpoint](https://docs.aws.amazon.com/ses/latest/dg/smtp-connect.html)). Không dùng cổng 25 vì thường bị chặn outbound trên cloud.

Việc cần làm phía SES (ngoài code): xác minh domain gửi, cấu hình SPF, DKIM, DMARC, ra khỏi sandbox, bật account-level suppression list. Bounce/complaint qua SNS là phạm vi sau MVP (Q16).

### 10.8. Phân loại lỗi, idempotency và ngữ nghĩa chuyển phát

**Phân loại lỗi khi gửi** (dùng chung cho `SendEmailNotificationWorker` và `AuthEmailWorker`)

| Lỗi | Nhận diện | Loại | `SendEmailNotificationWorker` | `AuthEmailWorker` |
|---|---|---|---|---|
| SMTP 4xx (tạm thời, kể cả throttling của SES) | `loco_rs::Error::Smtp(e)` với `e.is_transient()` | Tạm thời | 10.4.5 (e), `smtp_transient`, trả `Ok` | Trả `Err` (Loco retry) |
| SMTP 5xx (mailbox không tồn tại, bị từ chối) | `e.is_permanent()` | Vĩnh viễn | 10.4.5 (f), `smtp_permanent` | Log `warn`, trả `Ok` |
| Không kết nối được, TLS lỗi, mất kết nối | `Error::Smtp` loại connection/TLS | Tạm thời | (e), `smtp_transient` | `Err` |
| Hết `send_timeout` (mặc định 30 s) | `tokio::time::timeout` | Tạm thời, **kết quả không xác định** (provider có thể đã nhận) | 10.4.5 (e) với `outcome_unknown = true`, `timeout`, giữ `send_started_at` | `Err` |
| Địa chỉ không parse được | `Error::ParseAddress` | Vĩnh viễn | (f), `invalid_address` | Log `warn`, `Ok` |
| Lỗi dựng message, render template | `Error::EmailSender`, `Error::Tera` | Vĩnh viễn (lỗi code/dữ liệu) | (f), `render_error`, log `error` | Log `error`, `Ok` |
| DB lỗi khi claim hoặc kiểm tra lại | `DbErr` | Tạm thời | Trả `Err` nếu chưa claim (job Loco `failed`, sweep enqueue lại); nếu đã claim thì dòng giữ lease, hết hạn rồi được claim lại | `Err` |
| Hết lượt | `attempts >= email_max_attempts` khi ghi (e) | Dừng | `failed` | Loco đánh dấu `failed` sau `max_retries` |
| Không lấy được hạn mức gửi trong `rate_limit_max_wait_seconds` | Bộ giới hạn trong process | Hoãn, không phải lỗi | (a0), không claim, không tính lượt | Không áp dụng (email xác thực không qua bộ giới hạn này, 10.11) |
| Mất lease trước SMTP | Revalidate (b) trả 0 dòng | Dừng | Không gửi, log `email_lease_lost_before_send` | Không áp dụng |

**[Verify]** tên phương thức `is_transient` / `is_permanent` trên `lettre::transport::smtp::Error` 0.11 và cách Loco bọc lỗi SMTP (`Error::Smtp`). Nếu khác, phân loại theo mã phản hồi SMTP.

**Idempotency theo tầng**

| Tầng | Cơ chế | Chặn được |
|---|---|---|
| Outbox | `uq_outbox_events_dedupe_key` | Publish lặp tạo nhiều yêu cầu |
| Bản ghi người nhận | `uq_email_notifications_dedupe_key` | Fan-out chạy lại tạo nhiều email cho một người |
| Queue | `perform_later_unique` | Nhiều job **đang chờ** cho cùng một dòng |
| Worker | Claim có điều kiện + `lease_token` (fencing) cho mọi câu ghi | Hai worker cùng nắm quyền xử lý hợp lệ một dòng; worker cũ ghi đè kết quả của worker mới; job chạy lại sau khi đã `sent` |

**Không có exactly-once.** Các khe có thể gửi trùng một email, theo thứ tự khả năng:

1. **SMTP đã chấp nhận nhưng không ghi được `sent`**: process chết, hoặc DB lỗi suốt `email_persist_margin_seconds`. Dòng ở `sending` với `send_started_at` khác NULL tới khi cửa sổ lease (60 s sau revalidate) hết hạn; sweep enqueue, worker claim lại, thấy `send_started_at` và log `email_outcome_unknown_resend`, rồi gửi lại. Nếu hết lượt, sweep đánh dấu `failed` với `last_error_code = outcome_unknown`.
2. **SMTP timeout**: provider có thể đã nhận email; dòng về `pending` với `last_error_code = timeout` và giữ `send_started_at`, lần thử sau có thể là bản sao.
3. **Worker bị treo** (VM pause, `SIGSTOP`) giữa revalidate và SMTP lâu hơn cửa sổ lease: worker khác có thể claim và gửi, rồi worker cũ tỉnh dậy và gửi tiếp, vì kiểm tra lease đã qua. Câu ghi của worker cũ gặp 0 dòng (`email_lease_lost_after_send`). Không loại trừ được khe này nếu không có cơ chế huỷ ở phía provider.

Những gì thiết kế loại trừ: gửi khi đã **biết** mất lease (revalidate trước SMTP), tiêu lease khi chờ hạn mức (chờ trước claim), hai worker cùng ghi kết quả (fencing token), và claim lại trong lúc một lần gửi bình thường đang chạy (cửa sổ lease > `send_timeout`). `Message-ID` cố định giúp truy vết bản sao. Ngữ nghĩa thực tế là **at-least-once có chống trùng ở mức nỗ lực**; `send_started_at` cho phép đếm các trường hợp có thể trùng (10.10).

**Hiện trạng v1.2 = Đích v1.3:** phân loại lỗi, idempotency theo tầng, các khe gửi trùng và `Message-ID` cố định không đổi. Nếu email quyết định đơn trình bày (10.13.1) được duyệt, nó dùng nguyên các quy tắc này và chấp nhận cùng rủi ro gửi trùng.
**Vòng đời `email_notifications.status`**

```mermaid
stateDiagram-v2
    [*] --> pending: fan-out tạo bản ghi (queued_at = now)
    pending --> pending: hoãn do rate limiter (available_at lùi, attempts giữ nguyên)
    pending --> sending: claim (available_at đã tới, còn lượt), cấp lease_token
    sending --> sending: revalidate trước SMTP (gia hạn lease, đặt send_started_at)
    sending --> sent: SMTP 250 (ghi có fencing)
    sending --> pending: lỗi tạm thời, còn lượt (available_at = now + backoff)
    sending --> failed: lỗi vĩnh viễn hoặc hết lượt
    sending --> skipped: không còn đủ điều kiện
    sending --> sending: lease hết hạn, claim lại (token mới, attempts + 1)
    sending --> failed: sweep thấy lease hết hạn và hết lượt
    failed --> pending: admin retry (attempts = 0)
    sent --> [*]
    skipped --> [*]
```

### 10.9. Xử lý job thất bại

| Tình huống | Cơ chế phục hồi |
|---|---|
| Enqueue sau commit (publish, fan-out, admin retry) lỗi | Sweep enqueue lại: outbox trong chu kỳ kế tiếp (`queued_at` NULL), email sau `requeue_after_seconds` (`queued_at` đã đặt) |
| Job chạy trước `available_at` (job trùng, reaper requeue) | Claim không khớp điều kiện thời gian → no-op `Ok`; dòng giữ nguyên |
| Worker chết sau khi claim | Dòng giữ lease tới `lease_expires_at`; sweep enqueue; claim lại tăng `attempts`. Job Loco cũ được reaper dọn, khi chạy lại thì no-op |
| Worker chết sau khi SMTP chấp nhận, trước khi ghi `sent` | Như trên; lần claim sau thấy `send_started_at` → log `email_outcome_unknown_resend`, có thể gửi trùng (10.8) |
| Không lấy được hạn mức gửi | Dòng được hoãn (a0) với `queued_at` NULL; sweep enqueue lại khi `available_at` tới. Không tốn lượt |
| Worker phát hiện mất lease trước SMTP | Không gửi; worker giữ lease mới chịu trách nhiệm |
| Worker chết sau khi ghi lỗi tạm thời (dòng đã `pending`, `queued_at` NULL) | Sweep enqueue khi `available_at` tới. Worker không có bước "tự enqueue lại" nên không có gì để mất |
| Worker không ghi được kết quả vào DB | Trả `Err`; job Loco `failed` (không retry); dòng giữ lease → như trên |
| Job Loco `failed` trong khi dòng app vẫn cần xử lý | Không còn liên quan: sweep chỉ nhìn bảng app |
| Worker cũ chạy tiếp sau khi mất lease | Mọi câu ghi có `lease_token` → 0 dòng → log `lease_lost`, dừng; không ghi đè |
| Hết lượt | `failed`; không retry tự động. Email: admin retry (API-48; v1.2: #45). Outbox: runbook (Q13) |
| `AuthEmailWorker` thất bại sau 4 lần chạy | Job `failed` trong `pg_loco_queue`. Người dùng bấm "gửi lại" (tạo thế hệ mới); operator xem bằng `cargo loco jobs dump --status failed`, có thể `cargo loco jobs retry --id <id>` [Loco]: job chạy lại chỉ gửi nếu thế hệ của nó vẫn hiện hành và yêu cầu chưa quá `auth_request_max_age` |
| Job `AuthEmailWorker` lỗi thời (thế hệ cũ, kể cả do reaper hoặc retry đưa lại) | Khóa user, thấy thế hệ lệch, kết thúc `Ok` không phát hành token |
| **Đích v1.3:** `submission_file_cleanup` chết giữa chừng hoặc storage lỗi | Mọi bước idempotent và tách khỏi transaction: dòng chỉ được đặt `object_deleted_at` sau khi `storage.delete` thành công (object không tồn tại cũng tính là thành công). Lần chạy kế tiếp (10 phút) xử lý lại phần còn dở; storage lỗi kéo dài chỉ làm tệp bị giữ lâu hơn, không làm mất dữ liệu và không mở lại quyền tải (tệp không `active` không bao giờ tải được, 4.5). Cảnh báo ở 10.10 |
| **Đích v1.3:** hai lần chạy `submission_file_cleanup` chồng nhau (scheduler chạy lại khi lần trước chưa xong) | `FOR UPDATE SKIP LOCKED` làm mỗi dòng chỉ thuộc một lần chạy; xóa object lặp lại là no-op |

### 10.10. Logging và monitoring

Mỗi lần worker chạy ghi log `info` có cấu trúc: `worker`, `job_id` (nếu lấy được), `email_notification_id` hoặc `outbox_event_id`, `event_id`, `attempt`, `outcome` (`sent`, `retry`, `failed`, `skipped`, `noop`), `duration_ms`, `error_code`. Không log nội dung email, token unsubscribe, credential SMTP. Địa chỉ email được che (`l***@example.com`).

Chỉ số cần theo dõi (truy vấn định kỳ hoặc qua endpoint admin):

| Chỉ số | Truy vấn | Ngưỡng cảnh báo [Target] |
|---|---|---|
| Outbox `pending` lâu nhất | `max(now() - created_at)` với `status IN ('pending','processing')` | > 10 phút |
| Email `failed` trong 1 giờ | `count(*) WHERE status = 'failed' AND failed_at > now() - interval '1 hour'` | > 5% số đã gửi trong cùng khoảng |
| Email `pending` lâu | `count(*) WHERE status = 'pending' AND created_at < now() - interval '1 hour'` | > 0 kéo dài |
| Job queue tồn đọng | `count(*) FROM pg_loco_queue WHERE status = 'queued' AND run_at < now() - interval '5 minutes'` | > 0 kéo dài |
| Job queue `failed` | `count(*) FROM pg_loco_queue WHERE status = 'failed'` | tăng bất thường (với outbox/email thông báo, job `failed` chỉ xuất hiện khi worker không ghi được DB) |
| Lease hết hạn chưa được nhận lại | `count(*) FROM outbox_events WHERE status = 'processing' AND lease_expires_at < now() - interval '5 minutes'` (tương tự cho `email_notifications` với `sending`) | > 0 kéo dài: scheduler không chạy |
| Mất lease | Số log `outbox_lease_lost`, `email_lease_lost_before_send`, `email_lease_lost_after_send` | > 0: lease quá ngắn hoặc worker bị treo |
| Có thể gửi trùng | Số log `email_outcome_unknown_resend`; `count(*) FROM email_notifications WHERE last_error_code IN ('timeout', 'outcome_unknown')` | Tăng bất thường: SMTP chậm hoặc worker restart |
| Hoãn do rate limiter | Số log `outcome = deferred` mỗi phút | Kéo dài: quota thấp so với tải, cân nhắc chỉnh `max_sends_per_second` |
| Job email xác thực lỗi thời | Số log `AuthEmailWorker outcome = stale_or_ineligible` | Chỉ để quan sát; tăng vọt có thể là enqueue lặp |
| Tiến độ fan-out | `fanout_cursor`, `fanout_upper_bound`, `recipients_created` của outbox `processing` | Không đổi trong 10 phút |
| **Đích v1.3:** tệp `pending` quá hạn chưa được `expired` | `count(*) FROM speaker_submission_files WHERE status = 'pending' AND upload_expires_at + interval '1 hour' < now() - interval '15 minutes'` (1 giờ = `pending_upload_grace_seconds` mặc định) | > 0 kéo dài: `submission_file_cleanup` không chạy |
| **Đích v1.3:** object chưa được xóa khỏi storage | `count(*) FROM speaker_submission_files WHERE status IN ('superseded','rejected','expired','deleted') AND object_deleted_at IS NULL AND ended_at < now() - interval '1 hour'` | > 0 kéo dài: storage lỗi hoặc task không chạy; tệp vẫn không tải được nhưng bị giữ quá retention |
| **Đích v1.3:** kết quả mỗi lần chạy `submission_file_cleanup` | Log `info` có cấu trúc: `task`, `expired_count`, `retention_deleted_count`, `objects_deleted_count`, `storage_errors`, `storage_probe` (`ok`, `failed`, `unavailable`), `duration_ms`. Chỉ log `file_pid`, không log `object_key`, tên tệp gốc hay nội dung | `storage_errors > 0` lặp lại nhiều lần chạy liên tiếp |
| **Đích v1.3:** lỗi quyền của khóa storage | Số log `storage_probe_failed`; số log `storage_permission_denied` (4.5.9) | `storage_probe_failed` > 0: cảnh báo ngay cho người vận hành (cấu hình IAM sai, không tự hết). `storage_permission_denied` > 0 khi `missing_object_reported_as_not_found = true`: cảnh báo ngay; khi `false`: chỉ quan sát, dựa vào probe |
| **Đích v1.3:** thiếu metadata của object | Số log `storage_metadata_missing` (4.5.9) | > 0: cảnh báo cho người vận hành (driver hoặc storage không trả kích thước, upload không complete được) |

### 10.11. Rate limiting gửi email

- Loco queue không có rate limit. Độ song song bị giới hạn bởi `queue.num_workers` của mỗi worker process [Loco] (mặc định 2).
- `SendEmailNotificationWorker` dùng một bộ giới hạn token-bucket trong process (`settings.notifications.max_sends_per_second`), chia sẻ giữa các job của process. Worker xin hạn mức **trước khi claim**, chờ tối đa `rate_limit_max_wait_seconds`; nếu không được thì hoãn dòng `rate_limit_defer_seconds` mà không claim và không tính lượt (10.4.5). Nhờ vậy thời gian chờ hạn mức không bao giờ tiêu vào lease.
- Với nhiều worker process, `max_sends_per_second` của mỗi process = phần quota provider dành cho email thông báo chia cho số process.
- `AuthEmailWorker` không qua bộ giới hạn này để email xác minh/reset không phải chờ sau fan-out. Lượng email xác thực nhỏ và bị chặn bởi cooldown 60 s mỗi tài khoản cộng rate limit theo IP ở edge; quota provider phải chừa phần dư cho nó (đặt `max_sends_per_second` thấp hơn quota tổng).
- Khi provider trả lỗi throttling (SMTP 4xx), worker ghi lỗi tạm thời và dòng được thử lại theo backoff của 10.4.7.
- Đặt quota SES thực tế vào config sau khi ra khỏi sandbox (Q16).
### 10.12. Phân biệt các mốc trạng thái

| Mốc | Nguồn sự thật | Ý nghĩa | **Không** có nghĩa là |
|---|---|---|---|
| Event đã xuất bản | `events.status = published`, `published_at` | Người dùng thấy và đăng ký được | Đã có job hay email |
| Yêu cầu thông báo đã ghi | `outbox_events` (`pending`) | Sẽ được xử lý khi worker và scheduler hoạt động, trong giới hạn `outbox_max_attempts` (outbox bền vững) | Đã có job trong queue |
| Job đã vào queue | Dòng trong `pg_loco_queue` | Worker sẽ chạy khi tới lượt | Đã xác định người nhận |
| Bản ghi người nhận đã tạo | `email_notifications` (`pending`) | Một email cho một người sẽ được thử gửi | Email đã rời hệ thống |
| Provider đã chấp nhận | `email_notifications.status = sent`, `sent_at` | SMTP server trả 250 | Email tới hộp thư (có thể bounce, vào spam) |
| Đã chuyển phát | **Không theo dõi trong MVP** | Cần SES event publishing (delivery, bounce, complaint) qua SNS | — |
| Đơn trình bày đã duyệt (**Đích v1.3**) | `event_participations.status = approved` của bản ghi `speaker` | Chủ đề và Speaker xuất hiện trong chương trình công khai (API-16) | Người nộp đã nhận email. Lõi không gửi email này; chỉ khi 10.13.1 được duyệt mới có `email_notifications` loại `speaker_submission_reviewed` |

### 10.13. Điểm mở rộng

Email xác nhận đăng ký, nhắc lịch, thông báo thay đổi/hủy dùng chung khung:

1. Thêm giá trị vào CHECK của `outbox_events.event_type`, `notification_preferences.notification_type`, `email_notifications.notification_type`.
2. Service ghi outbox trong transaction tương ứng (ví dụ `events::cancel` ghi `event.cancelled`).
3. Thêm nhánh trong `OutboxDispatchWorker` và hàm fan-out tương ứng trong `services::notifications`.
4. Nhắc lịch: task scheduler tạo outbox `event.reminder` cho event bắt đầu trong N giờ, `dedupe_key` theo event và mốc nhắc.

Email giao dịch (xác nhận đăng ký tham dự) là loại không cần opt-in; quyết định này cần Product xác nhận (Q14, sửa đổi ở v1.3: Q14 chỉ còn nói về email xác nhận đăng ký; câu hỏi "Speaker phụ trách có nhận thông báo event của mình" không còn đối tượng, 18.2).

Phân biệt hai nhóm thông báo, để không trộn quy tắc đồng ý:

| Nhóm | Ví dụ | Căn cứ gửi | Lọc theo `notification_preferences` | Có link hủy nhận |
|---|---|---|---|---|
| Thông báo quảng bá, gửi hàng loạt | `event_published` (đã hiện thực ở v1.2) | Người dùng đã opt-in tường minh (A4, Q27) | Có, ở fan-out và ở recheck | Có (10.6) |
| Thông báo giao dịch, gửi một người | Kết quả đơn trình bày (10.13.1, tùy chọn); xác nhận đăng ký (sau MVP) | Hành động của chính người nhận | Không có bản ghi preference cho loại này | Không (không phải thư quảng bá) |

#### 10.13.1. Email quyết định đơn trình bày (tùy chọn, Q36)

**Phạm vi.** Mục này là **thiết kế tùy chọn**, không thuộc lõi M1 đến M5 và chưa được hiện thực. Lõi của v1.3 chỉ cho người nộp đơn thấy trạng thái và `review_note` trong "Đơn của tôi" (API-22, API-23). Mặc định đề xuất của Q36 là bổ sung email này như một thay đổi riêng, được Product duyệt riêng, sau M3 (khi `speaker_submissions` và luồng duyệt đã chạy). Không có email khi nộp đơn, khi rút đơn hay khi sửa đơn.

**Chọn phương án.** Hai cách bảo đảm không mất email quyết định:

| Phương án | Mô tả | Đánh giá |
|---|---|---|
| **A. Outbox + bản ghi `email_notifications` (chọn)** | Transaction duyệt ghi một dòng `outbox_events`; `OutboxDispatchWorker` có thêm một nhánh tạo đúng một bản ghi người nhận; gửi bằng `SendEmailNotificationWorker` hiện có | Dùng nguyên 10.3, 10.4, 10.8: lease, fencing, retry trong DB, sweep, admin retry (API-48), theo dõi bằng SQL. Chi phí: mở rộng hai CHECK và một nhánh dispatch |
| B. Enqueue trực tiếp sau commit | Một worker mới nhận `{submission_id}` | Cần worker và cách theo dõi trạng thái riêng; mất yêu cầu nếu process chết giữa commit và enqueue (10.3); trùng với lý do ADR-008 chọn outbox cho việc bỏ sót là lỗi nghiệp vụ |

**Thiết kế (phương án A).**

| Hạng mục | Quy tắc |
|---|---|
| Ghi outbox | Trong **cùng transaction** với quyết định duyệt hoặc từ chối (API-40, API-41), sau khi `event_participations` và `speaker_submissions` đã được cập nhật, theo thứ tự khóa 5.6 (`events` → `event_participations` → `speaker_submissions` → `users`). Việc `INSERT outbox_events` là thao tác lá, không khóa bảng nào khác ngoài chỉ mục unique của chính nó |
| `event_type`, `aggregate_type`, `aggregate_id` | `speaker_submission.reviewed`, `speaker_submission`, `speaker_submissions.id` |
| `dedupe_key` | `speaker_submission_reviewed:<submission_id>:<status>` với `<status>` là `approved` hoặc `rejected`. Lặp lại thao tác duyệt (idempotent, trả 200 không đổi dữ liệu) không tạo thêm dòng nhờ `ON CONFLICT (dedupe_key) DO NOTHING`. Duyệt rồi từ chối hay ngược lại không xảy ra (trạng thái cuối, `409 submission_not_pending`) |
| `payload` | Chỉ `{ "submission_pid": ..., "status": ... }`. Không có `review_note`, `notes_to_admin`, tiêu đề chủ đề, tên hay email |
| `fanout_upper_bound` | NULL. `ck_outbox_events_fanout_bound` chỉ bắt buộc cột này cho `event.published`, nên không cần đổi ràng buộc đó |
| Nhánh dispatch | `OutboxDispatchWorker` thêm nhánh `speaker_submission.reviewed → create_single_recipient`, dùng nguyên claim (a), gia hạn lease (b), hoàn tất (d) và các câu lỗi (e), (f) của 10.4.4. Không có keyset, không có checkpoint; `recipients_created` đặt bằng 0 hoặc 1 |
| Bản ghi người nhận | Một dòng `email_notifications`: `notification_type = 'speaker_submission_reviewed'`, `user_id` = người nộp đơn, `event_id` = event của đơn, `outbox_event_id`, `dedupe_key` = cùng chuỗi `speaker_submission_reviewed:<submission_id>:<status>`, `recipient_email` chụp từ `users.email` (địa chỉ gửi thực tế vẫn lấy từ `users.email` hiện tại lúc render, như 10.4.5) |
| Hạn mức, claim, revalidate, SMTP | Dùng chung `SendEmailNotificationWorker` và bộ giới hạn hạn mức; không có thay đổi |

Tham chiếu SQL cho nhánh dispatch (chạy trong transaction có bước 1 của 10.5.2, tức gia hạn lease có fencing; `$status` lấy từ `outbox_events.payload ->> 'status'`):

```sql
INSERT INTO email_notifications
       (pid, notification_type, user_id, event_id, outbox_event_id,
        recipient_email, dedupe_key, status, available_at, queued_at)
SELECT gen_random_uuid(), 'speaker_submission_reviewed', u.id, e.id, $outbox_id,
       u.email, 'speaker_submission_reviewed:' || s.id::text || ':' || $status,
       'pending', now(), now()
  FROM speaker_submissions s
  JOIN event_participations p ON p.id = s.participation_id
  JOIN events e ON e.id = p.event_id
  JOIN users u ON u.id = p.user_id
 WHERE s.id = $aggregate_id
   AND p.status = $status                 -- đã rút trước khi gửi: không tạo bản ghi
ON CONFLICT (dedupe_key) DO NOTHING
RETURNING id;
```

**Recheck khác với `event_published`.** Hàm `recheck` của 10.4.5 chọn nhánh theo `notification_type`. Với `speaker_submission_reviewed`: (1) event không còn `published` → `skipped`, `event_not_published`; (2) người nhận không còn `active` hoặc chưa xác minh → `skipped`, `user_inactive`; (3) **bỏ kiểm tra preference** (không có bản ghi preference cho loại này); thay bằng kiểm tra `event_participations.status` hiện tại còn bằng trạng thái đã thông báo, nếu không → `skipped`, `submission_status_changed` (tên mới, chỉ dùng cho phương án tùy chọn này; cột `skipped_reason` là `varchar(64)` không có CHECK). Thứ tự: event, tài khoản, trạng thái đơn.

**Nội dung.** Thư mục `src/mailers/event_notifications/speaker_submission_reviewed/{subject,html,text}.t`. Locals: `recipient_name`, `event.title`, `submission.topic_title` (qua `escape_html` trong `html.t`), `submission.status_label` ("đã được duyệt" hoặc "bị từ chối"), `submission_url = ${FRONTEND_URL}/me/speaker-submissions/<submission_pid>` (route SPA, 8.11), `preferences_url` không dùng. Email **không** chứa `review_note` (phản hồi chỉ đọc trong ứng dụng sau khi đăng nhập), `notes_to_admin`, `online_url`, hay thông tin Speaker khác; không có link hủy nhận và không có header `List-Unsubscribe` (không phải thư quảng bá, 10.13).

**Migration kèm theo** (một migration chỉ tiến, riêng, không nằm trong M1 đến M5): mở rộng `ck_outbox_events_type` và `ck_email_notifications_type` để thêm giá trị mới, theo kiểu `ADD CONSTRAINT ... CHECK (...) NOT VALID` rồi `VALIDATE CONSTRAINT` để không giữ khóa dài trên bảng lớn. Không đổi `ck_notification_preferences_type`. Trình tự triển khai an toàn: (1) phát hành mã có nhánh dispatch nhưng chưa ghi outbox loại mới (worker cũ gặp `event_type` lạ sẽ đánh dấu `failed` với `unknown_event_type`, 10.4.4 (f)); (2) chạy migration; (3) bật việc ghi outbox trong service duyệt. Rollback: tắt việc ghi outbox; các dòng đã tạo vẫn được xử lý bình thường hoặc admin retry.

**Test cho phương án này** (chỉ khi được duyệt): TC-NOTI-05 (duyệt và từ chối tạo đúng một outbox và một email, bất kể preference), TC-NOTI-06 (duyệt lặp lại không tạo thêm), TC-NOTI-07 (đơn rút trước khi gửi → `skipped`, `submission_status_changed`), TC-NOTI-08 (payload và email không chứa `review_note`). Chi tiết ở 15.3.

### 10.14. Tác động của v1.3 lên thông báo và tác vụ nền

Bảng tóm tắt dùng cho review và cho kế hoạch chuyển đổi (16.3, 16.4).

| Thành phần | Hiện trạng v1.2 | Đích v1.3 | Chuyển đổi |
|---|---|---|---|
| `outbox_events`, `email_notifications`, `notification_preferences` (schema) | `m20261230_000001_notifications`, 3 bảng như 6.8 đến 6.10 | Không đổi ở lõi | Không có migration. Chỉ có hai CHECK được mở rộng nếu 10.13.1 được duyệt |
| Transaction publish | Speaker hoặc Admin; cần `speaker_id`; khóa `users` của actor và speaker | Chỉ Admin; không cần Speaker; khóa `users` của actor | M2 (bỏ `ck_events_speaker_required` ở M1, đổi service và route ở M2) |
| `OutboxDispatchWorker`, fan-out, lease, checkpoint | Phase 5, 10.4 và 10.5 | Không đổi | Không |
| `SendEmailNotificationWorker`, hạn mức, revalidate | Phase 5, 10.4.5 | Không đổi | Không |
| `AuthEmailWorker`, request generation | Phase 1, 10.4.6; `kind` ∈ `verification`, `password_reset` | Không đổi | Không |
| Template `event_published` | Có dòng "Diễn giả" | Không có thông tin Speaker | M2 |
| Người nhận fan-out | S1 đến S4 (10.5.1); Speaker phụ trách và người tạo nhận như mọi người | Cùng S1 đến S4; không có người nhận đặc biệt | M2 (chỉ văn bản; mã không có nhánh riêng cho Speaker) |
| `complete_past_events` | `published` và `ends_at < now` → `completed` | Không đổi | Không |
| `check_registration_counters` | So `registered_count` với số dòng `event_registrations` ở `registered` | Cũng so `approved_speaker_count` với số dòng `speaker` ở `approved`; truy vấn dùng `event_participations` | M1 (đổi tên bảng), M2 (kiểm tra `approved_speaker_count` sau khi backfill đặt giá trị) |
| `submission_file_cleanup` | Không có | Task scheduler 10 phút (10.1) | M4 |
| `purge_history` | Xóa outbox/email cũ (6.12) | Không đổi; không động tới `speaker_submission_files` | Không |
| `ops_report` (Phase 6, WS-B; `src/services/ops.rs`) và `deploy/monitoring/queries.sql` | Có. Đọc `outbox_events`, `email_notifications`, `pg_loco_queue`; truy vấn bất biến 19.3 join `event_registrations` và đếm `users.role = 'speaker'` không có `speaker_profiles` | Truy vấn dùng `event_participations`; bất biến "speaker không có profile" không còn ý nghĩa và bị bỏ; thêm bất biến `approved_speaker_count` và tệp (19.3) | M1: đổi tên bảng trong truy vấn (nếu không, task lỗi ngay sau migration). M3: bỏ bất biến `speaker_without_profile` trước khi bảng v1.2 bị đóng băng. P6-R: rà soát phần còn lại (16.5) |
| Quyền DB của `app_runtime` | `DELETE` bị thu hồi trên `users`, `speaker_applications`, `event_registrations`; DML trên các bảng khác | Cần DML cho `event_participations`, `speaker_submissions`, `speaker_submission_files`; cập nhật `deploy/postgres/harden.sql` (11.15) | M1 (đổi tên và `speaker_submissions`), M4 (`speaker_submission_files`) |

**Bất biến cần giữ qua mọi phase chuyển đổi** (mỗi mục có test hồi quy ở 15.3, 15.4, 15.4.1, họ TC-NOTI):

1. Publish và `INSERT outbox_events` trong cùng một transaction; publish lặp tạo đúng một dòng (TC-PUB-01, TC-PUB-CON-01).
2. Draft không bao giờ sinh outbox hay email (TC-PUB-04).
3. Mọi câu ghi của worker có điều kiện `lease_token`; worker cũ ghi 0 dòng (TC-LEASE-02, TC-EMAIL-LEASE-02).
4. Không bắt đầu SMTP khi revalidate lease thất bại; hạn mức được xin trước claim (TC-EMAIL-LEASE-01, 02).
5. Cursor fan-out luôn tiến, phạm vi bị chặn bởi `fanout_upper_bound` (TC-FAN-01..04, TC-FAN-BOUND-01).
6. Preference `event_published` mặc định tắt (opt-in); tắt sau fan-out thì `skipped` (`opted_out`) (TC-MAIL-05).
7. Token xác minh và reset không xuất hiện trong `task_data` hay log; job thế hệ cũ không phát hành token (TC-AUTHMAIL-01, TC-AUTH-STALE-*).
8. Duyệt đơn trình bày không tạo thông báo gửi toàn bộ người dùng (TC-NOTI-02).

---

## 11. Security Architecture

Mục tiêu: kiểm soát phù hợp với MVP, không bỏ qua rủi ro có thể khai thác trực tiếp. Mỗi mục ghi rõ phần Loco lo và phần app phải làm.

> **Hiện trạng v1.2 / Đích v1.3 / Chuyển đổi.** Các mục 11.1–11.17 giữ các biện pháp đã hiện thực ở Phase 1–6 (đã qua review bảo mật WS-D) và chỉ đổi những chỗ gắn với mô hình Speaker toàn cục, CORS cho frontend khác origin và quyền DB trên bảng cũ: 11.3, 11.4, 11.5, 11.7, 11.9, 11.10, 11.12–11.17. Mục 11.18 là mới và mô tả bảo mật truy cập tệp trình bày (đích v1.3, chưa hiện thực; phase M4).

### 11.1. Password hashing

- Argon2id qua `loco_rs::hash` [Loco]. Không tự viết hàm băm.
- Mật khẩu 12–128 ký tự; không log, không đưa vào thông báo lỗi.
- Đăng nhập với email không tồn tại vẫn chạy một lần verify với hash giả để thời gian phản hồi không lộ tài khoản.

### 11.2. JWT security

| Rủi ro | Biện pháp |
|---|---|
| Secret yếu hoặc bị commit | `JWT_SECRET` base64 ≥ 64 byte ngẫu nhiên, chỉ qua env/secret manager. Production config không có default (template Loco đã như vậy). |
| Token bị đánh cắp dùng lâu | `exp` 24 giờ [Target]; thu hồi tức thì bằng `token_version`; khóa tài khoản kiểm tra mỗi request |
| Thuật toán `none`/nhầm thuật toán | Loco chỉ hỗ trợ HS256/384/512 và cố định thuật toán khi verify [Loco, F9] |
| Token trong URL, log | Chỉ nhận từ header `Bearer` (không bật location `Query`). Không log header `Authorization`. |
| Lộ token qua XSS ở SPA | Lựa chọn lưu trữ phía SPA: (1) chỉ trong bộ nhớ JS, an toàn nhất nhưng mất khi tải lại trang; (2) `sessionStorage`, giữ được khi tải lại trong cùng tab nhưng script bị XSS đọc được. MVP chọn (2) kèm CSP chặt và không render HTML từ dữ liệu người dùng; không dùng `localStorage`. Cookie `HttpOnly` là lựa chọn thay thế, xem 11.8 và Q3. |
| Lộ token cho object storage | JWT chỉ gắn vào request tới `/api/` cùng origin. Request `PUT` lên URL ký trước và điều hướng tải xuống **không** mang `Authorization` (8.11.1): header này vừa làm hỏng chữ ký, vừa làm lộ token cho origin khác |
| Xoay secret | Đổi `JWT_SECRET` làm mọi token mất hiệu lực (người dùng đăng nhập lại). Chấp nhận được với MVP; không hỗ trợ nhiều key song song. |
| Role hoặc loại tham gia cũ trong token | Token không mang role hay loại tham gia; luôn đọc từ DB (7.4, 7.11) |

### 11.3. RBAC

**Đích v1.3.** Hai vai trò nền tảng, một cột `users.role` ∈ `user`, `admin`, ánh xạ sang policy trong `authz` (7.10). Quyền theo loại tham gia (Attendee, Speaker) không phải vai trò: đó là quan hệ của một user với một event, lưu ở `event_participations` và được policy kiểm tra trên bản ghi đã nạp (7.1). Role luôn đọc từ DB, không đọc từ token. Không có vai trò Speaker toàn cục; Speaker đã duyệt của một event không có quyền quản trị nào.

> **Hiện trạng v1.2.** Ba vai trò `user`, `speaker`, `admin` trong cùng cột (`ck_users_role`); Speaker sở hữu event qua `events.speaker_id`. **Chuyển đổi (M3).** Chuyển `users.role = 'speaker'` thành `'user'` kèm `token_version + 1`, rồi siết `ck_users_role` (7.9, 16.3).

### 11.4. Broken Object Level Authorization (BOLA)

- Mọi endpoint có `{id}` trong path nạp tài nguyên rồi gọi policy với actor; không có endpoint nào tin rằng "ID khó đoán thì an toàn".
- Truy vấn tài nguyên "của tôi" luôn kèm điều kiện sở hữu trong SQL (`WHERE pid = $1 AND user_id = $actor_id`), không lọc sau khi nạp.
- Tài nguyên người xem không được biết tồn tại trả `404` (7.10).
- UUID v4 làm ID công khai giảm khả năng dò, nhưng chỉ là lớp phụ.
- Có test riêng cho mỗi endpoint: user A truy cập/sửa tài nguyên của user B (mục 15.3).

Tài nguyên mới ở đích v1.3 và cách chống BOLA:

| Tài nguyên | Điều kiện sở hữu | Cách kiểm tra |
|---|---|---|
| Đăng ký tham dự (`registration_id`) | `event_participations.user_id = actor` và `participation_type = 'attendee'` | Điều kiện trong SQL; Admin xem được qua API quản trị |
| Đơn trình bày (`submission_id`) | `event_participations.user_id = actor` (qua `speaker_submissions.participation_id`) và `participation_type = 'speaker'` | Điều kiện trong SQL cho mọi endpoint `/me/speaker-submissions/*` (xem, sửa, rút, tệp) |
| Tệp trình bày (`file_id`) | Tệp thuộc đúng `submission_id` trong path **và** đơn thuộc actor | Join `speaker_submission_files → speaker_submissions → event_participations` với `user_id = actor`; `file_id` của đơn khác (kể cả của chính mình nhưng khác đơn) → `404`. Chống tấn công trộn id |
| Chương trình công khai | Không cần sở hữu; chỉ đơn `approved` của event không `draft` | Điều kiện trong SQL (`is_public_program_entry`); DTO riêng không có trường riêng tư |
| Route `/admin/*` | Vai trò `admin` (không sở hữu) | `RequireAdmin` + policy trong service; Admin không duyệt đơn của chính mình |

Test BOLA mới ở họ TC-FILE, TC-SUB, TC-REV, TC-PRG (15.3): user A không xem, sửa, rút, tải lên, xóa hay tải xuống tệp của đơn user B; không dùng `file_id` của đơn khác; không xem hàng đợi duyệt.

### 11.5. Input validation

- Lớp 1: DTO `Deserialize` với kiểu chặt (UUID, `DateTime<Utc>`, enum) — sai kiểu bị từ chối khi parse.
- Lớp 2: `validator` (độ dài, email, URL, khoảng số) qua `ValidJson`/`ValidQuery`.
- Lớp 3: service kiểm tra quy tắc liên trường và phụ thuộc DB (trạng thái, hạn, sức chứa, giới hạn Speaker).
- Lớp 4: CHECK/UNIQUE/FK trong DB (`ck_speaker_submissions_lengths`, `ck_speaker_submission_files_*`, `uq_event_participations_active`, ...).
- URL (`online_url`): chỉ `https`, độ dài ≤ 2048, không chấp nhận `javascript:` hay `data:`.
- Chuỗi tự do được trim. Ký tự NUL bị từ chối (`validation_failed`); ký tự điều khiển bị loại, trừ xuống dòng trong `description`, `topic_description`, `speaker_bio`, `notes_to_admin`, `review_note`. Quy tắc áp dụng cho mọi trường chữ của event và đơn trình bày (test NUL của Phase 6 WS-D mở rộng sang các trường mới).
- `tags`: tối đa 10, mỗi thẻ 2–50 ký tự, cùng quy tắc ký tự điều khiển; `estimated_duration_minutes` 5–480.
- Metadata tệp (`filename`, `content_type`, `size_bytes`): quy tắc và làm sạch ở 11.18.4.
- `limit_payload` 1 MB [Loco]. Nội dung tệp không đi qua API nên không chịu giới hạn này.

### 11.6. SQL injection

- Truy vấn qua SeaORM / sea-query, giá trị luôn là tham số bind.
- SQL thô (khóa, cập nhật bộ đếm, fan-out, truy vấn cleanup) dùng `Statement::from_sql_and_values` với placeholder `$n`; cấm `format!` giá trị người dùng vào SQL.
- Tên cột sắp xếp lấy từ whitelist enum, không từ chuỗi người dùng.
- Mẫu `ILIKE` escape `%`, `_`, `\` trước khi bind. `tags` (mảng) được bind như tham số mảng.

### 11.7. XSS

- API trả JSON (`Content-Type: application/json`), không render HTML.
- SPA React escape giá trị khi render theo mặc định. SPA không dùng `dangerouslySetInnerHTML` với dữ liệu người dùng; chủ đề, mô tả, tiểu sử, ghi chú duyệt và tên tệp hiển thị dưới dạng văn bản thuần. Nếu sau này render Markdown cho `description`, dùng thư viện có sanitize.
- HTML email: escape tường minh mọi giá trị người dùng nhập (10.6), test bằng payload `<script>`.
- `secure_headers` middleware bật [Loco], thêm `X-Content-Type-Options: nosniff` và các header phòng thủ; CSP production nghiêm (11.17) là lớp phòng thủ chính cho khả năng đọc `sessionStorage` bằng script chèn. **[Verify]** preset (`github`/`owasp`) không làm lệch CSP đã đặt.
- Tệp trình bày do người dùng tải lên được phục vụ từ origin của storage, không phải origin ứng dụng (11.18.6), nên script trong PDF/PPTX không đọc được `sessionStorage` của ứng dụng.

### 11.8. CSRF

- MVP dùng `Authorization: Bearer`, **không** dùng cookie xác thực. Trình duyệt không tự đính kèm header này vào request cross-site, nên CSRF không áp dụng. SPA cùng origin không thay đổi kết luận này.
- Nếu sau này chuyển sang cookie (Loco hỗ trợ `auth.jwt.location: {from: Cookie, name: ...}`, việc đặt cookie khi login là của app): cookie `HttpOnly`, `Secure`, `SameSite=Lax` hoặc `Strict`, thêm CSRF token (double-submit) hoặc kiểm tra header `Origin` cho mọi method thay đổi trạng thái.
- URL ký trước không dùng cookie và không mang thông tin xác thực của ứng dụng; chữ ký trong URL là bí mật ngắn hạn (11.18.3).

### 11.9. CORS

**Đích v1.3.** SPA và API cùng origin (Vite SPA do `static` middleware của Loco phục vụ cùng origin với `/api/v1`, 8.11), nên **API không cần và không bật CORS**: `server.middlewares.cors` bị gỡ, biến `FRONTEND_ORIGIN` bị bỏ. Giả định frontend ở origin khác của v1.2 (React/Next.js, CDN hay host frontend riêng) đã bỏ. `FRONTEND_URL` giữ lại cho link trong email và bằng origin công khai của ứng dụng. Môi trường dev cũng cùng origin nhờ proxy `/api` của Vite tới `localhost:5150`.

CORS duy nhất còn lại là **CORS của bucket** object storage, vì trình duyệt `PUT` trực tiếp tới origin của storage (8.11.4):

| Khóa (bucket CORS) | Giá trị |
|---|---|
| Origin cho phép | Đúng origin ứng dụng (production) và `http://localhost:5173` (dev). Không dùng `*` |
| Methods | `PUT` (và `GET` chỉ nếu sau này có xem trước bằng `fetch`) |
| Headers cho phép | `content-type` |
| Headers lộ ra | `ETag` |
| `MaxAgeSeconds` | 600 |

Điều này không phải CORS của API: API không trả header CORS và không xử lý preflight.

> **Hiện trạng v1.2** (cấu hình đang có trên `main`, kế thừa giả định frontend khác origin): `cors` middleware bật với `allow_origins` từ `FRONTEND_ORIGIN` (production) hoặc `http://localhost:3000` (development), `allow_methods` `GET, POST, PUT, PATCH, DELETE, OPTIONS`, `allow_headers` `authorization, content-type, x-request-id`, `expose_headers` `x-request-id, retry-after, location`, `allow_credentials: false`, `max_age` 600; `settings::enforce_production` bắt buộc origin https và không `*` (SEC-07). **Chuyển đổi.** Gỡ khối `cors`, `FRONTEND_ORIGIN` và kiểm tra `enforce_production` liên quan cùng thay đổi cấu hình `static` (13, 16.4); thêm cấu hình CORS bucket và kiểm tra `storage_public_origin` ở M4. Các test về CORS (nếu có) được loại hoặc đổi sang khẳng định "không có header CORS".

### 11.10. Rate limiting và brute-force

Loco không có middleware rate limit (F13). Ba lớp:

| Lớp | Phạm vi | Cơ chế | Giá trị [Target] |
|---|---|---|---|
| Edge | Theo IP | Nginx `limit_req` / Caddy / WAF của LB | `/api/v1/auth/*`: 10 request/phút/IP, burst 5. API chung: 300 request/phút/IP. Đích v1.3 (đề xuất, giá trị khởi điểm cần đo ở P6-R): nộp đơn `POST /api/v1/events/*/speaker-submissions` 10 request/phút/IP, burst 5; khởi tạo tải lên `POST /api/v1/me/speaker-submissions/*/files` 20 request/phút/IP, burst 10; cấp URL tải xuống (`.../download-url`) 60 request/phút/IP |
| Tài khoản | Theo email | `failed_login_attempts`, `locked_until` | 5 lần sai → khóa 15 phút |
| Hành động | Theo tài khoản | Cooldown dựa trên `*_sent_at`; ràng buộc trạng thái | Gửi lại xác minh, quên mật khẩu: 1 lần/60 giây. Khởi tạo tải lên: tối đa `max_upload_inits_per_hour` (5) lần mỗi đơn trong 60 phút (`409 upload_limit_reached`, 4.5.3). Ràng buộc một tệp `pending` mỗi đơn (`uq_speaker_submission_files_one_pending`) không đủ để giới hạn số URL, vì URL của dòng bị thay vẫn còn hiệu lực tới `upload_expires_at`; giới hạn theo đơn mới chặn được số URL PUT còn sống (tối đa 5 mỗi đơn). Mỗi user có tối đa một bản ghi tham gia hoạt động mỗi event |

- Khóa tạm trả cùng lỗi với sai mật khẩu để không lộ tài khoản; reset mật khẩu thành công thì mở khóa.
- Rủi ro chấp nhận: kẻ tấn công có thể cố ý khóa tạm tài khoản người khác 15 phút. Thời gian khóa ngắn giới hạn tác động.
- IP thật của client: bật `remote_ip` [Loco] với `source` khớp proxy (ví dụ `XRealIp` hoặc `RightmostXForwardedFor`) chỉ khi API **chỉ** nhận traffic từ proxy đó; nếu không, header có thể bị giả mạo.
- Nếu không có proxy hỗ trợ rate limit, có thể thêm limiter in-process (ví dụ crate `tower_governor`) qua `Hooks::middlewares`; nhược điểm là giới hạn tính riêng từng instance. **[Verify]** tương thích Axum 0.8 trước khi chọn.
- Giới hạn tần suất không áp dụng được cho lượt `PUT` lên storage (không qua nginx của ứng dụng); kiểm soát ở đó dựa vào TTL ngắn, giới hạn số lần khởi tạo mỗi đơn (tối đa 5 URL PUT còn hiệu lực mỗi đơn) và kiểm tra kích thước ở bước hoàn tất (11.18.3).
- `client_max_body_size 1m` của nginx và `limit_payload` 1 MB giữ nguyên: tệp không đi qua API.

### 11.11. Email verification abuse

| Rủi ro | Biện pháp |
|---|---|
| Dùng form đăng ký để gửi email hàng loạt tới nạn nhân | Rate limit IP ở edge; cooldown 60 giây mỗi địa chỉ; email đã tồn tại thì không gửi gì |
| Dò email đã đăng ký | Register, resend, forgot luôn trả `202` cùng nội dung |
| Token bị đoán | 32 byte từ `OsRng` (256 bit), hết hạn 24 giờ / 30 phút, dùng một lần, chỉ token của thế hệ yêu cầu hiện hành có hiệu lực |
| Token lộ qua DB dump hoặc bảng queue | Chỉ lưu SHA-256 trong `users`. Token sinh trong `AuthEmailWorker` khi gửi, không nằm trong payload job (`pg_loco_queue.task_data`); app không dùng `Mailer::mail*` vì payload của `MailerWorker` là email đã render (F6, 10.4.6) |
| Token lộ qua log URL | Token gửi trong body `POST`, không nằm trong path API |
| Bot đăng ký hàng loạt | CAPTCHA để sau MVP (Q17) |

### 11.12. Secret management

| Secret | Biến môi trường | Ghi chú |
|---|---|---|
| Database URL (có mật khẩu) | `DATABASE_URL`, `QUEUE_URL` | Có thể cùng giá trị |
| JWT secret | `JWT_SECRET` | base64 |
| SMTP credentials | `MAILER_USER`, `MAILER_PASSWORD` | Với SES là SMTP credentials |
| Unsubscribe HMAC secret | `UNSUBSCRIBE_TOKEN_SECRET` | Tách khỏi JWT secret |
| Khóa object storage (đích v1.3) | `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY` | Chỉ ở server. Quyền tối thiểu theo 11.18.5. Không bao giờ gửi tới trình duyệt, không log, không đưa vào payload job hoặc response |

- Production lấy từ secret manager của nền tảng (secret manager của nhà cung cấp hạ tầng hoặc secret của container platform, không cố định một nền tảng, Q8) và inject thành env khi khởi động container.
- Không commit `.env`; repo chỉ có `.env.example` không chứa giá trị thật. Thông tin đăng nhập MinIO của môi trường dev chỉ nằm trong `.env`/compose dev.
- Config Loco render `get_env` khi load (mục 13.1); production không đặt `default` cho secret để thiếu là không boot.
- `cargo loco doctor --environment production` (hoặc `<app>-cli doctor --environment production`) trước khi go-live [Loco].
- URL ký trước là **bí mật ngắn hạn** (mang chữ ký): coi như credential tạm thời, không log, không đưa vào analytics, không nhúng vào trang HTML phía server (11.13).

### 11.13. Sensitive data logging

- Không log: mật khẩu, JWT, header `Authorization`, token xác minh/reset/unsubscribe, link chứa token, credential SMTP, nội dung email, khóa object storage.
- Không log URL ký trước (upload hoặc download) và không log query string của chúng; `tracing` span và access log của proxy phải loại trừ phần query của URL storage (URL storage không đi qua nginx của ứng dụng, nhưng request `.../download-url` trả về nó trong body, nên không log body response).
- Không log nội dung tệp, các byte đầu đọc để kiểm tra chữ ký, hay `original_filename` nguyên văn (dữ liệu do người dùng cung cấp). Log tệp bằng `file_pid`, `submission_id` (pid), `user_pid`, `file_kind`, `size_bytes`, `rejection_reason`.
- Sự kiện audit ghi ở mức `info`: khởi tạo tải lên, hoàn tất (kết quả), xóa tệp, cấp URL tải xuống (kèm `file_pid`, `user_pid` của người yêu cầu), duyệt và từ chối đơn (kèm `submission_id`, `admin_pid`, độ dài `review_note`, không kèm nội dung).
- Không đưa vào payload job: token, nội dung email, địa chỉ email. Payload chỉ gồm ID nội bộ và loại email, vì `pg_loco_queue.task_data` được giữ tới khi retention xóa và xuất hiện trong `cargo loco jobs dump`.
- Starter Loco log email người dùng ở một số nhánh (`tracing::info!(user_email = ...)`); sửa thành email đã che hoặc `pid`.
- `database.enable_logging: false` ở production (SQLx log có thể chứa giá trị tham số).
- `logger.pretty_backtrace: false` ở production [Loco template].
- Response `500` không chứa chi tiết lỗi [Loco].

### 11.14. TLS

- Client → proxy: HTTPS (TLS 1.2+), HSTS do proxy đặt, chuyển hướng HTTP → HTTPS.
- Proxy → API: HTTP trong mạng riêng (cùng host hoặc VPC). Nếu khác mạng tin cậy, dùng TLS nội bộ.
- API/worker → PostgreSQL: `sslmode=require` (hoặc `verify-full` với CA của nhà cung cấp) trong `DATABASE_URL`/`QUEUE_URL`. Loco có hướng dẫn kết nối Postgres qua TLS [Loco `how-to/connect-over-tls`].
- Worker → SMTP: `tls: starttls` hoặc `implicit`, không bao giờ `none` ở production.
- API/worker → object storage: HTTPS ở production (endpoint S3 hoặc tương thích). Trình duyệt → storage: `STORAGE_PUBLIC_ORIGIN` phải là `https` ở production (nếu không, trang HTTPS bị chặn mixed content và chữ ký bị lộ qua đường truyền). Thiết kế yêu cầu `settings::enforce_production` từ chối `storage_public_origin` không phải `https` (cùng tinh thần SEC-07). MinIO dev dùng `http://localhost` được chấp nhận.

### 11.15. Database permissions

| Role DB | Quyền | Dùng bởi |
|---|---|---|
| `app_owner` | Owner schema, DDL | Chạy migration (bước release) |
| `app_runtime` | `SELECT, INSERT, UPDATE, DELETE` trên bảng app; `USAGE` trên sequence | `DATABASE_URL` của API và worker |
| `app_queue` | Owner của `pg_loco_queue` | `QUEUE_URL` |

Lý do có `app_queue`: Loco tự tạo và nâng cấp `pg_loco_queue` khi boot (`CREATE TABLE IF NOT EXISTS`, `ALTER TABLE ... ADD COLUMN IF NOT EXISTS`, `CREATE INDEX IF NOT EXISTS`), nên role kết nối queue cần quyền trên bảng đó. **[Verify]** trên staging: boot với `app_queue` không có quyền `CREATE` trên schema sau lần tạo đầu tiên. Nếu không khả thi, chấp nhận dùng `app_owner` cho `QUEUE_URL` trong MVP và ghi nhận rủi ro.

- Không role nào của app là superuser.
- **Đích v1.3.** Tùy chọn thu hồi `DELETE` của `app_runtime` trên `users`, `event_participations`, `speaker_submissions`, `speaker_submission_files`, vì app không bao giờ xóa các bảng này (tệp bị "xóa" chỉ đổi `status` và xóa đối tượng, dòng metadata được giữ làm lịch sử). **Chuyển đổi:** danh sách trong `harden.sql` tăng theo pha vì file chạy với `ON_ERROR_STOP` và chỉ được nêu bảng đã tồn tại: M1 thêm `event_participations`, `speaker_submissions`; M3 thêm `REVOKE INSERT, UPDATE, DELETE` trên `speaker_applications`, `speaker_profiles`; M4 thêm `speaker_submission_files` (19.2.2). `events` (xóa draft), `outbox_events`, `email_notifications` (purge) vẫn cần `DELETE`; `notification_preferences` giữ `DELETE` nhưng app không dùng (6.12). Bảng mới do `app_owner` tạo trong migration tự nhận `SELECT, INSERT, UPDATE, DELETE` cho `app_runtime` và `USAGE, SELECT` trên sequence qua default privileges của `deploy/postgres/roles.sql`; bảng đổi tên giữ nguyên quyền đã cấp. `harden.sql` chỉ thu hồi, không cần cấp thêm.
- **Đích v1.3, bảng v1.2 đã đóng băng.** Từ M3, `speaker_applications` và `speaker_profiles` không còn đường code nào ghi; thiết kế yêu cầu thu hồi `INSERT, UPDATE, DELETE` của `app_runtime` trên hai bảng này, chỉ giữ `SELECT`, để việc "đóng băng chỉ đọc" được thực thi ở DB chứ không chỉ ở code. Chúng chỉ bị xóa ở M5 sau khi xuất dữ liệu và có phê duyệt Product (Q39).
- Truy cập object storage dùng khóa riêng với quyền tối thiểu (11.18.5), tách khỏi mọi role DB.

> **Hiện trạng v1.2.** `deploy/postgres/harden.sql` chứa `REVOKE DELETE ON users, speaker_applications, event_registrations FROM app_runtime`. **Chuyển đổi.** Câu lệnh này sẽ lỗi ngay khi `event_registrations` được đổi tên (M1), nên release M1 phải cập nhật danh sách này (tên bảng mới, thêm bảng mới); các thay đổi grant nằm trong phạm vi P6-R (16.5) khi tái xác nhận hạ tầng Phase 6.

### 11.16. Dependency security

- `cargo audit` (RustSec) và `cargo deny` (giấy phép, nguồn crate, advisory) trong CI; repo Loco đã dùng `deny.toml`.
- Bật feature `storage_aws_s3` của Loco kéo thêm cây phụ thuộc (OpenDAL và các crate HTTP/ký yêu cầu). Phải chạy lại `cargo audit` và `cargo deny` với cây mới trước khi merge M4 và xử lý giấy phép/advisory phát sinh. **[Verify V25]**.
- Commit `Cargo.lock`. Cập nhật Loco theo minor release sau khi đọc CHANGELOG, chạy toàn bộ test.
- Image Docker dựa trên `debian:bookworm-slim` (Dockerfile do `cargo loco generate deployment docker` sinh [Loco]); quét image (Trivy hoặc dịch vụ của registry). Image đích v1.3 chứa thêm bản build SPA tĩnh; `npm audit` hoặc tương đương cho phụ thuộc frontend là bước CI của dự án SPA khi nó được tạo.
- Không thêm crate nếu không có lý do kiến trúc; mỗi crate mới được ghi lý do trong PR. Thiết kế dùng `ctx.storage` có sẵn của Loco, không thêm SDK S3 riêng (ADR-021).

### 11.17. Secure configuration

| Khóa | Production |
|---|---|
| `database.auto_migrate` | `false` |
| `database.dangerously_truncate`, `dangerously_recreate` | `false` |
| `queue.dangerously_flush` | `false` |
| `logger.level` / `format` | `info` / `json` |
| `logger.pretty_backtrace` | `false` |
| `server.binding` | `0.0.0.0` trong container, chỉ expose qua proxy |
| `server.ident` | `""` (tắt `X-Powered-By`) |
| `server.middlewares.fallback` | Tắt (mặc định ở production [Loco]). Lưu ý: fallback SPA là cơ chế khác, thuộc `static` middleware (8.11.1) |
| `server.middlewares.static` | Bật, phục vụ bản build SPA cùng origin; không che `/api/*`, `/_ping`, `/_health`, `/_readiness` [Verify V21] |
| `server.middlewares.secure_headers` | Bật; CSP: `default-src 'self'; script-src 'self'; connect-src 'self' <STORAGE_PUBLIC_ORIGIN>; ... frame-ancestors 'none'` (thêm `<STORAGE_PUBLIC_ORIGIN>` vào `connect-src` ở M4 cho `PUT` tệp) |
| `server.middlewares.cors` | **Không cấu hình** ở đích v1.3 (cùng origin, 11.9). *Hiện trạng v1.2:* bật với danh sách origin cụ thể |
| `storage` (Loco) | Bucket riêng tư, khóa quyền tối thiểu, endpoint HTTPS; `submission_files.*` (13) |
| `mailer.stub` | `false` |
| `auth.jwt.location` | `Bearer` |
| Health endpoints | Chỉ cho LB/mạng nội bộ truy cập, hoặc chấp nhận public vì không lộ dữ liệu |

### 11.18. Bảo mật truy cập tệp trình bày

Mục này gom các quyết định bảo mật cho tệp trình bày (PDF, PPTX) của đơn trình bày. Kiến trúc lưu trữ ở 4.5, schema ở 6.7, luồng ở 9.8, endpoint ở 8.8. Toàn bộ mục là **đích v1.3**, chưa hiện thực.

#### 11.18.1. Mô hình đe dọa

| # | Mối đe dọa | Biện pháp chính | Rủi ro tồn dư |
|---|---|---|---|
| T1 | Người khác đọc tệp riêng tư của Speaker | Bucket riêng tư, không public URL; download chỉ qua URL ký trước, cấp sau khi kiểm tra chủ hoặc Admin; BOLA theo đơn và tệp (11.4) | URL ký trước hợp lệ lộ ra ngoài trong 300 giây có thể dùng bởi người cầm URL |
| T2 | Người khác tải lên, ghi đè hoặc xóa tệp của Speaker | Chỉ chủ đơn khởi tạo (API-26); `object_key` không đoán trước và do server tạo; URL PUT gắn với một khóa, một `Content-Type`, TTL 600 giây | Người cầm URL PUT còn hiệu lực có thể ghi đè đối tượng đó (T4) |
| T3 | Truy cập hoặc thao tác tệp bằng id của đơn khác | `file_id` phải thuộc `submission_id` của actor (11.4) | — |
| T4 | Đổi nội dung sau khi đã kiểm tra (TOCTOU) | TTL ngắn; một URL cho mỗi dòng `pending`; kích thước và chữ ký kiểm tra ở `complete` | Xem 11.18.3: URL PUT còn sống tới `upload_expires_at` sau `complete` |
| T5 | Tệp quá lớn làm đầy storage hoặc chi phí | `max_size_bytes` (mặc định 25 MB), CHECK trần cứng 100 MB, kiểm tra `stat` khi hoàn tất, dọn đối tượng bị từ chối, tối đa `max_upload_inits_per_hour` (5) lần khởi tạo mỗi đơn trong 60 phút, rate limit khởi tạo ở edge | Storage không giới hạn kích thước PUT: kẻ cầm tối đa 5 URL còn hiệu lực của một đơn ghi được vượt hạn mức trong TTL cho tới khi bị dọn |
| T6 | Tệp sai loại hoặc giả mạo định dạng | Allowlist `pdf`, `pptx`; đối chiếu phần mở rộng, `content_type`, chữ ký byte đầu | Chữ ký chỉ chứng minh tiền tố, không chứng minh tệp hợp lệ hay vô hại |
| T7 | Tệp độc hại tấn công người tải về (Admin hoặc chủ) | Tệp riêng tư, không phân phối công khai; không xử lý tệp phía server; phục vụ từ origin storage tách biệt | **Không quét mã độc ở MVP** (11.18.7) |
| T8 | Path traversal, ghi đè, va chạm khóa | `object_key = submission-files/<file_pid>` (UUID v4, không phần mở rộng, không dữ liệu người dùng); `uq_speaker_submission_files_object_key` | — |
| T9 | Lộ khóa storage | Khóa chỉ ở server, quyền tối thiểu, không vào log/response/job (11.12) | Lộ khóa ở máy chủ vượt phạm vi thiết kế này |
| T10 | Tệp tồn tại mãi, rò rỉ dữ liệu cũ | Trạng thái và dọn dẹp `submission_file_cleanup`, lưu giữ 30 ngày (11.18.8) | Cửa sổ lưu giữ có chủ đích |
| T11 | Lộ danh tính tệp qua tên | Tên gốc chỉ hiển thị, đã làm sạch, không vào khóa hay header | — |
| T12 | Duyệt tệp do CSP/CORS lỏng | CORS bucket giới hạn origin và method; CSP `connect-src` thêm đúng một origin storage (8.11.4) | — |

#### 11.18.2. Kiểm soát truy cập theo hành động

| Hành động | Ai | Điều kiện | Policy |
|---|---|---|---|
| Khởi tạo tải lên, hoàn tất, xóa tệp | Chủ đơn | Đơn `pending` hoặc `approved`, event không bị hủy/kết thúc, `now < coalesce(speaker_materials_closes_at, starts_at)` | `can_manage_own_submission_files` |
| Tải xuống | Chủ đơn hoặc Admin | Tệp `active` và thuộc đơn trong path | `can_download_submission_file` |
| Xem metadata tệp (`SubmissionFileView`) | Chủ đơn hoặc Admin | Qua `SpeakerSubmissionView` | `can_view_participation` |
| Xem tệp của người khác | Không ai khác (kể cả Speaker đã duyệt của cùng event) | — | `404` |
| Tệp xuất hiện công khai | Không bao giờ | Chương trình công khai không chứa tệp hay URL tệp (8.5.4) | `is_public_program_entry` |

Admin được tải mọi tệp `active` để duyệt; mỗi lần cấp URL đều được ghi log audit (11.13).

#### 11.18.3. Tải lên bằng presigned PUT

Cơ chế: server tạo dòng `speaker_submission_files` (`pending`) **trước**, rồi ký URL PUT bằng `ctx.storage.presign_put` với `Content-Type` được ký và TTL `upload_url_ttl_seconds` (600). Trình duyệt `PUT` trực tiếp tới storage. Server không bao giờ nhận nội dung tệp.

Điểm kiểm soát:

- **Một URL cho một dòng**: mỗi đơn chỉ có tối đa một dòng `pending` (`uq_speaker_submission_files_one_pending`); khởi tạo lại thay dòng cũ. URL của dòng bị thay vẫn còn hiệu lực tới `upload_expires_at`, nên số URL còn sống được chặn bằng giới hạn `max_upload_inits_per_hour` (5 lần khởi tạo mỗi đơn trong 60 phút, `409 upload_limit_reached`, 4.5.3).
- **Hàng rào quyền trước khi ký**: kiểm tra chủ đơn, trạng thái, cửa sổ thời gian trên dòng đã khóa (9.8).
- **Kiểm tra sau khi tải** (`complete`): `stat` (kích thước thực phải bằng `declared_size_bytes` và ≤ `max_size_bytes`), đọc vài byte đầu bằng `download_stream` (PDF `%PDF-`, PPTX `PK\x03\x04`). Lệch thì dòng thành `rejected` kèm `rejection_reason` (`file_too_large`, `file_size_mismatch`, `file_signature_mismatch`, `file_missing`) và đối tượng bị xóa ở lần dọn tiếp theo.
- **Phương án đã loại**: *POST policy* (có `content-length-range` ở phía storage nhưng Loco 1.3.1 không có API POST policy, nên cần crate S3 mới, trái nguyên tắc dùng đồ sẵn có); *tải qua API* (không cần CORS bucket nhưng phải nới `client_max_body_size 1m`, `limit_payload` và `timeout_request` theo route và giữ thân 25 MB trong tiến trình API). Xem ADR-021.

**Rủi ro tồn dư của presigned PUT** (ghi nhận, ADR-021):

1. *Kích thước*: storage không giới hạn dung lượng một `PUT`; người cầm URL hợp lệ có thể ghi đối tượng lớn hơn hạn mức trong TTL. Giảm thiểu: TTL ngắn, tối đa 5 URL PUT còn hiệu lực mỗi đơn (`max_upload_inits_per_hour`), rate limit khởi tạo ở edge, kiểm tra `stat` khi hoàn tất, dọn đối tượng quá cỡ.
2. *Ghi đè sau khi kiểm tra (TOCTOU)*: URL PUT vẫn còn hiệu lực đến `upload_expires_at` kể cả sau `complete`, nên chủ tệp (người duy nhất được cấp URL) có thể ghi đè nội dung sau khi đã qua kiểm tra. Tác động giới hạn ở tệp của chính họ; người nhận tệp (Admin) đối mặt rủi ro như mọi tệp chưa quét (11.18.7). Biện pháp tăng cường tùy chọn, quyết định ở P6-R: khi cấp URL tải xuống (API-29, API-42) gọi `stat` và so `content_length` với `size_bytes`; khác thì từ chối và đánh dấu để dọn.
3. *Rò rỉ URL ký trước*: coi URL là bí mật ngắn hạn (11.12, 11.13).

#### 11.18.4. Kiểm tra nội dung và làm sạch metadata

| Mục | Quy tắc |
|---|---|
| Phần mở rộng | `.pdf` hoặc `.pptx`, không phân biệt hoa thường; không `.ppt`, `.pptm`, `.pdf.exe`, nhiều đuôi; chỉ đuôi cuối được xét |
| `content_type` | Phải khớp tuyệt đối với loại tệp (PDF `application/pdf`; PPTX `application/vnd.openxmlformats-officedocument.presentationml.presentation`), đồng thời là giá trị được ký vào URL; ràng buộc DB `ck_speaker_submission_files_content_type` |
| Dung lượng | 1..`max_size_bytes` (mặc định 26214400, cấu hình); trần cứng 100 MB ở CHECK; `size_bytes` thực đo bằng `stat` |
| Chữ ký | Byte đầu: PDF `%PDF-`, PPTX `PK\x03\x04` (đọc bằng `download_stream`, không tải toàn bộ, [Verify V23]) |
| Tên tệp (`original_filename`) | Lấy thành phần cuối của đường dẫn (tách theo `/` và `\`), chuẩn hóa Unicode NFC, loại ký tự điều khiển và ký tự điều khiển chiều văn bản (U+202A–U+202E, U+2066–U+2069), thu gọn khoảng trắng, trim, giới hạn 255 ký tự (giữ phần đuôi); rỗng sau làm sạch thì `validation_failed`. Chỉ để hiển thị: không vào `object_key`, không vào header, không dùng để suy ra loại tệp |
| Nội dung | **Không giải nén hay phân tích nội dung PPTX/PDF phía server** (không rủi ro zip bomb hay parser cho server); chỉ đọc vài byte đầu |

Hạn chế của kiểm tra chữ ký: một tệp bắt đầu bằng `%PDF-` hoặc `PK\x03\x04` nhưng chứa nội dung tùy ý vẫn qua. Kiểm tra này chống nhầm lẫn và loại sai định dạng hiển nhiên, không thay thế quét mã độc.

#### 11.18.5. Đối tượng và cấu hình bucket

- **Khóa đối tượng**: `submission-files/<file_pid>`, `file_pid` là UUID v4 sinh bởi server, không đuôi tệp, không dữ liệu người dùng; không va chạm, không path traversal, không lộ thông tin. Mọi đối tượng có thể tồn tại trong bucket đều có dòng DB trước khi URL được cấp.
- **Bucket**: riêng tư; chặn public access ở mức bucket/tài khoản; không ACL công khai; không bucket policy cho phép đọc ẩn danh.
- **Khóa ứng dụng** (least privilege): `s3:PutObject`, `s3:GetObject` (cần cho ký URL, `stat` qua `HEAD` và `download_stream`) và `s3:DeleteObject`, chỉ trên `arn:aws:s3:::<bucket>/submission-files/*`; không quyền quản trị bucket, không quyền trên đối tượng ngoài tiền tố. Riêng `s3:ListBucket` xem mục kế tiếp.
- **`s3:ListBucket` và phân biệt `404`/`403`.** Theo tài liệu `HeadObject` của AWS ([API_HeadObject](https://docs.aws.amazon.com/AmazonS3/latest/API/API_HeadObject.html), mục Permissions), khi object không tồn tại S3 trả `404 Not Found` nếu caller có `s3:ListBucket` trên bucket, và trả `403 Forbidden` nếu không có. Khóa `s3:prefix` chỉ được mô tả cho thao tác liệt kê (`ListObjectsV2`, [Condition key examples](https://docs.aws.amazon.com/AmazonS3/latest/userguide/amazon-s3-policy-keys.html)); một `HEAD` không mang `prefix`, nên không có tài liệu nào bảo đảm grant `ListBucket` có điều kiện `s3:prefix` làm `HEAD` trả `404`. Thiết kế không dựa vào grant có điều kiện đó. MinIO không có tài liệu tương đương được kiểm chứng ở đây. Mọi hành vi trên là [Verify] V19, chưa chạy thật trên S3 hay MinIO.

  | Phương án | Grant | `stat` khóa không tồn tại (theo tài liệu AWS) | Dùng khi |
  |---|---|---|---|
  | **A (mặc định đề xuất)** | `s3:ListBucket` trên `arn:aws:s3:::<bucket>`, **không** điều kiện `s3:prefix` | NotFound | Bucket **chỉ** dùng cho tệp trình bày, V19 đạt; `missing_object_reported_as_not_found = true` |
  | B (dự phòng) | Không `s3:ListBucket` | PermissionDenied, không phân biệt được với lỗi quyền thật | Bucket không dành riêng (trái 4.5.7), tổ chức cấm `ListBucket`, hoặc V19 cho phương án A không đạt; `missing_object_reported_as_not_found = false` (4.5.9) |
  | C (tùy chọn, hẹp hơn A) | `s3:ListBucket` với điều kiện `s3:prefix` | Không được tài liệu bảo đảm | Chỉ thay A nếu V19 cho thấy NotFound trên cả S3 và MinIO |

  **Hệ quả bảo mật của phương án A.** Người giữ khóa ứng dụng liệt kê được mọi khóa trong bucket cùng kích thước, thời điểm sửa và ETag. Không có `ListBucket`, kẻ lấy được khóa vẫn đọc được object nhưng phải biết `object_key` (UUID v4, chỉ nằm trong DB); có `ListBucket`, chỉ khóa là đủ để tìm và tải mọi tệp trình bày. Vì vậy phương án A chỉ chấp nhận được khi: bucket dành riêng cho tệp trình bày (không chứa backup, dữ liệu khác hay tiền tố của ứng dụng khác; ngược lại dùng phương án B); khóa chỉ nằm trong tiến trình backend và được xoay vòng như mọi secret (11.12); runtime không bao giờ gọi thao tác liệt kê (đối soát tùy chọn dùng khóa vận hành riêng, 19.3); `object_key` không chứa dữ liệu người dùng (4.5.2), nên danh sách object không lộ tên tệp, người nộp hay event. Rủi ro còn lại: khóa bị lộ cho phép tải toàn bộ tệp trình bày, trong khi không có `ListBucket` thì kẻ tấn công cần thêm quyền đọc DB.
- **Mã hóa lưu trữ**: bật mã hóa phía server ở mức bucket (SSE do nhà cung cấp quản lý khóa); không cần xử lý ở ứng dụng.
- **Versioning**: tắt, hoặc nếu bật phải có lifecycle xóa các phiên bản không hiện hành, để `DeleteObject` thực sự xóa dữ liệu theo chính sách lưu giữ.
- **CORS bucket**: theo 11.9 (chỉ origin ứng dụng, method `PUT`, header `content-type`).
- **Sao lưu**: hệ thống sao lưu/khôi phục (Phase 6, P6-R) phải bao gồm bucket hoặc ghi nhận rõ rằng tệp có thể mất và phải được nộp lại; metadata PostgreSQL và đối tượng phải nhất quán sau khôi phục (đối soát ở 19.3).

#### 11.18.6. Tải xuống

- URL tải xuống do `ctx.storage.presign_get` ký, TTL `download_url_ttl_seconds` (300), cấp **sau** khi kiểm tra quyền, chỉ cho tệp `active` (API-29 cho chủ đơn, API-42 cho Admin). Response có `Cache-Control: no-store`.
- SPA mở URL bằng điều hướng (tab mới), không bằng `fetch` (8.11.3). Tệp `superseded`, `rejected`, `expired`, `deleted` không bao giờ tải được: API trả `404`.
- **Cô lập origin**: tệp được phục vụ từ origin của storage, không phải origin ứng dụng. JWT nằm trong `sessionStorage` của origin ứng dụng, nên script nhúng trong PDF/PPTX (nếu trình xem thực thi) không đọc được token. Origin storage không đặt cookie xác thực của ứng dụng. Yêu cầu vận hành: dùng host riêng cho storage, không dùng chung origin với ứng dụng.
- **Header phản hồi**: Loco 1.3.1 `presign_get` không cho đặt `response-content-disposition`. Mặc định chấp nhận: PDF có thể hiển thị inline trên origin storage (không giữ thông tin xác thực ứng dụng); PPTX được trình duyệt tải về. Nếu không chấp nhận, phương án dự phòng là endpoint tải xuống streaming qua API (`Content-Disposition: attachment`, `X-Content-Type-Options: nosniff`). **[Verify V20]**.
- Không bao giờ: khóa storage ở trình duyệt, public bucket/ACL, public URL cho tệp trình bày, khóa đối tượng do người dùng quyết định.

#### 11.18.7. Quét mã độc

**Quyết định MVP (ADR-022): quét mã độc không bắt buộc trước khi tệp khả dụng.** Tệp chuyển `active` ngay sau khi qua kiểm tra loại, kích thước, chữ ký.

Lý do: tệp là riêng tư (chủ đơn và Admin), allowlist chỉ PDF và PPTX (không macro `.pptm`, không `.ppt`), không phân phối công khai, không xử lý phía server, và tránh thêm hạ tầng (tiến trình quét, hàng đợi) trái nguyên tắc tối giản của MVP.

**Rủi ro tồn dư được ghi nhận:** một Admin hoặc chủ đơn có thể tải về PDF/PPTX độc hại khai thác lỗ hổng của trình xem. Giảm thiểu: cập nhật trình xem, hướng dẫn Admin mở tệp trong môi trường cách ly hoặc trình xem trực tuyến, không chuyển tiếp tệp, không phân phối công khai (Q37). Rủi ro này lớn hơn khi số lượng tệp và Admin tăng.

**Đánh giá lại** trước go-live ở P6-R (Q44). Điểm mở rộng: thêm trạng thái `scanning` giữa `pending` và `active` (chỉ `active` mới tải xuống được, nên không đổi hợp đồng API đã có); tệp ở `scanning` chưa khả dụng cho tới khi quét xong.

#### 11.18.8. Vòng đời, lưu giữ và dọn dẹp

| Trạng thái tệp | Nghĩa | Tải xuống được | Đối tượng bị xóa bởi |
|---|---|---|---|
| `pending` | Đã cấp URL PUT, chưa hoàn tất | Không | — |
| `active` | Đã kiểm tra, là tệp hiện hành | Có (chủ, Admin) | Chuyển trạng thái khác |
| `superseded` | Bị tệp mới thay thế | Không | `submission_file_cleanup` |
| `rejected` | Không đạt kiểm tra khi hoàn tất | Không | `submission_file_cleanup` |
| `expired` | `pending` quá `upload_expires_at + pending_upload_grace_seconds` (tải dở hoặc bị bỏ) | Không | `submission_file_cleanup` |
| `deleted` | Chủ xóa, hoặc hết lưu giữ | Không | `submission_file_cleanup` |

Task `submission_file_cleanup` (scheduler, mỗi 10 phút [Target]): (1) `pending` quá hạn thành `expired`; (2) `active` của đơn `rejected` hoặc `withdrawn`, hoặc của event `cancelled`, thành `deleted` sau `ended_file_retention_days` = 30 (tính từ `reviewed_at`, `event_participations.cancelled_at` hoặc `events.cancelled_at`); tệp `active` của đơn `approved` của event `completed` được giữ (Q43); (3) với dòng `superseded`/`rejected`/`expired`/`deleted` còn `object_deleted_at IS NULL`: `storage.delete(object_key)` (đối tượng không tồn tại coi như thành công) rồi đặt `object_deleted_at`; xử lý theo lô `cleanup_batch_size`, khóa dòng `FOR UPDATE SKIP LOCKED`, idempotent, gọi storage ngoài transaction. Thay thế tệp không giữ tệp cũ vô thời hạn: tệp `superseded` bị xóa ở lần dọn kế tiếp.

Đối soát (19.3): dòng DB còn `object_deleted_at IS NULL` nhưng quá hạn; đối tượng không có dòng (chỉ phát sinh từ bất thường phía storage, phát hiện bằng danh sách vận hành tùy chọn).

#### 11.18.9. Tổng hợp rủi ro tồn dư

| # | Rủi ro | Mức | Chấp nhận vì | Xem lại |
|---|---|---|---|---|
| RR1 | PUT không giới hạn dung lượng trong TTL | Thấp | TTL 600 giây; tối đa 5 URL PUT còn hiệu lực mỗi đơn (`max_upload_inits_per_hour`); kiểm tra và dọn khi hoàn tất | P6-R |
| RR2 | Ghi đè sau `complete` trong TTL còn lại | Thấp | Chỉ chủ tệp cầm URL; tác động trong phạm vi tệp của họ | P6-R (so `etag` và `content_length` khi cấp URL tải xuống, V26) |
| RR3 | Không quét mã độc | Trung bình | Tệp riêng tư, allowlist hẹp, không xử lý phía server | Q44, P6-R |
| RR4 | PDF inline trên origin storage | Thấp | Origin tách biệt, không có thông tin xác thực ứng dụng | V20 |
| RR5 | Lộ URL ký trước | Thấp | TTL 300 giây, không log, cấp theo quyền | — |
| RR6 | Speaker bị khóa vẫn nằm trong chương trình và tệp còn đó | Thấp | Admin không gỡ được trong MVP (Q42); tệp vẫn riêng tư | Q42 |

---

## 12. Error Handling & Reliability

### 12.1. Nguyên tắc

- Lỗi nghiệp vụ là giá trị `AppError` có mã ổn định, không phải panic.
- Một lỗi chỉ được log **một lần**, ở nơi xử lý cuối (controller boundary trong `From<AppError>` hoặc worker).
- Lỗi `4xx` log mức `info`/`warn`; lỗi `5xx` log mức `error` kèm chi tiết nội bộ và `request_id`.
- Response không bao giờ chứa stack trace, SQL, tên constraint, `object_key`, URL ký trước (ngoài API-26, API-29, API-42) hay thông báo lỗi thô của object storage.

### 12.2. Danh mục mã lỗi

Danh mục đích v1.3. Cột "Dùng ở" nêu endpoint hoặc nhóm endpoint chính; chi tiết từng endpoint ở mục 8.

| HTTP | `error` | Retry được? | Mô tả | Dùng ở |
|---|---|---|---|---|
| 400 | `invalid_request` | Không | JSON/query hỏng, sai kiểu, thiếu trường bắt buộc | Mọi endpoint có body/query |
| 400 | `validation_failed` | Không (sửa dữ liệu) | Chi tiết theo trường trong `errors` (bảng mã validation bên dưới). Ở API-27: tệp không đạt kiểm tra, `errors.file[0].code` ∈ `file_too_large`, `file_size_mismatch`, `file_signature_mismatch`, `file_missing` | Mọi endpoint ghi |
| 400 | `invalid_token` | Không | Token xác minh/reset/unsubscribe sai, hết hạn, đã dùng | API-02, API-06, API-13 |
| 401 | `unauthorized` | Không (đăng nhập lại) | Thiếu/sai/hết hạn/bị thu hồi token (body do Loco sinh) | Mọi endpoint cần đăng nhập |
| 401 | `invalid_credentials` | Không | Sai email/mật khẩu hoặc đang khóa tạm | API-04, API-10 |
| 403 | `email_not_verified` | Không | Chưa xác minh email | API-04 |
| 403 | `account_suspended` | Không | Tài khoản bị khóa | API-04, extractor |
| 403 | `forbidden` | Không | Không phải Admin ở route `/api/v1/admin/*`; Admin tự duyệt hoặc từ chối đơn của chính mình; khóa Admin hoặc chính mình | API-30..48, API-40, API-41, API-45 |
| 404 | `not_found` | Không | Không tồn tại hoặc không được xem (event `draft` với người không phải Admin, bản ghi tham gia, đơn hoặc tệp của người khác) | Mọi endpoint theo id |
| 408 | `request_timeout` | Có | Quá `timeout_request` [Loco]. Body do middleware sinh, có thể không theo shape `ErrorDetail`; SPA dựa vào status code | Mọi endpoint |
| 409 | `already_registered` | Không | Đã có đăng ký tham dự `registered` ở event; `errors.registration_id` | API-17 |
| 409 | `participation_conflict` | Không | Đã có bản ghi tham gia đang hoạt động ở event: với API-17 là đơn trình bày `pending`/`approved` (đăng ký Attendee trùng trả `already_registered`); với API-21 là đăng ký Attendee `registered` hoặc một đơn `pending`/`approved` khác. `errors.participation_type` là loại của bản ghi đang có, kèm `errors.registration_id` hoặc `errors.submission_id` | API-17, API-21 |
| 409 | `event_full` | Không (có thể thử lại sau nếu có người hủy) | Hết chỗ | API-17 |
| 409 | `event_not_open_for_registration` | Không | `errors.reason`: `cancelled`, `completed`, `registration_closed` | API-17, API-20 |
| 409 | `cancellation_window_closed` | Không | Quá hạn hủy đăng ký tham dự | API-20 |
| 409 | `event_not_open_for_speaker_applications` | Không | Event không cho thao tác Speaker này; `errors.reason`: `cancelled`, `completed`, `disabled` (`speaker_applications_enabled = false`, chỉ khi nộp và sửa), `closed` (quá hạn nộp đơn khi nộp và sửa; đã tới `starts_at` khi duyệt) | API-21, API-24 (sửa), API-25 (`cancelled`, `completed`), API-26, API-27 (`cancelled`, `completed`), API-40, API-41 |
| 409 | `submission_not_pending` | Không | Trạng thái đơn không cho phép thao tác; `errors.status` là trạng thái hiện tại. Sửa đơn không `pending`; duyệt đơn `rejected`/`withdrawn`; từ chối đơn `approved`/`withdrawn`; rút đơn `rejected`; quản lý tệp của đơn `rejected`/`withdrawn` | API-24..28, API-40, API-41 |
| 409 | `withdrawal_window_closed` | Không | Rút đơn khi `now >= starts_at` | API-25 |
| 409 | `speaker_limit_reached` | Không | Đã đủ `max_speakers` Speaker đã duyệt; `errors.max_speakers` | API-40 |
| 409 | `speaker_limit_below_approved` | Không | `max_speakers` mới nhỏ hơn `approved_speaker_count`; `errors.approved_speaker_count`, `errors.max_speakers` | API-32 |
| 409 | `materials_window_closed` | Không | `now >= coalesce(speaker_materials_closes_at, starts_at)` | API-26, API-27, API-28 |
| 409 | `upload_not_pending` | Không | Tệp không còn ở `pending` (đã `rejected`, `expired`, `superseded`, `deleted` hoặc bị lượt khởi tạo mới thay thế); lưới an toàn khi vi phạm `uq_speaker_submission_files_one_active`/`_one_pending` | API-26 (race), API-27, API-28 |
| 409 | `upload_expired` | Không (khởi tạo lại) | Hoàn tất khi `now >= upload_expires_at + pending_upload_grace_seconds` | API-27 |
| 409 | `upload_limit_reached` | Có, khi lượt cũ nhất ra khỏi cửa sổ 60 phút | Đơn đã có `max_upload_inits_per_hour` (mặc định 5) dòng tệp tạo trong 60 phút gần nhất; `errors.limit`, `errors.window_seconds` | API-26 |
| 409 | `invalid_state_transition` | Không | Chuyển trạng thái event hoặc email không hợp lệ; `errors.from`, `errors.to` | API-32..35, API-48 |
| 409 | `capacity_below_registrations` | Không | Capacity mới nhỏ hơn số đã đăng ký | API-32 |
| 409 | `applicant_not_active` | Không | Người nộp đơn đang bị khóa tại thời điểm duyệt | API-40 |
| 429 | `too_many_requests` | Có, sau `Retry-After` | Vượt rate limit (thường do proxy trả) | Mọi endpoint |
| 500 | `internal_server_error` | Có thể | Lỗi không mong đợi (body do Loco sinh); kể cả bộ đếm lệch khi giảm (guarded decrement khớp 0 dòng); lỗi ký URL cục bộ, credential ký không hợp lệ hoặc thiếu cấu hình storage (API-26, API-29, API-42; ký không gọi mạng); ở API-27 khi `stat` thành công nhưng thiếu `content_length` hoặc lỗi storage không phân loại được (dòng giữ `pending`, 4.5.9) | Mọi endpoint |
| 503 | `service_unavailable` | Có, sau `Retry-After` | Lock timeout, DB tạm không sẵn sàng; ở API-27 khi xác minh object gặp lỗi storage tạm thời (timeout, mạng, `5xx`) hoặc storage trả `403` (không xác định, giới hạn thử lại ở 4.5.9). Lỗi ký URL hay cấu hình storage không bao giờ là `503` | Mọi endpoint (lock, DB); riêng nhánh storage chỉ ở API-27 |

Mã validation thường gặp trong `errors.<field>[i].code`: `length`, `range`, `required_for_location_type`, `after_starts_at`, `starts_in_past`, `deadline_after_start`, `registration_closes_in_past`, `invalid_status`, `invalid_datetime`, `invalid_location_type`, `extension_not_allowed`, `content_type_mismatch`, và bốn mã tệp của API-27 ở trên.

**Hiện trạng v1.2.** Danh mục trên `main` còn `already_speaker`, `application_already_pending`, `application_not_pending` và các mã validation `speaker_required`, `speaker_not_eligible`, `invalid_speaker_id`; `applicant_not_active` mang nghĩa "người nộp đơn Speaker toàn cục bị khóa hoặc không còn là `user`". **Chuyển đổi.** M2 bỏ ba mã validation gắn với `speaker_id`; M3 bỏ ba mã của đơn Speaker toàn cục và đổi nghĩa `applicant_not_active`; các mã mới xuất hiện cùng endpoint của chúng (M1: `participation_conflict`; M2: `speaker_limit_below_approved`; M3: các mã đơn trình bày; M4: các mã tệp).

Ánh xạ lỗi constraint (`CONSTRAINT_ERRORS`, so khớp SQLSTATE **và** tên constraint hoặc index; partial unique index báo tên index trong `23505`):

| SQLSTATE | Constraint / index | `error` | Từ phase |
|---|---|---|---|
| `23505` | `uq_event_participations_active` | `participation_conflict` (service đã trả `already_registered` cho trùng cùng loại trước khi tới lưới này) | M1 |
| `23514` | `ck_events_registered_count_range` | `event_full` | v1.2, giữ |
| `23514` | `ck_events_approved_speaker_count_range` | `speaker_limit_reached` | M1 |
| `23505` | `uq_speaker_submission_files_one_active`, `uq_speaker_submission_files_one_pending` | `upload_not_pending` | M4 |

**Hiện trạng v1.2.** Bảng có `23505 uq_speaker_applications_one_pending → application_already_pending` và `23505 uq_event_registrations_event_user → already_registered`; hai hàng này bị gỡ ở M3 và M1.

### 12.3. Xử lý theo loại lỗi

| Tình huống | Phát hiện | Response | Log | Phục hồi |
|---|---|---|---|---|
| Invalid input | `ValidJson`, validator, service | 400 | `info` | Client sửa |
| Unauthorized | Extractor JWT | 401 | `warn` (không log token) | Client đăng nhập lại |
| Forbidden | `RequireAdmin`, policy | 403 / 404 | `warn` kèm actor, resource | — |
| Not found | Truy vấn trả rỗng | 404 | `info` | — |
| Tham gia trùng hoặc xung đột loại | Service sau khóa event; lưới an toàn `23505` trên `uq_event_participations_active` | 409 `already_registered` / `participation_conflict` | `info` | SPA điều hướng tới bản ghi hiện có |
| Capacity exceeded | Service sau khóa; lưới an toàn `23514` trên `ck_events_registered_count_range` | 409 `event_full` | `info` | — |
| Vượt giới hạn Speaker | Service sau khóa event; lưới an toàn `23514` trên `ck_events_approved_speaker_count_range` | 409 `speaker_limit_reached` | `info` | Admin tăng `max_speakers` hoặc chờ Speaker rút đơn |
| Tranh chấp đồng thời | Khóa dòng xếp hàng; `55P03` khi chờ quá `lock_timeout` | 503 + `Retry-After: 1` | `warn` | Client retry có jitter |
| Invalid state transition | Service | 409 | `info` | — |
| Database failure | `DbErr` kết nối/timeout | 503 nếu nhận diện được là tạm thời (`acquire timeout`, connection refused), còn lại 500 | `error` | `/_readiness` trả 503 để proxy ngừng gửi traffic [Loco] |
| Deadlock / serialization | SQLSTATE `40P01`, `40001` | 503 | `warn` | Không xảy ra theo thiết kế khóa (5.6); nếu xuất hiện là bug cần điều tra |
| Object storage không sẵn sàng khi xác minh object | Lỗi từ `ctx.storage` khi `stat`, đọc đầu tệp ở API-27 (timeout, mạng, `5xx`, `403`) hoặc khi cleanup xóa | 503 (API-27); cleanup không có response | `warn`; `403` ghi `storage_permission_denied` theo mức của 4.5.9 (không log URL hay credential) | Dòng tệp giữ `pending`; client gọi lại trong giới hạn của 4.5.9; cleanup thử lại xóa object ở lần chạy sau |
| Lỗi ký URL hoặc cấu hình storage cục bộ | Lỗi từ `presign_put` / `presign_get` ở API-26, API-29, API-42 (ký không gọi mạng) | 500 `internal_server_error` | `error` (không log URL hay credential) | Người vận hành sửa cấu hình; ở API-26 dòng `pending` đã commit hết hạn và bị dọn (4.5.9) |
| Thiếu metadata của object | `stat` ở API-27 thành công nhưng `content_length = None` | 500 `internal_server_error` | `error`, sự kiện `storage_metadata_missing` | Dòng giữ `pending`, không complete được cho tới khi storage trả đủ metadata; hết hạn theo `upload_expires_at + pending_upload_grace_seconds` |
| Tệp tải lên không đạt kiểm tra | `stat`/chữ ký ở API-27 | 400 `validation_failed` | `info` | Dòng `rejected`; người dùng khởi tạo lại |
| URL tải lên hết hạn | `now >= upload_expires_at + pending_upload_grace_seconds` (trong khoảng grace, complete vẫn thành công) | 409 `upload_expired` | `info` | Khởi tạo lại (API-26); dòng cũ thành `expired` khi dọn dẹp |
| Background worker failure | Worker trả `Err` / panic | — | `error` | Outbox/email thông báo: lease hết hạn + sweep, số lần thử giới hạn bởi `attempts` (10.4). `AuthEmailWorker`: retry của Loco. Panic được Loco bắt (`catch_unwind`) và coi như `Err` |
| Email provider failure | Lỗi SMTP | — | `warn` (tạm thời), `error` (vĩnh viễn) | Mục 10.8 |
| Network timeout tới SMTP | `tokio::time::timeout` | — | `warn` | Retry; có thể gửi trùng (10.8) |
| Enqueue thất bại sau commit | Lỗi từ `perform_later*` | Không ảnh hưởng response | `warn` | Sweep (outbox, email thông báo); người dùng bấm "gửi lại" (email xác thực) |

### 12.4. Lỗi có thể retry và không nên retry

**Retry (tạm thời):** lock timeout, mất kết nối DB, pool hết connection, object storage tạm thời lỗi khi xác minh object ở API-27 (kể cả `403` trong giới hạn của 4.5.9), SMTP 4xx, SMTP timeout/kết nối, `408`, `429`, `503`.

**Không retry (vĩnh viễn hoặc do dữ liệu):** mọi lỗi validation (kể cả tệp không đạt kiểm tra), `401`, `403`, `404`, `409`, lỗi ký URL hoặc cấu hình storage cục bộ (`500`), `stat` thiếu `content_length` (`500`), SMTP 5xx, địa chỉ email sai, lỗi render template, lỗi deserialize payload job.

Phía SPA: chỉ tự động retry `408`, `429`, `503` và lỗi mạng, tối đa 3 lần, backoff có jitter, tôn trọng `Retry-After`. `POST` đăng ký tham dự và nộp đơn an toàn để retry vì trùng sẽ nhận `409 already_registered` hoặc `409 participation_conflict` kèm id của bản ghi đã tạo; duyệt, từ chối, rút đơn và hoàn tất tải lên lặp lại trả `200` không đổi gì (8.1).

### 12.5. Reliability theo thành phần

| Thành phần | Cơ chế |
|---|---|
| API | Stateless, nhiều instance; `/_readiness` kiểm tra DB [Loco]; graceful shutdown [Loco]; không gọi storage trong transaction |
| Worker | Dequeue `SKIP LOCKED` cho nhiều worker [Loco]; claim có điều kiện + lease có fencing token ở bảng app; lịch retry và giới hạn số lần thử trong DB; sweep phục hồi việc bị bỏ dở; reaper dọn job kẹt trong `pg_loco_queue` |
| Scheduler | Task idempotent (claim có điều kiện, unique key, `FOR UPDATE SKIP LOCKED` ở `submission_file_cleanup`), chạy lặp không gây hại |
| Database | Backup + PITR; constraint giữ bất biến |
| Object storage | Bucket riêng tư; xóa object chỉ do `submission_file_cleanup` sau khi dòng đã kết thúc; xóa object không tồn tại tính là thành công; đối soát 19.3.2 phát hiện lệch giữa metadata và object |
| Sau khi khôi phục backup | Chạy `outbox_sweep` và `email_notification_sweep` thủ công (`event_platform-cli task outbox_sweep`); job trong `pg_loco_queue` được khôi phục cùng thời điểm và được xử lý lại. Fan-out tiếp tục từ `fanout_cursor` tại thời điểm khôi phục. Email có thể bị gửi lại cho bản ghi đã `sent` sau thời điểm khôi phục. Lease còn trong dữ liệu khôi phục sẽ hết hạn tự nhiên (tối đa `outbox_lease_seconds`). Chạy đối soát tệp (19.3.2) vì DB và object storage có thể được khôi phục về hai thời điểm khác nhau (4.5.10). |

---

## 13. Configuration & Environment

Mục này mô tả cấu hình theo ba lớp: **Hiện trạng v1.2** (các file `config/development.yaml`, `config/test.yaml`, `config/production.yaml` trên `main`, trong đó production có CORS cho `FRONTEND_ORIGIN` và CSP `connect-src 'self'`, không có `storage:` và không có middleware `static`), **Đích v1.3** (Vite SPA phục vụ bởi Loco cùng origin, object storage riêng tư cho tệp trình bày, không CORS ở API) và **Chuyển đổi** (thay đổi theo pha, xem 16.3). Văn bản không gắn nhãn mô tả đích v1.3; chưa có file cấu hình nào của đích v1.3.

### 13.1. Cơ chế config của Loco

- File `config/<env>.yaml`, ghép với `config/<env>.local.yaml` nếu có (`.local` thắng) [Loco].
- YAML được render như template trước khi parse; dùng `<%= get_env(name="X", default="...") %>` [Loco]. Không có `default` thì thiếu biến là lỗi khi boot.
- Môi trường chọn bằng `LOCO_ENV` (rồi `RAILS_ENV`, `NODE_ENV`), mặc định `development` [Loco]. **Production phải đặt `LOCO_ENV=production`**.
- Cấu hình riêng của app nằm dưới khóa `settings:` [Loco], đọc từ `ctx.config.settings` và deserialize vào `AppSettings`.
- **Lưu trữ tệp** [Loco]: khóa gốc `storage:` chọn driver bằng trường `kind` (`Aws`, `Gcp`, `Azure`, `Local`, `Null`; mặc định `Null` khi không có khối này). `kind: Aws` đòi feature `storage_aws_s3` của `loco-rs` và hỗ trợ `bucket`, `region`, `endpoint`, `access_key_id`, `secret_access_key`, `session_token`; chuỗi rỗng được hiểu là chưa đặt. Đây là hành vi của `loco-rs` 1.3.1 đọc từ mã nguồn trong cargo registry (`src/config/storage.rs`, `src/storage/mod.rs`); cần xác minh bằng chạy thật (V22). Kết quả nằm ở `ctx.storage`; `after_context` vẫn có thể thay thế (cách tests dùng một driver giả).
- **Phục vụ SPA** [Loco]: middleware `static` (khóa `server.middlewares.static`) phục vụ thư mục build của Vite và trả `fallback` khi không có tệp. Mặc định `enable: false`; `must_exist: true` làm app **từ chối boot** nếu thư mục hoặc tệp fallback không tồn tại. Với `folder.uri: "/"`, middleware đăng ký làm `fallback_service` của router, chỉ nhận request không khớp route nào của API.
- **CORS** [Loco]: nếu không có khóa `server.middlewares.cors`, Loco mặc định tắt middleware. Đích v1.3 bỏ hẳn khóa này.

### 13.2. Loco chuẩn và app bổ sung

| Nhóm | Khóa | Thuộc |
|---|---|---|
| Server, middleware | `server.*`, `server.middlewares.*` (gồm `static`, `secure_headers`; không còn `cors`) | [Loco] |
| Database | `database.*` | [Loco] |
| Queue, worker | `queue.*`, `workers.mode` | [Loco] |
| Auth | `auth.jwt.*` | [Loco] |
| Mailer | `mailer.*` | [Loco] |
| Object storage | `storage.*` | [Loco] |
| Logger | `logger.*` | [Loco] |
| Scheduler | `scheduler.*` | [Loco] |
| URL ứng dụng trong email, chính sách auth, thông báo, rate limit email | `settings.*` | [App] |
| Tệp trình bày: giới hạn, TTL của URL ký trước, retention, cleanup | `settings.submission_files.*` | [App] |

### 13.3. Biến môi trường

| Biến | Bắt buộc ở prod | Ví dụ (không phải giá trị thật) | Dùng cho |
|---|---|---|---|
| `LOCO_ENV` | Có | `production` | Chọn config |
| `DATABASE_URL` | Có | `postgres://app_runtime:<secret>@db:5432/events?sslmode=require` | SeaORM |
| `QUEUE_URL` | Có | `postgres://app_queue:<secret>@db:5432/events?sslmode=require` | Postgres queue |
| `JWT_SECRET` | Có | `<base64, 64 byte>` | JWT |
| `HOST` | Có | `https://app.example.com` | `server.host`. Đích v1.3: cùng origin với SPA (Hiện trạng v1.2: `https://api.example.com`) |
| `FRONTEND_URL` | Có | `https://app.example.com` | Link trong email. Bằng origin công khai của ứng dụng (cũng là origin của API) |
| `MAILER_HOST`, `MAILER_PORT` | Có | `email-smtp.ap-southeast-1.amazonaws.com`, `587` | SMTP |
| `MAILER_USER`, `MAILER_PASSWORD` | Có | `<secret>` | SMTP auth |
| `MAILER_TLS` | Không | `starttls` | `starttls` (mặc định), `implicit`, `none` (chỉ cho Mailpit cục bộ) |
| `MAIL_FROM` | Có | `Event Platform <no-reply@example.com>` | `MailerOpts.from` |
| `MAIL_DOMAIN` | Có | `example.com` | `Message-ID` |
| `UNSUBSCRIBE_TOKEN_SECRET` | Có | `<random 32+ byte>` | HMAC |
| `STORAGE_BUCKET` | Có | `event-platform-files` | Tên bucket riêng tư của tệp trình bày |
| `STORAGE_REGION` | Có | `<region>` (MinIO dùng giá trị bất kỳ, ví dụ `us-east-1`) | Region của driver S3; không cố định nền tảng |
| `STORAGE_ENDPOINT` | Không (bắt buộc với MinIO hoặc dịch vụ tương thích) | `https://storage.example.com` | Endpoint S3-compatible. **Phải là host mà trình duyệt truy cập được**, vì host nằm trong chữ ký của URL ký trước (4.5.7, V18). Bỏ trống để dùng endpoint mặc định của S3 |
| `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY` | Có | `<secret>` | Credential của backend. Không bao giờ gửi tới trình duyệt, không ghi log |
| `STORAGE_PUBLIC_ORIGIN` | Có | `https://storage.example.com` | Origin (scheme + host + port, không path) của URL ký trước. Dùng cho CSP `connect-src` và cấu hình CORS của bucket |
| `PORT`, `BINDING`, `LOG_LEVEL` | Không | `5150`, `0.0.0.0`, `info` | |
| `DB_MAX_CONNECTIONS` | Không | `10` | Pool SeaORM |
| `QUEUE_MAX_CONNECTIONS`, `QUEUE_NUM_WORKERS` | Không | `3`, `4` | Pool và độ song song queue, đặt khác nhau cho API và worker |
| `DB_AUTO_MIGRATE` | Không | `false` | |
| `ALLOW_INSECURE_LOCAL_TRANSPORT` | Không | `true` | Chỉ cho stack cục bộ; biến lỗi boot (DB, queue, SMTP không an toàn) thành cảnh báo. Đích v1.3 áp dụng cùng quy tắc cho `STORAGE_ENDPOINT` dạng `http://` |

**Chuyển đổi.** Biến **`FRONTEND_ORIGIN` bị bỏ** (đã bỏ vì không còn CORS ở API, ADR-024). Biến `FRONTEND_URL` được giữ vì link trong email vẫn cần origin ứng dụng; giá trị bằng `HOST`. Sáu biến `STORAGE_*` là mới (Phase M4). Thay đổi về `FRONTEND_ORIGIN`, CORS và middleware `static` gắn với pha đưa SPA vào image (xem 14 và 16.3); các biến `STORAGE_*` gắn với M4.

### 13.4. Ví dụ `config/production.yaml` (đích v1.3, rút gọn)

Ví dụ dưới đây xuất phát từ `config/production.yaml` hiện có trên `main` (Hiện trạng v1.2) với các thay đổi của v1.3: **bỏ** khối `cors` và `FRONTEND_ORIGIN`; **thêm** `static`, `storage:`, `connect-src` trỏ tới origin của storage, job `submission_file_cleanup` và `settings.submission_files`. Các khóa không đổi (`logger`, `queue`, `mailer`, `database`, `auth`, phần lớn `settings`) được giữ nguyên so với file hiện tại.

```yaml
logger:
  enable: true
  pretty_backtrace: false
  level: <%= get_env(name="LOG_LEVEL", default="info") %>
  format: json

server:
  port: <%= get_env(name="PORT", default="5150") %>
  binding: <%= get_env(name="BINDING", default="0.0.0.0") %>
  host: <%= get_env(name="HOST") %>
  ident: ""
  middlewares:
    limit_payload:
      body_limit: 1mb          # không đổi: tệp trình bày không đi qua API
    timeout_request:
      enable: true
      timeout: 10000
    secure_headers:
      enable: true
      preset: github
      # Chính sách chặt mà quyết định sessionStorage cho token dựa vào (11.2, 11.7, SEC-01).
      # Chỉ thêm origin của storage vào connect-src để XHR PUT tới URL ký trước được phép.
      # Không bao giờ thêm https: trần.
      overrides:
        Content-Security-Policy: "default-src 'self'; script-src 'self'; connect-src 'self' <%= get_env(name="STORAGE_PUBLIC_ORIGIN") %>; img-src 'self' data:; style-src 'self'; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
        Referrer-Policy: "no-referrer"
        X-Frame-Options: "DENY"
        Cross-Origin-Opener-Policy: "same-origin"
    # Không có khối cors: SPA và API cùng origin. Khi vắng khóa, Loco mặc định tắt CORS.
    static:
      enable: true
      must_exist: true
      precompressed: false
      folder:
        uri: "/"
        path: "frontend/dist"             # thư mục build Vite được copy vào image (14.1)
      fallback: "frontend/dist/index.html" # route phía client của SPA
    # Ghi chú: khi đã viết khóa của middleware thì phải đặt enable: true tường minh
    # (xem "Config-key-present flips the default" trong middleware catalog của Loco).
    catch_panic:
      enable: true
    request_id:
      enable: true
    remote_ip:
      enable: true
      source: RightmostXForwardedFor
    logger:
      enable: true

workers:
  mode: BackgroundQueue

queue:
  kind: Postgres
  uri: <%= get_env(name="QUEUE_URL") %>
  dangerously_flush: false
  max_connections: <%= get_env(name="QUEUE_MAX_CONNECTIONS", default="5") %>
  num_workers: <%= get_env(name="QUEUE_NUM_WORKERS", default="2") %>
  poll_interval_sec: 1
  reaper:
    age_minutes: 10
  retention:
    completed_days: 7
    cancelled_days: 7
    failed_days: 30

mailer:
  smtp:
    enable: true
    host: <%= get_env(name="MAILER_HOST") %>
    port: <%= get_env(name="MAILER_PORT", default="587") %>
    secure: true
    tls: <%= get_env(name="MAILER_TLS", default="starttls") %>
    auth:
      user: <%= get_env(name="MAILER_USER") %>
      password: <%= get_env(name="MAILER_PASSWORD") %>

database:
  uri: <%= get_env(name="DATABASE_URL") %>
  enable_logging: false
  connect_timeout: 2000
  idle_timeout: 600000
  acquire_timeout: 3000
  min_connections: 1
  max_connections: <%= get_env(name="DB_MAX_CONNECTIONS", default="10") %>
  auto_migrate: <%= get_env(name="DB_AUTO_MIGRATE", default="false") %>
  dangerously_truncate: false
  dangerously_recreate: false

# Object storage riêng tư cho tệp trình bày (4.5). Cần feature storage_aws_s3 của loco-rs.
# Chuỗi rỗng nghĩa là chưa đặt (endpoint rỗng: endpoint mặc định của S3).
storage:
  kind: Aws
  bucket: <%= get_env(name="STORAGE_BUCKET") %>
  region: <%= get_env(name="STORAGE_REGION") %>
  endpoint: <%= get_env(name="STORAGE_ENDPOINT", default="") %>
  access_key_id: <%= get_env(name="STORAGE_ACCESS_KEY_ID") %>
  secret_access_key: <%= get_env(name="STORAGE_SECRET_ACCESS_KEY") %>

auth:
  jwt:
    secret: <%= get_env(name="JWT_SECRET") %>
    expiration: 86400

scheduler:
  output: stdout
  jobs:
    complete_past_events:
      run: "complete_past_events"
      schedule: "run every 10 minutes"
    outbox_sweep:
      run: "outbox_sweep"
      schedule: "run every 1 minute"
    email_notification_sweep:
      run: "email_notification_sweep"
      schedule: "run every 1 minute"
    submission_file_cleanup:           # mới ở v1.3 (Phase M4)
      run: "submission_file_cleanup"
      schedule: "run every 10 minutes"
    purge_history:
      run: "purge_history"
      schedule: "0 0 3 * * * *"

settings:
  frontend_url: <%= get_env(name="FRONTEND_URL") %>
  mail:
    from: <%= get_env(name="MAIL_FROM") %>
    domain: <%= get_env(name="MAIL_DOMAIN") %>
  auth:
    login_max_failed_attempts: 5
    login_lockout_minutes: 15
    email_verification_ttl_hours: 24
    password_reset_ttl_minutes: 30
    email_resend_cooldown_seconds: 60   # so với *_requested_at, không so với *_sent_at
    auth_request_max_age_minutes: 60    # job xác thực cũ hơn mức này kết thúc không gửi
  auth_email:
    # AuthEmailWorker dùng retry của Loco (register_with_retry_policy)
    max_retries: 3              # tổng tối đa 4 lần chạy
    retry_backoff_seconds: 30   # Loco: 30 s, 60 s, 120 s (gấp đôi, tối đa 1 giờ)
    priority: 100
  notifications:
    unsubscribe_token_secret: <%= get_env(name="UNSUBSCRIBE_TOKEN_SECRET") %>
    # Outbox và email thông báo: DB quản lý retry, Loco max_retries = 0 (10.4)
    outbox_max_attempts: 6
    outbox_retry_base_seconds: 60
    outbox_retry_max_seconds: 1800
    outbox_lease_seconds: 300     # > 2 x fanout_statement_timeout_seconds
    fanout_batch_size: 1000
    fanout_statement_timeout_seconds: 60
    email_max_attempts: 5
    email_retry_base_seconds: 60
    email_retry_max_seconds: 3600
    email_claim_lease_seconds: 60     # >= email_prepare_timeout_seconds + 10
    email_prepare_timeout_seconds: 10 # recheck + render
    send_timeout_seconds: 30
    email_persist_margin_seconds: 30  # revalidate gia hạn lease tới send_timeout + margin
    rate_limit_max_wait_seconds: 5    # chờ hạn mức TRƯỚC khi claim; <= 10
    rate_limit_defer_seconds: 30      # hoãn dòng khi không có hạn mức (không tốn lượt)
    requeue_after_seconds: 300    # sweep không enqueue lại dòng đã enqueue gần hơn mức này
    sweep_batch_size: 500
    max_sends_per_second: 10
    outbox_retention_days: 30
    email_retention_days: 180
  submission_files:               # mới ở v1.3 (Phase M4)
    max_size_bytes: 26214400      # 25 MB [Target]; trần cứng của DB là 104857600
    allowed_kinds: [pdf, pptx]
    upload_url_ttl_seconds: 600   # TTL URL PUT ký trước [Target]
    download_url_ttl_seconds: 300 # TTL URL GET ký trước [Target]
    pending_upload_grace_seconds: 3600
    max_upload_inits_per_hour: 5  # số lần khởi tạo tải lên mỗi đơn trong 60 phút [Target]
    ended_file_retention_days: 30 # tệp của đơn bị từ chối, rút, hoặc event bị hủy [Target]
    cleanup_batch_size: 100
    missing_object_reported_as_not_found: true # mặc định tới khi V19 chạy cho chính môi trường này (4.5.9, 11.18.5, 13.4.1)
    storage_public_origin: <%= get_env(name="STORAGE_PUBLIC_ORIGIN") %>
  registrations:
    lock_timeout_ms: 3000
  pagination:
    max_page_size: 100
```

Khác biệt so với tài liệu v1.2: bản v1.2 của ví dụ này còn ghi `password_min_length` và `password_max_length`, nhưng file `config/production.yaml` thực tế trên `main` không có hai khóa đó (các giới hạn nằm trong mã); ví dụ trên theo file thực tế.

#### 13.4.1. Khối `settings.submission_files`

| Khóa | Mặc định [Target] | Khoảng hợp lệ | Ý nghĩa |
|---|---|---|---|
| `max_size_bytes` | `26214400` (25 MB) | 1 đến `104857600` | Kích thước tối đa mỗi tệp. Trần cứng 100 MB nằm ở `ck_speaker_submission_files_sizes`; muốn vượt cần migration |
| `allowed_kinds` | `[pdf, pptx]` | Tập con không rỗng của `pdf`, `pptx` | Loại tệp được chấp nhận ở API-26. Thêm loại mới đòi sửa `ck_speaker_submission_files_kind` và `..._content_type` |
| `upload_url_ttl_seconds` | `600` | 60 đến 3600 | Thời hạn của URL PUT ký trước; cũng là giá trị của `upload_expires_at` |
| `download_url_ttl_seconds` | `300` | 30 đến 900 | Thời hạn của URL GET ký trước |
| `pending_upload_grace_seconds` | `3600` | 0 đến 86400 | Thời gian chờ thêm sau `upload_expires_at` trước khi dòng `pending` chuyển `expired` và trước khi complete bị từ chối (4.5.3) |
| `max_upload_inits_per_hour` | `5` | 1 đến 50 | Số dòng `speaker_submission_files` tối đa được tạo cho một đơn trong 60 phút gần nhất; vượt thì API-26 trả `409 upload_limit_reached` (4.5.3). Vì `upload_url_ttl_seconds` không quá 3600, đây cũng là số URL PUT còn hiệu lực tối đa của một đơn |
| `ended_file_retention_days` | `30` | 1 đến 3650 | Số ngày giữ tệp `active` của đơn bị từ chối hoặc rút, hoặc của event bị hủy, trước khi chuyển `deleted` (Q43) |
| `cleanup_batch_size` | `100` | 1 đến 1000 | Số dòng xử lý mỗi lượt của task `submission_file_cleanup` |
| `missing_object_reported_as_not_found` | `true` | `true`, `false` | `true` khi V19 xác nhận storage của môi trường này trả NotFound cho khóa không tồn tại với khóa ứng dụng theo phương án A (11.18.5); `false` cho phương án dự phòng B. Giá trị mặc định `true` được giữ cho tới khi V19 đã chạy cho **chính môi trường triển khai đó**; chỉ kết quả V19 của môi trường đó mới xác nhận `true` (đạt) hoặc buộc đổi sang `false` (không đạt). Kết quả đạt ở môi trường khác không được tính (MinIO ở dev hoặc CI không thay cho S3 ở staging hay production, và ngược lại). Trước khi V19 của môi trường được ghi nhận, bước 2 của probe không đạt (`check = not_found_semantics`, 4.5.9) là tín hiệu để đặt `false`. Giá trị chỉ đổi mức log của `403` khi `stat` và bước 2 của probe; trong cả hai trường hợp `403` không bao giờ dẫn tới `file_missing` (4.5.9) |
| `storage_public_origin` | từ `STORAGE_PUBLIC_ORIGIN` | origin hợp lệ, không path | Origin của URL ký trước; khớp với CSP và CORS của bucket |

#### 13.4.2. Kiểm tra lúc boot (đích v1.3)

`settings::enforce_production` và kiểm tra trong `after_context` được mở rộng. App từ chối boot (lỗi cấu hình, fatal, log mức `error`, không có response vì chưa phục vụ) khi:

- Production mà `storage.kind` khác `Aws`, hoặc `bucket` hay `region` rỗng, hoặc thiếu `access_key_id` / `secret_access_key`.
- `STORAGE_ENDPOINT` dùng `http://` mà `ALLOW_INSECURE_LOCAL_TRANSPORT` không bật (cùng cơ chế với DB, queue và SMTP trong `src/transport.rs`).
- `storage_public_origin` không phải origin `https` (khi production), có path hoặc không khớp host của `STORAGE_ENDPOINT` trong trường hợp endpoint được đặt.
- Giá trị `submission_files.*` ngoài khoảng ở bảng 13.4.1, hoặc `max_size_bytes > 104857600`.
- Còn khối `server.middlewares.cors` đang bật trong production (SEC-07 của v1.2 yêu cầu origin `https` và khác `*`; đích v1.3 thay bằng "CORS phải tắt").
- `server.middlewares.static` bật mà thư mục hoặc tệp fallback không tồn tại (do `must_exist`); middleware `fallback` của Loco phải tắt khi `static` bật.

Các ràng buộc giữa tham số thông báo đã có (`outbox_lease_seconds > 2 × fanout_statement_timeout_seconds`, `email_claim_lease_seconds >= email_prepare_timeout_seconds + 10`, `email_persist_margin_seconds >= 10`, `rate_limit_max_wait_seconds <= 10`, `*_max_attempts >= 1`) giữ nguyên.

#### 13.4.3. Phục vụ SPA: lưu ý và rủi ro cấu hình

- **Request `/api/*` không tồn tại.** Với `folder.uri: "/"`, Loco đăng ký middleware `static` làm `fallback_service`; một đường dẫn `/api/...` sai chính tả sẽ không khớp route nào và có thể nhận `index.html` kèm `200` thay vì JSON `404 not_found`. Thiết kế yêu cầu app đăng ký một route bắt mọi `/api/{*rest}` trả JSON `not_found` theo shape lỗi chuẩn (12.1), để route tường minh thắng fallback; các route sức khỏe (`/_ping`, `/_health`, `/_readiness`) cũng không được rơi vào fallback. **[Verify V21]**.
- **Header cache.** `static.cache_control` áp một giá trị cho mọi tệp tĩnh, kể cả `index.html`; không phân biệt được tệp có hash trong tên và `index.html`. Thiết kế: để trống `cache_control` ở Loco và để nginx (14.1) đặt `Cache-Control` dài hạn cho `/assets/*` và `no-cache` cho `index.html`.
- **Tệp nhúng vào binary.** Loco có feature `embedded_assets` để nhúng tệp tĩnh vào binary; thiết kế không dùng (copy thư mục build vào image đơn giản hơn và không đổi feature của `loco-rs` cho mục đích này).
- **Development và test không bật `static`.** Dev dùng Vite dev server với proxy `/api` tới `localhost:5150`, nên dev cũng là cùng origin; test không phục vụ SPA.

### 13.5. Khác biệt theo môi trường

| Khóa | Development | Test | Production |
|---|---|---|---|
| `workers.mode` | `BackgroundQueue` (chạy `start --server-and-worker`) hoặc `BackgroundAsync` khi không cần retry | `ForegroundBlocking` (template Loco) | `BackgroundQueue` |
| `queue.uri` | Cùng DB dev | Cùng DB test | `QUEUE_URL` |
| `mailer` | Mailpit `localhost:1025`, `tls: none` | `stub: true` | SES/SMTP, TLS |
| `database.auto_migrate` | `true` | `true` | `false` |
| `database.dangerously_truncate` / `recreate` | `false` | `true` (template Loco) | `false` |
| `database.max_connections` | 5 | ≥ 20 (test concurrency cần nhiều connection) | 10 mỗi process [Target] |
| `auth.jwt.secret` | Giá trị ngẫu nhiên trong file dev (template Loco) | Giá trị cố định trong file test | `JWT_SECRET` |
| `logger.format` | `pretty` | `compact` | `json` |
| `server.middlewares.cors` | Bỏ (Hiện trạng v1.2: `allow_origins: ["http://localhost:3000"]`) | Không có | Bỏ (Hiện trạng v1.2: `FRONTEND_ORIGIN`) |
| `server.middlewares.static` | Tắt; Vite dev server proxy `/api` tới `localhost:5150` | Tắt | Bật, `folder.uri: "/"`, `must_exist: true` |
| CSP `connect-src` | Không áp CSP chặt | Không áp dụng | `'self' <STORAGE_PUBLIC_ORIGIN>` |
| `storage` | `kind: Aws` trỏ MinIO cục bộ (`endpoint: http://localhost:9000`, bucket dev, credential dev); bucket CORS cho origin của Vite dev server | Không có khối (mặc định `Null`); test dịch vụ thay `ctx.storage` bằng một `StoreDriver` giả trong bộ nhớ; test tích hợp dùng MinIO tạm | `kind: Aws`, endpoint và credential từ biến môi trường |
| `settings.frontend_url` | Origin của Vite dev server (mặc định Vite `http://localhost:5173`, Hiện trạng v1.2: `http://localhost:3000`) | Giá trị cố định | `FRONTEND_URL` (cùng origin với API) |
| `settings.submission_files` | Mặc định như production, TTL có thể ngắn hơn để test | Giá trị nhỏ để test nhanh (kích thước tối đa vài KB) | Theo 13.4.1 |
| `scheduler` | Chạy tay khi cần (`cargo loco task submission_file_cleanup`) | Không chạy; test gọi task trực tiếp | Trong worker process |
| `settings.notifications.max_sends_per_second` | 50 | không áp dụng | Theo quota provider |

Ngân sách connection PostgreSQL: `(DB_MAX_CONNECTIONS + QUEUE_MAX_CONNECTIONS) × số process + kết nối cho migration/admin` phải nhỏ hơn `max_connections` của server. Process API cũng mở pool queue (để enqueue), nên đặt `QUEUE_MAX_CONNECTIONS` nhỏ (2–3) cho API. Tải lên và tải xuống tệp không đi qua API nên không làm tăng nhu cầu connection hay băng thông của process API.

**[Verify]** trước khi dùng:

- Template `get_env` trong chuỗi YAML của CSP và trong khối `storage:` (kể cả `default=""`) render đúng (V22).
- `presign_put` và `presign_get` hoạt động với MinIO (endpoint path-style, host trình duyệt truy cập được trong chữ ký) và S3, với `Content-Type` được ký (V18).
- Middleware `static` với `folder.uri: "/"` không che `/api/*` và các route sức khỏe (V21).
- Cú pháp `schedule` tiếng Anh `run every 1 minute` và cron 7 trường được scheduler chấp nhận (`cargo loco scheduler --list`).
- `password_reset_ttl_minutes` hiện là hằng số `RESET_TOKEN_EXPIRATION_MIN` trong model starter; cần sửa model để đọc từ settings.
- App kiểm tra lúc boot (`after_context`) các ràng buộc giữa tham số (13.4.2); sai thì không boot.

---

## 14. Deployment Architecture

**Hiện trạng v1.2.** Phase 6 WS-A đã dựng trên `main` một mô hình triển khai cho máy ảo trung lập về nền tảng (Q8 đã quyết): `Dockerfile` một image, `deploy/docker-compose.prod.yml` với các service `postgres` (image riêng có TLS và vai trò `app_owner`, `app_runtime`, `app_queue`), `migrate`, `db-grants` (`harden.sql`), `doctor`, `api`, `worker`, `proxy` (nginx) và `mailpit` chỉ cho profile cục bộ; `deploy/release.sh`, `smoke.sh`, `backup.sh`, `restore.sh`. Image chưa chứa SPA (chưa có mã frontend), chưa có object storage, CORS của API còn bật cho `FRONTEND_ORIGIN`. Bản v1.2 của mục này còn mô tả frontend trên CDN hoặc Next.js ở nền tảng riêng với hai domain `app.example.com`/`api.example.com`; mô tả đó **đã bỏ**. **Đích v1.3** như dưới đây. **Chuyển đổi.** Storage và CSP ở M4; SPA, `static` middleware và gỡ CORS của API ở release đầu tiên đưa SPA vào image; các sản phẩm Phase 6 được đánh giá lại ở P6-R (16.3.10, 16.5).

### 14.1. Mô hình MVP

- **Một Docker image** chứa binary `event_platform-cli`, thư mục `config/` và bản build của SPA (`frontend/dist`, tạo bởi bước build Vite trong `Dockerfile`). Template email được nhúng vào binary bằng `include_dir!` nên không cần copy thư mục `src/mailers`.
- **Hai loại container** chạy cùng image với lệnh khác nhau:
  - `api`: `event_platform-cli start` (server only), 1–2 bản sao; phục vụ SPA bằng `static` middleware và `/api/v1` trên **cùng origin**.
  - `worker`: `event_platform-cli start --worker --scheduler` (worker + scheduler), **1 bản sao**.
- **PostgreSQL**: container Postgres của compose production (Phase 6) hoặc dịch vụ managed tương đương, có backup và PITR.
- **Object storage**: bucket S3-compatible riêng tư cho tệp trình bày. Development dùng MinIO trong `docker-compose.yml`; production dùng S3 hoặc dịch vụ tương thích. Thiết kế không cố định tài khoản AWS, Region hay nhà cung cấp; endpoint và credential đến từ biến môi trường `STORAGE_*` (13.3). MinIO không nằm trên đường production.
- **Email**: Amazon SES qua SMTP, hoặc SMTP provider khác.
- **Reverse proxy** (nginx của Phase 6): TLS termination, rate limit theo IP, health check `/_readiness`, chuyển mọi đường dẫn của origin ứng dụng tới `api`; `Cache-Control` dài cho `/assets/*` có hash, `no-cache` cho `index.html` (13.4.3).
- **Một origin công khai** cho ứng dụng, ví dụ `https://app.example.com`: `/` và các route phía client của SPA, `/assets/*`, `/api/v1/*`. `FRONTEND_URL` bằng origin này. Origin của object storage (`STORAGE_PUBLIC_ORIGIN`, ví dụ `https://files.example.com`) là origin thứ hai, chỉ nhận `PUT`/`GET` bằng URL ký trước; nó không phục vụ SPA và không nhận JWT.
- Không có frontend host riêng, không có CDN ở origin khác cho SPA, API không bật CORS (ADR-024). Phương án Next.js hoặc frontend khác origin của v1.2 đã bỏ.

Nền tảng chạy container là máy ảo trung lập với Docker Compose (Q8 đã quyết, 18.0). Thiết kế không cần Kubernetes.

### 14.2. Deployment Diagram

```mermaid
flowchart TB
    user["Người dùng (trình duyệt)"]
    dns["DNS"]

    subgraph runtime["Máy ảo: Docker Compose production"]
        proxy["proxy (nginx)<br/>HTTPS :443, HSTS, IP rate limit<br/>app.example.com"]
        api1["api 1<br/>event_platform-cli start<br/>SPA tĩnh + /api/v1"]
        api2["api 2 (tùy chọn)<br/>event_platform-cli start"]
        worker["worker x1<br/>event_platform-cli start --worker --scheduler"]
        migrate["migrate (one-off)<br/>event_platform-cli db migrate"]
        pg[("postgres<br/>TLS, vai trò app_owner/app_runtime/app_queue")]
    end

    subgraph external["Dịch vụ bên ngoài"]
        obj[("Object storage S3-compatible<br/>bucket riêng tư<br/>files.example.com")]
        ses["Amazon SES (SMTP interface)<br/>hoặc SMTP provider"]
        secrets["Secret / env file"]
        logs["Log aggregation<br/>(stdout JSON)"]
    end

    user --> dns
    user -->|"HTTPS cùng origin"| proxy
    user -->|"HTTPS PUT/GET URL ký trước"| obj
    proxy -->|"HTTP nội bộ :5150"| api1
    proxy -->|"HTTP nội bộ :5150"| api2
    api1 --> pg
    api2 --> pg
    worker --> pg
    migrate --> pg
    api1 -.->|"ký URL, stat"| obj
    api2 -.->|"ký URL, stat"| obj
    worker -.->|"delete khi dọn dẹp"| obj
    worker -->|"SMTP 587 STARTTLS"| ses
    secrets -.->|"env khi khởi động"| api1
    secrets -.-> api2
    secrets -.-> worker
    api1 -.-> logs
    api2 -.-> logs
    worker -.-> logs
```

### 14.3. API và worker: chung hay tách process

| Tiêu chí | Chung (`start --server-and-worker` hoặc `--all`) | Tách (`start` và `start --worker --scheduler`) |
|---|---|---|
| Số container | 1 | 2 |
| Cô lập tài nguyên | Fan-out lớn dùng CPU/connection của API | Fan-out không ảnh hưởng latency API |
| Scale | API và worker scale cùng nhau | Scale độc lập |
| Deploy | Khởi động lại API làm gián đoạn job đang chạy | Deploy API không đụng worker |
| Scheduler | Mỗi bản sao API đều chạy scheduler nếu dùng `--all` → task chạy trùng | Scheduler ở một chỗ |
| Chi phí | Thấp hơn | Thêm một container nhỏ |

**Quyết định**: development chạy chung (`cargo loco start --all` để có scheduler, hoặc `--server-and-worker` rồi gọi task bằng tay); production **tách** process (đã hiện thực ở Phase 6). Lý do chính: scheduler chỉ nên chạy một bản sao, và fan-out email không được cạnh tranh tài nguyên với request người dùng. Các task đều idempotent, nên nếu lỡ chạy trùng scheduler thì chỉ tốn tài nguyên, không sai dữ liệu.

### 14.4. Scheduler

- Chạy trong container `worker` bằng `--scheduler` [Loco]. Mỗi lần chạy, scheduler tạo **subprocess** gọi task, kế thừa `LOCO_ENV` [Loco], nên mỗi lần chạy có chi phí khởi động app và mở connection. Với `outbox_sweep` và `email_notification_sweep` chạy mỗi phút, đó là hai subprocess mỗi phút; `complete_past_events` và `submission_file_cleanup` mỗi 10 phút; tính vào ngân sách connection (13.5).
- Nếu scheduler ngừng chạy, outbox/email bị kẹt chỉ được phục hồi khi scheduler chạy lại; cảnh báo "lease hết hạn chưa được nhận lại" (10.10) phát hiện tình trạng này. Tệp `pending` bỏ dở và object chờ xóa cũng chỉ được dọn khi scheduler chạy lại (không ảnh hưởng tính đúng: tệp không `active` không bao giờ tải được).
- Khi cần nhiều bản sao worker, tách scheduler ra container riêng (`event_platform-cli scheduler`) với đúng một bản sao, các worker còn lại chạy `start --worker`.

### 14.5. Local development

`docker-compose.yml` cho hạ tầng phụ thuộc; backend chạy trên máy dev bằng `cargo loco start --all`, SPA chạy bằng Vite dev server và **proxy `/api` tới `http://localhost:5150`**, nên trình duyệt chỉ thấy một origin (`http://localhost:5173`) và API không cần CORS ở cả môi trường dev (8.11.1). Đoạn dưới là đích v1.3; `docker-compose.yml` trên `main` hiện có Postgres và Mailpit, MinIO được thêm ở M4.

```yaml
services:
  postgres:
    image: postgres:17
    environment:
      POSTGRES_USER: loco
      POSTGRES_PASSWORD: loco     # chỉ dùng local
      POSTGRES_DB: event_platform_development
    ports: ["5432:5432"]
    volumes: ["pgdata:/var/lib/postgresql/data"]
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U loco"]
      interval: 5s
      retries: 10

  mailpit:
    image: axllent/mailpit
    ports: ["1025:1025", "8025:8025"]   # SMTP và web UI xem email

  minio:                               # [v1.3, M4] object storage S3-compatible cho dev
    image: minio/minio
    command: ["server", "/data", "--console-address", ":9001"]
    environment:
      MINIO_ROOT_USER: minio           # chỉ dùng local
      MINIO_ROOT_PASSWORD: minio-local-only
    ports: ["9000:9000", "9001:9001"]  # S3 API (trình duyệt phải tới được, V18) và console
    volumes: ["miniodata:/data"]

volumes:
  pgdata: {}
  miniodata: {}
```

Bucket dev, CORS phía bucket (origin `http://localhost:5173`) và credential chỉ có quyền trên tiền tố `submission-files/` được tạo bằng script khởi tạo (ví dụ `mc`) ở M4. Host trong URL ký trước phải là host mà trình duyệt tới được (`STORAGE_PUBLIC_ORIGIN`, ví dụ `http://localhost:9000`) vì host là một phần của chữ ký (V18, 13.3). Database `_test` cho `cargo test` tạo thêm trong cùng container Postgres (script init hoặc `cargo loco db create` với `LOCO_ENV=test`).

### 14.6. Quy trình release

Quy trình đã hiện thực ở `deploy/release.sh` (Phase 6):

1. Build image (backend và, khi có, SPA), gắn tag theo commit SHA, quét lỗ hổng.
2. Chạy container one-off: `event_platform-cli db migrate` với role `app_owner` (`LOCO_ENV=production`), rồi áp `deploy/postgres/harden.sql` (cấp quyền theo 11.15).
3. Chạy `event_platform-cli doctor --environment production` [Loco] trong môi trường đích.
4. Deploy `worker` (dừng nhận job, xử lý xong job đang chạy, khởi động bản mới).
5. Deploy `api`; proxy chỉ chuyển traffic khi `/_readiness` trả `200`.
6. Smoke test: `/_ping`, đăng nhập, liệt kê event; từ v1.3 thêm tải `index.html` của SPA, chương trình công khai (API-16) và (từ M4) khởi tạo/hoàn tất một tệp thử, cùng một lần chạy tay `event_platform-cli task submission_file_cleanup` để probe quyền storage (4.5.9); `storage_probe_failed` làm release không đạt.

Migration mặc định phải tương thích ngược với bản code đang chạy (expand → migrate → contract). **Ngoại lệ của chuyển đổi v1.3:** M1 (đổi tên bảng), M2 (backfill từ `events.speaker_id`, không được chạy song song với binary M1 còn ghi cột này), M3 (thay `ck_users_role`) và M5 (xóa cột) chạy khi API và worker đã dừng; mỗi phase M được sao lưu (`pg_dump`, và từ M4 cả bucket) trước khi migrate. Bảng tương thích từng phase, điểm quay lại và đường phục hồi ở 16.3.8 và 16.3.9.

### 14.7. HTTPS, lưu trữ, backup

| Mục | Thiết kế |
|---|---|
| HTTPS | Proxy giữ chứng chỉ của origin ứng dụng (Let's Encrypt hoặc certificate manager); origin của object storage cũng phải là HTTPS ở production (CSP `connect-src` chỉ liệt kê origin `https`, 13.4.2). HSTS `max-age` ≥ 6 tháng sau khi ổn định. |
| Persistent storage | PostgreSQL (dữ liệu nghiệp vụ, metadata tệp, queue) và object storage (byte của tệp trình bày). Container stateless, không ghi file (log ra stdout, không bật `logger.file_appender`); tệp tải lên không bao giờ nằm trên đĩa của container. |
| Backup DB | Snapshot tự động hằng ngày + PITR, giữ 14 ngày [Target]; `deploy/backup.sh` của Phase 6 cho `pg_dump`. |
| Backup object storage | Versioning hoặc sao chép hằng ngày của bucket sang vị trí khác, giữ ít nhất bằng thời gian giữ backup DB [Target]; thực hiện ở P6-R (16.5). Object của tệp đã kết thúc có thể bị xóa bởi cleanup trước khi bản sao lưu cũ hết hạn, nên khôi phục DB về thời điểm cũ có thể gặp dòng `active` thiếu object (phát hiện bằng 19.3.2). |
| Khôi phục | Quy trình ở 3.9, 4.5.10 và 12.5; diễn tập mỗi quý gồm cả object storage. |

### 14.8. Hướng mở rộng khi tải tăng

Theo thứ tự, chỉ khi số liệu đo được yêu cầu:

1. Tăng tài nguyên DB, tối ưu index, tăng `num_workers`.
2. Thêm bản sao API; thêm worker (tách scheduler như 14.4).
3. Read replica cho truy vấn danh sách công khai và chương trình công khai.
4. Chuyển queue sang Redis (ADR-009) nếu queue Postgres gây tải đáng kể.
5. Tách module notification thành service riêng (ADR-010).

Phục vụ SPA qua CDN **cùng origin** (CDN đứng trước proxy cho `/assets/*`) là tối ưu khả thi về sau mà không đổi ADR-024; SPA trên origin khác thì không.

---

## 15. Testing Strategy

**Hiện trạng v1.2.** Bộ test trên `main` (sau các bản sửa Phase 6 WS-D) gồm 133 unit test (1 test bị `ignore`) và 465 integration test, tất cả đều qua (`.agents/tasks/phase6/verification-notes.md`, "ws-D app fixes"). Bộ test mã hóa mô hình Speaker toàn cục của v1.2: helper `create_speaker`, `make_speaker`, `insert_event(.., speaker_id, ..)`, `valid_application_body` trong `tests/support/mod.rs`, và hơn một nửa số file test tham chiếu `speaker_id`, `speaker_applications`, `speaker_profiles` hoặc `event_registrations` (15.7 liệt kê từng file).

**Đích v1.3.** Mục này là **đặc tả test** cho kiến trúc đích; chưa có test nào trong số các họ TC-EVT, TC-PART, TC-SUB, TC-REV, TC-FILE, TC-PRG, TC-NOTI, TC-ROLE, TC-MIG được viết. Mỗi phase M1 đến M5 (16.4) chỉ được coi là xong khi các test của nó (15.7, cột Phase) qua và bộ test hồi quy (15.3.2, 15.4, 15.4.1) vẫn xanh với assertion không đổi.

**Chuyển đổi.** Việc viết lại test đi cùng từng phase, không dồn về cuối: mỗi phase thay những test mà nó làm mất hiệu lực trong cùng release (15.7). Không được tắt (`#[ignore]`) hay xóa test cũ mà chưa có test thay thế được ghi trong 15.7.

### 15.1. Nguyên tắc và công cụ

- Test chạy trên **PostgreSQL thật** (database `_test`), không mock DB. Tính đúng đắn của hệ thống nằm ở khóa, constraint, transaction, những thứ mock không kiểm tra được.
- Công cụ [Loco]: `loco_rs::testing::prelude` (`boot_test::<App>()`, `request::<App, _, _>`), `serial_test` (`#[serial]`), snapshot `insta` với filter dọn dữ liệu động (`cleanup_email()`), `mailer.stub: true` + `ctx.mailer.unwrap().deliveries()`.
- Config test của Loco: `workers.mode: ForegroundBlocking`, `dangerously_truncate: true`, `dangerously_recreate: true` [Loco template]. Hệ quả:
  - `perform_later` chạy job ngay trong lời gọi → test luồng end-to-end đơn giản.
  - `ForegroundBlocking` phù hợp để kiểm thử **business logic, trạng thái DB, điều kiện retry (`attempts`, `available_at`, lease, thế hệ) và retry do scheduler điều khiển** của `OutboxDispatchWorker`, `SendEmailNotificationWorker` (10.4) và logic kiểm tra thế hệ của `AuthEmailWorker`: gọi `worker.perform(args)`, kiểm tra bản ghi, rồi "cho thời gian trôi" bằng `UPDATE ... SET available_at = now()` hoặc `lease_expires_at = now() - interval '1 second'` và chạy task sweep.
  - `ForegroundBlocking` **không** đi qua `pg_loco_queue`: không có dequeue, `run_at`, `attempts` của queue, retry policy, reaper hay unique key. Không test nào chạy ở chế độ này được coi là đã xác minh cơ chế queue của production.
  - Retry tự động của Loco (dùng cho `AuthEmailWorker`) chỉ kiểm thử được ở `BackgroundQueue` thật: bộ test tích hợp riêng với `config/test_queue.yaml` (`LOCO_ENV=test_queue`), worker loop thật, backoff rút ngắn, kiểm tra `run_at`, `attempts`, `status` sau mỗi lần thất bại (TC-QUEUE-RETRY-01). Cùng harness dùng cho hành vi phụ thuộc queue khác: unique key theo thế hệ (TC-AUTH-STALE-02 (b)), reaper (TC-AUTH-STALE-04), enqueue lỗi (TC-OBX-02).
  - Test "chèn lỗi" (worker chết giữa chừng, mất lease) dùng hàm service cấp thấp đã được tách sẵn (`claim`, `fan_out_batch`, `complete`) để dừng ở đúng bước, không cần hook đặc biệt trong code production.
- Test concurrency cần `database.max_connections` ≥ số task song song + 2 trong `config/test.yaml`.
- **Quy ước fixture của v1.3 (Đích).** Mọi test mới dùng cùng bộ tên sau, để các bảng ở 15.3 ngắn gọn: `admin`, `admin2` (role `admin`, `active`); `u1`, `u2`, ... (role `user`, `active`, đã xác minh); `E`, `A`, `B` (event `published`, `capacity = 10`, `speaker_applications_enabled = true`, `max_speakers` NULL, `starts_at` = now + 7 ngày, các hạn NULL, 0 bản ghi tham gia); `D` (event `draft`); "đơn" nghĩa là một dòng `speaker_submissions` cùng bản ghi `event_participations` loại `speaker`; "nộp đơn" là `POST /api/v1/events/{event_id}/speaker-submissions` (API-21) với body tối thiểu `{ "topic_title": "Rust in production" }`; "duyệt", "từ chối" là API-40, API-41 bằng `admin`. Fixture tạo dữ liệu qua helper SQL (như `insert_event` ở v1.2) khi không phải thứ đang được kiểm thử, và qua API khi test chính luồng đó.
- **Test tệp trình bày (Đích).** Tách làm hai mức, theo cùng tinh thần "bằng chứng" của 15.4.1:
  - Logic nghiệp vụ (trạng thái tệp, kiểm tra kích thước và chữ ký, thay thế, dọn dẹp, retention) chạy với driver storage trong bộ nhớ của Loco (`storage::drivers::mem`); bước "trình duyệt `PUT`" được mô phỏng bằng ghi trực tiếp vào storage tại `object_key` của dòng `pending`. **[Verify V18, V19, V23]** driver bộ nhớ hỗ trợ `stat` và `download_stream` đúng như S3; nếu không, mọi test tệp chạy trên MinIO.
  - Hành vi chỉ có ở storage thật (URL ký trước hết hạn, `Content-Type` được ký, không thể `GET` object không có chữ ký, chữ ký không lọt vào log) chạy trên **MinIO** trong CI (service container) với `upload_url_ttl_seconds` và `download_url_ttl_seconds` rút ngắn (2 giây) trong config test. Các test này được đánh dấu "Storage" ở cột Bằng chứng và là điều kiện của M4 (16.4).
  - Thời gian trôi bằng cách `UPDATE` các cột `upload_expires_at`, `ended_at`, `reviewed_at`, `events.cancelled_at` về quá khứ, không `sleep` dài, trừ test hết hạn URL thật trên MinIO.
- **Test migration dữ liệu (Chuyển đổi).** Họ TC-MIG chạy trên một DB riêng (không phải DB `_test` bị truncate), dùng `Migrator::up(db, Some(n))` để dừng ở từng bước: nạp **fixture dữ liệu v1.2** bằng SQL (đủ tài khoản Speaker, đơn Speaker, hồ sơ, event có và không có `speaker_id`, đăng ký ở mọi trạng thái, outbox và email), chạy bước M kế tiếp, rồi assert. Chúng chạy `#[serial]`, không dùng `dangerously_recreate` và là điều kiện ra của từng phase M. **[Verify V24]**.

### 15.2. Các loại test

| Loại | Phạm vi | Ví dụ | Vị trí |
|---|---|---|---|
| Unit | Hàm thuần: policy `authz`, chuyển trạng thái đơn và tệp, phân loại lỗi SMTP, sinh/kiểm tra token unsubscribe, parse sort/filter, kiểm tra tên và chữ ký tệp | `can_review_submission` với mọi tổ hợp vai trò, trạng thái, người nộp trùng Admin | `src/**` (`#[cfg(test)]`) |
| Integration (service + DB) | Service với DB thật | Đăng ký tham dự trả `event_full` khi hết chỗ; duyệt vượt `max_speakers` trả `speaker_limit_reached` | `tests/services` |
| API | HTTP qua `request::<App>` | Status code, body lỗi, header `Location`, `ListResponse` của chương trình công khai | `tests/requests` |
| Database transaction | Rollback giữ nguyên dữ liệu, constraint chặn dữ liệu sai | Insert trực tiếp vi phạm `ck_events_registered_count_range`, `uq_event_participations_active`, `ck_speaker_submission_files_status` bị từ chối | `tests/models` |
| Authentication | Login, token hết hạn, token sai chữ ký, `token_version` lệch, user bị khóa | Token cũ sau reset mật khẩu → `401` | `tests/requests/auth` |
| Authorization | Ma trận 7.13 | Mỗi ô ❌ trong ma trận có ít nhất một test (TC-AZ-*, TC-ROLE-*) | `tests/requests/authz` |
| Worker | `perform` với từng nhánh | Bản ghi `sent` không bị gửi lại | `tests/workers` |
| Email | Nội dung, người nhận, escaping, link | Template với `title = "<script>"` được escape; template không có thông tin Speaker | `tests/workers`, snapshot |
| Concurrency | Nhiều task tokio song song, mỗi task một connection | 15.3.2 (TC-CON), 15.3.5 (TC-PART, TC-REV), 15.4 (TC-LEASE, TC-PUB-CON-01) | `tests/services` |
| Failure/retry | Lỗi giả lập ở SMTP, enqueue, DB, storage; worker dừng giữa chừng; mất lease | 15.4 (TC-FAN, TC-RETRY, TC-LEASE, TC-AUTHMAIL), TC-FILE-09 (storage lỗi khi xóa), TC-FILE-18 (lỗi `stat`, thiếu `content_length`, lỗi ký URL và probe) | `tests/workers`, `tests/services` |
| Storage (Đích) | Presigned URL, kích thước, chữ ký, dọn dẹp | TC-FILE-* | `tests/requests`, `tests/tasks`, MinIO ở CI |
| Migration dữ liệu (Chuyển đổi) | Từng bước M1 đến M5 trên fixture v1.2; migrate từ rỗng; so schema | TC-MIG-* | `tests/migration` |
| Cổng kiểm tra tĩnh | Không còn ký hiệu của mô hình cũ; danh sách route khớp catalog | TC-ROLE-02, TC-ROLE-04 | CI |

### 15.3. Test case bắt buộc

#### 15.3.1. Bản đồ họ test

| Họ | Nội dung | So với v1.2 | Phase phải qua (16.4) |
|---|---|---|---|
| TC-AUTH-*, TC-AUTHMAIL-*, TC-AUTH-STALE-*, TC-QUEUE-RETRY-01 | Xác thực, email xác thực, thế hệ yêu cầu, retry của Loco | Giữ nguyên | Mọi phase (hồi quy) |
| TC-CON-01..05 | Đăng ký tham dự đồng thời, sức chứa | Giữ; đổi tên bảng và fixture | M1 trở đi (hồi quy) |
| TC-PUB-01, 03, 04, TC-PUB-CON-01 | Publish idempotent, một outbox | Giữ; người gọi là Admin, đường dẫn API-34 | M2 trở đi |
| TC-OBX-*, TC-WRK-*, TC-MAIL-*, TC-FAN-*, TC-FAN-BOUND-01, TC-RETRY-*, TC-LEASE-*, TC-EMAIL-LEASE-* | Outbox, worker, fan-out, retry, lease | Giữ; chỉ đổi fixture (15.7) | Mọi phase (hồi quy, TC-NOTI-03) |
| TC-AZ-07, TC-AZ-09 | Hủy đăng ký của người khác; Admin khóa Admin | Giữ | M1 trở đi |
| TC-AZ-01..06, TC-AZ-08 | Phân quyền theo mô hình mới | **Viết lại** (15.3.3) | M2 (TC-AZ-04: M3) |
| TC-EVT-nn | Quản lý event chỉ Admin, publish không cần Speaker, cấu hình hạn và giới hạn | Mới | M2 (TC-EVT-04: M3) |
| TC-PART-nn | Một loại tham gia mỗi người mỗi event, chuyển loại, tranh suất cuối | Mới | M1 (mức DB và Attendee), M3 (mức API) |
| TC-SUB-nn | Nộp, sửa, rút đơn trình bày | Mới | M3 |
| TC-REV-nn | Duyệt, từ chối, giới hạn Speaker, đồng thời | Mới | M3 |
| TC-FILE-nn | Tệp trình bày, presigned URL, dọn dẹp | Mới | M4 |
| TC-PRG-nn | Chương trình công khai | Mới | M3 |
| TC-NOTI-nn | Thông báo sau khi bỏ Speaker khỏi template; hồi quy | Mới | M2 (TC-NOTI-01, 03, 04), M3 (TC-NOTI-02) |
| TC-ROLE-nn | Không còn quyền Speaker toàn cục | Mới | M3 (TC-ROLE-04: M2, M3 và M5 theo từng mức) |
| TC-MIG-nn | Chuyển đổi dữ liệu v1.2 sang v1.3 | Mới | M1 đến M5, mỗi test ở phase tương ứng |
| TC-SPK-01, TC-SPK-02, TC-SPK-CON-01 | Đơn Speaker toàn cục | **Gỡ** (15.7) | Gỡ cùng M3 |

Quy ước cho test đồng thời: `503 service_unavailable` do `lock_timeout` (`Retry-After: 1`) được chấp nhận ở mọi nhánh, nhưng không được có `500`, không có SQLSTATE `40P01` (deadlock), và trạng thái cuối phải thỏa các database assertion. Test đua dùng `Barrier` và độ lệch nhỏ như đã làm ở Phase 3 (HANDOFF §2.4): đo độ chồng lấn, chỉ khẳng định các trạng thái cuối hợp lệ, không khẳng định rằng cả hai nhánh phải xảy ra; mỗi khóa được chứng minh bằng một test xác định riêng (`blocked_then` + `pg_blocking_pids`).

#### 15.3.2. Test giữ nguyên từ v1.2 (hồi quy)

Các test dưới đây đã qua ở v1.2 và phải qua với assertion không đổi ở mọi phase; chỉ fixture và tên bảng đổi theo 15.7. Cột "Kỳ vọng" gồm cả database assertion, như ở v1.2.

| ID | Tình huống | Chuẩn bị | Thực hiện | Kỳ vọng |
|---|---|---|---|---|
| TC-CON-01 | Nhiều người cùng đăng ký suất cuối | Event `published`, `capacity = 10`, `registered_count = 9`; 50 user | 50 task chờ `tokio::sync::Barrier` rồi cùng gọi hàm đăng ký tham dự của service (`registrations::register` ở v1.2; API-17) | Đúng 1 thành công, 49 `event_full` (hoặc một số `service_unavailable` nếu lock timeout, không có lỗi khác); `registered_count = 10`; `COUNT(event_participations WHERE participation_type = 'attendee' AND status = 'registered') = 10` |
| TC-CON-02 | Sức chứa lớn, nhiều người | `capacity = 100`, 300 user | 300 task song song | Đúng 100 thành công; bất biến counter = count |
| TC-CON-03 | Một người gửi nhiều request đồng thời | 1 user, event còn chỗ | 20 task cùng user | Đúng 1 `201`, 19 `already_registered`; 1 dòng `attendee` trong `event_participations`; counter tăng 1 |
| TC-CON-04 | Đăng ký và hủy xen kẽ | Event gần đầy, nhiều user đã đăng ký | Song song: N task đăng ký, M task hủy | Không deadlock (không có `40P01`); counter = count; không vượt capacity |
| TC-CON-05 | Sửa capacity trong lúc đăng ký | `capacity = 10`, 8 đã đăng ký | Song song: giảm capacity xuống 8 và 5 task đăng ký | Hoặc capacity giảm thành công và mọi đăng ký sau đó `event_full`, hoặc capacity bị từ chối `capacity_below_registrations`; không có trạng thái vi phạm CHECK |
| TC-PUB-01 | Publish nhiều lần tuần tự | Event `draft` | `admin` gọi publish (API-34) 3 lần | Lần 1 `200` published; lần 2, 3 `200`, `published_at` không đổi; đúng 1 dòng `outbox_events` |
| TC-PUB-03 | Publish event đã hủy | Event `cancelled` | Publish | `409 invalid_state_transition`; không có outbox mới |
| TC-PUB-04 | Draft không bao giờ sinh email | Event `draft`, user đã opt-in | `admin` tạo và sửa event (API-31, API-32); chạy `outbox_sweep` | Không có `outbox_events`, `email_notifications`, delivery stub rỗng |
| TC-WRK-01 | Worker xử lý lại cùng một email job | Bản ghi `email_notifications` đã `sent` | Gọi `SendEmailNotificationWorker.perform` lần nữa | `Ok(())`; không có delivery mới; `attempts` không đổi |
| TC-WRK-02 | Hai worker cùng một bản ghi | Bản ghi `pending`, `available_at <= now()` | 2 task gọi `perform` đồng thời | Đúng một claim trả dòng, task kia no-op; đúng 1 delivery; bản ghi `sent`; `attempts = 1`; `lease_token` NULL |
| TC-WRK-03 | Fan-out chạy lại | Xem TC-FAN-02, TC-FAN-03 (15.4) | | |
| TC-WRK-04 | Bản ghi kẹt `sending` | `status = sending`, `lease_expires_at` trong quá khứ, `attempts = 1`, `send_started_at` NULL | Chạy `email_notification_sweep` rồi worker | Sweep đặt `queued_at`; worker claim lại (`attempts = 2`, `lease_token` mới) và `sent`. Trường hợp có `send_started_at` xem TC-EMAIL-LEASE-04 |
| TC-OBX-01 | DB commit thành công nhưng enqueue lỗi | Dùng điểm tách `events::publish_in_tx` (commit) và bỏ qua bước enqueue sau commit, mô phỏng enqueue thất bại | Kiểm tra DB; chạy task `outbox_sweep` | Sau commit: event `published`, outbox `pending`, chưa có email. Sau sweep (ForegroundBlocking): outbox `processed`, có `email_notifications` cho người đủ điều kiện |
| TC-OBX-02 | Lỗi enqueue không làm hỏng response | Cấu hình test làm `perform_later_unique` trả lỗi (ví dụ chạy `BackgroundQueue` với queue URI không kết nối được) | Gọi API publish | `200`; log `warn`; outbox `pending` |
| TC-MAIL-01 | Email provider timeout | Fake SMTP server trong test: chấp nhận TCP, không trả lời; `send_timeout = 1s` | `perform` | Trả `Ok(())`; bản ghi `pending`, `last_error_code = timeout`, `attempts = 1`, `available_at` ≈ `now() + 60 s`, lease NULL, `queued_at` NULL, `send_started_at` **khác NULL** (kết quả không xác định) |
| TC-MAIL-02 | Timeout lặp tới hết lượt | Như trên, `attempts = email_max_attempts - 1`, `available_at <= now()` | `perform` | Trả `Ok(())`; bản ghi `failed`, `failed_at` có giá trị, `attempts = email_max_attempts`; sweep sau đó không chọn bản ghi |
| TC-MAIL-03 | Lỗi vĩnh viễn | Fake SMTP trả `550` | `perform` | `Ok(())`; `failed`, `smtp_permanent`; không retry |
| TC-MAIL-04 | Lỗi tạm thời rồi thành công | Fake SMTP trả `451` lần đầu, `250` lần sau | `perform`; đặt `available_at = now()`; `perform` lần nữa | Lần 1 `Ok`, `pending`, `available_at` trong tương lai; lần 2 `sent`, `attempts = 2` |
| TC-MAIL-05 | User tắt nhận email sau fan-out | Bản ghi `pending`; tắt preference | `perform` | `skipped`, `opted_out`; không delivery |
| TC-MAIL-06 | Event bị hủy sau fan-out | Bản ghi `pending`; hủy event | `perform` | `skipped`, `event_not_published` |
| TC-MAIL-07 | Escaping | Event `title = "<script>alert(1)</script>"` | Render `html.t` | HTML chứa `&lt;script&gt;` |
| TC-AZ-07 | Hủy đăng ký của người khác | Registration của B | A gọi cancel | `404`; đăng ký của B không đổi |
| TC-AZ-09 | Admin khóa admin khác / chính mình | 2 admin | `POST /admin/users/{id}/suspend` | `403` |
| TC-AUTH-01 | Đăng nhập khi chưa xác minh | User mới | Login đúng mật khẩu | `403 email_not_verified` |
| TC-AUTH-02 | Khóa tạm sau 5 lần sai | — | 5 lần sai, lần 6 đúng | Lần 6 `401 invalid_credentials`; sau 15 phút (dùng thời gian giả hoặc chỉnh `locked_until`) đăng nhập được |
| TC-AUTH-03 | Token cũ sau reset mật khẩu | Có token | Reset mật khẩu | Token cũ `401` |
| TC-AUTH-04 | Token xác minh hết hạn | `email_verification_sent_at` 25 giờ trước | Verify | `400 invalid_token` |
| TC-AUTH-05 | Không lộ email tồn tại | Email đã tồn tại và chưa tồn tại | Register, forgot, resend | Response giống hệt nhau (status, body) |

Test TC-PUB-02 của bản v1.0 (publish đồng thời) được thay bằng TC-PUB-CON-01 ở 15.4 (đã đổi người gọi thành Admin).

#### 15.3.3. Test viết lại: phân quyền (TC-AZ)

Ma trận phân quyền v1.2 gắn với Speaker sở hữu event. Ở v1.3 các id TC-AZ-01..06 và TC-AZ-08 được giữ lại để truy vết nhưng đổi nội dung theo policy mới (7.10, 7.13). Cột "Thay cho" ghi test v1.2 mà nó thay thế.

| ID | Tình huống (thay cho) | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-AZ-01 | Người dùng thường không quản lý được event (thay cho: Speaker chưa được duyệt cố tạo event) | `u1` (role `user`, chưa tham gia event nào); `D` (draft); `E` | `u1` gọi API-31 (tạo, body hợp lệ), API-32 (sửa `D`), API-33 (xóa `D`), API-34 (publish `D`), API-35 (hủy `E`), API-36 (danh sách người tham dự `E`), API-30 (danh sách mọi event) | Mọi lời gọi `403 forbidden` (`RequireAdmin`); body đúng shape `ErrorDetail`, không lộ dữ liệu event | `COUNT(events)` không đổi; `D` vẫn `draft`, `published_at` NULL; `E` vẫn `published`; `COUNT(outbox_events) = 0` |
| TC-AZ-02 | Speaker của event cũng không quản lý được event (thay cho: Speaker bị từ chối tạo event) | `u1` có đơn `approved` ở `E`; `u2` có đơn `rejected` ở `E`; role của cả hai là `user` | `u1` và `u2` lặp lại các lời gọi của TC-AZ-01 trên `E` và `D` | Mọi lời gọi `403 forbidden`; phê duyệt đơn không cấp quyền nào ngoài chính đơn của họ | Dữ liệu không đổi; `users.role = 'user'` của `u1`, `u2` (không bao giờ bị đổi bởi duyệt); `events.approved_speaker_count = 1` |
| TC-AZ-03 | Thu hồi có hiệu lực ngay và JWT không mang vai trò (thay cho: Speaker bị thu hồi dùng token cũ) | `u1` đã đăng nhập, token `T` (claims `pid`, `exp`, `tv`); `admin` | Giải mã `T`; `admin` khóa `u1` (API-45); `u1` gọi API-08 với `T`; `u1` đăng nhập lại; `admin` mở khóa (API-46); `u1` đăng nhập | Claims của `T` chỉ gồm `pid`, `exp`, `tv` (không có role hay status); gọi với `T` sau khi khóa: `401 unauthorized`; đăng nhập khi đang khóa: `403 account_suspended`; sau mở khóa đăng nhập được, `user.role = user` | `users.token_version` tăng đúng 1 ở lần khóa; `status` lần lượt `suspended` rồi `active`; `role` không đổi |
| TC-AZ-04 | Người dùng không thao tác được đơn trình bày của người khác (thay cho: user sửa event không thuộc quyền) | `u1` có đơn `S1` `pending` ở `E`; `u2` là user khác; `admin` | `u2` gọi API-23, API-24, API-25 trên `S1`; `admin` gọi API-24 (sửa) và API-25 (rút) trên `S1` | `u2`: `404 not_found`, body giống hệt khi đơn không tồn tại; `admin`: cũng `404 not_found`, vì route `/me/*` chỉ phục vụ đơn của chính actor (Admin xem đơn qua API-39 và không có API sửa hay rút đơn của người khác) | `S1` không đổi (`topic_title`, `speaker_bio`, `updated_at`, trạng thái của bản ghi tham gia vẫn `pending`) |
| TC-AZ-05 | Event draft chỉ Admin xem được (giữ ý nghĩa của v1.2, đổi chủ thể) | `D` (draft); `u1`; `u3` là Speaker đã duyệt của event khác; guest | guest, `u1`, `u3` gọi API-15 và API-16 trên `D`; `admin` gọi API-15; API-14 và API-30 | guest, `u1`, `u3`: `404 not_found`; `admin`: `200`; `D` không có trong API-14, có trong API-30 | Dữ liệu không đổi; `COUNT(event_participations WHERE event_id = D) = 0` |
| TC-AZ-06 | Trường đặc quyền trong body bị bỏ qua (thay cho: Speaker giả mạo `speaker_id`) | `admin`, `u1`, `E` | (a) `admin` gọi API-31 với body thêm `created_by`, `status = published`, `registered_count = 5`, `approved_speaker_count = 5`, `published_at`, `speaker_id`. (b) `u1` gọi API-21 với body thêm `status = approved`, `participation_type = attendee`, `event_id`, `user_id`, `reviewed_by`, `review_note`. (c) `u1` gọi API-17 với body thêm `status = cancelled`, `participation_type = speaker` | Các lời gọi thành công (`201`) và bỏ qua mọi trường không thuộc DTO; không có lời gọi nào báo lỗi vì trường thừa | (a) `created_by = admin.id`, `status = draft`, `registered_count = 0`, `approved_speaker_count = 0`, `published_at` NULL. (b) bản ghi `speaker` `pending` của `u1` ở `E`, `reviewed_by` NULL, `review_note` NULL. (c) bản ghi `attendee` `registered`, `cancelled_at` NULL |
| TC-AZ-08 | `online_url` chỉ lộ cho người được phép (`can_view_online_url`) | Event `online` `E_on` có `online_url`; `u1` `registered`; `u2` Speaker `approved`; `u3` Speaker `pending`; `u4` Speaker `rejected`; `u5` đã hủy đăng ký; `u6` chưa tham gia; `admin` | Guest và từng người gọi API-15 trên `E_on`; gọi API-14 và API-16 | `online_url` có giá trị với `u1`, `u2`, `admin`; `null` với guest, `u3`, `u4`, `u5`, `u6`; danh sách (API-14) và chương trình (API-16) không bao giờ có `online_url` | Dữ liệu không đổi; không có `online_url` trong log của request (quét log capture) |

#### 15.3.4. Quản lý event chỉ Admin (TC-EVT)

| ID | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-EVT-01 | Admin quản lý đủ vòng đời event | `admin` | `admin` tạo (API-31, có `speaker_applications_enabled`, `speaker_application_closes_at`, `speaker_materials_closes_at`, `max_speakers = 3`, không có Speaker), sửa (API-32), tạo draft thứ hai rồi xóa (API-33), publish (API-34), hủy event đã publish thứ hai (API-35) | `201`, `200`, `204`, `200`, `200`; mỗi event trả đủ trường cấu hình | `events.created_by = admin.id`; sau publish `status = published`, `published_at` NOT NULL, đúng 1 dòng `outbox_events` (`event.published:<id>`); sau hủy `status = cancelled`, `cancelled_at` NOT NULL, `cancellation_reason` đúng; event bị xóa không còn dòng; `approved_speaker_count = 0`, `registered_count = 0` |
| TC-EVT-02 | Publish khi chưa có Speaker đã duyệt | Draft `D` hợp lệ, không có bản ghi tham gia; 60 user đủ điều kiện đã opt-in | `admin` publish `D` (API-34); chạy `OutboxDispatchWorker` rồi `SendEmailNotificationWorker` cho các bản ghi | `200`, `status = published`; email được gửi tới 60 người; nội dung không có dòng Speaker | Đúng 1 `outbox_events` (`event.published:<D>`, `fanout_upper_bound` NOT NULL) rồi `processed`; 60 dòng `email_notifications` `sent`; `COUNT(event_participations WHERE event_id = D) = 0`; `events.approved_speaker_count = 0` |
| TC-EVT-03 | Cấu hình hạn và giới hạn được kiểm tra | `admin`, event `draft` `D` với `starts_at` = now + 7 ngày | `admin` gọi API-32 với: (a) `speaker_application_closes_at` > `starts_at`; (b) `speaker_materials_closes_at` > `starts_at`; (c) `max_speakers = 0`; (d) `max_speakers = 1001`; (e) giá trị hợp lệ; (f) `max_speakers = null`. Test model: insert trực tiếp các giá trị vi phạm | (a) đến (d): `400 validation_failed`, lỗi theo từng trường; (e), (f): `200`. Insert trực tiếp (a) đến (d): SQLSTATE `23514` | Sau (a) đến (d) cột không đổi; `ck_events_deadlines`, `ck_events_speaker_limit` được kích hoạt ở model test; sau (e) `max_speakers = 3`; sau (f) NULL |
| TC-EVT-04 | Không hạ `max_speakers` dưới số Speaker đã duyệt | `E` có `max_speakers = 3`, 2 đơn `approved` (`approved_speaker_count = 2`) | `admin` gọi API-32: `max_speakers = 1`; rồi `2`; rồi `null` | `409 speaker_limit_below_approved`; `200`; `200` | Sau lời gọi thứ nhất `max_speakers` vẫn 3; sau lời gọi thứ hai bằng 2 và `approved_speaker_count = 2` thỏa `ck_events_approved_speaker_count_range`; sau lời gọi thứ ba NULL |
| TC-EVT-05 | Hủy event chặn đăng ký mới và đơn mới | `E` `published`; `u1` `registered`; `u2` có đơn `pending`; `u3`, `u4` chưa tham gia | `admin` hủy `E` (API-35); `u3` gọi API-17; `u4` gọi API-21; `admin` duyệt đơn của `u2` (API-40); `u1` gọi API-18 | API-17: `409 event_not_open_for_registration` (`reason = cancelled`); API-21: `409 event_not_open_for_speaker_applications` (`reason = cancelled`); API-40: `409 event_not_open_for_speaker_applications` (`reason = cancelled`); API-18 của `u1` vẫn thấy đăng ký với `effective_status = event_cancelled` | Không có dòng `event_participations` mới cho `u3`, `u4`; `registered_count` không đổi (1); đăng ký của `u1` vẫn `registered` (A8); đơn của `u2` vẫn `pending`; `approved_speaker_count` không đổi |
| TC-EVT-06 | Event đã hoàn thành không nhận tham gia mới | `E` `published` với `ends_at` trong quá khứ; chạy `complete_past_events` | `u1` gọi API-17 và API-21; `admin` gọi API-32 (đổi `title`) | API-17: `409 event_not_open_for_registration` (`reason = completed`); API-21: `409 event_not_open_for_speaker_applications` (`reason = completed`); API-32 đổi `title`: theo 8.6 | `events.status = completed`, `completed_at` NOT NULL; không có dòng tham gia mới; bản ghi tham gia hiện hữu không đổi |
| TC-EVT-07 | Publish đồng thời với việc Admin bị khóa (thay cho TC-SPK-CON-01 (a) và (c) của v1.2) | `admin2` active; `D` draft do `admin2` tạo | (a) Test mở transaction T: `SELECT ... FROM users WHERE id = admin2 FOR UPDATE`; song song `admin2` gọi API-34 (phải chờ); T `UPDATE users SET status = 'suspended', token_version = token_version + 1`, commit. (b) T giữ `FOR SHARE` trên dòng `admin2` (như một publish đang chạy); song song gọi hàm service khóa tài khoản `admin2`; xác nhận chưa xong sau 500 ms; commit T. (c) 50 vòng: publish và khóa chạy đồng thời sau `Barrier`, mỗi vòng dùng một draft và một Admin mới | (a) publish trả `403 forbidden` (policy đọc lại trạng thái dưới khóa). (b) khóa hoàn tất ngay sau khi T commit. (c) mỗi vòng kết thúc ở một trong hai trạng thái hợp lệ | (a) `D` vẫn `draft`, không có `outbox_events`. (c) hoặc (`status = published`, đúng 1 outbox, publish `200`) hoặc (`status = draft`, 0 outbox, publish `403`); `users.status = suspended` ở cả hai; không có `40P01` |

#### 15.3.5. Tham gia event, đơn trình bày và duyệt (TC-PART, TC-SUB, TC-REV)

**TC-PART: một loại tham gia hoạt động cho mỗi người trong mỗi event.** Mức DB và Attendee kiểm thử ở M1 (hàng thuộc `event_participations`); mức API với đơn trình bày kiểm thử ở M3.

| ID | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-PART-01 | Speaker ở event A và Attendee ở event B, không đổi quyền tài khoản | `u1`; `A`, `B` đã publish | `u1` nộp đơn ở `A` (API-21); `u1` đăng ký tham dự `B` (API-17); `u1` gọi API-08 | Cả hai thành công (`201`); `GET /me` trả `role = user` | 2 dòng `event_participations` của `u1`: (`A`, `speaker`, `pending`) và (`B`, `attendee`, `registered`); `users.role = 'user'`, `token_version` không đổi; `B.registered_count = 1`, `A.registered_count = 0`, `A.approved_speaker_count = 0` |
| TC-PART-02 | Không có hai bản ghi hoạt động của cùng người trong cùng event | `E` đã publish; `u1`..`u4` | (a) `u1` đăng ký tham dự rồi nộp đơn. (b) `u2` nộp đơn rồi đăng ký tham dự. (c) `u3` có đơn `approved` rồi đăng ký tham dự. (d) test model: insert trực tiếp bản ghi hoạt động thứ hai cho `u4` ở `E` khi `u4` đã có một bản ghi `registered` | (a) nộp đơn: `409 participation_conflict` (`errors.participation_type = attendee`, `errors.registration_id`). (b), (c) đăng ký: `409 participation_conflict` (`errors.participation_type = speaker`, `errors.submission_id`). (d) SQLSTATE `23505` `uq_event_participations_active` | Với mỗi `(event, user)`: `COUNT(event_participations WHERE status IN ('registered','pending','approved')) <= 1`; lời gọi bị từ chối không tạo dòng `speaker_submissions` và không đổi `registered_count` |
| TC-PART-03 | Xác nhận tham dự ngay khi còn chỗ | `E` `capacity = 10`, `registered_count = 0`; `u1` | `u1` gọi API-17 | `201` kèm `Location`; trạng thái `registered` (đã xác nhận, không có bước chờ duyệt) | Dòng `attendee` có `status = registered`, `registered_at` NOT NULL, `cancelled_at` NULL; `registered_count = 1` |
| TC-PART-04 | Speaker bị từ chối có thể đăng ký tham dự khi còn chỗ | `E` còn chỗ; `u1` có đơn `rejected` ở `E` | `u1` gọi API-17 | `201`, `registered` | 2 dòng của `u1` ở `E`: (`speaker`, `rejected`) và (`attendee`, `registered`); đúng 1 dòng hoạt động; `registered_count = 1`; `speaker_submissions` của đơn cũ không đổi |
| TC-PART-05 | Tranh suất cuối giữa Speaker bị từ chối và người khác | `E` `capacity = 1`, `registered_count = 0`; `u1` có đơn `pending`; `u2`..`u20` | Sau `Barrier`: `admin` từ chối đơn của `u1` (API-41) đồng thời `u1` và `u2`..`u20` gọi API-17; lặp 30 vòng với `E` mới | Mỗi vòng: tối đa 1 lời gọi API-17 `201`, các lời gọi còn lại `event_full` hoặc (chỉ với `u1`, khi chưa thấy quyết định từ chối) `participation_conflict`; không `500` | Mỗi vòng: `registered_count = COUNT(attendee, registered) <= 1`; đơn của `u1` luôn `rejected`; `u1` không có hai dòng hoạt động; không `40P01` |
| TC-PART-06 | Đăng ký tham dự và nộp đơn đồng thời của cùng một người | `E`; `u1` | Sau `Barrier`: 10 task gọi API-17 và 10 task gọi API-21 cùng `u1` | Đúng một lời gọi `201` (của một trong hai loại), các lời gọi còn lại `409` (`already_registered` hoặc `participation_conflict`) | Đúng 1 dòng hoạt động ở `E` cho `u1`; nếu là `attendee` thì `registered_count = 1` và `COUNT(speaker_submissions của u1) = 0`; nếu là `speaker` thì `registered_count = 0` và đúng 1 `speaker_submissions` gắn với dòng đó; không có `speaker_submissions` mồ côi |
| TC-PART-07 | Rút đơn rồi chuyển loại tham gia | `E`; `u1` có đơn `pending` | `u1` rút đơn (API-25); đăng ký tham dự (API-17); hủy đăng ký (API-20); nộp đơn mới (API-21). Biến thể: đơn `approved` được rút | Mọi bước thành công; biến thể: rút đơn `approved` giảm bộ đếm | 3 dòng của `u1` ở `E`: (`speaker`, `withdrawn`, `cancelled_at` NOT NULL), (`attendee`, `cancelled`, `cancelled_at` NOT NULL), (`speaker`, `pending`); đúng 1 dòng hoạt động; `registered_count = 0`; biến thể: `approved_speaker_count` từ 1 về 0 |
| TC-PART-08 | Speaker đã duyệt không tiêu thụ sức chứa Attendee | `E` `capacity = 1`; `u1` có đơn `approved` (`approved_speaker_count = 1`); `u2` | `u2` gọi API-17 | `201` | `registered_count = 1`, `approved_speaker_count = 1`; `ck_events_registered_count_range` thỏa; số dòng `speaker` không ảnh hưởng `registered_count` |
| TC-PART-09 | Đăng ký lại sau khi hủy dùng lại bản ghi cũ | `E`; `u1` đã hủy đăng ký (dòng `P` `cancelled`, `pid = X`) | `u1` gọi API-17; hai request cùng lúc cho biến thể đua | `201` với `registration_id = X` | Vẫn đúng 1 dòng `attendee` của `u1` ở `E`: `status = registered`, `cancelled_at` NULL, `pid = X`; `registered_count` tăng 1; biến thể đua: một `201`, một `409 already_registered`, không có dòng thứ hai |
| TC-PART-10 | DB chặn đơn trình bày trỏ vào bản ghi không phải `speaker` (test model) | `E`; `u1` có dòng `attendee` `registered` `P1`; `u2` có dòng `speaker` `pending` `P2` với đơn `S2` | Insert trực tiếp `speaker_submissions` với `participation_id = P1.id`; insert với `participation_type = 'attendee'`; `UPDATE event_participations SET participation_type = 'attendee', status = 'registered', cancelled_at = NULL WHERE id = P2.id` | Lần 1: SQLSTATE `23503` `fk_speaker_submissions_participation`; lần 2: `23514` `ck_speaker_submissions_type`; lần 3: `23503` `fk_speaker_submissions_participation` | Không có dòng `speaker_submissions` mới; `P2` vẫn `speaker` `pending`; truy vấn đối soát "đơn trỏ vào bản ghi không phải speaker" của 19.3.1 rỗng |

**TC-SUB: đơn trình bày.**

| ID | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-SUB-01 | Đơn được lưu ở trạng thái chờ duyệt | `E`; `u1` | `u1` gọi API-21 với `topic_title`, `topic_description`, `speaker_bio`, `tags`, `estimated_duration_minutes`, `notes_to_admin` | `201`; `status = pending`; tên Speaker lấy từ tài khoản, không từ body | 1 dòng `event_participations` (`speaker`, `pending`) và 1 dòng `speaker_submissions` (`participation_id` khớp, các trường đúng, `submitted_at` NOT NULL, `reviewed_by`, `reviewed_at`, `review_note` NULL); không có `speaker_submission_files`; `approved_speaker_count = 0`, `registered_count = 0`; không có `outbox_events` hay `email_notifications` mới |
| TC-SUB-02 | Kiểm tra dữ liệu đầu vào của đơn | `E`; `u1` | Gọi API-21 với: thiếu `topic_title`; `topic_title` 2 ký tự; 201 ký tự; `topic_description` 5001 ký tự; `speaker_bio` 2001; `notes_to_admin` 2001; 11 tag; một tag 1 ký tự; tag 51 ký tự; `estimated_duration_minutes` 4 và 481; chuỗi chứa NUL | Thiếu trường: `400 invalid_request`; còn lại: `400 validation_failed` với lỗi theo từng trường; nội dung vi phạm không bị echo trong body hay log | Không có dòng nào được tạo (`event_participations` và `speaker_submissions` không đổi) |
| TC-SUB-03 | Hai lần nộp đồng thời | `E`; `u1` | 10 task cùng `u1` gọi API-21 sau `Barrier` | Đúng 1 `201`; 9 `409 participation_conflict` | Đúng 1 dòng `event_participations` hoạt động và 1 `speaker_submissions`; không `500`, không `40P01` |
| TC-SUB-04 | Chỉ chủ sửa được đơn, chỉ khi còn chờ duyệt và còn hạn | `E` có `speaker_application_closes_at` = now + 1 giờ; `u1` có đơn `S1` `pending`; `u2` | `u1` sửa `S1` (API-24); `u2` sửa `S1`; đẩy `speaker_application_closes_at` về quá khứ rồi `u1` sửa lại; duyệt `S1` rồi `u1` sửa | `u1` đầu tiên: `200`; `u2`: `404`; sau hạn: `409 event_not_open_for_speaker_applications` (`reason = closed`); sau khi duyệt: `409 submission_not_pending` | Giá trị chỉ đổi ở lần sửa thành công đầu tiên; `updated_at` của `S1` không đổi sau các lần bị từ chối; `event_participations.status` giữ nguyên |
| TC-SUB-05 | Cửa sổ nhận đơn | Event `E1` `speaker_applications_enabled = false`; `E2` đã qua `speaker_application_closes_at`; `E3` không đặt hạn, `starts_at` đã qua; `D` draft | `u1` gọi API-21 trên `E1`, `E2`, `E3`, `D` | `E1`: `409 event_not_open_for_speaker_applications` (`reason = disabled`); `E2`, `E3`: `reason = closed`; `D`: `404 not_found` | Không có dòng `event_participations` hay `speaker_submissions` mới |
| TC-SUB-06 | Tài khoản bị khóa không nộp được đơn | `u1` `suspended` với token cũ và token mới | `u1` gọi API-21 | Token cũ `401`; đăng nhập `403 account_suspended` | Không có dòng mới |
| TC-SUB-07 | Rút đơn: idempotent, chỉ chủ, có hạn | `u1` có đơn `S1` `pending` ở `E`; `u2` | `u1` rút `S1` hai lần; `u2` rút `S1`; đẩy `starts_at` của `E` về quá khứ rồi `u1` rút đơn `pending` khác | Lần 1 `200`, lần 2 `200` không đổi; `u2` `404`; sau `starts_at`: `409 withdrawal_window_closed` | `S1`: `withdrawn`, `cancelled_at` đặt ở lần đầu và không đổi sau lần hai; đơn sau `starts_at` giữ nguyên trạng thái |
| TC-SUB-08 | Admin có thể nộp đơn như người dùng khác (Q41) | `admin`; `E` | `admin` gọi API-21 | `201`, `pending` | Dòng `speaker` `pending` của `admin`; `users.role = 'admin'` không đổi |

**TC-REV: duyệt đơn.**

| ID | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-REV-01 | Hai Admin duyệt cùng một đơn đồng thời cho một kết quả nhất quán (thay cho TC-SPK-02) | `E`; đơn `pending`; `admin`, `admin2` | 50 vòng, mỗi vòng một đơn mới: `admin` duyệt đồng thời `admin2` từ chối (kèm ghi chú) sau `Barrier`; thêm biến thể cả hai cùng duyệt | Mỗi vòng đúng một người thắng (`200`), người còn lại `409 submission_not_pending`. Biến thể cùng duyệt: cả hai `200` | Nếu thắng là duyệt: `status = approved`, `reviewed_by` = người thắng, `review_note` NULL, `approved_speaker_count` tăng đúng 1. Nếu thắng là từ chối: `status = rejected`, `review_note` NOT NULL, `approved_speaker_count` không đổi. Biến thể cùng duyệt: `approved_speaker_count` tăng đúng 1 (không tăng 2); không `40P01` |
| TC-REV-02 | Duyệt đồng thời tôn trọng giới hạn Speaker | `E` `max_speakers = 3`; 10 đơn `pending`; `admin`, `admin2` | Sau `Barrier`, `admin` duyệt 5 đơn và `admin2` duyệt 5 đơn còn lại cùng lúc | Đúng 3 lời gọi `200`; 7 lời gọi `409 speaker_limit_reached` (`errors.max_speakers = 3`) | `approved_speaker_count = 3 = COUNT(speaker, approved)`; 7 đơn còn `pending`; không có lỗi `23514` lọt ra thành `500`. Test model: gán `approved_speaker_count = 4` khi `max_speakers = 3` bị `23514` `ck_events_approved_speaker_count_range` |
| TC-REV-03 | Duyệt đồng thời với khóa tài khoản người nộp | Đơn `pending` của `u1` ở `E`; `admin`, `admin2` | Sau `Barrier`: `admin` duyệt đơn; `admin2` khóa `u1` (API-45); 30 vòng | Mỗi vòng thuộc một trong hai trạng thái hợp lệ: duyệt trước (đơn `approved`, khóa thành công) hoặc khóa trước (duyệt `409 applicant_not_active`, đơn `pending`) | `approved_speaker_count = COUNT(speaker, approved)` ở mọi vòng; `users.status = suspended`; không `40P01` |
| TC-REV-04 | Admin không tự duyệt đơn của mình | `admin` đã nộp đơn `S` ở `E` (TC-SUB-08); `admin2`; biến thể: đơn `S2` của `admin` đã được `admin2` duyệt | `admin` duyệt `S`; `admin` từ chối `S`; `admin2` duyệt `S`; `admin` duyệt `S2` (đã `approved`) | Hai lời gọi đầu `403 forbidden`; `admin2` `200`; `admin` duyệt `S2`: `403 forbidden` (kiểm tra tự duyệt đứng trước nhánh idempotent `200`, 7.10) | Sau hai lời gọi đầu: `S` vẫn `pending`, `reviewed_by` NULL, `approved_speaker_count` không đổi; sau `admin2`: `reviewed_by = admin2.id` |
| TC-REV-05 | Từ chối bắt buộc có ghi chú; trạng thái cuối bất biến | Đơn `pending` `S` | Từ chối không có `review_note`; với 1001 ký tự; với ghi chú hợp lệ; từ chối lần hai; duyệt đơn đã từ chối; tạo đơn `S2` rồi duyệt hai lần; từ chối `S2` | Hai lời gọi đầu `400 validation_failed`; ghi chú hợp lệ `200`; lần hai `200` (ghi chú không đổi); duyệt đơn đã từ chối `409 submission_not_pending`; duyệt hai lần `200` (lần hai không đổi); từ chối `S2` đã duyệt `409 submission_not_pending` | `S`: `rejected`, `review_note`, `reviewed_by`, `reviewed_at` đặt đúng một lần; `approved_speaker_count` không đổi; `S2`: `approved`, bộ đếm tăng đúng 1 |
| TC-REV-06 | Không duyệt khi event không còn mở | Đơn `pending` ở `E_past` (`starts_at` đã qua) và `E_cancel` (đã hủy) | `admin` duyệt hai đơn | `409 event_not_open_for_speaker_applications`: `reason = closed` với `E_past`, `reason = cancelled` với `E_cancel` (8.9) | Cả hai đơn vẫn `pending`; `approved_speaker_count` không đổi |
| TC-REV-07 | Rút đơn đã duyệt đồng thời với duyệt đơn khác | `E` `max_speakers = 1`; `u1` có đơn `approved`; `u2` có đơn `pending` | Sau `Barrier`: `u1` rút đơn; `admin` duyệt đơn `u2`; 30 vòng | Mỗi vòng thuộc một trong hai trạng thái hợp lệ: rút trước (duyệt `u2` `200`) hoặc duyệt trước (`409 speaker_limit_reached`) | `approved_speaker_count = COUNT(speaker, approved)` và thỏa `<= max_speakers` ở mọi vòng; không giảm bộ đếm hai lần |
| TC-REV-08 | Quyền xem hàng đợi và quyết định | `u1` (user), `u3` (Speaker đã duyệt ở `E`), guest, `admin` | Gọi API-38, API-39, API-40, API-41 | guest `401`; `u1`, `u3` `403 forbidden`; `admin` `200` | Không có dữ liệu thay đổi sau các lời gọi bị từ chối |

#### 15.3.6. Tệp trình bày (TC-FILE)

Cột "Bằng chứng" của 15.4.1 áp dụng ở đây: **DB** là assertion trên PostgreSQL; **Storage** là hành vi chỉ quan sát được trên storage S3-compatible thật (MinIO ở CI, 15.1). Mọi test dùng `settings.submission_files` mặc định (4.5, mục 13), trừ khi nêu khác. "Tải lên" là bước init (API-26), `PUT` tới URL ký trước, rồi complete (API-27). Mọi test phải chạy sau M4.

| ID | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-FILE-01 | Không đọc, sửa hay tải tệp của đơn người khác (BOLA) | `u1` có đơn `S1` với tệp `F1` `active`; `u2`; `u3` là Speaker đã duyệt ở cùng event; `admin` | `u2` và `u3` gọi API-23, API-26, API-27, API-28, API-29 trên `S1`/`F1`; `admin` gọi API-42 trên `F1`; mọi người gọi với `file_id` của đơn khác | `u2`, `u3`: `404 not_found`, body giống hệt khi đơn hoặc tệp không tồn tại; `admin` API-42: `200 { url, expires_at }` | Không có dòng `speaker_submission_files` mới; `F1` vẫn `active`; log và response của `u2`, `u3` không chứa `object_key`, `original_filename` hay URL ký trước |
| TC-FILE-02 | Tải lên trái phép bị từ chối | `u1` có đơn `S1` `pending`; `u2`; `admin`; `u4` có đơn `rejected`; `u5` bị khóa | guest, `u2`, `admin` (không phải chủ), `u4` (đơn đã từ chối), `u5` (bị khóa) gọi API-26 trên `S1` hoặc trên đơn của mình | guest `401`; `u2` `404`; `admin` `404 not_found` (route `/me/*` chỉ phục vụ đơn của chính actor); `u4` `409 submission_not_pending` (`errors.status = rejected`); `u5` (token cũ) `401 unauthorized` | Không có dòng `speaker_submission_files` nào được tạo cho các lời gọi bị từ chối; không có URL ký trước nào được cấp (không có `object_key` mới) |
| TC-FILE-03 | Loại tệp không hợp lệ bị từ chối | `u1` có đơn `S1` `pending` | API-26 với `filename`: `x.exe`, `x.ppt`, `x.pptm`, `x.pdf.exe`, `x` (không đuôi); `x.pdf` với `content_type = application/zip`; `x.pptx` với `application/pdf`; `x.PDF` và `x.PPTX` đúng `content_type`; `../../x.pdf` | Các trường hợp sai: `400 validation_failed` (lỗi theo `filename` hoặc `content_type`); `x.PDF`, `x.PPTX`: `201`; `../../x.pdf`: `201` với tên đã làm sạch | Không có dòng cho trường hợp sai; `file_kind` ∈ `pdf`, `pptx` khớp `content_type` (`ck_speaker_submission_files_content_type`); `object_key` khớp `^submission-files/[0-9a-f-]{36}$` (không chứa tên người dùng); `original_filename` không chứa `/`, `\` hay `..` |
| TC-FILE-04 | Tệp quá lớn bị từ chối ngay ở bước khởi tạo | `S1` `pending`; `max_size_bytes = 26214400` | API-26 với `size_bytes` = 0, 1, 26214400, 26214401, 104857601 | 0, 26214401, 104857601: `400 validation_failed` (lỗi theo `size_bytes`); 1 và 26214400: `201` | Chỉ hai dòng được tạo (1 và 26214400); lần khởi tạo thứ hai chuyển dòng `pending` thứ nhất sang `deleted` trong cùng transaction (8.8.6), nên luôn có tối đa một dòng `pending`; `declared_size_bytes` đúng; không dòng nào cho giá trị bị từ chối |
| TC-FILE-05 | Nội dung thực tế không khớp khai báo hoặc chữ ký | `S1` `pending`; mỗi ca dùng một dòng `pending` mới | Sau init: (a) không `PUT` rồi complete. (b) `PUT` 2 MB khi khai báo 1 MB. (c) `PUT` đúng kích thước nhưng nội dung ZIP cho tệp `pdf`. (d) `PUT` đúng kích thước nhưng nội dung PDF cho tệp `pptx`. (e) `PUT` quá `max_size_bytes` (ví dụ 26214401 byte) với khai báo hợp lệ. (f) `PUT` đúng PDF (`%PDF-`) và PPTX (`PK\x03\x04`) rồi complete | (a) `400 validation_failed` `errors.file[0].code = file_missing` (driver bộ nhớ trả NotFound; hành vi trên storage thật ở TC-FILE-17); (b) `file_size_mismatch`; (c), (d) `file_signature_mismatch`; (e) `file_too_large`; (f) `200` với `status = active` | (a) đến (e): dòng `status = rejected`, `rejection_reason` đúng mã, `ended_at` NOT NULL, `completed_at` NULL, không có dòng `active` của đơn; (f) `status = active`, `size_bytes` = kích thước `stat`, `completed_at` NOT NULL (`ck_speaker_submission_files_active`). Test không tải toàn bộ tệp: chỉ đọc vài byte đầu (V23) |
| TC-FILE-06 | URL ký trước hết hạn không dùng được | `upload_url_ttl_seconds = 2`, `download_url_ttl_seconds = 2`, `pending_upload_grace_seconds = 0` trong config test; `S1` `pending` | Init; chờ 3 giây; `PUT` tới URL; gọi complete. Với tệp `active`: lấy URL tải (API-29), chờ 3 giây, `GET` URL; lấy URL mới | `PUT` sau hạn: storage trả `403` (Storage); complete sau `upload_expires_at + pending_upload_grace_seconds`: `409 upload_expired` (`errors.reason = expired`); `GET` URL tải sau hạn: `403` (Storage); URL tải mới: `200` | Dòng không bao giờ `active`; `completed_at` NULL; sau khi chạy `submission_file_cleanup` với `pending_upload_grace_seconds = 0`: `status = expired`, `ended_at` NOT NULL. Không có URL được lưu trong DB (không có cột nào chứa URL) |
| TC-FILE-07 | Thay tệp: tệp cũ không còn tải được | `S1` có `F1` `active` | Init `F2`, `PUT`, complete; sau đó gọi API-29 với `F1`, rồi với `F2`; test đua: hai complete đồng thời cho cùng `F2` | `F2` `200 active`; API-29 với `F1`: `404 not_found`; với `F2`: `200`; hai complete đua: cả hai `200` (lời gọi sau thấy tệp đã `active`, idempotent), không `500` | Trong cùng transaction: `F1.status = superseded`, `F1.ended_at` NOT NULL, `F1.object_deleted_at` NULL; `F2.status = active`; đúng 1 dòng `active` của đơn (`uq_speaker_submission_files_one_active`) ở mọi thời điểm |
| TC-FILE-08 | Chỉ một lượt tải lên đang chờ cho mỗi đơn | `S1` `pending`, chưa có dòng nào; `max_upload_inits_per_hour = 20` trong config test (để giới hạn khởi tạo không che kết quả, TC-FILE-16 kiểm giới hạn này) | 10 task cùng gọi API-26 sau `Barrier`; sau đó complete bằng `file_id` của một lời gọi không phải lời gọi cuối cùng; test model: insert trực tiếp dòng `pending` thứ hai cho `S1` | 10 lời gọi `201` (được `speaker_submissions FOR UPDATE` tuần tự hóa); complete trên dòng đã bị thay: `409 upload_not_pending`; insert trực tiếp: SQLSTATE `23505` `uq_speaker_submission_files_one_pending` | Tại mọi thời điểm tối đa 1 dòng `pending` của `S1`; cuối cùng 1 dòng `pending` và 9 dòng `deleted` (`ended_at` NOT NULL); không có `500`; nếu race vượt qua khóa, `23505` được ánh xạ thành `409 upload_not_pending` qua `CONSTRAINT_ERRORS` |
| TC-FILE-09 | Dọn dẹp xóa object của tệp đã thay, bị từ chối và hết hạn; idempotent | `F1` `superseded`, `F3` `rejected`, `F4` `expired`, `F2` `active`, mỗi tệp có object trong storage | Chạy `submission_file_cleanup`; chạy lần hai; chạy hai tiến trình chồng nhau; chèn lỗi `storage.delete` ở một tệp rồi chạy lại | Lần 1: object của `F1`, `F3`, `F4` bị xóa, `F2` còn nguyên; lần 2 không lỗi; hai tiến trình chồng nhau không xử lý trùng một dòng (`SKIP LOCKED`) và không lỗi; khi `storage.delete` lỗi, dòng đó được thử lại ở lần sau | `object_deleted_at` NOT NULL cho `F1`, `F3`, `F4` sau lần 1 và không đổi sau lần 2; `F2.object_deleted_at` NULL; dòng gặp lỗi xóa giữ `object_deleted_at` NULL cho tới lần chạy thành công; xóa object không tồn tại được tính là thành công; không có dòng nào bị xóa khỏi bảng |
| TC-FILE-10 | Tải lên bỏ dở được đánh dấu hết hạn; complete trong khoảng grace vẫn được chấp nhận | `F5` `pending` không được `PUT`; `F6` `pending` còn trong hạn; `F7` `pending` đã `PUT` nhưng chưa complete, quá hạn + grace; `F8` `pending` đã `PUT` hợp lệ, `upload_expires_at` đã qua nhưng còn trong `pending_upload_grace_seconds` (mỗi tệp thuộc một đơn riêng) | Đẩy `upload_expires_at` của `F5`, `F7` về quá khứ quá `pending_upload_grace_seconds`, của `F8` về `now − 60 giây` (grace 3600 giây); chạy `submission_file_cleanup`; chủ đơn gọi API-27 cho `F7` và `F8` | `F5`, `F7` thành `expired`; `F6`, `F8` không bị cleanup đổi; API-27 cho `F7`: `409 upload_not_pending` (đã `expired`); API-27 cho `F8`: `200` với `status = active`; object của `F7` bị xóa ở bước dọn kế tiếp; `F5` không có object, xóa vẫn thành công | `F5`, `F7`: `status = expired`, `ended_at` NOT NULL, rồi `object_deleted_at` NOT NULL; `F6.status = pending`; `F8.status = active`, `completed_at` NOT NULL; `ix_speaker_submission_files_pending_expiry` được dùng (kiểm tra bằng `EXPLAIN` ở môi trường test lớn, không bắt buộc) |
| TC-FILE-11 | Retention theo trạng thái đơn và event | Đơn `R` `rejected` (`reviewed_at` = now − 31 ngày) với tệp `active`; đơn `R2` `rejected` (now − 10 ngày); đơn `W` `withdrawn` (`cancelled_at` = now − 31 ngày); đơn `C` thuộc event `cancelled` (`cancelled_at` = now − 31 ngày); đơn `K` `approved` của event `completed` (now − 400 ngày) | Chạy `submission_file_cleanup`; sau đó gọi API-29 và API-42 cho từng tệp | Tệp của `R`, `W`, `C`: `deleted` và không còn tải được (`404`); tệp của `R2` vẫn `active` và tải được (chủ và Admin); tệp của `K` vẫn `active` và tải được (Q43) | `R`, `W`, `C`: `status = deleted`, `ended_at` NOT NULL, rồi `object_deleted_at` NOT NULL; `R2`, `K`: `status = active`, `object_deleted_at` NULL |
| TC-FILE-12 | Tệp riêng tư, không có URL công khai | `F1` `active` của `S1` đã `approved`; `E` | Gọi API-16 trên `E`; gọi API-23, API-39 để xem `SubmissionFileView`; `GET` thẳng URL object không có chữ ký tới storage; quét log capture và toàn bộ response | API-16 không chứa `file`, `files`, `object_key`, `original_filename`, URL; `SubmissionFileView` không có `object_key` và URL; `GET` object không chữ ký bị từ chối (Storage); không có `X-Amz-Signature`, `STORAGE_SECRET_ACCESS_KEY` hay `STORAGE_ACCESS_KEY_ID` trong log | `speaker_submission_files` không có cột URL; `object_key` chỉ xuất hiện trong DB |
| TC-FILE-13 | Cửa sổ cập nhật tệp | `E` có `speaker_materials_closes_at` đã qua; `S1` `approved` với `F1` `active` | Chủ gọi API-26 và API-28 trên `S1`; chủ và `admin` gọi API-29 và API-42 | API-26, API-28: `409 materials_window_closed`; tải xuống vẫn `200` | `F1` vẫn `active`; không có dòng mới; trường hợp `speaker_materials_closes_at` NULL dùng `starts_at` làm hạn |
| TC-FILE-14 | Chủ xóa tệp của mình | `S1` `pending` với `F1` `active` và `F2` `pending` (hai trường hợp riêng) | Chủ gọi API-28 cho `F1`, rồi cho `F2`; `u2` gọi API-28 | Chủ: thành công; `u2`: `404`; API-29 cho tệp đã xóa `404` | `F1.status = deleted`, `F2.status = deleted`, `ended_at` NOT NULL, `object_deleted_at` NULL cho tới lần dọn kế tiếp; đơn `S1` không đổi trạng thái |
| TC-FILE-15 | Chữ ký `Content-Type` trên URL tải lên (Storage) | `S1` `pending`; init với `content_type = application/pdf` | `PUT` tới URL với `Content-Type: text/html`; rồi với đúng `application/pdf` | Lần đầu storage từ chối (`403`); lần hai thành công | Dòng `pending` không đổi sau lần đầu; sau complete: `content_type = application/pdf`. Xác minh V18 |
| TC-FILE-16 | Giới hạn số lần khởi tạo tải lên mỗi đơn | `S1` `pending`, `S2` `pending` của cùng chủ ở event khác; `max_upload_inits_per_hour = 5` (mặc định) | Gọi API-26 cho `S1` sáu lần liên tiếp (gồm cả gọi API-28 xóa dòng `pending` giữa chừng); gọi API-26 cho `S2`; đẩy `created_at` của dòng cũ nhất của `S1` về `now − 61 phút` rồi gọi API-26 cho `S1` lần nữa; 10 task cùng gọi API-26 cho một đơn mới `S3` sau `Barrier` | `S1`: năm lần đầu `201`, lần thứ sáu `409 upload_limit_reached` với `errors.limit = 5`, `errors.window_seconds = 3600`; `S2`: `201` (giới hạn tính theo đơn); sau khi dòng cũ nhất ra khỏi cửa sổ: `201`; `S3`: đúng 5 lời gọi `201`, 5 lời gọi `409 upload_limit_reached`, không `500` | Lời gọi bị từ chối không tạo dòng và không có URL ký trước; `S1` có đúng 6 dòng sau cùng, tối đa 1 dòng `pending`; `S3` có đúng 5 dòng (đếm dưới `speaker_submissions FOR UPDATE` nên không vượt khi đua) |
| TC-FILE-17 | Ba kết quả của `stat` với khóa storage đã giảm quyền (Storage) | MinIO với user không phải root có chính sách A ở 11.18.5 (Put/Get/Delete trên `submission-files/*`, `ListBucket` trên bucket không điều kiện) và `missing_object_reported_as_not_found` đặt theo kết quả V19 của MinIO; user thứ hai có chính sách A bỏ `GetObject`; `S1` `pending`; mỗi ca dùng một dòng `pending` mới | (a) Init, `PUT` PDF hợp lệ, complete. (b) Init, không `PUT`, complete. (c) Đổi app sang user thiếu `GetObject`; init, `PUT` PDF hợp lệ (vẫn có `PutObject`), complete bốn lần liên tiếp; đẩy `upload_expires_at` về quá hạn cộng grace rồi complete lần nữa (khóa vẫn thiếu `GetObject`, kiểm tra thứ tự của 4.5.3: hạn trước, storage sau); chạy `submission_file_cleanup` | (a) `200`, `status = active`. (b) Nếu V19 của MinIO đạt (`true`): `400 validation_failed`, `errors.file[0].code = file_missing`. Nếu V19 không đạt (`false`): `503 service_unavailable` kèm `Retry-After: 5`, không `file_missing`. (c) Bốn lần đầu: `503 service_unavailable` kèm `Retry-After: 5`, không bao giờ `file_missing` hay `500`; sau hạn: `409 upload_expired` (`errors.reason = expired`) dù `403` vẫn còn, không phải `503`, và lời gọi này không gọi storage (không có dòng log `storage_permission_denied` mới mang `request_id` của nó); log của bốn lần đầu có `storage_permission_denied` (`operation = stat`, mức theo 4.5.9) và cleanup ghi `storage_probe_failed` (`check = read_write`) | (a) `active`, `size_bytes` khớp. (b) với `true`: `rejected`, `rejection_reason = file_missing`, `ended_at` NOT NULL; với `false`: dòng giữ `pending`. (c) Dòng giữ `pending`, `rejection_reason` NULL qua bốn lần gọi; sau cleanup: `status = expired`, `rejection_reason` NULL. Ghi kết quả vào V19. Bước S3 của V19 chạy tay ở M4, không thuộc CI |
| TC-FILE-18 | Phân loại lỗi `stat` và probe, không phụ thuộc storage thật (hồi quy) | Driver bộ nhớ của Loco bọc bởi harness chèn lỗi (`fail_next_stat(kind)`, `fail_next_download(kind)`, `next_stat_without_content_length()`, `fail_next_presign()`, 15.5); `S1` `pending`; chạy với `missing_object_reported_as_not_found = true` rồi `false` | Chèn lần lượt cho `stat` ở API-27: NotFound, PermissionDenied, lỗi tạm thời (timeout), lỗi khác; `stat` thành công nhưng `content_length = None`; chèn PermissionDenied cho đọc byte đầu sau `stat` thành công; dòng đã quá `upload_expires_at + pending_upload_grace_seconds` với PermissionDenied đã chèn cho `stat`; chèn lỗi ký cục bộ (`fail_next_presign()`) cho API-26, API-29 và API-42; chèn PermissionDenied cho `stat` của probe trong `submission_file_cleanup` | NotFound: `400 validation_failed` với `errors.file[0].code = file_missing`. PermissionDenied (`stat` hoặc đọc byte đầu): `503` kèm `Retry-After: 5`. Timeout: `503` kèm `Retry-After: 1`. Lỗi khác: `500`. `content_length = None`: `500 internal_server_error`, log `error` `storage_metadata_missing`. Dòng quá hạn: `409 upload_expired`, lỗi đã chèn cho `stat` vẫn chưa bị dùng (storage không được gọi). Lỗi ký ở API-26, API-29, API-42: `500 internal_server_error`, không bao giờ `503`, body không chứa chi tiết lỗi ký, log `error`. Probe bị chèn PermissionDenied: log `storage_probe_failed`, task vẫn hoàn tất các bước DB. Mức log của `storage_permission_denied` với `operation = stat`: `error` khi `true`, `warn` khi `false` | Chỉ ca NotFound làm dòng `rejected` (`file_missing`); mọi ca khác của API-27 dòng giữ `pending`, `rejection_reason` NULL, `upload_expires_at` không đổi. Lỗi ký ở API-26: dòng `pending` vừa commit vẫn `pending` với `upload_expires_at` không đổi, cleanup chuyển nó sang `expired` sau hạn cộng grace, và lần init sau chuyển nó sang `deleted` (4.5.9). Lỗi ký ở API-29, API-42: tệp vẫn `active`, không đổi dòng nào. Log không chứa `object_key`, URL hay credential |

#### 15.3.7. Chương trình công khai, thông báo và vai trò (TC-PRG, TC-NOTI, TC-ROLE)

**TC-PRG: chương trình công khai (API-16).**

| ID | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-PRG-01 | Chỉ đơn đã duyệt xuất hiện | `E` có 5 đơn: `S1` `approved`, `S2` `pending`, `S3` `rejected`, `S4` `withdrawn`, `S5` `approved` (duyệt sau `S1`) | Guest gọi API-16 trên `E` | `200 ListResponse` có đúng `S1`, `S5`, thứ tự `reviewed_at, id`; `meta` đúng tổng | DB: đúng 2 dòng `speaker`/`approved` ở `E`; trạng thái các đơn khác không đổi; mỗi mục có `submission_id` là pid của đơn |
| TC-PRG-02 | Không lộ trường riêng tư | Như TC-PRG-01; `S1` có `notes_to_admin`, `review_note`, tệp `active`, tên và email của người nộp | Guest và `u1` gọi API-16; duyệt từng khóa của JSON | Mỗi mục chỉ có `submission_id`, `topic_title`, `topic_description`, `tags`, `estimated_duration_minutes`, `speaker { id, name, bio }`; không có `notes_to_admin`, `review_note`, `reviewed_by`, `file`, `object_key`, email, id số | Dữ liệu không đổi; `speaker.id` là `users.pid`, không phải `users.id` |
| TC-PRG-03 | Event draft và event không tồn tại | `D` draft; id không tồn tại; id sai định dạng | guest, `u1` gọi API-16 trên `D`; `admin` gọi API-16 trên `D` | guest, `u1`: `404`; `admin`: `200` với `data = []` (draft không có bản ghi tham gia); id sai: `404` | `COUNT(event_participations WHERE event_id = D) = 0` |
| TC-PRG-04 | Rút đơn làm mục biến mất; phân trang ổn định | `E` có 30 đơn `approved` duyệt lần lượt; `S1` rút đơn | Gọi API-16 với `page_size` 10 qua 3 trang; rút `S1`; gọi lại | Tổng 30 mục không trùng, đúng thứ tự `reviewed_at, id`; sau khi rút còn 29 mục, không có `S1` | `S1`: `withdrawn`; `approved_speaker_count = 29` |

**TC-NOTI: thông báo.**

| ID | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-NOTI-01 | Template không có thông tin Speaker | `E` có Speaker `approved` tên "Minh" với chủ đề "SECRET-TOPIC" và đơn `pending` chủ đề "PENDING-TOPIC"; 1 người nhận đủ điều kiện | Render `html.t`, `text.t`, `subject.t`; chạy `recheck_and_render`; kiểm tra các locals; test đơn vị `EventPublishedMail` | HTML và text không chứa "Diễn giả", "Minh", "SECRET-TOPIC", "PENDING-TOPIC"; locals không có khóa `speaker`; vẫn có tiêu đề, thời gian, hình thức, `event_url`, `preferences_url`, `unsubscribe_url`; không có `online_url` | Truy vấn render không join bảng `users` lần hai (kiểm tra bằng `EXPLAIN` hoặc kiểm tra mã); `email_notifications.status = sent` sau khi chạy worker |
| TC-NOTI-02 | Duyệt, từ chối, rút đơn không tạo thông báo gửi cho người dùng | `E` đã publish và `outbox_events` của `E` đã `processed`; đơn `pending` | Đếm `outbox_events`, `email_notifications`, `deliveries()` trước; `admin` duyệt đơn A, từ chối đơn B; chủ rút đơn C; chạy `outbox_sweep` và `email_notification_sweep` | Không có thay đổi nào | `COUNT(outbox_events)` và `COUNT(email_notifications)` bằng giá trị trước; delivery stub rỗng; trong lõi, không có dòng `outbox_events` loại khác `event.published` (khi 10.13.1 chưa được duyệt) |
| TC-NOTI-03 | Hồi quy: cơ chế tin cậy của thông báo không đổi | Bộ test ở 15.3.2, 15.4, 15.4.1 | Chạy toàn bộ sau mỗi phase M1 đến M5; so danh sách TC id còn tồn tại với bản kê ở 15.7 | Mọi test của TC-OBX, TC-WRK, TC-MAIL, TC-FAN, TC-FAN-BOUND, TC-RETRY, TC-LEASE, TC-EMAIL-LEASE, TC-AUTHMAIL, TC-AUTH-STALE, TC-QUEUE-RETRY, TC-PUB-01/03/04, TC-PUB-CON-01 qua với assertion giữ nguyên (chỉ fixture đổi); số test của các họ này không giảm | Không có assertion nào về `attempts`, `lease_token`, `fanout_cursor`, `fanout_upper_bound`, `dedupe_key` bị sửa; kiểm tra bằng diff của PR trên `tests/workers`, `tests/services/*notification*`, `tests/queue` |
| TC-NOTI-04 | Phạm vi fan-out không phụ thuộc bản ghi tham gia | `E` publish; 2500 user đủ điều kiện, trong đó có `admin`, Speaker `approved`, Speaker `pending`, Attendee `registered` ở `E` (tạo bằng SQL), và user chưa opt-in | Chạy `OutboxDispatchWorker` | `recipients_created` bằng số user đủ điều kiện; người chưa opt-in không có bản ghi; Admin, Speaker và Attendee đều có bản ghi | `COUNT(email_notifications WHERE event_id = E) = 2500`; không dòng nào cho user `suspended`, chưa xác minh, hoặc tắt preference; câu SQL fan-out không tham chiếu `event_participations` (kiểm tra mã) |
| TC-NOTI-05 | **Chỉ khi 10.13.1 được duyệt:** quyết định tạo đúng một email giao dịch, bất kể preference | `u1` có đơn `pending`; `u1` chưa bật `event_published` | `admin` duyệt; chạy `OutboxDispatchWorker` và `SendEmailNotificationWorker`; lặp với đơn bị từ chối | Mỗi quyết định gửi đúng một email; email không có link hủy nhận và không chứa `review_note` | Mỗi quyết định có 1 `outbox_events` (`speaker_submission.reviewed`, `dedupe_key = speaker_submission_reviewed:<id>:<status>`, `fanout_upper_bound` NULL, payload chỉ có `submission_pid` và `status`) và 1 `email_notifications` (`speaker_submission_reviewed`, `sent`); `notification_preferences` của `u1` không đổi |
| TC-NOTI-06 | **Chỉ khi 10.13.1 được duyệt:** quyết định lặp lại không gửi thêm | Đơn đã `approved` kèm outbox | `admin` duyệt lại (idempotent); chạy `outbox_sweep` hai lần | Không có thêm outbox hay email | `COUNT(outbox_events WHERE dedupe_key = ...) = 1`; `COUNT(email_notifications) = 1` |
| TC-NOTI-07 | **Chỉ khi 10.13.1 được duyệt:** đơn thay đổi trước khi gửi | Đơn `approved`; bản ghi email `pending` | Chủ rút đơn rồi chạy worker | Email không được gửi | `email_notifications.status = skipped`, `skipped_reason = submission_status_changed`; delivery stub rỗng |
| TC-NOTI-08 | **Chỉ khi 10.13.1 được duyệt:** không rò nội dung riêng tư | Đơn bị từ chối với `review_note = "PRIVATE-FEEDBACK"` và `notes_to_admin = "PRIVATE-NOTE"` | Chạy luồng; kiểm tra payload outbox, email render, log | Không xuất hiện `PRIVATE-FEEDBACK`, `PRIVATE-NOTE` trong payload, email hay log; `topic_title` được escape trong HTML | `outbox_events.payload` chỉ có `submission_pid` và `status` |

**TC-ROLE: không còn quyền Speaker toàn cục.**

| ID | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|
| TC-ROLE-01 | Vai trò nền tảng chỉ có `user` và `admin` | Sau M3 | (a) Unit: deserialize `"speaker"` thành `Role` và `"user"`, `"admin"`. (b) Model: `INSERT`/`UPDATE users SET role = 'speaker'`. (c) API: đăng ký, đăng nhập, `GET /me`; `GET /admin/users?role=speaker` | (a) `"speaker"` bị từ chối, `Role` có đúng hai biến thể; (b) SQLSTATE `23514` `ck_users_role`; (c) `user.role` ∈ `user`, `admin`; bộ lọc `role=speaker`: `400 validation_failed` | `SELECT DISTINCT role FROM users` ⊆ {`user`, `admin`}; định nghĩa `ck_users_role` là `role IN ('user','admin')` |
| TC-ROLE-02 | Route cũ đã bị gỡ; danh sách route khớp catalog | Sau M3 (route của đơn Speaker toàn cục, hồ sơ, `/me/events`, `revoke-speaker`) và sau M2 (route event cũ) | Với token `admin` và `u1`, gọi từng route v1.2 bị gỡ: `POST`, `GET /me/speaker-applications` và `/{id}`; `GET`, `PATCH /me/speaker-profile`; `GET /speakers/{id}`; `GET /me/events`; `GET /admin/speaker-applications` và `/{id}`, `/approve`, `/reject`; `POST /admin/users/{id}/revoke-speaker`; `POST /events`, `PATCH`, `DELETE /events/{id}`, `POST /events/{id}/publish`, `/cancel`, `GET /events/{id}/registrations`. Snapshot `insta` của `cargo loco routes` | Mỗi route cũ trả `404` hoặc `405` (route cùng đường dẫn còn tồn tại với phương thức khác, ví dụ `/events/{id}/registrations`); không route nào chạy nghiệp vụ; snapshot danh sách route khớp đúng catalog API-01..48 cộng `_ping`, `_health`, `_readiness` | Các lời gọi không thay đổi dòng nào (`COUNT` các bảng `events`, `users`, `event_participations`, `speaker_submissions` không đổi) |
| TC-ROLE-03 | Speaker đã duyệt không có quyền toàn cục | `u1` có đơn `approved` ở `E`; `u2` đơn `pending` ở `E`; `E2` là event khác | `u1` gọi: API-31..35, API-36 (trên `E` và `E2`), API-30, API-38..42, API-43..48, và sửa/rút/tải tệp của đơn `u2`; `u1` vẫn gọi được API-23, API-24, API-25, API-26..29 cho đơn của mình | Mọi route quản trị `403 forbidden`; đơn của người khác `404`; chỉ đơn của chính `u1` thao tác được | Không có dữ liệu thay đổi từ các lời gọi bị từ chối; `users.role = 'user'` |
| TC-ROLE-04 | Cổng kiểm tra tĩnh: không còn ký hiệu của mô hình cũ | Sau M2 (`speaker_id`), sau M3 (phần còn lại, mã nghiệp vụ) và sau M5 (toàn bộ `src`) | Bước CI chạy `rg -n "can_create_event\|can_manage_event\b\|can_assign_speaker\|is_eligible_speaker\|can_apply_speaker\|can_review_application\|can_edit_own_speaker_profile\|Role::Speaker\|revoke_speaker\|speaker_applications\|speaker_profiles\|speaker_id" src` với danh sách cho phép gồm crate `migration`, `tests/migration/fixtures` và, cho tới M5, `src/models/_entities` (entity sinh từ DB còn cột và bảng v1.2) | Sau M2: không có `speaker_id` trong `src/controllers`, `src/services`, `src/views`, `src/workers`, `src/mailers`; sau M3: 0 kết quả của mọi ký hiệu trong `src/controllers`, `src/services`, `src/authz`, `src/workers`, `src/tasks`; sau M5: 0 kết quả trong toàn bộ `src` | Không áp dụng |
| TC-ROLE-05 | Ma trận policy | Unit, không DB | Bảng tổ hợp đầy đủ cho từng policy ở 7.10: vai trò (`user`, `admin`) × trạng thái tài khoản (`active`, `suspended`) × chủ sở hữu (đúng, sai) × trạng thái bản ghi tham gia × cửa sổ (mở, đóng) × người nộp trùng người duyệt | Kết quả khớp ô tương ứng của ma trận 7.13; `can_review_submission` false khi `actor.id = applicant_id` | Không áp dụng |

#### 15.3.8. Chuyển đổi dữ liệu (TC-MIG)

**Fixture dữ liệu v1.2 (FX-V12).** Được tạo bằng cách migrate DB trống tới `m20261230_000001_notifications` rồi nạp SQL: 1 Admin; 100 user thường; 3 tài khoản `role = 'speaker'` (SA có hồ sơ và 5 event non-draft ở mọi trạng thái `published`, `cancelled`, `completed` cộng 1 draft; SB có hồ sơ và không có event; SC `suspended` có hồ sơ và 1 event `published`); 1 Speaker SD đã đăng ký tham dự (`registered`) chính event của mình (ca va chạm); 1 Speaker SE đăng ký tham dự event của người khác; 5 draft không có `speaker_id` (`ck_events_speaker_required` chỉ bắt buộc với event không phải `draft`); 300 dòng `event_registrations` ở cả `registered` và `cancelled` trên 6 event, `registered_count` khớp; `speaker_applications` ở cả ba trạng thái; `speaker_profiles` tương ứng; `outbox_events`, `email_notifications`, `notification_preferences` mẫu.

| ID | Phase | Tình huống | Preconditions | Test execution | Expected result | Database assertions |
|---|---|---|---|---|---|---|
| TC-MIG-01 | M1 | Đổi tên giữ nguyên mọi dòng đăng ký | DB ở schema v1.2 với FX-V12; ghi lại `count(*)`, checksum `md5(string_agg(id, pid, event_id, user_id, status, registered_at, cancelled_at, created_at ORDER BY id))`, `registered_count` từng event, giá trị cao nhất của `id` | Chạy M1 bằng `Migrator::up`; chạy `check_registration_counters`; thêm một dòng đăng ký mới | Migration thành công; `check_registration_counters` thoát `0`; dòng mới có `id` lớn hơn mọi `id` cũ (sequence tiếp tục) | `event_registrations` không còn; `event_participations` có cùng `count(*)` và cùng checksum; mọi dòng `participation_type = 'attendee'`; `registered_count` từng event không đổi; còn các ràng buộc `uq_event_participations_pid`, `ck_event_participations_type`, `ck_event_participations_status`, `ck_event_participations_cancel`, `uq_event_participations_active`, hai index `ix_event_participations_*`; không còn `uq_event_registrations_event_user`, `ix_event_registrations_event_status`, `ck_events_speaker_required`; `events` có 5 cột mới với giá trị mặc định (`speaker_applications_enabled = true`, `approved_speaker_count = 0`); `speaker_submissions` tồn tại và rỗng |
| TC-MIG-02 | M2 | Điền dữ liệu (backfill) từ `events.speaker_id` | Sau TC-MIG-01; FX-V12 | Chạy bước backfill của M2; chạy lại lần hai; chạy truy vấn kiểm chứng | Với mỗi event non-draft có `speaker_id`: đúng một bản ghi `speaker` `approved` và một `speaker_submissions`; lần hai không tạo thêm; ca va chạm (SD) và draft được báo cáo | Với event non-draft có `speaker_id`: `approved_speaker_count = 1`; `registered_at = coalesce(published_at, created_at)`; `topic_title = left(title, 200)`; `speaker_bio = left(profile.bio, 2000)` hoặc NULL nếu không có hồ sơ; `reviewed_by` NULL, `reviewed_at` NOT NULL, `review_note = 'Chuyển đổi tự động từ events.speaker_id (v1.2)'`; event của SD: không có dòng `speaker`, đăng ký `registered` của SD nguyên vẹn và có trong báo cáo; draft: không có dòng; `events.speaker_id` chưa bị xóa hay đổi; truy vấn kiểm chứng (event non-draft có `speaker_id` mà không có bản ghi `speaker` `approved` và không nằm trong báo cáo bỏ qua) trả 0 dòng; `registered_count` không đổi |
| TC-MIG-03 | M3 | Chuyển đổi vai trò Speaker toàn cục | Sau M2; ghi lại `N = COUNT(role = 'speaker')`, `token_version` của họ, token JWT cũ của SA | Chạy bước chuyển vai trò của M3; SA dùng token cũ gọi API-08; SA đăng nhập | Token cũ: `401 unauthorized`; đăng nhập: `user.role = user`; Admin không đổi | Không còn `role = 'speaker'`; số `role = 'user'` tăng đúng `N`; `token_version` của đúng `N` dòng đó tăng 1 và không dòng nào khác đổi; `ck_users_role` là `('user','admin')`; số dòng, checksum của `speaker_applications` và `speaker_profiles` không đổi |
| TC-MIG-04 | M3 | Bảng v1.2 bị đóng băng thật sự | Sau M3 | Chạy toàn bộ test API của TC-SUB, TC-REV, TC-PRG, TC-ROLE; đọc `pg_stat_user_tables` trước và sau | Không có đường mã nào ghi hay đọc hai bảng | `n_tup_ins`, `n_tup_upd`, `n_tup_del` của `speaker_applications` và `speaker_profiles` không đổi; không có khóa nào được lấy trên chúng (`pg_locks`) |
| TC-MIG-05 | M5 | Thu hẹp chỉ khi kiểm chứng sạch | Sau M4; đã có bản xuất (CSV hoặc `pg_dump -t`) của `speaker_applications`, `speaker_profiles`, và `events.speaker_id` | (a) Thêm một event non-draft có `speaker_id` nhưng không có bản ghi `speaker` rồi chạy M5. (b) Xóa dữ liệu lệch rồi chạy M5. (c) Q39 chưa được duyệt, rồi đã được duyệt. (d) Bỏ bản xuất `events.speaker_id`, rồi sửa checksum cho sai, rồi bỏ quyết định của một event `draft` có `speaker_id` trong báo cáo, mỗi lần chạy cổng M5 | (a) M5 dừng trước khi xóa bất cứ thứ gì, báo lỗi rõ ràng; (b) thành công; (c) khi chưa duyệt, hai bảng v1.2 còn nguyên; khi đã duyệt và bản xuất khớp số dòng, hai bảng bị xóa; (d) mỗi lần cổng M5 dừng trước `db migrate` và nêu lý do | (a) `events.speaker_id` còn nguyên; (b) không còn cột `speaker_id`, FK và `ix_events_speaker_starts_at`; số dòng trong bản xuất bằng số dòng trước khi xóa; truy vấn 19.3 trả 0 dòng; `check_registration_counters` thoát `0` |
| TC-MIG-06 | M5 | Hai đường tới cùng một schema | CI | Migrate từ DB trống tới M5; migrate FX-V12 tới M5; `pg_dump --schema-only` cả hai; `cargo loco db entities` rồi so với entity đã commit [V24]; `App::truncate` | Schema giống nhau (khác biệt duy nhất được phép là hai bảng v1.2 nếu Q39 chưa duyệt); entity không đổi; `truncate` xóa sạch không lỗi FK | `diff` rỗng; thứ tự xóa của `App::truncate` bao gồm `speaker_submission_files`, `speaker_submissions`, `event_participations` trước `events` và `users` |
| TC-MIG-07 | M1 đến M3 | Diễn tập phục hồi | DB ở FX-V12 và ảnh/phiên bản v1.2 | `pg_dump` trước M1; chạy M1 đến M3; khôi phục bản dump vào DB trống; khởi động bản v1.2 trên DB đó; chạy smoke (đăng nhập, danh sách event, đăng ký) và `check_registration_counters` | Bản v1.2 chạy bình thường trên dữ liệu khôi phục; không cần `down` migration | Số dòng và checksum bằng thời điểm trước M1; đây là bằng chứng cho đường phục hồi ở 16.3 (kịch bản chạy thủ công, kết quả ghi vào ghi chú phát hành) |
| TC-MIG-08 | M1 | Artefact vận hành không còn tên bảng cũ | DB ở M1 | Chạy `deploy/postgres/harden.sql` bằng `app_owner`; chạy task `ops_report`; chạy từng truy vấn của `deploy/monitoring/queries.sql`; chạy phần kiểm tra bất biến của `deploy/restore.sh` trên DB mẫu | Mọi bước thành công; `REVOKE DELETE` áp dụng cho `event_participations` | `app_runtime` không có quyền `DELETE` trên `users`, `event_participations`, `speaker_submissions`; không có câu lệnh nào còn tham chiếu `event_registrations` |

### 15.4. Test case cho fan-out, retry, lease, email xác thực và concurrency

Các test dưới đây kiểm chứng cơ chế đã chọn ở 10.4–10.5 và 7.10.1. Quy ước chung: `batch_size = 1000` trừ khi ghi khác; "chạy worker" nghĩa là gọi `perform` trực tiếp trong `ForegroundBlocking`; "đẩy thời gian" nghĩa là `UPDATE` cột `available_at`/`lease_expires_at` về quá khứ. Mỗi test có timeout tổng (ví dụ 60 s) để phát hiện vòng lặp không dừng.

| ID | Preconditions | Test execution | Expected result | Database assertions | Failure conditions |
|---|---|---|---|---|---|
| TC-FAN-01 | Event `published`; 2500 user đủ điều kiện; outbox `pending`, `fanout_cursor = 0`; đã có sẵn `email_notifications` cho 1000 user đủ điều kiện có `id` nhỏ nhất (mô phỏng lần chạy trước đã insert lô 1 nhưng mất checkpoint) | Chạy `OutboxDispatchWorker.perform` | `Ok(())`; worker xử lý 3 lô không rỗng và 1 lô rỗng rồi dừng | Outbox `processed`; `fanout_cursor` = `id` lớn nhất trong 2500 user; `recipients_created = 1500`; `COUNT(email_notifications WHERE event_id) = 2500`; không có `dedupe_key` trùng | Hết timeout; cursor sau lô 1 vẫn bằng 0; số bản ghi khác 2500; outbox không `processed` |
| TC-FAN-02 | Như TC-FAN-01 nhưng chưa có bản ghi nào; outbox đã claim bằng token T | Gọi `fan_out_batch(outbox, T)` một lần (commit lô 1), rồi bỏ worker (mô phỏng chết). Đẩy `lease_expires_at` về quá khứ. Chạy `outbox_sweep`, rồi worker | Lần chạy thứ hai tiếp tục từ lô 2 | `attempts = 2`; tổng 2500 bản ghi, mỗi user đủ điều kiện đúng một; 1000 bản ghi của lô 1 có `queued_at` khác NULL; outbox `processed`. Biến thể: dừng **trước** commit lô 1 → sau khi chạy lại vẫn đúng 2500, `fanout_cursor` lô 1 không bị ghi | Mất người nhận; có bản ghi trùng; lô 1 bị insert lại (vi phạm unique làm transaction lỗi) |
| TC-FAN-03 | 2500 user đủ điều kiện; đã có bản ghi cho mỗi user thứ 3 trong toàn bộ phạm vi | Chạy worker | Dừng sau 4 lô | Tổng 2500 bản ghi; `recipients_created` = 2500 − số đã có; `fanout_cursor` = `id` lớn nhất | Không dừng; thiếu bản ghi cho user nằm giữa các bản ghi có sẵn |
| TC-FAN-04 | 10 × `batch_size` + 7 user đủ điều kiện, xen kẽ với user không đủ điều kiện (tắt preference, chưa xác minh, `suspended`); `fanout_upper_bound` ghi lúc publish | Chạy worker; trong lúc chạy (sau lô 3) tạo thêm 50 user đủ điều kiện mới | Dừng sau 12 lần chọn lô (11 không rỗng, 1 rỗng) | Đúng 10 007 bản ghi; không có bản ghi cho user không đủ điều kiện; không có bản ghi cho 50 user mới (`id > fanout_upper_bound`) | Có user đủ điều kiện trong phạm vi bị thiếu; user mới được thêm khiến fan-out kéo dài; bản ghi cho user không đủ điều kiện |
| TC-RETRY-01 | Outbox `pending`, `available_at = now() + 10 phút`; email `pending`, `available_at = now() + 10 phút` | Chạy từng worker trực tiếp; chạy hai sweep | Worker trả `Ok(())` không làm gì; sweep không chọn hai dòng | `status`, `attempts`, `lease_token`, `queued_at` không đổi; không có delivery | Dòng bị claim; `attempts` tăng; email được gửi |
| TC-RETRY-02 | Outbox `pending` đến hạn; bản ghi email `pending` đến hạn | (a) Hai task đồng thời gọi `OutboxDispatchWorker.perform` cùng id (mô phỏng job từ publish và job từ sweep/reaper). (b) Tương tự cho `SendEmailNotificationWorker`. (c) Unit: `OutboxDispatchWorker::max_retries() == 0`, `SendEmailNotificationWorker::max_retries() == 0` | Đúng một task claim được, task kia no-op | (a) `attempts = 1`; mỗi người nhận một bản ghi; outbox `processed`. (b) Đúng 1 delivery, `attempts = 1` | Fan-out chạy hai lần song song; hai delivery; `max_retries` khác 0 |
| TC-RETRY-03 | Fake SMTP luôn trả `451`; bản ghi email `pending` | Lặp: chạy worker, ghi lại `available_at − now()`, đẩy `available_at` về `now()`; tới khi bản ghi kết thúc | Đúng 5 lần thử rồi dừng | `attempts = 5`, `status = failed`, `failed_at` có giá trị; khoảng chờ sau lần 1..4 xấp xỉ 60, 120, 240, 480 giây (sai số ±2 s); lần chạy thứ 6 và sweep sau đó không làm gì | Nhiều hơn hoặc ít hơn 5 lần thử; backoff sai; bản ghi còn `pending` sau lần 5 |
| TC-RETRY-04 | Fake SMTP trả `451` lần đầu, `250` sau đó | Chạy worker một lần (ghi `pending`, `available_at` tương lai, `queued_at` NULL), rồi bỏ worker. Đẩy `available_at` về quá khứ. Chạy `email_notification_sweep` | Sweep enqueue (inline ở `ForegroundBlocking`) và email được gửi | `queued_at` được đặt bởi sweep; `status = sent`; `attempts = 2` | Bản ghi không bao giờ được chọn lại; `attempts` vượt 2 |
| TC-LEASE-01 | `outbox_lease_seconds = 3`; 10 lô; test chèn độ trễ 1 s giữa các lô (ngoài transaction, qua hàm service cấp thấp) | Worker A chạy fan-out (tổng ~10 s > lease). Song song, task B thử claim cùng outbox mỗi 200 ms | A hoàn tất; B không lần nào claim được | `lease_token` giữ nguyên giá trị của A suốt quá trình; `attempts = 1`; outbox `processed` bởi A | B claim thành công trong lúc A còn chạy; `attempts` tăng |
| TC-LEASE-02 | Outbox claim bởi A (token TA) | Đẩy `lease_expires_at` về quá khứ; B claim (token TB); sau đó A gọi gia hạn/checkpoint/hoàn tất với TA. Lặp lại cho email: A claim, hết hạn, B claim và gửi, A gọi `mark_sent` | Mọi câu ghi của A trả 0 dòng; A kết thúc `LeaseLost`; B hoàn tất | `lease_token = TB` cho tới khi B xong; `fanout_cursor` chỉ do B ghi; email `sent` một lần bởi B | A ghi được bất kỳ dòng nào sau khi B claim; outbox về `processed` bởi A; trạng thái của B bị ghi đè |
| TC-LEASE-03 | Outbox claim bởi A | A xử lý 2 lô rồi bị hủy (abort task). Đẩy lease về quá khứ. Chạy `outbox_sweep` rồi worker B | B tiếp tục từ checkpoint | `attempts = 2`; B chỉ insert bản ghi cho user có `id > fanout_cursor` lúc B claim; tổng số bản ghi đúng; outbox `processed`. Biến thể: `attempts = outbox_max_attempts` khi A chết → sweep đánh dấu `failed` với `lease_expired_after_max_attempts` | B làm lại từ đầu (cursor 0) khi checkpoint có giá trị; outbox kẹt `processing` |
| TC-AUTHMAIL-01 | Cùng harness `BackgroundQueue` với TC-QUEUE-RETRY-01 (biến thể `451`, `451`, `250`); fake SMTP ghi lại từng email | Đăng ký user mới | Email được gửi ở lần chạy thứ 3 | `task_data` của job chỉ có `user_id`, `kind`, `generation` (không chứa token, email, link); log và span không chứa token; `email_verification_token` = SHA-256 của token trong email cuối; token trong các email trước (nếu fake server đã ghi) cho `400 invalid_token`; `email_verification_generation` = 1 suốt quá trình | Token xuất hiện trong `task_data` hoặc log; token cũ vẫn xác minh được |
| TC-AUTHMAIL-02 | User chưa xác minh; job J1 (verification, thế hệ 1) đã enqueue nhưng chưa chạy | Người dùng bấm "gửi lại" (ngoài cooldown) → thế hệ 2, token bị xóa; J2 chạy và gửi T2; sau đó chạy J1 | J1 kết thúc không gửi | `email_verification_generation = 2`; hash = SHA-256(T2); verify T2 → `200`. Biến thể: user đã xác minh trước khi J2 chạy → J2 không gửi, token NULL | J1 gửi email hoặc ghi đè hash; T2 mất hiệu lực vì J1 |
| TC-PUB-CON-01 | Event `draft` hợp lệ | 10 task đồng thời gọi `POST /api/v1/admin/events/{event_id}/publish` (API-34) sau `Barrier`, chia đều cho `admin` và `admin2` | Mọi response `200` với cùng `published_at` | Đúng 1 dòng `outbox_events` với `dedupe_key = event.published:<id>`; `published_at` không đổi sau các lần gọi; sau khi chạy worker, mỗi người nhận đúng một `email_notifications` | Có response `409`/`500`; nhiều hơn 1 outbox; `published_at` khác nhau giữa các response |

Ghi chú Chuyển đổi: hàng TC-SPK-CON-01 của v1.2 (Speaker bị thu hồi trong lúc publish) không còn trong bộ test đích vì transaction publish không còn khóa dòng `users` của Speaker (test này vẫn chạy ở v1.2 cho tới khi bị thay, 15.7); kiểm tra "publish đồng thời với thay đổi quyền của người gọi, không bao giờ có outbox khi publish bị từ chối" được giữ ở TC-EVT-07, và kiểm tra "duyệt đồng thời với khóa tài khoản" ở TC-REV-03 (15.7).

#### 15.4.1. Regression test bổ sung ở v1.2

Cột "Bằng chứng" phân biệt: **DB** là bảo đảm chứng minh được bằng database assertion (trạng thái, bộ đếm, lease, thế hệ); **SMTP** là hành vi chỉ quan sát được qua fake SMTP server ghi lại từng message (số lần gửi, nội dung, `Message-ID`); **Queue** là hành vi của Loco queue chỉ quan sát được ở `BackgroundQueue` với worker loop thật. Test cần "dừng ở giữa" gọi các hàm service cấp thấp đã tách sẵn (`claim`, `revalidate`, `send`, `persist`; `request_password_reset_in_tx`) thay vì hook trong code production.

| ID | Preconditions | Thực hiện (đồng thời / fault injection) | Expected result | Database assertions | Failure conditions | Bằng chứng |
|---|---|---|---|---|---|---|
| TC-EMAIL-LEASE-01 | `max_sends_per_second = 1`, `rate_limit_max_wait_seconds = 1`, `email_claim_lease_seconds = 3`; 20 bản ghi `pending` đến hạn; fake SMTP trả `250` ngay | 4 task worker chạy song song, mỗi task lặp lấy id kế tiếp và gọi `perform`, trong 10 s | Mỗi job hoặc gửi (đã claim và revalidate trong lease) hoặc hoãn (không claim) | Mọi dòng `sent` có `attempts = 1`; mọi dòng chưa gửi có `status = pending`, `attempts = 0`, `available_at > now()`; không có dòng `sending` với `lease_expires_at < now()`; không có log `email_lease_lost_*` | Có dòng `attempts = 2` dù chỉ gửi một lần; có lease hết hạn trong lúc chờ hạn mức; số message SMTP > số dòng `sent` | DB, SMTP |
| TC-EMAIL-LEASE-02 | Bản ghi `pending`; fake SMTP đếm message | Worker A: `claim` (token TA). Fault: đẩy `lease_expires_at` về quá khứ. Worker B: `claim` (token TB), `revalidate`, `send`, `persist`. Sau đó A gọi `revalidate(TA)` và, nếu được, `send` | A dừng ở revalidate, không gửi | `lease_token` chỉ đổi một lần (TA → TB → NULL); `status = sent`, `attempts = 2`; log `email_lease_lost_before_send` từ A | `revalidate(TA)` trả dòng; fake SMTP nhận 2 message | DB, SMTP |
| TC-EMAIL-LEASE-03 | Bản ghi `pending` đến hạn | 10 task cùng gọi `claim` sau `Barrier`; lặp 100 vòng (reset dòng mỗi vòng). Biến thể: A đã revalidate (lease gia hạn), B gọi `claim` | Đúng một task nhận dòng mỗi vòng; ở biến thể, B không claim được | Mỗi vòng `attempts = 1`, `lease_token` bằng token của task thắng; ở biến thể `lease_token = TA` tới khi A ghi kết quả | Hai task cùng nhận dòng; B claim được khi lease của A còn hiệu lực | DB |
| TC-EMAIL-LEASE-04 | Bản ghi `pending`; fake SMTP trả `250` và ghi `Message-ID` | A: `claim`, `revalidate`, `send` (SMTP chấp nhận). Fault: bỏ bước `persist` (mô phỏng crash/DB lỗi). Đẩy `lease_expires_at` về quá khứ. Chạy `email_notification_sweep`, rồi worker B. Biến thể: `attempts = email_max_attempts` khi A crash | Dòng được phục hồi; B gửi lại (trùng là rủi ro đã ghi nhận) và log `email_outcome_unknown_resend`. Biến thể: sweep đánh dấu `failed` | Sau B: `status = sent`, `attempts = 2`, `send_started_at` khác NULL. Biến thể: `status = failed`, `last_error_code = outcome_unknown`, không còn dòng `sending` | Dòng kẹt `sending` sau sweep; `attempts` vượt giới hạn; không có dấu hiệu `outcome_unknown`; hai message có `Message-ID` khác nhau | DB (phục hồi), SMTP (đúng 2 message, cùng `Message-ID`) |
| TC-AUTH-STALE-01 | User `active`; `request_password_reset_in_tx` đã commit (`password_reset_generation = 1`); job J1 `{password_reset, generation: 1}` chưa chạy | User đổi mật khẩu (FR-USER-03) → thế hệ 2. Sau đó chạy `AuthEmailWorker.perform(J1)` | `Ok(())`, không gửi | `password_reset_generation = 2`; `reset_token` NULL; `reset_sent_at` NULL; log `stale_or_ineligible` | `reset_token` khác NULL; có message reset | DB, SMTP (mailer stub `deliveries()` rỗng) |
| TC-AUTH-STALE-02 | User `active` | (a) Yêu cầu A (thế hệ 1, J1); đẩy `reset_requested_at` lùi 61 s; yêu cầu B (thế hệ 2, J2). Chạy J2 rồi J1; lặp với thứ tự J1 rồi J2. (b) `BackgroundQueue`: thực hiện hai yêu cầu trước khi worker chạy | (a) Chỉ J2 phát hành token ở cả hai thứ tự. (b) Hai job riêng biệt tồn tại trong queue | (a) `password_reset_generation = 2`; `reset_token = sha256(T2)`; reset bằng T2 → `200`. (b) Hai dòng `pg_loco_queue` với `unique_key` `auth:password_reset:<id>:1` và `:2` | (a) J1 gửi email hoặc ghi token. (b) Yêu cầu B bị gộp vào job của A (chỉ một dòng queue) | DB, SMTP, Queue (b) |
| TC-AUTH-STALE-03 | User `active`, yêu cầu reset thế hệ 1, job J | Fake SMTP nhận message rồi không trả lời quá `send_timeout` (email đã tới, worker coi là timeout → `Err`). Người dùng reset bằng token T1 trong message → thế hệ 2. Gọi lại `perform(J)` (mô phỏng retry) | Lần chạy lại không phát hành token mới | `password_reset_generation = 2`; `reset_token` NULL; mật khẩu là mật khẩu mới | Có reset token mới; có message thứ hai | DB, SMTP |
| TC-AUTH-STALE-04 | `BackgroundQueue`, `queue.reaper.age_minutes = 1` (config test); job J (thế hệ 1) đã enqueue | Fault: đặt dòng `pg_loco_queue` của J sang `processing`, `updated_at = now() - 2 phút` (mô phỏng worker chết); user đổi mật khẩu → thế hệ 2; khởi động worker loop | Reaper đưa J về `queued`; J chạy, thấy thế hệ lệch, kết thúc | Dòng queue của J `completed`; `reset_token` NULL; `password_reset_generation = 2` | J phát hành token; J `failed` hoặc chạy lặp | DB, Queue |
| TC-AUTH-STALE-05 | User chưa xác minh | (a) Hai job thế hệ 1 và 2 (verification) chạy đồng thời sau `Barrier`. (b) Hai job **cùng** thế hệ 2 (enqueue lặp) chạy đồng thời | (a) Chỉ job thế hệ 2 phát hành token. (b) Cả hai có thể gửi; chỉ token của transaction commit sau có hiệu lực | (a) `email_verification_token = sha256(T2)`. (b) `email_verification_token` bằng SHA-256 của đúng một trong hai token đã gửi; token còn lại → `invalid_token`. Cả hai: `email_verification_token IS NULL` ⇔ `email_verification_sent_at IS NULL`; thế hệ không bị worker thay đổi; không có `40P01` | Hash không khớp token nào đã gửi; token có mà `sent_at` NULL; deadlock hoặc lock timeout | DB, SMTP |
| TC-FAN-BOUND-01 | Event `draft`; batch_size = 2 | T1 mở transaction, insert user U (đủ điều kiện) nhận `id = k`, **chưa commit**. T2 insert user V đủ điều kiện, commit (`id = k + 1`). Publish → `fanout_upper_bound = k + 1` (T1 chưa thấy). (a) Commit T1, rồi chạy fan-out. (b) Chạy fan-out tới khi `fanout_cursor >= k` (lô chứa vị trí của U đã qua), rồi commit T1, chạy tiếp. Cả hai: tạo user W sau publish | (a) U nhận bản ghi. (b) U không nhận. W không nhận ở cả hai | `fanout_upper_bound = k + 1`. (a) có bản ghi cho U, V. (b) có cho V, không cho U. Không có bản ghi cho W (`id > fanout_upper_bound`). Outbox `processed` trong cả hai | (a) thiếu U; W có bản ghi; fan-out không kết thúc | DB |
| TC-QUEUE-RETRY-01 | `BackgroundQueue` (`config/test_queue.yaml`), worker loop thật; `auth_email.max_retries = 3`, `retry_backoff_seconds = 1`; fake SMTP luôn trả `451`. Biến thể: `451`, `451`, rồi `250` | Enqueue một job `AuthEmailWorker` hợp lệ; theo dõi dòng `pg_loco_queue` sau mỗi lần chạy | Loco chạy job 4 lần rồi đánh dấu `failed`. Biến thể: `completed` ở lần chạy thứ 3 | Sau lỗi thứ n (n = 1..3): `attempts = n`, `status = queued`, `run_at` ≈ thời điểm lỗi + `1 s · 2^(n−1)` (sai số ±0,5 s). Sau lỗi thứ 4: `attempts = 4`, `status = failed`. Biến thể: `attempts = 2`, `status = completed` | Không retry; quá 4 lần chạy; `run_at` không lùi theo backoff; job còn `queued` sau lần 4 | Queue, SMTP (4 lần kết nối) |

### 15.5. Hạ tầng test cho lỗi email, storage và migration

- **Fake SMTP server** (Hiện trạng v1.2, `tests/support/fake_smtp.rs`): một `tokio::net::TcpListener` trong test, kịch bản hóa phản hồi (không trả lời, `451`, `550`, `250`). Worker được trỏ tới cổng của listener bằng cách dựng `AppContext` test với mailer SMTP tùy biến (V10, **đã xác minh**: `into_builder().mailer(..)`). Không đổi ở v1.3.
- Kiểm thử thủ công với Mailpit trong development.
- **Storage harness** (Đích v1.3, `tests/support/storage.rs`): dựng `AppContext` với `Storage` (driver bộ nhớ của Loco cho test logic; MinIO cho test "Storage", endpoint dạng path-style, bucket tạo mới cho mỗi lần chạy). Helper: `put_object(object_key, bytes)` mô phỏng bước `PUT` của trình duyệt, `put_via_presigned(url, headers, bytes)` gọi HTTP thật tới MinIO, `object_exists(key)`, `fail_next_delete()` chèn lỗi cho `storage.delete`, `fail_next_stat(kind)` và `fail_next_download(kind)` chèn lỗi có `kind` NotFound, PermissionDenied, tạm thời hoặc khác cho `storage.stat` và `download_stream`, `next_stat_without_content_length()` cho lần `stat` kế tiếp trả `content_length = None`, `fail_next_presign()` làm lần `presign_put` hoặc `presign_get` kế tiếp thất bại cục bộ (TC-FILE-18). **[Verify V18, V19, V22]**.
- **Đồng hồ**: không dùng thời gian giả trong process; test đẩy các cột thời gian (`upload_expires_at`, `ended_at`, `reviewed_at`, `events.starts_at`, `events.cancelled_at`, `speaker_application_closes_at`) về quá khứ bằng `UPDATE`, như đã làm cho `available_at` và `lease_expires_at`.
- **Harness migration** (Chuyển đổi, `tests/migration`): tạo DB riêng, chạy `Migrator::up(db, Some(n))`, nạp FX-V12 (15.3.8) từ file SQL trong `tests/migration/fixtures`, chạy bước kế tiếp rồi assert. Danh sách ký hiệu cũ được phép trong thư mục này là ngoại lệ của TC-ROLE-04. **[Verify V24]**.

### 15.6. CI

1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`.
2. `cargo test` với service Postgres (container) cùng phiên bản production.
3. **Đích v1.3**, từ M4: job có service container MinIO chạy các test "Storage" của TC-FILE (15.3.6).
4. **Chuyển đổi**, từ M1: job migration chạy TC-MIG: migrate từ DB trống tới bước hiện tại; nạp FX-V12 rồi migrate từng bước; so schema theo TC-MIG-06. Bước kiểm tra "`db down` 1 bước rồi `migrate` lại" của v1.2 chỉ giữ cho migration cuối cùng khi nó có `down` đảo ngược được; `down` của các migration dữ liệu (M2, M3, M5) có thể là no-op có chú thích, vì rollback ở môi trường dùng chung là phục hồi từ bản sao lưu (16.3, ADR-023).
5. Cổng tĩnh: snapshot danh sách route (TC-ROLE-02) và `rg` ký hiệu cũ (TC-ROLE-04).
6. `cargo audit`, `cargo deny check`; từ M4 kèm cây phụ thuộc OpenDAL (V25).
7. Build Docker image (gồm bước build SPA, mục 14), quét image.

Mục tiêu coverage không đặt bằng con số; tiêu chí là mọi mục trong 15.3 và 15.4, và mọi ô ❌ trong ma trận 7.13, đều có test, và không test nào của họ hồi quy (15.3.2, 15.4, 15.4.1) bị xóa hay làm yếu khi chuyển đổi.

### 15.7. Ánh xạ test tích hợp v1.2 sang v1.3

Mục này cho biết mỗi test hiện có (Phase 2 đến 5, cộng các test Phase 6 chạm tới miền nghiệp vụ) được **giữ**, **sửa fixture**, **viết lại**, **thay thế** hay **gỡ**, và phase nào làm việc đó. Số test theo từng file lấy từ bộ test trên `main` (`3a495eb`). Trong cột Phase: M1 đến M5 theo 16.4. Test chỉ được gỡ trong cùng release với tính năng thay nó (16.3).

#### 15.7.1. Theo mã TC

| TC id (v1.2) | Nơi (`tests/`) | Xử lý | Thay bằng ở v1.3 | Phase |
|---|---|---|---|---|
| TC-AUTH-01..05, TC-AUTHMAIL-01, 02, TC-AUTH-STALE-01..05, TC-QUEUE-RETRY-01 | `requests/auth.rs`, `workers/auth_email.rs`, `workers/stale.rs`, `queue/*` | Giữ nguyên | Không đổi | Mọi phase |
| TC-CON-01..05 | `services/registration_concurrency.rs` | Giữ, sửa fixture (đổi tên bảng, event không còn `speaker_id`) | Cùng assertion, tính trên `event_participations` (`attendee`, `registered`) | M1 |
| TC-AZ-07 | `requests/registrations_write.rs` | Giữ | Cùng assertion | M1 |
| TC-AZ-09 | `requests/admin_users.rs` | Giữ | Cùng assertion | Không đổi |
| TC-PUB-01, 03 | `requests/events_write.rs` | Giữ, đổi đường dẫn (API-34) và actor (`admin`) | Cùng assertion | M2 |
| TC-PUB-04, TC-OBX-01, 02 | `workers/outbox_publish.rs` | Giữ, sửa fixture (publish bởi `admin`, event không có Speaker) | Cùng assertion | M2 |
| TC-PUB-CON-01 | `services/notification_concurrency.rs`, `services/event_concurrency.rs` | Giữ, đổi chủ thể: mười lời gọi chia cho hai Admin | Cùng assertion (15.4) | M2 |
| TC-WRK-01..04, TC-MAIL-01..07, TC-FAN-01..04, TC-FAN-BOUND-01, TC-RETRY-01..04, TC-LEASE-01..03, TC-EMAIL-LEASE-01..04 | `workers/email_notification.rs`, `workers/outbox.rs`, `services/notification_concurrency.rs` | Giữ, sửa fixture (`insert_event` bỏ `speaker_id`; `env.speaker_id` trong `email_notification.rs` được bỏ) | Cùng assertion (TC-NOTI-03) | M2 |
| TC-AZ-01..06, TC-AZ-08 | `requests/events_write.rs`, `requests/events_read.rs`, `requests/registrations_read.rs` | **Viết lại** | TC-AZ-01..06, TC-AZ-08 mới (15.3.3) | M2 (TC-AZ-04: M3) |
| TC-SPK-01 | `services/speaker_concurrency.rs` | **Gỡ** | TC-SUB-03 | M3 |
| TC-SPK-02 | `services/speaker_concurrency.rs`, `requests/admin_speaker_applications.rs` | **Gỡ** | TC-REV-01 | M3 |
| TC-SPK-CON-01 (a), (c) | `services/notification_concurrency.rs`, `services/event_concurrency.rs` | **Gỡ** | TC-EVT-07 (và phần "không có outbox khi publish bị từ chối" của TC-PUB-CON-01) | M2 |
| TC-SPK-CON-01 (b) | `services/speaker_concurrency.rs` | **Gỡ** | TC-REV-03 (duyệt với khóa tài khoản), TC-EVT-07 (b) (chứng minh khóa bằng test xác định) | M3 |

#### 15.7.2. Theo file

| File (`tests/`) | Số test | Xử lý | Chi tiết | Phase |
|---|---|---|---|---|
| `requests/auth.rs` | 25 | Giữ | Không đổi | — |
| `requests/jwt.rs` | 9 | Sửa nhẹ | `current_user_builds_the_actor_from_the_stored_role_and_status` dùng `Role` hai giá trị; các test khác giữ | M3 |
| `requests/me.rs`, `requests/errors.rs`, `requests/client_ip.rs` | 6, 7, 1 | Giữ | `errors.rs` bổ sung phép kiểm tra shape cho mã lỗi mới (12.2) khi mã đó xuất hiện | M3 |
| `requests/security_fixes.rs` | 6 | Viết lại một phần | `nul_in_free_text_is_validation_failed_not_500` và `control_characters_are_stripped_and_newlines_kept_in_multiline_fields` đổi trường kiểm tra từ trường Speaker/event v1.2 sang `topic_title`, `topic_description`, `speaker_bio`, `notes_to_admin`, `review_note`; 4 test còn lại giữ | M3 |
| `requests/ops_report.rs` | 8 | Sửa fixture | `registration_counter_drift_breaches_threshold` dùng `event_participations`; thêm ca `approved_speaker_count` lệch | M1, M2 |
| `requests/speakers.rs` | 6 | **Gỡ** | Hồ sơ Speaker của v1.2 (`/me/speaker-profile`, `/speakers/{id}`) không còn: TC-ROLE-02 kiểm tra route đã gỡ; chương trình công khai thay bằng TC-PRG-01..04 | M3 |
| `requests/speaker_applications.rs` | 9 | **Gỡ** | Thay bằng `requests/speaker_submissions.rs` (TC-SUB-01..08); các ý "hai đơn pending", "người dùng khác 404", "validate từng trường", "không echo nội dung" được chuyển thành TC-SUB-02, 03, TC-AZ-04 | M3 |
| `requests/admin_speaker_applications.rs` | 14 | **Gỡ** | Thay bằng `requests/admin_speaker_submissions.rs` (TC-REV-01..08); `approve_promotes_the_applicant_and_writes_the_profile` và `re_approval_after_revocation_upserts_the_existing_profile` bị bỏ vì không còn đổi role hay hồ sơ | M3 |
| `requests/admin_users.rs` | 25 | Sửa nhiều | Gỡ 3: `revoke_speaker_demotes_and_keeps_the_profile`, `revoke_non_speaker_is_an_invalid_transition`, `revoke_reason_rules_and_unknown_id` (route đã gỡ; Q30 hết hiệu lực). Viết lại 4: `list_filters_by_role_and_status` (giá trị `speaker` thành `400 validation_failed`), `detail_counts_managed_events_in_every_status` (thay `managed_event_count` bằng `registration_count` và `speaker_submission_count`), `detail_returns_the_admin_view`, `suspend_and_revoke_log_pids_and_reason_length_but_not_the_reason` (chỉ còn `suspend`). Giữ 18 test còn lại | M2 (`detail_counts_managed_events_in_every_status`), M3 (phần còn lại) |
| `requests/events_read.rs` | 23 | Sửa nhiều | Gỡ 6: `an_ex_speaker_cannot_read_their_own_draft`, `speaker_card_handles_missing_profile_and_missing_speaker`, `public_list_loads_speaker_cards_for_the_whole_page`, `my_events_lists_own_events_in_every_status`, `my_events_never_carries_the_online_link`, `my_events_requires_the_speaker_role` (`GET /me/events` và thẻ Speaker không còn). Viết lại 6: `tc_az_05_a_draft_is_visible_to_its_manager_only` (TC-AZ-05), `tc_az_08_online_url_for_managers_and_not_for_unregistered` (TC-AZ-08), `event_view_has_the_documented_shape` (`EventView` mới), `public_list_filters_by_location_type_and_speaker` và `public_list_combines_every_filter` (bỏ bộ lọc `speaker_id`), `admin_list_returns_every_event_including_foreign_drafts` (đường dẫn API-30). Giữ 11 test còn lại (`public_list_items_are_summaries` sửa nhẹ: không còn khóa `speaker`) | M2 |
| `requests/events_write.rs` | 38 | Sửa nhiều | Gỡ 6: `speaker_creates_a_draft_of_their_own`, `create_speaker_not_eligible`, `a_speaker_sending_speaker_id_is_forbidden`, `admin_reassigns_and_clears_the_speaker`, `publish_requires_an_eligible_speaker` (thay bằng TC-EVT-02), `admin_still_manages_a_published_event_whose_speaker_was_revoked`. Viết lại 9: `admin_creates_with_and_without_a_speaker` (TC-EVT-01), `tc_az_01_pending_applicant_cannot_create`, `tc_az_02_rejected_applicant_cannot_create`, `tc_az_03_revoked_speaker_loses_event_creation`, `tc_az_06_speaker_cannot_create_for_someone_else`, `tc_az_04_other_speakers_events_are_protected` (cả năm thay bằng TC-AZ-01..04, 06), `admin_manages_any_event` (chỉ còn Admin, TC-EVT-01), `an_invalid_body_on_someone_elses_draft_is_400_like_for_any_event` (người không phải Admin nhận `403`), `patch_speaker_id_is_trimmed_and_timezone_is_length_limited` (giữ phần timezone). Giữ 23 test còn lại với đường dẫn `/api/v1/admin/events` và actor `admin`; `create_validation_rules`, `patch_draft_accepts_every_field`, `patch_published_allows_content_time_location_capacity_and_deadlines` thêm trường `speaker_applications_enabled`, `speaker_application_closes_at`, `speaker_materials_closes_at`, `max_speakers` | M2 |
| `requests/registrations_read.rs` | 14 | Sửa vừa | Gỡ 1: `attendees_owner_of_a_draft_and_a_demoted_owner`. Viết lại 5: `attendees_owner_sees_names_without_emails_and_admin_sees_emails` và `attendees_access_matrix` (chỉ Admin xem danh sách, API-36), `event_detail_viewer_carries_the_viewers_registration` (thành `viewer.participation`), `tc_az_08_registered_viewer_sees_the_online_url_and_lists_never_do` (TC-AZ-08), `admin_user_detail_counts_registered_registrations` (`registration_count`, `speaker_submission_count`). Giữ 8 test còn lại (fixture) | M1, M2 |
| `requests/registrations_write.rs` | 21 | Sửa nhẹ | Viết lại `speakers_and_admins_may_register_even_for_their_own_event` thành TC-PART-02 và TC-SUB-08 (không còn Speaker sở hữu event); `reregistering_after_a_cancel_keeps_the_pid` giữ assertion, đổi cơ chế sang kích hoạt lại (TC-PART-09); `assert_invariant` dùng `event_participations`; 19 test còn lại giữ | M1 |
| `requests/notification_preferences.rs`, `requests/admin_notifications.rs` | 17, 13 | Giữ | Không có tham chiếu Speaker | — |
| `security/events.rs` | 7 | Viết lại một phần | Viết lại 4: `a_foreign_draft_is_indistinguishable_from_a_missing_event` (người không phải Admin nhận `404`), `a_foreign_published_event_is_forbidden_not_hidden` (người không phải Admin nhận `403` ở route Admin), `privileged_fields_in_a_create_body_are_ignored`, `privileged_fields_in_a_patch_body_are_ignored` (TC-AZ-06). Giữ 3 | M2 |
| `security/registrations.rs` | 8 | Viết lại một phần | Viết lại 2: `attendee_list_has_one_404_body_and_one_403_body`, `list_attendees_applies_the_email_policy_itself` (chỉ Admin). Giữ 6 | M2 |
| `security/speakers.rs` | 6 | **Gỡ** | Thay bằng `security/submissions.rs` (BOLA đơn và tệp, mass assignment, không echo nội dung, không lộ khóa và URL ký trước: TC-AZ-04, TC-AZ-06, TC-FILE-01, 12) | M3, M4 |
| `security/notifications.rs`, `security/payload.rs` | 4, 1 | Giữ | — | — |
| `services/speaker_concurrency.rs` | 8 | **Gỡ** | `two_concurrent_submissions_create_one_pending_application` và `ten_concurrent_submissions_...` thành TC-SUB-03; `approve_and_reject_race_has_one_winner_per_round` thành TC-REV-01; `approve_and_suspend_applicant_race_ends_in_a_serialisable_state` thành TC-REV-03; `approve_on_a_locked_application_is_503_with_retry_after` thành `approve_on_a_locked_submission_is_503_with_retry_after` (mới); `revoke_waits_for_a_for_share_lock_on_the_speaker_then_succeeds` và `revoke_and_suspend_race_both_succeed_and_bump_the_token_version_twice` bị gỡ (không còn `revoke`); `suspend_on_a_locked_user_is_503_with_retry_after` chuyển sang `services/concurrency.rs` | M3 |
| `services/event_concurrency.rs` | 14 | Sửa nhiều | Gỡ 8: `publish_waits_for_the_speaker_row_and_is_refused_after_the_revoke`, `update_and_cancel_wait_for_the_speaker_row_and_are_refused_after_the_revoke`, `create_waits_for_the_users_rows_and_sees_the_revoke`, `reassign_waits_for_the_new_speaker_row_and_sees_the_revoke`, `publish_vs_revoke_ends_in_a_serialisable_state_every_round`, `update_vs_revoke_...`, `create_vs_revoke_...`, `reassign_vs_revoke_of_the_new_speaker_...` (thay bằng TC-EVT-07). Giữ 6: `cancel_waits_for_the_event_row_and_sees_the_publish`, `capacity_change_is_judged_against_the_registrations_committed_while_it_waited`, `cancel_vs_publish_ends_in_a_serialisable_state_every_round`, `ten_concurrent_publishes_all_succeed_with_one_published_at`, `concurrent_capacity_updates_keep_the_capacity_invariant`, `publish_on_a_locked_event_is_503_with_retry_after` | M2 |
| `services/registration_concurrency.rs` | 12 | Sửa fixture | TC-CON-01..05 và các test khóa giữ assertion | M1 |
| `services/notification_concurrency.rs` | 7 | Sửa vừa | `tc_pub_con_01_ten_publishes_one_outbox_row_one_email_per_recipient`: năm lời gọi của Speaker đổi thành `admin2`; gỡ `tc_spk_con_01_a_a_refused_publish_writes_no_outbox_row` và `tc_spk_con_01_c_publish_vs_revoke_leaves_an_outbox_row_exactly_when_it_published` (thay bằng TC-EVT-07); `tc_retry_02_*`, `tc_email_lease_03_variant_*`, `acceptance_kill_the_dispatcher_mid_fan_out_and_restart` giữ | M2 |
| `services/concurrency.rs`, `services/db_errors.rs` | 7, 2 | Giữ / sửa nhẹ | `db_errors.rs`: thêm các hàng `CONSTRAINT_ERRORS` mới (`uq_event_participations_active`, `ck_events_approved_speaker_count_range`, `uq_speaker_submission_files_one_active`, `uq_speaker_submission_files_one_pending`) | M1, M3, M4 |
| `models/users.rs` | 10 | Sửa nhẹ | `check_constraints_reject_bad_rows` đổi `ck_users_role` thành `('user','admin')` sau M3 | M3 |
| `models/events.rs` | 6 | Viết lại một phần | `check_constraints_reject_bad_rows` và `valid_rows_of_every_status_insert` bỏ `ck_events_speaker_required`, thêm `ck_events_speaker_limit`, `ck_events_approved_speaker_count_range`, `ck_events_deadlines` mới (TC-EVT-03); `lock_helpers_lock_rows_in_order` theo thứ tự khóa mới (5.6); 3 test còn lại giữ | M1, M2 |
| `models/event_registrations.rs` | 9 | Đổi tên thành `models/event_participations.rs`, viết lại một phần | `check_constraints_reject_bad_rows` (ràng buộc mới), `unique_constraints_map_to_domain_errors` (`uq_event_participations_active` thành `participation_conflict`), `upsert_inserts_reactivates_and_refuses_a_registered_row` (quy tắc kích hoạt lại thay cho `ON CONFLICT`, 6.5); 6 test còn lại sửa tên bảng | M1 |
| `models/speakers.rs` | 9 | **Gỡ** | Thay bằng `models/speaker_submissions.rs` (M1) và `models/speaker_submission_files.rs` (M4) với test CHECK, unique, hook `updated_at`, `truncate` | M1, M3 |
| `models/notifications.rs` | 12 | Giữ | Thêm ca CHECK mở rộng chỉ khi 10.13.1 được duyệt | — |
| `workers/outbox_publish.rs` | 7 | Sửa fixture | `create_speaker` đổi thành `create_admin`; `draft(ctx, speaker_id)` bỏ tham số; actor publish là `admin`; assertion giữ nguyên | M2 |
| `workers/outbox.rs`, `workers/stale.rs`, `workers/auth_email.rs`, `workers/mailpit.rs` | 24, 9, 12, 1 | Giữ | — | — |
| `workers/email_notification.rs` | 34 | Sửa fixture | Struct `Env` bỏ `speaker_id`; các lời gọi `insert_event(.., env.speaker_id, Some(env.speaker_id), ..)` đổi chữ ký; thêm TC-NOTI-01 (không có Speaker trong email) | M2 |
| `queue/{retry,unique,reaper}.rs` | 2, 3, 3 | Giữ | — | — |
| `tasks/check_registration_counters.rs` | 2 | Viết lại | Bảng `event_participations`; thêm ca `approved_speaker_count` lệch | M1, M2 |
| `tasks/complete_past_events.rs` | 2 | Sửa fixture | Event không có Speaker | M2 |
| `tasks/create_admin.rs` | 2 | Giữ | — | — |
| `support/mod.rs`, `support/testkit.rs` | helper | Viết lại | Bỏ `create_speaker`, `make_speaker`, `valid_application_body`; `insert_event(ctx, speaker_id, ..)` đổi thành `insert_event(ctx, created_by, status, overrides)`; `valid_event_body` bỏ `speaker_id`, thêm trường cấu hình mới; thêm `insert_participation`, `insert_submission`, `valid_submission_body`, `storage` harness và fixture FX-V12 | M1 đến M4 |

#### 15.7.3. Test mới và file đề xuất

| File mới (`tests/`) | Họ | Phase |
|---|---|---|
| `requests/admin_events.rs` (có thể là `events_write.rs` đã sửa) | TC-EVT-01..06 | M2 |
| `services/event_concurrency.rs` (bổ sung) | TC-EVT-07 | M2 |
| `requests/participations.rs`, `services/participation_concurrency.rs`, `models/speaker_submissions.rs` (TC-PART-10) | TC-PART-01..10 | M1, M3 |
| `requests/speaker_submissions.rs` | TC-SUB-01..08 | M3 |
| `requests/admin_speaker_submissions.rs`, `services/review_concurrency.rs` | TC-REV-01..08 | M3 |
| `requests/program.rs` | TC-PRG-01..04 | M3 |
| `requests/submission_files.rs`, `tasks/submission_file_cleanup.rs`, `services/submission_file_concurrency.rs`, `models/speaker_submission_files.rs` | TC-FILE-01..18 | M4 |
| `requests/removed_routes.rs`, `authz` unit tests trong `src/authz` | TC-ROLE-01..05 | M3 (TC-ROLE-04 sau M5) |
| `workers/email_notification.rs`, `services/notification_concurrency.rs` (bổ sung) | TC-NOTI-01..04 (lõi), TC-NOTI-05..08 (tùy chọn) | M2, M3 |
| `migration/*.rs` | TC-MIG-01..08 | M1 đến M5 |
| `security/submissions.rs` | BOLA, mass assignment, không rò rỉ trên đơn và tệp | M3, M4 |

---

## 16. Development Roadmap

Lộ trình v1.3 không còn là lộ trình xây mới từ đầu. Phase 1 đến 5 đã được hiện thực trên mô hình Speaker toàn cục của v1.2 và nằm trên `main`; Phase 6 đã làm dở và đang tạm dừng. Từ v1.3, lộ trình là **chuyển đổi từng bước từ hệ thống đang chạy** sang mô hình Admin quản lý event và Speaker theo từng event, theo thứ tự:

1. **16.1** ghi lại Phase 1 đến 5 như lịch sử (Hiện trạng v1.2).
2. **16.2** ghi lại Phase 6 đã làm đến đâu, vì sao tạm dừng, và điều kiện nối lại.
3. **16.3** là kế hoạch chuyển đổi miền nghiệp vụ (Chuyển đổi): bảng, cột, dữ liệu, endpoint, policy, test, trình tự triển khai, rollback, phụ thuộc trước khi nối lại Phase 6.
4. **16.4** chia kế hoạch thành các phase M1 đến M5, mỗi phase là một release có tiêu chí chấp nhận.
5. **16.5** là phase đánh giá lại Phase 6 (P6-R) sau khi chuyển đổi xong; Phase 6 chỉ nối lại sau P6-R.
6. **16.6** là sơ đồ phụ thuộc.

**Cổng G0.** Không có phase M nào được bắt đầu khi chưa có hai điều kiện: (1) Draft v1.3 (tài liệu này) được người dùng duyệt; (2) người dùng cho phép triển khai bằng một yêu cầu riêng. Tài liệu này không cấp phép đó. Mọi mô tả trong 16.3 đến 16.5 là thiết kế, chưa được hiện thực.

### 16.1. Phase 1–5 đã hoàn thành (v1.2)

**Hiện trạng v1.2.** Năm phase dưới đây đã hoàn thành, đã kiểm chứng cục bộ và nằm trên `main`. Mô tả đầy đủ công việc và tiêu chí chấp nhận của từng phase nằm ở 0.4 đến 0.8 và trong `.agents/tasks/phase1..phase5/` (`PLAN.md`, `REPORT.md`, `verification-notes.md`, các `review-*.md`). Cột cuối cho biết phần nào bị v1.3 thay đổi.

| Phase | Kết quả chính | Hoàn thành, commit | Test khi hoàn thành | Phần bị v1.3 thay đổi |
|---|---|---|---|---|
| 1. Project Foundation | Dự án Loco 1.3.1 với PostgreSQL, auth theo mục 7, khung lỗi, config 3 môi trường, `AuthEmailWorker` và helper `enqueue_auth_email`, `CurrentUser`, `RequireAdmin`, `ValidJson`, `AppError`, task `create_admin`, endpoint #1–10, CI. Migration `m20261201_000001_extend_users` | 2026-11-13, `edab647`..`6cb175d`; kết quả: `.agents/tasks/phase1/REPORT.md` | 30 unit + 99 integration | Enum `Role` bỏ `Speaker` và `ck_users_role` đổi (M3); cấu hình CORS và `FRONTEND_ORIGIN` được bỏ (mục 13). Phần xác thực, thế hệ yêu cầu, JWT giữ nguyên |
| 2. Speaker Management | Migration `m20261215_000001_speakers` (`speaker_applications`, `speaker_profiles`), module `authz`, service `speakers`, endpoint #18–23, #33–41 | 2026-11-13, `01de81d`..`ff8662e` | 49 unit + 173 integration (tích lũy) | **Toàn bộ miền Speaker toàn cục bị thay** (M3): đơn Speaker, hồ sơ, duyệt đổi role, `revoke-speaker`. Phần quản lý tài khoản (#37–40) giữ |
| 3. Event Management | Migration `m20261220_000001_events` (`events.speaker_id`), service `events`, endpoint #24–30, #17, #42, task `complete_past_events` | 2026-11-13, `cc10832`..`c9481bf` | 58 unit + 266 integration (tích lũy) | Sở hữu event theo `speaker_id` và route `/events` ghi bị thay bằng route `/admin/events` (M2); vòng đời event, task `complete_past_events` giữ |
| 4. Event Registration | Migration `m20261225_000001_event_registrations`, service `registrations`, endpoint #14–16, #31, #32, truy vấn đối soát counter | 2026-11-14, `7ab4203`..`6df00ce` | 66 unit + 332 integration (tích lũy) | Bảng đổi tên thành `event_participations` (M1); cơ chế khóa dòng event, counter, CHECK (6.11, ADR-011) **giữ nguyên** |
| 5. Notifications | Migration `m20261230_000001_notifications`, outbox, `OutboxDispatchWorker`, `SendEmailNotificationWorker`, sweep, endpoint #11–13, #43–45 | 2026-11-14, `c1ed893`..`0557272` | 113 unit + 450 integration (tích lũy) | Chỉ template và người publish (M2). Mọi cơ chế ở mục 10 **giữ nguyên** |

Bộ test trên `main` sau các bản sửa Phase 6 là 133 unit (1 test `ignore`) + 465 integration. Danh sách và số liệu migration thực tế (6 file) ở 5.1; không còn kế hoạch 8 file của v1.1.

### 16.2. Phase 6: Production Readiness (đã nối lại qua P6-R và hoàn thành 2026-11-15)

**Cập nhật trạng thái (2026-11-15).** Sau khi hoàn thành toàn bộ chuyển đổi v1.3 (M1 đến M5 ở 16.4) và xây dựng Vite + React SPA cùng origin, Phase 6 đã được đánh giá lại và cập nhật theo mô hình v1.3 tại **P6-R (16.5)** và hoàn tất **Tích hợp Phase 6** trên `main` (xem tóm tắt ở 0.9).

**Lịch sử tạm dừng ở đường cơ sở v1.2 (`3a495eb`, 2026-11-14).** Ngày 2026-11-14, Phase 6 từng **tạm dừng** sau WS-A..WS-D để không hoàn tất trên mô hình Speaker cũ; nhánh `wip/phase6-ws-a-review-fixes` không được merge và hiện không còn tồn tại dưới dạng ref (các bản sửa WS-A đã được hoàn thiện trên `main` ở `b72b283` và duyệt ở `a2d2e07`). `.agents/HANDOFF.md` và `.agents/tasks/phase6/PROGRESS.md` phản ánh điểm dừng lịch sử trước khi có cập nhật P6-R này. Bảng dưới đây lưu lại chuỗi commit nền v1.2 và trạng thái sau khi đã nối lại qua P6-R (2026-11-15):

| Bước | Nội dung | Commit nền v1.2 trên `main` | Trạng thái (cập nhật 2026-11-15) |
|---|---|---|---|
| Kế hoạch | `PLAN.md` (P1–P11), nền tảng VM trung lập (Q8 đã quyết) | `39bcc25` | Hoàn thành |
| WS-A | Dockerfile, nginx, compose production, vai trò DB (`app_owner`, `app_runtime`, `app_queue` với schema `loco_queue`), `release.sh`, `smoke.sh` | `f27fefc`; checkpoint dừng `3f83a47`; sửa theo review `b72b283`; ghi duyệt `a2d2e07` | Review gốc **APPROVED**; đã cập nhật SPA + OpenDAL (`storage_aws_s3`) + `STORAGE_*` + `harden.sql` v1.3 ở P6-R (16.5) |
| WS-B | Backup và diễn tập khôi phục, task `ops_report`, truy vấn giám sát, runbook | `83029f2`, `800e0ec`, `1bfef14` | Review gốc **APPROVED**; đã cập nhật `restore.sh`, `ops.rs`, `queries.sql` (Queries 6 & 8), `db-restore.md` & `go-live-checklist.md` ở P6-R (16.5) |
| WS-C | Load test k6, V11 (Argon2), `cargo audit`/`deny`, kiểm tra proxy | `df4b2e0`, `49badaa`, `a8f00ce` | Review gốc **APPROVED**; đã cập nhật & chạy lại đủ 5 kịch bản k6 v1.3 (ghi `docs/load-test-report.md` 2026-11-15), `cargo audit`/`deny` (526 crate) và kiểm tra CSP/CORS/header ở P6-R (16.5) |
| WS-D | Security review (0 HIGH, 4 MEDIUM, 9 LOW, 8 INFO); sửa mã ứng dụng; sửa cấu hình deploy | `034f89f`; `b822cf2`; `3a495eb` | Đã sửa & **đã hoàn thành v1.3 + P6-R Security Delta Review (2026-11-15)** trong `docs/security-review.md` |
| P6-R & Tích hợp Phase 6 | Đánh giá lại Phase 6 theo v1.3, xác minh Q8/Q44 & V18–V26, hoàn tất tài liệu, runbook và kiểm thử | `main` (2026-11-15) | **Hoàn thành (2026-11-15)** |

**Về nhánh `wip/phase6-ws-a-review-fixes`.** Nhánh này **không còn tồn tại** dưới dạng ref (không có ở local lẫn `origin`; chỉ có `main` và `origin/main`). Các bản sửa WS-A từng nằm trên nhánh WIP (`bd4ac63`, nay không còn ref nào trỏ tới) được hoàn thiện trên `main` ở `b72b283` (khác `bd4ac63`, đầy đủ hơn) và được duyệt ở `a2d2e07`.

**Các sản phẩm Phase 6 từng mã hóa mô hình v1.2 (bối cảnh đầu vào của P6-R; kết luận xử lý thực tế ở 16.5).**

| Sản phẩm | Phụ thuộc vào v1.2 | Xử lý hoàn tất ở P6-R |
|---|---|---|
| `deploy/loadtest/seed.sql` | Chèn `users.role = 'speaker'`, `speaker_profiles`, `events.speaker_id`, xóa `event_registrations` | Đã chuyển sang tài khoản `user` thường, `event_participations`, `speaker_submissions` và `speaker_submission_files` |
| `deploy/loadtest/reads.js` | `GET /api/v1/speakers/{pid}` (endpoint #23) | Đã chuyển sang `GET /api/v1/events/{pid}/program` (API-16) |
| `deploy/loadtest/publish_fanout.js` | Publish bằng JWT của Speaker | Đã chuyển sang Admin publish qua `POST /api/v1/admin/events/{id}/publish` (API-34) |
| `deploy/loadtest/run.sh` | Kiểm tra DB bằng `event_registrations`, `role = 'speaker'` so với `speaker_profiles` | Đã thay bằng `event_participations` và kiểm tra `speaker_count_drift` (`approved_speaker_count`) |
| `deploy/postgres/harden.sql` | `REVOKE DELETE ON users, speaker_applications, event_registrations FROM app_runtime` | Đã cập nhật cho `event_participations`, `speaker_submissions`, `speaker_submission_files` và đóng băng `speaker_applications`, `speaker_profiles` (`REVOKE INSERT, UPDATE, DELETE`) |
| `deploy/restore.sh`, `deploy/monitoring/queries.sql`, `src/services/ops.rs` (task `ops_report`) | Bất biến 19.3 join `event_registrations` và `speaker_profiles` | Đã cập nhật dùng `event_participations`, `approved_speaker_count_drift` và Query 8 cho `speaker_submission_files` |
| `docs/load-test-report.md`, `docs/security-review.md`, `docs/runbooks/*` | Mô tả mô hình Speaker và route cũ; SEC-12 (hạn mức publish theo Speaker) | Đã cập nhật `security-review.md` (kèm Delta Review v1.3 + P6-R, đánh giá lại SEC-12 & SEC-14), `db-restore.md`, `go-live-checklist.md` và `load-test-report.md` (đủ số liệu 5 kịch bản v1.3 ngày 2026-11-15, giữ đối chiếu lịch sử 2026-11-14) |
| `config/production.yaml`, nginx, `src/transport.rs`, `src/settings.rs` | CORS với `FRONTEND_ORIGIN`; CSP `connect-src 'self'` | `config/production.yaml` đã bật `static`, tắt `cors` và `fallback`, bổ sung `connect-src 'self' <%= get_env(name="STORAGE_PUBLIC_ORIGIN") %>`; `src/transport.rs` & `src/settings.rs` kiểm tra `STORAGE_ENDPOINT` (`https://`), `STORAGE_*` và `STORAGE_PUBLIC_ORIGIN` khi boot |

**Điều kiện nối lại Phase 6 (đã đáp ứng 2026-11-15):** M1 đến M5 hoàn thành trên `main` (16.4); P6-R rà soát và cập nhật sản phẩm Phase 6 (16.5); Q8 đã quyết và Q44 ghi nhận rủi ro tồn dư (18.2); V18 đến V26 đã xác minh (18.3).

### 16.3. Kế hoạch chuyển đổi miền nghiệp vụ

Mục này là **Chuyển đổi**: nó mô tả cách đi từ **Hiện trạng v1.2** (mô hình Speaker toàn cục, đã chạy ở Phase 1 đến 5) tới **Đích v1.3** (Admin quản lý event, tham gia theo event) mà không mất dữ liệu đã lưu. Toàn bộ là thiết kế; chưa có migration hay mã nào được viết.

#### 16.3.1. Nguyên tắc

1. **Chỉ tiến (forward-only).** Không sửa migration đã áp dụng; mọi thay đổi là migration mới. `down` chỉ dùng ở DB phát triển. Ở môi trường dùng chung, rollback là phục hồi từ bản sao lưu (ADR-023).
2. **Mở rộng/thu hẹp (expand/contract).** Thêm trước (cột, bảng, ràng buộc tương thích), chuyển dữ liệu và mã sang cấu trúc mới, kiểm chứng, rồi mới thu hẹp (xóa cột, bảng cũ) ở M5.
3. **Không xóa cột hay bảng đang có dữ liệu** khi chưa có chiến lược dữ liệu đã được kiểm chứng: `events.speaker_id` chỉ bị xóa sau khi backfill và truy vấn kiểm chứng rỗng; `speaker_applications`, `speaker_profiles` bị đóng băng, xuất ra, giữ tới M5 và chỉ xóa khi Product chấp thuận (Q39).
4. **Điền dữ liệu (backfill) có kiểm chứng.** Mỗi bước dữ liệu có truy vấn đếm trước và sau, truy vấn kiểm chứng và báo cáo các dòng bị bỏ qua (16.3.4).
5. **Đổi tên tại chỗ thay vì sao chép.** `event_registrations` đổi tên thành `event_participations` để giữ nguyên `id`, `pid`, trạng thái, thời gian và `registered_count` (ADR-023).
6. **Không lộ chức năng dở dang.** Mỗi API chỉ được đăng ký route cùng với toàn bộ bất biến của nó trong cùng phase: nộp, sửa, rút, duyệt và chương trình công khai cùng ra ở M3; API tải tệp (API-26 đến 29, API-42) chỉ ra ở M4, khi storage, dọn dẹp, giới hạn và test đã đủ. Hiện chưa có frontend và chưa có triển khai production, nên mỗi phase M là một release nội bộ; tính chất này được giữ cho khi có frontend.
7. **Chỉ một cơ chế mỗi lúc.** Không có giai đoạn nào mà API cũ và API mới cùng là "hợp lệ" cho một chức năng: route cũ bị gỡ trong cùng phase với route thay thế (16.3.5).

#### 16.3.2. Bảng, cột, ràng buộc và chỉ mục: giữ, sửa, thay, gỡ dần

| Đối tượng | Hiện trạng v1.2 | Đích v1.3 | Xử lý | Phase |
|---|---|---|---|---|
| `users` (cột xác thực, trạng thái, `token_version`, các cột thế hệ) | Như 6.3 | Không đổi | Giữ | — |
| `users.role`, `ck_users_role` | `('user','speaker','admin')` | `('user','admin')` | Sửa: chuyển dữ liệu rồi thay CHECK | M3 |
| `events` (cột lõi, `registered_count`, `ck_events_registered_count_range`, vòng đời) | Như 6.4 v1.2 | Giữ; `registered_count` nay là số bản ghi `attendee` ở `registered` | Giữ | — |
| `events.speaker_id`, FK, `ix_events_speaker_starts_at` | Cột `bigint` nullable, FK `RESTRICT`, index | Không có | Gỡ dần: đóng băng (không ghi) từ M2, xóa ở M5 sau kiểm chứng | M2, M5 |
| `ck_events_speaker_required` | `status = 'draft' OR speaker_id IS NOT NULL` | Không có | Gỡ (cho phép publish không cần Speaker) | M1 |
| `events` cột mới: `speaker_applications_enabled`, `speaker_application_closes_at`, `speaker_materials_closes_at`, `max_speakers`, `approved_speaker_count` | Không có | Như 6.4 | Thêm (expand) | M1 |
| `ck_events_deadlines`; `ck_events_speaker_limit`, `ck_events_approved_speaker_count_range` | `ck_events_deadlines` chỉ có hạn đăng ký và hủy | Thay `ck_events_deadlines`; thêm hai CHECK mới | Thay, thêm | M1 |
| `event_registrations` | Một dòng cho mỗi (event, user) (`uq_event_registrations_event_user`), trạng thái `registered`, `cancelled` | `event_participations` có `participation_type` | Thay bằng đổi tên tại chỗ, thêm cột, thay unique | M1 |
| `uq_event_registrations_event_user`, `ix_event_registrations_event_status` | `UNIQUE (event_id, user_id)`; index `(event_id, status, registered_at)` | `uq_event_participations_active` (unique một phần); `ix_event_participations_event_type_status` | Thay | M1 |
| Cơ chế đăng ký lại sau khi hủy | `ON CONFLICT ... DO UPDATE ... WHERE status = 'cancelled'` dựa trên unique cũ | Kích hoạt lại dòng `attendee` `cancelled` mới nhất sau khi khóa event | Thay trong mã | M1 |
| `speaker_submissions` | Không có | Như 6.6 | Thêm | M1 |
| `speaker_submission_files` | Không có | Như 6.7 | Thêm | M4 |
| `speaker_applications` | Đơn toàn cục, không có tham chiếu event; `uq_speaker_applications_one_pending` | Không có | Gỡ dần: đóng băng từ M3, xuất ra, xóa chỉ khi Q39 được duyệt | M3, M5 |
| `speaker_profiles` | Hồ sơ theo user | Không có | Gỡ dần như trên; `bio` dùng một lần cho backfill M2 | M3, M5 |
| `notification_preferences`, `outbox_events`, `email_notifications` | Như 6.8 đến 6.10 | Không đổi ở lõi | Giữ; hai CHECK `event_type`/`notification_type` được mở rộng chỉ khi 10.13.1 được duyệt | — |
| `pg_loco_queue`, `seaql_migrations` | Do Loco quản lý (schema `loco_queue` ở deploy Phase 6) | Không đổi | Giữ | — |
| Khóa ngoại | `event_registrations.event_id`, `user_id` `RESTRICT`; `events.speaker_id` `RESTRICT`; các FK của hai bảng Speaker | `event_participations.event_id`, `user_id` `RESTRICT`; FK ghép `fk_speaker_submissions_participation (participation_id, participation_type)` tới `event_participations (id, participation_type)` (đích `uq_event_participations_id_type`) và `speaker_submissions.reviewed_by` `RESTRICT`; `speaker_submission_files.submission_id`, `uploaded_by` `RESTRICT` | Giữ, thêm, gỡ cùng bảng | M1, M4, M5 |
| `App::truncate` (thứ tự xóa) | `email_notifications`, `outbox_events`, `notification_preferences`, `event_registrations`, `events`, `speaker_profiles`, `speaker_applications`, `users` | Con trước cha: `speaker_submission_files`, `speaker_submissions`, `event_participations` rồi `events`, `users` | Sửa | M1, M3, M4, M5 |

Trước M1 phải kiểm tra bằng truy vấn: không có `events.title` ngắn hơn 3 ký tự (v1.2 chỉ kiểm tra độ dài tối thiểu ở API, không ở DB), vì `topic_title` của dòng backfill phải thỏa `ck_speaker_submissions_lengths`; không có dòng `event_registrations` ở trạng thái ngoài `registered` và `cancelled` (CHECK của v1.2 đã bảo đảm).

#### 16.3.3. Migration chỉ tiến theo phase

Các đoạn SQL dưới đây là **tham chiếu thiết kế**, không phải file migration. Tên constraint và index theo 6.4 đến 6.7 và 19.2.

**M1: mở rộng và đổi tên** (API và worker dừng trong lúc chạy, vì đổi tên bảng không tương thích ngược với binary v1.2):

DDL tham chiếu đầy đủ ở 19.2.2 (khối M1): thêm năm cột của `events`, bỏ `ck_events_speaker_required`, thay `ck_events_deadlines`, thêm `ck_events_speaker_limit` và `ck_events_approved_speaker_count_range`; đổi tên `event_registrations` thành `event_participations`, thêm `participation_type` (điền `attendee` bằng default rồi bỏ default), đổi tên PK, `uq_event_registrations_pid` và `ix_event_registrations_user_registered`, thay CHECK trạng thái và `cancelled_at`; tạo `uq_event_participations_active` **trước** khi bỏ `uq_event_registrations_event_user`, thay `ix_event_registrations_event_status` bằng `ix_event_participations_event_type_status`; thêm `uq_event_participations_id_type`; tạo `speaker_submissions` rỗng với khóa ngoại ghép `fk_speaker_submissions_participation` (6.6).

`CREATE INDEX CONCURRENTLY` không chạy được trong transaction của migration; vì API đã dừng nên dùng `CREATE INDEX` thường. Bảng chưa có dữ liệu Speaker, nên mọi dòng hiện có thỏa CHECK mới.

**M2: điền dữ liệu từ `events.speaker_id`** (migration dữ liệu, idempotent nhờ `NOT EXISTS`; API và worker dừng trong lúc migrate và chạy truy vấn kiểm chứng, vì binary M1 vẫn cho Speaker publish draft, Admin đổi `speaker_id` và Speaker tạo event, mà backfill chỉ chèn dòng, không sửa dòng đã chèn):

SQL tham chiếu ở 19.2.2 (khối M2). Với mỗi event không phải `draft` có `speaker_id` và người đó chưa có bản ghi tham gia đang hoạt động ở event: tạo bản ghi `speaker`/`approved` (`registered_at = coalesce(published_at, created_at)`) và một `speaker_submissions` (`topic_title = left(title, 200)`, chủ đề mặc định "Chủ đề của sự kiện" nếu tiêu đề ngắn hơn 3 ký tự; `speaker_bio = left(speaker_profiles.bio, 2000)`; `submitted_at = events.created_at`; `reviewed_at = now()`; `reviewed_by` NULL; `review_note = 'Chuyển đổi tự động từ events.speaker_id (v1.2)'`), rồi đặt `approved_speaker_count = 1`. Chạy lại không tạo thêm dòng. Truy vấn kiểm chứng và báo cáo ở 19.3.4.

Từ M2, mã không còn ghi `events.speaker_id`; cột được giữ nguyên để đối chiếu và để binary M1 không hỏng.

**M3: chuyển vai trò và đóng băng bảng v1.2:**

```sql
-- đếm trước: SELECT count(*) FROM users WHERE role = 'speaker';
UPDATE users SET role = 'user', token_version = token_version + 1, updated_at = now() WHERE role = 'speaker';
ALTER TABLE users DROP CONSTRAINT ck_users_role;
ALTER TABLE users ADD CONSTRAINT ck_users_role CHECK (role IN ('user','admin'));
```

`token_version + 1` làm mọi JWT cũ của các tài khoản này mất hiệu lực (ADR-012), nên người dùng đăng nhập lại và thấy `role = user`; không mất năng lực nào vì quyền Speaker nay là theo event. Hai bảng v1.2 không bị sửa; chỉ không còn mã nào đọc, ghi hay khóa chúng (TC-MIG-04).

**M4:** `CREATE TABLE speaker_submission_files (...)` theo 6.7, cùng các index một phần.

**M5: thu hẹp.** Truy vấn kiểm chứng phải rỗng trước khi xóa:

```sql
SELECT e.id FROM events e
 WHERE e.status <> 'draft' AND e.speaker_id IS NOT NULL
   AND NOT EXISTS (SELECT 1 FROM event_participations p
                    WHERE p.event_id = e.id AND p.user_id = e.speaker_id AND p.participation_type = 'speaker')
   AND NOT EXISTS (SELECT 1 FROM event_participations p
                    WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                      AND p.participation_type = 'attendee' AND p.status = 'registered');  -- ca bỏ qua đã báo cáo ở M2
-- khi rỗng: ALTER TABLE events DROP COLUMN speaker_id;  -- kéo theo FK và ix_events_speaker_starts_at
```

Truy vấn trên cố ý không tính các ca bỏ qua (người được chỉ định đang có đăng ký Attendee) và event `draft`, nên rỗng chưa đủ để xóa cột: sau M5, danh tính Speaker của các event đó chỉ còn ở bản xuất. Vì vậy M5 có thêm ba điều kiện tiên quyết, cùng tiêu chuẩn với hai bảng v1.2:

1. **Bản xuất bền vững của cột.** Xuất `SELECT id, pid, status, speaker_id FROM events WHERE speaker_id IS NOT NULL ORDER BY id` ra CSV lưu cùng artefact phát hành (không chỉ trong ghi chú phát hành), kèm số dòng và checksum (`md5` của nội dung đã sắp xếp), đối chiếu lại với DB ngay trước khi migrate.
2. **Quyết định ghi lại cho từng ca.** Mỗi event bị bỏ qua ở M2 và mỗi event `draft` còn `speaker_id` có một quyết định được Product ký duyệt trong báo cáo chuyển đổi: (a) với ca bỏ qua, người đó tự hủy đăng ký Attendee (API-20); với draft, Admin publish event; rồi vận hành chạy lại backfill idempotent của M2 cho event đó, để người đó thành Speaker đã duyệt; hoặc (b) ghi nhận "không gán Speaker" cho event.
3. **Cổng chặn.** Script release của M5 kiểm tra (1) và (2) trước khi chạy `db migrate`: thiếu bản xuất, số dòng hoặc checksum không khớp, hoặc có event trong bản xuất mà không có quyết định thì dừng, không xóa gì. Migration M5 còn tự kiểm tra truy vấn kiểm chứng ở trên và `RAISE EXCEPTION` nếu không rỗng.

Hai bảng v1.2 chỉ được `DROP` khi có đủ: bản xuất (`pg_dump -t speaker_applications -t speaker_profiles` và CSV) kèm số dòng và checksum, ghi nhận phê duyệt Q39, và đã qua ít nhất một chu kỳ phát hành ổn định sau M3.

#### 16.3.4. Dữ liệu hiện có: cách xử lý và phương án thay thế

| Dữ liệu v1.2 | Xử lý đề xuất (mặc định) | Phương án thay thế (không chọn) | Quyết định mở |
|---|---|---|---|
| Tài khoản `users.role = 'speaker'` | M3: đổi sang `user`, `token_version + 1`, ghi số đếm trước và sau. Không mất năng lực vì Speaker nay là theo event | Giữ `speaker` như giá trị chết tới M5: bị loại vì giữ nhánh chết trong `Role` và CHECK | — |
| `speaker_applications` (đơn toàn cục) | Đóng băng từ M3, xuất ra, giữ tới M5. Không ánh xạ được sang đơn theo event vì thiếu tham chiếu event | Xóa ở M5 ngay sau khi xuất | Q39 |
| `speaker_profiles` | Đóng băng như trên; `bio` dùng một lần cho `speaker_submissions.speaker_bio` ở M2 (cắt 2000 ký tự) | Giữ làm hồ sơ cấp user để điền sẵn biểu mẫu: bị loại vì thêm nguồn thứ hai cho bio công khai (YAGNI) | Q39 |
| `events.speaker_id` của event không phải `draft` | M2: tạo bản ghi `speaker` `approved` và đơn tự động, `approved_speaker_count = 1`. Bỏ qua và báo cáo nếu người đó đã có bản ghi `attendee` `registered` trên chính event (đăng ký được giữ) | (b) không backfill rồi xóa cột: mất thông tin ai là diễn giả; (c) backfill cả draft: phá quy tắc "chỉ event non-draft có bản ghi tham gia" và việc xóa draft | Q40 |
| `events.speaker_id` của event `draft` | Không backfill; liệt kê trong báo cáo chuyển đổi. Admin quyết định publish hay xóa (Speaker cũ không còn quyền sửa draft). Trước M5: mỗi event có quyết định ghi lại (gán qua backfill sau khi publish, hoặc "không gán") và cột được xuất ra CSV kèm checksum (16.3.3, M5) | Như trên | Q40 |
| `events.created_by` là Speaker cũ | Giữ nguyên làm dữ liệu kiểm toán; không dùng để cấp quyền | — | — |
| `event_registrations` | M1: đổi tên, `participation_type = 'attendee'`; mọi `id`, `pid`, trạng thái, thời gian giữ nguyên; kiểm chứng bằng 19.3 và TC-MIG-01 | Bảng mới + backfill + xóa sau: bị loại (ADR-023) | — |
| `registered_count` | Giữ cột và trường API; nghĩa mới là số bản ghi `attendee` ở `registered`; giá trị không đổi ở M1 | Đổi tên `attendee_count`: bị loại, chỉ gây churn | — |

**Báo cáo chuyển đổi** là kết quả của các truy vấn đếm và liệt kê, do script release chạy và lưu cùng ghi chú phát hành (không thêm bảng): số tài khoản Speaker được chuyển, số event được backfill, danh sách event `draft` có `speaker_id` chưa được backfill, danh sách ca bỏ qua do va chạm đăng ký, số dòng `event_participations`/`speaker_submissions` trước và sau, và kết quả truy vấn kiểm chứng của 19.3. Riêng dữ liệu sẽ bị xóa ở M5 (`events.speaker_id`, hai bảng v1.2) không chỉ nằm trong báo cáo: nó được xuất ra tệp lưu cùng artefact phát hành, có số dòng và checksum, và mỗi ca bỏ qua hoặc draft có quyết định được Product ký duyệt (16.3.3, M5).

#### 16.3.5. Endpoint: v1.2 #1–45 sang v1.3

Không có endpoint nào ở trạng thái **deprecated**. Không có client ngoài (SPA chưa được xây), nên endpoint lỗi thời bị **gỡ** ngay trong phase thay thế nó thay vì chạy song song; tài liệu không liệt kê API cũ và mới cùng hợp lệ (8.2 chỉ có API-01 đến API-48). Cột "Xử lý": Giữ, Sửa, Gỡ (thay bằng endpoint khác), Gỡ (không thay), Chuyển đường dẫn.

| # | Method và đường dẫn v1.2 | Xử lý | v1.3 | Phase |
|---|---|---|---|---|
| 1 | `POST /api/v1/auth/register` | Giữ | API-01 | — |
| 2 | `POST /api/v1/auth/verify-email` | Giữ | API-02 | — |
| 3 | `POST /api/v1/auth/resend-verification` | Giữ | API-03 | — |
| 4 | `POST /api/v1/auth/login` | Sửa (`user.role` ∈ `user`, `admin`) | API-04 | M3 |
| 5 | `POST /api/v1/auth/forgot-password` | Giữ | API-05 | — |
| 6 | `POST /api/v1/auth/reset-password` | Giữ | API-06 | — |
| 7 | `POST /api/v1/auth/logout-all` | Giữ | API-07 | — |
| 8 | `GET /api/v1/me` | Sửa (enum role) | API-08 | M3 |
| 9 | `PATCH /api/v1/me` | Giữ | API-09 | — |
| 10 | `POST /api/v1/me/password` | Giữ | API-10 | — |
| 11 | `GET /api/v1/me/notification-preferences` | Giữ | API-11 | — |
| 12 | `PUT /api/v1/me/notification-preferences` | Giữ | API-12 | — |
| 13 | `POST /api/v1/notification-preferences/unsubscribe` | Giữ | API-13 | — |
| 14 | `GET /api/v1/me/registrations` | Giữ (dữ liệu từ `event_participations`) | API-18 | M1 |
| 15 | `GET /api/v1/me/registrations/{registration_id}` | Giữ | API-19 | M1 |
| 16 | `POST /api/v1/me/registrations/{registration_id}/cancel` | Giữ | API-20 | M1 |
| 17 | `GET /api/v1/me/events` | Gỡ (không thay): không còn event "của tôi" theo Speaker | — | M2 |
| 18 | `POST /api/v1/me/speaker-applications` | Gỡ (thay bằng API-21) | API-21 | M3 |
| 19 | `GET /api/v1/me/speaker-applications` | Gỡ (thay bằng API-22) | API-22 | M3 |
| 20 | `GET /api/v1/me/speaker-applications/{application_id}` | Gỡ (thay bằng API-23) | API-23 | M3 |
| 21 | `GET /api/v1/me/speaker-profile` | Gỡ (không thay) | — | M3 |
| 22 | `PATCH /api/v1/me/speaker-profile` | Gỡ (không thay) | — | M3 |
| 23 | `GET /api/v1/speakers/{user_id}` | Gỡ (không thay; thông tin Speaker công khai nằm ở chương trình API-16) | — | M3 |
| 24 | `GET /api/v1/events` | Sửa (bỏ bộ lọc `speaker_id` và trường `speaker`) | API-14 | M2 |
| 25 | `GET /api/v1/events/{event_id}` | Sửa (draft chỉ Admin; trường mới; `viewer.participation`) | API-15 | M2, hoàn thiện M3 |
| 26 | `POST /api/v1/events` | Chuyển đường dẫn | API-31 `POST /api/v1/admin/events` | M2 |
| 27 | `PATCH /api/v1/events/{event_id}` | Chuyển đường dẫn | API-32 | M2 |
| 28 | `DELETE /api/v1/events/{event_id}` | Chuyển đường dẫn | API-33 | M2 |
| 29 | `POST /api/v1/events/{event_id}/publish` | Chuyển đường dẫn (không cần Speaker) | API-34 | M2 |
| 30 | `POST /api/v1/events/{event_id}/cancel` | Chuyển đường dẫn | API-35 | M2 |
| 31 | `GET /api/v1/events/{event_id}/registrations` | Chuyển đường dẫn (chỉ Admin) | API-36 `GET /api/v1/admin/events/{event_id}/registrations` | M2 |
| 32 | `POST /api/v1/events/{event_id}/registrations` | Sửa (mã `participation_conflict` khi đã có đơn trình bày) | API-17 | M1, M3 |
| 33 | `GET /api/v1/admin/speaker-applications` | Gỡ (thay bằng API-38) | API-38 | M3 |
| 34 | `GET /api/v1/admin/speaker-applications/{id}` | Gỡ (thay bằng API-39) | API-39 | M3 |
| 35 | `POST /api/v1/admin/speaker-applications/{id}/approve` | Gỡ (thay bằng API-40) | API-40 | M3 |
| 36 | `POST /api/v1/admin/speaker-applications/{id}/reject` | Gỡ (thay bằng API-41) | API-41 | M3 |
| 37 | `GET /api/v1/admin/users` | Sửa (bộ lọc `role` chỉ `user`, `admin`) | API-43 | M3 |
| 38 | `GET /api/v1/admin/users/{id}` | Sửa (bỏ `managed_event_count`; thêm `speaker_submission_count`) | API-44 | M2, M3 |
| 39 | `POST /api/v1/admin/users/{id}/suspend` | Giữ | API-45 | — |
| 40 | `POST /api/v1/admin/users/{id}/reactivate` | Giữ | API-46 | — |
| 41 | `POST /api/v1/admin/users/{id}/revoke-speaker` | Gỡ (không thay; Q30 hết hiệu lực) | — | M3 |
| 42 | `GET /api/v1/admin/events` | Sửa (bỏ bộ lọc `speaker_id`) | API-30 | M2 |
| 43 | `GET /api/v1/admin/events/{event_id}/notification-summary` | Giữ | API-37 | — |
| 44 | `GET /api/v1/admin/email-notifications` | Giữ | API-47 | — |
| 45 | `POST /api/v1/admin/email-notifications/{notification_id}/retry` | Giữ | API-48 | — |

**Endpoint mới (không có số v1.2):** API-16 `GET /api/v1/events/{event_id}/program` (M3); API-24 sửa đơn, API-25 rút đơn (M3); API-26 đến API-29 tệp của người nộp và API-42 tải tệp cho Admin (M4). Tổng kết: trong 45 endpoint v1.2 có 19 endpoint giữ nguyên, 8 sửa, 6 chuyển đường dẫn, 7 bị gỡ và thay bằng endpoint khác (đơn Speaker toàn cục thành đơn trình bày), 5 bị gỡ không thay; catalog đích thêm 8 endpoint hoàn toàn mới (API-16, API-24 đến API-29, API-42). Phép cộng: 19 + 8 + 6 + 7 + 8 = 48 endpoint (8.2).

Hai đường dẫn của v1.2 vẫn tồn tại ở v1.3 nhưng khác nghĩa: `POST /api/v1/events/{event_id}/registrations` (API-17, đăng ký tham dự, giữ) và `GET /api/v1/events/{event_id}/registrations` (danh sách người tham dự v1.2, nay trả `405` vì đường dẫn chỉ còn phương thức `POST`).

#### 16.3.6. Policy phân quyền trở nên lỗi thời

| Policy v1.2 (`src/authz/policies.rs`) | Số phận | Thay bằng ở v1.3 (7.10) | Phase |
|---|---|---|---|
| `can_apply_speaker(role)` | Gỡ | `can_apply_as_speaker(actor_status)` | M3 |
| `can_review_application(actor)` | Gỡ | `can_review_submissions(role)`, `can_review_submission(actor, applicant_id)` | M3 |
| `can_edit_own_speaker_profile(role)` | Gỡ | `can_edit_own_submission`, `can_manage_own_submission_files` | M3 |
| `can_create_event(role, status)` | Gỡ | `can_manage_events(role, status)` | M2 |
| `can_manage_event(actor_id, role, status, event_speaker_id)` | Gỡ | `can_manage_events(role, status)` | M2 |
| `can_assign_speaker(role)`, `is_eligible_speaker(role, status)` | Gỡ | Không có (Speaker không còn gắn vào event) | M2 |
| `can_view_event(event_status, can_manage)` | Sửa | `can_view_event(event_status, is_admin)` | M2 |
| `can_view_online_url(can_manage, has_registered_registration)` | Sửa | `can_view_online_url(is_admin, viewer_participation)` | M2, M3 |
| `can_view_registration(actor_id, role, reg_user_id)` | Đổi tên, sửa | `can_view_participation(actor_id, role, owner_id)` | M1, M3 |
| `can_view_attendees(can_manage)`, `can_view_attendee_email(role)` | Gộp, sửa | `can_view_attendees(role)` (chỉ Admin) | M2 |
| `can_change_user_status(actor, target_id, target_role)` | Giữ | Không đổi | — |
| `Role::Speaker` | Gỡ | Enum chỉ `User`, `Admin` | M3 |
| Policy mới | Thêm | `can_register_as_attendee`, `can_cancel_own_participation`, `can_download_submission_file`, `is_public_program_entry` | M1, M3, M4 |

#### 16.3.7. Test: viết lại, thay thế và bổ sung

Chi tiết từng file và từng test ở 15.7. Tóm tắt: các file test chỉ phục vụ miền Speaker toàn cục bị gỡ hoàn toàn (`requests/speakers.rs`, `requests/speaker_applications.rs`, `requests/admin_speaker_applications.rs`, `security/speakers.rs`, `services/speaker_concurrency.rs`, `models/speakers.rs`, tổng 52 test); thêm khoảng 26 test bị gỡ riêng lẻ trong các file còn lại, và khoảng 40 test được viết lại; ước tính này trên 465 integration test hiện có và được chốt khi thực hiện (15.7.2). Toàn bộ bộ hồi quy tin cậy của thông báo, xác thực và đăng ký đồng thời được giữ với assertion không đổi (TC-NOTI-03). Test mới cho đơn trình bày, chủ đề, tệp và duyệt của Admin nằm ở các họ TC-SUB, TC-REV, TC-FILE, TC-PRG, TC-PART (15.3.5 đến 15.3.7); test dữ liệu chuyển đổi ở TC-MIG (15.3.8).

#### 16.3.8. Tương thích và trình tự triển khai

Chưa có triển khai production (Phase 6 chỉ chạy cục bộ và prod-like), nên mỗi phase M là một release. Mỗi release: sao lưu (`pg_dump`) trước, dừng API và worker khi cần, chạy `db migrate`, chạy báo cáo chuyển đổi và 19.3, rồi khởi động bản mới.

| Phase | Dừng API và worker khi migrate | Binary phát hành trước chạy được trên schema mới? | Điểm quay lại bằng binary | Ghi chú |
|---|---|---|---|---|
| M1 | **Có** (đổi tên bảng, đổi unique) | Không (v1.2 không tìm thấy `event_registrations`) | Không: sau M1, quay lại v1.2 = phục hồi bản sao lưu trước M1 | Đồng thời cập nhật `harden.sql` và mọi truy vấn vận hành nêu tên bảng cũ (16.2) |
| M2 | **Có**, ngắn (backfill đọc `events.speaker_id`, trong khi binary M1 vẫn cho Speaker publish draft, Admin đổi `speaker_id` và Speaker tạo event; ghi song song làm backfill bỏ sót event hoặc gắn sai Speaker, và backfill chỉ chèn nên lần chạy lại không sửa được dòng đã chèn) | Binary M1 chạy được: `events.speaker_id` vẫn còn và dữ liệu backfill chỉ thêm dòng, với điều kiện mọi truy vấn của M1 trên `event_participations` lọc `participation_type = 'attendee'` (yêu cầu của M1, 16.4) | Có (về binary M1); sau khi quay lại, M2 phải chạy lại cả backfill và truy vấn kiểm chứng, và mọi `speaker_id` bị đổi trong lúc đó được đối chiếu bằng tay (16.3.9) | Route cũ bị gỡ cùng release; template email đổi |
| M3 | **Có**, ngắn (bước chuyển vai trò và thay `ck_users_role` không được chạy song song với luồng duyệt đơn Speaker v1.2 còn trong binary M2; nếu chạy song song, migration thất bại an toàn và phải chạy lại) | Binary M2 chạy được cho các route còn lại; riêng luồng duyệt đơn Speaker của v1.2 (còn trong binary M2) sẽ lỗi `23514` ở `ck_users_role` nếu bị gọi, nên quay về binary M2 chỉ là biện pháp tạm (16.3.9) | Có (về binary M2) | Đóng băng hai bảng v1.2 |
| M4 | Không bắt buộc | Binary M3 chạy được: bảng mới chưa được dùng | Có (về binary M3) | Thêm storage, biến môi trường, task dọn dẹp |
| M5 | **Có** (xóa cột và bảng) | Không (binary M4 còn tham chiếu cột bị xóa nếu mã chưa gỡ hết) | Không: phục hồi bản sao lưu trước M5 | Chỉ sau kiểm chứng sạch và (với hai bảng v1.2) chấp thuận Q39 |

Quy tắc phối hợp trong cùng release: mã mới và migration đi cùng một image; worker và API luôn cùng phiên bản (một image, hai chế độ chạy). Khi một phase thêm loại outbox hay email mới (10.13.1), triển khai mã có nhánh xử lý trước, rồi mới bật việc ghi.

#### 16.3.9. Rollback và phục hồi

- **Hiện trạng v1.2:** không có quy trình rollback dữ liệu nào ngoài bản sao lưu; `release.sh` và `restore.sh` (Phase 6 WS-A, WS-B) đã có diễn tập khôi phục cục bộ.
- **Đích v1.3:** chỉ tiến ở môi trường dùng chung; `down` chỉ cho dev (migration dữ liệu M2, M3, M5 có thể là no-op có chú thích). Đường phục hồi: khôi phục `pg_dump` trước phase đó vào DB mới, khởi động image của phase trước, chấp nhận mất dữ liệu ghi sau thời điểm sao lưu (nên chạy release ngoài giờ cao điểm và dừng ghi trong lúc migrate ở M1, M2, M3 và M5). TC-MIG-07 là bài diễn tập bắt buộc.
- **Dữ liệu cũ được giữ tới khi kiểm chứng xong:** `events.speaker_id` (tới M5), `speaker_applications`, `speaker_profiles` (tới M5 và Q39), nên không bước nào trước M5 phá hủy thông tin không thể dựng lại.
- **Sau M1** không thể quay về binary v1.2 mà không phục hồi; vì vậy M1 phải chạy trọn bộ test hồi quy (TC-CON, TC-AZ-07, TC-MIG-01, TC-MIG-08) trước khi phát hành, và bản sao lưu trước M1 phải được kiểm tra khôi phục được (TC-MIG-07).
- **Quay về binary trước sau M3:** binary M2 vẫn chứa luồng duyệt đơn Speaker của v1.2; sau M3 luồng đó ghi `role = 'speaker'` và bị `ck_users_role` mới từ chối (`23514`, trả `500`). Vì vậy sau M3 hướng chuẩn là sửa tiến (roll-forward) hoặc phục hồi bản sao lưu; quay về binary M2 chỉ nên dùng ngắn hạn và chặn route đó ở proxy.
- **Sự cố giữa chừng của migration:** mỗi migration chạy trong một transaction khi PostgreSQL cho phép; nếu migration dữ liệu dài (M2) chạy từng lô, nó phải idempotent (`NOT EXISTS`) để chạy lại được sau khi dừng.

#### 16.3.10. Phụ thuộc phải hoàn thành trước khi Phase 6 nối lại

1. M1 đến M5 qua tiêu chí chấp nhận (16.4), gồm TC-MIG-01 đến 08 và bộ hồi quy.
2. Các quyết định sản phẩm ảnh hưởng triển khai đã được xác nhận hoặc mặc định được chấp nhận (18.2): tối thiểu Q31, Q32, Q33, Q36, Q39, Q40, Q44.
3. Các [Verify] V18 đến V26 (18.3) đã xác minh, đặc biệt V18 (presigned URL), V21 (fallback SPA của `static` middleware) và V25 (`cargo audit`/`deny` với cây phụ thuộc OpenDAL).
4. P6-R hoàn thành (16.5), gồm việc cập nhật mọi sản phẩm Phase 6 nêu ở 16.2.
5. Frontend: Vite SPA cùng origin không chặn M1 đến M5, nhưng Dockerfile của Phase 6 phải build và phục vụ SPA (hoặc một bản tối thiểu) trước khi bước tích hợp Phase 6 kiểm tra image, CSP và smoke test thật. Việc xây SPA nằm ngoài các phase M. Release đầu tiên đưa SPA vào image cũng bật `static` middleware và gỡ CORS của API (`server.middlewares.cors`, `FRONTEND_ORIGIN`, kiểm tra CORS trong `settings::enforce_production`), như 13.3, 13.5, 11.9 và 14.1 mô tả; CORS của bucket và `connect-src` của CSP thuộc M4.

### 16.4. Phase M1–M5

Mỗi phase là một release (16.3.8), có tiêu chí chấp nhận cụ thể và đã hoàn tất cùng bộ test của từng phase và bộ hồi quy (15.3.2, 15.4, 15.4.1). Trạng thái hiện hành của cả năm phase trên `main`: **Hoàn thành (2026-11-15)**.

| Mã | Phase | Phụ thuộc | Trạng thái (2026-11-15) |
|---|---|---|---|
| G0 | Draft v1.3 được duyệt; người dùng cho phép triển khai | Tài liệu này | Hoàn thành |
| M1 | Mở rộng schema và chuyển đăng ký tham dự sang `event_participations` | G0 | **Hoàn thành (2026-11-15)** |
| M2 | Quản lý event chỉ Admin | M1 | **Hoàn thành (2026-11-15)** |
| M3 | Đơn trình bày, duyệt và chương trình công khai | M2 | **Hoàn thành (2026-11-15)** |
| M4 | Tệp trình bày và object storage | M3 | **Hoàn thành (2026-11-15)** |
| M5 | Thu hẹp schema và vai trò | M4 | **Hoàn thành cổng kiểm chứng (2026-11-15)** |
| P6-R | Đánh giá lại Phase 6 | M5 | **Hoàn thành (2026-11-15)** |

#### Phase M1: Mở rộng schema và chuyển đăng ký tham dự sang `event_participations`

| Mục | Nội dung |
|---|---|
| Mục tiêu | Đưa schema về dạng mở rộng của v1.3 mà không đổi hành vi nghiệp vụ nhìn thấy được: đăng ký tham dự, hủy, sức chứa chạy như v1.2 trên bảng mới tên |
| Công việc | Migration 16.3.3 (M1): thêm cột `events`, bỏ `ck_events_speaker_required`, đổi tên bảng và thêm `participation_type`, thay unique bằng `uq_event_participations_active`, thêm `uq_event_participations_id_type`, tạo `speaker_submissions` rỗng với khóa ngoại ghép (6.6). Sinh lại entity (V24); `models/event_participations.rs`; `services/registrations.rs` đổi truy vấn, **mọi truy vấn trên `event_participations` lọc `participation_type = 'attendee'`** để binary M1 còn chạy đúng khi M2 thêm dòng `speaker`; quy tắc kích hoạt lại thay cho `ON CONFLICT` (6.5); hàng `CONSTRAINT_ERRORS` mới; `App::truncate`; `check_registration_counters` và `src/services/ops.rs`; cập nhật mọi tham chiếu tên bảng cũ: `deploy/postgres/harden.sql`, `deploy/monitoring/queries.sql`, `deploy/restore.sh`, `deploy/loadtest/run.sh`, `deploy/loadtest/seed.sql` (sửa cơ học tên bảng, đánh giá nghiệp vụ để P6-R). Viết test migration và fixture FX-V12 (15.3.8) |
| Dependencies | G0 |
| Deliverables | Migration `migration/src/m20261301_000001_event_participations.rs`; entity & model `event_participations`; `src/services/registrations.rs`; `App::truncate` (`src/app.rs`); `check_registration_counters` & `src/services/ops.rs` |
| Acceptance criteria | TC-MIG-01, TC-MIG-08, TC-MIG-07; TC-CON-01..05, TC-AZ-07, TC-PART-02 (d), 03, 09, 10; toàn bộ hồi quy v1.2 giữ xanh; `check_registration_counters` thoát `0`; truy vấn 19.3 rỗng |
| Trạng thái | **Hoàn thành (2026-11-15)** — Đã áp dụng `m20261301_000001_event_participations.rs` (đổi tên tại chỗ sang `event_participations`, thêm 5 cột trên `events`, bỏ `ck_events_speaker_required`, tạo `uq_event_participations_active`, `uq_event_participations_id_type`, bảng `speaker_submissions` và FK ghép); cập nhật `registrations.rs`, `errors.rs`, `ops.rs`, `restore.sh`, `queries.sql`, `harden.sql` |

#### Phase M2: Quản lý event chỉ Admin

| Mục | Nội dung |
|---|---|
| Mục tiêu | Chỉ Admin tạo, sửa, xóa draft, publish, hủy event; publish không cần Speaker; hoàn tất việc bỏ `events.speaker_id` khỏi mã |
| Công việc | Route `/api/v1/admin/events` (API-30 đến API-36) và gỡ route ghi cũ (#17, #26–31); policy `can_manage_events`, `can_view_event(.., is_admin)`, `can_view_attendees(role)`; viết lại service `events` theo thứ tự khóa `events` → `users` (actor) `FOR SHARE` (5.6): bỏ `resolve_speaker`, `speaker_of`, `load_speakers`, `lock_and_guard` còn khóa actor; `EventView` bỏ `speaker`, thêm `speaker_application_window`, `speaker_materials_closes_at`, `max_speakers`, `approved_speaker_count`; trường cấu hình trong body tạo và sửa, kiểm tra `speaker_limit_below_approved`; bỏ lỗi `speaker_required`, `speaker_not_eligible`, `invalid_speaker_id`; bỏ `managed_event_count` ở chi tiết user; **migration dữ liệu backfill** (16.3.3, M2) và đóng băng ghi `events.speaker_id`; template email và truy vấn render bỏ Speaker (10.6); `check_registration_counters` kiểm tra `approved_speaker_count`; fixture test không còn Speaker; bộ test của 15.7 đánh dấu M2 |
| Dependencies | M1 |
| Deliverables | API quản trị event (`src/controllers/admin_events.rs`); `src/services/events.rs`; migration dữ liệu `migration/src/m20261302_000001_backfill_speakers.rs` |
| Acceptance criteria | TC-EVT-01..03, 05..07; TC-AZ-01, 02, 03, 05, 06, 08; TC-PUB-01, 03, 04, TC-PUB-CON-01; TC-NOTI-01, 03, 04; TC-MIG-02; truy vấn kiểm chứng backfill (16.3.3) rỗng; `TC-SPK-CON-01 (a)(c)` thay bằng TC-EVT-07 |
| Trạng thái | **Hoàn thành (2026-11-15)** — Đã áp dụng `m20261302_000001_backfill_speakers.rs` (backfill idempotent `events.speaker_id` của event không phải `draft` sang `event_participations`/`speaker_submissions` và `approved_speaker_count`); route `/api/v1/admin/events`, policy `can_manage_events` (`src/authz/policies.rs`), template email & `EventView` v1.3 đã hoàn tất |

#### Phase M3: Đơn trình bày, duyệt và chương trình công khai

| Mục | Nội dung |
|---|---|
| Mục tiêu | Speaker theo từng event: nộp, sửa, rút đơn, Admin duyệt, chương trình công khai; gỡ mô hình Speaker toàn cục |
| Công việc | Service `speaker_submissions` (nộp, sửa, rút đơn, chương trình công khai; dùng chung model `event_participations` với service `registrations`), duyệt và từ chối với `approved_speaker_count` và `max_speakers` (6.11, ADR-020), `participation_conflict` giữa hai loại tham gia; API-16, API-21 đến API-25, API-38 đến API-41; policy mới (16.3.6); migration **chuyển vai trò** (16.3.3, M3) và thay `ck_users_role`; gỡ route #18–23, #33–36, #41, `Role::Speaker` và các policy cũ; sửa API-04, API-08, API-43, API-44; bỏ mã lỗi `already_speaker`, `application_already_pending`, `application_not_pending`; `ops_report` và `queries.sql` bỏ bất biến `speaker_without_profile`; đóng băng hai bảng v1.2; `can_manage_files` kiểm soát theo thời điểm M4. Email quyết định (10.13.1) **không** thuộc phase này trừ khi Product duyệt Q36 |
| Dependencies | M2 |
| Deliverables | `src/services/speaker_submissions.rs`; `src/controllers/speaker_submissions.rs`; `src/controllers/admin_speaker_submissions.rs`; `src/views/speaker_submissions.rs`; `migration/src/m20261303_000001_transition_user_roles.rs` |
| Acceptance criteria | TC-SUB-01..08, TC-REV-01..08, TC-PRG-01..04, TC-PART-01..10, TC-AZ-04, TC-ROLE-01..05, TC-MIG-03, TC-MIG-04, TC-NOTI-02; không còn `Role::Speaker` và route Speaker v1.2; `deploy/postgres/harden.sql` đóng băng `speaker_applications` và `speaker_profiles` |
| Trạng thái | **Hoàn thành (2026-11-15)** — Đã áp dụng `m20261303_000001_transition_user_roles.rs` (`users.role` `'speaker'` → `'user'`, `token_version + 1`, `ck_users_role IN ('user','admin')`); hoàn tất API-16 (`GET /api/v1/events/{event_id}/program` với `PublicProgramItemView` ẩn `notes_to_admin`, `review_note`, `email`), API-21..25, API-38..41 (kèm kiểm tra chống tự duyệt `admin.id == part.user_id` → `403 forbidden`), và `REVOKE INSERT, UPDATE, DELETE` trên `speaker_applications`/`speaker_profiles` trong `deploy/postgres/harden.sql` |

#### Phase M4: Tệp trình bày và object storage

| Mục | Nội dung |
|---|---|
| Mục tiêu | Tệp PDF và PPTX riêng tư trên object storage, tải lên và tải xuống bằng URL ký trước, dọn dẹp và retention |
| Công việc | Bật feature `storage_aws_s3` của Loco (OpenDAL) và khối `storage:`; `settings.submission_files` (mục 13); migration tạo `speaker_submission_files` (6.7); service `submission_files`; API-26 đến API-29 và API-42; task `submission_file_cleanup` và khai báo scheduler (10.1); MinIO trong compose phát triển và service container trong CI; CSP `connect-src 'self' <STORAGE_PUBLIC_ORIGIN>` và CORS của bucket (11.9, 11.18); biến môi trường `STORAGE_*`; `can_manage_files` và `file` trong `SpeakerSubmissionView` hoạt động; log không chứa URL ký trước; chính sách khóa storage và `missing_object_reported_as_not_found`, probe quyền storage trong `submission_file_cleanup` và cảnh báo `storage_probe_failed` (4.5.9, 10.10); xác minh V18, V19, V20, V22, V23, V25 |
| Dependencies | M3 |
| Deliverables | `Cargo.toml` (`storage_aws_s3`); `migration/src/m20261304_000001_speaker_submission_files.rs`; `src/services/submission_files.rs`; `src/tasks/submission_file_cleanup.rs`; `src/settings.rs` (`SubmissionFilesSettings`); `config/production.yaml` |
| Acceptance criteria | TC-FILE-01..18 qua; TC-NOTI-03; `cargo audit` và `cargo deny` sạch với cây phụ thuộc OpenDAL (V25); V18 đến V26 ghi vào 18.3; quyết định Q44 ghi nhận ở 18.2 & `docs/security-review.md`; `deploy/postgres/harden.sql` bảo vệ `speaker_submission_files` |
| Trạng thái | **Hoàn thành (2026-11-15)** — Đã bật `storage_aws_s3` (`Cargo.toml`), áp dụng `m20261304_000001_speaker_submission_files.rs`, hiện thực `src/services/submission_files.rs` (TTL ngắn 600s/300s, giới hạn 5 init/giờ/đơn, kiểm tra tên tệp/MIME/kích thước/`%PDF-`/`PK\x03\x04` bằng `read_magic_prefix`, `probe_storage`, `run_cleanup`), API-26..29 & API-42 (header `Cache-Control: no-store` trên URL tải xuống), scheduler `submission_file_cleanup` (mỗi 10 phút), `REVOKE DELETE ON speaker_submission_files` trong `harden.sql`, Query 8 trong `deploy/monitoring/queries.sql`, **7/7 test tích hợp MinIO thật** (`tests/requests/submission_files.rs`) và service `minio` + bucket `event-platform-test` trong `.github/workflows/ci.yaml` |

#### Phase M5: Thu hẹp schema và vai trò

| Mục | Nội dung |
|---|---|
| Mục tiêu | Thực thi cổng kiểm chứng trước thu hẹp và bảo đảm tính nhất quán dữ liệu sau M1–M4; xóa vật lý cột/bảng cũ chỉ thực hiện sau khi đáp ứng đủ cổng bảo toàn dữ liệu và phê duyệt Q39 |
| Công việc | Chạy truy vấn kiểm chứng (16.3.3, M5) trước thu hẹp; kiểm tra `approved_speaker_count_drift` và các bất biến 19.3; cập nhật `deploy/postgres/harden.sql` và `deploy/monitoring/queries.sql`; giữ nguyên hai bảng `speaker_applications`, `speaker_profiles` ở trạng thái đóng băng (`REVOKE INSERT, UPDATE, DELETE`) và `events.speaker_id` chưa `DROP` cho tới khi bản xuất dữ liệu kèm checksum và phê duyệt Q39 / hậu phát hành theo 16.3.3 hoàn tất |
| Dependencies | M4; kiểm chứng đầy đủ M1–M4 |
| Deliverables | Migration `migration/src/m20261305_000001_contract_legacy_speaker.rs`; `deploy/monitoring/queries.sql` (Queries 6 & 8); `src/services/ops.rs`; `deploy/restore.sh`; `deploy/postgres/harden.sql` |
| Acceptance criteria | Migration M5 thực thi truy vấn kiểm chứng `events.speaker_id` không rỗng ở event không phải `draft` và `RAISE EXCEPTION` nếu còn ca chưa backfill/va chạm; truy vấn 19.3 (`registration_counter_drift`, `published_without_outbox`, `approved_speaker_count_drift`) và Query 8 đều `0`; `check_registration_counters` thoát `0`; không còn `Role::Speaker` hay route Speaker v1.2 |
| Trạng thái | **Hoàn thành (2026-11-15) — cổng kiểm chứng trước thu hẹp** — Đã áp dụng `m20261305_000001_contract_legacy_speaker.rs`: thực thi truy vấn kiểm chứng §16.3.3 / §19.3.4 và fail-fast (`RAISE EXCEPTION`) nếu có event không phải `draft` có `speaker_id IS NOT NULL` mà chưa có bản ghi `speaker` hoặc `attendee` `registered` hợp lệ trong `event_participations`. Lưu ý theo đúng §16.3.3: bước `DROP` vật lý cột `events.speaker_id` và hai bảng v1.2 đã đóng băng (`speaker_applications`, `speaker_profiles`, vẫn chỉ đọc ở vài lookup fallback và bị `harden.sql` chặn mọi `INSERT, UPDATE, DELETE` đối với `app_runtime`) được giữ lại sau cổng phê duyệt Q39 / xuất dữ liệu kèm checksum hậu phát hành |

### 16.5. Phase P6-R: Đánh giá lại Phase 6

**Mục tiêu.** Kiểm tra lại từng sản phẩm của Phase 6 đã làm ở đường cơ sở v1.2 (16.2) với kiến trúc v1.3 đã được hiện thực trên `main`, cập nhật và xác minh lại trước khi hoàn tất tích hợp Phase 6.

**Phương pháp & kết quả (2026-11-15).** Đối chiếu trên `main` mọi sản phẩm từ các commit nền v1.2 (`f27fefc`, `b72b283`, `83029f2`, `800e0ec`, `df4b2e0`, `49badaa`, `034f89f`, `b822cf2`, `3a495eb`) với mô hình v1.3 và ghi kết luận **Giữ**, **Sửa**, hoặc **Chạy lại** kèm bằng chứng cụ thể:

| Workstream | Sản phẩm | Kết luận P6-R | Bằng chứng & tình trạng xác minh (2026-11-15) |
|---|---|---|---|
| WS-A (`f27fefc`, `b72b283`) | `Dockerfile` | **Sửa** (đã cập nhật) | `Dockerfile` dùng multi-stage: `node:22-bookworm-slim` build `frontend/` → `frontend/dist`, `rust:1.95.0-slim-bookworm` build `--locked` với `Cargo.toml` đã bật feature `storage_aws_s3` (OpenDAL, 526 crate trong `Cargo.lock`), stage runtime Debian 12 không root (`10001:10001`) kèm binary, `config/production.yaml` và `frontend/dist` |
| WS-A | `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example` | **Sửa** (đã thêm `STORAGE_*`; còn `FRONTEND_ORIGIN` thừa) | Đã khai báo `STORAGE_BUCKET`, `STORAGE_REGION`, `STORAGE_ENDPOINT`, `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY`, `STORAGE_PUBLIC_ORIGIN`; giữ tách mạng `edge`/`backend`, `mem_limit`/`pids_limit`, không đặt MinIO trên đường production (`--profile local` chỉ có Mailpit). Lưu ý tồn đọng nhẹ: `docker-compose.prod.yml:33` và `.env.prod.example:32` vẫn giữ khai báo biến `FRONTEND_ORIGIN` cũ dù `config/production.yaml` đã tắt CORS và không còn đọc biến này (đã bỏ yêu cầu này khỏi `docs/runbooks/go-live-checklist.md`) |
| WS-A | `deploy/nginx/*` | **Giữ** (đã kiểm chứng) | `deploy/nginx/nginx.conf.template` giữ proxy `location /` phục vụ SPA + API cùng origin, `client_max_body_size 1m` (tệp PUT thẳng lên storage), `resolver` động, `location = /api/v1/me/password` vào auth limit zone, TLS 1.2/1.3 Mozilla intermediate; `src/app.rs::api_fallback_routes()` (`/api`, `/api/{*rest}`) ngăn fallback HTML nuốt 404 JSON của `/api/*` (V21) |
| WS-A | `deploy/postgres/{roles.sql,harden.sql}` | **Sửa** (đã cập nhật `harden.sql`; **Giữ** `roles.sql`) | `roles.sql` giữ tách `app_owner`, `app_runtime`, `app_queue` (`loco_queue`, V7); `harden.sql` cập nhật `REVOKE DELETE` cho `users, speaker_applications, event_participations, speaker_submissions, speaker_submission_files` và thêm `REVOKE INSERT, UPDATE, DELETE ON speaker_applications, speaker_profiles FROM app_runtime` |
| WS-A | `deploy/release.sh`, `deploy/smoke.sh`, `src/transport.rs` (+ `src/settings.rs`) | **Sửa & chạy lại** (đã cập nhật boot guard, mở rộng `smoke.sh` 1–11 & xác minh live) | `src/transport.rs` thêm kiểm tra `STORAGE_ENDPOINT` bắt buộc `https://` ở production (`test` phủ đủ); `src/settings.rs::enforce_production` & `production_storage_findings` kiểm tra `STORAGE_*`, `STORAGE_PUBLIC_ORIGIN` (`https://` không path) và bắt buộc tắt `cors`/`fallback` khi bật `static`. `bash deploy/release.sh --env-file deploy/.env.prod.local --local` chạy thành công (`event-platform:3a495eb`, migrate tới M5, `harden.sql`, `doctor` 3/3 xanh); kiểm tra trực tiếp trên DB prod xác nhận `app_runtime` bị `ERROR: permission denied` khi `DELETE FROM speaker_submission_files` và `INSERT INTO speaker_applications`; `deploy/smoke.sh` đạt **10/10** kiểm tra đang bật (1–6 + SPA `/`, `/events`, `/api/v1/does-not-exist` JSON `404`, `/program`; `SMOKE_RUN_STORAGE_PROBE=1` bỏ qua có chủ đích do `.env.prod.local` dùng `STORAGE_ENDPOINT=""` giả lập, còn luồng MinIO/probe thật được kiểm chứng bởi 7 test `tests/requests/submission_files.rs` và job `test` có service `minio` ở `.github/workflows/ci.yaml`) |
| WS-B (`83029f2`, `800e0ec`) | `deploy/backup.sh`, `deploy/restore.sh` | **Sửa & chạy lại** (đã cập nhật `restore.sh` & diễn tập lại sau khi sửa `harden.sql`) | `backup.sh` giữ `pg_dump -Fc` (`public` + `loco_queue`, tạo bản sao `61.418 byte` trong `3s`); `restore.sh` bỏ `speaker_without_profile`, thay bằng `speaker_count_drift` (`approved_speaker_count` so với `event_participations` loại `speaker`), áp dụng `harden.sql` v1.3 và chạy lại sau cập nhật P6-R: `outbox_sweep` (`0`), `email_notification_sweep` (`0`), bất biến 19.3 `0\|0\|0\|0`, `check_registration_counters` (`0`), `ops_report` (`healthy: true`), đạt **`RESTORE DRILL PASSED`** (`15s`); quy trình đồng bộ object storage (`speaker_submission_files`, đối soát PITR và orphan `submission-files/`) ghi ở `docs/runbooks/db-restore.md` §5 |
| WS-B | `ops_report`, `deploy/monitoring/queries.sql`, `src/services/ops.rs` | **Sửa** (đã cập nhật) | `src/services/ops.rs` đọc `event_participations` và thêm chỉ số `approved_speaker_count_drift`; `deploy/monitoring/queries.sql` đã cập nhật Query 6 và bổ sung Query 8 giám sát 5 chỉ số của `speaker_submission_files` (`stale_pending_uploads`, `unpurged_ended_files_1h`, `unpurged_ended_files_24h`, `file_ownership_or_key_violation`, `overdue_retention_active_files`) |
| WS-B | `docs/runbooks/*` | **Sửa** (đã cập nhật) | Đã cập nhật `docs/runbooks/db-restore.md` (thay bất biến cũ bằng `approved_speaker_count` drift / `speaker_count_drift = 0`, cập nhật bước 4 `harden.sql`, thêm mục 5 về sao lưu/khôi phục đồng bộ object storage, đối soát thiếu object sau PITR, lọc orphan `submission-files/` bỏ qua `submission-files/_probe/`, chạy `submission_file_cleanup` & Query 8) và `docs/runbooks/go-live-checklist.md` (cập nhật §1 thay `FRONTEND_ORIGIN` bằng `STORAGE_*` & `STORAGE_PUBLIC_ORIGIN`, thêm §7 cho bucket ACL riêng tư, CORS `PUT` từ `FRONTEND_URL`, IAM/V19, CSP `connect-src`, probe/scheduler `submission_file_cleanup`) |
| WS-C (`df4b2e0`, `49badaa`) | `deploy/loadtest/{seed.sql,reads.js,publish_fanout.js,contended_speaker_approval.js,file_upload_lifecycle.js,run.sh}`, `docs/load-test-report.md` | **Chạy lại** (đã chạy đủ 5 kịch bản v1.3 & cập nhật báo cáo 2026-11-15) | `deploy/loadtest/run.sh --env-file deploy/.env.prod.local` chạy đủ 5 kịch bản trên `event-platform:3a495eb` và đạt **`LOADTEST SUITE PASSED`**: `reads.js` `122.571` reqs (`2.042,37/s`, p95 **`20,86 ms`**), `contended_registration.js` (`201`×25 / `409`×25, p95 **`105,77 ms`**), `contended_speaker_approval.js` (`200`×5 / `409`×5 `speaker_limit_reached`, p95 **`53,90 ms`**), `file_upload_lifecycle.js` (`100/100` checks, `status_500 = 0`, `local_api` 90 reqs p95 **`16,10 ms`**, 10 `/complete` gọi AWS S3 ngoài WAN do `.env.prod.local` không có MinIO trả `503` ~`1,07–1,09 s`), `publish_fanout.js` (`fanout_start_ms = 651 ms`, `fanout_created_ms = 756 ms`, 60 người nhận); DB check **`25\|25\|5\|5\|60\|0\|0\|0`**, `ops_report` `healthy: true`; `docs/load-test-report.md` đã ghi đầy đủ số liệu 2026-11-15 (giữ đường cơ sở 2026-11-14 ở §5) và dọn sạch stack (`down -v`) |
| WS-C | `cargo audit`/`deny`, kiểm tra header và CORS | **Chạy lại** (đã xác minh 2026-11-15) | `cargo audit` (526 crate gồm OpenDAL/`storage_aws_s3`, 1.509 advisory): 0 lỗ hổng, 1 allowed warning `RUSTSEC-2024-0449` (`unsafe-libyaml 0.2.11` qua `loco-rs 1.3.1`, ghi trong `deny.toml`); `cargo deny check`: `advisories ok, bans ok, licenses ok, sources ok`; kiểm tra live HTTPS trên `https://localhost:8443/` xác nhận `Strict-Transport-Security`, CSP `connect-src 'self' https://localhost:8443`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`, `COOP: same-origin` và `Cache-Control: no-store` trên `/api/*` (`src/transport.rs::tests::production_secure_headers_are_strict` & `docs/load-test-report.md` §4) |
| WS-D (`034f89f`, `b822cf2`, `3a495eb`) | `docs/security-review.md` và các sửa | **Sửa** (đã review chênh lệch 2026-11-15) | Đã cập nhật `docs/security-review.md`: bảo toàn báo cáo WS-D gốc (`df4b2e0`), cập nhật bảng kiểm soát (`harden.sql`, inventory, CSP/CORS), và bổ sung **v1.3 + P6-R Security Delta Review (2026-11-15)** bao gồm BOLA/policy trên đơn & tệp, chống tự duyệt co-admin (`403`), ẩn `notes_to_admin`/`review_note` ở API-16, kiểm soát presigned PUT/GET & magic bytes, rủi ro tồn dư ADR-022 (Q44 hoãn quét mã độc ở MVP), SPA cùng origin ADR-024, đánh giá lại SEC-12 (hết hiệu lực khi chỉ Admin publish) & SEC-14 (hết đối tượng khi API tắt CORS) |
| Tích hợp Phase 6 | Bước hoàn tất Phase 6 trên v1.3 | **Hoàn thành** (2026-11-15) | Đã đồng bộ cập nhật `.github/workflows/ci.yaml` (`minio` service + bucket `event-platform-test`), 0.1, 0.9, 0.10, 16.2, 16.4, 16.5, 18.2 (Q8 đã quyết, Q44 hoãn có ADR-022), 18.3 (V7, V11, V18–V26), `docs/load-test-report.md`, `docs/security-review.md` và các runbook trên `main` |

**Tiêu chí chấp nhận P6-R (đã đạt 2026-11-15).** Mọi dòng ở bảng trên đã có kết luận **Giữ**, **Sửa** hoặc **Chạy lại** kèm bằng chứng kiểm chứng; `docs/security-review.md` có phần rà soát chênh lệch v1.3 không còn finding mức HIGH hay MEDIUM mở; Q44 (quét mã độc) và Q8 đã ghi nhận đầy đủ ở 18.2; V18–V26 đã cập nhật ở 18.3.

### 16.6. Sơ đồ phụ thuộc

```mermaid
flowchart LR
    done["Phase 1 đến 5<br/>(v1.2, đã hoàn thành)"] --> g0["G0<br/>Draft v1.3 được duyệt<br/>và cho phép triển khai"]
    g0 --> m1["M1<br/>Mở rộng schema,<br/>event_participations"]
    m1 --> m2["M2<br/>Event chỉ Admin"]
    m2 --> m3["M3<br/>Đơn trình bày,<br/>duyệt, chương trình"]
    m3 --> m4["M4<br/>Tệp trình bày,<br/>object storage"]
    m4 --> m5["M5<br/>Thu hẹp schema"]
    m5 --> p6r["P6-R<br/>Đánh giá lại Phase 6"]
    p6ws["Phase 6 WS-A đến WS-D<br/>(đã làm, tạm dừng)"] -.-> p6r
    p6r --> p6["Phase 6<br/>Tích hợp và go-live"]
    spa["Vite SPA<br/>(ngoài phase M)"] -.-> p6
```

Ghi chú: M1 đến M5 tuần tự, vì mỗi phase dựa vào schema và mã của phase trước; không có phase nào chạy song song với phase khác trên cùng DB test. Vite SPA không chặn M1 đến M5 và có thể bắt đầu khi API của M2 và M3 ổn định; nó là điều kiện của bước tích hợp Phase 6 (16.3.10). Phase 4 và Phase 5 của v1.2 từng có thể làm song song sau Phase 3; điều đó đã là lịch sử.

---

## 17. Architecture Decision Records

Mỗi ADR có trạng thái **Accepted** cho MVP trừ khi ghi khác. Nhận định về hiệu năng/độ tin cậy chỉ dựa trên đặc tính đã biết của công nghệ, không dựa trên benchmark chưa thực hiện.

**Quy tắc lịch sử (v1.3).** ADR không bị xóa. Khi một quyết định bị thay thế, ADR cũ giữ nguyên văn bản, đổi trạng thái thành **Superseded (bị thay thế bởi ADR-0xx)** và ADR mới ghi rõ nó thay thế phần nào. ADR-001 đến ADR-016 ghi quyết định của v1.0 đến v1.2 (Hiện trạng v1.2, phần lớn đã hiện thực ở Phase 1 đến 5). ADR-017 đến ADR-024 là quyết định của v1.3 (Đích v1.3); chúng có trạng thái **Accepted** khi là quyết định đã được người dùng xác nhận ngày 2026-11-14, và **Proposed** khi là đề xuất thiết kế chờ review của Draft v1.3. Chưa ADR nào của v1.3 được hiện thực.

| ADR | Tiêu đề | Trạng thái | Quan hệ với ADR khác |
|---|---|---|---|
| ADR-001 đến ADR-006 | Loco, Modular Monolith, PostgreSQL, SeaORM, queue Postgres, tách gửi email | Accepted | Không đổi |
| ADR-007 | RBAC kèm policy theo quyền sở hữu | **Superseded (ADR-017, ADR-019)** | Phần vai trò bị ADR-017 thay, phần sở hữu event bị ADR-019 thay |
| ADR-008, ADR-009, ADR-010 | Outbox, Redis, microservices | Accepted | Không đổi |
| ADR-011 | Kiểm soát sức chứa bằng khóa dòng event + counter + CHECK | Accepted | Mở rộng bởi ADR-020 |
| ADR-012 đến ADR-016 | JWT và `token_version`; retry do DB điều khiển; `AuthEmailWorker`; fan-out có checkpoint; email thông báo | Accepted | Không đổi, được bảo toàn qua chuyển đổi (10.14) |
| ADR-017 | Vai trò nền tảng `user`/`admin`; Speaker là loại tham gia theo event | Accepted | Thay ADR-007 (phần vai trò) |
| ADR-018 | Mô hình tham gia hợp nhất `event_participations` + `speaker_submissions` (phương án A) | Proposed | Dựa trên ADR-011 |
| ADR-019 | Chỉ Admin quản lý event | Accepted | Thay ADR-007 (phần sở hữu) và quyết định Q2 ở 18.0 |
| ADR-020 | Giới hạn Speaker bằng khóa dòng event + bộ đếm + CHECK | Proposed | Mở rộng ADR-011 (không thay) |
| ADR-021 | Tệp trình bày trên object storage riêng tư, presigned PUT/GET qua `ctx.storage` của Loco | Proposed | Mới |
| ADR-022 | Hoãn quét mã độc ở MVP, ghi nhận rủi ro tồn dư | Proposed | Mới, bổ sung ADR-021 |
| ADR-023 | Chuyển đổi forward-only theo expand/contract; đổi tên `event_registrations` tại chỗ; đóng băng bảng v1.2 | Proposed | Mới |
| ADR-024 | Vite SPA cùng origin, phục vụ bởi static middleware của Loco | Accepted | Ghi lại quyết định của người dùng, thay mặc định của Q26 |

### ADR-001: Dùng Loco thay vì Axum thuần

- **Context**: Cần backend Rust với auth, ORM, migration, background job, mailer, config theo môi trường, CLI vận hành. Đội muốn tập trung vào nghiệp vụ.
- **Decision**: Dùng Loco 1.3.x (trên Axum 0.8, SeaORM 2.0), theo convention thư mục và `Hooks` của Loco.
- **Alternatives**: (1) Axum + tự ghép SeaORM/sqlx, `jsonwebtoken`, `lettre`, một thư viện job queue, config loader; (2) Actix Web với cách ghép tương tự.
- **Rationale**: Loco cung cấp sẵn các phần MVP cần và đã được kiểm tra (mục 0.2): starter auth với Argon2id và JWT, queue Postgres có retry/unique job/reaper/retention, mailer SMTP có template, config YAML có `get_env`, `cargo loco doctor`, test helper. Handler vẫn là Axum nên dùng được extractor và tower layer khi cần.
- **Trade-offs**: Phụ thuộc vào nhịp phát triển và quyết định của một framework nhỏ hơn Axum; có breaking change giữa các minor (ví dụ 1.3.0 đổi feature mặc định, đổi kiểu JWT). Một số tài liệu chính thức chưa đồng bộ với mã nguồn (mục 0.3). Nhiều quyết định mặc định (thuật toán JWT, định dạng lỗi) phải theo framework.
- **Consequences**: Pin `loco-rs` theo minor (`1.3`), đọc CHANGELOG trước khi nâng; spike xác minh các điểm [Verify]; tránh sửa hành vi nội bộ framework, chỉ mở rộng qua `Hooks`, extractor, middleware.

### ADR-002: Modular Monolith

- **Context**: MVP có 6 module nghiệp vụ liên kết chặt (đăng ký phụ thuộc event, event phụ thuộc speaker, thông báo phụ thuộc event và preference), một đội nhỏ, tải chưa biết.
- **Decision**: Một codebase, một binary, module tách theo file trong `services/` với quy tắc phụ thuộc một chiều (mục 5.5). Chạy thành hai loại process (API, worker+scheduler) từ cùng binary.
- **Alternatives**: Microservices (auth, event, registration, notification); monolith không phân module.
- **Rationale**: Transaction xuyên module (duyệt đơn đổi role, publish ghi outbox, đăng ký cập nhật counter) đơn giản và đúng khi cùng một database. Deploy, debug, test đơn giản hơn. Ranh giới module rõ giúp tách sau này nếu cần.
- **Trade-offs**: Không scale độc lập từng module (trừ tách API/worker); một lỗi nghiêm trọng có thể ảnh hưởng cả process; kỷ luật phụ thuộc module phải được review thủ công.
- **Consequences**: Code review kiểm tra quy tắc phụ thuộc; mỗi module sở hữu bảng của mình, module khác chỉ đọc qua service hoặc model method công khai.
- **Ghi chú v1.3**: Quyết định không đổi. Ví dụ "duyệt đơn đổi role" ở Rationale thuộc v1.2; ở v1.3 transaction xuyên module điển hình là duyệt đơn trình bày cập nhật `approved_speaker_count` (ADR-020). Danh sách module thay đổi: thêm `participations`, `submissions`, `submission_files`, bỏ `speakers` (4.3).

### ADR-003: PostgreSQL

- **Context**: Dữ liệu quan hệ, cần transaction, khóa dòng, constraint phức tạp, và một nơi lưu job queue bền vững.
- **Decision**: PostgreSQL (phiên bản 16+; chốt theo dịch vụ managed) là nguồn sự thật duy nhất.
- **Alternatives**: MySQL/MariaDB; SQLite (Loco hỗ trợ).
- **Rationale**: Có `SELECT ... FOR UPDATE`, `FOR UPDATE SKIP LOCKED` (dùng bởi queue Loco), partial unique index, CHECK constraint, `ON CONFLICT`, `jsonb`, mảng, `gen_random_uuid()`; được Loco hỗ trợ cho cả database và queue. SQLite không phù hợp nhiều instance API và ghi đồng thời.
- **Trade-offs**: Là điểm nghẽn và single point of failure chung cho dữ liệu và queue; cần quản lý connection pool cẩn thận.
- **Consequences**: Dùng managed PostgreSQL có backup/PITR; theo dõi số connection; thiết kế transaction ngắn.

### ADR-004: SeaORM

- **Context**: Cần ORM/truy vấn có kiểu, migration, sinh entity.
- **Decision**: SeaORM 2.0 (đi kèm Loco) cho entity và truy vấn thông thường; SQL thô có tham số cho các câu lệnh cần tính năng riêng của PostgreSQL (khóa, `ON CONFLICT ... WHERE`, fan-out `INSERT ... SELECT`). Không thêm repository layer.
- **Alternatives**: Diesel; sqlx thuần (query checked tại compile time).
- **Rationale**: Loco tích hợp SeaORM sâu: migration DSL, `cargo loco db entities`, `ModelError`, pagination, `Authenticable`. Đổi ORM đồng nghĩa bỏ phần lớn lợi ích của ADR-001. SeaORM hỗ trợ `lock_exclusive()` cho `FOR UPDATE`.
- **Trade-offs**: Câu lệnh phức tạp viết bằng SQL thô không được kiểm tra kiểu lúc compile; ORM async thêm một lớp trừu tượng cần hiểu khi tối ưu.
- **Consequences**: SQL thô tập trung trong model/service tương ứng, có test tích hợp phủ từng câu.

### ADR-005: Job queue trên PostgreSQL

- **Context**: Cần job bền vững (gửi email, fan-out) sống qua restart, có retry; muốn ít thành phần hạ tầng.
- **Decision**: `queue.kind: Postgres` của Loco, cùng database với dữ liệu nghiệp vụ, qua pool riêng.
- **Alternatives**: Redis queue của Loco; RabbitMQ/SQS; `BackgroundAsync` (không bền vững).
- **Rationale**: Không thêm hạ tầng; unique job chỉ có ở queue SQL (Redis trả lỗi, F4) và retry có backoff (dùng cho `AuthEmailWorker`) chỉ có ở queue SQL (F3); backup cùng dữ liệu; dequeue dùng `SKIP LOCKED`. Với outbox và email thông báo, app không phụ thuộc retry của queue (ADR-013), nên queue chỉ cần bền vững và chạy job.
- **Trade-offs**: Polling (`poll_interval_sec` 1 giây) thêm độ trễ và tải truy vấn nhỏ; bảng queue tăng nếu không bật retention; chia sẻ tài nguyên DB với nghiệp vụ. Enqueue không cùng transaction với SeaORM (F2), nên vẫn cần outbox.
- **Consequences**: Bật `reaper` và `retention`; theo dõi tồn đọng queue; xem lại khi lượng job làm tăng đáng kể tải DB (ADR-009).

### ADR-006: Tách gửi email khỏi HTTP request

- **Context**: Gửi SMTP có độ trễ và lỗi không kiểm soát được; publish một event có thể sinh email cho rất nhiều người.
- **Decision**: Request chỉ ghi DB (và outbox). Mọi email đi qua worker của app, gửi bằng `deliver_now`. Email thông báo dùng `SendEmailNotificationWorker` với trạng thái theo người nhận; email xác minh/reset dùng `AuthEmailWorker` (ADR-014). Không dùng `MailerWorker` của Loco.
- **Alternatives**: Gửi đồng bộ trong request; `BackgroundAsync` (tokio spawn trong process API); dùng `Mailer::mail` cho cả email thông báo.
- **Rationale**: Latency API không phụ thuộc SMTP; lỗi provider không thành lỗi người dùng; retry và theo dõi theo từng người nhận. `Mailer::mail` của Loco không có retry và không ghi trạng thái theo người nhận (F6).
- **Trade-offs**: Thêm bảng trạng thái, worker, sweep; email đến chậm vài giây; cần vận hành worker.
- **Consequences**: Mục 10. Phải chạy worker ở mọi môi trường có gửi email thật.

### ADR-007: RBAC kèm policy theo quyền sở hữu

- **Trạng thái**: **Superseded (bị thay thế bởi ADR-017, ADR-019).** Văn bản bên dưới được giữ nguyên làm lịch sử của Hiện trạng v1.2 (đã hiện thực ở Phase 2 và 3).
- **Context**: Ba nhóm quyền rõ ràng (user, speaker, admin); quyền trên event phụ thuộc người phụ trách.
- **Decision**: Một cột `users.role` với 3 giá trị; policy là hàm thuần trong `authz` kết hợp role và quan hệ sở hữu; kiểm tra bắt buộc ở service.
- **Alternatives**: Bảng `roles`/`user_roles`/`permissions` (RBAC đầy đủ); ABAC/policy engine (Casbin, Cedar); chỉ kiểm tra role ở controller.
- **Rationale**: Đủ cho yêu cầu, dễ đọc và test. Bảng quyền động là YAGNI khi chỉ có 3 vai trò cố định. Kiểm tra ở controller không đủ để chống BOLA.
- **Trade-offs**: Một user chỉ có một role, nên admin không thể đồng thời là speaker phụ trách event (`speaker_id` phải trỏ tới user `role = speaker`, xem Q22). Thêm vai trò mới cần migration và sửa code.
- **Consequences**: Ma trận 7.13 là đặc tả; mỗi ô có test. Vì role có thể đổi trong lúc một request đang chạy, mọi thao tác ghi phụ thuộc role/status đọc lại role trên dòng `users` khóa `FOR SHARE` trong transaction của nó; thu hồi/khóa tài khoản khóa `FOR UPDATE`; thứ tự khóa toàn cục ở 5.6 (7.10.1, TC-SPK-CON-01).
- **Ghi chú v1.3**: Thay bằng ADR-017 (vai trò nền tảng chỉ `user` và `admin`) và ADR-019 (chỉ Admin quản lý event). Nguyên tắc "policy là hàm thuần, kiểm tra bắt buộc ở service trên dữ liệu đã khóa, không chỉ ở controller" **được giữ** và áp dụng cho các policy mới (7.10).

### ADR-008: Khi nào cần transactional outbox

- **Context**: Publish event và yêu cầu gửi thông báo phải nhất quán; queue không chung transaction với dữ liệu (F2).
- **Decision**: Dùng outbox (`outbox_events`) cho mọi tác vụ bất đồng bộ mà **việc bỏ sót là lỗi nghiệp vụ** và được kích hoạt bởi một thay đổi trạng thái. MVP: `event.published`. Tác vụ "best-effort" mà người dùng tự thử lại được (email xác minh, reset mật khẩu) enqueue trực tiếp sau commit.
- **Alternatives**: Enqueue sau commit cho mọi thứ; ghi thẳng vào `pg_loco_queue`; CDC.
- **Rationale**: Outbox là cách duy nhất trong các phương án trên vừa không mất yêu cầu vừa không cần hạ tầng mới (mục 10.3). Với email auth, người dùng có nút "gửi lại", nên chi phí outbox không đáng.
- **Trade-offs**: Thêm bảng, worker dispatch, sweep; độ trễ xấu nhất khoảng một chu kỳ sweep; consumer phải idempotent.
- **Consequences**: Mọi loại thông báo mới (hủy event, nhắc lịch) đi qua outbox theo mục 10.13. Outbox dùng chung hợp đồng retry/lease của ADR-013 và ADR-015.

### ADR-009: Khi nào bổ sung Redis

- **Context**: Redis hay được thêm làm cache, rate limiter, queue, session store.
- **Decision**: Không dùng Redis trong MVP.
- **Alternatives**: Redis cho queue (Loco hỗ trợ `worker_redis`), cache (`cache` của Loco), rate limit phân tán.
- **Rationale**: JWT không cần session store; rate limit IP làm ở edge; rate limit theo tài khoản làm trong DB; queue Postgres đủ và có retry (Redis queue của Loco không retry tự động).
- **Trade-offs**: Không có cache dùng chung giữa instance; rate limit in-process (nếu dùng) không chia sẻ.
- **Consequences**: Cân nhắc Redis khi có **ít nhất một** tín hiệu đo được: (1) truy vấn đọc lặp (danh sách event công khai) chiếm phần lớn tải DB và không giải quyết được bằng index/read replica; (2) cần rate limit chính xác trên nhiều instance mà edge không đáp ứng; (3) tải polling/ghi của queue Postgres ảnh hưởng latency nghiệp vụ; (4) cần pub/sub thời gian thực. Khi chuyển queue sang Redis phải tự xử lý retry (F3).

### ADR-010: Khi nào tách microservices

- **Context**: Câu hỏi thường gặp khi hệ thống lớn lên.
- **Decision**: Không tách trong MVP.
- **Alternatives**: Tách notification service ngay từ đầu.
- **Rationale**: Chưa có nhu cầu scale độc lập, đội độc lập, hay công nghệ khác nhau; tách sớm biến transaction cục bộ thành giao dịch phân tán.
- **Trade-offs**: Mọi module deploy cùng nhau.
- **Consequences**: Cân nhắc tách khi có tín hiệu: (1) module notification cần scale/deploy với nhịp khác hẳn và việc tách process worker không còn đủ; (2) có đội riêng sở hữu một module và xung đột deploy thường xuyên; (3) yêu cầu cô lập dữ liệu/tuân thủ cho một phần hệ thống; (4) một module cần công nghệ/runtime khác. Ứng viên đầu tiên là notification, vì đã giao tiếp qua outbox, ranh giới sẵn có.

### ADR-011: Kiểm soát sức chứa bằng khóa dòng event + counter + CHECK

- **Context**: Không được vượt capacity hay đăng ký trùng dưới tải đồng thời.
- **Decision**: Phương án A ở mục 6.11.
- **Alternatives**: Update có điều kiện; `SERIALIZABLE`; advisory lock; đếm động không có counter.
- **Rationale**: Đúng dưới `READ COMMITTED`, mã lỗi rõ, thứ tự khóa đơn giản, có lưới an toàn ở DB.
- **Trade-offs**: Tuần tự hóa đăng ký trên một event; counter là dữ liệu dẫn xuất phải giữ đồng bộ.
- **Consequences**: Load test ở Phase 6; truy vấn đối soát (19.3); nếu nghẽn, chuyển sang update có điều kiện.
- **Ghi chú v1.3**: Quyết định **không bị thay thế**; được mở rộng bởi ADR-020 cho giới hạn Speaker. Bảng chứa bản ghi đăng ký nay là `event_participations` (ADR-018) và chỉ các dòng `attendee` ở `registered` tính vào `capacity`; cơ chế `events FOR UPDATE` → kiểm tra → ghi → `registered_count` bằng biểu thức SQL → CHECK được giữ từng chữ.

### ADR-012: JWT Bearer, kiểm tra user mỗi request, thu hồi bằng `token_version`

- **Context**: Loco cấp JWT stateless, không có refresh token, không có danh sách thu hồi (F9). Cần khóa tài khoản và thu hồi quyền có hiệu lực ngay.
- **Decision**: Access token 24 giờ trong header `Bearer`; claim `tv`; extractor nạp user và so `token_version`, `status` ở mỗi request; role luôn đọc từ DB.
- **Alternatives**: Token ngắn + refresh token (tự xây); session phía server (`auth_session` của Loco, cookie); token dài không kiểm tra DB.
- **Rationale**: Dùng đúng cơ chế Loco cung cấp (`JWTWithUser` đã nạp user), chỉ thêm một so sánh số nguyên; thu hồi tức thì không cần bảng blacklist. Bearer header tránh CSRF.
- **Trade-offs**: Một truy vấn DB mỗi request đã xác thực; người dùng phải đăng nhập lại mỗi ngày; token bị đánh cắp dùng được tới khi hết hạn hoặc bị thu hồi thủ công; token trong JS có rủi ro XSS.
- **Consequences**: Q3 quyết định có làm refresh token/cookie hay không sau MVP.
- **Ghi chú v1.3**: Không đổi. Claim vẫn là `pid`, `exp`, `tv`; vai trò (nay chỉ `user` hoặc `admin`, ADR-017) và trạng thái luôn đọc từ DB ở mỗi request. Vì vậy chuyển đổi tài khoản `speaker` sang `user` ở M3 chỉ cần tăng `token_version`.

### ADR-013: Database là nguồn thẩm quyền về retry; Loco queue chỉ thực thi

- **Context**: Bản v1.0 có hai cơ chế cùng lên lịch retry cho một lỗi: retry của Loco (`max_retries`, `run_at`) và `attempts`/`available_at` + sweep của app. Claim outbox không kiểm tra `available_at`, nên job có thể chạy trước hạn. Bộ đếm của Loco không tăng khi reaper requeue và bắt đầu lại từ 0 với job do sweep tạo (F3, F5), nên không giới hạn được tổng số lần thử của một dòng.
- **Decision**: Với `OutboxDispatchWorker` và `SendEmailNotificationWorker`: `max_retries = 0`; `attempts` tăng khi claim; `available_at` là thời điểm thử tiếp; claim yêu cầu `available_at <= now()` và `attempts < max_attempts`; worker ghi kết quả rồi trả `Ok`; sweep mỗi phút enqueue dòng đến hạn hoặc có lease hết hạn (10.4).
- **Alternatives**: Loco lên lịch, DB giữ trạng thái; kết hợp cả hai với công thức đồng bộ (10.4.1).
- **Rationale**: Một nguồn sự thật cho số lần thử, thời điểm, trạng thái; giới hạn số lần thử đúng cả khi worker chết; truy vấn được bằng SQL; API enqueue của Loco không có `run_at` (F21) nên dù sao cũng cần sweep để hẹn giờ.
- **Trade-offs**: Độ phân giải retry bằng chu kỳ sweep (≤ 60 s); mỗi phút một subprocess scheduler; thêm code sweep.
- **Consequences**: `AuthEmailWorker` (không có bảng trạng thái) vẫn dùng retry của Loco; mỗi worker chỉ có một cơ chế. Reaper chỉ là vệ sinh queue. Logic retry do DB quản lý (điều kiện claim, backoff, giới hạn lượt, sweep) kiểm thử được ở `ForegroundBlocking`; retry tự động của Loco cho `AuthEmailWorker` chỉ được xác minh bằng test `BackgroundQueue` (TC-QUEUE-RETRY-01), không bằng test `ForegroundBlocking` (15.1).
- **Ghi chú v1.3**: Không đổi; được bảo toàn qua chuyển đổi (10.14).

### ADR-014: Email xác minh và reset mật khẩu qua `AuthEmailWorker`

- **Context**: `MailerWorker` của Loco không retry và lưu email đã render (có link chứa token plaintext) trong `pg_loco_queue.task_data` (F6). Token sinh lúc request có thể hết hạn khi job còn chờ, và job cũ có thể gửi token đã bị thay thế.
- **Decision**: Worker của app với payload `{user_id, kind, generation}`; mỗi yêu cầu được API chấp nhận tăng bộ đếm thế hệ trong `users` và xóa token cũ; thao tác thu hồi (reset thành công, đổi mật khẩu, khóa tài khoản) cũng tăng thế hệ reset; worker khóa user `FOR UPDATE` và chỉ phát hành token (32 byte từ `OsRng`, lưu SHA-256) khi thế hệ khớp; gửi bằng `deliver_now`; retry của Loco (`max_retries` 3, backoff 30 s); unique key `auth:<kind>:<user_id>:<generation>`, priority 100; cooldown theo `*_requested_at`, tách khỏi `*_sent_at`. Không thêm bảng (10.4.6, v1.2).
- **Alternatives**: Giữ `MailerWorker` (phương án A ở 10.4.6); dùng outbox + bảng trạng thái như email thông báo. Cho nhận diện job lỗi thời: dùng chung `token_version`, timestamp yêu cầu, request id, hoặc chỉ kiểm tra trạng thái user (so sánh ở 10.4.6).
- **Rationale**: Bỏ token khỏi bảng queue, loại bỏ token hết hạn hay bị thay thế trước khi gửi, có retry tự động, với chi phí một worker nhỏ. Outbox không đáng cho loại email mà người dùng tự yêu cầu lại được (ADR-008).
- **Trade-offs**: Không tự phục hồi khi process chết giữa commit đăng ký và enqueue; SMTP chấp nhận nhưng process chết trước khi trả `Ok` dẫn tới email thứ hai với token mới; reaper requeue không bị giới hạn số lần (F5).
- **Consequences**: Đường phục hồi là "gửi lại" (FR-AUTH-03, FR-AUTH-05); không cam kết email xác thực chắc chắn được gửi. Job lỗi thời (thay thế, thu hồi, retry, reaper) không phát hành token. `users` thêm 4 cột. Logic thế hệ kiểm thử ở `ForegroundBlocking` (TC-AUTH-STALE-01, 03, 05); hành vi phụ thuộc queue ở `BackgroundQueue` (TC-QUEUE-RETRY-01, TC-AUTH-STALE-02 (b), 04). Q12 quyết định có cần bảng trạng thái hay không.
- **Ghi chú v1.3**: Không đổi; được bảo toàn qua chuyển đổi (10.14, TC-AUTH-STALE-*, TC-AUTHMAIL-*).

### ADR-015: Fan-out theo lô có checkpoint, lease có fencing token

- **Context**: Fan-out của bản v1.0 lấy cursor từ `RETURNING` của `INSERT ... ON CONFLICT DO NOTHING`, nên cursor không tiến khi bản ghi đã tồn tại; lease 10 phút không được gia hạn, worker chạy lâu hơn lease có thể bị worker thứ hai chiếm, và worker cũ vẫn ghi được trạng thái.
- **Decision**: Keyset theo `user_id` với cursor lấy từ tập đã chọn; `fanout_upper_bound` là giới hạn ID cố định đọc trong transaction publish (không phải snapshot theo thứ tự commit, 10.5.1); checkpoint `fanout_cursor` commit cùng lô; mỗi lô bắt đầu bằng câu gia hạn lease có điều kiện `lease_token`; mọi câu ghi của worker có điều kiện `lease_token` (10.4.3–10.5).
- **Alternatives**: (1) Chỉ gia hạn lease định kỳ bằng task nền: worker treo vẫn gia hạn được nếu task nền còn chạy, và không chặn ghi của worker cũ. (2) Chỉ fencing token: chặn ghi của worker cũ nhưng worker chạy lâu vẫn mất lease. (3) Chỉ checkpoint: tiếp tục được nhưng hai worker có thể chạy song song. (4) Kết hợp lô ngắn + gia hạn trong transaction của lô + fencing token (chọn).
- **Rationale**: Gia hạn gắn với tiến độ thật (mỗi lô commit), nên worker treo sẽ mất lease; fencing token ngăn ghi đè; checkpoint giúp phục hồi không làm lại từ đầu. Chỉ dùng PostgreSQL, không cần lock service.
- **Trade-offs**: `outbox_events` thêm 7 cột và bỏ `locked_at`; `email_notifications` thêm 3 cột và bỏ `locked_at`; ràng buộc cấu hình giữa lease và `statement_timeout`.
- **Consequences**: Test TC-FAN-*, TC-LEASE-*; giám sát log `lease_lost` (10.10).
- **Ghi chú v1.3**: Không đổi; phạm vi người nhận chỉ đọc `users` và `notification_preferences`, không đọc bản ghi tham gia (10.5.4).
### ADR-016: Email thông báo: hạn mức trước claim, revalidate lease trước SMTP

- **Context**: v1.1 claim với lease 120 s rồi mới chờ rate limiter. Thời gian chờ hạn mức không bị chặn có thể tiêu hết lease trước khi gửi; worker khác claim lại, và fencing token chỉ chặn ghi DB, không thu hồi được email đã gửi.
- **Decision**: Thứ tự `Rate limiter → Claim → Recheck → Render → Revalidate → SMTP → Persist` (10.4.5): chờ hạn mức có giới hạn trước khi claim, hết hạn thì hoãn dòng mà không tốn lượt; lease claim ngắn (60 s) chỉ phủ recheck + render (bị chặn bởi `email_prepare_timeout`); revalidate có fencing gia hạn lease cho đúng `send_timeout + persist_margin` ngay trước SMTP và đánh dấu `send_started_at`; không bao giờ bắt đầu SMTP khi revalidate thất bại.
- **Alternatives**: Gia hạn lease định kỳ bằng task nền trong lúc chờ (worker treo vẫn được gia hạn nếu task nền còn chạy); lease dài cố định (chậm phục hồi khi crash); claim rồi chờ hạn mức có giới hạn (vẫn tiêu lease, chỉ giảm xác suất).
- **Rationale**: Thời gian chờ không còn nằm trong lease; mỗi giai đoạn có lease đều có timeout cục bộ; kiểm tra quyền sở hữu xảy ra ngay trước tác dụng phụ không thu hồi được.
- **Trade-offs**: Một permit hạn mức có thể bị bỏ phí khi claim không thành; thêm cột `send_started_at`; vẫn còn khe gửi trùng khi crash sau SMTP hoặc process bị treo giữa revalidate và SMTP (10.8).
- **Consequences**: Test TC-EMAIL-LEASE-01..04; giám sát `email_lease_lost_*`, `email_outcome_unknown_resend`, `deferred` (10.10).
- **Ghi chú v1.3**: Không đổi; email quyết định đơn trình bày (10.13.1, tùy chọn) dùng nguyên các quy tắc này.

### ADR-017: Vai trò nền tảng `user`/`admin`; Speaker là loại tham gia theo event

- **Trạng thái**: **Accepted** (quyết định của người dùng, 2026-11-14). Thay phần "vai trò" của ADR-007.
- **Context**: Hiện trạng v1.2: `users.role` có ba giá trị `user`, `speaker`, `admin`; Speaker là quyền toàn cục do Admin cấp khi duyệt đơn Speaker, và Speaker sở hữu các event của mình (ADR-007). Yêu cầu mới: Speaker chỉ có nghĩa trong một event cụ thể; không có quyền Speaker toàn cục dưới bất kỳ tên nào; một người có thể là Speaker ở event A và Attendee ở event B mà không đổi quyền tài khoản.
- **Decision**: `users.role` chỉ nhận `user` hoặc `admin` (`ck_users_role`). Attendee và Speaker là hai giá trị của `event_participations.participation_type`, gắn với một event. Không có tự động nâng quyền và không có vai trò Speaker toàn cục suy ra (derived) từ việc có đơn được duyệt. JWT không đổi (claim `pid`, `exp`, `tv`; vai trò đọc từ DB ở mỗi request, ADR-012). Chuyển đổi: ở M3, tài khoản `role = 'speaker'` đổi thành `user` kèm `token_version + 1`, sau đó thay `ck_users_role` (16.3.3).
- **Alternatives**: (1) Giữ giá trị `speaker` như một giá trị chết tới M5: giữ nhánh thừa trong `Role` và trong CHECK. (2) Bảng `roles`/`user_roles`: YAGNI như ở ADR-007. (3) Vai trò Speaker suy ra từ việc có đơn `approved`: vẫn là quyền toàn cục dưới tên khác, trái yêu cầu.
- **Rationale**: Quyền của Speaker là dữ liệu của event (bản ghi tham gia và đơn trình bày), nên đặt ở đó giữ phân quyền gần dữ liệu và loại bỏ nhu cầu đồng bộ vai trò nền tảng với trạng thái đơn. Enum `Role` còn hai giá trị đơn giản hóa policy và ma trận quyền (7.13).
- **Trade-offs**: Truy vấn "ai từng là Speaker" đi qua `event_participations` thay vì `users`. Tài khoản Speaker cũ mất vai trò toàn cục (không mất năng lực, vì năng lực nay theo event) và phải đăng nhập lại. Admin vẫn có thể nộp đơn trình bày; quy tắc không tự duyệt (`can_review_submission`) thay cho phân tách bằng vai trò.
- **Consequences**: Enum `Role` bỏ `Speaker`; policy mới ở 7.10; TC-ROLE-01 đến 05 và TC-MIG-03; mọi JWT cũ của tài khoản Speaker bị thu hồi ở M3; Q22 (Admin làm Speaker phụ trách event) hết đối tượng (18.2).

### ADR-018: Mô hình tham gia hợp nhất `event_participations` + `speaker_submissions` (phương án A)

- **Trạng thái**: **Proposed** (đề xuất của Draft v1.3, chờ review). Xây trên ADR-011.
- **Context**: Cần biểu diễn "ai tham gia event nào, theo loại nào, ở trạng thái nào" cho Attendee và Speaker, với bất biến cốt lõi: một người chỉ có một bản ghi tham gia hoạt động mỗi event, và nếu bị từ chối làm Speaker thì vẫn đăng ký tham dự được khi còn chỗ, an toàn dưới đồng thời. Đã có bảng `event_registrations` đang chứa dữ liệu (Phase 4).
- **Decision**: Phương án A: một bảng `event_participations` (`participation_type` ∈ `attendee`, `speaker`; trạng thái ghép theo loại bằng `ck_event_participations_status`) cộng bảng `speaker_submissions` (1:1 với bản ghi `speaker`, chứa nội dung chủ đề). Bất biến "một bản ghi hoạt động mỗi (event, user)" được chốt bằng unique index một phần `uq_event_participations_active ... WHERE status IN ('registered','pending','approved')`. Trạng thái của đơn trình bày là `event_participations.status`; `speaker_submissions` không có cột trạng thái. Đơn chỉ trỏ được vào bản ghi `speaker` nhờ khóa ngoại ghép `fk_speaker_submissions_participation (participation_id, participation_type)` tới `uq_event_participations_id_type`. Hiện thực bằng cách đổi tên `event_registrations` tại chỗ (ADR-023).
- **Alternatives**: Phương án B: giữ bảng đăng ký tham dự cho Attendee và thêm một bảng đơn trình bày riêng theo event, cộng một cơ chế chéo loại (trigger, bảng chặn hoặc kiểm tra ở ứng dụng). Bảng so sánh hai phương án theo tám tiêu chí nằm ở 6.5; ADR này không lặp lại bảng đó.
- **Rationale**: Chỉ phương án A chốt được bất biến cốt lõi bằng ràng buộc PostgreSQL thay vì chỉ bằng kiểm tra ứng dụng, đồng thời giữ cơ chế Attendee đã được chứng minh (khóa dòng event, counter, CHECK, ADR-011). Không lưu cùng một trạng thái ở hai bảng.
- **Trade-offs**: Cột `status` gánh hai vòng đời, an toàn nhờ CHECK ghép; `registered_at` và `cancelled_at` mang nghĩa theo loại (đăng ký, nộp đơn; hủy, rút); quy tắc "`approved`/`rejected` kéo theo `reviewed_at`" nằm ở service và được đối soát bởi 19.3, không phải CHECK chéo bảng. Mở rộng sang nhiều chủ đề mỗi Speaker mỗi event sau này cần bỏ `uq_speaker_submissions_participation` và chuyển trạng thái về từng đơn (chỉ ghi nhận, không làm ở MVP).
- **Consequences**: Mục 6.5, 6.6; thứ tự khóa 5.6; policy 7.10; TC-PART, TC-SUB, TC-REV; mọi truy vấn trên `event_participations` của mã Attendee lọc `participation_type = 'attendee'`.

### ADR-019: Chỉ Admin quản lý event

- **Trạng thái**: **Accepted** (quyết định của người dùng, 2026-11-14). Thay phần "sở hữu event" của ADR-007 và quyết định Q2 ở 18.0 của v1.2.
- **Context**: Hiện trạng v1.2: Speaker đã được duyệt tự tạo, sửa, publish và hủy event của mình, Admin quản lý được mọi event (`can_manage_event`, `ck_events_speaker_required`, `events.speaker_id`; Q2 đã xác nhận 2026-11-12). Yêu cầu mới: chỉ Admin tạo, sửa, xóa draft, publish, hủy và cấu hình event; người dùng thường đăng ký tham dự hoặc nộp đơn trình bày; Speaker đã duyệt không quản lý event.
- **Decision**: Mọi thao tác quản lý event dùng namespace `/api/v1/admin/events` với chốt chặn thô `RequireAdmin`, và service gọi lại policy `can_manage_events(role, status)` trên dòng `users` của actor đã khóa `FOR SHARE` trong cùng transaction (5.6, 7.10.1). `events.created_by` là Admin tạo. Event không cần Speaker để tạo hay publish.
- **Alternatives**: (1) Giữ chính sách sở hữu, coi Admin là chủ sở hữu duy nhất: vẫn giữ cột và các nhánh mã gắn Speaker vào event của Hiện trạng v1.2 mà không còn nghĩa. (2) Vai trò đồng tổ chức theo từng event (RBAC theo event): YAGNI. (3) Giữ đường dẫn `/events` cho ghi và kiểm tra vai trò trong handler: trộn với đọc công khai, mất chốt chặn thô ở route.
- **Rationale**: Thu hẹp chủ thể quản lý còn một vai trò nền tảng làm policy thành hàm một dòng, loại các khóa trên `users` của Speaker khỏi transaction event, và khớp yêu cầu. Namespace riêng cho phép kiểm tra phân quyền thô ở mức routing.
- **Trade-offs**: Admin là điểm nghẽn vận hành và không ủy quyền được theo event; mất tính năng "Speaker tự publish". SEC-12 (hạn mức publish theo Speaker) hết đối tượng.
- **Consequences**: Chuyển đổi (M2): gỡ các policy `can_create_event`, `can_manage_event`, `can_assign_speaker`, `is_eligible_speaker` của v1.2; Q2 chuyển thành **Superseded** (18.0); route và test theo 16.3.5, 15.7; TC-EVT, TC-AZ-01..06.

### ADR-020: Giới hạn Speaker bằng khóa dòng event + bộ đếm + CHECK

- **Trạng thái**: **Proposed** (Draft v1.3, chờ review). Mở rộng ADR-011 (không thay thế).
- **Context**: Event có thể đặt `max_speakers` tùy chọn; nhiều Admin duyệt đơn đồng thời không được vượt giới hạn; rút đơn đã duyệt phải trả lại chỗ.
- **Decision**: Duyệt: `events FOR UPDATE` → kiểm tra `approved_speaker_count < max_speakers` (nếu đặt) → `approved_speaker_count = approved_speaker_count + 1` bằng biểu thức SQL cùng lúc cập nhật bản ghi tham gia; `ck_events_approved_speaker_count_range` là lưới an toàn (`23514` thành `409 speaker_limit_reached`). Rút đơn đã duyệt giảm bộ đếm có điều kiện `WHERE approved_speaker_count > 0` (0 dòng là `Internal`). Hạ `max_speakers` dưới số đã duyệt bị từ chối (`409 speaker_limit_below_approved`). Đối soát: 19.3 và `check_registration_counters`.
- **Alternatives**: Đếm động `COUNT(*)` dưới khóa event (không có counter, không có ràng buộc DB); `UPDATE ... WHERE approved_speaker_count < max_speakers` không khóa trước; advisory lock; `SERIALIZABLE`.
- **Rationale**: Cùng cơ chế đã được chứng minh cho sức chứa Attendee (ADR-011): đúng dưới `READ COMMITTED`, thứ tự khóa đơn giản, có CHECK ở DB, cùng một kỹ thuật đối soát.
- **Trade-offs**: Duyệt và đăng ký tham dự trên cùng event tuần tự hóa trên cùng khóa dòng event (duyệt là thao tác Admin hiếm nên chấp nhận); bộ đếm là dữ liệu dẫn xuất phải giữ đồng bộ.
- **Consequences**: TC-REV-02, TC-REV-07, TC-EVT-04; trường `approved_speaker_count` và `max_speakers` ở 6.4; `CONSTRAINT_ERRORS` có hàng mới.

### ADR-021: Tệp trình bày trên object storage riêng tư, presigned PUT/GET qua `ctx.storage` của Loco

- **Trạng thái**: **Proposed** (Draft v1.3, chờ review).
- **Context**: Speaker có thể gửi tệp PDF hoặc PPTX (mặc định tối đa 25 MB) cho đơn trình bày; tệp là riêng tư (chủ đơn và Admin). Loco 1.3.1 có `Storage` với `presign_put` (chỉ ký `Content-Type`, không ký kích thước), `presign_get` (không có tùy chọn header phản hồi), `stat`, `download_stream`, `delete`, qua feature `storage_aws_s3` (OpenDAL); không có API POST policy. SPA cùng origin nên trình duyệt sẽ nói chuyện với origin của storage.
- **Decision**: Bucket S3-compatible riêng tư (MinIO ở dev; S3 hoặc tương thích ở production, không cố định tài khoản, Region hay nền tảng). PostgreSQL giữ metadata và quyền sở hữu ở `speaker_submission_files`; nhị phân ở storage. Luồng: init (tạo dòng `pending` trước, sau đó cấp URL, "dòng trước, URL sau") → trình duyệt `PUT` trực tiếp → complete (ngoài transaction: `stat` kiểm tra kích thước, `download_stream` đọc vài byte đầu kiểm tra chữ ký `%PDF-` hoặc `PK\x03\x04`; sau đó transaction đặt `active` hoặc `rejected`). Tải xuống bằng presigned GET sau khi kiểm tra quyền. `object_key` là `submission-files/<file_pid>` (UUID v4, không chứa dữ liệu người dùng). Không đưa khóa storage cho trình duyệt, không URL công khai. Dọn dẹp bằng task `submission_file_cleanup`.
- **Alternatives**: (1) POST policy với `content-length-range` ép kích thước ở storage: Loco 1.3.1 không có API, cần thêm crate S3, trái nguyên tắc dùng thứ Loco đã có. (2) Tải lên qua API (proxy): không cần CORS bucket nhưng phải mở ngoại lệ cho `client_max_body_size 1m` của nginx, `limit_payload` 1 MB và `timeout_request` 10 s của Loco và giữ thân 25 MB trong tiến trình API. (3) Lưu nhị phân trong PostgreSQL (`bytea` hoặc large object): làm phình DB và bản sao lưu. (4) Bucket công khai với URL khó đoán: không chấp nhận.
- **Rationale**: Presigned URL giữ nhị phân ngoài API và DB, dùng đúng `ctx.storage` của Loco, và cho phép kiểm tra sau tải lên bằng `stat` và vài byte đầu. Mô hình "dòng trước, URL sau" bảo đảm mọi object có thể tồn tại đều có dòng quản lý.
- **Trade-offs**: **Rủi ro tồn dư:** storage không giới hạn kích thước của một lần `PUT`; người cầm URL hợp lệ có thể tải lên vật thể lớn hơn trong thời gian URL sống. Giảm thiểu: một URL cho mỗi dòng `pending` và tối đa `max_upload_inits_per_hour` (5) lần khởi tạo mỗi đơn trong 60 phút (nên tối đa 5 URL PUT còn sống mỗi đơn), TTL 600 s, giới hạn tốc độ ở edge, kiểm tra kích thước khi complete, vật thể lệch bị `rejected` rồi dọn. Trình duyệt phải được phép gọi origin storage (CSP `connect-src` và CORS của bucket, 11.9). PDF có thể hiển thị inline trên origin storage vì Loco không đặt được `response-content-disposition` (V20); origin đó không giữ thông tin xác thực của ứng dụng. Phụ thuộc thêm cây OpenDAL (V25).
- **Consequences**: Mục 4.5, 6.7, 11.18, mục 13; M4; TC-FILE-01 đến 18; V18, V19, V20, V22, V23, V25, V26; sao lưu và khôi phục phải gồm object storage (14.7, P6-R).

### ADR-022: Hoãn quét mã độc ở MVP, ghi nhận rủi ro tồn dư

- **Trạng thái**: **Proposed** (Draft v1.3, chờ review). Bổ sung ADR-021.
- **Context**: Tệp PDF và PPTX do người dùng tải lên có thể chứa mã độc nhắm vào trình xem của Admin hoặc của chính chủ đơn. MVP không có hạ tầng quét.
- **Decision**: Không bắt buộc quét mã độc trước khi tệp `active`. Biện pháp giảm thiểu: tệp riêng tư (chủ đơn và Admin), allowlist chỉ `pdf` và `pptx` (không `ppt`, `pptm`), kiểm tra chữ ký tệp, giới hạn kích thước, không phân phối công khai, không xem trước phía server. Rủi ro tồn dư được ghi nhận rõ: Admin hoặc chủ đơn có thể tải về một PDF hoặc PPTX độc hại khai thác lỗi trình xem. Đánh giá lại ở P6-R trước go-live (Q44).
- **Alternatives**: ClamAV hoặc dịch vụ quét thêm vào đường tải lên (thêm hạ tầng và trạng thái `scanning`); chuyển đổi sang định dạng an toàn (ví dụ render PDF phía server); chặn mọi tệp cho tới khi Admin xem.
- **Rationale**: Giá trị bảo vệ ở MVP thấp hơn chi phí vận hành một dịch vụ quét; phạm vi người tiếp cận tệp nhỏ và đã xác thực; rủi ro được nói ra thay vì ẩn.
- **Trade-offs**: Rủi ro tồn dư nêu trên, bảo vệ chủ yếu nhờ trình xem được cập nhật và hướng dẫn Admin mở tệp trong môi trường cách ly.
- **Consequences**: Điểm mở rộng: thêm trạng thái `scanning` giữa `pending` và `active` mà không đổi API; ghi vào runbook và security review (P6-R); Q44.

### ADR-023: Chuyển đổi forward-only theo expand/contract; đổi tên `event_registrations` tại chỗ; đóng băng bảng v1.2

- **Trạng thái**: **Proposed** (Draft v1.3, chờ review).
- **Context**: Phase 1 đến 5 đã hiện thực mô hình v1.2 cùng dữ liệu. Chưa có triển khai production nhưng có dữ liệu trong DB phát triển và prod-like. Mục tiêu: sang mô hình v1.3 mà không phá hủy dữ liệu đã lưu và không sửa migration đã áp dụng.
- **Decision**: (1) Migration chỉ tiến theo năm phase M1 đến M5 (16.3, 16.4); `down` chỉ cho dev. (2) Mở rộng trước, thu hẹp sau, mỗi phase có kiểm chứng. (3) Đổi tên `event_registrations` thành `event_participations` tại chỗ, thêm `participation_type` (mặc định `attendee` chỉ để điền rồi bỏ mặc định), đổi tên constraint và index, thay `uq_event_registrations_event_user` bằng unique một phần: mọi `id`, `pid`, trạng thái, thời gian và `registered_count` giữ nguyên. (4) `speaker_applications` và `speaker_profiles` bị đóng băng chỉ đọc từ M3, xuất ra, giữ tới M5, và chỉ xóa khi Product duyệt (Q39). (5) `events.speaker_id` được backfill thành bản ghi Speaker đã duyệt cho event không phải `draft` (M2), đóng băng, rồi xóa ở M5 sau khi truy vấn kiểm chứng rỗng.
- **Alternatives**: Bảng mới + backfill + đọc kép + xóa bảng cũ (nhiều bước hơn, nguy cơ lệch dữ liệu, không có lợi ích khi chưa có triển khai); viết lại migration đã áp dụng (vi phạm chỉ tiến); giữ hai mô hình bằng feature flag (độ phức tạp, lộ chức năng dở dang).
- **Rationale**: Đổi tên tại chỗ giữ định danh và dữ liệu nên không cần sao chép và đối chiếu; giữ nguồn cũ tới khi kiểm chứng xong nên không có bước nào phá hủy thông tin không dựng lại được.
- **Trade-offs**: M1, M2, M3 và M5 yêu cầu dừng API và worker khi migrate (M2 và M3 chỉ trong thời gian ngắn của bước dữ liệu); sau M1 không quay lại binary v1.2 mà không phục hồi bản sao lưu; hai bảng v1.2 chiếm chỗ tới khi có quyết định Q39.
- **Consequences**: Mục 16.3, 16.4; họ TC-MIG; cập nhật `deploy/postgres/harden.sql` và các truy vấn vận hành ở M1; thứ tự `App::truncate`; mọi truy vấn của mã M1 lọc `participation_type = 'attendee'`.

### ADR-024: Vite SPA cùng origin, phục vụ bởi static middleware của Loco

- **Trạng thái**: **Accepted** (quyết định của người dùng, 2026-11-14). Thay mặc định của Q26 ("khác subdomain, CORS") ở v1.2.
- **Context**: Bản v1.2 giả định frontend React/Next.js được host riêng ở origin khác, nên có `FRONTEND_ORIGIN`, CORS của API và nhắc tới Next.js; các giả định này **đã bỏ**. HANDOFF đã chốt Vite SPA phục vụ bởi static middleware của Loco, cùng origin. Hiện chưa có mã frontend nào.
- **Decision**: Vite + React SPA được build vào cùng Docker image và phục vụ bởi middleware `static` của Loco trên cùng origin với `/api/v1`. Route phía client rơi về `index.html`; `/api/*` và các route health không bao giờ bị fallback nuốt (V21). Ở dev, máy chủ Vite proxy `/api` tới `localhost:5150` nên dev cũng cùng origin. API không cần và không bật CORS; `FRONTEND_ORIGIN` và `server.middlewares.cors` bị bỏ; `FRONTEND_URL` giữ cho link trong email và bằng origin công khai của ứng dụng. Không có Next.js, không host frontend riêng, không SPA trên origin khác. Lưu JWT giữ như 11.2 (`sessionStorage` + CSP nghiêm ngặt). Kiểu giao diện lấy từ `docs/UI_DESIGN/`.
- **Alternatives**: Next.js hoặc máy chủ frontend riêng (bị loại bởi người dùng); SPA trên subdomain hoặc CDN khác origin với CORS (bề mặt CORS, đã là mặc định cũ của Q26, nay bỏ); nginx phục vụ tệp tĩnh trực tiếp (khả thi nhưng tách khỏi middleware của Loco; quyết định của người dùng là middleware của Loco).
- **Rationale**: Cùng origin loại bỏ CORS và bề mặt cấu hình sai, giữ nguyên mô hình xác thực Bearer và triển khai một image. Tệp trình bày nằm ở origin khác nên phần CORS còn lại là CORS của bucket, không phải của API.
- **Trade-offs**: Tài sản tĩnh đi qua tiến trình Rust (nginx vẫn có thể cache); không có SSR hay tối ưu SEO; CSP phải cho phép origin storage (`connect-src 'self' <STORAGE_PUBLIC_ORIGIN>`); cần xác minh fallback của `static` middleware (V21).
- **Consequences**: Mục 11.9, mục 13, mục 14, 8.11; Dockerfile build SPA (P6-R); Q26 chuyển thành đã quyết (18.2); frontend nằm ngoài các phase M (16.6).

---

## 18. Assumptions & Open Questions

### 18.0. Quyết định đã xác nhận

**Quyết định của v1.3 (người dùng, 2026-11-14).** Các quyết định sau áp dụng cho Draft v1.3 và thắng mọi văn bản cũ mâu thuẫn:

| ID | Quyết định | Tác động |
|---|---|---|
| (mới) | Chỉ Admin tạo, sửa, xóa draft, publish, hủy và cấu hình event. Người dùng thường đăng ký tham dự (Attendee) hoặc nộp đơn trình bày (Speaker) cho từng event; Speaker là loại tham gia theo event, không phải vai trò nền tảng | **Thay quyết định Q2 của v1.2** (bảng dưới); ADR-017, ADR-018, ADR-019; A2 bị thay thế |
| Q26 | Frontend là Vite + React SPA, build vào cùng Docker image, phục vụ bởi `static` middleware của Loco, **cùng origin** với `/api/v1`; API không bật CORS. Phương án Next.js hoặc host frontend riêng của v1.2 đã bỏ | Thay mặc định cũ của Q26 ("khác subdomain, CORS"); ADR-024; 11.9, mục 13 |
| (mới) | Phase 6 tạm dừng cho tới khi chuyển đổi miền nghiệp vụ được hiện thực; không hoàn tất Phase 6 trên mô hình Speaker cũ; không sửa hay merge `wip/phase6-ws-a-review-fixes` | 16.2, 16.5 |
| (mới) | Toàn bộ tài liệu giữ bằng tiếng Việt, giữ nguyên tên Rust, Loco, API, PostgreSQL, SeaORM, trường DB và định danh mã | — |
| (mới) | Phase 1 đến 5 là đã hiện thực, không phải kế hoạch xây mới; tài liệu phân biệt Hiện trạng v1.2, Đích v1.3 và Chuyển đổi; lộ trình theo hướng chuyển đổi từng bước | 0.10, 16 |

**Quyết định của v1.2 (người dùng, 2026-11-12), nay được cập nhật.** Các giả định tương ứng ở 18.1 chuyển từ "chưa xác nhận" sang "đã xác nhận".

| ID | Quyết định | Giả định liên quan | Trạng thái ở v1.3 |
|---|---|---|---|
| Q2 | Speaker đã được duyệt tự tạo và tự publish event của mình, không cần Admin duyệt thêm | A2 | **Superseded** (bị thay thế bởi ADR-019 và quyết định 2026-11-14 ở trên). Giữ lại làm lịch sử của Hiện trạng v1.2. Không còn Speaker nào tạo hay publish event |
| Q27 | Đồng ý nhận email thông báo là opt-in tường minh: checkbox **không được chọn sẵn** khi đăng ký, và trang cài đặt thông báo | A4 | Giữ nguyên |
| Q28, Q29 | Giữ fan-out theo giới hạn ID (`fanout_upper_bound`) với kiểm tra điều kiện động; không yêu cầu snapshot chính xác theo thời điểm commit | A16 | Giữ nguyên (10.5.1) |
| Q3 | JWT Bearer 24 giờ, không có refresh token trong MVP | ADR-012 | Giữ nguyên |
| Q6, Q12, Q14, Q22 | Giữ phương án mặc định ở 18.2 | A9 | Q6, Q14, Q22 được sửa hoặc hết hiệu lực ở v1.3 (18.2.1); Q12 giữ |

**Đã quyết sau v1.2.** Q8 (nền tảng hạ tầng) đã quyết theo `.agents/HANDOFF.md` §2.7: máy ảo trung lập về nền tảng, một Docker image và một docker-compose production (nginx, api, worker kèm scheduler, migrate, Postgres); toàn bộ cấu hình ở repo, kiểm chứng cục bộ. Phần "ngân sách Multi-AZ" của câu hỏi gốc không còn áp dụng cho mô hình này và không được quyết thêm ở đây. Q26 đã quyết như bảng trên.

**Chưa quyết định.** Region và quota Amazon SES (Q16, vẫn mở, là việc của người vận hành); các quyết định sản phẩm mới Q31 đến Q46 ở 18.2.2 (mỗi quyết định có mặc định đề xuất, không được coi là đã xác nhận). Phát triển và kiểm thử dùng giả định tải tạm thời A15 (Q1).

### 18.1. Giả định đã dùng trong thiết kế

Các giả định dưới đây là phương án mặc định để thiết kế tiến hành được. Chúng **chưa** được Product xác nhận (trừ khi ghi "đã xác nhận") và không phải yêu cầu chính thức; cột cuối mô tả hệ quả nếu quyết định thay đổi. A2, A9, A10, A12 được sửa ở v1.3; A17 đến A22 là giả định mới.

| ID | Giả định | Ảnh hưởng nếu sai |
|---|---|---|
| A1 | Đăng nhập yêu cầu email đã xác minh | Sửa `identity::login`, thêm kiểm tra `email_verified_at` ở các thao tác cần |
| A2 | **Hiện trạng v1.2 (Superseded):** mỗi event có một speaker phụ trách; speaker tự publish, không cần Admin duyệt (đã xác nhận 2026-11-12, Q2). **Đích v1.3:** event không cần Speaker; chỉ Admin quản lý và publish event; nhiều Speaker đã duyệt cho một event (đã xác nhận 2026-11-14, ADR-019) | Nếu Product muốn event có người phụ trách không phải Admin: cần vai trò đồng tổ chức theo event, thay đổi ADR-019 và policy |
| A3 | Event chỉ publish một lần, không unpublish | Nếu cho unpublish: `dedupe_key` của outbox phải kèm lần publish |
| A4 | Yêu cầu gốc bắt buộc chỉ gửi cho người đã đồng ý. Thiết kế: preference `event_published` opt-in, mặc định tắt, bật bằng checkbox khi đăng ký hoặc trang cài đặt (**đã xác nhận** 2026-11-12: checkbox không chọn sẵn khi đăng ký + trang cài đặt, Q27) | Nếu mặc định bật hoặc coi mọi tài khoản đủ điều kiện là đã đồng ý: chỉ đổi giá trị mặc định khi tạo user và dữ liệu migration; thuật toán fan-out không đổi. Cần cơ sở pháp lý cho việc gửi |
| A5 | Hủy đăng ký tham dự được tới `cancellation_deadline`, mặc định `starts_at` | Thêm cấu hình mặc định (ví dụ 24 giờ trước) |
| A6 | Admin chỉ được tạo qua CLI (task `create_admin`) | Thêm API cấp quyền và audit |
| A7 | Đăng ký tham dự lại sau khi hủy được phép nếu còn chỗ và còn hạn; dùng lại bản ghi `attendee` đã hủy gần nhất (6.5) | Thêm cờ chặn |
| A8 | Hủy event không đổi trạng thái bản ghi tham gia (đăng ký, đơn trình bày); không gửi email hủy trong MVP; tệp của event bị hủy theo retention (Q43) | Người tham dự không được báo tự động; Admin tự liên hệ. Nếu cần đổi trạng thái hàng loạt: thêm xử lý khi hủy event |
| A9 | **Sửa ở v1.3:** danh sách người tham dự (kèm email) chỉ Admin xem (API-36); Speaker đã duyệt không xem được danh sách, chỉ thấy số lượng công khai nếu có. (v1.2: Speaker phụ trách thấy tên, không thấy email) | Nếu Speaker cần xem tên người tham dự: thêm policy riêng và cân nhắc quyền riêng tư (Q6) |
| A10 | **Sửa ở v1.3:** đơn trình bày bị từ chối hoặc đã rút có thể nộp đơn mới cho cùng event ngay khi cửa sổ nộp còn mở, không cooldown (v1.2: đơn Speaker toàn cục bị từ chối nộp lại ngay) | Thêm cooldown hoặc giới hạn số lần nộp mỗi event (Q7) |
| A11 | Không có đổi email, xóa tài khoản trong MVP | Q4, Q18 |
| A12 | Mọi user `active` đã xác minh, kể cả Admin, có thể đăng ký tham dự và nộp đơn trình bày cho mọi event còn mở. Admin không tự duyệt đơn của mình (Q41) | Thêm quy tắc loại trừ |
| A13 | `description` của event, `topic_description` và `speaker_bio` của đơn là plain text/Markdown, frontend render an toàn | Nếu cần HTML: thêm sanitize phía server |
| A14 | Email viết bằng tiếng Việt, một ngôn ngữ | Q25 |
| A15 | Tải MVP vừa phải: hàng chục nghìn user, sức chứa event tới hàng nghìn | Q1; ảnh hưởng load test, pool, fan-out |
| A16 | Phạm vi duyệt của một lần publish là giới hạn ID `id <= fanout_upper_bound` (`max(users.id)` mà transaction publish nhìn thấy), không phải tập user đã commit trước publish; điều kiện nhận đánh giá khi fan-out xét tới user, kiểm tra lại trước khi gửi (**đã xác nhận** 2026-11-12, Q28, Q29) | Nếu Product cần snapshot chính xác theo thời điểm publish: chuyển sang phương án B ở 10.5.1 (chọn người nhận trong transaction publish), chấp nhận publish chậm và khóa event lâu hơn với N lớn. Nếu muốn gồm cả user mới đăng ký trong lúc fan-out: bỏ `fanout_upper_bound`, mất điểm kết thúc cố định |
| A17 | Mỗi user có tối đa một bản ghi tham gia hoạt động (`registered`, `pending`, `approved`) cho mỗi event, bất kể loại (Q32) | Đổi `uq_event_participations_active` thành `(event_id, user_id, participation_type)`; viết lại TC-PART-02 |
| A18 | Mỗi user có tối đa một đơn trình bày hoạt động cho mỗi event (Q33) | Bỏ `uq_speaker_submissions_participation`, thêm trạng thái theo từng đơn (ADR-018) |
| A19 | Tệp trình bày là tùy chọn khi nộp đơn, có thể tải lên hoặc thay tới `speaker_materials_closes_at` (mặc định `starts_at`); PDF hoặc PPTX, tối đa 25 MB mặc định, riêng tư (Q34, Q37) | Nếu bắt buộc khi nộp đơn: cần khái niệm đơn nháp hoặc tải lên trước, thêm trạng thái (tránh nếu có thể) |
| A20 | Speaker `pending` và `approved` không tiêu thụ sức chứa Attendee (Q35); `max_speakers` là giới hạn riêng, tùy chọn | Nếu Speaker chiếm chỗ: duyệt phải kiểm tra `capacity`, đổi 6.11 |
| A21 | Chưa có triển khai production và chưa có frontend; mỗi phase M1 đến M5 là một release nội bộ, được phép dừng API và worker ở M1, M2, M3 và M5 | Nếu đã có người dùng thật: cần kế hoạch không downtime cho M1 và M5 (đổi tên bảng và xóa cột không tương thích ngược), và cho M2, M3 thì cần tắt các route ghi v1.2 liên quan bằng cấu hình trước khi chạy bước dữ liệu |
| A22 | Object storage là dịch vụ S3-compatible do người vận hành chọn (MinIO ở dev); không cố định nhà cung cấp, tài khoản hay Region | Nếu nhà cung cấp không hỗ trợ presigned PUT với `Content-Type` được ký: đổi cơ chế tải lên (ADR-021) |

### 18.2. Câu hỏi mở

#### 18.2.1. Câu hỏi của v1.0 đến v1.2 (đã cập nhật cho v1.3)

Cột "Mặc định tạm thời" ghi trạng thái ở v1.3. **Superseded** nghĩa là quyết định cũ bị thay thế nhưng được giữ làm lịch sử; **Hết hiệu lực** nghĩa là câu hỏi không còn đối tượng.

| ID | Câu hỏi | Người quyết định | Mặc định tạm thời |
|---|---|---|---|
| Q1 | Tải dự kiến: số user, số event/tháng, số người tranh suất trên một event "hot", số người nhận mỗi lần publish? | Product | A15 |
| Q2 | Event của speaker có cần Admin duyệt trước khi publish? | Product | **Superseded** bởi ADR-019 (2026-11-14): chỉ Admin quản lý và publish event; không còn event của Speaker. Quyết định v1.2 ("không cần duyệt", A2) giữ làm lịch sử (18.0) |
| Q3 | Thời hạn phiên chấp nhận được? Có cần refresh token hoặc cookie `HttpOnly`? | Product, Security | **Đã xác nhận**: 24 giờ, Bearer, không refresh token (18.0) |
| Q4 | Yêu cầu xóa/ẩn danh tài khoản và thời gian lưu dữ liệu cá nhân? | Legal | Chưa hỗ trợ. Dữ liệu mới của v1.3 cần đưa vào đánh giá: nội dung đơn trình bày, `notes_to_admin`, `review_note` và tệp trình bày (Q43) |
| Q5 | Chính sách hạn hủy đăng ký tham dự mặc định toàn hệ thống? | Product | Tới `starts_at` |
| Q6 | **Sửa ở v1.3:** Ai được xem email người tham dự? (v1.2: Speaker có được xem?) | Product, Legal | Chỉ Admin (A9, API-36). Speaker đã duyệt không xem danh sách |
| Q7 | **Sửa ở v1.3:** Có cooldown khi nộp lại đơn trình bày cho cùng event sau khi bị từ chối hoặc rút? (v1.2: nộp lại đơn Speaker toàn cục) | Product | Không (A10) |
| Q8 | Nền tảng hạ tầng (VM, ECS, Fly, ...), ngân sách cho Multi-AZ database? | Ops | **Đã quyết** (HANDOFF §2.7; xác nhận lại ở P6-R, 2026-11-15): máy ảo trung lập, một Docker image multi-stage (`Dockerfile`) và `deploy/docker-compose.prod.yml` (18.0). Không còn là câu hỏi mở |
| Q9 | Có cần `Idempotency-Key` tổng quát cho client mobile/mạng kém? | Engineering | Không |
| Q10 | Ngưỡng chuyển tìm kiếm sang `pg_trgm`/full-text và pagination sang keyset? | Engineering | Khi đo được truy vấn chậm |
| Q11 | Thời gian lưu `email_notifications` (chứa email người nhận)? | Legal | 180 ngày |
| Q12 | Có cần theo dõi trạng thái gửi email xác minh/reset như email thông báo? | Product | Không, dùng log và `jobs dump` |
| Q13 | Quy trình xử lý outbox `failed` (UI admin hay runbook)? | Engineering | Runbook + SQL |
| Q14 | **Sửa ở v1.3:** Email xác nhận đăng ký tham dự (sau MVP) có cần opt-in? (Phần "Speaker phụ trách và người tạo event có nhận thông báo event của chính mình" hết đối tượng: không còn Speaker phụ trách; Admin và mọi người dùng nhận như nhau, 10.5.4) | Product | Email giao dịch không cần opt-in (10.13) |
| Q15 | Có bắt buộc header `List-Unsubscribe` (yêu cầu bulk sender)? Nếu có, cần gửi qua `lettre` trực tiếp | Product, Ops | Link trong nội dung |
| Q16 | Region SES, quota gửi, xử lý bounce/complaint qua SNS? | Ops | **Vẫn mở.** Account-level suppression list |
| Q17 | Có cần CAPTCHA cho đăng ký/đăng nhập? | Security | Không trong MVP |
| Q18 | Luồng đổi email (xác minh email mới)? | Product | Ngoài MVP |
| Q19 | Sửa thời gian/địa điểm event đã publish có phải báo người đã đăng ký? | Product | Không trong MVP (điểm mở rộng 10.13) |
| Q20 | Có cần waitlist khi đầy? | Product | Không |
| Q21 | Có chấp nhận thêm crate `chrono-tz` để kiểm tra và định dạng timezone IANA? | Engineering | Có (cần cho hiển thị giờ địa phương trong email) |
| Q22 | **Hết hiệu lực ở v1.3** (v1.2: Admin có được làm speaker phụ trách event?). Thay bằng Q41 (Admin có được nộp đơn trình bày) | Product | Hết hiệu lực: không còn "Speaker phụ trách event" |
| Q23 | Giới hạn độ dài event, khoảng tạo trước tối đa? | Product | Không giới hạn ngoài `ends_at > starts_at` |
| Q24 | **Sửa ở v1.3:** Có cần optimistic locking khi hai Admin cùng sửa event? (v1.2: Admin và Speaker cùng sửa) | Engineering | Không; ghi sau thắng, chỉ ghi trường đã gửi |
| Q25 | Ngôn ngữ email và UI (vi/en)? | Product | Tiếng Việt |
| Q26 | Frontend và API cùng origin (qua proxy) hay khác subdomain? | Engineering, Ops | **Đã quyết** (2026-11-14; đã hiện thực 2026-11-15): cùng origin, Vite SPA phục vụ bởi `static` middleware của Loco, API không CORS (ADR-024). Mặc định cũ "khác subdomain, CORS" **đã bỏ** |
| Q27 | Đồng ý nhận email thông báo event được thu thập thế nào: checkbox khi đăng ký (mặc định bỏ chọn), trang cài đặt, hay coi mọi tài khoản đã xác minh là đồng ý? | Product, Legal | **Đã xác nhận**: opt-in tường minh, checkbox không chọn sẵn + trang cài đặt (A4, 18.0) |
| Q28 | User bật nhận email **sau** khi event được publish có nhận thông báo của event đó không? User đăng ký tài khoản sau khi publish thì sao? | Product | Nhận nếu bật trước khi fan-out xét tới mình; user có `id > fanout_upper_bound` không nhận (A16) |
| Q29 | Có yêu cầu nghiệp vụ (pháp lý, hợp đồng) bắt buộc tập người nhận phải đúng bằng snapshot tại thời điểm publish không? | Product, Legal | Không; dùng phương án A (giới hạn ID, đánh giá động) ở 10.5.1 |
| Q30 | **Hết hiệu lực ở v1.3** (v1.2: lý do thu hồi quyền Speaker của `revoke-speaker` có cần lưu không?). Endpoint `revoke-speaker` bị gỡ ở M3 | Product | Hết hiệu lực. Ở v1.2 chỉ kiểm tra 1–1000 ký tự và log `speaker_revoked` với pid và `reason_len` (0.5) |

#### 18.2.2. Quyết định sản phẩm mới của v1.3 (Q31 đến Q46)

Các mặc định đề xuất dưới đây đã được áp dụng làm đặc tả hiện thực trong M1–M5 và kiểm chứng trên `main` (2026-11-15); phương án thay thế và hệ quả khi đổi sau MVP được giữ lại để đối chiếu (`Q39` kiểm soát thời điểm `DROP` vật lý hai bảng v1.2 đóng băng sau M5; `Q44` được xác nhận lại ở P6-R).

| ID | Câu hỏi | Người quyết định | Mặc định áp dụng (đã hiện thực ở v1.3, 2026-11-15) | Phương án thay thế | Hệ quả khi đổi |
|---|---|---|---|---|---|
| Q31 | Duyệt Speaker có bắt buộc không? | Product | **Có**: mọi đơn `pending` chờ Admin duyệt | Tự động duyệt (có thể theo từng event) | Bỏ trạng thái chờ ở luồng chính; `max_speakers` kiểm tra ngay khi nộp; cần cách Admin gỡ Speaker (Q42); chương trình công khai lộ nội dung chưa kiểm duyệt |
| Q32 | Một user có thể vừa là Speaker vừa là Attendee của cùng event không? | Product | **Không**: một loại tham gia hoạt động mỗi người mỗi event | Cho phép cả hai | `uq_event_participations_active` đổi thành `(event_id, user_id, participation_type)`; Speaker có thể chiếm chỗ Attendee (Q35); viết lại TC-PART |
| Q33 | Mỗi Speaker có thể có nhiều chủ đề trong một event không? | Product | **Không**: một đơn hoạt động mỗi người mỗi event | Nhiều chủ đề | Bỏ `uq_speaker_submissions_participation`; thêm trạng thái theo từng đơn; trạng thái bản ghi tham gia thành giá trị tổng hợp; chương trình liệt kê theo chủ đề (ADR-018) |
| Q34 | Có bắt buộc tệp trình bày ngay lúc nộp đơn không? | Product | **Không**: tùy chọn; tải lên hoặc thay tới `speaker_materials_closes_at` | Bắt buộc khi nộp; hoặc bắt buộc trước khi duyệt | Cần thứ tự tải lên trước khi có đơn hoặc trạng thái nháp (tránh thêm trạng thái); đổi validation API-21 và luồng 9.6 |
| Q35 | Speaker đã duyệt có tính vào sức chứa Attendee không? | Product | **Không** | Có | Duyệt phải kiểm tra `capacity`; `registered_count` đổi nghĩa; sửa 6.11 và ADR-020 |
| Q36 | Duyệt hoặc từ chối đơn có kích hoạt email giao dịch không? | Product | Lõi MVP: chỉ hiện trạng thái và `review_note` trong "Đơn của tôi", không email. **Đề xuất** bổ sung email giao dịch cho người nộp đơn như một thay đổi riêng sau M3 (10.13.1), không gắn với preference quảng bá, không có email khi nộp đơn | Không bao giờ có email; hoặc có email ngay trong lõi M3; hoặc tổng hợp theo ngày | Thêm outbox `speaker_submission.reviewed`, loại email `speaker_submission_reviewed`, mở rộng hai CHECK, template mới; TC-NOTI-05..08; không động tới cơ chế tin cậy |
| Q37 | Tệp đã duyệt có được tải công khai không? | Product, Security | **Không**: riêng tư (chủ đơn và Admin) | Công khai cho tệp của Speaker đã duyệt | Cần chính sách tải công khai, kiểm duyệt nội dung, quét mã độc bắt buộc (xem lại ADR-022), có thể CDN; đổi 11.18 |
| Q38 | Admin có mở lại đơn đã bị từ chối không? | Product | **Không**; người nộp có thể nộp đơn mới nếu cửa sổ còn mở | Admin mở lại (`rejected` về `pending`) | Thêm chuyển trạng thái, endpoint và ghi vết; đổi bảng trạng thái ở 2.3 |
| Q39 | Số phận dữ liệu `speaker_applications` và `speaker_profiles` của v1.2? | Product, Legal | **Đóng băng, xuất ra, giữ qua cổng M5; chỉ xóa khi được duyệt rõ ràng** (hiện `harden.sql` đã thu hồi `INSERT, UPDATE, DELETE` của `app_runtime`) | Xóa ở M5 ngay sau khi xuất; hoặc giữ vĩnh viễn làm lưu trữ chỉ đọc | Quyết định có xóa vật lý hai bảng hay không (16.3.3); liên quan Q4 (dữ liệu cá nhân) |
| Q40 | Có backfill `events.speaker_id` thành Speaker đã duyệt không? | Product | **Có** cho event không phải `draft` (đã chạy ở M2 `m20261302_000001_backfill_speakers`); draft chỉ báo cáo. Trước khi `DROP` vật lý `events.speaker_id` phải có bản xuất `(id, pid, status, speaker_id)` kèm số dòng/checksum và quyết định Product (16.3.3, 16.4 M5) | Không backfill rồi xóa cột (mất thông tin diễn giả); hoặc backfill cả draft | Phương án thay thế đổi migration M2 và truy vấn kiểm chứng M5 (16.3.3, 16.3.4); backfill cả draft phá quy tắc "chỉ event không phải draft có bản ghi tham gia" |
| Q41 | Admin có được nộp đơn trình bày không, và ai duyệt? | Product | **Được nộp; không tự duyệt đơn của mình** (`403`); Admin khác duyệt | Admin không được nộp; hoặc tự động duyệt | Đổi `can_review_submission` và TC-REV-04, TC-SUB-08 |
| Q42 | Admin có gỡ Speaker đã được duyệt không? | Product | **Không có ở MVP**; Speaker tự rút đơn | Endpoint `revoke-approval` chuyển `approved` về `rejected` kèm ghi chú | Thêm endpoint và chuyển trạng thái; giảm `approved_speaker_count`; test mới |
| Q43 | Thời hạn giữ tệp? | Product, Legal | **30 ngày** sau khi đơn bị từ chối hoặc rút, hoặc event bị hủy; giữ tệp của đơn đã duyệt ở event hoàn thành | Xóa ngay; hoặc giữ đến N tháng sau event hoàn thành; hoặc giữ vĩnh viễn | Đổi `ended_file_retention_days` và `submission_file_cleanup` (10.1, mục 13); liên quan Q4 |
| Q44 | Có bắt buộc quét mã độc trước khi tệp được dùng, trước go-live? | Security | **Đã xác nhận ở P6-R (2026-11-15): Hoãn ở MVP, ghi nhận rủi ro tồn dư (ADR-022)** trong `docs/security-review.md` (giảm nhẹ bằng allowlist PDF/PPTX, magic bytes, bucket riêng tư, isolated `STORAGE_PUBLIC_ORIGIN`, TTL ngắn, chỉ chủ đơn & Admin tải) | Quét bắt buộc (ví dụ ClamAV) với trạng thái `scanning` giữa `pending` và `active` | Thêm hạ tầng quét, trạng thái, độ trễ trước khi `active`; cập nhật 4.5, 11.18, TC-FILE |
| Q45 | Speaker đã duyệt mà sau đó bị khóa tài khoản có còn xuất hiện trong chương trình công khai không? | Product | **Còn** (mặc định MVP, như thiết kế hiện tại): khóa tài khoản không đổi bản ghi tham gia (FR-ADM-02), Admin không gỡ được Speaker đã duyệt (Q42) | (b) API-16 chỉ liệt kê mục có `users.status = 'active'` (không thêm trạng thái); (c) dùng phương án `revoke-approval` của Q42 | (b) đổi truy vấn chương trình 6.6 và `is_public_program_entry` (thêm trạng thái tài khoản), thêm TC-PRG; (c) như Q42 |
| Q46 | Giữ metadata `speaker_submission_files` (kể cả `original_filename`) bao lâu sau khi object đã bị xóa? | Product, Legal | **Giữ dòng** (chỉ object bị xóa; `object_deleted_at` ghi vết), như 6.12 | Thêm quy tắc xóa dòng đã `object_deleted_at` quá N ngày vào `purge_history`; hoặc xóa `original_filename` khi dọn object | Sửa 6.12, 10.1 và TC-FILE-09; liên quan Q4 và Q43 |

### 18.3. Điểm cần xác minh kỹ thuật ([Verify])

V1 đến V17 là các điểm của v1.2 (bao gồm V7 và V11 đã cập nhật từ Phase 6). V18 đến V26 là các điểm mới của v1.3, **đều đã được xác minh trên `main` (2026-11-15)** cùng kết quả triển khai tương ứng:

| ID | Nội dung | Mục | Thời điểm | Trạng thái |
|---|---|---|---|---|
| V1 | Retry tự động của Postgres queue chạy đúng như mã nguồn `v1.3.1` (đã đọc `handle_failure`, `retry_job`; tài liệu CLI mâu thuẫn). Chỉ `AuthEmailWorker` phụ thuộc | 0.3, 10.4.6 | Phase 1, TC-QUEUE-RETRY-01 | **Đã xác minh (Phase 1)**: 4 lần chạy, backoff 1/2/4 s đo được; 0.4 |
| V2 | Wizard `loco new` với đủ cờ vẫn cho chọn template "Rest API"; `Cargo.toml` dùng `loco-rs` 1.3 | 16.1 (Phase 1) | Phase 1 | **Đã xác minh (Phase 1)**: đủ 3 cờ bỏ qua wizard; Cargo `"1.3"` → ghim `=1.3.1`; 0.4 |
| V3 | `updated_at` có được Loco/SeaORM tự cập nhật | 6.1 | Phase 1 | **Đã xác minh (Phase 1)**: không tự cập nhật, app đặt trong `before_save`; 6.1, 0.4 |
| V4 | `OnConflict` của SeaORM 2.0 biểu diễn được `DO UPDATE ... WHERE` | 6.11 | Phase 4 | **Đã xác minh (Phase 4)**: `OnConflict::action_and_where`, có unit test so khớp SQL; 0.7. **Đích v1.3:** quy tắc kích hoạt lại thay cho `ON CONFLICT` ở M1 (6.5) |
| V5 | Autoescape Tera với file `html.t` trong mailer | 10.6 | Phase 5 | **Đã xác minh sớm (Phase 1)**: `html.t` không autoescape, dùng `escape_html`; 10.6, 0.4 |
| V6 | Phân loại lỗi `lettre` 0.11 (`is_transient`, `is_permanent`) và variant lỗi Loco tương ứng | 10.8 | Phase 5 | **Đã xác minh sớm (Phase 1)**: predicates có sẵn; Loco tự log lỗi gửi; 0.4 |
| V7 | Quyền DB tối thiểu cho role kết nối queue | 11.15 | Phase 6 | **Đã xác minh (Phase 6 WS-A, `f27fefc`, duyệt ở `a2d2e07`; giữ qua P6-R)**: Loco 1.3.1 chạy `CREATE INDEX IF NOT EXISTS` mỗi lần boot nên `app_queue` cần `CREATE` trên schema riêng `loco_queue`; `app_runtime` không đọc được bảng queue; `deploy/postgres/harden.sql` cập nhật cho bảng v1.3 |
| V8 | `get_env` trong list YAML, cú pháp scheduler `run every 1 minute` | 13.4 | Phase 1/5 | **Đã xác minh (Phase 1, 3, 5)**: `get_env` trong list YAML; cú pháp tiếng Anh và cron 7 trường được chấp nhận; đã quan sát `outbox_sweep` chạy theo lịch với `start --all`; 0.4, 0.6, 0.8. Dùng lại cho lịch `submission_file_cleanup` (10.1) |
| V9 | Preset `secure_headers` không cản CORS | 11.7 | Phase 1 | **Đã xác minh (Phase 1)**: CORS + secure headers cùng hoạt động; 0.4. **Đích v1.3:** API không bật CORS (ADR-024), nên điểm này chỉ còn là lịch sử |
| V10 | Thay `mailer` trong `AppContext` cho test fake SMTP | 15.5 | Phase 5 | **Đã xác minh sớm (Phase 1)**: `into_builder().mailer(..)`; 0.4 |
| V11 | Tham số Argon2 mặc định và thời gian băm trên phần cứng production | 7.6 | Phase 6 | **Đã xác minh (Phase 6 WS-C)**: `$argon2id$v=19$m=19456,t=2,p=1`, trung vị 51,34 ms ở bản release (n = 10, min 45,44, max 55,68); quyết định giữ mặc định của Loco, giới hạn đồng thời bằng `argon2_semaphore()` (`src/services/identity.rs`) |
| V12 | Các đường rejection JSON của Loco còn lọt khỏi `ValidJson` | 8.1 | Phase 1 | **Đã xác minh (Phase 1), có sai khác**: 404/405/408 ngoài `ErrorDetail`; 8.1, 0.4; trong v1.3 `/api` và `/api/{*rest}` trả JSON `404 not_found` qua `api_fallback_routes()` (V21) |
| V13 | `Queue::enqueue_unique` gọi qua `ctx.queue_provider` với `AuthEmailWorker::class_name()` được worker đã đăng ký nhận (tên class khớp), và `perform_later_unique` dùng priority 0 như mã nguồn | 10.1 | Phase 1 | **Đã xác minh (Phase 1)**: priority 100 chỉ qua `Queue::enqueue_unique`; 0.4 |
| V14 | `make_interval(secs => ...)` với tham số `double precision`, `power()` và `ANY($ids)` bind đúng kiểu qua `Statement::from_sql_and_values` của SeaORM | 10.4.4, 10.5.2 | Phase 5 | **Đã xác minh (Phase 5)**: cần ép kiểu `$n::double precision`; 0.8 |
| V15 | Data-modifying CTE (`WITH batch AS (...), ins AS (INSERT ...) SELECT ...`) chạy được qua SeaORM `query_one` và trả đúng `array_agg` | 10.5.2 | Phase 5 | **Đã xác minh (Phase 5)**: qua `query_one_raw`; 0.8 |
| V16 | Retry/reaper của Loco đưa job về `queued` qua `requeue_unless_twin`, chỉ huỷ job khi có job `queued` cùng `unique_key` (đã đọc `pg.rs`); với key chứa thế hệ, job của hai thế hệ không gộp và không huỷ lẫn nhau | 10.4.6 | Phase 1, TC-AUTH-STALE-02 (b), TC-AUTH-STALE-04 | **Đã xác minh (Phase 1)**: chỉ huỷ khi trùng `unique_key`; 0.4 |
| V17 | Bộ giới hạn hạn mức trong process có `acquire_within(timeout)` (tự viết trên `tokio::time` hoặc crate nhỏ); chọn implementation và đo độ chính xác | 10.4.5, 10.11 | Phase 5, TC-EMAIL-LEASE-01 | **Đã xác minh (Phase 5)**: token bucket tự viết trên `tokio::time`; 0.8 |
| V18 | `Storage::presign_put` và `presign_get` của Loco 1.3.1 (feature `storage_aws_s3`, OpenDAL) hoạt động với MinIO (endpoint path-style, host mà trình duyệt truy cập được nằm trong chữ ký) và với S3; `Content-Type` được ký; `PUT` với `Content-Type` khác bị từ chối | 4.5, 11.18, ADR-021, TC-FILE-06, TC-FILE-15 | M4 | **Đã xác minh (2026-11-15)**: bật feature `storage_aws_s3` trong `Cargo.toml`; `init_upload` (`presign_put` với `PresignPutOptions { content_type }`, TTL 600s) và `presign_download_inner` (`presign_get`, TTL 300s) trong `src/services/submission_files.rs`; kiểm chứng trên **MinIO thật** (`tests/requests/submission_files.rs`: `minio_live_full_lifecycle_pdf_and_pptx_end_to_end`, `minio_cors_preflight_and_signed_content_type_enforcement` — `OPTIONS` preflight `204`, `PUT` sai `Content-Type` bị MinIO từ chối `403`, `PUT` hợp lệ `200`, `7/7` xanh, CI có service `minio` ở `.github/workflows/ci.yaml`) cùng `tests_e2e/tier1_features/f15_to_f19_storage.rs` (`test_f15_02_private_access_enforced`, `test_f16_02_presigned_put_url_generated_with_ttl`) và `b15_to_b19_storage.rs` |
| V19 | `Storage::stat` trả đúng `content_length`, và phân biệt được object tồn tại, object không tồn tại và lỗi quyền thật trên AWS S3 và trên MinIO với khóa ứng dụng đã giảm quyền (11.18.5). Tiêu chí đạt chi tiết ở bảng ngay dưới | 4.5.2, 4.5.9, 11.18.5, 13.4.1, TC-FILE-05, TC-FILE-17, TC-FILE-18 | M4 | **Đã xác minh (2026-11-15)**: `complete_upload` và `probe_storage` trong `src/services/submission_files.rs` gọi `ctx.storage.stat()`, phân loại `StorageFailureKind::{NotFound, PermissionDenied, Transient, Other}` qua `classify_storage_error` (HTTP 403 → `AppError::StoragePermissionDenied` → `503` + `Retry-After: 5`); cấu hình `settings.submission_files.missing_object_reported_as_not_found: true` (`config/production.yaml` & `src/settings.rs`); kiểm chứng bằng unit test `classify_storage_errors_per_design_4_5_9` và test **MinIO thật** `minio_invalid_credentials_permission_denied_and_probe` (`503` + `Retry-After: 5`, `ProbeOutcome::Failed("read_write")`), `minio_unavailable_endpoint_and_signing_failure` (`503` + `Retry-After: 1`, `ProbeOutcome::Unavailable`), `minio_cleanup_task_probes_expires_pending_and_purges_real_objects` (`ProbeOutcome::Ok` trên `_probe/sentinel`) |
| V20 | Presigned GET của Loco 1.3.1 không đặt được `response-content-disposition`: xác nhận chấp nhận PDF hiển thị inline trên origin storage (không có thông tin xác thực của ứng dụng), hoặc dùng endpoint tải xuống streaming qua API | ADR-021, 11.18 | M4 | **Đã xác minh (2026-11-15)**: chấp nhận presigned GET inline trên origin object storage tách biệt (`STORAGE_PUBLIC_ORIGIN`, bắt buộc là `https://` origin riêng và đưa vào `connect-src`, đã kiểm chứng header live trên `https://localhost:8443/`, không chứa cookie/JWT/`sessionStorage` của SPA); endpoint API-29 (`/api/v1/me/speaker-submissions/{id}/files/{file_id}/download-url`) và API-42 (`/api/v1/admin/speaker-submissions/{id}/files/{file_id}/download-url`) trả URL ngắn hạn (`300s`) kèm `Cache-Control: no-store`, đã kiểm chứng tải `GET` khớp byte trên **MinIO thật** trong `minio_live_full_lifecycle_pdf_and_pptx_end_to_end` & `minio_authorization_bola_and_admin_download_access` |
| V21 | `static` middleware của Loco: fallback SPA về `index.html` không nuốt phản hồi 404 của `/api/*` và các route health | ADR-024, mục 14 | Khi có bản SPA, trước P6-R | **Đã xác minh (2026-11-15)**: `config/production.yaml` bật `static` (`frontend/dist`, fallback `frontend/dist/index.html`) và tắt `fallback: enable: false` (bị chặn khi boot bởi `src/settings.rs::enforce_production` nếu bật nhầm); `src/app.rs::api_fallback_routes()` bắt `/api` và `/api/{*rest}` trả JSON `404 not_found`; kiểm chứng bởi `test_f23_02_get_events_serves_spa_fallback`, `test_f23_04_nonexistent_api_route_returns_json_404`, `test_f23_05_health_routes_return_plain_text_or_json`, và `deploy/smoke.sh` (`GET /` `200`, `GET /events` `200`, `GET /api/v1/does-not-exist` `404 JSON not_found`) |
| V22 | Cú pháp YAML của khối `storage:` ở Loco 1.3.1 và `get_env` trong cấu hình đó | mục 13 | M4 | **Đã xác minh (2026-11-15)**: `config/production.yaml`, `config/development.yaml` và `config/test.yaml` dùng `storage: kind: Aws` với `<%= get_env(...) %>`; `src/settings.rs` validate `SubmissionFilesSettings` & `production_storage_findings`, và `src/transport.rs::tests::production_yaml_enforces_json_logging_and_safe_flags` cùng `doctor --environment production` pass |
| V23 | Chỉ đọc vài byte đầu của tệp qua `download_stream` (không tải toàn bộ tệp) để kiểm tra chữ ký | 4.5, TC-FILE-05 | M4 | **Đã xác minh (2026-11-15)**: `read_magic_prefix(stream, MAX_MAGIC_BYTES)` (`MAX_MAGIC_BYTES = 5`) trong `src/services/submission_files.rs` đọc tối đa 5 byte từ `ctx.storage.download_stream()` rồi kiểm tra `%PDF-` / `PK\x03\x04` bằng `has_valid_magic_bytes`; kiểm chứng bởi unit test `read_magic_prefix_reads_only_first_bytes_from_stream`, `magic_bytes_check_matches_pdf_and_pptx_only`, và test **MinIO thật** `minio_live_full_lifecycle_pdf_and_pptx_end_to_end` + `minio_missing_magic_and_size_mismatch_rejections` (`file_missing`, `file_signature_mismatch`, `file_size_mismatch`) |
| V24 | Đổi tên bảng ở M1: `cargo loco db entities` sinh lại đúng entity, thứ tự `App::truncate` đúng, các migration chạy được qua `Migrator::up(db, Some(n))` cho test TC-MIG | 16.4 (M1), 15.5, TC-MIG-06 | M1 | **Đã xác minh (2026-11-15)**: toàn bộ 11 migration M1–M5 đăng ký trong `migration/src/lib.rs`, tái sinh entity SeaORM `src/models/_entities/*` (`event_participations`, `speaker_submissions`, `speaker_submission_files`), và `App::truncate` (`src/app.rs`) dọn đúng 10 bảng theo thứ tự con → cha |
| V25 | `cargo audit` và `cargo deny check` chạy sạch với cây phụ thuộc OpenDAL; giấy phép và kích thước ảnh chấp nhận được | 15.6, ADR-021 | M4 | **Đã xác minh (2026-11-15)**: `cargo audit` quét 526 crate trong `Cargo.lock` đối chiếu 1.509 advisory cho **0 lỗ hổng** (chỉ 1 allowed warning `RUSTSEC-2024-0449` `unsafe-libyaml 0.2.11` qua `loco-rs 1.3.1`, ghi trong `deny.toml`); `cargo deny check` trả `advisories ok, bans ok, licenses ok, sources ok`; build image `--locked` với `Dockerfile` multi-stage |
| V26 | `Storage::stat` của Loco 1.3.1 trả `etag` ổn định trên S3 và MinIO (không đổi giữa hai lần `stat` khi object không đổi, đổi khi object bị ghi đè), đủ để phát hiện ghi đè sau complete (R2, RR2) | 4.5.8, 11.18.9 | M4 | **Đã xác minh trạng thái áp dụng tại P6-R (2026-11-15)**: `complete_upload` dùng `ctx.storage.stat()` xác nhận `content_length == declared_size_bytes <= max_size_bytes` (`25 MiB` ở production); kiểm chứng mã nguồn (`m20261304_000001_speaker_submission_files.rs`, `src/models/_entities/speaker_submission_files.rs`, `presign_download_inner`) xác nhận schema v1.3 hiện hành **chưa lưu cột `etag`** và API-29/42 không gọi lại `stat` khi cấp URL tải xuống — rủi ro ghi đè sau complete trong cửa sổ TTL `600s` (R2/RR2) được chấp nhận có kiểm soát và ghi nhận trong `docs/security-review.md` |

**Tiêu chí đạt của V19.** Chạy riêng trên AWS S3 (bucket dành riêng, ở môi trường staging hoặc production trước khi bật tính năng) và trên MinIO (phiên bản dùng ở dev và CI), qua `Storage::stat` của Loco 1.3.1 với feature `storage_aws_s3`, mỗi lần với một khóa có đúng chính sách nêu ở cột đầu. Không dùng khóa root hay khóa quản trị của MinIO, vì khóa đó che mất khác biệt `404`/`403`. "NotFound" và "PermissionDenied" là `kind()` của lỗi OpenDAL trong `StorageError::Store`.

| Chính sách khóa (11.18.5) | Object tồn tại | Object không tồn tại | Kỳ vọng ở S3 | Kỳ vọng ở MinIO |
|---|---|---|---|---|
| A: Put/Get/Delete trên `submission-files/*` + `ListBucket` trên bucket, không điều kiện | Thành công, `content_length` = số byte đã ghi | NotFound | Bắt buộc (theo tài liệu AWS) | Bắt buộc để dùng phương án A trên MinIO |
| A bỏ `GetObject` (mô phỏng lỗi quyền thật) | PermissionDenied (bắt buộc) | Ghi nhận kết quả (dự kiến PermissionDenied) | Bắt buộc ở cột "Object tồn tại" | Bắt buộc ở cột "Object tồn tại" |
| B: như A nhưng không `ListBucket` | Thành công | Ghi nhận kết quả (tài liệu AWS dự kiến PermissionDenied) | Ghi nhận | Ghi nhận |
| C: như A nhưng `ListBucket` có điều kiện `s3:prefix` | Thành công | Ghi nhận kết quả | Ghi nhận | Ghi nhận |

V19 **đạt** cho một môi trường khi hai dòng "Bắt buộc" đúng trên storage của môi trường đó; khi đó môi trường dùng phương án A với `missing_object_reported_as_not_found = true`. Nếu dòng C cho NotFound trên cả S3 và MinIO, có thể thay A bằng C (hẹp hơn). Nếu dòng A cho PermissionDenied với object không tồn tại, V19 **không đạt** cho môi trường đó: dùng phương án B với `missing_object_reported_as_not_found = false` và các hệ quả ở 4.5.9. Trong mọi kết quả, dòng "bỏ `GetObject`" phải cho PermissionDenied với object tồn tại: đó là bằng chứng rằng `403` cũng xuất hiện khi object có thật, nên ở cả hai phương án `403` không chứng minh object không tồn tại. Kết quả của S3 và MinIO được ghi riêng; kết quả trên MinIO không thay cho S3.

---

## 19. Phụ lục

### 19.1. Loco cung cấp sẵn và phần phải tự phát triển

| Năng lực | Loco 1.3 cung cấp | App phải làm |
|---|---|---|
| HTTP server, routing | Axum router, `Routes`, `Hooks::routes`, graceful shutdown | Route `/api/v1/*`; route bắt mọi `/api/{*rest}` trả JSON `404` để fallback SPA không che (13.4.3) |
| Middleware | Payload limit, timeout, request id, logger, catch panic, secure headers, remote IP, `static`; `cors` có sẵn nhưng không dùng ở đích v1.3 | Cấu hình; CSP có origin storage; rate limit (edge) |
| Phục vụ SPA | Middleware `static` (`folder`, `fallback`, `must_exist`, `cache_control`) | Build Vite vào `frontend/dist`, đưa vào image; `Cache-Control` ở nginx |
| Đăng ký, đăng nhập, xác minh, reset | Starter controller/model/mailer, Argon2id, JWT | Đổi prefix, `POST verify-email`, hash token, hạn token, chặn chưa xác minh, khóa tạm, `token_version`, gỡ magic link |
| JWT | `JWT::generate_token`, extractor `JWT`, `JWTWithUser`, `Authenticable` | Claim `tv`, extractor `CurrentUser`/`OptionalUser`/`RequireAdmin` |
| Authorization | Không có | `authz` (vai trò nền tảng, loại tham gia, policy 7.10), kiểm tra trong service trên dữ liệu đã khóa |
| ORM, migration | SeaORM, schema DSL, `cargo loco db *`, entity generator | Migration forward-only, CHECK/partial index bằng SQL, đổi tên bảng tại chỗ, migration dữ liệu, model method |
| Validation | Re-export `validator`, `JsonValidate*`, `ModelValidationErrors` | DTO rules, `ValidJson` để chuẩn hóa lỗi |
| Pagination | `PaginationQuery`, `fetch_page`, `PagerMeta` | Giới hạn `page_size`, filter/sort whitelist |
| Lỗi | `Error`, `ErrorDetail`, `CustomError` | `AppError`, mã lỗi, ánh xạ SQLSTATE và constraint |
| Background job | Postgres queue, `BackgroundWorker`, retry/backoff (chỉ `AuthEmailWorker` dùng), unique job, reaper, heartbeat, retention, `cargo loco jobs` | Worker, outbox, lease có fencing token, lịch retry và giới hạn số lần thử trong bảng app, fan-out có checkpoint, sweep |
| Scheduler | Cron/English schedule, chạy task | Task, kể cả `submission_file_cleanup` |
| Email | Mailer SMTP, template Tera, stub, `deliver_now` | Mailer thông báo, template, phân loại lỗi, trạng thái theo người nhận, unsubscribe |
| Object storage | `Storage` với driver S3 qua OpenDAL (feature `storage_aws_s3`): `presign_put`, `presign_get`, `stat`, `download_stream`, `delete`; cấu hình `storage:`; driver bộ nhớ cho test | Bảng metadata, vòng đời tệp, validate phần mở rộng/`Content-Type`/chữ ký/kích thước, phân quyền trước khi ký URL, dọn dẹp và retention, CORS phía bucket |
| Config | YAML theo env, `get_env`, `settings` | `AppSettings`, kiểm tra lúc boot (13.4.2) |
| Health | `/_ping`, `/_health`, `/_readiness` | — |
| Deploy | `generate deployment docker/nginx`, `doctor` | Quy trình release, DB roles, backup DB và bucket |
| Test | `boot_test`, `request`, mailer deliveries, `ForegroundBlocking` | Test concurrency, fake SMTP, MinIO cho test URL ký trước, test chuyển đổi dữ liệu |

### 19.2. DDL tham chiếu

Mục này có ba phần, mỗi phần gắn nhãn rõ:

1. **Đích v1.3 (19.2.1):** schema **sau khi** chạy hết migration của Phase M1 đến M5 (không tính việc drop tùy chọn hai bảng v1.2). Dùng để review và đối chiếu, không chạy trực tiếp ở production. Chưa có migration nào của đích v1.3.
2. **Chuyển đổi (19.2.2):** các câu DDL tham chiếu để đi từ v1.2 sang v1.3 theo từng pha. Đây là minh họa thiết kế, không phải file migration; migration thực tế viết bằng Loco DSL + SQL thô, forward-only (ADR-023).
3. **Hiện trạng v1.2 (19.2.3):** DDL của hai bảng bị đóng băng từ M3 (`speaker_applications`, `speaker_profiles`), còn giữ tới M5.

Bảng `users` gốc do migration starter tạo. Schema hiện trạng v1.2 của `events` và `event_registrations` nằm ở hai migration `m20261220_000001_events` và `m20261225_000001_event_registrations`; phần khác biệt với đích được mô tả ở 19.2.2.

#### 19.2.1. DDL đích v1.3

```sql
-- users: phần bổ sung trên bảng của starter (Đích v1.3: role chỉ gồm user, admin)
ALTER TABLE users
  ADD COLUMN role                  varchar(16) NOT NULL DEFAULT 'user',
  ADD COLUMN status                varchar(16) NOT NULL DEFAULT 'active',
  ADD COLUMN status_reason         text,
  ADD COLUMN status_changed_at     timestamptz,
  ADD COLUMN status_changed_by     bigint REFERENCES users(id) ON DELETE SET NULL,
  ADD COLUMN token_version         integer NOT NULL DEFAULT 0,
  ADD COLUMN failed_login_attempts integer NOT NULL DEFAULT 0,
  ADD COLUMN locked_until          timestamptz,
  ADD COLUMN last_login_at         timestamptz,
  ADD COLUMN email_verification_generation   integer NOT NULL DEFAULT 0,
  ADD COLUMN email_verification_requested_at timestamptz,
  ADD COLUMN password_reset_generation       integer NOT NULL DEFAULT 0,
  ADD COLUMN reset_requested_at              timestamptz,
  ADD CONSTRAINT uq_users_pid UNIQUE (pid),
  ADD CONSTRAINT ck_users_email_lowercase CHECK (email = lower(email)),
  ADD CONSTRAINT ck_users_role CHECK (role IN ('user','admin')),
  ADD CONSTRAINT ck_users_status CHECK (status IN ('active','suspended')),
  ADD CONSTRAINT ck_users_status_reason CHECK (status = 'active' OR status_reason IS NOT NULL),
  ADD CONSTRAINT ck_users_counters CHECK (token_version >= 0 AND failed_login_attempts >= 0
                                         AND email_verification_generation >= 0 AND password_reset_generation >= 0);
CREATE INDEX ix_users_role_status ON users (role, status);

CREATE TABLE events (
  id                             bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                            uuid NOT NULL,
  title                          varchar(200) NOT NULL,
  description                    text NOT NULL,
  starts_at                      timestamptz NOT NULL,
  ends_at                        timestamptz NOT NULL,
  timezone                       varchar(64) NOT NULL DEFAULT 'UTC',
  location_type                  varchar(16) NOT NULL,
  venue_name                     varchar(200),
  venue_address                  varchar(500),
  online_url                     varchar(2048),
  capacity                       integer NOT NULL,
  registered_count               integer NOT NULL DEFAULT 0,
  registration_closes_at         timestamptz,
  cancellation_deadline          timestamptz,
  speaker_applications_enabled   boolean NOT NULL DEFAULT true,
  speaker_application_closes_at  timestamptz,
  speaker_materials_closes_at    timestamptz,
  max_speakers                   integer,
  approved_speaker_count         integer NOT NULL DEFAULT 0,
  created_by                     bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  status                         varchar(16) NOT NULL DEFAULT 'draft',
  published_at                   timestamptz,
  cancelled_at                   timestamptz,
  cancellation_reason            text,
  completed_at                   timestamptz,
  created_at                     timestamptz NOT NULL DEFAULT now(),
  updated_at                     timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_events_pid UNIQUE (pid),
  CONSTRAINT ck_events_status CHECK (status IN ('draft','published','cancelled','completed')),
  CONSTRAINT ck_events_location_type CHECK (location_type IN ('in_person','online','hybrid')),
  CONSTRAINT ck_events_time_range CHECK (ends_at > starts_at),
  CONSTRAINT ck_events_capacity CHECK (capacity BETWEEN 1 AND 100000),
  CONSTRAINT ck_events_registered_count_range CHECK (registered_count >= 0 AND registered_count <= capacity),
  CONSTRAINT ck_events_location_fields CHECK (
    (location_type = 'online' OR venue_name IS NOT NULL)
    AND (location_type = 'in_person' OR online_url IS NOT NULL)),
  CONSTRAINT ck_events_deadlines CHECK (
    (registration_closes_at IS NULL OR registration_closes_at <= starts_at)
    AND (cancellation_deadline IS NULL OR cancellation_deadline <= starts_at)
    AND (speaker_application_closes_at IS NULL OR speaker_application_closes_at <= starts_at)
    AND (speaker_materials_closes_at IS NULL OR speaker_materials_closes_at <= starts_at)),
  CONSTRAINT ck_events_speaker_limit CHECK (max_speakers IS NULL OR max_speakers BETWEEN 1 AND 1000),
  CONSTRAINT ck_events_approved_speaker_count_range CHECK (
    approved_speaker_count >= 0
    AND (max_speakers IS NULL OR approved_speaker_count <= max_speakers)),
  CONSTRAINT ck_events_status_timestamps CHECK (
    (status = 'draft' AND published_at IS NULL)
    OR (status = 'published' AND published_at IS NOT NULL)
    OR (status = 'cancelled' AND published_at IS NOT NULL AND cancelled_at IS NOT NULL AND cancellation_reason IS NOT NULL)
    OR (status = 'completed' AND published_at IS NOT NULL AND completed_at IS NOT NULL))
);
CREATE INDEX ix_events_status_starts_at ON events (status, starts_at);
CREATE INDEX ix_events_created_by ON events (created_by);
CREATE INDEX ix_events_published_ends_at ON events (ends_at) WHERE status = 'published';

-- event_participations: thay thế event_registrations (đổi tên tại chỗ ở M1)
CREATE TABLE event_participations (
  id                  bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                 uuid NOT NULL,
  event_id            bigint NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  user_id             bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  participation_type  varchar(16) NOT NULL,
  status              varchar(16) NOT NULL,
  registered_at       timestamptz NOT NULL DEFAULT now(),
  cancelled_at        timestamptz,
  created_at          timestamptz NOT NULL DEFAULT now(),
  updated_at          timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_participations_pid UNIQUE (pid),
  CONSTRAINT ck_event_participations_type CHECK (participation_type IN ('attendee','speaker')),
  CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee' AND status IN ('registered','cancelled'))
    OR (participation_type = 'speaker' AND status IN ('pending','approved','rejected','withdrawn'))),
  CONSTRAINT ck_event_participations_cancel CHECK (
    (status IN ('cancelled','withdrawn')) = (cancelled_at IS NOT NULL)),
  -- Đích của khóa ngoại ghép từ speaker_submissions (DB chặn đơn trỏ vào bản ghi attendee)
  CONSTRAINT uq_event_participations_id_type UNIQUE (id, participation_type)
);
-- Một loại tham gia hoạt động mỗi (event, user), xuyên loại
CREATE UNIQUE INDEX uq_event_participations_active ON event_participations (event_id, user_id)
  WHERE status IN ('registered','pending','approved');
CREATE INDEX ix_event_participations_user_registered ON event_participations (user_id, registered_at DESC);
CREATE INDEX ix_event_participations_event_type_status
  ON event_participations (event_id, participation_type, status, registered_at);

-- speaker_submissions: nội dung đơn trình bày, 1:1 với bản ghi tham gia loại speaker.
-- Không có cột trạng thái: trạng thái là event_participations.status.
CREATE TABLE speaker_submissions (
  id                          bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                         uuid NOT NULL,
  participation_id            bigint NOT NULL,
  participation_type          varchar(16) NOT NULL DEFAULT 'speaker',
  topic_title                 varchar(200) NOT NULL,
  topic_description           text,
  speaker_bio                 text,
  tags                        text[] NOT NULL DEFAULT '{}',
  estimated_duration_minutes  integer,
  notes_to_admin              text,
  submitted_at                timestamptz NOT NULL DEFAULT now(),
  reviewed_by                 bigint REFERENCES users(id) ON DELETE RESTRICT,
  reviewed_at                 timestamptz,
  review_note                 text,
  created_at                  timestamptz NOT NULL DEFAULT now(),
  updated_at                  timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_speaker_submissions_pid UNIQUE (pid),
  CONSTRAINT uq_speaker_submissions_participation UNIQUE (participation_id),
  CONSTRAINT ck_speaker_submissions_type CHECK (participation_type = 'speaker'),
  CONSTRAINT fk_speaker_submissions_participation
    FOREIGN KEY (participation_id, participation_type)
    REFERENCES event_participations (id, participation_type) ON DELETE RESTRICT,
  CONSTRAINT ck_speaker_submissions_lengths CHECK (
    char_length(topic_title) BETWEEN 3 AND 200
    AND (topic_description IS NULL OR char_length(topic_description) <= 5000)
    AND (speaker_bio IS NULL OR char_length(speaker_bio) <= 2000)
    AND (notes_to_admin IS NULL OR char_length(notes_to_admin) <= 2000)
    AND (review_note IS NULL OR char_length(review_note) BETWEEN 1 AND 1000)
    AND cardinality(tags) <= 10),
  CONSTRAINT ck_speaker_submissions_duration CHECK (
    estimated_duration_minutes IS NULL OR estimated_duration_minutes BETWEEN 5 AND 480),
  CONSTRAINT ck_speaker_submissions_review CHECK (reviewed_by IS NULL OR reviewed_at IS NOT NULL)
);

-- speaker_submission_files: metadata và quyền sở hữu; nhị phân nằm ở object storage riêng tư (4.5)
CREATE TABLE speaker_submission_files (
  id                   bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                  uuid NOT NULL,
  submission_id        bigint NOT NULL REFERENCES speaker_submissions(id) ON DELETE RESTRICT,
  uploaded_by          bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  object_key           varchar(255) NOT NULL,
  original_filename    varchar(255) NOT NULL,
  file_kind            varchar(8) NOT NULL,
  content_type         varchar(127) NOT NULL,
  declared_size_bytes  bigint NOT NULL,
  size_bytes           bigint,
  status               varchar(16) NOT NULL,
  upload_expires_at    timestamptz NOT NULL,
  completed_at         timestamptz,
  ended_at             timestamptz,
  rejection_reason     varchar(64),
  object_deleted_at    timestamptz,
  created_at           timestamptz NOT NULL DEFAULT now(),
  updated_at           timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_speaker_submission_files_pid UNIQUE (pid),
  CONSTRAINT uq_speaker_submission_files_object_key UNIQUE (object_key),
  CONSTRAINT ck_speaker_submission_files_kind CHECK (file_kind IN ('pdf','pptx')),
  CONSTRAINT ck_speaker_submission_files_content_type CHECK (
    (file_kind = 'pdf' AND content_type = 'application/pdf')
    OR (file_kind = 'pptx' AND content_type = 'application/vnd.openxmlformats-officedocument.presentationml.presentation')),
  CONSTRAINT ck_speaker_submission_files_status CHECK (
    status IN ('pending','active','superseded','rejected','expired','deleted')),
  CONSTRAINT ck_speaker_submission_files_sizes CHECK (
    declared_size_bytes BETWEEN 1 AND 104857600
    AND (size_bytes IS NULL OR size_bytes BETWEEN 1 AND 104857600)),
  CONSTRAINT ck_speaker_submission_files_active CHECK (
    status <> 'active' OR (completed_at IS NOT NULL AND size_bytes IS NOT NULL)),
  CONSTRAINT ck_speaker_submission_files_ended CHECK (
    (status IN ('pending','active')) = (ended_at IS NULL)),
  CONSTRAINT ck_speaker_submission_files_rejection CHECK (
    status <> 'rejected' OR rejection_reason IS NOT NULL)
);
CREATE UNIQUE INDEX uq_speaker_submission_files_one_active ON speaker_submission_files (submission_id)
  WHERE status = 'active';
CREATE UNIQUE INDEX uq_speaker_submission_files_one_pending ON speaker_submission_files (submission_id)
  WHERE status = 'pending';
CREATE INDEX ix_speaker_submission_files_pending_expiry ON speaker_submission_files (upload_expires_at)
  WHERE status = 'pending';
CREATE INDEX ix_speaker_submission_files_submission_created ON speaker_submission_files (submission_id, created_at);
CREATE INDEX ix_speaker_submission_files_cleanup ON speaker_submission_files (ended_at)
  WHERE object_deleted_at IS NULL AND status IN ('superseded','rejected','expired','deleted');

-- Ba bảng thông báo: không đổi so với Hiện trạng v1.2
CREATE TABLE notification_preferences (
  id                 bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  user_id            bigint NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  notification_type  varchar(64) NOT NULL,
  email_enabled      boolean NOT NULL DEFAULT false,
  consented_at       timestamptz,
  created_at         timestamptz NOT NULL DEFAULT now(),
  updated_at         timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_notification_preferences_user_type UNIQUE (user_id, notification_type),
  CONSTRAINT ck_notification_preferences_type CHECK (notification_type IN ('event_published'))
);
CREATE INDEX ix_notification_preferences_recipients
  ON notification_preferences (notification_type, user_id) WHERE email_enabled = true;

CREATE TABLE outbox_events (
  id                  bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  event_type          varchar(64) NOT NULL,
  aggregate_type      varchar(64) NOT NULL,
  aggregate_id        bigint NOT NULL,
  dedupe_key          varchar(255) NOT NULL,
  payload             jsonb NOT NULL DEFAULT '{}',
  status              varchar(16) NOT NULL DEFAULT 'pending',
  attempts            integer NOT NULL DEFAULT 0,
  available_at        timestamptz NOT NULL DEFAULT now(),
  queued_at           timestamptz,
  lease_token         uuid,
  lease_expires_at    timestamptz,
  fanout_upper_bound  bigint,
  fanout_cursor       bigint NOT NULL DEFAULT 0,
  recipients_created  integer NOT NULL DEFAULT 0,
  processed_at        timestamptz,
  failed_at           timestamptz,
  last_error          text,
  created_at          timestamptz NOT NULL DEFAULT now(),
  updated_at          timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_outbox_events_dedupe_key UNIQUE (dedupe_key),
  CONSTRAINT ck_outbox_events_status CHECK (status IN ('pending','processing','processed','failed')),
  CONSTRAINT ck_outbox_events_type CHECK (event_type IN ('event.published')),
  CONSTRAINT ck_outbox_events_fanout_bound CHECK (event_type <> 'event.published' OR fanout_upper_bound IS NOT NULL),
  CONSTRAINT ck_outbox_events_lease CHECK (
    (status = 'processing') = (lease_token IS NOT NULL AND lease_expires_at IS NOT NULL)),
  CONSTRAINT ck_outbox_events_terminal CHECK (
    (status <> 'processed' OR processed_at IS NOT NULL)
    AND (status <> 'failed' OR failed_at IS NOT NULL)),
  CONSTRAINT ck_outbox_events_counters CHECK (attempts >= 0 AND fanout_cursor >= 0 AND recipients_created >= 0)
);
CREATE INDEX ix_outbox_events_pending_due ON outbox_events (available_at) WHERE status = 'pending';
CREATE INDEX ix_outbox_events_lease ON outbox_events (lease_expires_at) WHERE status = 'processing';

CREATE TABLE email_notifications (
  id                 bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                uuid NOT NULL,
  notification_type  varchar(64) NOT NULL,
  user_id            bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  event_id           bigint REFERENCES events(id) ON DELETE RESTRICT,
  outbox_event_id    bigint REFERENCES outbox_events(id) ON DELETE SET NULL,
  recipient_email    varchar(320) NOT NULL,
  dedupe_key         varchar(255) NOT NULL,
  status             varchar(16) NOT NULL DEFAULT 'pending',
  attempts           integer NOT NULL DEFAULT 0,
  available_at       timestamptz NOT NULL DEFAULT now(),
  queued_at          timestamptz,
  lease_token        uuid,
  lease_expires_at   timestamptz,
  send_started_at    timestamptz,
  sent_at            timestamptz,
  failed_at          timestamptz,
  skipped_reason     varchar(64),
  last_error_code    varchar(64),
  last_error         text,
  message_id         varchar(255),
  created_at         timestamptz NOT NULL DEFAULT now(),
  updated_at         timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_email_notifications_pid UNIQUE (pid),
  CONSTRAINT uq_email_notifications_dedupe_key UNIQUE (dedupe_key),
  CONSTRAINT ck_email_notifications_status CHECK (status IN ('pending','sending','sent','failed','skipped')),
  CONSTRAINT ck_email_notifications_type CHECK (notification_type IN ('event_published')),
  CONSTRAINT ck_email_notifications_lease CHECK (
    (status = 'sending') = (lease_token IS NOT NULL AND lease_expires_at IS NOT NULL)),
  CONSTRAINT ck_email_notifications_fields CHECK (
    (status <> 'sent' OR sent_at IS NOT NULL)
    AND (status <> 'failed' OR failed_at IS NOT NULL)
    AND (status <> 'skipped' OR skipped_reason IS NOT NULL)
    AND attempts >= 0)
);
CREATE INDEX ix_email_notifications_pending_due ON email_notifications (available_at) WHERE status = 'pending';
CREATE INDEX ix_email_notifications_lease ON email_notifications (lease_expires_at) WHERE status = 'sending';
CREATE INDEX ix_email_notifications_event_status ON email_notifications (event_id, status);
CREATE INDEX ix_email_notifications_failed ON email_notifications (failed_at DESC) WHERE status = 'failed';
CREATE INDEX ix_email_notifications_user_created ON email_notifications (user_id, created_at DESC);
```

Ghi chú: Loco `ColType::PkAuto` có thể sinh cột identity hoặc `bigserial` tùy phiên bản sea-query; cả hai đều tương đương về mặt thiết kế. Trong đích v1.3 các tên `uq_event_participations_active`, `uq_speaker_submission_files_one_active` và `uq_speaker_submission_files_one_pending` là tên **index** (partial unique), không phải constraint của bảng; SQLSTATE `23505` báo tên index này và `CONSTRAINT_ERRORS` của `AppError` ánh xạ theo tên đó (12.2).

#### 19.2.2. Chuyển đổi: DDL tham chiếu theo pha

Chỉ là minh họa trình tự và tên; mỗi khối là một migration forward-only. Mọi bước chạy trong transaction của migration, trừ khi ghi chú khác.

```sql
-- ===== M1: mở rộng events, đổi tên và mở rộng event_registrations, tạo speaker_submissions =====
-- (dừng API và worker trong lúc chạy)
ALTER TABLE events
  ADD COLUMN speaker_applications_enabled   boolean NOT NULL DEFAULT true,
  ADD COLUMN speaker_application_closes_at  timestamptz,
  ADD COLUMN speaker_materials_closes_at    timestamptz,
  ADD COLUMN max_speakers                   integer,
  ADD COLUMN approved_speaker_count         integer NOT NULL DEFAULT 0,
  DROP CONSTRAINT ck_events_speaker_required,
  DROP CONSTRAINT ck_events_deadlines,
  ADD CONSTRAINT ck_events_deadlines CHECK (
    (registration_closes_at IS NULL OR registration_closes_at <= starts_at)
    AND (cancellation_deadline IS NULL OR cancellation_deadline <= starts_at)
    AND (speaker_application_closes_at IS NULL OR speaker_application_closes_at <= starts_at)
    AND (speaker_materials_closes_at IS NULL OR speaker_materials_closes_at <= starts_at)),
  ADD CONSTRAINT ck_events_speaker_limit CHECK (max_speakers IS NULL OR max_speakers BETWEEN 1 AND 1000),
  ADD CONSTRAINT ck_events_approved_speaker_count_range CHECK (
    approved_speaker_count >= 0 AND (max_speakers IS NULL OR approved_speaker_count <= max_speakers));

ALTER TABLE event_registrations RENAME TO event_participations;
ALTER TABLE event_participations
  ADD COLUMN participation_type varchar(16) NOT NULL DEFAULT 'attendee';      -- điền bằng default
ALTER TABLE event_participations
  ALTER COLUMN participation_type DROP DEFAULT,
  ALTER COLUMN status DROP DEFAULT;
ALTER TABLE event_participations RENAME CONSTRAINT event_registrations_pkey TO event_participations_pkey;
ALTER TABLE event_participations RENAME CONSTRAINT uq_event_registrations_pid TO uq_event_participations_pid;
ALTER TABLE event_participations
  DROP CONSTRAINT ck_event_registrations_status,
  DROP CONSTRAINT ck_event_registrations_cancel,
  ADD CONSTRAINT ck_event_participations_type CHECK (participation_type IN ('attendee','speaker')),
  ADD CONSTRAINT ck_event_participations_status CHECK (
    (participation_type = 'attendee' AND status IN ('registered','cancelled'))
    OR (participation_type = 'speaker' AND status IN ('pending','approved','rejected','withdrawn'))),
  ADD CONSTRAINT ck_event_participations_cancel CHECK (
    (status IN ('cancelled','withdrawn')) = (cancelled_at IS NOT NULL));
-- Tạo index mới TRƯỚC khi bỏ unique cũ, trong cùng transaction
CREATE UNIQUE INDEX uq_event_participations_active ON event_participations (event_id, user_id)
  WHERE status IN ('registered','pending','approved');
ALTER TABLE event_participations DROP CONSTRAINT uq_event_registrations_event_user;
ALTER INDEX ix_event_registrations_user_registered RENAME TO ix_event_participations_user_registered;
DROP INDEX ix_event_registrations_event_status;
CREATE INDEX ix_event_participations_event_type_status
  ON event_participations (event_id, participation_type, status, registered_at);
-- Đích của khóa ngoại ghép; luôn hợp lệ vì id đã duy nhất
ALTER TABLE event_participations
  ADD CONSTRAINT uq_event_participations_id_type UNIQUE (id, participation_type);
-- CREATE TABLE speaker_submissions (...): như 19.2.1 (cột participation_type DEFAULT 'speaker',
-- ck_speaker_submissions_type, fk_speaker_submissions_participation)
-- deploy/postgres/harden.sql (chạy bởi app_owner sau migration M1), idempotent, chỉ nêu bảng đã tồn tại:
--   REVOKE DELETE ON users, speaker_applications, event_participations, speaker_submissions FROM app_runtime;
--   (thay câu v1.2 "REVOKE DELETE ON users, speaker_applications, event_registrations", câu này lỗi sau khi đổi tên)

-- ===== M2: backfill từ events.speaker_id cho event không phải draft =====
-- (dừng API và worker trong lúc chạy: binary M1 còn ghi events.speaker_id; backfill chỉ chèn, không sửa)
-- (idempotent; tuân thủ thứ tự khóa events -> event_participations -> speaker_submissions)
WITH src AS (
  SELECT e.id AS event_id, e.speaker_id AS user_id, e.title, e.created_at, e.published_at,
         left(sp.bio, 2000) AS bio
    FROM events e
    LEFT JOIN speaker_profiles sp ON sp.user_id = e.speaker_id
   WHERE e.status <> 'draft' AND e.speaker_id IS NOT NULL
     AND NOT EXISTS (SELECT 1 FROM event_participations p
                      WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                        AND p.status IN ('registered','pending','approved'))
   ORDER BY e.id
   FOR UPDATE OF e
), ins_p AS (
  INSERT INTO event_participations (pid, event_id, user_id, participation_type, status, registered_at)
  SELECT gen_random_uuid(), event_id, user_id, 'speaker', 'approved', coalesce(published_at, created_at)
    FROM src
  RETURNING id, event_id
)
INSERT INTO speaker_submissions (pid, participation_id, topic_title, speaker_bio,
                                 submitted_at, reviewed_at, review_note)
SELECT gen_random_uuid(), ip.id,
       CASE WHEN char_length(s.title) >= 3 THEN left(s.title, 200) ELSE 'Chủ đề của sự kiện' END,
       s.bio, s.created_at, now(), 'Chuyển đổi tự động từ events.speaker_id (v1.2)'
  FROM ins_p ip JOIN src s ON s.event_id = ip.event_id;

UPDATE events e SET approved_speaker_count = 1, updated_at = now()
 WHERE e.speaker_id IS NOT NULL AND e.approved_speaker_count = 0
   AND EXISTS (SELECT 1 FROM event_participations p
                WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                  AND p.participation_type = 'speaker' AND p.status = 'approved');

-- ===== M3: vai trò nền tảng chỉ còn user, admin; đóng băng hai bảng v1.2 =====
UPDATE users SET role = 'user', token_version = token_version + 1, updated_at = now()
 WHERE role = 'speaker';
ALTER TABLE users DROP CONSTRAINT ck_users_role,
  ADD CONSTRAINT ck_users_role CHECK (role IN ('user','admin'));
-- deploy/postgres/harden.sql sau migration M3 (idempotent, thêm vào khối của M1):
--   REVOKE INSERT, UPDATE, DELETE ON speaker_applications, speaker_profiles FROM app_runtime;
-- Quy tắc: harden.sql chỉ nêu tên bảng đã tồn tại ở phase đang chạy (file chạy với ON_ERROR_STOP).

-- ===== M4: CREATE TABLE speaker_submission_files (...) và các index của nó: như 19.2.1 =====
-- deploy/postgres/harden.sql sau migration M4 (thêm vào khối của M1 và M3):
--   REVOKE DELETE ON speaker_submission_files FROM app_runtime;

-- ===== M5: thu hẹp (chỉ khi truy vấn kiểm chứng ở 19.3 rỗng, đã có bản xuất events.speaker_id
-- kèm số dòng và checksum, và quyết định ký duyệt cho từng ca bỏ qua hoặc draft: 16.3.3) =====
DROP INDEX ix_events_speaker_starts_at;
ALTER TABLE events DROP COLUMN speaker_id;          -- kéo theo FK của cột
-- Tùy chọn, chỉ sau khi xuất dữ liệu và Product chấp thuận (Q39):
-- DROP TABLE speaker_profiles;       -- trước, vì có FK tới speaker_applications
-- DROP TABLE speaker_applications;
```

#### 19.2.3. Hiện trạng v1.2: bảng bị đóng băng từ M3

DDL dưới đây là schema **hiện đang chạy** (migration `m20261215_000001_speakers`). Từ M3 chúng là bảng chỉ đọc không còn endpoint nào dùng, giữ tới M5 và chỉ bị drop khi Product chấp thuận (Q39). Không có bảng nào trong đích v1.3 tham chiếu chúng.

```sql
-- Hiện trạng v1.2 (đóng băng từ M3, bỏ ở M5 theo Q39)
CREATE TABLE speaker_applications (
  id           bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid          uuid NOT NULL,
  user_id      bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  headline     varchar(150) NOT NULL,
  bio          text NOT NULL,
  expertise    text[] NOT NULL DEFAULT '{}',
  links        jsonb NOT NULL DEFAULT '[]',
  motivation   text,
  status       varchar(16) NOT NULL DEFAULT 'pending',
  reviewed_by  bigint REFERENCES users(id) ON DELETE RESTRICT,
  reviewed_at  timestamptz,
  review_note  text,
  created_at   timestamptz NOT NULL DEFAULT now(),
  updated_at   timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_speaker_applications_pid UNIQUE (pid),
  CONSTRAINT ck_speaker_applications_status CHECK (status IN ('pending','approved','rejected')),
  CONSTRAINT ck_speaker_applications_review CHECK (
    (status = 'pending' AND reviewed_at IS NULL AND reviewed_by IS NULL)
    OR (status <> 'pending' AND reviewed_at IS NOT NULL AND reviewed_by IS NOT NULL)),
  CONSTRAINT ck_speaker_applications_rejection_note CHECK (status <> 'rejected' OR review_note IS NOT NULL),
  CONSTRAINT ck_speaker_applications_lengths CHECK (
    char_length(bio) BETWEEN 50 AND 5000
    AND cardinality(expertise) BETWEEN 1 AND 10
    AND jsonb_typeof(links) = 'array')
);
CREATE UNIQUE INDEX uq_speaker_applications_one_pending ON speaker_applications (user_id) WHERE status = 'pending';
CREATE INDEX ix_speaker_applications_status_created ON speaker_applications (status, created_at);
CREATE INDEX ix_speaker_applications_user_created ON speaker_applications (user_id, created_at DESC);

CREATE TABLE speaker_profiles (
  id                     bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  user_id                bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  headline               varchar(150) NOT NULL,
  bio                    text NOT NULL,
  expertise              text[] NOT NULL DEFAULT '{}',
  links                  jsonb NOT NULL DEFAULT '[]',
  source_application_id  bigint REFERENCES speaker_applications(id) ON DELETE SET NULL,
  created_at             timestamptz NOT NULL DEFAULT now(),
  updated_at             timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_speaker_profiles_user UNIQUE (user_id)
);
```

### 19.3. Truy vấn đối soát

Các truy vấn dưới đây là bản tham chiếu, chạy định kỳ (task `check_registration_counters`, task giám sát hoặc `ops_report`) và cảnh báo khi có kết quả. Nhóm 19.3.1 đến 19.3.3 thuộc **Đích v1.3**; nhóm 19.3.4 là kiểm chứng cho từng **Chuyển đổi** (M1 đến M5); nhóm 19.3.5 là **Hiện trạng v1.2**, chỉ chạy được trước khi pha M3 gỡ bảng hoặc vai trò liên quan. Truy vấn không thay đổi dữ liệu và không khóa dòng.

#### 19.3.1. Bất biến bộ đếm và bản ghi tham gia (Đích v1.3)

```sql
-- Bất biến counter đăng ký tham dự: kết quả phải rỗng
SELECT e.id, e.registered_count,
       COUNT(p.id) FILTER (WHERE p.participation_type = 'attendee' AND p.status = 'registered') AS actual
FROM events e
LEFT JOIN event_participations p ON p.event_id = e.id
GROUP BY e.id
HAVING e.registered_count <> COUNT(p.id) FILTER (WHERE p.participation_type = 'attendee' AND p.status = 'registered');

-- Bất biến counter Speaker đã duyệt: kết quả phải rỗng
SELECT e.id, e.approved_speaker_count,
       COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved') AS actual
FROM events e
LEFT JOIN event_participations p ON p.event_id = e.id
GROUP BY e.id
HAVING e.approved_speaker_count <> COUNT(p.id) FILTER (WHERE p.participation_type = 'speaker' AND p.status = 'approved');

-- Bản ghi tham gia của event còn draft (service chỉ tạo cho event không phải draft): kết quả phải rỗng
SELECT p.id, p.event_id FROM event_participations p
JOIN events e ON e.id = p.event_id
WHERE e.status = 'draft';

-- Bản ghi speaker không có đơn, hoặc đơn trỏ vào bản ghi không phải speaker: kết quả phải rỗng
-- (vế thứ hai là phòng thủ nhiều lớp: fk_speaker_submissions_participation đã chặn ở DB)
SELECT p.id AS participation_id, NULL::bigint AS submission_id
FROM event_participations p
LEFT JOIN speaker_submissions s ON s.participation_id = p.id
WHERE p.participation_type = 'speaker' AND s.id IS NULL
UNION ALL
SELECT p.id, s.id
FROM speaker_submissions s
JOIN event_participations p ON p.id = s.participation_id
WHERE p.participation_type <> 'speaker';

-- Quyết định duyệt không khớp trạng thái: kết quả phải rỗng
--  approved hoặc rejected phải có reviewed_at; rejected phải có review_note; pending không có reviewed_at
SELECT p.id AS participation_id, p.status
FROM event_participations p
JOIN speaker_submissions s ON s.participation_id = p.id
WHERE p.participation_type = 'speaker'
  AND ( (p.status IN ('approved','rejected') AND s.reviewed_at IS NULL)
     OR (p.status = 'rejected' AND s.review_note IS NULL)
     OR (p.status = 'pending' AND (s.reviewed_at IS NOT NULL OR s.reviewed_by IS NOT NULL)) );

-- Người duyệt chính là người nộp đơn (tự duyệt): kết quả phải rỗng
SELECT s.id FROM speaker_submissions s
JOIN event_participations p ON p.id = s.participation_id
WHERE s.reviewed_by = p.user_id;

-- Event published nhưng không có outbox: kết quả phải rỗng
SELECT e.id FROM events e
WHERE e.status IN ('published','cancelled','completed')
  AND NOT EXISTS (SELECT 1 FROM outbox_events o WHERE o.dedupe_key = 'event.published:' || e.id::text);
```

Truy vấn cuối chỉ đúng trong thời gian giữ outbox (30 ngày); sau khi purge, giới hạn theo `published_at > now() - interval '30 days'`.

#### 19.3.2. Tệp trình bày (Đích v1.3, từ Phase M4)

```sql
-- Upload bỏ dở mà cleanup chưa chuyển sang expired (task không chạy): kết quả phải rỗng
-- (grace mặc định 3600 giây, cộng một ngày đệm)
SELECT id FROM speaker_submission_files
WHERE status = 'pending'
  AND upload_expires_at < now() - interval '1 day' - interval '3600 seconds';

-- Tệp đã kết thúc nhưng object chưa bị xóa quá 24 giờ sau thời điểm đủ điều kiện xóa: kết quả phải rỗng
SELECT id, status, ended_at FROM speaker_submission_files
WHERE object_deleted_at IS NULL
  AND status IN ('superseded','rejected','expired','deleted')
  AND greatest(ended_at, upload_expires_at) < now() - interval '24 hours';

-- Tệp không do chủ của đơn tải lên, hoặc object_key không đúng quy ước: kết quả phải rỗng
SELECT f.id FROM speaker_submission_files f
JOIN speaker_submissions s ON s.id = f.submission_id
JOIN event_participations p ON p.id = s.participation_id
WHERE f.uploaded_by <> p.user_id
   OR f.object_key <> 'submission-files/' || f.pid::text;

-- Tệp active của đơn đã bị từ chối hoặc rút, hoặc của event bị hủy, quá hạn retention mà chưa deleted: kết quả phải rỗng
-- (days = settings.submission_files.ended_file_retention_days, mặc định 30, cộng một ngày đệm)
SELECT f.id FROM speaker_submission_files f
JOIN speaker_submissions s ON s.id = f.submission_id
JOIN event_participations p ON p.id = s.participation_id
JOIN events e ON e.id = p.event_id
WHERE f.status = 'active'
  AND ((p.status = 'rejected'  AND s.reviewed_at  < now() - interval '31 days')
    OR (p.status = 'withdrawn' AND p.cancelled_at < now() - interval '31 days')
    OR (e.status = 'cancelled' AND e.cancelled_at < now() - interval '31 days'));
```

Hai kiểm tra không biểu diễn được bằng SQL, thực hiện bằng script vận hành có credential chỉ đọc của storage (định kỳ, ví dụ hằng ngày, và sau mỗi lần khôi phục DB hay bucket, xem 4.5.10):

1. **Tệp `active` mà object không tồn tại:** với mỗi dòng `active`, `stat(object_key)` phải thành công và `content_length = size_bytes`. Khóa vận hành có `s3:ListBucket` (cần cho bước 2), nên NotFound là bằng chứng object mất; PermissionDenied là lỗi cấu hình của script, không phải bằng chứng object mất (4.5.9). Dòng có NotFound được chuyển `deleted` và chủ đơn tải lại (tệp mất sau khôi phục).
2. **Object mồ côi:** liệt kê tiền tố `submission-files/` (bỏ qua `submission-files/_probe/` của probe, 4.5.9) và so với `object_key` trong bảng; object không có dòng, hoặc có dòng với `object_deleted_at IS NOT NULL`, được báo cáo. Chỉ xóa sau khi xác nhận thủ công.

#### 19.3.3. Hàng đợi thông báo (Đích v1.3, không đổi so với v1.2)

```sql
-- Outbox/email có lease hết hạn quá lâu (scheduler không chạy): kết quả phải rỗng
SELECT 'outbox' AS kind, id FROM outbox_events
 WHERE status = 'processing' AND lease_expires_at < now() - interval '10 minutes'
UNION ALL
SELECT 'email', id FROM email_notifications
 WHERE status = 'sending' AND lease_expires_at < now() - interval '10 minutes';

-- Fan-out xong nhưng còn người đủ điều kiện trong phạm vi ID chưa có bản ghi. Chỉ tham khảo:
-- user/preference có thể đã commit hoặc đổi sau khi lô chứa họ chạy qua (10.5.1), và consented_at
-- không phản ánh thứ tự commit, nên kết quả khác rỗng cần xem xét chứ chưa chắc là lỗi.
SELECT o.id AS outbox_id, p.user_id
  FROM outbox_events o
  JOIN notification_preferences p
    ON p.notification_type = 'event_published' AND p.email_enabled
   AND p.user_id <= o.fanout_upper_bound AND p.consented_at < o.created_at
  JOIN users u ON u.id = p.user_id AND u.status = 'active' AND u.email_verified_at IS NOT NULL
 WHERE o.event_type = 'event.published' AND o.status = 'processed'
   AND NOT EXISTS (SELECT 1 FROM email_notifications n
                    WHERE n.dedupe_key = 'event_published:' || o.aggregate_id::text || ':' || p.user_id::text);
```

Truy vấn thứ hai chỉ đúng trong thời gian giữ outbox (30 ngày); sau khi purge, giới hạn theo `published_at > now() - interval '30 days'`.

#### 19.3.4. Kiểm chứng chuyển đổi (M1 đến M5)

Mỗi truy vấn chạy **trước** và **sau** pha tương ứng; kết quả đã nêu ghi vào báo cáo migration (16.3). Không pha nào được coi là hoàn tất khi kiểm chứng của nó không đạt.

```sql
-- M1: dấu vân tay của đăng ký tham dự. Chạy trước M1 trên event_registrations, sau M1 trên event_participations
-- (thay tên bảng). Hai kết quả phải bằng nhau: số dòng, tổng registered_count, checksum id/pid/status.
SELECT count(*) AS rows, md5(string_agg(id::text || ':' || pid::text || ':' || status, ',' ORDER BY id)) AS checksum
FROM event_registrations;
SELECT coalesce(sum(registered_count), 0) AS total_registered_count FROM events;

-- M1 (sau): mọi dòng cũ là attendee; không dòng nào mang loại khác
SELECT participation_type, count(*) FROM event_participations GROUP BY participation_type;   -- chỉ 'attendee'

-- M2: event không phải draft có speaker_id nhưng thiếu bản ghi Speaker đã duyệt và không thuộc
-- danh sách bỏ qua có lý do (người đó đang có đăng ký tham dự ở event): kết quả phải rỗng
SELECT e.id FROM events e
WHERE e.status <> 'draft' AND e.speaker_id IS NOT NULL
  AND NOT EXISTS (SELECT 1 FROM event_participations p
                   WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                     AND p.participation_type = 'speaker' AND p.status = 'approved')
  AND NOT EXISTS (SELECT 1 FROM event_participations p
                   WHERE p.event_id = e.id AND p.user_id = e.speaker_id
                     AND p.participation_type = 'attendee' AND p.status = 'registered');

-- M2 (báo cáo): event bị bỏ qua vì người được chỉ định đang là Attendee đã đăng ký (Product xử lý thủ công)
SELECT e.id, e.pid, e.speaker_id FROM events e
JOIN event_participations p ON p.event_id = e.id AND p.user_id = e.speaker_id
WHERE e.status <> 'draft' AND e.speaker_id IS NOT NULL
  AND p.participation_type = 'attendee' AND p.status = 'registered';

-- M2 (báo cáo): event draft còn speaker_id, không được backfill (Q40)
SELECT e.id, e.pid, e.title, e.speaker_id FROM events e
WHERE e.status = 'draft' AND e.speaker_id IS NOT NULL;

-- M2: dòng đã backfill có đánh dấu ghi chú tự động, để đếm hoặc hoàn tác có chủ đích
SELECT count(*) FROM speaker_submissions
WHERE review_note = 'Chuyển đổi tự động từ events.speaker_id (v1.2)';

-- M3: không còn tài khoản mang vai trò ngoài user, admin. Chạy sau câu UPDATE chuyển vai trò và
-- trước câu ADD CONSTRAINT trong cùng transaction: kết quả phải rỗng (nếu không, rollback)
SELECT id FROM users WHERE role NOT IN ('user','admin');
-- M3: số dòng đã chuyển phải bằng số dòng role = 'speaker' đếm trước khi chạy (ghi vào báo cáo migration)

-- M3: bảng v1.2 đã đóng băng, không có ghi sau mốc M3. Xác minh bằng quyền của role runtime:
SELECT has_table_privilege('app_runtime', 'speaker_applications', 'INSERT,UPDATE,DELETE') AS applications_writable,
       has_table_privilege('app_runtime', 'speaker_profiles',     'INSERT,UPDATE,DELETE') AS profiles_writable;
-- cả hai phải là false sau M3

-- M5 (điều kiện tiên quyết để drop events.speaker_id): kiểm chứng M2 ở trên phải rỗng; báo cáo các
-- event bị bỏ qua và draft có quyết định ký duyệt cho từng event; và bản xuất sau tồn tại cùng
-- artefact phát hành với số dòng và checksum khớp DB (16.3.3, M5). Không còn mã nào đọc hoặc ghi speaker_id.
SELECT count(*) AS rows,
       md5(string_agg(id::text || ':' || pid::text || ':' || status || ':' || speaker_id::text, ',' ORDER BY id)) AS checksum
FROM events WHERE speaker_id IS NOT NULL;
```

#### 19.3.5. Hiện trạng v1.2 (chỉ chạy trước M3)

```sql
-- Hiện trạng v1.2: role speaker không có hồ sơ: kết quả phải rỗng
SELECT u.id FROM users u
WHERE u.role = 'speaker' AND NOT EXISTS (SELECT 1 FROM speaker_profiles p WHERE p.user_id = u.id);

-- Hiện trạng v1.2: bất biến counter đăng ký (bảng chưa đổi tên), kết quả phải rỗng
SELECT e.id, e.registered_count, COUNT(r.id) FILTER (WHERE r.status = 'registered') AS actual
FROM events e
LEFT JOIN event_registrations r ON r.event_id = e.id
GROUP BY e.id
HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.status = 'registered');
```

Truy vấn thứ nhất mất ý nghĩa từ M3 (vai trò `speaker` không còn tồn tại, `speaker_profiles` đóng băng). Truy vấn thứ hai được thay bằng truy vấn đầu tiên của 19.3.1 sau M1.

### 19.4. Kiểm tra nhất quán giữa các phần

Bảng dưới là kết quả rà soát chéo của Draft v1.3 (đích v1.3). Các kiểm tra của v1.2 về outbox, lease, fan-out và email xác thực vẫn đúng vì các cơ chế đó không đổi (mục 10).

| Kiểm tra | Kết quả |
|---|---|
| Enum trạng thái giống nhau ở FR (2), ERD/bảng (6), DDL (19.2), API (8), workflow (9), test (15) | `users.role` 2 giá trị (`user`, `admin`), `users.status` 2, `events.status` 4, `event_participations.participation_type` 2, `event_participations.status` 6 (`attendee`: `registered`, `cancelled`; `speaker`: `pending`, `approved`, `rejected`, `withdrawn`), `speaker_submission_files.status` 6 (`pending`, `active`, `superseded`, `rejected`, `expired`, `deleted`), `outbox_events.status` 4, `email_notifications.status` 5. `speaker_submissions` không có cột trạng thái |
| Trạng thái suy ra không lưu | `effective_status` ∈ `event_cancelled`, `event_completed` cho đăng ký tham dự và đơn (2.3.5, 6.5, 8.7.3, 8.8.1) |
| Mọi mã lỗi dùng trong API (8) và workflow (9) có trong danh mục 12.2 | Có, gồm các mã mới `participation_conflict`, `event_not_open_for_speaker_applications`, `submission_not_pending`, `withdrawal_window_closed`, `speaker_limit_reached`, `speaker_limit_below_approved`, `materials_window_closed`, `upload_not_pending`, `upload_expired`, `upload_limit_reached`; các mã v1.2 bị gỡ chỉ xuất hiện trong ngữ cảnh Hiện trạng v1.2 |
| Mọi FR có endpoint tương ứng | FR-AUTH-01..07 → API-01..07; FR-USER-01..06 → API-08..13, API-18, API-19; FR-EVT-01, 04..07 → API-31..35; FR-EVT-02, 03 → API-14, API-15; FR-EVT-08 → task `complete_past_events`; FR-EVT-10 → API-36; FR-EVT-11 → API-30; FR-REG-01..03 → API-17, API-20, API-18/19; FR-SUB-01..08 → API-21..25, API-38..41; FR-FILE-01..05 → API-26..29, API-42; FR-FILE-06 → task `submission_file_cleanup`; FR-PRG-01 → API-16; FR-NOTI-01..07 → worker, task, API-11..13, API-37, API-47, API-48; FR-ADM-01..07 → API-30..48, task `create_admin` |
| Danh mục endpoint đích và sổ chuyển đổi | 8.2 liệt kê đúng API-01..API-48 và route health; 16.3.5 ánh xạ đủ 45 endpoint v1.2 (`#1`..`#45`) sang giữ, sửa, chuyển sang `/admin/events`, gỡ và thay, gỡ không thay, kèm 8 endpoint mới. Không endpoint v1.2 nào bị coi là còn hiệu lực song song với endpoint thay thế; không có endpoint "deprecated" |
| Mọi ô ❌ của ma trận phân quyền (7.13) có test | TC-AZ-01..08, TC-ROLE-01..05, TC-REV-04, TC-REV-08, TC-FILE-01, TC-FILE-02, TC-PRG-02 (15.3) |
| Không còn quyền Speaker toàn cục ở đích | `Role` có hai biến thể; không policy nào dựa vào quyền sở hữu event; mọi route `/api/v1/admin/*` dùng `RequireAdmin`; `can_manage_events` là policy duy nhất cho ghi event (7.10, ADR-017, ADR-019); cổng tĩnh TC-ROLE-04 |
| Thứ tự khóa (5.6) khớp transaction ở 6.11, 7.10.1 và sơ đồ ở 9 | `events` → `event_participations` → `speaker_submissions` → `speaker_submission_files` → `users` (nhiều dòng theo `id` tăng dần); bỏ qua tầng không cần; `outbox_events` và `email_notifications` chỉ khóa trong transaction riêng của worker; `submission_file_cleanup` chỉ khóa `speaker_submission_files` (`SKIP LOCKED`); bảng v1.2 không bị transaction đích nào khóa |
| Transaction boundary (5.6) khớp sequence diagram (9) | Publish khóa event rồi `users` (actor) `FOR SHARE`, ghi outbox (kèm `fanout_upper_bound`) trong tx, enqueue sau commit; đăng ký tham dự và nộp đơn khóa event trước bản ghi tham gia; duyệt khóa event, bản ghi tham gia, đơn, rồi `users`; mọi lời gọi storage nằm ngoài transaction; mỗi lô fan-out là một tx bắt đầu bằng gia hạn lease có fencing; gửi email ngoài tx |
| Bộ đếm và CHECK | `registered_count` (attendee `registered`) với `ck_events_registered_count_range`; `approved_speaker_count` (speaker `approved`) với `ck_events_approved_speaker_count_range`; đối soát ở 19.3.1 và task `check_registration_counters` |
| Tên bảng, cột, constraint và index giống nhau ở 2.3, 6, 19.2, 16.3 và 15 | `event_participations`, `speaker_submissions`, `speaker_submission_files`, `uq_event_participations_active`, `uq_event_participations_id_type`, `fk_speaker_submissions_participation`, `ck_speaker_submissions_type`, `uq_speaker_submissions_participation`, `ix_speaker_submission_files_submission_created`, `uq_speaker_submission_files_one_active`, `uq_speaker_submission_files_one_pending`, `ck_events_speaker_limit`, `ck_events_deadlines`; DDL đích duy nhất ở 19.2.1, DDL chuyển đổi duy nhất ở 19.2.2 (16.3.3 chỉ dẫn chiếu) |
| Cấu hình tệp khớp giữa 4.5, 8.8, 11.18, 13.4.1 và 15.3.6 | `max_size_bytes` 26214400, trần cứng 104857600, `upload_url_ttl_seconds` 600, `download_url_ttl_seconds` 300, `pending_upload_grace_seconds` 3600 (complete được chấp nhận tới `upload_expires_at + pending_upload_grace_seconds`, sau đó `409 upload_expired`), `max_upload_inits_per_hour` 5, `ended_file_retention_days` 30, cleanup mỗi 10 phút, `cleanup_batch_size` 100 |
| Retry config khớp giữa 10.1, 10.4.7, 13.4 | Không đổi so với v1.2: outbox/email thông báo dùng Loco `max_retries = 0`; `outbox_max_attempts` 6, `email_max_attempts` 5, sweep mỗi phút; `AuthEmailWorker` `max_retries` 3, backoff 30 s |
| Frontend cùng origin | 1.4, 4.1, 4.2, 8.11, 11.9, 13, 14, ADR-024, 18.0 (Q26): Vite SPA do `static` middleware phục vụ, API không CORS; Next.js, host frontend riêng và CORS cho SPA chỉ xuất hiện như giả định đã bỏ |
| Hiện trạng, đích và chuyển đổi tách bạch | Mọi tham chiếu tới `speaker_id`, vai trò `speaker`, `speaker_applications`, `speaker_profiles`, `can_create_event`, `can_manage_event`, `revoke-speaker`, Q2 nằm trong khối Hiện trạng v1.2, khối hoặc bảng Chuyển đổi, hay ADR đã bị thay thế |
| Release cần dừng API và worker | M1, M2, M3, M5 (16.3.8, 14.6, 6.13.4, ADR-023); `harden.sql` chỉ nêu bảng đã tồn tại ở từng phase (M1, M3, M4 ở 19.2.2) |
| Roadmap phủ mọi thay đổi | M1: bảng tham gia, cột event, `speaker_submissions`; M2: quản lý event chỉ Admin, backfill `speaker_id`; M3: đơn trình bày, duyệt, chương trình, chuyển vai trò; M4: `speaker_submission_files`, storage, cleanup; M5: thu hẹp; P6-R rồi tích hợp Phase 6 (16.4, 16.5) |

### 19.5. Tài liệu tham khảo

- Loco documentation: https://loco.rs/docs/
- Loco repository: https://github.com/loco-rs/loco. Mã nguồn đối chiếu ở tag `v1.3.1` (commit `3ddc279`, 2026-11-05) cho hành vi queue/mailer, storage và middleware; bản v1.0 của tài liệu đối chiếu `master` tại commit `0fce092` (2026-11-06)
  - `website/src/content/docs/docs/how-to/choose-queue-backend.md`, `add-worker.md`, `send-email.md`, `jwt-auth.md`, `hash-passwords.md`, `validate-requests.md`, `schedule-jobs.md`, `deploy.md`
  - `website/src/content/docs/docs/reference/configuration.md`, `middleware.md`, `errors.md`, `query-pagination.md`, `schema-dsl.md`, `cli.md`, `hooks.md`
  - `src/bgworker/mod.rs` (`RetryPolicy`, `perform_later*`, `Queue::enqueue_unique`, `register_with_retry_policy`), `src/bgworker/sql.rs` (`handle_failure`, `run_with_heartbeat`), `src/bgworker/pg.rs` (`dequeue`, `retry_job`, `heartbeat`, `enqueue_unique`), `src/app.rs` (`AppContext`), `src/mailer/mod.rs`, `src/mailer/template.rs`, `src/auth/jwt.rs`, `src/boot.rs`, `src/controller/monitoring.rs`, `CHANGELOG.md`
  - `src/storage/mod.rs`, `src/storage/drivers/{mod.rs, aws.rs, mem.rs}`, `src/config/storage.rs` (object storage, F26, F27)
  - `src/controller/middleware/static_assets.rs`, `src/controller/middleware/mod.rs`, `src/controller/middleware/fallback.rs` (phục vụ SPA, F28)
  - `loco-new/base_template/` (starter auth, users migration, config templates)
- SeaORM `QuerySelect` (`lock_exclusive`, `lock_shared`, `lock_with_behavior`): https://docs.rs/sea-orm/latest/sea_orm/query/trait.QuerySelect.html
- Amazon SES SMTP endpoints và cổng: https://docs.aws.amazon.com/ses/latest/dg/smtp-connect.html
- Repository của dự án (đường cơ sở v1.2): `.agents/HANDOFF.md`, `.agents/tasks/phase1..phase6/` (kế hoạch, báo cáo, ghi chú xác minh, review), `migration/src/*`, `src/authz/policies.rs`, `src/services/*`, `src/controllers/*`, `tests/**`
