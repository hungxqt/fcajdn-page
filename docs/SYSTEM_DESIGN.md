# Event Management Platform — System Design

> Tài liệu thiết kế kỹ thuật cho giai đoạn MVP. Backend sử dụng Rust Loco Framework.
> Đây là căn cứ triển khai cho backend, database, API, frontend integration, kiểm thử, security review và deployment.

| Thuộc tính | Giá trị |
|---|---|
| Trạng thái | Draft v1.2, chờ review. v1.1: sửa fan-out, retry/lease, email xác thực, race thu hồi Speaker. v1.2: email worker không tiêu lease khi chờ rate limiter, chặn job email xác thực lỗi thời bằng request generation, làm rõ ngữ nghĩa `fanout_upper_bound`, tách rõ phạm vi test `ForegroundBlocking` và `BackgroundQueue` |
| Ngày | 2026-11-12 |
| Phạm vi | MVP |
| Phiên bản Loco tham chiếu | `loco-rs` 1.3.1 (phát hành 2026-11-05). Hành vi queue/mailer đối chiếu với mã nguồn tại tag `v1.3.1` (commit `3ddc279`) của https://github.com/loco-rs/loco. Bản v1.0 tham chiếu `master` tại commit `0fce092`; các file liên quan không khác về hành vi đã dùng. |
| Thành phần đi kèm Loco 1.3.1 | SeaORM 2.0, Axum 0.8, sqlx 0.9, lettre 0.11, Rust MSRV 1.94 |

**Quy ước trong tài liệu**

- **[Loco]**: tính năng framework cung cấp sẵn, đã được kiểm tra trong tài liệu hoặc mã nguồn Loco 1.3.1.
- **[App]**: thành phần ứng dụng phải tự phát triển.
- **[Verify]**: điểm cần xác minh bằng spike hoặc test trước khi chốt triển khai.
- **[Target]**: mục tiêu thiết kế định lượng, chưa phải cam kết, cần được Product/Ops xác nhận.
- Mọi route trong tài liệu (trừ `/_ping`, `/_health`, `/_readiness`) là **thiết kế đề xuất**, không phải route mặc định của Loco.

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

### 0.1. Repository hiện tại

Workspace `web-source` đang trống, chưa có source code, `Cargo.toml` hay migration. Vì vậy thiết kế này không bị ràng buộc bởi code có sẵn, nhưng bám sát cấu trúc mà `loco new` sinh ra cho template **"Rest API (with DB and user auth)"**.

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

### 0.3. Mâu thuẫn trong tài liệu chính thức

- `docs/reference/cli.md` (mục `jobs retry`) vẫn ghi "There is no automatic retry or backoff in any queue driver". Điều này mâu thuẫn với CHANGELOG 1.3.0 và mã nguồn tag `v1.3.1` (`handle_failure` trong `src/bgworker/sql.rs`). Thiết kế tin theo **mã nguồn**. Hành vi đã được xác minh bằng đọc mã nguồn **và** (từ Phase 1, 2026-11-13) bằng integration test trên `BackgroundQueue` thật với PostgreSQL 17: `queue::retry::tc_queue_retry_01_*` và `tc_authmail_01_*` (V1, mục 0.4). Từ v1.1 của tài liệu, chỉ `AuthEmailWorker` phụ thuộc vào cơ chế này.
- `docs/reference/cli.md` ghi `loco new` sinh `version = "1.1"`. Thiết kế yêu cầu **`loco-rs >= 1.3.0, < 1.4`** vì cần retry (cho `AuthEmailWorker`), unique job và heartbeat/reaper như mô tả ở F3–F5. Sau khi `loco new`, phải kiểm tra và sửa `Cargo.toml`. **Đã xác minh ở Phase 1 (V2):** `loco new` 1.3.1 sinh `loco-rs = { version = "1.3", ... }`; dự án ghim `=1.3.1` (mục 0.4).

### 0.4. Kết quả xác minh Phase 1 (2026-11-13)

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

---

## 1. System Overview

### 1.1. Mục tiêu

Xây dựng nền tảng cho phép tổ chức sự kiện (offline, online, hybrid), quản lý diễn giả (Speaker), cho người dùng đăng ký tham dự và tự động thông báo qua email khi có sự kiện mới. MVP ưu tiên tính đúng đắn của dữ liệu (không vượt sức chứa, không đăng ký trùng, không bỏ sót thông báo), bảo mật và chi phí vận hành thấp.

### 1.2. Phạm vi MVP

| Trong phạm vi | Ngoài phạm vi MVP |
|---|---|
| Đăng ký, đăng nhập email + mật khẩu, xác minh email, quên mật khẩu | OAuth/SSO, magic link, 2FA/MFA |
| Hồ sơ cá nhân (xem, sửa tên, đổi mật khẩu) | Đổi email, xóa tài khoản theo yêu cầu (GDPR), avatar/upload file |
| Đơn đăng ký Speaker, Admin duyệt/từ chối, thu hồi quyền Speaker | Nhiều speaker cho một event, đồng tổ chức |
| CRUD event, publish, cancel, tự động `completed` | Vé có phí, thanh toán, mã giảm giá, waitlist, check-in, recurring event |
| Đăng ký/hủy đăng ký tham dự, kiểm soát sức chứa | Đăng ký hộ, đăng ký nhóm, câu hỏi tùy biến khi đăng ký |
| Email thông báo khi event được publish, tùy chọn nhận email, theo dõi trạng thái gửi, retry | Email xác nhận đăng ký, nhắc lịch, thông báo thay đổi/hủy (chỉ chuẩn bị điểm mở rộng) |
| Admin: quản lý user, đơn Speaker, event, email lỗi | Dashboard analytics, audit log riêng, đa ngôn ngữ email |
| REST JSON API `/api/v1` cho frontend độc lập | GraphQL, WebSocket, mobile push |

### 1.3. Nhóm người dùng

| Actor | Mô tả |
|---|---|
| **Guest** | Chưa đăng nhập. Xem danh sách và chi tiết event công khai, hồ sơ speaker công khai, đăng ký tài khoản. |
| **User** (`role = user`) | Đã đăng nhập và xác minh email. Đăng ký tham dự, quản lý hồ sơ, tùy chọn email, gửi đơn Speaker. |
| **Speaker** (`role = speaker`) | User được Admin duyệt. Có thêm quyền tạo và quản lý event mà mình phụ trách. |
| **Admin** (`role = admin`) | Vận hành hệ thống: duyệt Speaker, quản lý mọi event và user, xử lý email lỗi. |
| **System** | Worker, scheduler: fan-out thông báo, gửi email, đánh dấu event kết thúc. |

### 1.4. Ranh giới hệ thống

- **Bên trong**: Loco API server, Loco worker/scheduler, PostgreSQL (dữ liệu nghiệp vụ + job queue).
- **Bên ngoài**: Frontend React/Next.js (triển khai độc lập, chỉ giao tiếp qua REST), SMTP provider hoặc Amazon SES (qua SMTP interface), reverse proxy/load balancer, DNS/TLS.
- Backend không render HTML cho người dùng cuối (trừ HTML email). Link trong email trỏ tới **frontend** (`FRONTEND_URL`), frontend gọi API.

### 1.5. Giả định nghiệp vụ chính

Danh sách đầy đủ ở [mục 18](#18-assumptions--open-questions). Các giả định dưới đây là **phương án mặc định của thiết kế**; A2, A4, A16 và Q3 đã được xác nhận ngày 2026-11-12 (18.0), các giả định còn lại chưa được Product xác nhận. Các giả định ảnh hưởng nhiều nhất:

- A1. Đăng nhập yêu cầu email đã xác minh.
- A2. Mỗi event có **một** speaker phụ trách. Speaker tự publish event của mình, không cần Admin duyệt event (Q2).
- A3. Event chỉ publish **một lần**. Không có "unpublish". Event đã publish chỉ có thể cancel hoặc completed.
- A4. Yêu cầu gốc quy định chỉ gửi thông báo cho người dùng **đã đồng ý** nhận loại email tương ứng. Thiết kế hiện thực bằng preference `event_published` dạng opt-in, mặc định tắt, bật qua checkbox khi đăng ký hoặc trang cài đặt. Cách thu thập đồng ý và giá trị mặc định chờ Product (Q27).
- A5. Hủy đăng ký được phép tới `cancellation_deadline` của event, mặc định là `starts_at`.
- A6. Quyền Admin chỉ cấp qua CLI task, không cấp qua API.
- A16. Phạm vi người nhận của một lần publish được giới hạn theo **ID**: user có `id <= fanout_upper_bound`, với `fanout_upper_bound` là `max(users.id)` mà transaction publish nhìn thấy. Đây là giới hạn ID, **không** phải ranh giới "đã commit trước publish". Điều kiện nhận được đánh giá khi fan-out xét tới user và kiểm tra lại ngay trước khi gửi (10.5.1, Q28, Q29).

### 1.6. Quyết định kiến trúc quan trọng

| Quyết định | Tóm tắt | ADR |
|---|---|---|
| Framework | Loco 1.3.x trên Axum, theo convention Loco | ADR-001 |
| Kiến trúc | Modular monolith, một binary, hai loại process (API, worker+scheduler) | ADR-002 |
| Database | PostgreSQL là nguồn sự thật duy nhất, cũng là job queue | ADR-003, ADR-005 |
| ORM | SeaORM 2.0 (đi kèm Loco) | ADR-004 |
| Email | Gửi bất đồng bộ qua worker; SMTP/SES qua Loco mailer | ADR-006 |
| Phân quyền | RBAC 3 vai trò + policy theo quyền sở hữu tài nguyên | ADR-007 |
| Nhất quán publish và thông báo | Transactional outbox trong PostgreSQL | ADR-008 |
| Lịch retry, số lần thử, lease | Database (bảng app) là nguồn thẩm quyền; Loco queue chỉ thực thi job; scheduler sweep enqueue việc đến hạn | ADR-013 |
| Fan-out | Keyset pagination theo `user_id`, checkpoint bền vững, lease có fencing token | ADR-015 |
| Email xác minh / reset | `AuthEmailWorker` của app: phát hành token khi gửi, chặn job lỗi thời bằng request generation, không đưa token vào payload job, retry của Loco | ADR-014 |
| Email thông báo | Chờ hạn mức trước claim, revalidate lease trước SMTP | ADR-016 |
| Kiểm tra quyền Speaker | Trong transaction, khóa dòng `users` `FOR SHARE`, thứ tự khóa thống nhất | ADR-007 |
| Capacity | Khóa dòng event (`SELECT ... FOR UPDATE`) + bộ đếm + CHECK constraint | ADR-011 |
| Token | JWT Bearer, kiểm tra user trong DB mỗi request, thu hồi bằng `token_version` | ADR-012 |
| Không dùng | Redis, Kafka, RabbitMQ, Kubernetes, microservices trong MVP | ADR-009, ADR-010 |

---

## 2. Functional Requirements

Mỗi yêu cầu có mã `FR-<MODULE>-<số>` để truy vết sang API (mục 8), workflow (mục 9) và test (mục 15). Mã lỗi (`error`) được định nghĩa ở [mục 12.2](#122-danh-mục-mã-lỗi).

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

### 2.2. User Management

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-USER-01 | Xem hồ sơ của mình | User | JWT | — | Thông tin user, vai trò, trạng thái | `unauthorized` |
| FR-USER-02 | Cập nhật hồ sơ | User | `name` | Chỉ sửa `name`. Email không đổi trong MVP. | `200` | `validation_failed` |
| FR-USER-03 | Đổi mật khẩu | User | `current_password`, `new_password` | `current_password` đúng. Mật khẩu mới khác mật khẩu cũ. Trong transaction khóa user: tăng `token_version`, tăng `password_reset_generation` và xóa reset token đang có (yêu cầu reset cũ bị thu hồi), cấp JWT mới. | `200` + JWT mới | `invalid_credentials`, `validation_failed` |
| FR-USER-04 | Xem/cập nhật tùy chọn email | User | Danh sách `{type, email_enabled}` | Chỉ các loại trong danh mục. Ghi `consented_at` khi bật. | `200` | `validation_failed` |
| FR-USER-05 | Hủy nhận email qua link | Guest | `token` trong link email | Token HMAC hợp lệ, xác định user và loại thông báo. Idempotent. | `200` | `invalid_token` |
| FR-USER-06 | Xem lịch sử đăng ký | User | Bộ lọc, phân trang | Chỉ đăng ký của chính mình. | Danh sách có phân trang | — |

### 2.3. Speaker Management

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-SPK-01 | Gửi đơn Speaker | User | `headline`, `bio`, `expertise[]`, `links[]`, `motivation` | Người gửi `role=user`. Không có đơn `pending` khác (bảo đảm bằng partial unique index). Đơn bị từ chối trước đó không cản trở gửi đơn mới. | `201`, đơn `pending` | `already_speaker`, `application_already_pending`, `validation_failed` |
| FR-SPK-02 | Xem đơn của mình | User | — | Chỉ đơn của chính mình. | Danh sách/chi tiết đơn kèm `status`, `review_note` | `not_found` |
| FR-SPK-03 | Danh sách đơn chờ duyệt | Admin | Lọc `status`, phân trang | — | Danh sách | `forbidden` |
| FR-SPK-04 | Duyệt đơn | Admin | `note` (tùy chọn) | Đơn đang `pending`. Người nộp đang `active` và `role=user`. Trong **một transaction**: đơn → `approved`, user `role → speaker`, tạo hoặc cập nhật `speaker_profiles` từ nội dung đơn. Lặp lại "approve" trên đơn đã `approved` trả `200`, không có tác dụng phụ. | `200` | `application_not_pending`, `applicant_not_active` |
| FR-SPK-05 | Từ chối đơn | Admin | `note` (bắt buộc, 1–1000 ký tự) | Đơn đang `pending`. Lặp lại trên đơn đã `rejected` trả `200`. | `200` | `application_not_pending`, `validation_failed` |
| FR-SPK-06 | Thu hồi quyền Speaker | Admin | `reason` | User đang `role=speaker`. Transaction khóa dòng user `FOR UPDATE`, rồi `role → user`, tăng `token_version`. Thu hồi tuần tự hóa với mọi transaction tạo/sửa/publish event đang giữ khóa `FOR SHARE` trên user đó (7.10): thao tác nào commit trước thì có hiệu lực trước. Event hiện có không bị tự động hủy hay chuyển giao; từ thời điểm commit, user không còn là Owner và chỉ Admin quản lý được các event đó. `speaker_profiles` được giữ để hiển thị lịch sử. | `200` | `invalid_state_transition` |
| FR-SPK-07 | Xem/sửa hồ sơ Speaker của mình | Speaker | `headline`, `bio`, `expertise`, `links` | Chỉ hồ sơ của mình. | `200` | `forbidden`, `validation_failed` |
| FR-SPK-08 | Xem hồ sơ Speaker công khai | Guest | `user_id` (pid) | Chỉ user hiện là speaker, hoặc từng là speaker của một event không ở `draft`. | Hồ sơ công khai | `not_found` |

Ba khái niệm cần phân biệt:

| Khái niệm | Lưu ở đâu | Giá trị |
|---|---|---|
| Trạng thái **đơn** Speaker | `speaker_applications.status` | `pending`, `approved`, `rejected` |
| **Quyền** Speaker hiện tại | `users.role` | `speaker` nghĩa là đang có quyền |
| **Hồ sơ** Speaker công khai | `speaker_profiles` | Tồn tại kể cả khi quyền đã bị thu hồi |

Bất biến liên quan:

- Không có hai đơn `pending` của cùng user (`uq_speaker_applications_one_pending`).
- `users.role = speaker` ⇒ có dòng `speaker_profiles` (duyệt đơn ghi cả hai trong một transaction; truy vấn đối soát 19.3).
- Một thao tác của Speaker trên event chỉ commit được nếu, **tại thời điểm giữ khóa trong transaction đó**, user vẫn `role=speaker` và `status=active` (7.10).

### 2.4. Event Management

#### 2.4.1. Create Event và Publish Event là hai use case tách biệt

| | Create Event (FR-EVT-01) | Publish Event (FR-EVT-06) |
|---|---|---|
| Kết quả | Event `draft`, chỉ Owner/Admin thấy | Event `published`, công khai, nhận đăng ký |
| Ghi outbox | Không | Có, trong cùng transaction với đổi trạng thái |
| Gửi email | **Không** | Có, bất đồng bộ qua outbox |
| Lặp lại | Mỗi lần tạo một event mới | Lần thứ hai trở đi trả `200`, không có tác dụng phụ |

Lý do không gửi email khi tạo draft:

1. Draft thường chưa đủ thông tin (chưa có speaker, địa điểm, sức chứa cuối cùng); email gửi đi không thu hồi được.
2. Draft không công khai và không nhận đăng ký: link trong email sẽ trả `404` cho người nhận.
3. Draft có thể bị xóa (FR-EVT-05); thông báo cho một event không tồn tại là sai.
4. Yêu cầu gốc cấm gửi email khi event đang ở trạng thái nháp.

**Bước kích hoạt thông báo** là commit của transaction publish: transaction đó vừa đổi `events.status` sang `published` vừa ghi đúng một dòng `outbox_events` (`dedupe_key = 'event.published:<event_id>'`). Mọi email về sau đều bắt nguồn từ dòng outbox này.

**Publish thành công nhưng enqueue thất bại**: transaction đã commit nên event ở trạng thái `published`, dòng outbox ở `pending`, API trả `200`. Việc enqueue job sau commit chỉ là đường nhanh; `outbox_sweep` sẽ enqueue dòng outbox trong vòng một chu kỳ scheduler (10.4). Không có trạng thái event trung gian kiểu "published nhưng chưa thông báo"; tiến độ thông báo xem qua `notification-summary` (#43).

Hai câu hỏi thuộc quyền Product, thiết kế chỉ chọn phương án mặc định:

- Speaker tự publish hay cần Admin duyệt: mặc định **tự publish** (A2, Q2).
- Cách thu thập đồng ý nhận email: yêu cầu gốc bắt buộc có đồng ý; mặc định là opt-in tường minh (A4, Q27).

#### 2.4.2. Vòng đời event

```mermaid
stateDiagram-v2
    [*] --> draft: create
    draft --> published: publish (owner hoặc admin)
    draft --> [*]: delete (hard delete)
    published --> cancelled: cancel (owner hoặc admin)
    published --> completed: scheduler khi ends_at < now
    cancelled --> [*]
    completed --> [*]
```

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-EVT-01 | Tạo event | Speaker, Admin | `title`, `description`, `starts_at`, `ends_at`, `timezone`, `location`, `capacity`, `registration_closes_at?`, `cancellation_deadline?`, `speaker_id?` (Admin) | Speaker: `speaker_id` luôn là chính mình, gửi `speaker_id` khác thì lỗi. Admin: `speaker_id` tùy chọn, nếu có phải là user `role=speaker`, `status=active`. Role của actor (và của `speaker_id` nếu có) được kiểm tra **trong transaction insert**, trên dòng `users` khóa `FOR SHARE`. `starts_at > now`, `ends_at > starts_at`. `capacity` 1–100000. `registration_closes_at`, `cancellation_deadline` nếu có phải `<= starts_at`. Location hợp lệ theo `type`. Không ghi outbox, không gửi email. | `201`, event `draft` | `forbidden`, `validation_failed` |
| FR-EVT-02 | Xem danh sách event công khai | Guest | Lọc, sắp xếp, phân trang | Không bao giờ trả `draft`. Mặc định `status=published` và `starts_at >= now`. | Danh sách | `validation_failed` |
| FR-EVT-03 | Xem chi tiết event | Guest | `event_id` | `draft` chỉ hiện với owner/Admin, người khác nhận `404`. `online_url` chỉ hiện với người đã đăng ký, owner, Admin. | Chi tiết | `not_found` |
| FR-EVT-04 | Cập nhật event | Owner, Admin | Các trường được phép | `draft`: sửa mọi trường. `published`: sửa nội dung, thời gian, địa điểm, `capacity` (không thấp hơn `registered_count`), các mốc thời hạn; Speaker không được đổi `speaker_id`. `cancelled`/`completed`: không sửa. Khóa event `FOR UPDATE` rồi khóa user liên quan `FOR SHARE` và kiểm tra quyền trong transaction (7.10). | `200` | `forbidden`, `not_found`, `invalid_state_transition`, `capacity_below_registrations`, `validation_failed` |
| FR-EVT-05 | Xóa event | Owner, Admin | `event_id` | Chỉ `draft` (draft không thể có đăng ký). Hard delete. Kiểm tra quyền trong transaction như FR-EVT-04. | `204` | `invalid_state_transition` |
| FR-EVT-06 | Publish event | Owner, Admin | `event_id` | Từ `draft`. Có `speaker_id`, speaker đang `role=speaker` và `active`. Quyền của actor và tư cách của speaker được kiểm tra **sau khi** khóa event `FOR UPDATE` và khóa các dòng `users` liên quan `FOR SHARE` trong cùng transaction. `starts_at > now`. Mốc đóng đăng ký (nếu có) `> now`. Trong **cùng transaction**: cập nhật trạng thái và ghi `outbox_events` (`event.published`, kèm `fanout_upper_bound`). Publish lại event đã `published` trả `200`, không ghi outbox mới. Enqueue sau commit lỗi không đổi kết quả (2.4.1). | `200` | `forbidden`, `invalid_state_transition`, `validation_failed` |
| FR-EVT-07 | Hủy event | Owner, Admin | `reason` (1–1000 ký tự) | Từ `published`. Hủy lại event đã `cancelled` trả `200`. Đăng ký giữ nguyên trạng thái; trạng thái hiệu lực suy ra từ event. Kiểm tra quyền trong transaction như FR-EVT-04. | `200` | `invalid_state_transition` |
| FR-EVT-08 | Tự động hoàn tất | System | — | `published` và `ends_at < now` → `completed`. | — | — |
| FR-EVT-09 | Danh sách event của tôi | Speaker | Lọc, phân trang | Event có `speaker_id = actor`, mọi trạng thái. | Danh sách | — |
| FR-EVT-10 | Danh sách người tham dự | Owner, Admin | Phân trang | Speaker thấy tên và thời điểm đăng ký. Admin thấy thêm email. | Danh sách | `forbidden`, `not_found` |

"Owner" của event là speaker có `events.speaker_id = actor.id` **và** hiện đang có `role=speaker`. `created_by` chỉ dùng để audit.

### 2.5. Event Registration

| Mã | Chức năng | Actor | Đầu vào | Quy tắc nghiệp vụ | Kết quả | Lỗi / ngoại lệ |
|---|---|---|---|---|---|---|
| FR-REG-01 | Đăng ký tham dự | User (mọi vai trò, đã xác minh, `active`) | `event_id` | Event `published`. `now < coalesce(registration_closes_at, starts_at)`. Chưa có đăng ký `registered`. `registered_count < capacity`. Đăng ký đã hủy trước đó được kích hoạt lại (cùng một dòng). Toàn bộ kiểm tra và ghi trong một transaction có khóa dòng event. | `201` + registration | `not_found` (draft hoặc không tồn tại), `event_not_open_for_registration`, `already_registered`, `event_full`, `service_unavailable` (lock timeout) |
| FR-REG-02 | Hủy đăng ký | Chủ đăng ký | `registration_id` | Đăng ký thuộc về actor (nếu không: `404`). Event `published`. `now < coalesce(cancellation_deadline, starts_at)`. Đã hủy rồi thì trả `200`. Giảm `registered_count` trong cùng transaction. | `200` | `not_found`, `cancellation_window_closed`, `event_not_open_for_registration` |
| FR-REG-03 | Lịch sử đăng ký | User | `status`, `time` (`upcoming` / `past` / `all`), phân trang | Chỉ của chính mình. Kèm trạng thái event. | Danh sách | — |

### 2.6. Email Notifications

| Mã | Chức năng | Actor | Quy tắc nghiệp vụ |
|---|---|---|---|
| FR-NOTI-01 | Thông báo khi event được publish | System | Kích hoạt bởi `outbox_events` loại `event.published`, chỉ được ghi khi transaction publish commit. Không bao giờ gửi cho event `draft`. |
| FR-NOTI-02 | Chọn người nhận | System | Phạm vi theo ID: user có `id <= fanout_upper_bound` (`max(users.id)` mà transaction publish nhìn thấy; là giới hạn ID, không phải snapshot theo thứ tự commit). Trong phạm vi đó, nhận nếu tại thời điểm fan-out xét tới user: `status=active`, đã xác minh email, preference `event_published` có `email_enabled=true` (A4, A16, 10.5.1). |
| FR-NOTI-03 | Chống gửi trùng | System | Mỗi cặp (loại thông báo, event, user) có đúng một bản ghi `email_notifications` (unique `dedupe_key`). Worker chỉ gửi khi giành được lease hợp lệ của bản ghi. |
| FR-NOTI-04 | Kiểm tra lại trước khi gửi | System | Ngay trước khi gửi: event vẫn `published`, user vẫn `active` và vẫn bật preference. Nếu không: `skipped` kèm lý do. |
| FR-NOTI-05 | Retry | System | Lỗi tạm thời được thử lại theo exponential backoff có giới hạn, tối đa 5 lần thử tính cả lần đầu (cấu hình được). Lịch retry và số lần thử lưu trong DB (10.4). Lỗi vĩnh viễn không retry. |
| FR-NOTI-06 | Theo dõi và xử lý lỗi | Admin | Xem email `failed`, xem lý do, retry thủ công. Xem tổng hợp trạng thái theo event. |
| FR-NOTI-07 | Hủy nhận | User/Guest | Mỗi email có link hủy nhận loại thông báo đó. |

### 2.7. Administration

| Mã | Chức năng | Quy tắc nghiệp vụ |
|---|---|---|
| FR-ADM-01 | Danh sách/chi tiết user | Lọc theo `role`, `status`, tìm theo email/tên. |
| FR-ADM-02 | Khóa tài khoản (`suspend`) | Không áp dụng cho chính mình hoặc tài khoản `admin`. Ghi lý do. Tăng `token_version`, tăng `password_reset_generation` và xóa reset token (job reset còn chờ không được phát hành token, kể cả sau khi mở khóa). |
| FR-ADM-03 | Mở khóa (`reactivate`) | Từ `suspended` về `active`. |
| FR-ADM-04 | Quản lý mọi event | Như owner với mọi event, kể cả gán lại speaker. |
| FR-ADM-05 | Quản lý email lỗi | Xem danh sách, retry từng bản ghi `failed`. |
| FR-ADM-06 | Tạo Admin | Chỉ qua CLI task `create_admin` trên server, không có API. |

---

## 3. Non-Functional Requirements

Các con số dưới đây là **[Target]**: mục tiêu thiết kế cần Product/Ops xác nhận, đặc biệt sau khi có ước lượng tải thực tế (xem Q1 mục 18).

### 3.1. Security

- Mật khẩu băm Argon2id ([Loco] `hash_password`). Không lưu, không log plaintext.
- Token xác minh email, reset mật khẩu lưu dưới dạng SHA-256 hash; token gốc chỉ xuất hiện trong email.
- Mọi API trừ nhóm public yêu cầu JWT hợp lệ, user tồn tại, `status=active`, `token_version` khớp.
- Authorization kiểm tra ở service layer cho từng tài nguyên, chống BOLA.
- TLS bắt buộc ở mọi kết nối public; kết nối DB và SMTP dùng TLS ở production.
- Secret chỉ đến từ biến môi trường hoặc secret manager.
- Chi tiết tại [mục 11](#11-security-architecture).

### 3.2. Performance

| Chỉ số | [Target] |
|---|---|
| p95 latency API đọc (danh sách, chi tiết event) | < 300 ms ở tải dự kiến |
| p95 latency đăng ký tham dự | < 500 ms, kể cả khi tranh chấp suất trên một event |
| Thời gian từ publish đến khi job fan-out bắt đầu | < 5 giây khi enqueue tức thì thành công; < 2 phút khi phải nhờ `outbox_sweep` (chu kỳ 1 phút + thời gian khởi động subprocess của scheduler) |
| Độ trễ giữa hai lần thử lại | `backoff` tính theo 10.4 cộng tối đa một chu kỳ sweep (≤ 60 giây) |
| Tốc độ gửi email | Bị giới hạn bởi quota provider (SES sandbox/production) và `num_workers`; cấu hình được |

Các biện pháp: index theo truy vấn chính (mục 6), phân trang bắt buộc, transaction ngắn, không gọi mạng ngoài trong transaction.

### 3.3. Scalability

- API stateless (JWT), có thể chạy nhiều instance sau load balancer.
- Worker scale bằng `queue.num_workers` và số process; Postgres queue dùng `FOR UPDATE SKIP LOCKED` cho dequeue đồng thời [Loco].
- Giới hạn đã biết: (1) đăng ký trên **một** event được tuần tự hóa bởi khóa dòng; (2) PostgreSQL là điểm nghẽn chung cho dữ liệu và queue. Ngưỡng cần chuyển hướng ghi trong ADR-009, ADR-010, ADR-011.

### 3.4. Reliability

- Không mất yêu cầu thông báo khi publish đã commit, với điều kiện database còn nguyên và worker/scheduler hoạt động trở lại (outbox + sweep).
- Không vượt sức chứa, không đăng ký trùng (bảo đảm ở tầng DB bằng khóa, unique, CHECK).
- Email: **at-least-once** ở mức nỗ lực, có chống trùng ở tầng ứng dụng. Không cam kết exactly-once (xem 10.8).
- Mọi việc bất đồng bộ có trạng thái trong DB được phục hồi bằng lease hết hạn + scheduler sweep, không phụ thuộc vào retry hay reaper của Loco. Số lần thử có giới hạn, kể cả khi worker chết giữa chừng (10.4).
- Email xác minh/reset là best-effort có retry giới hạn; người dùng luôn có đường tự phục hồi ("gửi lại") (7.2, ADR-014).

### 3.5. Availability

- [Target] 99.5% theo tháng cho API (chưa phải SLA).
- Graceful shutdown: Loco `serve` mặc định có graceful shutdown [Loco]; worker dừng nhận job mới khi nhận tín hiệu.
- Email provider lỗi không làm API lỗi, vì gửi email nằm ngoài request.
- Database là single point of failure trong MVP. Giảm thiểu bằng managed PostgreSQL có backup và PITR; Multi-AZ là quyết định chi phí (Q8).

### 3.6. Maintainability

- Theo convention thư mục của Loco, thêm `services/` và `authz/` cho business logic.
- Không có repository layer chung; SeaORM entity + model method là đủ (ADR-004).
- Lint: `cargo clippy -D warnings`, `cargo fmt --check` trong CI.
- Migration chỉ tiến, có `down` cho môi trường dev.

### 3.7. Observability

- Log có cấu trúc qua `tracing` của Loco, format `json` ở production [Loco].
- `x-request-id` cho mỗi request [Loco `request_id`], xuất hiện trong log và được trả về client.
- Log worker kèm `job_id`, `email_notification_id`, `attempt`.
- Chỉ số vận hành MVP lấy từ DB (số email `failed`, tuổi của outbox `pending`, số job `queued` trong `pg_loco_queue`) qua endpoint admin và truy vấn giám sát. Prometheus/OpenTelemetry để sau (không có sẵn trong Loco, cần thêm crate).

### 3.8. Data Integrity

- Ràng buộc nghiệp vụ quan trọng được bảo vệ ở **cả hai tầng**: service kiểm tra để trả lỗi rõ ràng; DB có FK, UNIQUE, CHECK để chặn trường hợp lọt.
- Mọi timestamp là `timestamptz`, lưu UTC.
- Không xóa cứng dữ liệu có giá trị lịch sử (đơn Speaker, đăng ký, event đã publish).

### 3.9. Backup and Recovery

| Mục | [Target] |
|---|---|
| RPO | ≤ 5 phút với PITR của managed PostgreSQL; ≤ 24 giờ nếu chỉ có snapshot hằng ngày |
| RTO | ≤ 4 giờ |
| Lưu giữ backup | 14 ngày |
| Diễn tập khôi phục | Mỗi quý, khôi phục ra môi trường tách biệt và chạy smoke test |

Job queue nằm trong cùng database nên được backup cùng lúc. Sau khi khôi phục về một thời điểm cũ, chạy sweep để enqueue lại outbox/email chưa hoàn tất (xem 12.5).


---

## 4. System Architecture

### 4.1. System Context Diagram

```mermaid
flowchart LR
    people["Guest / User / Speaker / Admin<br/>(trình duyệt)"]
    fe["Frontend<br/>React hoặc Next.js<br/>(triển khai độc lập)"]
    sys["Event Management Platform<br/>Loco backend + PostgreSQL"]
    mail["SMTP provider<br/>hoặc Amazon SES (SMTP interface)"]
    inbox["Hộp thư người nhận"]
    ops["Operator<br/>CLI: migrate, create_admin, jobs"]

    people --> fe
    fe -->|"REST JSON /api/v1 qua HTTPS"| sys
    sys -->|"SMTP qua TLS"| mail
    mail --> inbox
    inbox -->|"link xác minh, reset, event"| fe
    ops -->|"SSH hoặc one-off container"| sys
```

| Hệ thống | Trách nhiệm | Giao tiếp |
|---|---|---|
| Frontend | UI, giữ JWT theo khuyến nghị ở 11.2, gọi API, xử lý link từ email (`/verify-email`, `/reset-password`, `/unsubscribe`) | HTTPS, JSON, header `Authorization: Bearer` |
| Backend | Toàn bộ nghiệp vụ, phân quyền, lưu trữ, gửi email | — |
| Email provider | Nhận email qua SMTP và chuyển phát | SMTP + STARTTLS (587) hoặc implicit TLS (465) |
| Operator | Migrate DB, tạo admin, xử lý job thủ công | Binary `<app>-cli` |

### 4.2. Container Architecture Diagram

```mermaid
flowchart TB
    browser["Browser"]

    subgraph edge["Edge"]
        static["Static hosting / CDN<br/>build của frontend"]
        proxy["Reverse proxy hoặc managed LB<br/>TLS termination, IP rate limit"]
    end

    subgraph backend["Backend: một Docker image, một binary"]
        api["API process<br/>app-cli start"]
        worker["Worker + Scheduler process<br/>app-cli start --worker --scheduler"]
    end

    pg[("PostgreSQL<br/>bảng nghiệp vụ, outbox_events,<br/>email_notifications, pg_loco_queue")]
    smtp["SMTP / Amazon SES"]

    browser -->|"HTTPS"| static
    browser -->|"HTTPS /api/v1"| proxy
    proxy -->|"HTTP nội bộ"| api
    api -->|"SeaORM pool: đọc/ghi nghiệp vụ"| pg
    api -->|"sqlx queue pool: enqueue job"| pg
    worker -->|"sqlx queue pool: dequeue FOR UPDATE SKIP LOCKED"| pg
    worker -->|"SeaORM pool: đọc/ghi nghiệp vụ"| pg
    worker -->|"SMTP TLS"| smtp
```

| Container | Trách nhiệm | Ghi chú |
|---|---|---|
| Frontend | Giao diện người dùng | Không nằm trong repo backend. Gọi API khác origin, cần CORS. |
| Reverse proxy / LB | TLS, chuyển tiếp, giới hạn tốc độ theo IP, giới hạn kích thước body | Nginx/Caddy trên VM hoặc LB của cloud. Loco có `cargo loco generate deployment nginx` [Loco]. |
| API process | Nhận HTTP, xác thực, phân quyền, chạy use case, ghi outbox, enqueue job sau commit | Stateless, scale ngang. |
| Worker + Scheduler process | Chạy job trong `pg_loco_queue`; scheduler chạy task định kỳ (sweep, complete event) | Chạy **một** bản sao scheduler (xem 14.4). |
| PostgreSQL | Nguồn sự thật duy nhất, kiêm job queue | Managed service khuyến nghị cho production. |
| SMTP/SES | Chuyển phát email | Hệ thống chỉ biết "provider đã chấp nhận" (SMTP 250). |

### 4.3. Component Diagram (backend)

```mermaid
flowchart TB
    subgraph http["HTTP layer"]
        mw["Middleware [Loco]<br/>request_id, logger, cors, limit_payload,<br/>timeout_request, catch_panic, secure_headers"]
        ext["Extractors [App]<br/>CurrentUser, OptionalUser, ValidJson, ValidQuery"]
        ctrl["controllers/* [App]<br/>auth, me, events, registrations,<br/>speakers, notification_preferences, admin/*"]
        views["views/* [App]<br/>response DTO"]
    end

    subgraph domain["Business layer [App]"]
        authz["authz<br/>Role, Actor, policies"]
        s_id["services::identity"]
        s_spk["services::speakers"]
        s_evt["services::events"]
        s_reg["services::registrations"]
        s_noti["services::notifications"]
        s_out["services::outbox"]
    end

    subgraph persistence["Persistence"]
        models["models/* [App]<br/>finder, validation, ActiveModelBehavior"]
        entities["models/_entities/* [Loco generated]<br/>SeaORM entities"]
    end

    subgraph async["Async layer"]
        workers["workers/* [App]<br/>AuthEmailWorker, OutboxDispatchWorker,<br/>SendEmailNotificationWorker"]
        tasks["tasks/* [App]<br/>outbox_sweep, email_notification_sweep,<br/>complete_past_events, purge_history, create_admin"]
        mailers["mailers/* [App trên Loco Mailer]<br/>AuthMailer, EventNotificationMailer"]
    end

    mw --> ext --> ctrl
    ctrl --> views
    ctrl --> s_id & s_spk & s_evt & s_reg & s_noti
    s_id & s_spk & s_evt & s_reg & s_noti --> authz
    s_id & s_spk & s_evt & s_reg & s_noti & s_out --> models
    models --> entities
    s_evt --> s_out
    s_noti --> s_evt
    s_id --> mailers
    s_noti --> mailers
    workers --> s_out
    workers --> s_noti
    tasks --> s_out
    tasks --> s_noti
    tasks --> s_evt
```

### 4.4. Trách nhiệm và giao tiếp

| Thành phần | Trách nhiệm | Không được làm |
|---|---|---|
| Middleware | Cross-cutting: request id, log, CORS, giới hạn body, timeout, bắt panic | Chứa logic nghiệp vụ |
| Extractors | Parse JWT, nạp user, kiểm tra `status` và `token_version`, parse + validate JSON/query | Kiểm tra quyền trên tài nguyên cụ thể |
| Controllers | Ánh xạ HTTP ↔ use case: lấy actor, DTO đầu vào, gọi service, chọn status code, render view | Mở transaction, truy vấn DB trực tiếp, enqueue job |
| Services | Use case: phân quyền theo tài nguyên, quy tắc nghiệp vụ, transaction, ghi outbox, enqueue sau commit | Phụ thuộc kiểu HTTP (Axum `Request`, `Json`) |
| authz | Hàm thuần: `Actor` + tài nguyên → cho phép/từ chối | Truy vấn DB |
| Models | Truy vấn theo entity, validation cấp dòng, chuyển đổi trạng thái đơn giản | Gọi service khác, gửi email |
| Workers | Nhận job, gọi service tương ứng, phân loại lỗi để retry | Chứa quy tắc nghiệp vụ trùng lặp với service |
| Tasks | Entry point cho scheduler/CLI, gọi service | — |
| Mailers | Render template, tạo `Email` | Quyết định ai nhận email |

Giao tiếp giữa các module là **gọi hàm trong cùng process**. Không có event bus nội bộ. Giao tiếp bất đồng bộ duy nhất đi qua bảng `outbox_events` và `pg_loco_queue`.

---

## 5. Backend Architecture

### 5.1. Cấu trúc thư mục

Khởi tạo bằng `loco new` với template "Rest API (with DB and user auth)", DB `postgres`, background `queue-postgres`, assets `none` (xem Phase 1). Cấu trúc sau là cấu trúc sinh ra + phần bổ sung (đánh dấu `[App]`).

```text
event-platform/
├── Cargo.toml
├── config/
│   ├── development.yaml
│   ├── test.yaml
│   └── production.yaml
├── migration/
│   └── src/
│       ├── lib.rs
│       ├── m20220101_000001_users.rs                  # starter
│       ├── m20261201_000001_extend_users.rs           # [App]
│       ├── m20261201_000002_speaker_applications.rs   # [App]
│       ├── m20261201_000003_speaker_profiles.rs       # [App]
│       ├── m20261201_000004_events.rs                 # [App]
│       ├── m20261201_000005_event_registrations.rs    # [App]
│       ├── m20261201_000006_notification_preferences.rs # [App]
│       ├── m20261201_000007_outbox_events.rs          # [App]
│       └── m20261201_000008_email_notifications.rs    # [App]
├── src/
│   ├── app.rs                 # Hooks: routes, connect_workers, register_tasks, middlewares
│   ├── lib.rs
│   ├── bin/main.rs
│   ├── settings.rs            # [App] struct typed cho `settings:` trong config
│   ├── errors.rs              # [App] AppError + ánh xạ sang loco_rs::Error
│   ├── authz/                 # [App]
│   │   ├── mod.rs             # Role, Actor
│   │   └── policies.rs        # can_manage_event, can_view_event, ...
│   ├── extractors/            # [App]
│   │   ├── current_user.rs    # CurrentUser, OptionalUser, RequireAdmin
│   │   └── valid_json.rs      # ValidJson<T>, ValidQuery<T>
│   ├── controllers/
│   │   ├── mod.rs
│   │   ├── auth.rs            # starter, sửa prefix và quy tắc
│   │   ├── me.rs              # [App] hồ sơ, đổi mật khẩu, my registrations, my events
│   │   ├── speaker_applications.rs  # [App] /me/speaker-applications
│   │   ├── speakers.rs        # [App] hồ sơ công khai, /me/speaker-profile
│   │   ├── events.rs          # [App]
│   │   ├── registrations.rs   # [App]
│   │   ├── notification_preferences.rs # [App]
│   │   └── admin/             # [App]
│   │       ├── mod.rs
│   │       ├── users.rs
│   │       ├── speaker_applications.rs
│   │       ├── events.rs
│   │       └── email_notifications.rs
│   ├── views/                 # response DTO (convention Loco)
│   │   ├── auth.rs, users.rs, events.rs, registrations.rs,
│   │   ├── speakers.rs, notifications.rs, pagination.rs
│   ├── models/
│   │   ├── _entities/         # sinh bởi `cargo loco db entities`, không sửa tay
│   │   ├── users.rs           # starter + bổ sung
│   │   ├── speaker_applications.rs, speaker_profiles.rs, events.rs,
│   │   ├── event_registrations.rs, notification_preferences.rs,
│   │   └── outbox_events.rs, email_notifications.rs
│   ├── services/              # [App]
│   │   ├── mod.rs
│   │   ├── identity.rs        # đăng ký, login, verify, reset, suspend
│   │   ├── speakers.rs        # đơn, duyệt, thu hồi, hồ sơ
│   │   ├── events.rs          # CRUD, publish, cancel, complete
│   │   ├── registrations.rs   # đăng ký, hủy, lịch sử
│   │   ├── notifications.rs   # preference, fan-out, gửi một email
│   │   ├── outbox.rs          # ghi, claim, đánh dấu outbox
│   │   └── tokens.rs          # sinh/hash token, unsubscribe token
│   ├── workers/
│   │   ├── auth_email.rs             # [App] AuthEmailWorker (xác minh, reset)
│   │   ├── outbox_dispatch.rs        # [App] OutboxDispatchWorker
│   │   └── send_email_notification.rs # [App] SendEmailNotificationWorker
│   ├── mailers/
│   │   ├── auth.rs + auth/{welcome,forgot}/   # starter; chỉ render template, không gọi Mailer::mail
│   │   ├── event_notifications.rs              # [App]
│   │   ├── event_notifications/event_published/{subject.t,html.t,text.t}
│   │   └── shared/{base.t, ...}
│   ├── tasks/                 # [App]
│   │   ├── outbox_sweep.rs
│   │   ├── email_notification_sweep.rs
│   │   ├── complete_past_events.rs
│   │   ├── purge_history.rs
│   │   └── create_admin.rs
│   └── fixtures/              # seed cho dev/test
└── tests/
    ├── requests/              # API test qua loco_rs::testing::request
    ├── services/              # transaction, concurrency
    ├── workers/
    └── models/
```

`magic_link` routes của starter **bị gỡ** khỏi router trong MVP (ngoài phạm vi). Cột liên quan trong `users` được giữ để không phải viết migration xóa.

### 5.2. Trách nhiệm từng lớp

| Lớp | Vị trí | Nội dung | Loco cung cấp gì |
|---|---|---|---|
| Controllers | `src/controllers` | Handler Axum, `Routes::new().prefix(...)` | `Routes`, `format::json`, extractors, `debug_handler` |
| Request DTO | Cùng file controller hoặc `src/controllers/<module>/params.rs` | Struct `Deserialize + Validate` | Re-export `validator::Validate` qua prelude, `JsonValidate*` |
| Response DTO | `src/views` | Struct `Serialize`, không lộ `id` nội bộ, không lộ hash/token | Convention thư mục `views` |
| Entities | `src/models/_entities` | Sinh từ schema | `cargo loco db entities` |
| Models | `src/models/*.rs` | Finder, `Validatable`, `ActiveModelBehavior::before_save` (validate, sinh `pid`, cập nhật `updated_at`) | Pattern starter `users.rs` |
| Services | `src/services` | Use case + transaction | Không có, [App] |
| Repositories | Không tạo | SeaORM `Entity::find()` + model method đã đóng vai trò này. Thêm repository trait chỉ khi cần thay DB hoặc mock ở unit test, hiện không có nhu cầu. | — |
| Workers | `src/workers` | `impl BackgroundWorker<Args>` | `BackgroundWorker`, `perform_later*`, retry policy |
| Mailers | `src/mailers` | `impl Mailer`, template Tera `subject.t/html.t/text.t` | `Mailer`, `Template`, `deliver_now` |
| Authentication middleware | `src/extractors/current_user.rs` | Bọc `auth::JWTWithUser<users::Model>` và kiểm tra thêm | `auth::JWT`, `auth::JWTWithUser`, `Authenticable` |
| Authorization | `src/authz` | Policy thuần | Không có, [App] |
| Validators | DTO (`validator` derive) + model (`Validatable`) + service (quy tắc liên trường, phụ thuộc DB) | — | `validator` re-export, `ModelValidationErrors` |
| Configuration | `config/*.yaml`, `src/settings.rs` | Config chuẩn Loco + `settings:` của app | Loader YAML + `get_env`, `ctx.config.settings` |
| Error handling | `src/errors.rs` | `AppError` → `Error::CustomError` | `Error`, `ErrorDetail`, `IntoResponse` |
| Migrations | `migration/src` | Loco schema DSL + SQL thô cho CHECK/partial index | `loco_rs::schema::*`, `cargo loco db migrate` |

### 5.3. Luồng xử lý một request

```mermaid
sequenceDiagram
    autonumber
    participant FE as Frontend
    participant MW as Middleware (Loco)
    participant EX as Extractors (App)
    participant C as Controller
    participant S as Service
    participant AZ as authz
    participant DB as PostgreSQL
    participant Q as pg_loco_queue

    FE->>MW: HTTPS request + Bearer JWT
    MW->>EX: request_id, log, CORS, body limit, timeout
    EX->>DB: nạp user theo pid (JWTWithUser)
    EX-->>EX: kiểm tra status, token_version, parse + validate DTO
    EX->>C: Actor + DTO
    C->>S: gọi use case(ctx, actor, dto)
    S->>DB: BEGIN, SELECT ... FOR UPDATE nếu cần
    S->>AZ: kiểm tra quyền trên tài nguyên
    S->>DB: INSERT/UPDATE + INSERT outbox nếu cần
    S->>DB: COMMIT
    S-)Q: enqueue job sau commit (best-effort)
    S-->>C: kết quả hoặc AppError
    C-->>FE: JSON + status code
```

### 5.4. Tổ chức business logic

- Mỗi module nghiệp vụ là một file trong `services/` với các hàm `pub async fn` nhận `&AppContext`, `&Actor` (nếu có), và tham số đã validate. Ví dụ chữ ký:

```rust
// services/registrations.rs (minh họa chữ ký, không phải implementation)
pub async fn register(ctx: &AppContext, actor: &Actor, event_pid: Uuid)
    -> Result<event_registrations::Model, AppError>;

pub async fn cancel(ctx: &AppContext, actor: &Actor, registration_pid: Uuid)
    -> Result<event_registrations::Model, AppError>;
```

- `Actor` là struct nhỏ `{ id, pid, role, status }` dựng từ `users::Model` trong extractor. Service nhận `Actor` thay vì `users::Model` để tách khỏi entity và dễ dựng trong test.
- Quy tắc phụ thuộc trạng thái DB (sức chứa, trạng thái event, quyền sở hữu) chỉ kiểm tra **sau khi khóa dòng** trong transaction, không kiểm tra trước rồi mới mở transaction.
- Model function nhận `&C where C: ConnectionTrait` để dùng được với cả `DatabaseConnection` và `DatabaseTransaction`.

### 5.5. Dependency direction

```text
controllers ──► services ──► models ──► _entities
     │             │  └────► authz (thuần, không phụ thuộc gì)
     │             └───────► mailers (chỉ render + gửi)
     └──► views
workers, tasks ──► services
```

Quy tắc:

1. Không lớp nào phụ thuộc ngược lên `controllers` hoặc `views`.
2. `services` không import kiểu của Axum.
3. Giữa các service: `registrations → events` (đọc), `notifications → events` (đọc), `events → outbox` (ghi), `speakers → identity` (đổi role). **Cấm** `events → notifications` và `outbox → notifications` để tránh vòng. Việc "outbox loại X thì gọi handler Y" nằm ở `workers/outbox_dispatch.rs`, là lớp ngoài cùng.
4. `authz` là hàm thuần, không truy vấn DB, không phụ thuộc service. Service nạp và khóa dữ liệu cần thiết (event, user) rồi mới gọi policy.

### 5.6. Transaction boundaries

| Use case | Transaction | Khóa (theo đúng thứ tự) | Việc làm **sau** commit |
|---|---|---|---|
| Đăng ký user | 1 tx: insert user, preference (không sinh token) | — | Enqueue `AuthEmailWorker` (verification) |
| Gửi email xác minh / reset (`AuthEmailWorker`) | tx: sinh token, lưu hash + `*_sent_at`. Gửi SMTP **ngoài** tx | `FOR UPDATE` user | — |
| Duyệt / từ chối đơn Speaker | 1 tx: đơn → approved, user role, upsert speaker_profile | `FOR UPDATE` đơn → `FOR UPDATE` user | — |
| Thu hồi Speaker, khóa tài khoản | 1 tx: đổi role/status, `token_version + 1` | `FOR UPDATE` user | — |
| Tạo event | 1 tx: kiểm tra role, insert event | `FOR SHARE` các user liên quan (actor, `speaker_id`) theo `id` tăng dần | — |
| Sửa / xóa draft / hủy event | 1 tx | `FOR UPDATE` event → `FOR SHARE` user liên quan | — |
| Publish event | 1 tx: kiểm tra quyền, event → published, insert outbox (kèm `fanout_upper_bound`) | `FOR UPDATE` event → `FOR SHARE` user liên quan | Enqueue `OutboxDispatchWorker` (unique key), lỗi chỉ log |
| Đăng ký tham dự | 1 tx: insert/reactivate registration, tăng counter | `FOR UPDATE` event → registration | — |
| Hủy đăng ký | 1 tx: registration → cancelled, giảm counter | `FOR UPDATE` event → registration | — |
| Claim outbox | 1 tx: một câu `UPDATE` có điều kiện | Khóa dòng outbox ngầm định của `UPDATE` | — |
| Một lô fan-out | 1 tx: gia hạn lease (fenced) → chọn lô → insert → checkpoint | Dòng outbox (do `UPDATE` gia hạn, giữ tới commit) | Enqueue `SendEmailNotificationWorker` cho bản ghi mới |
| Gửi một email | tx 1: claim (`pending → sending`, cấp lease). Gửi SMTP **ngoài** tx. tx 2: ghi kết quả có fencing | Update có điều kiện | — |

**Thứ tự khóa toàn cục** (mọi transaction lấy khóa theo thứ tự này, bỏ qua bậc không cần):

`speaker_applications` → `events` → `users` (nhiều dòng thì theo `id` tăng dần) → `event_registrations`.

`speaker_profiles` luôn khóa **sau** `users`. Hai use case của Phase 2 khóa `users` trước rồi mới ghi bảng speaker: gửi đơn (`users` `FOR SHARE` → `INSERT speaker_applications`, partial unique index bảo đảm một đơn `pending`) và sửa hồ sơ Speaker (`users` `FOR SHARE` → `speaker_profiles` `FOR UPDATE`). Không deadlock với duyệt/từ chối/thu hồi/khóa tài khoản: `INSERT` chỉ chờ một transaction chưa commit đang ghi dòng `pending` xung đột, mà duyệt chỉ ghi dòng đó sau khi đã giữ user `FOR UPDATE` (xung đột với `FOR SHARE` của ta); từ chối không khóa user; thu hồi và khóa tài khoản chỉ khóa `users`; `KEY SHARE` của kiểm tra FK tương thích với `FOR SHARE`. Transaction mới (Phase 3+) không được giữ khóa `speaker_applications` trong khi chờ khóa `users` theo kiểu giống gửi đơn.

`outbox_events` và `email_notifications` chỉ bị khóa trong transaction riêng của worker, không cùng transaction với các bảng trên, nên không tham gia chu trình chờ. Không transaction nào khóa `users` rồi mới khóa `events`, nên publish/sửa event (events → users) và thu hồi Speaker (chỉ users) không thể deadlock.

Quy tắc bắt buộc:

- Không gọi `perform_later*` bên trong transaction SeaORM (queue dùng pool khác, job có thể chạy trước khi tx commit hoặc tồn tại dù tx rollback).
- Không gọi mạng ngoài (SMTP) bên trong transaction.
- Transaction có khóa đặt `SET LOCAL lock_timeout = '3s'` để không treo request khi tranh chấp cao.
- Isolation mặc định `READ COMMITTED`; tính đúng đắn dựa vào khóa dòng và constraint, không dựa vào `SERIALIZABLE`.
- Use case có bước enqueue sau commit được tách thành hai hàm: phần transaction (ví dụ `events::publish_in_tx`) và phần enqueue best-effort. Hàm công khai `events::publish` gọi lần lượt hai phần. Cách tách này cho phép test kịch bản "commit thành công nhưng enqueue lỗi" (TC-OBX-01) mà không cần mock queue.

### 5.7. Error propagation

```text
DbErr / sqlx / lettre ─┐
ModelError ────────────┼─► AppError (services) ─► loco_rs::Error::CustomError ─► HTTP JSON
Validation errors ─────┘                                (controllers trả Result<Response>)
```

- `services` trả `Result<T, AppError>`. `AppError` là enum có mã lỗi ổn định (mục 12.2).
- `impl From<AppError> for loco_rs::Error` tạo `Error::CustomError(status, ErrorDetail { error, description, errors })`. Nhờ vậy body lỗi trùng shape với lỗi Loco tự sinh (ví dụ `401` từ extractor JWT).
- `DbErr` được phân loại theo SQLSTATE:
  - `23505` unique violation trên constraint đã biết → lỗi nghiệp vụ tương ứng (ví dụ `uq_event_registrations_event_user` → `already_registered`). Đây là lưới an toàn khi kiểm tra ở service bị lọt.
  - `23514` check violation trên `ck_events_registered_count_range` → `event_full`.
  - `55P03` lock not available, `40001` serialization failure, `40P01` deadlock → `service_unavailable` (`503`, có `Retry-After`).
  - Còn lại → `internal_server_error` (`500`), log đầy đủ ở mức `error`, body không chứa chi tiết.
- Worker có bảng trạng thái (`OutboxDispatchWorker`, `SendEmailNotificationWorker`) ghi kết quả và lịch retry vào DB rồi trả `Ok(())`; chỉ trả `Err` khi không ghi được trạng thái vào DB (10.4). `AuthEmailWorker` trả `Err` cho lỗi tạm thời để retry của Loco xử lý (10.4.6).
- Đã hiện thực ở Phase 1 (`src/errors.rs`): `From<DbErr>` ánh xạ SQLSTATE `55P03`, `40001`, `40P01` và lỗi kết nối sang `503 service_unavailable` (kèm `Retry-After: 1` qua `map_response` trong `after_routes`); giải `DbErr::Custom(<json>)` do hook `before_save` ghi thành `validation_failed`; với lỗi do database báo chỉ giữ SQLSTATE và tên constraint trong log vì nội dung lỗi của driver chứa giá trị dòng (ví dụ email).

### 5.8. Dùng thành phần Loco mà không phá convention

| Nhu cầu | Cách làm |
|---|---|
| Xác thực | Dùng `auth::JWTWithUser<users::Model>` làm nền; `CurrentUser` là extractor bọc ngoài, không viết lại JWT. |
| Thêm cột cho users | Migration mới, giữ nguyên migration starter. Chạy `cargo loco db entities` để sinh lại entity. |
| Validation | `validator` derive trên DTO; lỗi ánh xạ về `validation_failed`. Không dùng trực tiếp `JsonValidateWithMessage` vì body lỗi thiếu trường `error`; thay bằng `ValidJson<T>` mỏng gọi `validate()` rồi trả `AppError`. |
| Phân trang | Dùng `query::PaginationQuery`, `query::fetch_page`, `PagerMeta`; app tự kẹp `page_size` ≤ 100. |
| Job | `BackgroundWorker` đăng ký trong `Hooks::connect_workers`. `queue.register(...)` (không retry) cho `OutboxDispatchWorker`, `SendEmailNotificationWorker`; `queue.register_with_retry_policy(...)` cho `AuthEmailWorker`. |
| Task | `Task` trait, đăng ký trong `Hooks::register_tasks`, chạy bởi scheduler hoặc `cargo loco task <name>`. |
| Email | `Mailer` trait, template trong `src/mailers/<mailer>/<email>/`. App chỉ gửi bằng `deliver_now` bên trong worker; không dùng `Mailer::mail*` (F6). Vì `loco_rs::mailer::template` là `pub(crate)` (0.4), app tự render `subject.t`/`text.t`/`html.t` bằng `tera` 2.x rồi dựng `Email` và gọi `deliver_now`. |
| Config ứng dụng | Khối `settings:` trong YAML, deserialize vào `AppSettings` một lần (ví dụ trong `after_context` lưu vào `shared_store`). |
| Health check | Dùng `/_ping`, `/_readiness` có sẵn. |
| Sinh code | `cargo loco generate` với `model`, `migration`, `controller`, `worker`, `mailer`, `task` để có khung, sau đó chỉnh. Không dùng `scaffold` vì handler sinh ra không có phân quyền theo tài nguyên. |


---

## 6. Database Design

### 6.1. Quy ước chung

| Quy ước | Quy định |
|---|---|
| Khóa chính | `id BIGINT` auto-increment (`ColType::PkAuto`), chỉ dùng nội bộ và cho FK. |
| ID công khai | `pid UUID` unique, sinh trong `before_save` (giống starter `users`). API chỉ lộ `pid`, dưới tên trường `id`. |
| Timestamp | `timestamptz`, ghi UTC. `created_at`, `updated_at` do `create_table` tạo [Loco]; `updated_at` được app cập nhật trong `before_save` khi update. **Đã xác minh (V3, Phase 1):** Loco và SeaORM không tự cập nhật `updated_at` và không có trigger; `update_many` và SQL thô phải tự đặt `updated_at = now()`. |
| Enum | `VARCHAR(n)` + `CHECK (col IN (...))` thay vì Postgres native enum. Lý do: thêm giá trị chỉ cần sửa CHECK trong migration, không vướng giới hạn `ALTER TYPE`. Phía Rust dùng enum `DeriveActiveEnum` dạng string. |
| Tên constraint | `uq_<table>_<cols>`, `ck_<table>_<rule>`, `fk_<table>_<col>`, `ix_<table>_<cols>`. Tên ổn định vì `AppError` ánh xạ theo tên constraint. |
| FK | Mặc định `ON DELETE RESTRICT`. Ngoại lệ ghi rõ ở từng bảng. |
| Migration | DSL `create_table` / `add_column` của Loco cho cột; CHECK, partial index, FK action viết bằng SQL thô (`execute_unprepared`) trong cùng migration. |
| Bảng do Loco quản lý | `pg_loco_queue` (job queue), `seaql_migrations` (lịch sử migration của SeaORM). App không tạo, không sửa schema các bảng này. |

### 6.2. Entity Relationship Diagram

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
        varchar role "user, speaker, admin"
        varchar status "active, suspended"
        integer token_version
        integer failed_login_attempts
        timestamptz locked_until
        timestamptz email_verified_at
        integer email_verification_generation
        integer password_reset_generation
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
        varchar title
        timestamptz starts_at
        timestamptz ends_at
        varchar location_type "in_person, online, hybrid"
        integer capacity
        integer registered_count
        bigint speaker_id FK
        bigint created_by FK
        varchar status "draft, published, cancelled, completed"
        timestamptz published_at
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

### 6.3. Bảng `users` (starter Loco + bổ sung)

Không tạo bảng user riêng. Tái sử dụng toàn bộ cột của starter (F12) và thêm cột bằng migration `extend_users`.

| Cột | Kiểu | Null | Default | Nguồn | Ghi chú |
|---|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | starter | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | starter | Thêm `uq_users_pid` (starter chưa có unique) |
| `email` | `varchar` | NOT NULL | — | starter | Unique (starter). Thêm `ck_users_email_lowercase` |
| `password` | `varchar` | NOT NULL | — | starter | Argon2id PHC string |
| `api_key` | `varchar` | NOT NULL | sinh bởi app | starter | Unique. Không dùng trong MVP, không lộ qua API |
| `name` | `varchar` | NOT NULL | — | starter | 2–100 ký tự (validate ở app) |
| `reset_token` | `varchar` | NULL | — | starter | **Đổi cách dùng**: lưu SHA-256 hex của token |
| `reset_sent_at` | `timestamptz` | NULL | — | starter | **Nghĩa v1.2**: thời điểm worker **phát hành** reset token hiện hành; hạn 30 phút tính từ đây |
| `email_verification_token` | `varchar` | NULL | — | starter | **Đổi cách dùng**: lưu SHA-256 hex |
| `email_verification_sent_at` | `timestamptz` | NULL | — | starter | **Nghĩa v1.2**: thời điểm worker phát hành token xác minh hiện hành; hạn 24 giờ tính từ đây. Không dùng cho cooldown |
| `email_verified_at` | `timestamptz` | NULL | — | starter | |
| `magic_link_token`, `magic_link_expiration` | — | NULL | — | starter | Không dùng trong MVP |
| `role` | `varchar(16)` | NOT NULL | `'user'` | **mới** | `ck_users_role`: `user`, `speaker`, `admin` |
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
- `ck_users_role CHECK (role IN ('user','speaker','admin'))`
- `ck_users_status CHECK (status IN ('active','suspended'))`
- `ck_users_status_reason CHECK (status = 'active' OR status_reason IS NOT NULL)`
- `ck_users_counters CHECK (token_version >= 0 AND failed_login_attempts >= 0 AND email_verification_generation >= 0 AND password_reset_generation >= 0)`
- `ix_users_role_status (role, status)` cho trang admin và kiểm tra speaker

Bất biến của token xác thực: nếu `reset_token` (hoặc `email_verification_token`) khác NULL thì nó được phát hành cho **thế hệ hiện hành**. Bảo đảm bằng hai quy tắc, cả hai chạy trong transaction có `SELECT ... FOR UPDATE` trên dòng user: (1) mọi thao tác tăng thế hệ đồng thời xóa token và `*_sent_at`; (2) worker chỉ ghi token khi thế hệ trong job bằng thế hệ hiện hành (10.4.6).

**Migration plan (v1.2).** Bốn cột `email_verification_generation`, `email_verification_requested_at`, `password_reset_generation`, `reset_requested_at` và CHECK mở rộng được thêm thẳng vào migration `m20261201_000001_extend_users` vì chưa có migration nào được triển khai. Nếu migration đó đã chạy ở môi trường nào, thêm migration mới: `ADD COLUMN` (hai bộ đếm `NOT NULL DEFAULT 0`, hai timestamp NULL), rồi `UPDATE users SET reset_token = NULL, reset_sent_at = NULL, email_verification_token = NULL, email_verification_sent_at = NULL` để token phát hành trước khi có thế hệ không còn hiệu lực (người dùng yêu cầu lại), rồi thay `ck_users_counters`. Job `AuthEmailWorker` còn trong queue với payload cũ (không có `generation`) sẽ deserialize lỗi và `failed`; chạy `cargo loco jobs cancel --name AuthEmailWorker` trước khi deploy.

### 6.4. Bảng `speaker_applications`

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | `uq_speaker_applications_pid` |
| `user_id` | `bigint` | NOT NULL | — | FK `users(id)` RESTRICT |
| `headline` | `varchar(150)` | NOT NULL | — | 5–150 ký tự |
| `bio` | `text` | NOT NULL | — | 50–5000 ký tự |
| `expertise` | `text[]` | NOT NULL | `'{}'` | 1–10 phần tử, mỗi phần tử 2–50 ký tự (app) |
| `links` | `jsonb` | NOT NULL | `'[]'` | Mảng `{label, url}`, tối đa 5, URL `https` (app) |
| `motivation` | `text` | NULL | — | Tối đa 2000 ký tự |
| `status` | `varchar(16)` | NOT NULL | `'pending'` | `pending`, `approved`, `rejected` |
| `reviewed_by` | `bigint` | NULL | — | FK `users(id)` RESTRICT |
| `reviewed_at` | `timestamptz` | NULL | — | |
| `review_note` | `text` | NULL | — | Bắt buộc khi `rejected`, tối đa 1000 ký tự |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

- `ck_speaker_applications_status CHECK (status IN ('pending','approved','rejected'))`
- `ck_speaker_applications_review CHECK ((status = 'pending' AND reviewed_at IS NULL AND reviewed_by IS NULL) OR (status <> 'pending' AND reviewed_at IS NOT NULL AND reviewed_by IS NOT NULL))`
- `ck_speaker_applications_rejection_note CHECK (status <> 'rejected' OR review_note IS NOT NULL)`
- `ck_speaker_applications_lengths CHECK (char_length(bio) BETWEEN 50 AND 5000 AND cardinality(expertise) BETWEEN 1 AND 10 AND jsonb_typeof(links) = 'array')`
- `uq_speaker_applications_one_pending UNIQUE INDEX (user_id) WHERE status = 'pending'`: mỗi user tối đa một đơn đang chờ, kể cả khi hai request gửi đồng thời.
- `ix_speaker_applications_status_created (status, created_at)` cho hàng đợi duyệt
- `ix_speaker_applications_user_created (user_id, created_at DESC)`

### 6.5. Bảng `speaker_profiles`

Hồ sơ công khai, tách khỏi đơn để: (1) đơn là bản ghi lịch sử bất biến sau khi duyệt; (2) speaker sửa hồ sơ mà không sửa đơn; (3) hồ sơ còn để hiển thị event cũ khi quyền đã bị thu hồi.

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `user_id` | `bigint` | NOT NULL | — | FK `users(id)` RESTRICT, `uq_speaker_profiles_user` |
| `headline` | `varchar(150)` | NOT NULL | — | |
| `bio` | `text` | NOT NULL | — | |
| `expertise` | `text[]` | NOT NULL | `'{}'` | |
| `links` | `jsonb` | NOT NULL | `'[]'` | |
| `source_application_id` | `bigint` | NULL | — | FK `speaker_applications(id)` `ON DELETE SET NULL` |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

### 6.6. Bảng `events`

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | `uq_events_pid` |
| `title` | `varchar(200)` | NOT NULL | — | 3–200 ký tự |
| `description` | `text` | NOT NULL | — | 1–20000 ký tự, plain text hoặc Markdown (frontend render an toàn) |
| `starts_at` | `timestamptz` | NOT NULL | — | |
| `ends_at` | `timestamptz` | NOT NULL | — | |
| `timezone` | `varchar(64)` | NOT NULL | `'UTC'` | Tên IANA, chỉ để hiển thị |
| `location_type` | `varchar(16)` | NOT NULL | — | `in_person`, `online`, `hybrid` |
| `venue_name` | `varchar(200)` | NULL | — | Bắt buộc với `in_person`, `hybrid` |
| `venue_address` | `varchar(500)` | NULL | — | |
| `online_url` | `varchar(2048)` | NULL | — | Bắt buộc với `online`, `hybrid`; chỉ `https` |
| `capacity` | `integer` | NOT NULL | — | 1–100000 |
| `registered_count` | `integer` | NOT NULL | `0` | Bộ đếm đăng ký `registered` |
| `registration_closes_at` | `timestamptz` | NULL | — | NULL nghĩa là đóng tại `starts_at` |
| `cancellation_deadline` | `timestamptz` | NULL | — | NULL nghĩa là được hủy tới `starts_at` |
| `speaker_id` | `bigint` | NULL | — | FK `users(id)` RESTRICT. Bắt buộc khi khác `draft` |
| `created_by` | `bigint` | NOT NULL | — | FK `users(id)` RESTRICT |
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
- `ck_events_deadlines CHECK ((registration_closes_at IS NULL OR registration_closes_at <= starts_at) AND (cancellation_deadline IS NULL OR cancellation_deadline <= starts_at))`
- `ck_events_speaker_required CHECK (status = 'draft' OR speaker_id IS NOT NULL)`
- `ck_events_status_timestamps CHECK ((status = 'draft' AND published_at IS NULL) OR (status = 'published' AND published_at IS NOT NULL) OR (status = 'cancelled' AND published_at IS NOT NULL AND cancelled_at IS NOT NULL AND cancellation_reason IS NOT NULL) OR (status = 'completed' AND published_at IS NOT NULL AND completed_at IS NOT NULL))`

Index:

- `ix_events_status_starts_at (status, starts_at)`: danh sách công khai mặc định và lọc theo trạng thái
- `ix_events_speaker_starts_at (speaker_id, starts_at DESC)`: "event của tôi", hồ sơ speaker
- `ix_events_created_by (created_by)`
- `ix_events_published_ends_at (ends_at) WHERE status = 'published'`: task `complete_past_events`
- Tìm kiếm `q` theo tiêu đề dùng `ILIKE` trong MVP (quét tuần tự trên tập đã lọc theo status). Thêm `pg_trgm` khi số event đủ lớn (Q10).

Các quy tắc phụ thuộc thời gian hiện tại (`starts_at > now` khi tạo/publish) không đặt được trong CHECK; chúng nằm ở service.

### 6.7. Bảng `event_registrations`

| Cột | Kiểu | Null | Default | Ghi chú |
|---|---|---|---|---|
| `id` | `bigint` | NOT NULL | identity | PK |
| `pid` | `uuid` | NOT NULL | sinh bởi app | `uq_event_registrations_pid` |
| `event_id` | `bigint` | NOT NULL | — | FK `events(id)` RESTRICT |
| `user_id` | `bigint` | NOT NULL | — | FK `users(id)` RESTRICT |
| `status` | `varchar(16)` | NOT NULL | `'registered'` | `registered`, `cancelled` |
| `registered_at` | `timestamptz` | NOT NULL | `now()` | Lần đăng ký (hoặc kích hoạt lại) gần nhất |
| `cancelled_at` | `timestamptz` | NULL | — | |
| `created_at`, `updated_at` | `timestamptz` | NOT NULL | `now()` | |

- `uq_event_registrations_event_user UNIQUE (event_id, user_id)`: chặn đăng ký trùng ở tầng DB. Một user có đúng một dòng cho mỗi event; đăng ký lại sau khi hủy sẽ cập nhật dòng đó.
- `ck_event_registrations_status CHECK (status IN ('registered','cancelled'))`
- `ck_event_registrations_cancel CHECK ((status = 'registered' AND cancelled_at IS NULL) OR (status = 'cancelled' AND cancelled_at IS NOT NULL))`
- `ix_event_registrations_user_registered (user_id, registered_at DESC)`: lịch sử của tôi
- `ix_event_registrations_event_status (event_id, status, registered_at)`: danh sách người tham dự

Bất biến: `events.registered_count = COUNT(*) FROM event_registrations WHERE event_id = events.id AND status = 'registered'`. Chỉ service `registrations` thay đổi bộ đếm, luôn trong cùng transaction với thay đổi dòng đăng ký. Truy vấn đối soát nằm ở phụ lục 19.3.

Trạng thái hiệu lực của một đăng ký được suy ra, không lưu trùng:

| `event_registrations.status` | `events.status` | Hiển thị cho user |
|---|---|---|
| `registered` | `published` | Đã đăng ký |
| `registered` | `cancelled` | Sự kiện đã hủy |
| `registered` | `completed` | Đã kết thúc |
| `cancelled` | bất kỳ | Đã hủy đăng ký |

### 6.8. Bảng `notification_preferences`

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

Vòng đời và ý nghĩa từng cột trong mục 10.4.

### 6.10. Bảng `email_notifications`

Mỗi dòng là một email cho một người nhận. Bảng vừa là sổ theo dõi trạng thái, vừa là khóa idempotency, vừa là nơi giữ lịch retry.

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

**Migration plan cho hai bảng trên.** Vì chưa có migration nào được triển khai, thiết kế v1.1 thay trực tiếp nội dung migration `m20261201_000007_outbox_events` và `m20261201_000008_email_notifications`: không có cột `locked_at`; thêm `lease_token`, `lease_expires_at`, `queued_at`, `available_at` và `send_started_at` (email, v1.2), `fanout_upper_bound`, `fanout_cursor`, `recipients_created`, `failed_at` (outbox) cùng các CHECK và index ở trên. Nếu migration cũ đã được chạy ở môi trường nào đó, thêm migration mới: `ADD COLUMN` các cột mới, `UPDATE` dòng `processing`/`sending` hiện có về `pending` (`available_at = now()`), rồi `DROP COLUMN locked_at`, rồi mới thêm CHECK.

### 6.11. Phân tích concurrent registration và kiểm soát sức chứa

**Vấn đề.** Cách làm "đếm, so với capacity, rồi insert" sai dưới `READ COMMITTED`: hai transaction cùng đọc `count = capacity - 1`, cùng insert, và event vượt sức chứa. Unique constraint chỉ chặn trùng người, không chặn vượt số lượng.

**Phương án đã so sánh**

| Phương án | Cách làm | Ưu | Nhược |
|---|---|---|---|
| A. Khóa dòng event (**chọn**) | `SELECT ... FROM events WHERE id = $1 FOR UPDATE`, kiểm tra trong Rust, insert, tăng counter | Đúng, dễ đọc, trả được mã lỗi cụ thể (full, closed, cancelled), cùng một khóa phục vụ cả hủy đăng ký và sửa capacity | Tuần tự hóa đăng ký trên cùng event |
| B. Update có điều kiện | `UPDATE events SET registered_count = registered_count + 1 WHERE id = $1 AND status = 'published' AND registered_count < capacity RETURNING ...` | Một câu lệnh, ít round-trip | Khi trả 0 dòng phải truy vấn thêm để biết lý do; vẫn khóa dòng như A |
| C. `SERIALIZABLE` + retry | Đếm và insert trong tx serializable | Không cần counter | Phải retry `40001`, khó dự đoán khi tải cao |
| D. Advisory lock theo event | `pg_advisory_xact_lock(event_id)` | Linh hoạt | Dễ quên ở một code path, khóa không gắn với dữ liệu |

**Thiết kế chọn: A + counter + CHECK.** Trình tự trong một transaction:

```sql
BEGIN;
SET LOCAL lock_timeout = '3s';

-- 1. Khóa event (luôn khóa event TRƯỚC registration ở mọi code path)
SELECT id, status, capacity, registered_count, starts_at, registration_closes_at
FROM events WHERE pid = $event_pid FOR UPDATE;
-- service: status = 'published'? now < coalesce(registration_closes_at, starts_at)?

-- 2. Khóa dòng đăng ký hiện có (nếu có)
SELECT id, status FROM event_registrations
WHERE event_id = $event_id AND user_id = $user_id FOR UPDATE;
-- service: đã 'registered' -> already_registered; registered_count >= capacity -> event_full

-- 3. Tạo mới hoặc kích hoạt lại
INSERT INTO event_registrations (pid, event_id, user_id, status, registered_at)
VALUES ($pid, $event_id, $user_id, 'registered', now())
ON CONFLICT (event_id, user_id) DO UPDATE
   SET status = 'registered', registered_at = now(), cancelled_at = NULL, updated_at = now()
 WHERE event_registrations.status = 'cancelled'
RETURNING id, pid, status;
-- không có dòng trả về -> already_registered (lưới an toàn)

-- 4. Tăng bộ đếm bằng biểu thức SQL, không ghi đè giá trị đọc được
UPDATE events SET registered_count = registered_count + 1, updated_at = now()
WHERE id = $event_id;   -- vi phạm ck_events_registered_count_range -> event_full

COMMIT;
```

Vì sao đúng:

- **Nhiều người tranh suất cuối**: khóa dòng event buộc các transaction xếp hàng. Transaction sau đọc `registered_count` đã được transaction trước commit, nên thấy hết chỗ.
- **Một người gửi nhiều request đồng thời**: cũng xếp hàng trên khóa event. Request sau thấy dòng `registered` và trả `already_registered`. Nếu logic service bị lỗi, `uq_event_registrations_event_user` vẫn chặn.
- **Hủy đăng ký đồng thời với đăng ký**: hủy cũng khóa event trước rồi mới khóa registration, nên thứ tự khóa đồng nhất và không deadlock.
- **Sửa capacity**: `PATCH` khóa event `FOR UPDATE`, từ chối nếu capacity mới `< registered_count`. Update chỉ ghi các cột đã thay đổi (ActiveModel với `Set`), **không bao giờ** ghi `registered_count` từ giá trị đọc trước đó.
- **Lưới an toàn**: `ck_events_registered_count_range` làm transaction thất bại nếu có code path nào bỏ qua kiểm tra.

Chi phí: mọi đăng ký vào cùng một event bị tuần tự hóa, mỗi transaction gồm vài câu lệnh ngắn. `lock_timeout = 3s` ngăn request treo; vượt ngưỡng trả `503 service_unavailable` kèm `Retry-After: 1`. **[Verify]** bằng load test ở Phase 6 với số người tranh suất dự kiến (Q1). Nếu không đạt, chuyển sang phương án B cho đường "còn chỗ" (cùng bất biến, ít round-trip hơn) trước khi nghĩ tới hàng đợi đăng ký.

Bằng SeaORM: khóa dòng dùng `QuerySelect::lock_exclusive()` (`FOR UPDATE`) trên `Entity::find()` trong `DatabaseTransaction`; câu `INSERT ... ON CONFLICT ... WHERE` và `SET registered_count = registered_count + 1` dùng `sea_query` hoặc `Statement` thô. **[Verify]** khả năng biểu diễn `ON CONFLICT ... DO UPDATE ... WHERE` bằng `OnConflict` của SeaORM 2.0; nếu không, dùng SQL thô có tham số.

### 6.12. Chính sách xóa và cập nhật trạng thái

| Dữ liệu | Cơ chế | Lý do |
|---|---|---|
| `users` | Không xóa. Khóa bằng `status = suspended`. | FK từ đăng ký, event, đơn. Xóa theo yêu cầu (ẩn danh hóa) là phạm vi sau MVP (Q4). |
| `speaker_applications` | Không xóa, không sửa nội dung sau khi nộp | Lịch sử duyệt |
| `speaker_profiles` | Cập nhật tại chỗ, không xóa khi thu hồi quyền | Event cũ vẫn hiển thị speaker |
| `events` `draft` | **Hard delete** | Chưa ai thấy, không có đăng ký |
| `events` khác `draft` | Không xóa, chỉ đổi trạng thái `cancelled` / `completed` | Người dùng đã đăng ký, có email đã gửi |
| `event_registrations` | Không xóa, hủy bằng `status = cancelled` | Lịch sử, đối soát counter |
| `notification_preferences` | Cập nhật tại chỗ | — |
| `outbox_events` `processed` | Hard delete sau 30 ngày [Target] bởi task `purge_history` | Dữ liệu kỹ thuật |
| `email_notifications` | Hard delete sau 180 ngày [Target] bởi task `purge_history`, chỉ dòng ở trạng thái kết thúc (`sent`, `failed`, `skipped`) | Dữ liệu kỹ thuật, có email người nhận (Q11). Dòng `pending`/`sending` không bị xóa để không cắt ngang worker |
| `pg_loco_queue` | `queue.retention` của Loco: completed 7 ngày, failed 30 ngày | [Loco] |

Không dùng cột `deleted_at` (soft delete) ở bảng nào. Các trường hợp cần giữ lịch sử đã được biểu diễn bằng cột trạng thái có ý nghĩa nghiệp vụ, nên không cần thêm điều kiện `deleted_at IS NULL` vào mọi truy vấn.


---

## 7. Authentication & Authorization

### 7.1. Phân biệt authentication và authorization

| | Authentication | Authorization |
|---|---|---|
| Câu hỏi | "Request này của ai?" | "Người đó có được làm việc này trên tài nguyên này không?" |
| Thực hiện ở | Extractor `CurrentUser` | Extractor `RequireAdmin` (thô) + `authz` policy trong service (chi tiết) |
| Đầu vào | JWT, bản ghi `users` | `Actor`, tài nguyên đã nạp (event, registration, đơn) |
| Lỗi | `401 unauthorized` | `403 forbidden` hoặc `404 not_found` |

Một JWT hợp lệ chỉ chứng minh danh tính. Nó **không** cho quyền truy cập tài nguyên. Mọi use case đọc/ghi tài nguyên cụ thể phải gọi policy với tài nguyên đã nạp từ DB.

### 7.2. Đăng ký tài khoản

1. `ValidJson<RegisterParams>` kiểm tra định dạng. Email được trim và chuyển lowercase **trước** mọi truy vấn.
2. Service `identity::register` mở transaction:
   - Nếu email đã tồn tại: commit rỗng, không gửi gì, trả cùng phản hồi `202`. (Starter Loco cũng không tiết lộ email tồn tại.)
   - Nếu chưa: `hash_password` (Argon2id), insert user `role=user`, `status=active`, `email_verification_token = NULL`, `email_verification_generation = 1`, `email_verification_requested_at = now()`; nếu `subscribe_event_announcements = true` thì insert preference `event_published` bật (`consented_at = now`). Transaction **không** phát hành token.
3. Sau commit: `enqueue_auth_email(ctx, AuthEmailArgs { user_id, kind: verification, generation: 1 })` (10.4.6). Payload chỉ có `user_id`, `kind`, `generation`; không có giá trị bí mật.
4. Nếu enqueue lỗi: log `warn` (kèm `user_pid`, không kèm email), vẫn trả `202`. Không có cơ chế tự phục hồi cho trường hợp này: process chết hoặc queue lỗi giữa commit và enqueue làm user không nhận được email. Đường phục hồi là người dùng: đăng nhập trả `403 email_not_verified`, frontend đưa nút "gửi lại email xác minh" (FR-AUTH-03). Thiết kế **không** cam kết email xác minh chắc chắn được gửi (ADR-014).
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
| Không đưa vào token | role, email, status (luôn đọc từ DB) |
| Vị trí | `Authorization: Bearer <token>` (`auth.jwt.location` mặc định `Bearer`) |

Response trả `access_token`, `token_type`, `expires_in` và thông tin user. Không có refresh token trong MVP (Loco không có sẵn; xem Q3). Khi token hết hạn, frontend chuyển về trang đăng nhập.

### 7.4. Kiểm tra JWT ở mỗi request

Extractor `CurrentUser` [App], bọc `auth::JWTWithUser<users::Model>` [Loco]:

1. Loco kiểm tra chữ ký, `exp`, và nạp user bằng `Authenticable::find_by_claims_key` (theo `pid`). Thiếu/sai/hết hạn hoặc không có user → `401 unauthorized` (Loco tự trả).
2. App đọc claim `tv`. Thiếu hoặc khác `users.token_version` → `401 unauthorized`.
3. `users.status = suspended` → `403 account_suspended`.
4. Dựng `Actor { id, pid, role, status }` cho controller.

`OptionalUser` dùng cho route public cần biết người xem (chi tiết event): không có header thì là guest; có header nhưng sai thì vẫn trả `401` (không âm thầm hạ xuống guest). `RequireAdmin` dùng cho mọi route `/api/v1/admin/*`: như `CurrentUser` và thêm `role = admin`, nếu không → `403 forbidden`.

Chi phí: một truy vấn `users` theo `pid` mỗi request đã xác thực. Chấp nhận được với MVP; đổi lại, đổi role và khóa tài khoản có hiệu lực ngay (ADR-012).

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
2. Worker khóa user, kiểm tra `G = password_reset_generation` và `status = active`, phát hành token, lưu hash vào `reset_token`, đặt `reset_sent_at = now()`, commit, rồi gửi email có link `${FRONTEND_URL}/reset-password?token=<raw>` (10.4.6). Nếu thế hệ không khớp: job lỗi thời, kết thúc không gửi.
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

Đăng ký tham dự và đơn Speaker của user bị khóa được giữ nguyên. Event của speaker bị khóa không tự hủy.

### 7.9. Cấp và thu hồi quyền

| Hành động | Ai | Thay đổi | Ghi chú |
|---|---|---|---|
| Duyệt đơn Speaker | Admin | `role: user → speaker` | Cùng transaction với đơn `approved` và hồ sơ |
| Thu hồi Speaker | Admin | `role: speaker → user`, `token_version + 1` | Khóa user `FOR UPDATE` trong transaction (7.10.1). Event giữ nguyên; Admin gán lại hoặc hủy |
| Cấp Admin | Operator | `role → admin` | Chỉ qua `cargo loco task create_admin email:<email>` (hoặc `<app>-cli task ...` ở production) |
| Thu hồi Admin | Operator | `role → user` | Qua task, không có API |
| Khóa / mở khóa | Admin | `status`, `token_version + 1` khi khóa | Không áp dụng cho chính mình hoặc tài khoản `admin` |

### 7.10. Authorization ở controller và service

Hai lớp, lớp trong là lớp quyết định:

1. **Controller/extractor (thô)**: route `/api/v1/admin/*` dùng `RequireAdmin`; route cần đăng nhập dùng `CurrentUser`. Lớp này chặn sớm và làm route table dễ review.
2. **Service (chi tiết, bắt buộc)**: mỗi use case nhận `&Actor`, nạp tài nguyên, gọi policy. Service không giả định controller đã kiểm tra. Với thao tác ghi phụ thuộc role/status (event, đơn Speaker, quản lý user), service đọc lại role/status của các user liên quan **trong transaction, trên dòng đã khóa** (7.10.1) và dùng giá trị đó cho policy, không dùng `Actor.role` đọc từ extractor. Worker và task gọi service với `Actor::system()` cho các thao tác hệ thống.

Policy chính trong `authz/policies.rs` (hàm thuần):

| Policy | Quy tắc |
|---|---|
| `can_create_event(actor)` | `role ∈ {speaker, admin}` |
| `can_manage_event(actor, event)` | `role = admin` **hoặc** (`role = speaker` **và** `event.speaker_id = actor.id`) |
| `can_view_event(actor?, event)` | `event.status ≠ draft` **hoặc** `can_manage_event` |
| `can_view_online_url(actor?, event, registration?)` | `can_manage_event` **hoặc** có registration `registered` |
| `can_assign_speaker(actor)` | `role = admin` |
| `can_view_registration(actor, registration)` | `registration.user_id = actor.id` **hoặc** `role = admin` |
| `can_view_attendees(actor, event)` | `can_manage_event` |
| `can_view_attendee_email(actor)` | `role = admin` |
| `can_apply_speaker(actor)` | `role = user` |
| `can_review_application(actor)` | `role = admin` |
| `can_change_user_status(actor, target)` | `actor.role = admin` **và** `target.id ≠ actor.id` **và** `target.role ≠ admin` |

Chống BOLA: khi actor không có quyền **xem** tài nguyên, trả `404 not_found` thay vì `403` để không xác nhận tài nguyên tồn tại (event `draft` của người khác, registration của người khác). Khi actor xem được nhưng không được **sửa**, trả `403 forbidden`.

Ngoại lệ (Phase 3): thao tác **ghi** trên event `draft` mà `events.speaker_id` vẫn là actor nhưng actor đã mất quyền Speaker trả `403 forbidden`, không phải `404` (8.6.6, TC-SPK-CON-01 (a)); người đó đã biết event tồn tại nên không lộ thông tin. `GET` cùng event trả `404` vì người đó không còn là Owner. Kiểm tra quyền (`404`/`403`) chạy sau khi khóa và trước mọi kiểm tra trạng thái (`409`) và nghiệp vụ (`400`); riêng lỗi validation của body request (`400`) xảy ra ở extractor, trước khi tra event, và không phụ thuộc vào event nên không lộ sự tồn tại.

#### 7.10.1. Kiểm tra quyền trong transaction và race khi thu hồi Speaker

**Vấn đề.** `Actor.role` được extractor đọc **trước** khi service mở transaction. Nếu service dựa vào giá trị đó, chuỗi sau là có thể: (1) Speaker gọi publish, extractor đọc `role = speaker`; (2) Admin thu hồi quyền và commit; (3) transaction publish commit dựa trên role cũ. Event được publish bởi người đã mất quyền.

**Bất biến.** Một thao tác ghi của Speaker lên event (tạo, sửa, xóa draft, publish, hủy) chỉ được commit nếu, tại thời điểm transaction đó giữ khóa, user vẫn `role = speaker` và `status = active`. Với publish, thêm: user được gán ở `speaker_id` vẫn `role = speaker` và `status = active`. Các thao tác này và thao tác thu hồi quyền/khóa tài khoản được tuần tự hóa: kết quả tương đương với việc chúng chạy lần lượt theo thứ tự commit.

**Cơ chế** (isolation `READ COMMITTED`, không dùng `SERIALIZABLE`):

| Transaction | Bước khóa |
|---|---|
| Publish / sửa / xóa draft / hủy event | `SELECT ... FROM events WHERE pid = $1 FOR UPDATE` → `SELECT id, role, status FROM users WHERE id = ANY($ids) ORDER BY id FOR SHARE`, với `$ids` = {actor, `events.speaker_id`, `speaker_id` mới nếu Admin đổi} → kiểm tra policy **trên giá trị vừa đọc** → ghi |
| Tạo event | `SELECT ... FROM users WHERE id = ANY($ids) ORDER BY id FOR SHARE` → kiểm tra → `INSERT events` |
| Thu hồi Speaker, khóa tài khoản | `SELECT ... FROM users WHERE pid = $1 FOR UPDATE` → `UPDATE users SET role/status, token_version = token_version + 1` |
| Duyệt đơn Speaker | `FOR UPDATE` đơn → `FOR UPDATE` user (đã có ở 9.3) |

`FOR SHARE` xung đột với `FOR UPDATE` và với `UPDATE` trên cùng dòng, nhưng không xung đột với `FOR SHARE` khác. Hệ quả:

- **Publish giữ khóa trước**: transaction thu hồi chờ tới khi publish commit, rồi mới đổi role. Event đã publish hợp lệ (quyền còn tại thời điểm publish). Sau đó Speaker mất quyền quản lý event này.
- **Thu hồi commit trước**: `FOR SHARE` của publish chờ, rồi đọc phiên bản đã commit (`role = user`) vì dưới `READ COMMITTED`, câu lệnh khóa luôn trả phiên bản mới nhất của dòng sau khi chờ. Policy từ chối, publish trả `403 forbidden`, không có dòng outbox nào được ghi.
- **Không deadlock**: theo thứ tự khóa toàn cục ở 5.6, publish/sửa đi `events → users`, thu hồi chỉ khóa `users`, tạo event chỉ khóa `users`. Không có transaction nào khóa `users` rồi `events`. Nhiều dòng `users` luôn khóa theo `id` tăng dần.
- **Không dùng `FOR KEY SHARE`**: khóa này không chặn `UPDATE` cột không phải khóa (như `role`), nên không đủ.
- `lock_timeout = 3s` áp dụng như các transaction khác; vượt ngưỡng trả `503 service_unavailable`.

Bằng SeaORM: `users::Entity::find().filter(...).order_by_asc(Id).lock_shared()` [F23] trong cùng `DatabaseTransaction`.

**Event đã tồn tại sau khi thu hồi**: không bị hủy, không đổi `speaker_id`. Chỉ Admin sửa, gán speaker khác, hủy được. Event `published` vẫn nhận đăng ký. Publish một draft có `speaker_id` trỏ tới người đã bị thu hồi bị từ chối (`validation_failed`, `speaker_not_eligible`) cho tới khi Admin gán speaker hợp lệ.

### 7.11. JWT khi vai trò hoặc trạng thái thay đổi

| Sự kiện | `token_version` | Hiệu lực với token đang dùng |
|---|---|---|
| Duyệt Speaker (`user → speaker`) | Không đổi | Ngay lập tức, vì role đọc từ DB mỗi request |
| Thu hồi Speaker | +1 | Token cũ bị từ chối (`401`); đăng nhập lại để nhận token mới |
| Khóa tài khoản | +1 | Token cũ bị từ chối; dù sao status cũng được kiểm tra mỗi request |
| Reset mật khẩu, đổi mật khẩu | +1 | Mọi phiên khác bị đăng xuất. Đổi mật khẩu trả token mới cho phiên hiện tại |
| Đăng xuất mọi thiết bị | +1 | Mọi token bị từ chối |

Việc tăng `token_version` khi thu hồi quyền không phải là cơ chế an toàn chính: an toàn đến từ việc kiểm tra role trên dòng `users` đã khóa trong transaction (7.10.1). Tăng `token_version` buộc frontend tải lại trạng thái, tránh UI hiện nút Speaker cho người đã mất quyền.

### 7.12. Least privilege

- Không có quyền "speaker sửa mọi event"; chỉ event mình phụ trách.
- Speaker không tự gán speaker khác cho event, không đổi `speaker_id`.
- Admin không có API để tạo admin khác hay khóa admin khác.
- Response DTO không chứa `password`, `api_key`, token, `failed_login_attempts`, `locked_until`.
- Email người tham dự chỉ hiện với Admin.
- Kết nối DB runtime dùng role chỉ có quyền DML trên bảng ứng dụng (mục 11.13).

### 7.13. Ma trận phân quyền

Ký hiệu: ✅ được phép, ❌ không, **Own** chỉ dữ liệu của chính mình, **Owner** chỉ event mình phụ trách.

| Thao tác | Guest | User | Speaker | Admin |
|---|---|---|---|---|
| Đăng ký tài khoản, đăng nhập, quên mật khẩu | ✅ | — | — | — |
| Xem/sửa hồ sơ, đổi mật khẩu | ❌ | Own | Own | Own |
| Xem/sửa tùy chọn email | ❌ | Own | Own | Own |
| Xem danh sách, chi tiết event không phải draft | ✅ | ✅ | ✅ | ✅ |
| Xem event `draft` | ❌ | ❌ | Owner | ✅ |
| Xem `online_url` | ❌ | Nếu đã đăng ký | Owner hoặc đã đăng ký | ✅ |
| Gửi đơn Speaker | ❌ | ✅ | ❌ (đã là speaker) | ❌ |
| Xem đơn Speaker | ❌ | Own | Own | ✅ |
| Duyệt / từ chối đơn | ❌ | ❌ | ❌ | ✅ |
| Thu hồi quyền Speaker | ❌ | ❌ | ❌ | ✅ |
| Sửa hồ sơ Speaker | ❌ | ❌ | Own | ❌ (MVP) |
| Tạo event | ❌ | ❌ | ✅ (speaker = mình) | ✅ (chọn speaker) |
| Sửa / xóa draft / publish / hủy event | ❌ | ❌ | Owner | ✅ |
| Đổi `speaker_id` của event | ❌ | ❌ | ❌ | ✅ |
| Xem danh sách người tham dự | ❌ | ❌ | Owner (không có email) | ✅ (có email) |
| Đăng ký tham dự | ❌ | ✅ | ✅ | ✅ |
| Hủy đăng ký | ❌ | Own | Own | Own |
| Xem lịch sử đăng ký | ❌ | Own | Own | Own |
| Quản lý user (xem, khóa, mở khóa) | ❌ | ❌ | ❌ | ✅ (trừ admin, trừ chính mình) |
| Xem / retry email lỗi | ❌ | ❌ | ❌ | ✅ |
| Cấp / thu hồi Admin | ❌ | ❌ | ❌ | ❌ (chỉ CLI) |


---

## 8. REST API Design

Toàn bộ route dưới đây là **thiết kế đề xuất** của ứng dụng. Route duy nhất Loco cung cấp sẵn là `/_ping`, `/_health`, `/_readiness`. Route auth của starter (`/api/auth/*`) được đổi prefix và chỉnh hành vi như mô tả.

### 8.1. Quy ước chung

| Chủ đề | Quy ước |
|---|---|
| Base path | `/api/v1`. Thay đổi không tương thích ngược sẽ ra `/api/v2`; thêm trường mới vào response không tính là phá vỡ. |
| Định dạng | `Content-Type: application/json; charset=utf-8`. Tên trường `snake_case`. |
| Xác thực | `Authorization: Bearer <access_token>` |
| ID | Trường `id` trong JSON và `{..._id}` trong path là UUID (`pid`). ID số nội bộ không bao giờ xuất hiện. |
| Thời gian | RFC 3339, UTC, có hậu tố `Z`, ví dụ `2026-12-20T02:00:00Z`. Đầu vào có offset khác được chuyển về UTC. |
| Request id | Response luôn có header `x-request-id` [Loco]. Client nên gửi kèm khi báo lỗi. |
| Body tối đa | 1 MB (`limit_payload`) |
| Timeout | 10 giây (`timeout_request`), quá hạn trả `408` [Loco] |
| Lỗi ngoài `ErrorDetail` | Đã xác minh ở Phase 1 (V12): JSON, query và validation luôn trả `ErrorDetail` qua `ValidJson`/`ValidQuery`. Ba đường không qua ứng dụng nên không có shape này: route không tồn tại (`404`, trang HTML của middleware `fallback`), sai method (`405`, body rỗng), `408` (body rỗng). Client phân nhánh theo status. |
| Null | Trường không có giá trị trả `null`, không bỏ trường. |

#### Pagination

- Tham số `page` (≥ 1, mặc định 1) và `page_size` (1–100, mặc định 25). Dựa trên `PaginationQuery` của Loco; app kẹp `page_size` tối đa 100, giá trị ngoài khoảng trả `validation_failed`.
- Response danh sách:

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

- `error`: mã máy đọc, ổn định, `snake_case`. Frontend rẽ nhánh theo trường này.
- `description`: thông điệp cho người đọc, có thể đổi nội dung.
- `errors`: chi tiết theo trường (validation) hoặc ngữ cảnh (ví dụ `{"reason": "registration_closed"}`).
- Trường không có giá trị bị **bỏ khỏi** body lỗi (`ErrorDetail` của Loco dùng `skip_serializing_if`). Quy ước "trả `null`, không bỏ trường" ở bảng trên chỉ áp dụng cho response thành công.
- Khi Loco tự từ chối JSON hỏng trước khi tới extractor của app, body có thể chỉ là `{"error": "Bad Request"}`. Frontend xử lý mọi `400` không có mã đã biết như `invalid_request`. `ValidJson<T>` của app bắt lỗi parse để trả `invalid_request` trong đa số trường hợp. **[Verify]** các đường rejection còn lọt.

Danh mục mã lỗi ở [mục 12.2](#122-danh-mục-mã-lỗi).

#### HTTP semantics

| Status | Dùng khi |
|---|---|
| `200 OK` | Đọc thành công; cập nhật hoặc chuyển trạng thái thành công (trả tài nguyên sau thay đổi); lặp lại một chuyển trạng thái đã xảy ra |
| `201 Created` | Tạo tài nguyên mới; kèm header `Location` |
| `202 Accepted` | Yêu cầu được nhận, phần việc còn lại chạy nền (gửi email) |
| `204 No Content` | Xóa thành công, đăng xuất mọi thiết bị |
| `400` | Request sai định dạng hoặc dữ liệu không hợp lệ (`invalid_request`, `validation_failed`, `invalid_token`) |
| `401` | Chưa xác thực, token sai/hết hạn/bị thu hồi, sai thông tin đăng nhập |
| `403` | Đã xác thực nhưng không đủ quyền, chưa xác minh email, bị khóa |
| `404` | Không tồn tại hoặc không được phép biết là tồn tại |
| `408` | Request quá thời gian [Loco `timeout_request`] |
| `409` | Xung đột với trạng thái hiện tại (đầy chỗ, đã đăng ký, chuyển trạng thái không hợp lệ) |
| `429` | Vượt giới hạn tần suất; kèm `Retry-After` |
| `500` | Lỗi không mong đợi |
| `503` | Tạm thời không xử lý được (lock timeout, DB không sẵn sàng); kèm `Retry-After` |

Không dùng `PUT` cho cập nhật một phần; dùng `PATCH` với body chỉ chứa trường cần đổi. Chuyển trạng thái (publish, cancel, approve, reject, suspend) là `POST` tới sub-resource hành động vì chúng có quy tắc và tác dụng phụ riêng.

#### Idempotency

| Thao tác | Hành vi khi lặp lại |
|---|---|
| Publish event đã `published` | `200`, trả event, không ghi outbox mới (thêm `uq_outbox_events_dedupe_key` làm lưới an toàn) |
| Cancel event đã `cancelled` | `200`, không thay đổi |
| Approve đơn đã `approved` / reject đơn đã `rejected` | `200`, không thay đổi. Chuyển ngược (approve đơn đã reject) trả `409 application_not_pending` |
| Đăng ký tham dự khi đã đăng ký | `409 already_registered`, `errors.registration_id` chứa id hiện có. An toàn để client retry: không bao giờ tạo bản ghi thứ hai |
| Hủy đăng ký đã hủy | `200`, trả registration hiện tại |
| `PUT /me/notification-preferences` | Idempotent theo định nghĩa |
| `POST /auth/register`, `forgot-password`, `resend-verification` | Luôn `202`; lặp lại không tạo user thứ hai, email bị giới hạn bởi cooldown |

Header `Idempotency-Key` tổng quát không có trong MVP (Q9): các thao tác có tác dụng phụ quan trọng đã idempotent tự nhiên nhờ trạng thái và unique constraint.

### 8.2. Danh mục endpoint

| # | Method | Path | Mục đích | Quyền | Thành công |
|---|---|---|---|---|---|
| 1 | POST | `/api/v1/auth/register` | Đăng ký | Guest | 202 |
| 2 | POST | `/api/v1/auth/verify-email` | Xác minh email | Guest | 200 |
| 3 | POST | `/api/v1/auth/resend-verification` | Gửi lại email xác minh | Guest | 202 |
| 4 | POST | `/api/v1/auth/login` | Đăng nhập | Guest | 200 |
| 5 | POST | `/api/v1/auth/forgot-password` | Yêu cầu reset | Guest | 202 |
| 6 | POST | `/api/v1/auth/reset-password` | Đặt lại mật khẩu | Guest | 200 |
| 7 | POST | `/api/v1/auth/logout-all` | Thu hồi mọi token | User | 204 |
| 8 | GET | `/api/v1/me` | Hồ sơ của tôi | User | 200 |
| 9 | PATCH | `/api/v1/me` | Sửa hồ sơ | User | 200 |
| 10 | POST | `/api/v1/me/password` | Đổi mật khẩu | User | 200 |
| 11 | GET | `/api/v1/me/notification-preferences` | Xem tùy chọn email | User | 200 |
| 12 | PUT | `/api/v1/me/notification-preferences` | Cập nhật tùy chọn email | User | 200 |
| 13 | POST | `/api/v1/notification-preferences/unsubscribe` | Hủy nhận qua link email | Guest + token | 200 |
| 14 | GET | `/api/v1/me/registrations` | Lịch sử đăng ký | User | 200 |
| 15 | GET | `/api/v1/me/registrations/{registration_id}` | Chi tiết đăng ký | User (Own) | 200 |
| 16 | POST | `/api/v1/me/registrations/{registration_id}/cancel` | Hủy đăng ký | User (Own) | 200 |
| 17 | GET | `/api/v1/me/events` | Event tôi phụ trách | Speaker | 200 |
| 18 | POST | `/api/v1/me/speaker-applications` | Gửi đơn Speaker | User | 201 |
| 19 | GET | `/api/v1/me/speaker-applications` | Đơn của tôi | User | 200 |
| 20 | GET | `/api/v1/me/speaker-applications/{application_id}` | Chi tiết đơn | User (Own) | 200 |
| 21 | GET | `/api/v1/me/speaker-profile` | Hồ sơ Speaker của tôi | Speaker | 200 |
| 22 | PATCH | `/api/v1/me/speaker-profile` | Sửa hồ sơ Speaker | Speaker | 200 |
| 23 | GET | `/api/v1/speakers/{user_id}` | Hồ sơ Speaker công khai | Guest | 200 |
| 24 | GET | `/api/v1/events` | Danh sách event công khai | Guest | 200 |
| 25 | GET | `/api/v1/events/{event_id}` | Chi tiết event | Guest (draft: Owner/Admin) | 200 |
| 26 | POST | `/api/v1/events` | Tạo event | Speaker, Admin | 201 |
| 27 | PATCH | `/api/v1/events/{event_id}` | Sửa event | Owner, Admin | 200 |
| 28 | DELETE | `/api/v1/events/{event_id}` | Xóa event draft | Owner, Admin | 204 |
| 29 | POST | `/api/v1/events/{event_id}/publish` | Publish | Owner, Admin | 200 |
| 30 | POST | `/api/v1/events/{event_id}/cancel` | Hủy event | Owner, Admin | 200 |
| 31 | GET | `/api/v1/events/{event_id}/registrations` | Danh sách người tham dự | Owner, Admin | 200 |
| 32 | POST | `/api/v1/events/{event_id}/registrations` | Đăng ký tham dự | User | 201 |
| 33 | GET | `/api/v1/admin/speaker-applications` | Danh sách đơn | Admin | 200 |
| 34 | GET | `/api/v1/admin/speaker-applications/{application_id}` | Chi tiết đơn | Admin | 200 |
| 35 | POST | `/api/v1/admin/speaker-applications/{application_id}/approve` | Duyệt | Admin | 200 |
| 36 | POST | `/api/v1/admin/speaker-applications/{application_id}/reject` | Từ chối | Admin | 200 |
| 37 | GET | `/api/v1/admin/users` | Danh sách user | Admin | 200 |
| 38 | GET | `/api/v1/admin/users/{user_id}` | Chi tiết user | Admin | 200 |
| 39 | POST | `/api/v1/admin/users/{user_id}/suspend` | Khóa tài khoản | Admin | 200 |
| 40 | POST | `/api/v1/admin/users/{user_id}/reactivate` | Mở khóa | Admin | 200 |
| 41 | POST | `/api/v1/admin/users/{user_id}/revoke-speaker` | Thu hồi Speaker | Admin | 200 |
| 42 | GET | `/api/v1/admin/events` | Mọi event, kể cả draft | Admin | 200 |
| 43 | GET | `/api/v1/admin/events/{event_id}/notification-summary` | Thống kê email của event | Admin | 200 |
| 44 | GET | `/api/v1/admin/email-notifications` | Danh sách email (lọc `failed`) | Admin | 200 |
| 45 | POST | `/api/v1/admin/email-notifications/{notification_id}/retry` | Gửi lại email lỗi | Admin | 202 |
| — | GET | `/_ping`, `/_health`, `/_readiness` | Health check [Loco] | Public (chỉ mở trong mạng nội bộ/LB) | 200 / 503 |

### 8.3. Authentication API

#### 8.3.1. `POST /api/v1/auth/register`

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

#### 8.3.2. `POST /api/v1/auth/verify-email`

Body `{"token": "<43 ký tự base64url>"}`. `200 {"message": "email_verified"}`. Lỗi `400 invalid_token` (sai, hết hạn, đã dùng).

#### 8.3.3. `POST /api/v1/auth/resend-verification` và `POST /api/v1/auth/forgot-password`

Body `{"email": "..."}`. Luôn `202` với thông điệp chung. Cooldown 60 giây (theo `email_verification_requested_at` / `reset_requested_at`, tức thời điểm yêu cầu trước được chấp nhận) được áp dụng âm thầm (không trả `429` để không lộ tài khoản tồn tại). Yêu cầu được chấp nhận tăng thế hệ và xóa token cũ, nên link trong email trước đó hết hiệu lực ngay. Email được gửi bởi `AuthEmailWorker` sau khi response đã trả về (10.4.6).

#### 8.3.4. `POST /api/v1/auth/login`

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

| Status | `error` | Khi nào |
|---|---|---|
| 401 | `invalid_credentials` | Sai email/mật khẩu, hoặc đang bị khóa tạm |
| 403 | `email_not_verified` | Mật khẩu đúng, chưa xác minh |
| 403 | `account_suspended` | Mật khẩu đúng, tài khoản bị khóa |
| 400 | `validation_failed` | Thiếu trường |

#### 8.3.5. `POST /api/v1/auth/reset-password`

Body `{"token": "...", "password": "..."}`. `200 {"message": "password_reset"}`. Lỗi `400 invalid_token`, `400 validation_failed`.

#### 8.3.6. `POST /api/v1/auth/logout-all`

Không body. `204`. Tăng `token_version`.

### 8.4. User profile và notification preferences

| Endpoint | Body / Params | Response | Lỗi |
|---|---|---|---|
| `GET /me` | — | `UserView` (như `user` trong login) | `401`, `403 account_suspended` |
| `PATCH /me` | `{"name": "..."}` | `UserView` | `400 validation_failed` |
| `POST /me/password` | `{"current_password", "new_password"}` | `200` + cùng shape với login (token mới) | `401 invalid_credentials`, `400 validation_failed` (mật khẩu mới trùng mật khẩu cũ: code `same_as_current`) |
| `GET /me/notification-preferences` | — | Danh sách mọi loại trong danh mục, kể cả loại chưa có dòng (trả `email_enabled: false`) | — |
| `PUT /me/notification-preferences` | `{"preferences": [{"type": "event_published", "email_enabled": true}]}` | Danh sách sau cập nhật | `400 validation_failed` (loại không tồn tại, trùng loại) |
| `POST /notification-preferences/unsubscribe` | `{"token": "..."}` | `200 {"type": "event_published", "email_enabled": false}` | `400 invalid_token` |

```json
{
  "data": [
    { "type": "event_published", "email_enabled": true, "consented_at": "2026-12-01T03:15:00Z" }
  ]
}
```

### 8.5. Speaker application và hồ sơ Speaker

#### 8.5.1. `POST /api/v1/me/speaker-applications`

| Mục | Nội dung |
|---|---|
| Body | `headline` (5–150), `bio` (50–5000), `expertise` (1–10 chuỗi, mỗi chuỗi 2–50), `links` (0–5 phần tử `{label 1–50, url https ≤ 2048}`), `motivation` (≤ 2000, tùy chọn) |
| Response | `201`, `Location: /api/v1/me/speaker-applications/{id}`, `SpeakerApplicationView` |
| Lỗi | `409 already_speaker`, `409 application_already_pending`, `400 validation_failed` |

```json
{
  "headline": "Backend engineer, 8 năm với Rust và PostgreSQL",
  "bio": "Tôi xây dựng hệ thống thanh toán ... (tối thiểu 50 ký tự)",
  "expertise": ["Rust", "PostgreSQL", "Distributed systems"],
  "links": [ { "label": "Blog", "url": "https://lan.dev" } ],
  "motivation": "Chia sẻ kinh nghiệm vận hành Rust trong production."
}
```

```json
{
  "id": "8d2f4b6a-1c3e-4f5a-9b7c-0d1e2f3a4b5c",
  "status": "pending",
  "headline": "Backend engineer, 8 năm với Rust và PostgreSQL",
  "bio": "Tôi xây dựng hệ thống thanh toán ...",
  "expertise": ["Rust", "PostgreSQL", "Distributed systems"],
  "links": [ { "label": "Blog", "url": "https://lan.dev" } ],
  "motivation": "Chia sẻ kinh nghiệm vận hành Rust trong production.",
  "review_note": null,
  "reviewed_at": null,
  "created_at": "2026-12-02T08:00:00Z"
}
```

#### 8.5.2. Đơn của tôi và hồ sơ Speaker

- `GET /me/speaker-applications`: phân trang, sắp xếp `-created_at`. `GET /me/speaker-applications/{id}`: `404` nếu không phải của mình.
- `GET /me/speaker-profile`, `PATCH /me/speaker-profile` (body như đơn, trừ `motivation`): chỉ khi `role=speaker`, nếu không `403 forbidden`.
- `GET /speakers/{user_id}`: `{"id", "name", "headline", "bio", "expertise", "links", "is_active_speaker"}`. `404` nếu user chưa từng có hồ sơ hoặc không có event công khai nào và hiện không là speaker. `is_active_speaker` là `true` khi `role = speaker` và `status = active` (speaker bị khóa vẫn có hồ sơ công khai, `is_active_speaker = false`).

#### 8.5.3. Admin duyệt đơn

| Endpoint | Params / Body | Response | Lỗi |
|---|---|---|---|
| `GET /admin/speaker-applications` | `status` (`pending` / `approved` / `rejected`, mặc định `pending`), `sort` (`created_at`, `-created_at`; mặc định `created_at`), phân trang | Danh sách kèm `applicant {id, name, email}` | `403` |
| `GET /admin/speaker-applications/{id}` | — | Chi tiết + `applicant` + `reviewed_by {id, name}` | `404` |
| `POST /admin/speaker-applications/{id}/approve` | `{"note": "..."}` tùy chọn (≤ 1000) | `200` đơn sau duyệt | `409 application_not_pending`, `409 applicant_not_active` |
| `POST /admin/speaker-applications/{id}/reject` | `{"note": "..."}` bắt buộc (1–1000) | `200` đơn sau từ chối | `409 application_not_pending`, `400 validation_failed` |

Quy tắc chung của mọi endpoint (đã áp dụng từ Phase 1): thiếu trường bắt buộc hoặc trường bắt buộc là `null` trả `400 invalid_request` (lỗi parse của serde); giá trị có nhưng vi phạm quy tắc (rỗng, quá dài, sai định dạng như email, URL không phải `https`, tên timezone lạ, giá trị enum lạ) trả `400 validation_failed` kèm `errors`. Giá trị không parse được theo kiểu của trường (chuỗi thời gian không phải RFC 3339, số thực hoặc chuỗi ở trường số nguyên) là lỗi kiểu nên trả `400 invalid_request`. Lỗi của object lồng nhau báo theo tên trường lá (`type`, `page_size`), lỗi phần tử list báo theo tên trường cha (`links`, `expertise`). Ví dụ với `reject`: `{}` → `invalid_request`; `{"note": ""}` → `validation_failed`, `errors.note[0].code = "length"`. `approve` chấp nhận body rỗng.

### 8.6. Event API

#### `EventView`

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
  "speaker": { "id": "3f9a1c2e-6a7b-4c1d-9e1f-2b3c4d5e6f70", "name": "Nguyễn Lan", "headline": "Backend engineer" },
  "published_at": "2026-12-05T09:00:00Z",
  "cancelled_at": null,
  "cancellation_reason": null,
  "created_at": "2026-12-03T07:00:00Z",
  "updated_at": "2026-12-05T09:00:00Z",
  "viewer": { "registration_id": null, "registration_status": null, "can_manage": false }
}
```

- `online_url` là `null` nếu người xem không thỏa `can_view_online_url`.
- `viewer` chỉ có khi request có JWT hợp lệ; với guest là `null`.
- Danh sách trả bản rút gọn: bỏ `description`, `viewer`.

#### 8.6.1. `GET /api/v1/events`

| Tham số | Kiểu | Mặc định | Ghi chú |
|---|---|---|---|
| `status` | `published` / `completed` / `cancelled` | `published` | `draft` không được chấp nhận ở endpoint public |
| `from`, `to` | RFC 3339 | `from = now` khi `status = published` | Lọc theo `starts_at` (`from` bao gồm, `to` không bao gồm) |
| `location_type` | `in_person` / `online` / `hybrid` | — | |
| `speaker_id` | UUID | — | |
| `q` | string 2–100 | — | Tìm trong `title` |
| `sort` | `starts_at`, `-starts_at`, `published_at`, `-published_at` | `starts_at` | |
| `page`, `page_size` | | 1, 25 | |

Lỗi: `400 validation_failed`.

`GET /api/v1/me/events` (Speaker) và `GET /api/v1/admin/events` (Admin) nhận cùng tham số, `status` chấp nhận thêm `draft`, mặc định không lọc trạng thái và không đặt `from`. `/me/events` yêu cầu `role = speaker` (người khác, kể cả Admin, nhận `403`). Sắp xếp theo `published_at` dùng `NULLS LAST` ở cả hai chiều. Mã lỗi tham số: `invalid_status`, `invalid_datetime`, `invalid_location_type`, `invalid_speaker_id`, `invalid_sort`, `length` (`q`), `range` (phân trang).

#### 8.6.2. `GET /api/v1/events/{event_id}`

`200 EventView`. `404 not_found` nếu không tồn tại hoặc là `draft` mà người xem không phải Owner/Admin.

#### 8.6.3. `POST /api/v1/events`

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
| `capacity` | Số nguyên 1–100000 |
| `registration_closes_at` | Tùy chọn, `<= starts_at` |
| `cancellation_deadline` | Tùy chọn, `<= starts_at` |
| `speaker_id` | Admin: tùy chọn, user phải `role=speaker`, `active`. Speaker: bỏ trống hoặc bằng chính mình |

Trường không thuộc `location.type` được bỏ qua và lưu NULL (ví dụ `online_url` khi `in_person`).

```http
POST /api/v1/events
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
  "registration_closes_at": "2026-12-20T00:00:00+07:00"
}
```

Response `201`, `Location: /api/v1/events/{id}`, `EventView` với `status: "draft"`.

Lỗi: `403 forbidden` (không phải Speaker/Admin, hoặc Speaker gửi `speaker_id` của người khác), `400 validation_failed` (kể cả `speaker_id` không đủ điều kiện, code `speaker_not_eligible`).

#### 8.6.4. `PATCH /api/v1/events/{event_id}`

Body: tập con các trường của `POST`. Quy tắc theo trạng thái ở FR-EVT-04. Thêm:

- Đổi `starts_at`/`ends_at`/mốc thời hạn: kiểm tra lại toàn bộ ràng buộc thời gian trên giá trị sau khi gộp.
- `capacity < registered_count`: `409 capacity_below_registrations`.
- Speaker gửi `speaker_id`: `403 forbidden`.
- Event `cancelled`/`completed`: `409 invalid_state_transition`.
- Lỗi khác: `404`, `403`, `400 validation_failed`.

#### 8.6.5. `DELETE /api/v1/events/{event_id}`

`204`. Chỉ `draft`; trạng thái khác `409 invalid_state_transition`.

#### 8.6.6. `POST /api/v1/events/{event_id}/publish`

Không body. `200 EventView` với `status: "published"`.

| Status | `error` | Khi nào |
|---|---|---|
| 409 | `invalid_state_transition` | Event `cancelled` hoặc `completed` (`errors: {"from": "cancelled", "to": "published"}`) |
| 400 | `validation_failed` | Thiếu speaker (`speaker_id: speaker_required`), speaker không còn hợp lệ (`speaker_not_eligible`), `starts_at` đã qua (`starts_in_past`), mốc đóng đăng ký đã qua |
| 403 / 404 | `forbidden` / `not_found` | Không phải Owner/Admin, kể cả khi quyền Speaker bị thu hồi đồng thời và commit trước (7.10.1) |

Event đã `published`: `200`, không có tác dụng phụ (không ghi outbox mới, không enqueue). Nếu enqueue sau commit lỗi, response vẫn là `200` với `status: "published"`; thông báo được `outbox_sweep` tiếp tục (2.4.1).

#### 8.6.7. `POST /api/v1/events/{event_id}/cancel`

Body `{"reason": "..."}` (1–1000). `200 EventView`. `409 invalid_state_transition` với `draft` (dùng DELETE) hoặc `completed`. Đã `cancelled`: `200`.

#### 8.6.8. `GET /api/v1/events/{event_id}/registrations`

Owner/Admin. Tham số `status` (`registered` / `cancelled`, mặc định `registered`), `sort` (`registered_at`, `-registered_at`), phân trang.

```json
{
  "data": [
    { "id": "f0e1d2c3-...", "status": "registered", "registered_at": "2026-12-06T10:00:00Z",
      "attendee": { "id": "9a8b7c6d-...", "name": "Trần Minh", "email": null } }
  ],
  "meta": { "page": 1, "page_size": 25, "total_pages": 2, "total_items": 42 }
}
```

`attendee.email` chỉ có giá trị khi người xem là Admin.

### 8.7. Event registration API

#### 8.7.1. `POST /api/v1/events/{event_id}/registrations`

Không body. Actor phải `active` (đã xác minh vì đã đăng nhập được).

```json
{
  "id": "f0e1d2c3-b4a5-4968-8776-655443322110",
  "status": "registered",
  "registered_at": "2026-12-06T10:00:00Z",
  "cancelled_at": null,
  "can_cancel_until": "2026-12-20T02:00:00Z",
  "event": { "id": "c1d2e3f4-...", "title": "Rust trong Production ...", "status": "published",
             "starts_at": "2026-12-20T02:00:00Z", "ends_at": "2026-12-20T04:00:00Z" }
}
```

| Status | `error` | `errors` | Khi nào |
|---|---|---|---|
| 201 | — | — | Tạo mới hoặc kích hoạt lại đăng ký đã hủy; `Location: /api/v1/me/registrations/{id}` |
| 404 | `not_found` | — | Event không tồn tại hoặc `draft` |
| 409 | `event_not_open_for_registration` | `{"reason": "cancelled"}`, `"completed"`, `"registration_closed"` | Event không nhận đăng ký |
| 409 | `already_registered` | `{"registration_id": "<uuid>"}` | Đã có đăng ký `registered` |
| 409 | `event_full` | — | Hết chỗ |
| 503 | `service_unavailable` | — | Lock timeout, kèm `Retry-After: 1` |

#### 8.7.2. `POST /api/v1/me/registrations/{registration_id}/cancel`

Không body. `200` registration với `status: "cancelled"`.

| Status | `error` | Khi nào |
|---|---|---|
| 404 | `not_found` | Không tồn tại hoặc không phải của mình |
| 409 | `cancellation_window_closed` | `now >= coalesce(cancellation_deadline, starts_at)` |
| 409 | `event_not_open_for_registration` | Event đã `cancelled` hoặc `completed` (`errors.reason`) |
| 503 | `service_unavailable` | Lock timeout |

Đã hủy trước đó: `200`.

#### 8.7.3. `GET /api/v1/me/registrations`

| Tham số | Giá trị | Mặc định |
|---|---|---|
| `status` | `registered` / `cancelled` | không lọc |
| `time` | `upcoming` (`event.starts_at >= now`) / `past` / `all` | `all` |
| `sort` | `registered_at`, `-registered_at`, `event_starts_at`, `-event_starts_at` | `-registered_at` |
| `page`, `page_size` | | 1, 25 |

Mỗi phần tử có `effective_status` theo bảng ở 6.7 (`registered`, `cancelled`, `event_cancelled`, `event_completed`).

### 8.8. Admin API khác

| Endpoint | Params / Body | Response | Lỗi |
|---|---|---|---|
| `GET /admin/users` | `role`, `status`, `q` (email hoặc tên), `sort` (`created_at`, `-created_at`, `email`), phân trang | `AdminUserView` (thêm `status_reason`, `last_login_at`, `email_verified_at`) | — |
| `GET /admin/users/{id}` | — | `AdminUserView` + số đăng ký, số event phụ trách | `404` |
| `POST /admin/users/{id}/suspend` | `{"reason": "1–1000 ký tự"}` | `200 AdminUserView` | `403 forbidden` (admin hoặc chính mình); đã `suspended` → `200` |
| `POST /admin/users/{id}/reactivate` | — | `200` | đã `active` → `200` |
| `POST /admin/users/{id}/revoke-speaker` | `{"reason": "..."}` | `200` | `409 invalid_state_transition` nếu không phải speaker |
| `GET /admin/events/{id}/notification-summary` | — | `{"event_id", "outbox_status", "outbox_attempts", "fanout_cursor", "fanout_upper_bound", "recipients_created", "total", "pending", "sending", "sent", "failed", "skipped"}` | `404` |
| `GET /admin/email-notifications` | `status` (mặc định `failed`), `event_id`, `sort` (`-created_at`, `-failed_at`), phân trang | Danh sách có `recipient_email` đã che một phần, `attempts`, `last_error_code`, `last_error` | — |
| `POST /admin/email-notifications/{id}/retry` | — | `202` bản ghi với `status: "pending"`. Một `UPDATE ... WHERE status = 'failed'`: `attempts = 0`, `available_at = now()`, `queued_at = now()`, xóa lỗi; sau commit enqueue unique `email:<id>` (nếu lỗi, sweep enqueue sau `requeue_after`) | `409 invalid_state_transition` nếu không phải `failed` |


---

## 9. Business Workflows

Quy ước trong sơ đồ: khối nền màu là **một transaction DB**; mũi tên `-)` là gọi bất đồng bộ (enqueue). Job trong `pg_loco_queue` được ghi qua pool riêng nên **không** thuộc transaction nghiệp vụ.

### 9.1. User Registration & Email Verification

```mermaid
sequenceDiagram
    autonumber
    actor U as Guest
    participant FE as Frontend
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

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant FE as Frontend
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
    Note over FE: Giữ token theo khuyến nghị ở 11.2, gửi Authorization Bearer ở các request sau
```

### 9.3. Speaker Application & Admin Approval

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    actor A as Admin
    participant FE as Frontend
    participant C as Controllers
    participant S as speakers service
    participant AZ as authz
    participant DB as PostgreSQL

    U->>FE: Điền đơn Speaker
    FE->>C: POST /api/v1/me/speaker-applications
    C->>C: CurrentUser + ValidJson
    C->>S: submit_application(actor, params)
    S->>AZ: can_apply_speaker(actor)
    alt role khác user
        C-->>FE: 409 already_speaker
    end
    rect rgb(230, 242, 255)
        S->>DB: INSERT speaker_applications (status = pending)
        alt Vi phạm uq_speaker_applications_one_pending
            S->>DB: ROLLBACK
            C-->>FE: 409 application_already_pending
        else OK
            S->>DB: COMMIT
            C-->>FE: 201 đơn pending
        end
    end

    A->>FE: Mở hàng đợi duyệt
    FE->>C: GET /api/v1/admin/speaker-applications?status=pending
    C-->>FE: 200 danh sách
    A->>FE: Bấm Duyệt
    FE->>C: POST /api/v1/admin/speaker-applications/{id}/approve
    C->>C: RequireAdmin
    C->>S: approve(actor, id, note)
    rect rgb(230, 242, 255)
        S->>DB: BEGIN
        S->>DB: SELECT speaker_applications WHERE pid FOR UPDATE
        alt status = approved
            S->>DB: COMMIT
            C-->>FE: 200 (idempotent)
        else status = rejected
            S->>DB: ROLLBACK
            C-->>FE: 409 application_not_pending
        else pending
            S->>DB: SELECT users WHERE id = applicant FOR UPDATE
            alt Applicant suspended hoặc role khác user
                S->>DB: ROLLBACK
                C-->>FE: 409 applicant_not_active
            else OK
                S->>DB: UPDATE speaker_applications SET approved, reviewed_by, reviewed_at
                S->>DB: UPDATE users SET role = speaker
                S->>DB: INSERT speaker_profiles ON CONFLICT (user_id) DO UPDATE
                S->>DB: COMMIT
                C-->>FE: 200 đơn approved
            end
        end
    end
    Note over U,DB: Quyền speaker có hiệu lực ngay ở request tiếp theo vì role đọc từ DB mỗi request
```

Từ chối (`/reject`) đi cùng luồng: khóa đơn, kiểm tra `pending`, `UPDATE status = rejected, review_note, reviewed_by, reviewed_at`, commit. Không đổi `users`.

### 9.4. Event Creation & Publication

```mermaid
sequenceDiagram
    autonumber
    actor SP as Speaker
    participant FE as Frontend
    participant C as EventsController
    participant S as events service
    participant AZ as authz
    participant DB as PostgreSQL
    participant Q as pg_loco_queue

    SP->>FE: Tạo event
    FE->>C: POST /api/v1/events
    C->>C: CurrentUser + ValidJson
    C->>S: create_event(actor, params)
    S->>S: Kiểm tra thời gian, location, capacity, speaker_id
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT users WHERE id IN (actor, speaker_id) ORDER BY id FOR SHARE
        S->>AZ: can_create_event với role vừa đọc
        alt Không còn là speaker/admin
            S->>DB: ROLLBACK
            C-->>FE: 403 forbidden
        else OK
            S->>DB: INSERT events (status = draft)
            S->>DB: COMMIT
            C-->>FE: 201 EventView draft
        end
    end
    Note over S,DB: Tạo draft không ghi outbox và không gửi email

    SP->>FE: Bấm Publish
    FE->>C: POST /api/v1/events/{id}/publish
    C->>S: publish_event(actor, id)
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE pid FOR UPDATE
        S->>DB: SELECT users WHERE id IN (actor, events.speaker_id) ORDER BY id FOR SHARE
        S->>AZ: can_manage_event với role/status vừa đọc
        alt Không có quyền xem
            S->>DB: ROLLBACK
            C-->>FE: 404 not_found
        else Có quyền xem nhưng không còn quyền quản lý
            S->>DB: ROLLBACK
            C-->>FE: 403 forbidden
        else status = published
            S->>DB: COMMIT (không thay đổi)
            C-->>FE: 200 EventView (idempotent)
        else status cancelled hoặc completed
            S->>DB: ROLLBACK
            C-->>FE: 409 invalid_state_transition
        else draft nhưng không đủ điều kiện (speaker không hợp lệ, thời gian đã qua)
            S->>DB: ROLLBACK
            C-->>FE: 400 validation_failed
        else draft hợp lệ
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

### 9.5. Event Publication & Email Notification

Lịch retry và lease do database quản lý (10.4); Loco chỉ chạy job đã được enqueue (`max_retries = 0`).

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

### 9.6. Event Registration

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant FE as Frontend
    participant C as RegistrationsController
    participant S as registrations service
    participant DB as PostgreSQL

    U->>FE: Bấm Đăng ký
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
        S->>DB: SELECT event_registrations WHERE event_id, user_id FOR UPDATE
        alt Đã registered
            S->>DB: ROLLBACK
            C-->>FE: 409 already_registered
        else registered_count ≥ capacity
            S->>DB: ROLLBACK
            C-->>FE: 409 event_full
        else Còn chỗ
            S->>DB: INSERT ... ON CONFLICT (event_id, user_id) DO UPDATE WHERE cancelled
            S->>DB: UPDATE events SET registered_count = registered_count + 1
            S->>DB: COMMIT
            C-->>FE: 201 registration
        end
    end
    Note over S,DB: Request đồng thời trên cùng event xếp hàng ở bước khóa event
```

### 9.7. Event Registration Cancellation

```mermaid
sequenceDiagram
    autonumber
    actor U as User
    participant FE as Frontend
    participant C as RegistrationsController
    participant S as registrations service
    participant DB as PostgreSQL

    U->>FE: Bấm Hủy đăng ký
    FE->>C: POST /api/v1/me/registrations/{id}/cancel
    C->>S: cancel(actor, registration_id)
    S->>DB: SELECT event_registrations WHERE pid AND user_id = actor (không khóa, chỉ lấy event_id)
    alt Không có
        C-->>FE: 404 not_found
    end
    rect rgb(230, 242, 255)
        S->>DB: BEGIN, SET LOCAL lock_timeout = 3s
        S->>DB: SELECT events WHERE id FOR UPDATE
        S->>DB: SELECT event_registrations WHERE id FOR UPDATE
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
            S->>DB: UPDATE event_registrations SET cancelled, cancelled_at = now WHERE status = registered
            S->>DB: UPDATE events SET registered_count = registered_count - 1
            S->>DB: COMMIT
            C-->>FE: 200 registration cancelled
        end
    end
    Note over S,DB: Thứ tự khóa event rồi registration giống luồng đăng ký, nên không deadlock
```


### 9.8. Thu hồi quyền Speaker đồng thời với publish

```mermaid
sequenceDiagram
    autonumber
    actor SP as Speaker
    actor A as Admin
    participant P as Tx publish
    participant R as Tx thu hồi
    participant DB as PostgreSQL

    SP->>P: POST /events/{id}/publish
    A->>R: POST /admin/users/{id}/revoke-speaker
    alt Publish lấy khóa trước
        P->>DB: SELECT events FOR UPDATE
        P->>DB: SELECT users (speaker) FOR SHARE
        R->>DB: SELECT users (speaker) FOR UPDATE (chờ)
        P->>DB: role = speaker, UPDATE events, INSERT outbox, COMMIT
        DB-->>R: khóa được cấp
        R->>DB: UPDATE users SET role = user, token_version + 1, COMMIT
        Note over P,R: Kết quả: event published hợp lệ, sau đó speaker mất quyền quản lý
    else Thu hồi lấy khóa trước
        R->>DB: SELECT users (speaker) FOR UPDATE
        P->>DB: SELECT events FOR UPDATE
        P->>DB: SELECT users (speaker) FOR SHARE (chờ)
        R->>DB: UPDATE users SET role = user, COMMIT
        DB-->>P: trả phiên bản đã commit, role = user
        P->>DB: ROLLBACK
        P-->>SP: 403 forbidden, không có outbox
    end
```

Hai nhánh tương ứng với hai thứ tự tuần tự hợp lệ. Không có kết quả "publish thành công dựa trên quyền đã bị thu hồi". Test: TC-SPK-CON-01.

---

## 10. Background Jobs & Email Architecture

### 10.1. Thành phần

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

Đăng ký trong `Hooks::connect_workers`: `queue.register(OutboxDispatchWorker::build(ctx))`, `queue.register(SendEmailNotificationWorker::build(ctx))` (không override `max_retries`, nên mặc định 0); `queue.register_with_retry_policy(AuthEmailWorker::build(ctx), RetryPolicy { max_retries, backoff })` với giá trị từ `settings.auth_email` [Loco 1.3, F3].

Priority: `perform_later_unique` luôn enqueue với priority mặc định 0 (F4). `AuthEmailWorker` cần priority 100 để không phải chờ sau hàng nghìn job thông báo, nên enqueue qua helper `enqueue_auth_email(ctx, args)`: ở `BackgroundQueue` gọi `ctx.queue_provider` → `Queue::enqueue_unique(AuthEmailWorker::class_name(), None, args, None, Some(100), key)`; ở chế độ khác gọi `AuthEmailWorker::perform_later(ctx, args)` để test (`ForegroundBlocking`) vẫn chạy inline (F22). Outbox và email thông báo cùng priority 0, lấy theo `run_at` (gần đúng FIFO).

Payload job chỉ chứa ID nội bộ (và `kind`, `generation` với email xác thực). Worker luôn đọc lại dữ liệu mới nhất từ DB, không tin dữ liệu chụp lúc enqueue. Không payload nào chứa token, nội dung email hay địa chỉ email.

### 10.2. Cơ chế enqueue

| Từ đâu | API | Thời điểm | Đánh dấu |
|---|---|---|---|
| Service `events::publish` | `OutboxDispatchWorker::perform_later_unique(ctx, args, format!("outbox:{id}"))` | **Sau** commit; lỗi chỉ log `warn` | Không đổi `queued_at` (sweep có thể enqueue thêm, vô hại) |
| `OutboxDispatchWorker` (fan-out) | `SendEmailNotificationWorker::perform_all_later(ctx, Vec<args>)` cho bản ghi mới của lô | Sau commit của từng lô; lỗi chỉ log | Bản ghi được insert với `queued_at = now()` |
| Task `outbox_sweep`, `email_notification_sweep` | `perform_later_unique` với key tương ứng | Mỗi phút | `queued_at = now()` đặt **trước** khi enqueue, trong cùng câu lệnh chọn việc (10.4.4) |
| Admin retry email | `SendEmailNotificationWorker::perform_later_unique` | Sau commit | `queued_at = now()` |
| `identity` service (register, resend, forgot) | `enqueue_auth_email` | Sau commit; lỗi chỉ log | — |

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

Phương án đã loại:

| Phương án | Lý do loại |
|---|---|
| Ghi thẳng vào `pg_loco_queue` trong transaction SeaORM (cùng database) | Gắn chặt vào schema nội bộ của Loco; bảng này đã đổi cột ở 1.3.0 (`attempts`, `unique_key`) và có thể đổi tiếp |
| `LISTEN/NOTIFY` | Không bền vững; mất thông báo khi không có listener |
| CDC (Debezium) + message broker | Thêm hạ tầng không cần thiết cho MVP |
| Chấp nhận mất thông báo, chỉ log | Vi phạm yêu cầu "đảm bảo tính nhất quán giữa việc xuất bản event và yêu cầu gửi thông báo" |

### 10.4. Hợp đồng retry, lease và phục hồi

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

- Speaker phụ trách và người tạo event không bị loại; họ nhận như mọi người đã đồng ý (Q14).
- `gen_random_uuid()` có sẵn từ PostgreSQL 13.
- Index phục vụ bước chọn: `ix_notification_preferences_recipients (notification_type, user_id) WHERE email_enabled` cho phép quét theo thứ tự `user_id`; join `users` theo PK.

### 10.6. Email templating

- Thư mục `src/mailers/event_notifications/event_published/` gồm `subject.t`, `html.t`, `text.t` [Loco: bắt buộc đủ 3 file]. Layout chung trong `src/mailers/shared/`. `Template::new_with_shared` không gọi được từ ứng dụng (`pub(crate)` trong `loco-rs` 1.3.1, mục 0.4), nên app tự render bằng `tera` 2.x (đã làm cho `AuthEmailWorker` trong `src/mailers/auth.rs`).
- Locals: `recipient_name`, `event.title`, `event.starts_at_local` (định dạng sẵn theo `event.timezone` trong Rust), `event.location_type`, `event.venue_name`, `speaker.name`, `event_url = ${FRONTEND_URL}/events/<pid>`, `preferences_url = ${FRONTEND_URL}/settings/notifications`, `unsubscribe_url = ${FRONTEND_URL}/unsubscribe?token=<token>`.
- **Không** đưa `online_url` vào email thông báo (chỉ người đã đăng ký mới được thấy).
- Escaping: Loco dựng Tera bằng `Tera::default()`, và tên file mẫu là `html.t`. Autoescape của Tera dựa trên phần mở rộng tên file, nên **không áp dụng** cho `html.t`. **Đã xác minh (V5, Phase 1):** test `mailers::auth::tests::user_supplied_name_is_escaped_in_html_only` render tên `<script>`. Mọi giá trị do người dùng nhập trong `html.t` phải dùng filter `| escape_html` tường minh (filter của Tera 2.x).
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
| Hết lượt | `failed`; không retry tự động. Email: admin retry (#45). Outbox: runbook (Q13) |
| `AuthEmailWorker` thất bại sau 4 lần chạy | Job `failed` trong `pg_loco_queue`. Người dùng bấm "gửi lại" (tạo thế hệ mới); operator xem bằng `cargo loco jobs dump --status failed`, có thể `cargo loco jobs retry --id <id>` [Loco]: job chạy lại chỉ gửi nếu thế hệ của nó vẫn hiện hành và yêu cầu chưa quá `auth_request_max_age` |
| Job `AuthEmailWorker` lỗi thời (thế hệ cũ, kể cả do reaper hoặc retry đưa lại) | Khóa user, thấy thế hệ lệch, kết thúc `Ok` không phát hành token |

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

### 10.13. Điểm mở rộng

Email xác nhận đăng ký, nhắc lịch, thông báo thay đổi/hủy dùng chung khung:

1. Thêm giá trị vào CHECK của `outbox_events.event_type`, `notification_preferences.notification_type`, `email_notifications.notification_type`.
2. Service ghi outbox trong transaction tương ứng (ví dụ `events::cancel` ghi `event.cancelled`).
3. Thêm nhánh trong `OutboxDispatchWorker` và hàm fan-out tương ứng trong `services::notifications`.
4. Nhắc lịch: task scheduler tạo outbox `event.reminder` cho event bắt đầu trong N giờ, `dedupe_key` theo event và mốc nhắc.

Email giao dịch (xác nhận đăng ký) là loại không cần opt-in; quyết định này cần Product xác nhận (Q14).


---

## 11. Security Architecture

Mục tiêu: kiểm soát phù hợp với MVP, không bỏ qua rủi ro có thể khai thác trực tiếp. Mỗi mục ghi rõ phần Loco lo và phần app phải làm.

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
| Lộ token qua XSS ở frontend | Lựa chọn lưu trữ phía frontend: (1) chỉ trong bộ nhớ JS, an toàn nhất nhưng mất khi tải lại trang; (2) `sessionStorage`, giữ được khi tải lại trong cùng tab nhưng script bị XSS đọc được. MVP chọn (2) kèm CSP chặt và không render HTML từ dữ liệu người dùng; không dùng `localStorage`. Cookie `HttpOnly` là lựa chọn thay thế, xem 11.8 và Q3. |
| Xoay secret | Đổi `JWT_SECRET` làm mọi token mất hiệu lực (người dùng đăng nhập lại). Chấp nhận được với MVP; không hỗ trợ nhiều key song song. |

### 11.3. RBAC

Ba vai trò, một cột `users.role`, ánh xạ sang policy trong `authz` (mục 7.10). Role luôn đọc từ DB, không đọc từ token.

### 11.4. Broken Object Level Authorization (BOLA)

- Mọi endpoint có `{id}` trong path nạp tài nguyên rồi gọi policy với actor; không có endpoint nào tin rằng "ID khó đoán thì an toàn".
- Truy vấn tài nguyên "của tôi" luôn kèm điều kiện sở hữu trong SQL (`WHERE pid = $1 AND user_id = $actor_id`), không lọc sau khi nạp.
- Tài nguyên người xem không được biết tồn tại trả `404`.
- UUID v4 làm ID công khai giảm khả năng dò, nhưng chỉ là lớp phụ.
- Có test riêng cho mỗi endpoint: user A truy cập/sửa tài nguyên của user B (mục 15.3).

### 11.5. Input validation

- Lớp 1: DTO `Deserialize` với kiểu chặt (UUID, `DateTime<Utc>`, enum) — sai kiểu bị từ chối khi parse.
- Lớp 2: `validator` (độ dài, email, URL, khoảng số) qua `ValidJson`/`ValidQuery`.
- Lớp 3: service kiểm tra quy tắc liên trường và phụ thuộc DB.
- Lớp 4: CHECK/UNIQUE/FK trong DB.
- URL (`online_url`, `links`): chỉ `https`, độ dài ≤ 2048, không chấp nhận `javascript:` hay `data:`.
- Chuỗi tự do được trim; ký tự điều khiển (trừ xuống dòng trong `description`, `bio`) bị loại.
- `limit_payload` 1 MB [Loco].

### 11.6. SQL injection

- Truy vấn qua SeaORM / sea-query, giá trị luôn là tham số bind.
- SQL thô (khóa, `ON CONFLICT`, fan-out) dùng `Statement::from_sql_and_values` với placeholder `$n`; cấm `format!` giá trị người dùng vào SQL.
- Tên cột sắp xếp lấy từ whitelist enum, không từ chuỗi người dùng.
- Mẫu `ILIKE` escape `%`, `_`, `\` trước khi bind.

### 11.7. XSS

- API trả JSON (`Content-Type: application/json`), không render HTML.
- Frontend không dùng `dangerouslySetInnerHTML` với dữ liệu người dùng; nếu render Markdown của `description`, dùng thư viện có sanitize.
- HTML email: escape tường minh mọi giá trị người dùng nhập (10.6), test bằng payload `<script>`.
- `secure_headers` middleware bật [Loco], thêm `X-Content-Type-Options: nosniff` và các header phòng thủ. **[Verify]** preset (`github`/`owasp`) không chặn CORS response.

### 11.8. CSRF

- MVP dùng `Authorization: Bearer`, **không** dùng cookie xác thực. Trình duyệt không tự đính kèm header này vào request cross-site, nên CSRF không áp dụng.
- Nếu sau này chuyển sang cookie (Loco hỗ trợ `auth.jwt.location: {from: Cookie, name: ...}`, việc đặt cookie khi login là của app): cookie `HttpOnly`, `Secure`, `SameSite=Lax` hoặc `Strict`, thêm CSRF token (double-submit) hoặc kiểm tra header `Origin` cho mọi method thay đổi trạng thái, và `allow_credentials: true` với danh sách origin cụ thể.

### 11.9. CORS

`cors` middleware [Loco], mặc định tắt, bật trong mọi môi trường có frontend khác origin:

| Khóa | Giá trị |
|---|---|
| `allow_origins` | Danh sách cụ thể từ `FRONTEND_ORIGIN` (ví dụ `https://app.example.com`). Không dùng `*` ở production. |
| `allow_methods` | `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `OPTIONS` |
| `allow_headers` | `authorization`, `content-type`, `x-request-id` |
| `expose_headers` | `x-request-id`, `retry-after`, `location` |
| `allow_credentials` | `false` (không dùng cookie) |
| `max_age` | 600 |

### 11.10. Rate limiting và brute-force

Loco không có middleware rate limit (F13). Ba lớp:

| Lớp | Phạm vi | Cơ chế | Giá trị [Target] |
|---|---|---|---|
| Edge | Theo IP | Nginx `limit_req` / Caddy / WAF của LB | `/api/v1/auth/*`: 10 request/phút/IP, burst 5. API chung: 300 request/phút/IP |
| Tài khoản | Theo email | `failed_login_attempts`, `locked_until` | 5 lần sai → khóa 15 phút |
| Hành động | Theo tài khoản | Cooldown dựa trên `*_sent_at` | Gửi lại xác minh, quên mật khẩu: 1 lần/60 giây |

- Khóa tạm trả cùng lỗi với sai mật khẩu để không lộ tài khoản; reset mật khẩu thành công thì mở khóa.
- Rủi ro chấp nhận: kẻ tấn công có thể cố ý khóa tạm tài khoản người khác 15 phút. Thời gian khóa ngắn giới hạn tác động.
- IP thật của client: bật `remote_ip` [Loco] với `source` khớp proxy (ví dụ `XRealIp` hoặc `RightmostXForwardedFor`) chỉ khi API **chỉ** nhận traffic từ proxy đó; nếu không, header có thể bị giả mạo.
- Nếu không có proxy hỗ trợ rate limit, có thể thêm limiter in-process (ví dụ crate `tower_governor`) qua `Hooks::middlewares`; nhược điểm là giới hạn tính riêng từng instance. **[Verify]** tương thích Axum 0.8 trước khi chọn.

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

- Production lấy từ secret manager của nền tảng (AWS Secrets Manager / SSM Parameter Store, hoặc secret của container platform) và inject thành env khi khởi động container.
- Không commit `.env`; repo chỉ có `.env.example` không chứa giá trị thật.
- Config Loco render `get_env` khi load (mục 13.1); production không đặt `default` cho secret để thiếu là không boot.
- `cargo loco doctor --environment production` (hoặc `<app>-cli doctor --environment production`) trước khi go-live [Loco].

### 11.13. Sensitive data logging

- Không log: mật khẩu, JWT, header `Authorization`, token xác minh/reset/unsubscribe, link chứa token, credential SMTP, nội dung email.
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

### 11.15. Database permissions

| Role DB | Quyền | Dùng bởi |
|---|---|---|
| `app_owner` | Owner schema, DDL | Chạy migration (bước release) |
| `app_runtime` | `SELECT, INSERT, UPDATE, DELETE` trên bảng app; `USAGE` trên sequence | `DATABASE_URL` của API và worker |
| `app_queue` | Owner của `pg_loco_queue` | `QUEUE_URL` |

Lý do có `app_queue`: Loco tự tạo và nâng cấp `pg_loco_queue` khi boot (`CREATE TABLE IF NOT EXISTS`, `ALTER TABLE ... ADD COLUMN IF NOT EXISTS`, `CREATE INDEX IF NOT EXISTS`), nên role kết nối queue cần quyền trên bảng đó. **[Verify]** trên staging: boot với `app_queue` không có quyền `CREATE` trên schema sau lần tạo đầu tiên. Nếu không khả thi, chấp nhận dùng `app_owner` cho `QUEUE_URL` trong MVP và ghi nhận rủi ro.

- Không role nào của app là superuser.
- Tùy chọn: thu hồi quyền `DELETE` của `app_runtime` trên `users`, `speaker_applications`, `event_registrations`, vì app không bao giờ xóa các bảng này. `events` (xóa draft), `outbox_events`, `email_notifications` (purge) vẫn cần `DELETE`.

### 11.16. Dependency security

- `cargo audit` (RustSec) và `cargo deny` (giấy phép, nguồn crate, advisory) trong CI; repo Loco đã dùng `deny.toml`.
- Commit `Cargo.lock`. Cập nhật Loco theo minor release sau khi đọc CHANGELOG, chạy toàn bộ test.
- Image Docker dựa trên `debian:bookworm-slim` (Dockerfile do `cargo loco generate deployment docker` sinh [Loco]); quét image (Trivy hoặc dịch vụ của registry).
- Không thêm crate nếu không có lý do kiến trúc; mỗi crate mới được ghi lý do trong PR.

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
| `server.middlewares.fallback` | Tắt (mặc định ở production [Loco]) |
| `server.middlewares.cors.allow_origins` | Danh sách cụ thể |
| `mailer.stub` | `false` |
| `auth.jwt.location` | `Bearer` |
| Health endpoints | Chỉ cho LB/mạng nội bộ truy cập, hoặc chấp nhận public vì không lộ dữ liệu |

---

## 12. Error Handling & Reliability

### 12.1. Nguyên tắc

- Lỗi nghiệp vụ là giá trị `AppError` có mã ổn định, không phải panic.
- Một lỗi chỉ được log **một lần**, ở nơi xử lý cuối (controller boundary trong `From<AppError>` hoặc worker).
- Lỗi `4xx` log mức `info`/`warn`; lỗi `5xx` log mức `error` kèm chi tiết nội bộ và `request_id`.
- Response không bao giờ chứa stack trace, SQL, tên constraint.

### 12.2. Danh mục mã lỗi

| HTTP | `error` | Retry được? | Mô tả |
|---|---|---|---|
| 400 | `invalid_request` | Không | JSON/query hỏng, sai kiểu |
| 400 | `validation_failed` | Không (sửa dữ liệu) | Chi tiết theo trường trong `errors` |
| 400 | `invalid_token` | Không | Token xác minh/reset/unsubscribe sai, hết hạn, đã dùng |
| 401 | `unauthorized` | Không (đăng nhập lại) | Thiếu/sai/hết hạn/bị thu hồi token (body do Loco sinh) |
| 401 | `invalid_credentials` | Không | Sai email/mật khẩu hoặc đang khóa tạm |
| 403 | `email_not_verified` | Không | Chưa xác minh email |
| 403 | `account_suspended` | Không | Tài khoản bị khóa |
| 403 | `forbidden` | Không | Không đủ quyền trên tài nguyên |
| 404 | `not_found` | Không | Không tồn tại hoặc không được xem |
| 408 | `request_timeout` | Có | Quá `timeout_request` [Loco]. Body do middleware sinh, có thể không theo shape `ErrorDetail`; frontend dựa vào status code |
| 409 | `already_registered` | Không | Đã đăng ký event |
| 409 | `event_full` | Không (có thể thử lại sau nếu có người hủy) | Hết chỗ |
| 409 | `event_not_open_for_registration` | Không | `errors.reason`: `cancelled`, `completed`, `registration_closed` |
| 409 | `cancellation_window_closed` | Không | Quá hạn hủy |
| 409 | `invalid_state_transition` | Không | Chuyển trạng thái không hợp lệ; `errors.from`, `errors.to` |
| 409 | `capacity_below_registrations` | Không | Capacity mới nhỏ hơn số đã đăng ký |
| 409 | `already_speaker` | Không | Đã là speaker/admin |
| 409 | `application_already_pending` | Không | Đã có đơn chờ duyệt |
| 409 | `application_not_pending` | Không | Đơn đã được xử lý theo hướng khác |
| 409 | `applicant_not_active` | Không | Người nộp bị khóa hoặc không còn là `user` |
| 429 | `too_many_requests` | Có, sau `Retry-After` | Vượt rate limit (thường do proxy trả) |
| 500 | `internal_server_error` | Có thể | Lỗi không mong đợi (body do Loco sinh) |
| 503 | `service_unavailable` | Có, sau `Retry-After` | Lock timeout, DB tạm không sẵn sàng |

### 12.3. Xử lý theo loại lỗi

| Tình huống | Phát hiện | Response | Log | Phục hồi |
|---|---|---|---|---|
| Invalid input | `ValidJson`, validator, service | 400 | `info` | Client sửa |
| Unauthorized | Extractor JWT | 401 | `warn` (không log token) | Client đăng nhập lại |
| Forbidden | Policy | 403 / 404 | `warn` kèm actor, resource | — |
| Not found | Truy vấn trả rỗng | 404 | `info` | — |
| Duplicate registration | Service sau khóa; lưới an toàn `23505` trên `uq_event_registrations_event_user` | 409 `already_registered` | `info` | Client coi là đã đăng ký |
| Capacity exceeded | Service sau khóa; lưới an toàn `23514` trên `ck_events_registered_count_range` | 409 `event_full` | `info` | — |
| Concurrent registration | Khóa dòng xếp hàng; `55P03` khi chờ quá `lock_timeout` | 503 + `Retry-After: 1` | `warn` | Client retry có jitter |
| Invalid state transition | Service | 409 | `info` | — |
| Database failure | `DbErr` kết nối/timeout | 503 nếu nhận diện được là tạm thời (`acquire timeout`, connection refused), còn lại 500 | `error` | `/_readiness` trả 503 để LB ngừng gửi traffic [Loco] |
| Deadlock / serialization | SQLSTATE `40P01`, `40001` | 503 | `warn` | Không xảy ra theo thiết kế khóa; nếu xuất hiện là bug cần điều tra |
| Background worker failure | Worker trả `Err` / panic | — | `error` | Outbox/email thông báo: lease hết hạn + sweep, số lần thử giới hạn bởi `attempts` (10.4). `AuthEmailWorker`: retry của Loco. Panic được Loco bắt (`catch_unwind`) và coi như `Err` |
| Email provider failure | Lỗi SMTP | — | `warn` (tạm thời), `error` (vĩnh viễn) | Mục 10.8 |
| Network timeout tới SMTP | `tokio::time::timeout` | — | `warn` | Retry; có thể gửi trùng (10.8) |
| Enqueue thất bại sau commit | Lỗi từ `perform_later*` | Không ảnh hưởng response | `warn` | Sweep (outbox, email thông báo); người dùng bấm "gửi lại" (email xác thực) |

### 12.4. Lỗi có thể retry và không nên retry

**Retry (tạm thời):** lock timeout, mất kết nối DB, pool hết connection, SMTP 4xx, SMTP timeout/kết nối, `408`, `429`, `503`.

**Không retry (vĩnh viễn hoặc do dữ liệu):** mọi lỗi validation, `401`, `403`, `404`, `409`, SMTP 5xx, địa chỉ email sai, lỗi render template, lỗi deserialize payload job.

Phía client: chỉ tự động retry `408`, `429`, `503` và lỗi mạng, tối đa 3 lần, backoff có jitter, tôn trọng `Retry-After`. `POST` đăng ký tham dự an toàn để retry vì trùng sẽ nhận `409 already_registered`.

### 12.5. Reliability theo thành phần

| Thành phần | Cơ chế |
|---|---|
| API | Stateless, nhiều instance; `/_readiness` kiểm tra DB [Loco]; graceful shutdown [Loco] |
| Worker | Dequeue `SKIP LOCKED` cho nhiều worker [Loco]; claim có điều kiện + lease có fencing token ở bảng app; lịch retry và giới hạn số lần thử trong DB; sweep phục hồi việc bị bỏ dở; reaper dọn job kẹt trong `pg_loco_queue` |
| Scheduler | Task idempotent (claim có điều kiện, unique key), chạy lặp không gây hại |
| Database | Managed PostgreSQL, backup + PITR; constraint giữ bất biến |
| Sau khi khôi phục backup | Chạy `outbox_sweep` và `email_notification_sweep` thủ công (`<app>-cli task outbox_sweep`); job trong `pg_loco_queue` được khôi phục cùng thời điểm và được xử lý lại. Fan-out tiếp tục từ `fanout_cursor` tại thời điểm khôi phục. Email có thể bị gửi lại cho bản ghi đã `sent` sau thời điểm khôi phục. Lease còn trong dữ liệu khôi phục sẽ hết hạn tự nhiên (tối đa `outbox_lease_seconds`). |

---

## 13. Configuration & Environment

### 13.1. Cơ chế config của Loco

- File `config/<env>.yaml`, ghép với `config/<env>.local.yaml` nếu có (`.local` thắng) [Loco].
- YAML được render như template trước khi parse; dùng `<%= get_env(name="X", default="...") %>` [Loco]. Không có `default` thì thiếu biến là lỗi khi boot.
- Môi trường chọn bằng `LOCO_ENV` (rồi `RAILS_ENV`, `NODE_ENV`), mặc định `development` [Loco]. **Production phải đặt `LOCO_ENV=production`**.
- Cấu hình riêng của app nằm dưới khóa `settings:` [Loco], đọc từ `ctx.config.settings` và deserialize vào `AppSettings`.

### 13.2. Loco chuẩn và app bổ sung

| Nhóm | Khóa | Thuộc |
|---|---|---|
| Server, middleware | `server.*`, `server.middlewares.*` | [Loco] |
| Database | `database.*` | [Loco] |
| Queue, worker | `queue.*`, `workers.mode` | [Loco] |
| Auth | `auth.jwt.*` | [Loco] |
| Mailer | `mailer.*` | [Loco] |
| Logger | `logger.*` | [Loco] |
| Scheduler | `scheduler.*` | [Loco] |
| Frontend URL, chính sách auth, thông báo, rate limit email | `settings.*` | [App] |

### 13.3. Biến môi trường

| Biến | Bắt buộc ở prod | Ví dụ (không phải giá trị thật) | Dùng cho |
|---|---|---|---|
| `LOCO_ENV` | Có | `production` | Chọn config |
| `DATABASE_URL` | Có | `postgres://app_runtime:<secret>@db:5432/events?sslmode=require` | SeaORM |
| `QUEUE_URL` | Có | `postgres://app_queue:<secret>@db:5432/events?sslmode=require` | Postgres queue |
| `JWT_SECRET` | Có | `<base64, 64 byte>` | JWT |
| `HOST` | Có | `https://api.example.com` | `server.host` |
| `FRONTEND_URL` | Có | `https://app.example.com` | Link trong email |
| `FRONTEND_ORIGIN` | Có | `https://app.example.com` | CORS |
| `MAILER_HOST`, `MAILER_PORT` | Có | `email-smtp.ap-southeast-1.amazonaws.com`, `587` | SMTP |
| `MAILER_USER`, `MAILER_PASSWORD` | Có | `<secret>` | SMTP auth |
| `MAIL_FROM` | Có | `Event Platform <no-reply@example.com>` | `MailerOpts.from` |
| `MAIL_DOMAIN` | Có | `example.com` | `Message-ID` |
| `UNSUBSCRIBE_TOKEN_SECRET` | Có | `<random 32+ byte>` | HMAC |
| `PORT`, `BINDING`, `LOG_LEVEL` | Không | `5150`, `0.0.0.0`, `info` | |
| `DB_MAX_CONNECTIONS` | Không | `10` | Pool SeaORM |
| `QUEUE_MAX_CONNECTIONS`, `QUEUE_NUM_WORKERS` | Không | `3`, `4` | Pool và độ song song queue, đặt khác nhau cho API và worker |
| `DB_AUTO_MIGRATE` | Không | `false` | |

### 13.4. Ví dụ `config/production.yaml` (rút gọn)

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
      body_limit: 1mb
    timeout_request:
      enable: true
      timeout: 10000
    secure_headers:
      enable: true
      preset: github
    cors:
      enable: true
      allow_origins: ["<%= get_env(name="FRONTEND_ORIGIN") %>"]
      allow_methods: ["GET", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"]
      allow_headers: ["authorization", "content-type", "x-request-id"]
      expose_headers: ["x-request-id", "retry-after", "location"]
      allow_credentials: false
      max_age: 600
    # Ghi chú: khi đã viết khóa của middleware thì phải đặt enable: true tường minh
    # (xem "Config-key-present flips the default" trong middleware catalog của Loco).
    catch_panic:
      enable: true
    request_id:
      enable: true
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
    tls: starttls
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

auth:
  jwt:
    secret: <%= get_env(name="JWT_SECRET") %>
    expiration: 86400

scheduler:
  output: stdout
  jobs:
    outbox_sweep:
      run: "outbox_sweep"
      schedule: "run every 1 minute"
    email_notification_sweep:
      run: "email_notification_sweep"
      schedule: "run every 1 minute"
    complete_past_events:
      run: "complete_past_events"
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
    password_min_length: 12
    password_max_length: 128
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
  registrations:
    lock_timeout_ms: 3000
  pagination:
    max_page_size: 100
```

**[Verify]** trước khi dùng:

- Template `get_env` trong một phần tử list YAML (`allow_origins`) render đúng.
- Cú pháp `schedule` tiếng Anh `run every 1 minute` và cron 7 trường được scheduler chấp nhận (`cargo loco scheduler --list`).
- `password_reset_ttl_minutes` hiện là hằng số `RESET_TOKEN_EXPIRATION_MIN` trong model starter; cần sửa model để đọc từ settings.
- App kiểm tra lúc boot (`after_context`) các ràng buộc giữa tham số: `outbox_lease_seconds > 2 × fanout_statement_timeout_seconds`, `email_claim_lease_seconds >= email_prepare_timeout_seconds + 10`, `email_persist_margin_seconds >= 10`, `rate_limit_max_wait_seconds <= 10`, `*_max_attempts >= 1`; sai thì không boot.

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
| `cors.allow_origins` | `["http://localhost:3000"]` | không cần | `FRONTEND_ORIGIN` |
| `scheduler` | Chạy tay khi cần | Không chạy; test gọi task trực tiếp | Trong worker process |
| `settings.notifications.max_sends_per_second` | 50 | không áp dụng | Theo quota provider |

Ngân sách connection PostgreSQL: `(DB_MAX_CONNECTIONS + QUEUE_MAX_CONNECTIONS) × số process + kết nối cho migration/admin` phải nhỏ hơn `max_connections` của server. Process API cũng mở pool queue (để enqueue), nên đặt `QUEUE_MAX_CONNECTIONS` nhỏ (2–3) cho API.


---

## 14. Deployment Architecture

### 14.1. Mô hình MVP

- **Một Docker image** chứa binary `<app>-cli` và thư mục `config/` (Dockerfile sinh bởi `cargo loco generate deployment docker` [Loco], chỉnh lại nếu cần). Template email được nhúng vào binary bằng `include_dir!` nên không cần copy thư mục `src/mailers`.
- **Hai loại container** chạy cùng image với lệnh khác nhau:
  - `api`: `<app>-cli start` (server only), 1–2 bản sao.
  - `worker`: `<app>-cli start --worker --scheduler` (worker + scheduler), **1 bản sao**.
- **PostgreSQL managed** (ví dụ Amazon RDS for PostgreSQL) có backup tự động và PITR.
- **Email**: Amazon SES qua SMTP, hoặc SMTP provider khác.
- **Reverse proxy / LB**: TLS termination, rate limit theo IP, health check `/_readiness`.
- **Frontend**: build tĩnh trên CDN/static hosting, hoặc Next.js trên nền tảng riêng. Không chung container với backend.
- Domain: `app.example.com` (frontend), `api.example.com` (backend). Phương án cùng origin (`app.example.com/api` qua proxy) bỏ được CORS; chọn tùy hạ tầng frontend (Q26).

Nền tảng chạy container (một VM với Docker Compose, ECS Fargate, Fly.io, Render, ...) là quyết định vận hành chưa chốt (Q8). Thiết kế không phụ thuộc nền tảng cụ thể, không cần Kubernetes.

### 14.2. Deployment Diagram

```mermaid
flowchart TB
    user["Người dùng"]
    dns["DNS"]

    subgraph fe_host["Frontend hosting"]
        cdn["CDN / static hosting<br/>app.example.com"]
    end

    subgraph runtime["Container runtime (VM hoặc managed container service)"]
        proxy["Reverse proxy / LB<br/>HTTPS :443, HSTS, IP rate limit<br/>api.example.com"]
        api1["api 1<br/>app-cli start"]
        api2["api 2 (tùy chọn)<br/>app-cli start"]
        worker["worker x1<br/>app-cli start --worker --scheduler"]
        migrate["migrate (one-off)<br/>app-cli db migrate"]
    end

    subgraph managed["Managed services"]
        rds[("PostgreSQL managed<br/>backup tự động + PITR<br/>TLS bắt buộc")]
        ses["Amazon SES (SMTP interface)<br/>hoặc SMTP provider"]
        secrets["Secret manager"]
        logs["Log aggregation<br/>(stdout JSON)"]
    end

    user --> dns
    user -->|"HTTPS"| cdn
    user -->|"HTTPS"| proxy
    proxy -->|"HTTP nội bộ :5150"| api1
    proxy -->|"HTTP nội bộ :5150"| api2
    api1 --> rds
    api2 --> rds
    worker --> rds
    migrate --> rds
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

**Quyết định**: development chạy chung (`cargo loco start --server-and-worker`, gọi task bằng tay khi cần); staging/production **tách** process. Lý do chính: scheduler chỉ nên chạy một bản sao, và fan-out email không được cạnh tranh tài nguyên với request người dùng. Các task đều idempotent, nên nếu lỡ chạy trùng scheduler thì chỉ tốn tài nguyên, không sai dữ liệu.

### 14.4. Scheduler

- Chạy trong container `worker` bằng `--scheduler` [Loco]. Mỗi lần chạy, scheduler tạo **subprocess** gọi task, kế thừa `LOCO_ENV` [Loco], nên mỗi lần chạy có chi phí khởi động app và mở connection. Với `outbox_sweep` và `email_notification_sweep` chạy mỗi phút, đó là hai subprocess mỗi phút; tính vào ngân sách connection (13.5).
- Nếu scheduler ngừng chạy, outbox/email bị kẹt chỉ được phục hồi khi scheduler chạy lại; cảnh báo "lease hết hạn chưa được nhận lại" (10.10) phát hiện tình trạng này.
- Khi cần nhiều bản sao worker, tách scheduler ra container riêng (`<app>-cli scheduler`) với đúng một bản sao, các worker còn lại chạy `start --worker`.

### 14.5. Local development

`docker-compose.yml` cho hạ tầng phụ thuộc; backend chạy trên máy dev bằng `cargo loco start --server-and-worker` để có vòng lặp biên dịch nhanh.

```yaml
services:
  postgres:
    image: postgres:17            # chốt theo phiên bản của dịch vụ managed sẽ dùng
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

  # Tùy chọn: chạy backend trong container giống production
  # api:
  #   build: .
  #   command: ["event_platform-cli", "start", "--server-and-worker"]
  #   environment: { LOCO_ENV: development, DATABASE_URL: ..., ... }
  #   depends_on: { postgres: { condition: service_healthy } }

volumes:
  pgdata: {}
```

Database `_test` cho `cargo test` tạo thêm trong cùng container Postgres (script init hoặc `cargo loco db create` với `LOCO_ENV=test`).

### 14.6. Quy trình release

1. CI build image, gắn tag theo commit SHA, quét lỗ hổng.
2. Chạy container one-off: `<app>-cli db migrate` với role `app_owner` (`LOCO_ENV=production`).
3. Chạy `<app>-cli doctor --environment production` [Loco] trong môi trường đích.
4. Deploy `worker` (dừng nhận job, xử lý xong job đang chạy, khởi động bản mới).
5. Rolling deploy `api`; LB chỉ chuyển traffic khi `/_readiness` trả `200`.
6. Smoke test: `/_ping`, đăng nhập, liệt kê event.

Migration phải tương thích ngược với bản code đang chạy (expand → migrate → contract) vì API cũ và mới chạy song song trong rolling deploy.

### 14.7. HTTPS, lưu trữ, backup

| Mục | Thiết kế |
|---|---|
| HTTPS | Proxy/LB giữ chứng chỉ (Let's Encrypt qua Caddy/certbot, hoặc certificate manager của cloud). HSTS `max-age` ≥ 6 tháng sau khi ổn định. |
| Persistent storage | Chỉ PostgreSQL. Container stateless, không ghi file (log ra stdout, không bật `logger.file_appender`). Không có upload file trong MVP. |
| Backup | Snapshot tự động hằng ngày + PITR, giữ 14 ngày [Target]. Bản `pg_dump` hằng tuần lưu ở tài khoản/vùng khác (tùy chọn). |
| Khôi phục | Quy trình ở 3.9 và 12.5; diễn tập mỗi quý. |

### 14.8. Hướng mở rộng khi tải tăng

Theo thứ tự, chỉ khi số liệu đo được yêu cầu:

1. Tăng tài nguyên DB, tối ưu index, tăng `num_workers`.
2. Thêm bản sao API; thêm worker (tách scheduler như 14.4).
3. Read replica cho truy vấn danh sách công khai.
4. Chuyển queue sang Redis (ADR-009) nếu queue Postgres gây tải đáng kể.
5. Tách module notification thành service riêng (ADR-010).

---

## 15. Testing Strategy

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

### 15.2. Các loại test

| Loại | Phạm vi | Ví dụ | Vị trí |
|---|---|---|---|
| Unit | Hàm thuần: policy `authz`, chuyển trạng thái, phân loại lỗi SMTP, sinh/kiểm tra token unsubscribe, parse sort/filter | `can_manage_event` với mọi tổ hợp role/sở hữu | `src/**` (`#[cfg(test)]`) |
| Integration (service + DB) | Service với DB thật | `registrations::register` trả `event_full` khi hết chỗ | `tests/services` |
| API | HTTP qua `request::<App>` | Status code, body lỗi, header `Location` | `tests/requests` |
| Database transaction | Rollback giữ nguyên dữ liệu, constraint chặn dữ liệu sai | Insert trực tiếp vi phạm `ck_events_registered_count_range` bị từ chối | `tests/models` |
| Authentication | Login, token hết hạn, token sai chữ ký, `token_version` lệch, user bị khóa | Token cũ sau reset mật khẩu → `401` | `tests/requests/auth` |
| Authorization | Ma trận 7.13 | Mỗi ô ❌ trong ma trận có ít nhất một test | `tests/requests/authz` |
| Worker | `perform` với từng nhánh | Bản ghi `sent` không bị gửi lại | `tests/workers` |
| Email | Nội dung, người nhận, escaping, link | Template với `title = "<script>"` được escape | `tests/workers`, snapshot |
| Concurrency | Nhiều task tokio song song, mỗi task một connection | Mục 15.3, 15.4 (TC-SPK-CON-01, TC-PUB-CON-01, TC-LEASE-01) | `tests/services/concurrency` |
| Failure/retry | Lỗi giả lập ở SMTP, enqueue, DB; worker dừng giữa chừng; mất lease | Mục 15.3, 15.4 (TC-FAN, TC-RETRY, TC-LEASE, TC-AUTHMAIL) | `tests/workers`, `tests/services` |
| Migration | `db migrate` từ rỗng, `db down` rồi `migrate` lại trên DB có dữ liệu mẫu | CI | CI job |

### 15.3. Test case bắt buộc

| ID | Tình huống | Chuẩn bị | Thực hiện | Kỳ vọng |
|---|---|---|---|---|
| TC-CON-01 | Nhiều người cùng đăng ký suất cuối | Event `published`, `capacity = 10`, `registered_count = 9`; 50 user | 50 task chờ `tokio::sync::Barrier` rồi cùng gọi `registrations::register` | Đúng 1 thành công, 49 `event_full` (hoặc một số `service_unavailable` nếu lock timeout, không có lỗi khác); `registered_count = 10`; `COUNT(registered) = 10` |
| TC-CON-02 | Sức chứa lớn, nhiều người | `capacity = 100`, 300 user | 300 task song song | Đúng 100 thành công; bất biến counter = count |
| TC-CON-03 | Một người gửi nhiều request đồng thời | 1 user, event còn chỗ | 20 task cùng user | Đúng 1 `201`, 19 `already_registered`; 1 dòng trong `event_registrations`; counter tăng 1 |
| TC-CON-04 | Đăng ký và hủy xen kẽ | Event gần đầy, nhiều user đã đăng ký | Song song: N task đăng ký, M task hủy | Không deadlock (không có `40P01`); counter = count; không vượt capacity |
| TC-CON-05 | Sửa capacity trong lúc đăng ký | `capacity = 10`, 8 đã đăng ký | Song song: giảm capacity xuống 8 và 5 task đăng ký | Hoặc capacity giảm thành công và mọi đăng ký sau đó `event_full`, hoặc capacity bị từ chối `capacity_below_registrations`; không có trạng thái vi phạm CHECK |
| TC-PUB-01 | Publish nhiều lần tuần tự | Event `draft` | Gọi publish 3 lần | Lần 1 `200` published; lần 2, 3 `200`, `published_at` không đổi; đúng 1 dòng `outbox_events` |
| TC-PUB-03 | Publish event đã hủy | Event `cancelled` | Publish | `409 invalid_state_transition`; không có outbox mới |
| TC-PUB-04 | Draft không bao giờ sinh email | Event `draft`, user đã opt-in | Tạo, sửa event; chạy `outbox_sweep` | Không có `outbox_events`, `email_notifications`, delivery stub rỗng |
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
| TC-AZ-01 | Speaker chưa được duyệt cố tạo event | User `role = user`, đơn `pending` | `POST /events` | `403 forbidden`; không có dòng mới |
| TC-AZ-02 | Speaker bị từ chối tạo event | Đơn `rejected` | `POST /events` | `403` |
| TC-AZ-03 | Speaker bị thu hồi dùng token cũ | Speaker có token; Admin thu hồi | `POST /events` với token cũ | `401 unauthorized` (token_version lệch); đăng nhập lại rồi gọi → `403` |
| TC-AZ-04 | User sửa event không thuộc quyền | Speaker A, event của Speaker B (`published`) | A gọi `PATCH`, `publish`, `cancel`, `DELETE`, `GET registrations` | `403 forbidden`; dữ liệu không đổi |
| TC-AZ-05 | Xem draft của người khác | Event `draft` của B | A và guest gọi `GET /events/{id}` | `404` |
| TC-AZ-06 | Speaker giả mạo `speaker_id` | Speaker A | `POST /events` với `speaker_id` của B | `403` |
| TC-AZ-07 | Hủy đăng ký của người khác | Registration của B | A gọi cancel | `404`; đăng ký của B không đổi |
| TC-AZ-08 | `online_url` không lộ | Event `online` | Guest, user chưa đăng ký gọi `GET` | `online_url = null`; user đã đăng ký thấy URL |
| TC-AZ-09 | Admin khóa admin khác / chính mình | 2 admin | `POST /admin/users/{id}/suspend` | `403` |
| TC-AUTH-01 | Đăng nhập khi chưa xác minh | User mới | Login đúng mật khẩu | `403 email_not_verified` |
| TC-AUTH-02 | Khóa tạm sau 5 lần sai | — | 5 lần sai, lần 6 đúng | Lần 6 `401 invalid_credentials`; sau 15 phút (dùng thời gian giả hoặc chỉnh `locked_until`) đăng nhập được |
| TC-AUTH-03 | Token cũ sau reset mật khẩu | Có token | Reset mật khẩu | Token cũ `401` |
| TC-AUTH-04 | Token xác minh hết hạn | `email_verification_sent_at` 25 giờ trước | Verify | `400 invalid_token` |
| TC-AUTH-05 | Không lộ email tồn tại | Email đã tồn tại và chưa tồn tại | Register, forgot, resend | Response giống hệt nhau (status, body) |
| TC-SPK-01 | Hai đơn đồng thời | User `role = user` | 2 task gửi đơn | 1 `201`, 1 `409 application_already_pending` |
| TC-SPK-02 | Hai admin duyệt/từ chối đồng thời | Đơn `pending` | Task A approve, task B reject | Một thành công, một `409 application_not_pending`; role nhất quán với trạng thái đơn |

Test TC-PUB-02 của bản v1.0 (publish đồng thời) được thay bằng TC-PUB-CON-01 ở 15.4.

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
| TC-SPK-CON-01 | Speaker S sở hữu event `draft` hợp lệ | (a) Test mở transaction T, `SELECT ... FROM users WHERE id = S FOR UPDATE`; song song gọi `events::publish` (phải chờ); T `UPDATE role = 'user'`, commit. (b) Test mở transaction T giữ `FOR SHARE` trên dòng S (như một publish đang chạy); song song gọi `speakers::revoke` và xác nhận nó chưa xong sau 500 ms; commit T. (c) 50 vòng: publish và revoke chạy đồng thời sau `Barrier` | (a) Publish trả `403 forbidden`. (b) Revoke hoàn tất ngay sau khi T commit. (c) Mỗi vòng kết thúc ở một trong hai trạng thái hợp lệ | (a) Event vẫn `draft`, không có `outbox_events`. (c) Hoặc (`status = published`, có đúng 1 outbox, publish trả `200`), hoặc (`status = draft`, không có outbox, publish trả `403`); `users.role = user` ở cả hai; không có lỗi `40P01` | Publish thành công sau khi revoke đã commit; có outbox khi publish trả lỗi; deadlock; revoke không bị chặn trong (b) |
| TC-PUB-CON-01 | Event `draft` hợp lệ | 10 task đồng thời gọi `POST /events/{id}/publish` sau `Barrier` | Mọi response `200` với cùng `published_at` | Đúng 1 dòng `outbox_events` với `dedupe_key = event.published:<id>`; `published_at` không đổi sau các lần gọi; sau khi chạy worker, mỗi người nhận đúng một `email_notifications` | Có response `409`/`500`; nhiều hơn 1 outbox; `published_at` khác nhau giữa các response |

### 15.4.1. Regression test bổ sung ở v1.2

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

### 15.5. Hạ tầng test cho lỗi email

- **Fake SMTP server**: một `tokio::net::TcpListener` trong test, kịch bản hóa phản hồi (không trả lời, `451`, `550`, `250`). Worker được trỏ tới cổng của listener bằng cách dựng `AppContext` test với mailer SMTP tùy biến. **[Verify]** `AppContext::into_builder()` có cho thay `mailer` không; nếu không, dùng một file config riêng (ví dụ `config/test_smtp.yaml` với `LOCO_ENV=test_smtp`) có `mailer.smtp.port` cố định.
- Kiểm thử thủ công với Mailpit trong development.

### 15.6. CI

1. `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`.
2. `cargo test` với service Postgres (container) cùng phiên bản production.
3. `cargo audit`, `cargo deny check`.
4. Build Docker image, quét image.
5. Migration test: migrate từ rỗng; `db down` 1 bước rồi `migrate` lại.

Mục tiêu coverage không đặt bằng con số; tiêu chí là mọi mục trong 15.3 và mọi ô ❌ trong ma trận 7.13 đều có test.

---

## 16. Development Roadmap

### Phase 1: Project Foundation

| Mục | Nội dung |
|---|---|
| Mục tiêu | Dự án Loco chạy được với PostgreSQL, auth hoàn chỉnh theo mục 7, khung lỗi và config |
| Công việc | `cargo install loco`; `loco new` chọn "Rest API (with DB and user auth)", `--db postgres --bg queue-postgres --assets none` (**Đã xác minh, V2:** với đủ 3 cờ wizard không hỏi gì và không có bước chọn template; 3 lựa chọn chính là "Rest API (with DB and user auth)". Chi tiết ở 0.4). Đặt `loco-rs = "=1.3.1"` trong `Cargo.toml` (`loco new` sinh `"1.3"`). Docker Compose (Postgres, Mailpit). Migration `extend_users`. Sửa auth controller: prefix `/api/v1/auth`, `POST verify-email`, hash token, hạn token, chặn login khi chưa xác minh, khóa tạm, `token_version`, gỡ magic link. `AuthEmailWorker` + helper `enqueue_auth_email` (request generation, phát hành token khi gửi, retry của Loco qua `register_with_retry_policy`); 4 cột thế hệ/thời điểm yêu cầu trong migration `extend_users`; config `test_queue` chạy `BackgroundQueue` cho TC-AUTHMAIL-01. `CurrentUser`, `RequireAdmin`, `ValidJson`. `AppError` + mã lỗi. `AppSettings`. Middleware (CORS, payload, timeout, secure headers). Task `create_admin`. `GET/PATCH /me`, đổi mật khẩu, logout-all. CI. |
| Dependencies | Không |
| Deliverables | Repo backend, config 3 môi trường, migration users, API auth + me, CI xanh |
| Acceptance criteria | TC-AUTH-01..05, TC-AUTHMAIL-01..02, TC-AUTH-STALE-01..05, TC-QUEUE-RETRY-01 pass; `pg_loco_queue.task_data` của job email xác thực không chứa token; `cargo loco doctor` sạch ở dev; `401`/`403` theo đúng shape `ErrorDetail`; secret không có trong repo |
| Trạng thái (2026-11-13) | **Hoàn thành, đã kiểm chứng cục bộ.** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` sạch; `cargo test --workspace` với PostgreSQL 17 và Mailpit thật: 30 unit + 99 integration pass, 0 fail. `cargo loco doctor` sạch ở dev. Bằng chứng theo từng tiêu chí: `.agents/tasks/phase1/REPORT.md`. Chưa chạy được workflow CI trên GitHub (chỉ có file `.github/workflows/ci.yaml`). Kết quả [Verify] ở 0.4 và 18.3. |

### Phase 2: Speaker Management

| Mục | Nội dung |
|---|---|
| Mục tiêu | Luồng đơn Speaker và phân quyền theo vai trò |
| Công việc | Migration `speaker_applications`, `speaker_profiles`. Module `authz` (Role, Actor, policy). Service `speakers` (duyệt khóa đơn rồi user `FOR UPDATE`; thu hồi/khóa tài khoản khóa user `FOR UPDATE`). API #18–23, #33–36, #41. Admin user API #37–40. |
| Dependencies | Phase 1 |
| Deliverables | API đơn, duyệt, thu hồi, hồ sơ speaker; policy có unit test |
| Acceptance criteria | TC-SPK-01..02, TC-AZ-09 pass; duyệt đơn đổi role trong một transaction; user không thể có 2 đơn `pending` |
| Trạng thái | **Hoàn thành 2026-11-13** (commit `01de81d`..`ff8662e` và commit `phase2 verify`). Kết quả và phạm vi hoãn: 0.5 |

### Phase 3: Event Management

| Mục | Nội dung |
|---|---|
| Mục tiêu | CRUD và vòng đời event, phân quyền theo sở hữu |
| Công việc | Migration `events`. Service `events` (create, update, delete draft, publish **chưa có outbox**, cancel), kiểm tra quyền trong transaction với `FOR SHARE` trên `users` theo thứ tự khóa 5.6. Task `complete_past_events`. API #24–30, #17, #42. Lọc, sắp xếp, phân trang. |
| Dependencies | Phase 2 (speaker eligibility, policy) |
| Deliverables | API event; tài liệu tham số lọc cho frontend |
| Acceptance criteria | TC-AZ-01, 02, 03, 04, 05, 06, 08, TC-PUB-01, 03, TC-SPK-CON-01 (phần trạng thái event/role), TC-PUB-CON-01 (phần trạng thái event) pass; CHECK constraint của `events` từ chối dữ liệu sai khi insert trực tiếp |
| Trạng thái | **Hoàn thành 2026-11-13** (commit `cc10832`..`c9481bf` và commit `phase3 verify`). Kết quả: 0.6 |

### Phase 4: Event Registration

| Mục | Nội dung |
|---|---|
| Mục tiêu | Đăng ký/hủy đúng dưới tải đồng thời |
| Công việc | Migration `event_registrations`. Service `registrations` với khóa dòng, `lock_timeout`, ánh xạ SQLSTATE. API #31, #32, #14–16. Truy vấn đối soát counter. |
| Dependencies | Phase 3 |
| Deliverables | API đăng ký; bộ test concurrency |
| Acceptance criteria | TC-CON-01..05, TC-AZ-07 pass ổn định (chạy lặp 20 lần không flake); không có deadlock |
| Trạng thái | **Hoàn thành 2026-11-14** (commit `7ab4203`..`6df00ce` và commit `phase4 verify`). Kết quả: 0.7 |

### Phase 5: Notifications

| Mục | Nội dung |
|---|---|
| Mục tiêu | Thông báo email khi publish, không mất, hạn chế trùng, theo dõi được |
| Công việc | Migration `notification_preferences`, `outbox_events`, `email_notifications`. Ghi outbox trong transaction publish. `OutboxDispatchWorker`, `SendEmailNotificationWorker` (`max_retries = 0`; claim, lease có fencing, retry trong DB theo 10.4). Fan-out keyset có checkpoint (10.5), `fanout_upper_bound` ghi trong transaction publish. Mailer + template + unsubscribe token. Task `outbox_sweep`, `email_notification_sweep` (mỗi phút), `purge_history`. Kiểm tra ràng buộc cấu hình lúc boot. API #11–13, #43–45. Cấu hình scheduler. Spike xác minh: autoescape (10.6), phân loại lỗi lettre (10.8). |
| Dependencies | Phase 3 (publish); Phase 1 (mailer config) |
| Deliverables | Luồng thông báo end-to-end; trang admin email lỗi; hướng dẫn cấu hình SES |
| Acceptance criteria | TC-PUB-04, TC-PUB-CON-01 (đầy đủ), TC-SPK-CON-01 (đầy đủ, kể cả không có outbox), TC-WRK-01..04, TC-OBX-01..02, TC-MAIL-01..07, TC-FAN-01..04, TC-FAN-BOUND-01, TC-RETRY-01..04, TC-LEASE-01..03, TC-EMAIL-LEASE-01..04 pass; gửi thật qua Mailpit ở dev; publish rồi kill worker giữa fan-out, khởi động lại → mọi người nhận trong phạm vi có đúng một bản ghi và email được gửi |
| Trạng thái | **Hoàn thành 2026-11-14** (commit `c1ed893`..`0557272` và commit `phase5 verify`). Kết quả: 0.8 |

### Phase 6: Production Readiness

| Mục | Nội dung |
|---|---|
| Mục tiêu | Sẵn sàng vận hành |
| Công việc | Load test đăng ký tranh chấp và API đọc (xác nhận [Target] ở 3.2). Log JSON, che dữ liệu nhạy cảm, truy vấn giám sát và cảnh báo (10.10). Security review theo mục 11 (BOLA, CORS, rate limit edge, headers, `cargo audit`). DB roles (11.15). Dockerfile, quy trình release (14.6), backup/PITR, diễn tập khôi phục. SES ra khỏi sandbox, SPF/DKIM/DMARC. Runbook: email lỗi, outbox kẹt, khôi phục DB. |
| Dependencies | Phase 1–5 |
| Deliverables | Môi trường staging + production; runbook; báo cáo load test và security review |
| Acceptance criteria | `doctor --environment production` sạch; smoke test pass sau deploy; diễn tập khôi phục thành công; các [Target] đã được xác nhận hoặc điều chỉnh có ghi nhận; không còn finding mức cao từ security review |

```mermaid
flowchart LR
    p1["Phase 1<br/>Foundation"] --> p2["Phase 2<br/>Speaker"]
    p2 --> p3["Phase 3<br/>Event"]
    p3 --> p4["Phase 4<br/>Registration"]
    p3 --> p5["Phase 5<br/>Notifications"]
    p4 --> p6["Phase 6<br/>Production readiness"]
    p5 --> p6
```

Phase 4 và Phase 5 có thể làm song song sau Phase 3.


---

## 17. Architecture Decision Records

Mỗi ADR có trạng thái **Accepted** cho MVP trừ khi ghi khác. Nhận định về hiệu năng/độ tin cậy chỉ dựa trên đặc tính đã biết của công nghệ, không dựa trên benchmark chưa thực hiện.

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

- **Context**: Ba nhóm quyền rõ ràng (user, speaker, admin); quyền trên event phụ thuộc người phụ trách.
- **Decision**: Một cột `users.role` với 3 giá trị; policy là hàm thuần trong `authz` kết hợp role và quan hệ sở hữu; kiểm tra bắt buộc ở service.
- **Alternatives**: Bảng `roles`/`user_roles`/`permissions` (RBAC đầy đủ); ABAC/policy engine (Casbin, Cedar); chỉ kiểm tra role ở controller.
- **Rationale**: Đủ cho yêu cầu, dễ đọc và test. Bảng quyền động là YAGNI khi chỉ có 3 vai trò cố định. Kiểm tra ở controller không đủ để chống BOLA.
- **Trade-offs**: Một user chỉ có một role, nên admin không thể đồng thời là speaker phụ trách event (`speaker_id` phải trỏ tới user `role = speaker`, xem Q22). Thêm vai trò mới cần migration và sửa code.
- **Consequences**: Ma trận 7.13 là đặc tả; mỗi ô có test. Vì role có thể đổi trong lúc một request đang chạy, mọi thao tác ghi phụ thuộc role/status đọc lại role trên dòng `users` khóa `FOR SHARE` trong transaction của nó; thu hồi/khóa tài khoản khóa `FOR UPDATE`; thứ tự khóa toàn cục ở 5.6 (7.10.1, TC-SPK-CON-01).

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

### ADR-012: JWT Bearer, kiểm tra user mỗi request, thu hồi bằng `token_version`

- **Context**: Loco cấp JWT stateless, không có refresh token, không có danh sách thu hồi (F9). Cần khóa tài khoản và thu hồi quyền có hiệu lực ngay.
- **Decision**: Access token 24 giờ trong header `Bearer`; claim `tv`; extractor nạp user và so `token_version`, `status` ở mỗi request; role luôn đọc từ DB.
- **Alternatives**: Token ngắn + refresh token (tự xây); session phía server (`auth_session` của Loco, cookie); token dài không kiểm tra DB.
- **Rationale**: Dùng đúng cơ chế Loco cung cấp (`JWTWithUser` đã nạp user), chỉ thêm một so sánh số nguyên; thu hồi tức thì không cần bảng blacklist. Bearer header tránh CSRF.
- **Trade-offs**: Một truy vấn DB mỗi request đã xác thực; người dùng phải đăng nhập lại mỗi ngày; token bị đánh cắp dùng được tới khi hết hạn hoặc bị thu hồi thủ công; token trong JS có rủi ro XSS.
- **Consequences**: Q3 quyết định có làm refresh token/cookie hay không sau MVP.

### ADR-013: Database là nguồn thẩm quyền về retry; Loco queue chỉ thực thi

- **Context**: Bản v1.0 có hai cơ chế cùng lên lịch retry cho một lỗi: retry của Loco (`max_retries`, `run_at`) và `attempts`/`available_at` + sweep của app. Claim outbox không kiểm tra `available_at`, nên job có thể chạy trước hạn. Bộ đếm của Loco không tăng khi reaper requeue và bắt đầu lại từ 0 với job do sweep tạo (F3, F5), nên không giới hạn được tổng số lần thử của một dòng.
- **Decision**: Với `OutboxDispatchWorker` và `SendEmailNotificationWorker`: `max_retries = 0`; `attempts` tăng khi claim; `available_at` là thời điểm thử tiếp; claim yêu cầu `available_at <= now()` và `attempts < max_attempts`; worker ghi kết quả rồi trả `Ok`; sweep mỗi phút enqueue dòng đến hạn hoặc có lease hết hạn (10.4).
- **Alternatives**: Loco lên lịch, DB giữ trạng thái; kết hợp cả hai với công thức đồng bộ (10.4.1).
- **Rationale**: Một nguồn sự thật cho số lần thử, thời điểm, trạng thái; giới hạn số lần thử đúng cả khi worker chết; truy vấn được bằng SQL; API enqueue của Loco không có `run_at` (F21) nên dù sao cũng cần sweep để hẹn giờ.
- **Trade-offs**: Độ phân giải retry bằng chu kỳ sweep (≤ 60 s); mỗi phút một subprocess scheduler; thêm code sweep.
- **Consequences**: `AuthEmailWorker` (không có bảng trạng thái) vẫn dùng retry của Loco; mỗi worker chỉ có một cơ chế. Reaper chỉ là vệ sinh queue. Logic retry do DB quản lý (điều kiện claim, backoff, giới hạn lượt, sweep) kiểm thử được ở `ForegroundBlocking`; retry tự động của Loco cho `AuthEmailWorker` chỉ được xác minh bằng test `BackgroundQueue` (TC-QUEUE-RETRY-01), không bằng test `ForegroundBlocking` (15.1).

### ADR-014: Email xác minh và reset mật khẩu qua `AuthEmailWorker`

- **Context**: `MailerWorker` của Loco không retry và lưu email đã render (có link chứa token plaintext) trong `pg_loco_queue.task_data` (F6). Token sinh lúc request có thể hết hạn khi job còn chờ, và job cũ có thể gửi token đã bị thay thế.
- **Decision**: Worker của app với payload `{user_id, kind, generation}`; mỗi yêu cầu được API chấp nhận tăng bộ đếm thế hệ trong `users` và xóa token cũ; thao tác thu hồi (reset thành công, đổi mật khẩu, khóa tài khoản) cũng tăng thế hệ reset; worker khóa user `FOR UPDATE` và chỉ phát hành token (32 byte từ `OsRng`, lưu SHA-256) khi thế hệ khớp; gửi bằng `deliver_now`; retry của Loco (`max_retries` 3, backoff 30 s); unique key `auth:<kind>:<user_id>:<generation>`, priority 100; cooldown theo `*_requested_at`, tách khỏi `*_sent_at`. Không thêm bảng (10.4.6, v1.2).
- **Alternatives**: Giữ `MailerWorker` (phương án A ở 10.4.6); dùng outbox + bảng trạng thái như email thông báo. Cho nhận diện job lỗi thời: dùng chung `token_version`, timestamp yêu cầu, request id, hoặc chỉ kiểm tra trạng thái user (so sánh ở 10.4.6).
- **Rationale**: Bỏ token khỏi bảng queue, loại bỏ token hết hạn hay bị thay thế trước khi gửi, có retry tự động, với chi phí một worker nhỏ. Outbox không đáng cho loại email mà người dùng tự yêu cầu lại được (ADR-008).
- **Trade-offs**: Không tự phục hồi khi process chết giữa commit đăng ký và enqueue; SMTP chấp nhận nhưng process chết trước khi trả `Ok` dẫn tới email thứ hai với token mới; reaper requeue không bị giới hạn số lần (F5).
- **Consequences**: Đường phục hồi là "gửi lại" (FR-AUTH-03, FR-AUTH-05); không cam kết email xác thực chắc chắn được gửi. Job lỗi thời (thay thế, thu hồi, retry, reaper) không phát hành token. `users` thêm 4 cột. Logic thế hệ kiểm thử ở `ForegroundBlocking` (TC-AUTH-STALE-01, 03, 05); hành vi phụ thuộc queue ở `BackgroundQueue` (TC-QUEUE-RETRY-01, TC-AUTH-STALE-02 (b), 04). Q12 quyết định có cần bảng trạng thái hay không.

### ADR-015: Fan-out theo lô có checkpoint, lease có fencing token

- **Context**: Fan-out của bản v1.0 lấy cursor từ `RETURNING` của `INSERT ... ON CONFLICT DO NOTHING`, nên cursor không tiến khi bản ghi đã tồn tại; lease 10 phút không được gia hạn, worker chạy lâu hơn lease có thể bị worker thứ hai chiếm, và worker cũ vẫn ghi được trạng thái.
- **Decision**: Keyset theo `user_id` với cursor lấy từ tập đã chọn; `fanout_upper_bound` là giới hạn ID cố định đọc trong transaction publish (không phải snapshot theo thứ tự commit, 10.5.1); checkpoint `fanout_cursor` commit cùng lô; mỗi lô bắt đầu bằng câu gia hạn lease có điều kiện `lease_token`; mọi câu ghi của worker có điều kiện `lease_token` (10.4.3–10.5).
- **Alternatives**: (1) Chỉ gia hạn lease định kỳ bằng task nền: worker treo vẫn gia hạn được nếu task nền còn chạy, và không chặn ghi của worker cũ. (2) Chỉ fencing token: chặn ghi của worker cũ nhưng worker chạy lâu vẫn mất lease. (3) Chỉ checkpoint: tiếp tục được nhưng hai worker có thể chạy song song. (4) Kết hợp lô ngắn + gia hạn trong transaction của lô + fencing token (chọn).
- **Rationale**: Gia hạn gắn với tiến độ thật (mỗi lô commit), nên worker treo sẽ mất lease; fencing token ngăn ghi đè; checkpoint giúp phục hồi không làm lại từ đầu. Chỉ dùng PostgreSQL, không cần lock service.
- **Trade-offs**: `outbox_events` thêm 7 cột và bỏ `locked_at`; `email_notifications` thêm 3 cột và bỏ `locked_at`; ràng buộc cấu hình giữa lease và `statement_timeout`.
- **Consequences**: Test TC-FAN-*, TC-LEASE-*; giám sát log `lease_lost` (10.10).
### ADR-016: Email thông báo: hạn mức trước claim, revalidate lease trước SMTP

- **Context**: v1.1 claim với lease 120 s rồi mới chờ rate limiter. Thời gian chờ hạn mức không bị chặn có thể tiêu hết lease trước khi gửi; worker khác claim lại, và fencing token chỉ chặn ghi DB, không thu hồi được email đã gửi.
- **Decision**: Thứ tự `Rate limiter → Claim → Recheck → Render → Revalidate → SMTP → Persist` (10.4.5): chờ hạn mức có giới hạn trước khi claim, hết hạn thì hoãn dòng mà không tốn lượt; lease claim ngắn (60 s) chỉ phủ recheck + render (bị chặn bởi `email_prepare_timeout`); revalidate có fencing gia hạn lease cho đúng `send_timeout + persist_margin` ngay trước SMTP và đánh dấu `send_started_at`; không bao giờ bắt đầu SMTP khi revalidate thất bại.
- **Alternatives**: Gia hạn lease định kỳ bằng task nền trong lúc chờ (worker treo vẫn được gia hạn nếu task nền còn chạy); lease dài cố định (chậm phục hồi khi crash); claim rồi chờ hạn mức có giới hạn (vẫn tiêu lease, chỉ giảm xác suất).
- **Rationale**: Thời gian chờ không còn nằm trong lease; mỗi giai đoạn có lease đều có timeout cục bộ; kiểm tra quyền sở hữu xảy ra ngay trước tác dụng phụ không thu hồi được.
- **Trade-offs**: Một permit hạn mức có thể bị bỏ phí khi claim không thành; thêm cột `send_started_at`; vẫn còn khe gửi trùng khi crash sau SMTP hoặc process bị treo giữa revalidate và SMTP (10.8).
- **Consequences**: Test TC-EMAIL-LEASE-01..04; giám sát `email_lease_lost_*`, `email_outcome_unknown_resend`, `deferred` (10.10).
---

## 18. Assumptions & Open Questions

### 18.0. Quyết định đã xác nhận

Ngày 2026-11-12, phía yêu cầu (product owner của dự án) xác nhận các quyết định MVP sau. Các giả định tương ứng ở 18.1 chuyển từ "chưa xác nhận" sang "đã xác nhận".

| ID | Quyết định | Giả định liên quan |
|---|---|---|
| Q2 | Speaker đã được duyệt tự tạo và tự publish event của mình, không cần Admin duyệt thêm | A2 |
| Q27 | Đồng ý nhận email thông báo là opt-in tường minh: checkbox **không được chọn sẵn** khi đăng ký, và trang cài đặt thông báo | A4 |
| Q28, Q29 | Giữ fan-out theo giới hạn ID (`fanout_upper_bound`) với kiểm tra điều kiện động; không yêu cầu snapshot chính xác theo thời điểm commit | A16 |
| Q3 | JWT Bearer 24 giờ, không có refresh token trong MVP | ADR-012 |
| Q6, Q12, Q14, Q22 | Giữ phương án mặc định ở 18.2 | A9 |

Chưa quyết định: hạ tầng production và Multi-AZ (Q8), region và quota Amazon SES (Q16). Phát triển và kiểm thử dùng giả định tải tạm thời A15 (Q1).
### 18.1. Giả định đã dùng trong thiết kế

Các giả định dưới đây là phương án mặc định để thiết kế tiến hành được. Chúng **chưa** được Product xác nhận và không phải yêu cầu chính thức; cột cuối mô tả hệ quả nếu quyết định thay đổi.

| ID | Giả định | Ảnh hưởng nếu sai |
|---|---|---|
| A1 | Đăng nhập yêu cầu email đã xác minh | Sửa `identity::login`, thêm kiểm tra `email_verified_at` ở các thao tác cần |
| A2 | Mỗi event có một speaker phụ trách; speaker tự publish event của mình, không cần Admin duyệt (**đã xác nhận** 2026-11-12, Q2) | Nếu cần duyệt: thêm trạng thái `pending_review` giữa `draft` và `published`, outbox chỉ ghi khi Admin duyệt; policy publish đổi thành chỉ Admin. Nếu nhiều speaker: bảng `event_speakers`, policy sở hữu đổi theo |
| A3 | Event chỉ publish một lần, không unpublish | Nếu cho unpublish: `dedupe_key` của outbox phải kèm lần publish |
| A4 | Yêu cầu gốc bắt buộc chỉ gửi cho người đã đồng ý. Thiết kế: preference `event_published` opt-in, mặc định tắt, bật bằng checkbox khi đăng ký hoặc trang cài đặt (**đã xác nhận** 2026-11-12: checkbox không chọn sẵn khi đăng ký + trang cài đặt, Q27) | Nếu mặc định bật hoặc coi mọi tài khoản đủ điều kiện là đã đồng ý: chỉ đổi giá trị mặc định khi tạo user và dữ liệu migration; thuật toán fan-out không đổi. Cần cơ sở pháp lý cho việc gửi |
| A5 | Hủy đăng ký được tới `cancellation_deadline`, mặc định `starts_at` | Thêm cấu hình mặc định (ví dụ 24 giờ trước) |
| A6 | Admin chỉ được tạo qua CLI | Thêm API cấp quyền và audit |
| A7 | Đăng ký lại sau khi hủy được phép nếu còn chỗ và còn hạn | Thêm cờ chặn |
| A8 | Hủy event không đổi trạng thái đăng ký; không gửi email hủy trong MVP | Người tham dự không được báo tự động; Admin/Speaker tự liên hệ |
| A9 | Speaker thấy tên người tham dự, không thấy email | Đổi policy `can_view_attendee_email` |
| A10 | Đơn bị từ chối có thể gửi lại ngay | Thêm cooldown |
| A11 | Không có đổi email, xóa tài khoản trong MVP | Q4, Q18 |
| A12 | Mọi user đã xác minh (kể cả speaker, admin) có thể đăng ký tham dự mọi event | Thêm quy tắc loại trừ |
| A13 | `description` là plain text/Markdown, frontend render an toàn | Nếu cần HTML: thêm sanitize phía server |
| A14 | Email viết bằng tiếng Việt, một ngôn ngữ | Q25 |
| A15 | Tải MVP vừa phải: hàng chục nghìn user, sức chứa event tới hàng nghìn | Q1; ảnh hưởng load test, pool, fan-out |
| A16 | Phạm vi duyệt của một lần publish là giới hạn ID `id <= fanout_upper_bound` (`max(users.id)` mà transaction publish nhìn thấy), không phải tập user đã commit trước publish; điều kiện nhận đánh giá khi fan-out xét tới user, kiểm tra lại trước khi gửi (**đã xác nhận** 2026-11-12, Q28, Q29) | Nếu Product cần snapshot chính xác theo thời điểm publish: chuyển sang phương án B ở 10.5.1 (chọn người nhận trong transaction publish), chấp nhận publish chậm và khóa event lâu hơn với N lớn. Nếu muốn gồm cả user mới đăng ký trong lúc fan-out: bỏ `fanout_upper_bound`, mất điểm kết thúc cố định |

### 18.2. Câu hỏi mở

| ID | Câu hỏi | Người quyết định | Mặc định tạm thời |
|---|---|---|---|
| Q1 | Tải dự kiến: số user, số event/tháng, số người tranh suất trên một event "hot", số người nhận mỗi lần publish? | Product | A15 |
| Q2 | Event của speaker có cần Admin duyệt trước khi publish? | Product | **Đã xác nhận**: không (A2, 18.0) |
| Q3 | Thời hạn phiên chấp nhận được? Có cần refresh token hoặc cookie `HttpOnly`? | Product, Security | **Đã xác nhận**: 24 giờ, Bearer, không refresh token (18.0) |
| Q4 | Yêu cầu xóa/ẩn danh tài khoản và thời gian lưu dữ liệu cá nhân? | Legal | Chưa hỗ trợ |
| Q5 | Chính sách hạn hủy mặc định toàn hệ thống? | Product | Tới `starts_at` |
| Q6 | Speaker có được xem email người tham dự? | Product, Legal | Không (A9) |
| Q7 | Có cooldown khi gửi lại đơn Speaker sau khi bị từ chối? | Product | Không (A10) |
| Q8 | Nền tảng hạ tầng (VM, ECS, Fly, ...), ngân sách cho Multi-AZ database? | Ops | Single-AZ managed PG + PITR |
| Q9 | Có cần `Idempotency-Key` tổng quát cho client mobile/mạng kém? | Engineering | Không |
| Q10 | Ngưỡng chuyển tìm kiếm sang `pg_trgm`/full-text và pagination sang keyset? | Engineering | Khi đo được truy vấn chậm |
| Q11 | Thời gian lưu `email_notifications` (chứa email người nhận)? | Legal | 180 ngày |
| Q12 | Có cần theo dõi trạng thái gửi email xác minh/reset như email thông báo? | Product | Không, dùng log và `jobs dump` |
| Q13 | Quy trình xử lý outbox `failed` (UI admin hay runbook)? | Engineering | Runbook + SQL |
| Q14 | Speaker/người tạo có nhận thông báo về event của chính mình? Email xác nhận đăng ký (sau MVP) có cần opt-in? | Product | Có nhận; email giao dịch không cần opt-in |
| Q15 | Có bắt buộc header `List-Unsubscribe` (yêu cầu bulk sender)? Nếu có, cần gửi qua `lettre` trực tiếp | Product, Ops | Link trong nội dung |
| Q16 | Region SES, quota gửi, xử lý bounce/complaint qua SNS? | Ops | Account-level suppression list |
| Q17 | Có cần CAPTCHA cho đăng ký/đăng nhập? | Security | Không trong MVP |
| Q18 | Luồng đổi email (xác minh email mới)? | Product | Ngoài MVP |
| Q19 | Sửa thời gian/địa điểm event đã publish có phải báo người đã đăng ký? | Product | Không trong MVP (điểm mở rộng 10.13) |
| Q20 | Có cần waitlist khi đầy? | Product | Không |
| Q21 | Có chấp nhận thêm crate `chrono-tz` để kiểm tra và định dạng timezone IANA? | Engineering | Có (cần cho hiển thị giờ địa phương trong email) |
| Q22 | Admin có được làm speaker phụ trách event? | Product | Không, trừ khi có tài khoản speaker riêng |
| Q23 | Giới hạn độ dài event, khoảng tạo trước tối đa? | Product | Không giới hạn ngoài `ends_at > starts_at` |
| Q24 | Có cần optimistic locking khi Admin và Speaker cùng sửa event? | Engineering | Không; ghi sau thắng, chỉ ghi trường đã gửi |
| Q25 | Ngôn ngữ email và UI (vi/en)? | Product | Tiếng Việt |
| Q26 | Frontend và API cùng origin (qua proxy) hay khác subdomain? | Engineering, Ops | Khác subdomain, CORS |
| Q27 | Đồng ý nhận email thông báo event được thu thập thế nào: checkbox khi đăng ký (mặc định bỏ chọn), trang cài đặt, hay coi mọi tài khoản đã xác minh là đồng ý? | Product, Legal | **Đã xác nhận**: opt-in tường minh, checkbox không chọn sẵn + trang cài đặt (A4, 18.0) |
| Q28 | User bật nhận email **sau** khi event được publish có nhận thông báo của event đó không? User đăng ký tài khoản sau khi publish thì sao? | Product | Nhận nếu bật trước khi fan-out xét tới mình; user có `id > fanout_upper_bound` không nhận (A16) |
| Q29 | Có yêu cầu nghiệp vụ (pháp lý, hợp đồng) bắt buộc tập người nhận phải đúng bằng snapshot tại thời điểm publish không? | Product, Legal | Không; dùng phương án A (giới hạn ID, đánh giá động) ở 10.5.1 |
| Q30 | Lý do thu hồi quyền Speaker (`reason` của #41) có cần lưu và hiển thị (cột trên `users`, bảng audit riêng) không? | Product | Chỉ kiểm tra 1–1000 ký tự và log `speaker_revoked` với pid và `reason_len`, không lưu nội dung (0.5) |

### 18.3. Điểm cần xác minh kỹ thuật ([Verify])

| ID | Nội dung | Mục | Thời điểm | Trạng thái |
|---|---|---|---|---|
| V1 | Retry tự động của Postgres queue chạy đúng như mã nguồn `v1.3.1` (đã đọc `handle_failure`, `retry_job`; tài liệu CLI mâu thuẫn). Chỉ `AuthEmailWorker` phụ thuộc | 0.3, 10.4.6 | Phase 1, TC-QUEUE-RETRY-01 | **Đã xác minh (Phase 1)**: 4 lần chạy, backoff 1/2/4 s đo được; 0.4 |
| V2 | Wizard `loco new` với đủ cờ vẫn cho chọn template "Rest API"; `Cargo.toml` dùng `loco-rs` 1.3 | 16 Phase 1 | Phase 1 | **Đã xác minh (Phase 1)**: đủ 3 cờ bỏ qua wizard; Cargo `"1.3"` → ghim `=1.3.1`; 0.4 |
| V3 | `updated_at` có được Loco/SeaORM tự cập nhật | 6.1 | Phase 1 | **Đã xác minh (Phase 1)**: không tự cập nhật, app đặt trong `before_save`; 6.1, 0.4 |
| V4 | `OnConflict` của SeaORM 2.0 biểu diễn được `DO UPDATE ... WHERE` | 6.11 | Phase 4 | **Đã xác minh (Phase 4)**: `OnConflict::action_and_where`, có unit test so khớp SQL; 0.7 |
| V5 | Autoescape Tera với file `html.t` trong mailer | 10.6 | Phase 5 | **Đã xác minh sớm (Phase 1)**: `html.t` không autoescape, dùng `escape_html`; 10.6, 0.4 |
| V6 | Phân loại lỗi `lettre` 0.11 (`is_transient`, `is_permanent`) và variant lỗi Loco tương ứng | 10.8 | Phase 5 | **Đã xác minh sớm (Phase 1)**: predicates có sẵn; Loco tự log lỗi gửi; 0.4 |
| V7 | Quyền DB tối thiểu cho role kết nối queue | 11.15 | Phase 6 | Chưa (Phase 6) |
| V8 | `get_env` trong list YAML, cú pháp scheduler `run every 1 minute` | 13.4 | Phase 1/5 | **Đã xác minh (Phase 1, 3, 5)**: `get_env` trong list YAML; cú pháp tiếng Anh và cron 7 trường được chấp nhận; đã quan sát `outbox_sweep` chạy theo lịch với `start --all`; 0.4, 0.6, 0.8 |
| V9 | Preset `secure_headers` không cản CORS | 11.7 | Phase 1 | **Đã xác minh (Phase 1)**: CORS + secure headers cùng hoạt động; 0.4 |
| V10 | Thay `mailer` trong `AppContext` cho test fake SMTP | 15.4 | Phase 5 | **Đã xác minh sớm (Phase 1)**: `into_builder().mailer(..)`; 0.4 |
| V11 | Tham số Argon2 mặc định và thời gian băm trên phần cứng production | 7.6 | Phase 6 | Chưa (Phase 6) |
| V12 | Các đường rejection JSON của Loco còn lọt khỏi `ValidJson` | 8.1 | Phase 1 | **Đã xác minh (Phase 1), có sai khác**: 404/405/408 ngoài `ErrorDetail`; 8.1, 0.4 |
| V13 | `Queue::enqueue_unique` gọi qua `ctx.queue_provider` với `AuthEmailWorker::class_name()` được worker đã đăng ký nhận (tên class khớp), và `perform_later_unique` dùng priority 0 như mã nguồn | 10.1 | Phase 1 | **Đã xác minh (Phase 1)**: priority 100 chỉ qua `Queue::enqueue_unique`; 0.4 |
| V14 | `make_interval(secs => ...)` với tham số `double precision`, `power()` và `ANY($ids)` bind đúng kiểu qua `Statement::from_sql_and_values` của SeaORM | 10.4.4, 10.5.2 | Phase 5 | **Đã xác minh (Phase 5)**: cần ép kiểu `$n::double precision`; 0.8 |
| V15 | Data-modifying CTE (`WITH batch AS (...), ins AS (INSERT ...) SELECT ...`) chạy được qua SeaORM `query_one` và trả đúng `array_agg` | 10.5.2 | Phase 5 | **Đã xác minh (Phase 5)**: qua `query_one_raw`; 0.8 |
| V16 | Retry/reaper của Loco đưa job về `queued` qua `requeue_unless_twin`, chỉ huỷ job khi có job `queued` cùng `unique_key` (đã đọc `pg.rs`); với key chứa thế hệ, job của hai thế hệ không gộp và không huỷ lẫn nhau | 10.4.6 | Phase 1, TC-AUTH-STALE-02 (b), TC-AUTH-STALE-04 | **Đã xác minh (Phase 1)**: chỉ huỷ khi trùng `unique_key`; 0.4 |
| V17 | Bộ giới hạn hạn mức trong process có `acquire_within(timeout)` (tự viết trên `tokio::time` hoặc crate nhỏ); chọn implementation và đo độ chính xác | 10.4.5, 10.11 | Phase 5, TC-EMAIL-LEASE-01 | **Đã xác minh (Phase 5)**: token bucket tự viết trên `tokio::time`; 0.8 |


---

## 19. Phụ lục

### 19.1. Loco cung cấp sẵn và phần phải tự phát triển

| Năng lực | Loco 1.3 cung cấp | App phải làm |
|---|---|---|
| HTTP server, routing | Axum router, `Routes`, `Hooks::routes`, graceful shutdown | Route `/api/v1/*` |
| Middleware | CORS, payload limit, timeout, request id, logger, catch panic, secure headers, remote IP | Cấu hình; rate limit (edge) |
| Đăng ký, đăng nhập, xác minh, reset | Starter controller/model/mailer, Argon2id, JWT | Đổi prefix, `POST verify-email`, hash token, hạn token, chặn chưa xác minh, khóa tạm, `token_version`, gỡ magic link |
| JWT | `JWT::generate_token`, extractor `JWT`, `JWTWithUser`, `Authenticable` | Claim `tv`, extractor `CurrentUser`/`OptionalUser`/`RequireAdmin` |
| Authorization | Không có | `authz`, kiểm tra trong service |
| ORM, migration | SeaORM, schema DSL, `cargo loco db *`, entity generator | Migration, CHECK/partial index bằng SQL, model method |
| Validation | Re-export `validator`, `JsonValidate*`, `ModelValidationErrors` | DTO rules, `ValidJson` để chuẩn hóa lỗi |
| Pagination | `PaginationQuery`, `fetch_page`, `PagerMeta` | Giới hạn `page_size`, filter/sort whitelist |
| Lỗi | `Error`, `ErrorDetail`, `CustomError` | `AppError`, mã lỗi, ánh xạ SQLSTATE |
| Background job | Postgres queue, `BackgroundWorker`, retry/backoff (chỉ `AuthEmailWorker` dùng), unique job, reaper, heartbeat, retention, `cargo loco jobs` | Worker, outbox, lease có fencing token, lịch retry và giới hạn số lần thử trong bảng app, fan-out có checkpoint, sweep |
| Scheduler | Cron/English schedule, chạy task | Task |
| Email | Mailer SMTP, template Tera, stub, `deliver_now` | Mailer thông báo, template, phân loại lỗi, trạng thái theo người nhận, unsubscribe |
| Config | YAML theo env, `get_env`, `settings` | `AppSettings` |
| Health | `/_ping`, `/_health`, `/_readiness` | — |
| Deploy | `generate deployment docker/nginx`, `doctor` | Quy trình release, DB roles, backup |
| Test | `boot_test`, `request`, mailer deliveries, `ForegroundBlocking` | Test concurrency, fake SMTP |

### 19.2. DDL tham chiếu

DDL dưới đây mô tả **schema đích** sau khi chạy hết migration. Migration thực tế viết bằng Loco DSL + SQL thô; bảng `users` gốc do migration starter tạo. Dùng DDL này để review và đối chiếu, không chạy trực tiếp ở production.

```sql
-- users: phần bổ sung trên bảng của starter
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
  ADD CONSTRAINT ck_users_role CHECK (role IN ('user','speaker','admin')),
  ADD CONSTRAINT ck_users_status CHECK (status IN ('active','suspended')),
  ADD CONSTRAINT ck_users_status_reason CHECK (status = 'active' OR status_reason IS NOT NULL),
  ADD CONSTRAINT ck_users_counters CHECK (token_version >= 0 AND failed_login_attempts >= 0
                                         AND email_verification_generation >= 0 AND password_reset_generation >= 0);
CREATE INDEX ix_users_role_status ON users (role, status);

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

CREATE TABLE events (
  id                      bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                     uuid NOT NULL,
  title                   varchar(200) NOT NULL,
  description             text NOT NULL,
  starts_at               timestamptz NOT NULL,
  ends_at                 timestamptz NOT NULL,
  timezone                varchar(64) NOT NULL DEFAULT 'UTC',
  location_type           varchar(16) NOT NULL,
  venue_name              varchar(200),
  venue_address           varchar(500),
  online_url              varchar(2048),
  capacity                integer NOT NULL,
  registered_count        integer NOT NULL DEFAULT 0,
  registration_closes_at  timestamptz,
  cancellation_deadline   timestamptz,
  speaker_id              bigint REFERENCES users(id) ON DELETE RESTRICT,
  created_by              bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  status                  varchar(16) NOT NULL DEFAULT 'draft',
  published_at            timestamptz,
  cancelled_at            timestamptz,
  cancellation_reason     text,
  completed_at            timestamptz,
  created_at              timestamptz NOT NULL DEFAULT now(),
  updated_at              timestamptz NOT NULL DEFAULT now(),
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
    AND (cancellation_deadline IS NULL OR cancellation_deadline <= starts_at)),
  CONSTRAINT ck_events_speaker_required CHECK (status = 'draft' OR speaker_id IS NOT NULL),
  CONSTRAINT ck_events_status_timestamps CHECK (
    (status = 'draft' AND published_at IS NULL)
    OR (status = 'published' AND published_at IS NOT NULL)
    OR (status = 'cancelled' AND published_at IS NOT NULL AND cancelled_at IS NOT NULL AND cancellation_reason IS NOT NULL)
    OR (status = 'completed' AND published_at IS NOT NULL AND completed_at IS NOT NULL))
);
CREATE INDEX ix_events_status_starts_at ON events (status, starts_at);
CREATE INDEX ix_events_speaker_starts_at ON events (speaker_id, starts_at DESC);
CREATE INDEX ix_events_created_by ON events (created_by);
CREATE INDEX ix_events_published_ends_at ON events (ends_at) WHERE status = 'published';

CREATE TABLE event_registrations (
  id             bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid            uuid NOT NULL,
  event_id       bigint NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  user_id        bigint NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  status         varchar(16) NOT NULL DEFAULT 'registered',
  registered_at  timestamptz NOT NULL DEFAULT now(),
  cancelled_at   timestamptz,
  created_at     timestamptz NOT NULL DEFAULT now(),
  updated_at     timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_registrations_pid UNIQUE (pid),
  CONSTRAINT uq_event_registrations_event_user UNIQUE (event_id, user_id),
  CONSTRAINT ck_event_registrations_status CHECK (status IN ('registered','cancelled')),
  CONSTRAINT ck_event_registrations_cancel CHECK (
    (status = 'registered' AND cancelled_at IS NULL)
    OR (status = 'cancelled' AND cancelled_at IS NOT NULL))
);
CREATE INDEX ix_event_registrations_user_registered ON event_registrations (user_id, registered_at DESC);
CREATE INDEX ix_event_registrations_event_status ON event_registrations (event_id, status, registered_at);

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

Ghi chú: Loco `ColType::PkAuto` có thể sinh cột identity hoặc `bigserial` tùy phiên bản sea-query; cả hai đều tương đương về mặt thiết kế.

### 19.3. Truy vấn đối soát

```sql
-- Bất biến counter đăng ký: kết quả phải rỗng
SELECT e.id, e.registered_count, COUNT(r.id) FILTER (WHERE r.status = 'registered') AS actual
FROM events e
LEFT JOIN event_registrations r ON r.event_id = e.id
GROUP BY e.id
HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.status = 'registered');

-- Event published nhưng không có outbox: kết quả phải rỗng
SELECT e.id FROM events e
WHERE e.status IN ('published','cancelled','completed')
  AND NOT EXISTS (SELECT 1 FROM outbox_events o WHERE o.dedupe_key = 'event.published:' || e.id::text);

-- Role speaker không có hồ sơ: kết quả phải rỗng
SELECT u.id FROM users u
WHERE u.role = 'speaker' AND NOT EXISTS (SELECT 1 FROM speaker_profiles p WHERE p.user_id = u.id);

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

Chạy định kỳ (task hoặc giám sát) và cảnh báo khi có kết quả. Truy vấn thứ hai chỉ đúng trong thời gian giữ outbox (30 ngày); sau khi purge, giới hạn theo `published_at > now() - interval '30 days'`.

### 19.4. Kiểm tra nhất quán giữa các phần

| Kiểm tra | Kết quả |
|---|---|
| Enum trạng thái giống nhau ở FR (2), ERD/bảng (6), DDL (19.2), API (8), workflow (9) | `users.role` 3 giá trị, `users.status` 2, `speaker_applications.status` 3, `events.status` 4, `event_registrations.status` 2, `outbox_events.status` 4, `email_notifications.status` 5 |
| Mọi mã lỗi dùng trong API (8) và workflow (9) có trong danh mục 12.2 | Có |
| Mọi FR có endpoint tương ứng | FR-AUTH-01..07 → #1–7; FR-USER-01..06 → #8–16; FR-SPK-01..08 → #18–23, #33–36, #41; FR-EVT-01..10 → #17, #24–31, #42, task `complete_past_events`; FR-REG-01..03 → #14–16, #32; FR-NOTI-01..07 → worker, task, #11–13, #43–45; FR-ADM-01..06 → #37–45, task `create_admin` |
| Mọi ô ❌ của ma trận phân quyền (7.13) có test | TC-AZ-01..09 và test theo ma trận ở 15.2 |
| Transaction boundary (5.6) khớp sequence diagram (9) | Publish khóa event rồi `users` `FOR SHARE`, ghi outbox (kèm `fanout_upper_bound`) trong tx; enqueue sau commit; đăng ký khóa event trước registration; thu hồi Speaker chỉ khóa `users`; mỗi lô fan-out là một tx bắt đầu bằng gia hạn lease có fencing; gửi email ngoài tx |
| Thứ tự khóa (5.6) khớp mọi use case | `speaker_applications` → `events` → `users` (theo `id`) → `event_registrations`; outbox/email chỉ khóa trong tx riêng của worker |
| SQL (7, 10.4, 10.5) chỉ dùng cột có trong DDL (19.2) | `available_at`, `queued_at`, `lease_token`, `lease_expires_at`, `send_started_at`, `fanout_upper_bound`, `fanout_cursor`, `recipients_created`, `failed_at`, `email_verification_generation`, `email_verification_requested_at`, `password_reset_generation`, `reset_requested_at` có ở cả mục 6 và 19.2; không còn `locked_at`, `email_lease_seconds` |
| Retry config khớp giữa 10.1, 10.4.7, 13.4 | Outbox/email thông báo: Loco `max_retries = 0`; `outbox_max_attempts` 6, base 60 s, cap 1800 s, lease 300 s; `email_max_attempts` 5, base 60 s, cap 3600 s, lease claim 60 s + cửa sổ gửi 60 s; sweep mỗi phút; `requeue_after_seconds` 300. `AuthEmailWorker`: `max_retries` 3, backoff 30 s. Reaper `age_minutes` 10 độc lập với lease của app |
| Test (15.3, 15.4) kiểm chứng cơ chế đã chọn | Không test nào dựa vào retry của Loco cho outbox/email thông báo. Chạy `BackgroundQueue`: TC-QUEUE-RETRY-01, TC-AUTHMAIL-01, TC-AUTH-STALE-02 (b), TC-AUTH-STALE-04, TC-OBX-02. Không test `ForegroundBlocking` nào được dùng làm bằng chứng cho cơ chế queue |
| Email thông báo: lease bao phủ thời gian thực tế | Chờ hạn mức trước claim; lease claim 60 s ≥ prepare 10 s + 10; revalidate gia hạn `send_timeout` 30 s + margin 30 s; mọi câu ghi có `lease_token` (10.4.5, 13.4) |
| Email xác thực không phát hành token cho yêu cầu lỗi thời | Thế hệ trong job so với `users.*_generation` dưới `FOR UPDATE`; mọi thao tác tăng thế hệ xóa token; unique key chứa thế hệ (6.3, 7.5, 7.7, 10.4.6) |
| `fanout_upper_bound` được mô tả là giới hạn ID | 1.5 (A16), 2.6 (FR-NOTI-02), 6.9, 10.5.1, ADR-015, 18 (A16, Q28, Q29) |
| Roadmap phủ mọi bảng và endpoint | Phase 1: users, #1–10; Phase 2: speaker tables, #18–23, #33–41; Phase 3: events, #17, #24–30, #42; Phase 4: registrations, #14–16, #31–32; Phase 5: notification tables, #11–13, #43–45 |

### 19.5. Tài liệu tham khảo

- Loco documentation: https://loco.rs/docs/
- Loco repository: https://github.com/loco-rs/loco. Mã nguồn đối chiếu ở tag `v1.3.1` (commit `3ddc279`, 2026-11-05) cho hành vi queue/mailer; bản v1.0 của tài liệu đối chiếu `master` tại commit `0fce092` (2026-11-06)
  - `website/src/content/docs/docs/how-to/choose-queue-backend.md`, `add-worker.md`, `send-email.md`, `jwt-auth.md`, `hash-passwords.md`, `validate-requests.md`, `schedule-jobs.md`, `deploy.md`
  - `website/src/content/docs/docs/reference/configuration.md`, `middleware.md`, `errors.md`, `query-pagination.md`, `schema-dsl.md`, `cli.md`, `hooks.md`
  - `src/bgworker/mod.rs` (`RetryPolicy`, `perform_later*`, `Queue::enqueue_unique`, `register_with_retry_policy`), `src/bgworker/sql.rs` (`handle_failure`, `run_with_heartbeat`), `src/bgworker/pg.rs` (`dequeue`, `retry_job`, `heartbeat`, `enqueue_unique`), `src/app.rs` (`AppContext`), `src/mailer/mod.rs`, `src/mailer/template.rs`, `src/auth/jwt.rs`, `src/boot.rs`, `src/controller/monitoring.rs`, `CHANGELOG.md`
  - `loco-new/base_template/` (starter auth, users migration, config templates)
- SeaORM `QuerySelect` (`lock_exclusive`, `lock_shared`, `lock_with_behavior`): https://docs.rs/sea-orm/latest/sea_orm/query/trait.QuerySelect.html
- Amazon SES SMTP endpoints và cổng: https://docs.aws.amazon.com/ses/latest/dg/smtp-connect.html
