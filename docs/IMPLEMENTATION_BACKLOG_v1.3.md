# Implementation Backlog v1.3 (Trạng thái sau khắc phục Phase 6 trên `main`)

> **Trạng thái tổng quát (2026-11-15, working tree chưa commit atop HEAD `ce151f1`):** Toàn bộ hạng mục mã nguồn, migration, frontend, script vận hành và test tự động thuộc phạm vi kiểm chứng cục bộ đã được hiện thực và chạy xanh sau lần sửa mã cuối (`cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --lib` `153 passed / 1 ignored`, `cargo test --test mod -- --test-threads=1` `442 passed`, `cargo test --test e2e -- --test-threads=1` `312 passed`, frontend `24 passed`, `deploy/rehearsals/test_m5_gate_and_release.sh` thoát `0`).
>
> **Cổng bên ngoài & quyết định vẫn mở (`Phase 6 Acceptance = Pending` tại đường cơ sở `2026-11-15`; cập nhật Wave 2 `v1.11` ngày `2026-11-18` bên dưới):**
> - AWS S3 thật (**V27**, **V28** AWS S3 leg, **V35** AWS S3 max-PUT) — mọi bài thử S3 vừa qua chạy trên MinIO cục bộ / STS Policy B / mock S3 server *(cập nhật `v1.11` Finding 12: bổ sung ma trận chốt phương án lưu trữ MinIO tự chủ vs AWS S3 Policy A/B trong `docs/verification/`).*
> - Benchmark Argon2 chế độ release (**V11**: `argon2id_release_timing` còn `#[ignore]` ở debug; *cập nhật `v1.11` Finding 12: nâng cấp đo `p50`/`p95`/`max` cho cả `hash` và `verify` + lưu biên bản `--release` trong `docs/verification/`*).
> - Diễn tập dừng-rồi-migrate trên stack Docker Compose đa container thật với binary cũ (**V51**; `test_m5_gate_and_release.sh` dùng PostgreSQL 17 thật nhưng stub CLI `docker compose`; *cập nhật `v1.11` Finding 12: bổ sung kịch bản diễn tập đa container và biên bản kiểm chứng trong `docs/verification/`*).
> - Quyết định mở & đóng cổng bảo mật ở Wave 2 (`v1.11`, `2026-11-18`):
>   - **`V53` (`Q51` audit DB) → Closed in code (`v1.11` Finding 11):** bảng kiểm toán hợp nhất bất biến `admin_audit_logs` (`REVOKE UPDATE, DELETE`, `API-102` `GET /api/v1/admin/audit-logs`).
>   - **`V26` / `V29` (`R2` / `RR2` ghi đè trong TTL PUT 600s) → Closed in code (`v1.11` Finding 12):** cột `speaker_submission_files.etag` + rào chắn TOCTOU `stat_before`/`stat_after` ở `API-27` + kiểm tra `etag`/`size_bytes` (`409 file_integrity_mismatch`) trước mọi presigned GET (`API-29`, `API-42`, `API-75`) + `submission_file_cleanup mode:audit` (không còn phụ thuộc `Risk Acceptance Proposed` cho `V26`).
>   - **`SEC-13` & `SEC-14` → Closed in repo (`v1.11` Finding 12):** ghim SHA 40 ký tự cho toàn bộ GitHub Actions + quét ảnh Trivy (`CRITICAL,HIGH`) + gỡ biến thừa `FRONTEND_ORIGIN`.
>   - Còn chờ quyết định Product/Chủ rủi ro riêng: `Q47`, `Q48`, `Q49`, `Q50`+`Q39`, và `ADR-022`/`Q44` (hoãn quét mã độc ClamAV ở MVP).
>
> Nguồn sự thật: `docs/SYSTEM_DESIGN.md` §18.3 (V27–V53) và §18.4 (ma trận **13 Blocking / 7 Conditionally Blocking / 7 Non-blocking**, giữ nguyên phân loại chặn).

## 1. Quy tắc ưu tiên (khớp §18.4)

| Mức | Tương ứng §18.4 | Nghĩa | V-id (phân loại giữ nguyên) |
|---|---|---|---|
| **P0** | Blocking | Bảo mật, phân quyền, toàn vẹn dữ liệu, thực thi hạn mức, mất dữ liệu, an toàn migration/cutover; phải đóng kèm bằng chứng trước nghiệm thu Phase 6 | V27, V28, V31, V32, V35, V36, V37, V38, V43, V44, V49, V51, V52 (13) |
| **P1** | Conditionally Blocking | Lỗi chức năng ảnh hưởng tiêu chí chấp nhận/luồng quan trọng; chỉ hoãn khi có đánh giá và chấp nhận rủi ro bằng văn bản | V34, V39, V40, V41, V42, V46, V48 (7) |
| **P2** | Non-blocking | Lệch tài liệu hoặc cải tiến không thiết yếu | V29, V30, V33, V45, V47, V50, V53 (7) |

## 2. Danh mục & trạng thái hiện hành (`2026-11-15`)

### BL-01 – Quota upload theo `(user, event)` có khóa tuần tự — **P0** (F01; V31, V32; kèm V33 P2)
- **Trạng thái:** **Verified locally (V31, V32, V33)**; Q47 (nếu mở rộng lên toàn tài khoản) vẫn mở.
- **Hiện thực:** `src/models/speaker_submission_files.rs` (`count_inits_since_for_user_event`, `acquire_user_event_upload_quota_lock` dùng `pg_advisory_xact_lock(hashtextextended(...))`), `src/services/submission_files.rs`, migration mới `migration/src/m20261306_000001_add_participation_user_event_index.rs` (`ix_event_participations_user_event` trên `(user_id, event_id, participation_type)`).
- **Bằng chứng:** `minio_upload_quota_enforced_across_withdraw_resubmit_and_concurrency` (xanh); PostgreSQL `EXPLAIN (ANALYZE, BUFFERS)` dùng `Index Scan using ix_event_participations_user_event` (`Planning Time: 3.342 ms`, `Execution Time: 0.034 ms`).

### BL-02 – Biên grace khi purge object — **P0** (F04; V36)
- **Trạng thái:** **Verified locally (MinIO + PG 17)**.
- **Hiện thực:** `claim_purge_batch` (`src/models/speaker_submission_files.rs`) dùng `greatest(ended_at, upload_expires_at + make_interval(secs => pending_upload_grace_seconds)) <= now()`.
- **Bằng chứng:** `minio_presign_remaining_ttl_and_cleanup_purge_grace_boundary` (`tests/requests/submission_files.rs`).

### BL-03 – Ký PUT bằng thời lượng còn lại — **P0** (F04; V37)
- **Trạng thái:** **Verified locally (MinIO + PG 17)**.
- **Hiện thực:** `compute_remaining_upload_presign_ttl` (`src/services/submission_files.rs`) ký URL PUT bằng `max(1s, upload_expires_at - now())`.
- **Bằng chứng:** `minio_presign_remaining_ttl_and_cleanup_purge_grace_boundary`.

### BL-04 – Kiểm chứng PUT đang chạy qua expiry — **P0** (F04; V35)
- **Trạng thái:** **Partially Verified (MinIO đã chạy; AWS S3 thật Pending)**.
- **Bằng chứng:** `minio_slow_put_spanning_expiry_and_grace_purge_behavior` (`tests/requests/submission_files.rs`): chạy với `--nocapture` ghi nhận `25 MiB (26214400 bytes) PUT=393ms, complete_upload=40ms (ttl=600s, grace=3600s)`; hành vi tương đương trên AWS S3 thật qua WAN vẫn Pending khi có S3 staging.

### BL-05 – Retention đơn `pending` khi event `completed` — **P0** (F05; V38)
- **Trạng thái:** **Verified locally (MinIO + PG 17)**; Q48 vẫn mở (hiện dùng mặc định đề xuất `30` ngày từ `events.completed_at`).
- **Hiện thực:** `soft_delete_expired_retention` (`src/models/speaker_submission_files.rs`) và Query 8 trong `deploy/monitoring/queries.sql`.
- **Bằng chứng:** `minio_completed_event_pending_submission_retention_and_approved_kept`.

### BL-06 – Policy owner-only và test Admin trên `/me/*` — **P0** (F08; V43, V44)
- **Trạng thái:** **Verified locally**.
- **Hiện thực:** Xóa `can_view_participation`/`can_view_registration`, thay bằng `can_view_own_participation(actor_id, owner_id)` trong `src/authz/policies.rs`.
- **Bằng chứng:** `tc_az_04_and_tc_az_10_submissions_me_routes_are_owner_only_even_for_admin`, `tc_az_10_admin_on_me_registrations_gets_404_while_admin_attendee_route_returns_200`, `minio_admin_me_download_blocked_and_mixed_ids_return_404`.

### BL-07 – Cổng M5 thống nhất: manifest + disposition — **P0** (F10; V49; kèm V50 P2)
- **Trạng thái:** **V49 Partially Verified** (`m5_gate.sh` + PG 17 host test pass với stub `docker compose`; vẫn chờ `Q39`/`Q50` và chạy với dữ liệu staging thật); **V50 Deferred (Non-blocking)** (`DROP` vật lý chưa chạy).
- **Hiện thực:** `deploy/m5_gate.sh`, precheck `m20261305_000001_contract_legacy_speaker.rs`.
- **Bằng chứng:** `tc_mig_05_m5_precheck_and_non_destructive_state` (`tests/migration/tc_mig.rs`), `deploy/rehearsals/test_m5_gate_and_release.sh` (`TC-MIG-05 (a..h)` gồm 3 ca tamper `*_present=false` trên PG 17 thật).

### BL-08 – Quy trình stop-then-migrate — **P0** (F11; V51)
- **Trạng thái:** **Partially Verified** (`release.sh --maintenance` đã hiện thực và pass ở host PG 17 với stub `docker compose`; diễn tập stack Compose đa container thật với binary cũ còn **Pending**).
- **Hiện thực:** `deploy/release.sh` (`--maintenance`).
- **Bằng chứng:** `deploy/rehearsals/test_m5_gate_and_release.sh` (`TC-MIG-09`).

### BL-09 – Bảo vệ Admin `active` cuối cùng ở API đổi vai trò — **P0** (V52; kèm V53 P2)
- **Trạng thái:** **V52 Verified locally**; **V53 Closed in Wave 2 (`v1.11`, 2026-11-18 — Verified locally)** *(lịch sử `2026-11-15`: Open / Condition-dependent theo Q51)*.
- **Hiện thực (V52 & V53):** `AppError::LastAdminProtected` (`409 last_admin_protected`, `src/errors.rs`), `can_demote_active_admin` (`src/authz/policies.rs`), `lock_actor_and_target_for_update` + khóa tập Admin `active` theo `id` tăng dần trong `src/services/admin_users.rs` (`change_role`, `suspend`, `reactivate`), cùng khóa `FOR SHARE` theo `id` tăng dần trong `src/services/events.rs` (`lock_actor_and_optional_speaker_for_share`). Comment `src/tasks/create_admin.rs:5` đã cập nhật. Ở Wave 2 (`v1.11`, Finding 11), bổ sung bảng append-only `admin_audit_logs` (`REVOKE UPDATE, DELETE ON admin_audit_logs FROM app_runtime;` trong `deploy/postgres/harden.sql`, không lưu PII/secret trong `metadata`) ghi trong cùng transaction cho đổi vai trò (`API-49`), khóa/mở khóa (`API-45/46`), xác minh thủ công (`API-57`), công bố/hủy/xóa nháp sự kiện (`API-33..35`), promote hàng chờ (`API-67/68`), và đổi chính sách sở hữu email (`API-63`), hiển thị qua `API-102` (`GET /api/v1/admin/audit-logs`).
- **Bằng chứng:** `tc_role_07..09` (`tests/requests/admin_users.rs`), `role_concurrency::*` (`6/6`, `tests/services/role_concurrency.rs`), `suspend_and_reactivate_racing_demote_never_deadlock_or_bypass_authz`, `tests/requests/admin_audit_logs.rs`, `tests/queue/db_roles.rs`.

### BL-10 – Kiểm chứng storage trên AWS S3 thật — **P0** (V27, V28; hạ tầng)
- **Trạng thái:** **V27 Partially Verified (raw-S3/retry logic verified; AWS S3 thật Pending)**; **V28 Partially Verified (MinIO STS Policy B verified; AWS S3 thật Pending)**.
- **Hiện thực:** `build_raw_s3_operator` + `SubmissionStorage::RawS3` bỏ qua `RetryLayer` của OpenDAL để bảo toàn 404/403/5xx, `classify_opendal_error` sửa phân loại lỗi (`src/services/submission_files.rs`).
- **Bằng chứng:** `classify_storage_errors_per_design_4_5_9`, `retry_layer_wrapped_opendal_adapter_and_raw_s3_classification` (đọc stream qua `read_magic_prefix`), `minio_sts_policy_b_without_list_bucket_v28`. Còn thiếu: biên bản staging AWS S3 thật (hoặc quyết định Production dùng MinIO).

### BL-11 – Test đua cho `complete` — **P1** (F03; V34)
- **Trạng thái:** **Verified locally on MinIO**.
- **Bằng chứng:** `minio_complete_and_delete_barrier_concurrency_races` (`tests/requests/submission_files.rs`) phủ cả 3 kịch bản (i)/(ii)/(iii) bằng `Barrier`.

### BL-12 – Uploader UI — **P1** (F12; V40)
- **Trạng thái:** **Verified locally**.
- **Hiện thực:** `frontend/src/components/submissions/SlideUploader.tsx` chỉ hiện nút thử xác minh lại khi lỗi `503`/`500` của API-27 và xóa `pendingFileId` sau `400`/`409`/lỗi PUT.
- **Bằng chứng:** `RoleAndSubmissionFlow.test.tsx` (`12` test, tổng frontend `4` file / `24 passed`).

### BL-13 – Hành vi UI đơn `pending` + event `completed` — **P1** (F05; V39)
- **Trạng thái:** **Verified locally** (giữ lưu ý Q48 mở ở backend).
- **Hiện thực:** Cập nhật `MySubmissionDetailPage.tsx`, `AdminSubmissionDetailPage.tsx`, `AdminEventDetailPage.tsx`, `AdminReviewQueuePage.tsx` (và luồng tham gia/nộp đơn).
- **Bằng chứng:** `RoleAndSubmissionFlow.test.tsx`, `EventAndAdminFlows.test.tsx`.

### BL-14 – API-22: bộ lọc `time`, `event_id`, `sort` — **P1** (F12; V46; kèm V47 P2)
- **Trạng thái:** **Verified locally (V46, V47)**; Q49 (ngữ nghĩa `starts_at` vs `ends_at`) vẫn mở chờ Product xác nhận.
- **Hiện thực:** `MySubmissionsFilter::parse`, `MySubmissionsSort` (`submitted_at`, `-submitted_at`, `event_starts_at`, `-event_starts_at`) trong `src/services/speaker_submissions.rs` & `src/controllers/speaker_submissions.rs`; `MyParticipationsPage.tsx` truyền tham số lên server.
- **Bằng chứng:** `tc_sub_09_list_mine_filters_time_event_id_sort_status_and_paginates_in_sql` (`tests/requests/speaker_submissions.rs`) + frontend Vitest.

### BL-15 – Test auth timing và quyền queue — **P1** (F06, F07; V41, V42)
- **Trạng thái:** **Verified locally (V41, V42)** (riêng V11 benchmark release `argon2id_release_timing` còn `#[ignore]` ở debug).
- **Bằng chứng:** `tests/services/auth_timing.rs` (`2/2`), `tests/queue/db_roles.rs` (`2/2`: `compose_and_roles_sql_enforce_least_privilege_wiring`, `postgres17_role_boundaries_and_loco_queue_isolation_hold`).

### BL-16 – Gán lại Speaker lịch sử — **P1 có điều kiện** (F02; V48)
- **Trạng thái:** **Pending decision Q50** (Non-blocking nếu Q50 = A; thành Blocking nếu Q50 = B giữ dữ liệu lịch sử).
- **Bằng chứng hiện có:** `tc_mig_02_m2_backfill_collision_and_non_replay` (`tests/migration/tc_mig.rs`) xác nhận migration backfill chạy một lần không ghi đè lại.

### BL-17 – Mục P2 còn lại — **P2** (V29, V30, V45)
- **V29 / V26 (`etag` ổn định, đóng `R2`/`RR2`):** **Closed in Wave 2 (`v1.11`, 2026-11-18 — Verified locally)** *(lịch sử `2026-11-15`: Defer có chủ đích)*. Bổ sung cột `speaker_submission_files.etag VARCHAR(128)` (`ck_speaker_submission_files_etag_nonempty`), rào chắn TOCTOU hai lần `stat_object` bao quanh `read_magic_prefix` trong `complete_upload` (`API-27`), kiểm tra đối chiếu `etag` + `size_bytes` (`409 file_integrity_mismatch`) trước khi cấp mọi URL tải xuống (`API-29`, `API-42`, `API-75`), backfill tự động cho dòng cũ và chế độ kiểm toán `submission_file_cleanup mode:audit`.
- **V30 (bảng ánh xạ TC → test ở SD §15.7):** **Verified / Synced**.
- **V45 (`API-37` khi outbox đã purge):** **Verified locally** qua `tc_noti_09_summary_of_published_event_with_purged_outbox_and_emails_returns_null_outbox_and_counts` (`tests/requests/admin_notifications.rs`).

## 3. Tiêu chí nghiệm thu Phase 6 (§16.2 & §18.4)
- Toàn bộ kiểm tra mã nguồn, migration `tc_mig_01..08` (+ migrations `v1.4`–`v1.11`), concurrency `V52`, bảo mật `/me/*`, `V53` `admin_audit_logs`, `SEC-13`/`SEC-14` CI/Compose hardening, MinIO storage và frontend đang theo dõi trong đợt Wave 2 `v1.11` (xem báo cáo nghiệm thu `docs/SYSTEM_DESIGN.md` §18.4 & §18.12).
- **Trạng thái các cổng hạ tầng & quyết định còn lại (cập nhật Wave 2 `v1.11`, `2026-11-18`):** (1) **V27**, **V28**, **V35**: đã bổ sung kịch bản `deploy/rehearsals/verify_storage_v27_v28_v35.sh`, `deploy/smoke.sh` Check 12 (`SMOKE_RUN_STORAGE_PROBE=1`) và ma trận chốt phương án `Option M` (MinIO tự chủ) vs `Option S-A`/`S-B` (AWS S3 Policy A/B) trong `docs/verification/V27_V28_V35.md` — **chờ ký xác nhận phương án & chạy staging thật nếu chọn S3**; (2) **V11**: kiểm chứng `--release` trong `docs/verification/V11.md` **chờ chạy trên VM/target phần cứng thật**; (3) **V51**: đã bổ sung kịch bản diễn tập Compose đa container sống `deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh` và biên bản `docs/verification/V51.md` (tách bạch phần stub CLI + PG-17 đã qua ở `test_m5_gate_and_release.sh`) — **chờ chạy Compose đa container thật**; (4) Quyết định của Product/Chủ rủi ro cho `Q47–Q50`, `Q39`, và `Q44`/`ADR-022` (kết hợp đóng `V26` ở tầng Rust `v1.11`).
