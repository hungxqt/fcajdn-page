> [!NOTE]
> **Status Note (Historical Pre-Implementation Design Review — Baseline `3a495eb`; re-checked at `ce151f1`; remediated in uncommitted working tree on `main`, 2026-11-15):**
> This document preserves the historical pre-implementation design review of `docs/SYSTEM_DESIGN.md` v1.3 at baseline commit `3a495eb` (and re-check at `ce151f1`). It is **not** changed in its historical findings body below, which remains an immutable audit record. Following Phase 6 / v1.3 remediation on `main` (2026-11-15, atop HEAD `ce151f1`), code and test remediation for F01–F12, V37, and V52 has been implemented and locally verified against PostgreSQL 17, MinIO, and host/mock-compose harnesses. Overall status: Implementation = **Implemented**; Local Verification = **Verified on PG-17 / MinIO / unit & integration & E2E & frontend suites**, with **external live AWS S3 (V27/V28/V35)**, **release-mode Argon2 benchmark (V11)**, **live multi-container Compose maintenance cutover transcript (V51)**, and **open product/risk decisions (`Q47–Q51`, `Q39`, `Q44`/`ADR-022`)** still **Pending** (Phase 6 Acceptance = **Pending**). Live tracking is in `docs/SYSTEM_DESIGN.md` §18.3–§18.4 and `docs/IMPLEMENTATION_BACKLOG_v1.3.md`.
>
> *Ghi chú trạng thái:* Đây là tài liệu rà soát thiết kế lịch sử tại `3a495eb` (đối chiếu lại ở `ce151f1`). Nội dung phần `# A` trở xuống được giữ nguyên. Sau đợt khắc phục trên `main` (uncommitted atop `ce151f1`, 2026-11-15), mã nguồn, migration `m20261306_000001_add_participation_user_event_index`, frontend và bộ test tự động cho F01–F12, V37, V52 đã được hiện thực và kiểm chứng cục bộ; các cổng phụ thuộc môi trường ngoài (AWS S3 thật ở V27/V28/V35, release benchmark V11, diễn tập Compose đa container V51) và quyết định chờ chốt (`Q47–Q51`, `Q39`, `Q44`/`ADR-022`/`V26`) vẫn giữ **Pending**.
>
> Chú giải cột bên dưới phản ánh trạng thái sau đợt khắc phục Phase 6 trên `main` (2026-11-15); chi tiết bằng chứng từng V-id ở `docs/SYSTEM_DESIGN.md` §18.3–§18.4.
>
> | Finding | V-id (§18.4) | Documentation | Implementation | Tests | Verification | Ghi chú (hiện trạng sau khắc phục atop `ce151f1`, 2026-11-15) |
> |---|---|---|---|---|---|---|
> | F01 quota upload | V31, V32 (Blocking), V33 | Resolved | **Implemented** (`count_inits_since_for_user_event` + `acquire_user_event_upload_quota_lock` + `m20261306_000001_add_participation_user_event_index`) | Covered (`minio_upload_quota_enforced_across_withdraw_resubmit_and_concurrency`) | **Verified locally on MinIO + PG 17 EXPLAIN** (`Execution Time: 0.034 ms`); Q47 vẫn mở | Giới hạn theo `(user, event)` xuyên rút/nộp lại; advisory lock độc lập; không đảo thứ tự khóa |
> | F02 backfill replay | V48 (Conditionally Blocking) | Resolved | Deferred per Q50 (`m20261302_000001` giữ một lần) | Guard covered (`tc_mig_02_m2_backfill_collision_and_non_replay`) | **Pending Q50/Q39** (chỉ Blocking nếu Q50 = B giữ dữ liệu lịch sử) | Luồng thường vẫn hoạt động; không gán lại hàng loạt khi Q50 chưa duyệt |
> | F03 hợp đồng `complete` | V34 (Conditionally Blocking) | Resolved | Implemented | Covered (`minio_complete_and_delete_barrier_concurrency_races`) | **Verified locally on MinIO** | Kiểm chứng đua `Barrier` cả 3 kịch bản (i)/(ii)/(iii) |
> | F04 capability URL / purge | V35, V36, V37 (Blocking) | Resolved | **Implemented** (`compute_remaining_upload_presign_ttl`, `claim_purge_batch` + `pending_upload_grace_seconds`) | Covered (`minio_presign_remaining_ttl_and_cleanup_purge_grace_boundary`, `minio_slow_put_spanning_expiry_and_grace_purge_behavior`) | V36 & V37 **Verified locally on MinIO**; V35 **Partially Verified** (MinIO 25 MiB `PUT=393ms`; **AWS S3 Pending**) | Ký PUT bằng thời lượng còn lại `>= 1s`; purge xét `upload_expires_at + grace` |
> | F05 retention đơn `pending` khi event `completed` | V38 (Blocking), V39 (Conditionally Blocking) | Resolved | **Implemented** (backend `soft_delete_expired_retention` + `queries.sql`; UI `MySubmissionDetailPage.tsx`, `AdminSubmissionDetailPage.tsx`, `AdminEventDetailPage.tsx`, `AdminReviewQueuePage.tsx`) | Covered (`minio_completed_event_pending_submission_retention_and_approved_kept`, `RoleAndSubmissionFlow.test.tsx`) | **Verified locally on MinIO + Vitest**; Q48 vẫn mở (dùng mặc định đề xuất) | `approved` được giữ; `pending` của event `completed` dọn sau 30 ngày kể từ `completed_at` |
> | F06 auth timing | V41 (Conditionally Blocking) | Resolved | Implemented (`src/services/identity.rs`) | Covered (`tc_auth_timing_01_*` in `tests/services/auth_timing.rs`) | **Verified locally** (debug unit/integration; release V11 vẫn `#[ignore]`) | Mọi nhánh register/login gọi đúng 1 Argon2 ngoài transaction; semaphore đầy trả `503` |
> | F07 queue least privilege | V42 (Conditionally Blocking) | Resolved | Implemented (`deploy/postgres/roles.sql`, `harden.sql`, `docker-compose.prod.yml`) | Covered (`compose_and_roles_sql_enforce_least_privilege_wiring`, `postgres17_role_boundaries_and_loco_queue_isolation_hold` in `tests/queue/db_roles.rs`) | **Verified locally on PG 17** | `app_queue` cô lập trong `loco_queue`, bị từ chối trên `public`/`users`; `app_runtime` bị từ chối trên `loco_queue` |
> | F08 policy owner/Admin | V43, V44 (Blocking) | Resolved | **Implemented** (`can_view_own_participation`, xóa `can_view_participation`/`can_view_registration`) | Covered (`tc_az_04_and_tc_az_10_*`, `tc_az_10_admin_on_me_*`, `minio_admin_me_download_blocked_and_mixed_ids_return_404`) | **Verified locally** | Route `/me/*` luôn owner-only (`404` cho Admin); Admin dùng `/admin/*` |
> | F09 notification-summary | V45 (Non-blocking) | Resolved | Implemented | Covered (`tc_noti_09_summary_of_published_event_with_purged_outbox_and_emails_returns_null_outbox_and_counts`) | **Verified locally** | `200`, `outbox_*` = `null`, giữ nguyên counters email |
> | F10 gate M5 | V49 (Blocking), V50 (Non-blocking) | Resolved | **Implemented** (`deploy/m5_gate.sh` + `m20261305` precheck; `DROP` vật lý V50 hoãn có chủ đích) | Covered (`tc_mig_05_m5_precheck_and_non_destructive_state`, `deploy/rehearsals/test_m5_gate_and_release.sh` a..h) | V49 **Partially Verified** (PG 17 thật + stub `docker compose`; cổng sản phẩm Q39/Q50 mở); V50 **Deferred (Non-blocking)** | Chặn manifest thiếu/sai checksum/thiếu disposition trước migrate |
> | F11 cutover tooling | V51 (Blocking) | Resolved | **Implemented** (`deploy/release.sh --maintenance`) | Covered (`deploy/rehearsals/test_m5_gate_and_release.sh` host/PG-17 check với stub `docker compose`) | **Partially Verified** (logic & PG-17 pass với stub `docker compose`; diễn tập Docker Compose đa container thật với binary cũ vẫn **Pending**) | Dừng `worker` & `api`, kiểm tra không còn kết nối app trước migrate |
> | F12 filter UI/API | V46 (Conditionally Blocking), V47, V40 | Resolved | **Implemented** (`MySubmissionsFilter`, `MySubmissionsSort` hỗ trợ `time`, `event_id`, `sort`; `MyParticipationsPage.tsx`; `SlideUploader.tsx`) | Covered (`tc_sub_09_list_mine_filters_time_event_id_sort_status_and_paginates_in_sql`, `RoleAndSubmissionFlow.test.tsx`) | **Verified locally** (Q49 vẫn mở để chốt ngữ nghĩa `time`) | Lọc trong SQL trước phân trang; `pendingFileId` xóa khi `400`/`409`/lỗi PUT |
>
> Ngoài F01–F12: **V52 (`API-49` bảo vệ Admin `active` cuối cùng)** đã được **Implemented & Verified locally** (`409 last_admin_protected`, `can_demote_active_admin`, khóa `users` theo `id` tăng dần trong `src/services/admin_users.rs` & `src/services/events.rs`, test `tc_role_07..09`, `role_concurrency::*` `6/6`, `suspend_and_reactivate_racing_demote_never_deadlock_or_bypass_authz`); **V53 (audit DB)** vẫn mở theo `Q51`. Chưa có rủi ro nào ở trạng thái *Risk Accepted* được chủ rủi ro ký: **V26** (`etag`) và **ADR-022 / Q44** (hoãn quét mã độc) vẫn giữ **Risk Acceptance Proposed**. Hạ tầng AWS S3 thật (**V27**, **V28 AWS leg**, **V35 AWS leg**) vẫn **Pending**.

# A. Đánh giá tổng thể

**Kết luận: Cần chỉnh sửa trước khi chốt v1.3 làm căn cứ triển khai.**

Hướng kiến trúc đúng với yêu cầu: Admin quản lý event; Speaker là loại tham gia theo event; một event có nhiều Speaker; chủ đề thuộc từng đơn; publish không phụ thuộc việc có Speaker đã duyệt. Thiết kế participation thống nhất và cơ chế khóa PostgreSQL là nền tảng tốt.

Các vấn đề còn lại tập trung ở vòng đời tệp, giới hạn upload, một số hợp đồng bảo mật/API mâu thuẫn, và tính đúng đắn của backfill khi chạy lại.

**Theo xác nhận mới của bạn, hiện không có dữ liệu cần bảo toàn.** Vì vậy, các phát hiện về chuyển dữ liệu lịch sử được đánh dấu **có điều kiện**, không được dùng để kết luận rằng việc bảo toàn dữ liệu cũ đang chặn dự án. Phần chuyển đổi mã nguồn, schema, quyền, worker và test vẫn cần thực hiện đầy đủ.

| Khía cạnh | Đánh giá |
|---|---|
| Kiến trúc tổng thể | Đúng hướng; không cần thiết kế lại toàn bộ |
| Mô hình miền | Đáp ứng các yêu cầu chính; còn thiếu quy tắc cho đơn chưa duyệt khi event hoàn thành |
| Toàn vẹn PostgreSQL | Thiết kế participation/counter hợp lý; SQL backfill có lỗi khi chạy lại sau thay đổi nghiệp vụ |
| Bảo mật | Auth hiện tại có nhiều biện pháp tốt; đặc tả upload và một số hướng dẫn có thể gây hồi quy |
| Sẵn sàng chuyển đổi | Có thể đơn giản hóa đáng kể vì không cần giữ dữ liệu; chưa nên chạy nguyên kế hoạch hiện tại |
| Sẵn sàng triển khai | Cần thống nhất các hợp đồng được nêu trong phần C |
| Kiểm thử | Nền tảng hồi quy mạnh; test v1.3 và kiểm chứng storage chưa có bằng chứng thực thi đầy đủ |

**Phạm vi và độ tin cậy của bằng chứng**

- Đã đọc toàn bộ **8.400 dòng**, các mục **0–19** của [SYSTEM_DESIGN.md](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1), cùng các nhóm nguồn, migration, test và cấu hình được yêu cầu.
- Git cuối phiên: nhánh `main`, HEAD `3a495eb631fa730d1d973bac81f0217a19e0a1e9`.
- Trong lúc rà soát, worktree xuất hiện thêm thay đổi: cuối phiên có **20 file tracked bị sửa và 12 mục untracked**, gồm migration/entity/model mới. Tôi chỉ thực hiện thao tác đọc.
- Khi so sánh với hệ thống Phases 1–5, báo cáo dùng **đường cơ sở đã commit `3a495eb`**, cũng là baseline của tài liệu. Dẫn chứng WIP được ghi riêng; không coi việc file tồn tại là bằng chứng đã build, chạy migration hoặc vượt test.
- **Không chạy test, build, migration hay kiểm chứng runtime.** Số liệu **133 unit passed, 1 ignored và 465 integration passed** là kết quả được ghi từ lần chạy trước trong [verification-notes.md:243](C:/cmd-folder/fcaj-sharing/web-source/.agents/tasks/phase6/verification-notes.md:243). Con số khoảng 450 trong HANDOFF phản ánh mốc cũ.
- Bản thiết kế được chốt để review có SHA-256: `BFD2D001D632504FE9B52D849C91A75F5D6A77BE2F0FEE3516D62C56FC82C46F`.

# B. Bảng tổng hợp phát hiện

Trong bảng dưới, **SD** là `docs/SYSTEM_DESIGN.md`. Có **2 P1, 10 P2; không có P0 đã được xác lập**. F02 và F10 chỉ áp dụng nếu vẫn sử dụng đường chuyển dữ liệu lịch sử.

| ID | Mức độ | Vị trí | Phát hiện | Tác động | Khuyến nghị |
|---|---|---|---|---|---|
| F01 | **P1** | SD §4.5.3:1079; §4.5.8:1156 | Rút rồi nộp lại đơn vượt giới hạn upload được tuyên bố theo user/event | Tăng số URL PUT còn sống và chi phí storage ngoài giới hạn dự kiến | Áp dụng quota theo user hoặc user/event, xuyên các submission |
| F02 | **P1 — có điều kiện** | SD §19.2.2:8066, 8084 | Backfill chạy lại có thể phục hồi Speaker đã rút và làm sai counter | Vượt giới hạn Speaker, sai chương trình công khai và quyền tham gia | Dùng provenance/phạm vi backfill bất biến; đối soát counter |
| F03 | **P2** | SD §4.5.3:1081; §8.8.7:3485; §9.8:4495 | Các mô tả `complete` mâu thuẫn về ghi `rejected` và idempotency | Cùng request có thể được hiện thực thành hành vi khác nhau | Chốt một thuật toán và thứ tự xử lý thống nhất |
| F04 | **P2** | SD §4.5.6:1109, 1134 | Cam kết thu hồi download và ngăn PUT muộn mạnh hơn cơ chế presigned URL | URL cũ còn dùng được; object có thể xuất hiện lại sau cleanup | Mô tả đúng thời hạn capability; xử lý upload đang chạy và orphan |
| F05 | **P2** | SD §2.3.5:493; §4.5.6:1113 | Thiếu retention cho file của đơn `pending` khi event `completed` | File và đơn có thể bị giữ vô thời hạn ngoài chính sách đã nêu | Quy định disposition và retention cho đơn chưa duyệt |
| F06 | **P2** | SD §7.2:2496; §7.3:2507 | Pseudocode auth làm mất cân bằng thời gian đã có trong mã | Có thể tái tạo email enumeration và giữ transaction khi chạy Argon2 | Giữ đúng luồng hiện tại trong đặc tả |
| F07 | **P2** | SD §11.15:5729; §18.3:7637 | Fallback `QUEUE_URL=app_owner` trái giải pháp least privilege đã xác minh | Đưa credential DDL toàn ứng dụng vào runtime | Chốt `app_queue` với schema riêng; bỏ fallback lỗi thời |
| F08 | **P2** | SD §7.10:2627, 2633; §11.4:5599 | Policy “owner hoặc Admin” mâu thuẫn với `/me/*` owner-only | Khác biệt phân quyền giữa service, route và test | Tách policy tự phục vụ và policy quản trị |
| F09 | **P2** | SD §8.6.7:3271 | Endpoint notification-summary được ghi “giữ nguyên” nhưng đổi `200` thành `404` | Hồi quy contract và màn hình vận hành | Giữ `200` với các trường outbox nullable |
| F10 | **P2 — có điều kiện** | SD §16.3.3:6996; §19.3.4:8306, 8339 | Các gate M5 không thống nhất và phụ thuộc trạng thái nghiệp vụ hiện tại | Chặn contraction sau thao tác hợp lệ; không phản ánh quyết định “không gán” | Kiểm chứng bằng manifest chuyển đổi và disposition |
| F11 | **P2** | SD §16.5:7219; §16.3.8:7113 | Công việc sửa release script được đặt sau các migration cần nó | Script hiện tại migrate khi binary cũ còn chạy | Đưa công cụ maintenance/cutover thành điều kiện trước M1 |
| F12 | **P2** | SD §8.11:3720; §8.8.3:3410 | UI yêu cầu lọc upcoming/past nhưng API đơn Speaker chưa hỗ trợ | Không thể lọc và phân trang chính xác | Bổ sung filter phía server hoặc điều chỉnh workflow |

# C. Phân tích chi tiết

## F01 — P1: Quota upload bị vượt qua bằng rút đơn và nộp lại

**Bằng chứng.** [SD §4.5.3:1079](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1079) đếm số lần init theo `submission_id`, rồi suy luận rằng mỗi user chỉ có tối đa `5 × số event có đơn hoạt động` URL PUT còn sống. [§2.3.5:489](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:489) cho phép rút và nộp đơn mới, tạo bản ghi mới.

Suy luận về giới hạn theo user không đúng: kết thúc submission không thu hồi URL đã ký của submission đó.

**Kịch bản cụ thể, không cần race:**

1. User U tạo S1 cho event E và init 5 lần.
2. U rút S1; các URL PUT vẫn còn hiệu lực trong TTL.
3. U nộp S2 cho cùng E.
4. S2 có bộ đếm riêng bằng 0, nên init thêm 5 lần được chấp nhận.
5. U chỉ có một đơn hoạt động tại E, nhưng đang giữ 10 URL PUT còn sống.

Lặp lại chuỗi này tiếp tục tăng số URL. Khóa `speaker_submissions FOR UPDATE` chỉ bảo vệ quota của từng S1/S2; partial unique participation chỉ hạn chế số đơn **đang hoạt động**, không hạn chế capability storage đã phát hành.

**Tác động.** Biện pháp giảm nhẹ của R1 tại [dòng 1156](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1156) không giữ được giới hạn đã tuyên bố. Do PUT không cưỡng chế kích thước ở storage, đây là đường lạm dụng tài nguyên đáng kể. Rate limit ở edge giảm tốc độ nhưng không thực thi bất biến quota theo tài khoản.

**Hiện trạng.** Đây là lỗi trong thiết kế đích; baseline chưa có dịch vụ upload tương ứng để chứng minh mitigation khác.

**Sửa đề xuất.** Đếm quota xuyên mọi submission của user/event, kể cả `withdrawn` và `rejected`; nếu cần giới hạn toàn tài khoản, thêm quota theo user. Việc kiểm tra và cấp quota phải được tuần tự hóa trên cùng đối tượng quota. Quy định rõ khi nào reservation hết hiệu lực và giới hạn byte nào thực sự được cưỡng chế.

**Mục bị ảnh hưởng:** §3 FR-FILE, §4.5, §5.6, §6.7, §11.18, §13, §15.

**Test hồi quy:** init 5 lần → withdraw → reapply → init; chạy thêm hai client đồng thời và kiểm tra tổng capability còn sống, không chỉ số dòng `pending`.

## F02 — P1 có điều kiện: Backfill không idempotent sau thay đổi nghiệp vụ

**Bằng chứng.** [SD §6.13.3:2439](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:2439) nói `NOT EXISTS` kiểm tra mọi bản ghi Speaker của cặp event/user. Nhưng [SQL §19.2.2:8066](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:8066) chỉ loại những cặp có trạng thái `registered`, `pending`, `approved`.

Sau đó, [dòng 8084](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:8084) chỉ đặt counter bằng 1 khi counter hiện bằng 0.

**Kịch bản lỗi:**

| Bước | Thao tác | Trạng thái |
|---|---|---|
| 1 | M2 backfill Speaker S | S `approved`, counter = 1 |
| 2 | S rút đơn | S `withdrawn`, counter = 0 |
| 3 | Admin duyệt T, với `max_speakers = 1` | T `approved`, counter = 1 |
| 4 | Chạy lại SQL backfill tham chiếu | S không có participation hoạt động, nên được chèn thêm một dòng `approved` |
| 5 | Cập nhật counter | Bị bỏ qua vì counter đã bằng 1 |

Kết quả: có **hai Speaker approved**, `approved_speaker_count = 1`, `max_speakers = 1`. CHECK trên counter vẫn qua vì nó không đếm các dòng con.

Đây không phải một race giả định. Chuỗi thao tác tuần tự hợp lệ đã đủ gây lỗi nếu SQL tham chiếu được chạy lại không giới hạn phạm vi. Tài liệu có đường chạy lại backfill trong [§16.3.3:7009](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:7009) và [§16.3.8:7114](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:7114).

**Bằng chứng WIP.** File mới [m20261302_000001_backfill_speakers.rs:22](C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261302_000001_backfill_speakers.rs:22) chứa cùng predicate; [dòng 40](C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261302_000001_backfill_speakers.rs:40) chứa cùng cách cập nhật counter. Chưa chạy file này.

**Tác động.** Khôi phục quyền Speaker trái với việc đã rút; sai chương trình công khai, quyền xem online URL và bất biến giới hạn Speaker.

**Sửa đề xuất.**

- Nếu không cần giữ dữ liệu, bỏ nhánh backfill lịch sử khỏi đường triển khai thực tế.
- Nếu giữ: dùng manifest/provenance bất biến để nhận biết bản ghi đã nhập; không dựa vào trạng thái hoạt động hiện tại.
- Giới hạn rõ tập event được backfill lại.
- Đối soát counter bằng số dòng thực tế dưới khóa event và kiểm tra `max_speakers`; không gán cứng 1.

**Mục bị ảnh hưởng:** §6.13, §16.3–16.4, §19.2–19.3.

**Test hồi quy:** chạy lại sau withdrawal; sau khi một Speaker khác chiếm slot; sau collision Attendee; sau rollback binary. Kiểm tra cả nội dung lịch sử, số dòng approved và counter.

**Áp dụng hiện tại:** không chặn vì dữ liệu cũ cần bảo toàn, theo xác nhận của bạn. Tuy nhiên, không nên giữ SQL này dưới nhãn “idempotent” nếu nó vẫn là một phương án được hỗ trợ.

## F03 — P2: Hợp đồng `complete` có hai mâu thuẫn trực tiếp

**Bằng chứng.**

- [SD §4.5.3:1081](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1081): các kết quả `503`, `500`, **`400`** trả ngay, không mở transaction.
- [§8.8.7:3485](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:3485): lỗi nội dung `400` phải chuyển dòng sang `rejected`.
- [§9.8:4485](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:4485): diagram cũng ghi `rejected`.
- [§9.8:4495](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:4495): sau khóa, dòng không còn `pending` trả `409`.
- [Dòng 4515](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:4515): hai complete đồng thời đều phải trả `200` nếu lần trước đã đưa file lên `active`.

**Interleaving cụ thể:**

1. C1 và C2 cùng đọc file `pending`, kiểm tra storage thành công.
2. C1 lấy khóa submission/file, chuyển `active`, commit.
3. C2 lấy được khóa sau C1 và đọc `active`.
4. Làm theo diagram: `409`; làm theo bảng idempotency: `200`.

Với file sai chữ ký, một implementation theo §4.5.3 sẽ trả `400` nhưng để dòng `pending`; implementation theo API/diagram sẽ ghi `rejected`.

**Tác động.** Client retry không ổn định, trạng thái DB và test kỳ vọng khác nhau; cleanup xử lý theo nhánh khác.

**Sửa đề xuất.** Chốt một thuật toán:

- Lỗi hạ tầng giữ `pending`.
- Lỗi nội dung chuyển `pending → rejected` bằng cập nhật có điều kiện.
- Sau khi chờ khóa, kiểm tra `active` trước nhánh “không pending”.
- Nếu cập nhật có điều kiện không tác động dòng nào, đọc lại trạng thái và trả kết quả theo cùng quy tắc idempotency.

**Mục bị ảnh hưởng:** §4.5.3, §4.5.9, §8.8.7, §9.8, TC-FILE-05/07/18.

**Test hồi quy:** hai complete cùng thành công qua barrier; complete lỗi nội dung; complete đồng thời với re-init/delete; xác nhận response và trạng thái DB.

## F04 — P2: Presigned URL không cung cấp các bảo đảm tức thời đang được mô tả

**Bằng chứng.** [SD §4.5.6:1109](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1109) nói file cũ không tải xuống được ngay khi transaction thay thế commit. [Dòng 1134](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1134) nói chờ hết TTL PUT bảo đảm không có PUT muộn tạo lại object.

**Phần đã xác lập: GET cũ vẫn có thể sử dụng.**

- T0: cấp GET URL cho F1, TTL 300 giây.
- T1: F2 complete; DB chuyển F1 thành `superseded`.
- T2: client dùng GET URL đã nhận cho F1, trước expiry và trước cleanup.

Storage không đọc trạng thái `superseded` trong PostgreSQL. Việc chặn API cấp URL mới không thu hồi URL cũ. AWS xác nhận presigned URL có thể dùng nhiều lần trong thời hạn hiệu lực. [Tài liệu AWS S3](https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-presigned-url.html).

**Phần cần kiểm chứng trên provider: PUT đang chạy vượt mốc cleanup.**

1. File F đã chuyển `deleted` do re-init.
2. Client bắt đầu PUT hợp lệ ngay trước expiry.
3. Cleanup sau expiry chọn F, commit transaction chọn batch.
4. `DELETE` thấy object chưa tồn tại hoặc xóa phiên bản hiện có; metadata được đánh dấu `object_deleted_at`.
5. PUT đang chạy hoàn thành sau đó, tạo lại object.

Các khóa DB không bao phủ request PUT trực tiếp. AWS kiểm tra expiry tại thời điểm request; từ đó, việc chỉ đợi mốc expiry **không đủ chứng minh** rằng không còn request đang chạy. Kịch bản PUT này cần kiểm chứng cụ thể trên S3 và MinIO, chưa được chạy trong review. [Ngữ nghĩa expiry của AWS](https://docs.aws.amazon.com/AmazonS3/latest/userguide/using-presigned-url.html).

Tài liệu có kiểm kê orphan tại [§19.3.2:8262](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:8262), nên không chính xác nếu gọi đây là orphan “không bao giờ phát hiện được”. Tuy nhiên, cleanup thường kỳ sẽ bỏ qua dòng đã có `object_deleted_at`, để lại công việc phát hiện/xử lý thủ công.

**Sửa đề xuất.**

- Đổi cam kết thành “không cấp URL mới”; quy định rõ thời gian URL đã cấp còn hiệu lực.
- Nếu cần thu hồi ngay, phải chọn cơ chế download có kiểm tra quyền tại thời điểm truy cập.
- Với upload, đặc tả xử lý request đang chạy, tombstone/reconciliation và cơ chế dọn staging. Nếu dùng khoảng chờ, phải gắn với giới hạn thời gian request đã được kiểm chứng.
- Ràng buộc `upload_expires_at` trong DB với expiry thực tế của URL được ký.

**Mục bị ảnh hưởng:** §4.5.3–4.5.6, §9.8, §11.18, §15, §19.3.

**Test hồi quy:** dùng GET cũ sau replace/delete; giữ PUT đang chạy qua expiry và một vòng cleanup; kiểm tra inventory phát hiện object xuất hiện lại.

## F05 — P2: Đơn chưa duyệt khi event hoàn thành thiếu disposition và retention

**Bằng chứng.** [SD §2.3.5:493](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:493) đóng mọi chuyển trạng thái khi event `completed`. [§4.5.6:1113](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1113) chỉ nêu file của đơn `approved`, `rejected`, `withdrawn`. SQL retention tại [dòng 1128](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1128) cũng không có trường hợp participation `pending` và event `completed`.

**Kịch bản.** User nộp đơn, upload file thành `active`, nhưng Admin chưa review. Event hoàn thành. Participation giữ `pending`; không còn được approve/reject/withdraw; file không phải upload `pending`, nên quy tắc hết hạn upload không xử lý nó.

**Tác động.** File có thể được giữ vô thời hạn dù Q43 chỉ nói giữ file của đơn đã duyệt sau hoàn thành. Màn hình cũng phải xử lý một đơn “pending” không còn hành động hợp lệ.

**Sửa đề xuất.** Quyết định rõ disposition hiệu lực của đơn chưa được duyệt và retention tính từ `ends_at` hoặc thời điểm hoàn thành. Có thể tiếp tục giữ trạng thái DB hiện tại; không bắt buộc thêm trạng thái mới nếu truy vấn và DTO thể hiện rõ.

**Mục bị ảnh hưởng:** §2.3.5, §4.5.6, §8.11, §18.2 Q43, §19.3.

**Test hồi quy:** đơn pending có file active → task hoàn thành event → qua retention → cleanup; kiểm tra cả quyền tải của chủ đơn/Admin và trạng thái UI.

## F06 — P2: Đặc tả auth có thể làm mất biện pháp chống timing enumeration đã triển khai

**Bằng chứng thiết kế.** [SD §7.2:2496](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:2496) mở transaction, tìm email, chỉ chạy Argon2 nếu email chưa tồn tại. [§7.3:2507](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:2507) trả ngay cho tài khoản bị khóa tạm.

**Bằng chứng hiện tại.** Tại baseline:

- [identity.rs:158](C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs:158) hash trước truy vấn email và trước transaction, với comment chống timing enumeration.
- [identity.rs:76](C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs:76) dùng semaphore và `spawn_blocking`.
- [identity.rs:409](C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs:409) chạy dummy verification khi bị khóa tạm.

**Kịch bản.** Nếu hiện thực lại đúng pseudocode, request đăng ký email mới chịu chi phí Argon2, email đã tồn tại thì không. Cùng HTTP `202` không loại bỏ khác biệt thời gian. Đồng thời, hash được chuyển vào thời gian giữ transaction.

**Tác động.** Hồi quy bảo mật và sử dụng connection pool. Đây **không phải khẳng định mã hiện tại đang có lỗi này**.

**Sửa đề xuất.** Giữ nguyên luồng đã triển khai, cập nhật cả mô tả và sequence diagram; ghi rõ giới hạn concurrency của Argon2.

**Mục bị ảnh hưởng:** §7.2–7.3, sequence auth ở §9, §15.

**Test hồi quy:** kiểm tra cả email tồn tại/không tồn tại đều đi qua bước hash; nhánh locked chạy dummy verify; vẫn trả response thống nhất. Tránh chỉ dựa vào assertion thời gian dễ nhiễu.

## F07 — P2: Fallback quyền queue đã lỗi thời và làm giảm least privilege

**Bằng chứng.** [SD §11.15:5729](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:5729) cho phép dùng `app_owner` cho `QUEUE_URL` nếu `app_queue` không boot được khi bị thu hồi `CREATE`.

Nhưng [V7, dòng 7637](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:7637) đã xác minh nguyên nhân và giải pháp: schema `loco_queue` riêng.

Mã hiện tại cũng đã thực hiện giải pháp đó: [roles.sql:5](C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/roles.sql:5) quy định `app_owner` không dùng trong API/worker; [dòng 35](C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/roles.sql:35) tạo schema riêng cho queue.

**Kịch bản.** Người triển khai làm theo §11.15, gặp boot yêu cầu `CREATE`, rồi chuyển queue credential sang database owner dù đã có giải pháp được xác minh.

**Tác động.** API/worker giữ credential DDL rộng hơn cần thiết, tăng phạm vi ảnh hưởng nếu runtime bị xâm nhập. Không có bằng chứng cấu hình hiện tại đang dùng fallback này.

**Sửa đề xuất.** Thay hướng dẫn chưa xác minh bằng kết quả V7; giữ `app_queue` sở hữu schema riêng và không có quyền trên schema nghiệp vụ.

**Mục bị ảnh hưởng:** §11.15, §13–14, V7, P6-R.

**Test hồi quy:** queue boot/reaper hoạt động với `app_queue`; role đó không được DDL hoặc đọc bảng nghiệp vụ.

## F08 — P2: Policy chung mâu thuẫn với quyền của `/me/*`

**Bằng chứng.**

- [SD §7.10:2627](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:2627): `can_view_participation` cho chủ hoặc Admin, dùng cho API-18/19/22/23.
- [Dòng 2633](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:2633): download policy cho chủ hoặc Admin, dùng cho cả API-29 và API-42.
- [§11.4:5599](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:5599): mọi `/me/speaker-submissions/*` phải có `user_id = actor`.
- [API-22/23, dòng 3410](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:3410): đơn của người khác trả `404`.

Baseline `get_mine` đã lọc theo chủ trong SQL tại [registrations.rs:375](C:/cmd-folder/fcaj-sharing/web-source/src/services/registrations.rs:375). WIP policy mới cũng đang dùng biểu thức owner-or-Admin, nhưng chưa đủ bằng chứng để kết luận route đích đã bị mở rộng quyền.

**Kịch bản.** Service sử dụng trực tiếp policy §7.10; Admin đọc đơn người khác qua `/me/...` được `200`, trái hợp đồng owner-only và cách tách route quản trị.

**Tác động.** Contract và audit boundary không thống nhất. Đây không phải bằng chứng user thường có thể đọc dữ liệu người khác.

**Sửa đề xuất.** Tách policy chủ sở hữu cho `/me/*` và policy Admin cho `/admin/*`; ghi rõ điều kiện query của mỗi entry point.

**Mục bị ảnh hưởng:** §7.10, §8.7–8.9, §11.4, TC-AZ/TC-FILE.

**Test hồi quy:** Admin gọi GET participation/submission/download của người khác qua `/me` phải `404`; cùng tài nguyên qua route Admin được phép. Kiểm tra thêm trộn `submission_id` và `file_id`.

## F09 — P2: Notification-summary thay đổi contract dù được đánh dấu giữ nguyên

**Bằng chứng.** [SD §8.6.7:3271](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:3271) ghi `404` khi event không có outbox.

Baseline [admin_notifications.rs:48](C:/cmd-folder/fcaj-sharing/web-source/src/services/admin_notifications.rs:48) cho phép `outbox: Option<_>`, trả summary khi event tồn tại. Test hiện có [admin_notifications.rs:250](C:/cmd-folder/fcaj-sharing/web-source/tests/requests/admin_notifications.rs:250) yêu cầu `200`, các trường outbox `null`, counter bằng 0 cho draft.

**Kịch bản.** Admin mở summary của draft hợp lệ; implementation theo v1.3 trả `404` thay vì trạng thái “chưa publish”.

**Tác động.** Hỏng test còn được phân loại cần giữ và làm UI vận hành nhầm “không có event” với “chưa có outbox”. Cũng cần phân biệt trường hợp outbox đã được purge.

**Sửa đề xuất.** Giữ `200` cho event tồn tại; `404` chỉ khi event không tồn tại/ID không hợp lệ. Outbox nullable, số email được tổng hợp độc lập.

**Mục bị ảnh hưởng:** §8.6.7, §15.7, §16.3.5.

**Test hồi quy:** giữ test hiện tại; thêm event có email history nhưng outbox đã được purge.

## F10 — P2 có điều kiện: Gate M5 không thống nhất với lifecycle và quyết định chuyển đổi

**Bằng chứng.**

- [SD §16.3.3:6996](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:6996): chấp nhận bất kỳ participation loại Speaker nào, không yêu cầu `approved`.
- [§19.3.4:8306](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:8306): yêu cầu Speaker `approved`.
- [Dòng 8339](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:8339): dùng lại kiểm chứng M2 làm điều kiện M5.
- [Dòng 7009](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:7009): cho phép Product ký quyết định “không gán Speaker”.

**Kịch bản.**

- Speaker được backfill rồi rút đơn: gate §16.3.3 qua, gate §19.3.4 không qua.
- Một ca bị bỏ qua do đang là Attendee được duyệt “không gán Speaker”; sau đó người đó hủy đăng ký: cả điều kiện attendee hiện hành lẫn speaker đều không còn thỏa, dù disposition đã được duyệt.

**Tác động.** Contraction bị chặn bởi thao tác hợp lệ. Cách “chạy lại backfill để làm query rỗng” có thể dẫn tới F02.

**Sửa đề xuất.** Gate phải kiểm tra việc xử lý nguồn dữ liệu cũ bằng manifest và quyết định đã ghi nhận, không suy luận từ trạng thái nghiệp vụ đang thay đổi. Thống nhất một định nghĩa gate cho prose, SQL và test.

**Mục bị ảnh hưởng:** §16.3.3, §16.4 M5, §19.3.4, TC-MIG.

**Test hồi quy:** withdrawal sau M2; collision rồi attendee cancel; disposition “không gán”; draft được publish sau M2.

**Áp dụng hiện tại:** có thể loại khỏi đường triển khai nếu bỏ chuyển dữ liệu lịch sử.

## F11 — P2: Công cụ cutover cần có trước các phase đang phụ thuộc vào nó

**Bằng chứng.** [SD §16.3.8:7113](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:7113) yêu cầu dừng API/worker cho M1, M2, M3, M5. Tuy nhiên, công việc cập nhật thứ tự dừng trong `release.sh` nằm ở [P6-R, dòng 7219](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:7219), sau M5.

Script baseline chủ động giả định schema tương thích binary đang chạy tại [release.sh:15](C:/cmd-folder/fcaj-sharing/web-source/deploy/release.sh:15), chạy migration ở [dòng 64](C:/cmd-folder/fcaj-sharing/web-source/deploy/release.sh:64), rồi mới restart worker/API ở dòng 81 trở đi.

**Kịch bản.** Dùng script hiện hành để phát hành M1 trên stack đang chạy: đổi tên `event_registrations` trong khi API cũ vẫn truy vấn bảng đó. M3 tương tự với luồng approve global Speaker và CHECK role mới.

**Tác động.** Lỗi request/job trong cutover. Đây là khoảng trống thứ tự thực hiện; tài liệu **đã nhận diện nhu cầu maintenance**, không phải hoàn toàn bỏ sót.

**Sửa đề xuất.** Đưa thay đổi release tooling hoặc runbook maintenance có kiểm chứng thành điều kiện trước M1; P6-R chỉ đánh giá lại. Cold deployment không có tiến trình cũ không gặp tình huống này.

**Mục bị ảnh hưởng:** §14.6, §16.3.8, §16.4 M1, §16.5.

**Test hồi quy:** diễn tập upgrade với binary cũ đang chạy; chứng minh API, worker và scheduler đã dừng trước DDL không tương thích.

## F12 — P2: Bộ lọc UI không có contract API tương ứng

**Bằng chứng.** [SD §8.11:3720](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:3720) yêu cầu “Tham gia của tôi” có hai phần và lọc `upcoming`/`past`. [API-22, dòng 3410](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:3410) chỉ có `status`, `event_id`, `sort`, pagination.

**Kịch bản.** Trang đầu chứa toàn đơn của event đã qua, nhưng trang sau có event sắp tới. Frontend lọc trang đầu sẽ hiển thị rỗng sai và metadata phân trang không còn đúng.

**Tác động.** Workflow không triển khai đúng bằng API đã đặc tả.

**Sửa đề xuất.** Thêm filter thời gian phía server, định nghĩa event đang diễn ra/cancelled thuộc nhóm nào; hoặc giới hạn rõ UI không cung cấp filter này cho đơn Speaker.

**Mục bị ảnh hưởng:** §8.8.3, §8.11, §15.

**Test hồi quy:** dữ liệu upcoming/past xen kẽ qua nhiều trang; kiểm tra `total_items`, thứ tự và ranh giới thời gian.

# D. Hiện trạng so với kiến trúc đích

## So sánh chính

“Hiện trạng” dưới đây là đường cơ sở `3a495eb`; các file WIP mới chưa được xác minh runtime.

| Miền | Hiện trạng đã commit | Đích v1.3 | Chuyển đổi cần thiết |
|---|---|---|---|
| Vai trò | `user`, `speaker`, `admin` toàn cục | `user`, `admin` | Bỏ `Role::Speaker`, đổi CHECK, loại bỏ promotion |
| Quản lý event | Admin hoặc Speaker được gán qua `speaker_id` | Chỉ Admin | Thay policy và kiểm tra trong service; chuyển route ghi |
| Speaker application | Đơn xin làm Speaker toàn nền tảng | Đơn cho từng event | Thay service, entity, DTO, workflow review |
| Chủ đề | Không có submission topic theo event | Title bắt buộc, description tùy chọn | `speaker_submissions`, validation và public program |
| Profile | `speaker_profiles` toàn cục | Bio nằm trong nội dung submission | Loại khỏi luồng quyền; không tự coi profile cũ là proposal |
| Participation | `event_registrations`, hai trạng thái | `event_participations`, loại + trạng thái ghép | Đổi schema và thuật toán re-registration |
| Speaker/event | Một `events.speaker_id` | Nhiều participation `speaker/approved` | Thêm counter riêng và giới hạn tùy chọn |
| Publish | Cần Speaker hợp lệ | Có thể không có Speaker | Bỏ constraint/policy cũ; sửa template |
| Tệp | Chưa có lifecycle presentation upload ở baseline | Private S3-compatible storage | Feature storage, service, metadata, cleanup, integration tests |
| Notification | Outbox, fan-out checkpoint, retry, fencing đã có | Giữ cơ chế, bỏ giả định một Speaker | Sửa dữ liệu render/template, giữ payload tương thích |
| Frontend | Không thấy ứng dụng Vite/React thực thi trong baseline | Vite React SPA do Loco static middleware phục vụ cùng origin | Xây SPA, đóng gói image, kiểm chứng fallback/CSP |
| Triển khai | Backend image, API/worker, PostgreSQL queue, proxy | Thêm SPA và storage | Cutover có phối hợp, biến môi trường và phép thử storage |

Các quyền Speaker cũ là hành vi có thật, ví dụ [policies.rs:34](C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs:34). Approval hiện tại cập nhật vai trò toàn cục trong [speakers.rs:435](C:/cmd-folder/fcaj-sharing/web-source/src/services/speakers.rs:435). Vì vậy, không thể hoàn thành chuyển đổi chỉ bằng sửa route hoặc frontend.

WIP hiện có đã bắt đầu bỏ `Role::Speaker`, thay policy event và thêm migration/model. **Chưa có cơ sở kết luận toàn bộ dịch vụ, worker, DTO và test đã chuyển đổi đồng bộ.**

## Những phần thiết kế đúng và nên giữ

**Một nguồn trạng thái participation.** `event_participations.status` là nguồn quyết định; `speaker_submissions` chứa nội dung, không có status cạnh tranh. Status của file là lifecycle khác. Đây không phải trường hợp nhân đôi trạng thái authoritative.

**Một participation hoạt động xuyên loại.** Partial unique index trên `(event_id, user_id)` với predicate các trạng thái hoạt động, kết hợp CHECK loại/trạng thái, thực thi được yêu cầu này. Composite FK cũng ngăn submission gắn vào participation Attendee. Xem [SD §6.5:1854](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1854) và [§6.6:1920](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1920). Cách dùng partial unique phù hợp với [PostgreSQL](https://www.postgresql.org/docs/17/indexes-partial.html).

**Capacity và approval được tuần tự hóa hợp lý.** Theo [§5.6:1412](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1412):

- Hai người tranh ghế cuối phải chờ cùng khóa event; người sau đọc counter đã cập nhật.
- Register và apply cùng user/event cũng đi qua cùng khóa, rồi kiểm tra lại participation.
- Hai approval tranh slot Speaker cuối được xử lý tương tự.
- Approval không tăng `registered_count`.
- Hạ capacity hoặc `max_speakers` dùng cùng khóa event với thao tác tăng counter.

Điều này đúng dưới `READ COMMITTED` nếu implementation thực sự đọc lại trạng thái sau khi lấy khóa. Khóa `FOR UPDATE` chặn các thao tác ghi/khóa xung đột trên cùng dòng theo [ngữ nghĩa PostgreSQL](https://www.postgresql.org/docs/17/explicit-locking.html).

**Giới hạn của CHECK được hiểu đúng.** CHECK counter bảo vệ khoảng giá trị; nó không tự chứng minh counter bằng `COUNT()` dòng con. Phải giữ transaction nghiệp vụ và truy vấn đối soát.

**Re-registration đã nhận diện thay đổi cần thiết.** Không thể giữ nguyên `ON CONFLICT(event_id,user_id)` dựa trên unique cũ sau khi đổi thành partial unique. Tài liệu đã chuyển sang kích hoạt lại dòng Attendee dưới khóa event tại [§16.3.2:6952](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:6952).

**Các lựa chọn sau là trade-off đã mô tả, không tự động là lỗi:**

- Chuyển Attendee ↔ Speaker gồm hai transaction; không giữ chỗ trước.
- Đổi topic sau approval phải withdraw/reapply.
- File vẫn được thay trong cửa sổ materials.
- Event cancelled/completed giữ trạng thái lịch sử, dùng effective status.
- MVP không có Admin revoke approval.
- Tài khoản Speaker bị suspend vẫn có thể hiện trong chương trình công khai theo Q45.

## API cần giữ, đổi và loại bỏ

Bảng chuyển đổi tại [SD §16.3.5:7060](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:7060) nhìn chung bám đúng nguồn:

| Xử lý | Nhóm endpoint |
|---|---|
| Giữ | Auth, preferences, suspend/reactivate, danh sách/retry email; notification-summary sau khi sửa F09 |
| Sửa DTO/ngữ nghĩa | Event list/detail; registrations thêm conflict xuyên loại; `/me`; admin user filters/details |
| Chuyển route | Tạo/sửa/xóa/publish/cancel event sang `/admin/events`; danh sách attendees sang route Admin |
| Thay thế | Global speaker applications và review bằng submission theo event |
| Gỡ | Global speaker profile/public directory, `revoke-speaker`, quyền quản lý event của Speaker |
| Thêm | Public program; sửa/rút submission; init/complete/delete/download file; download dành cho Admin |

Việc gỡ route ngay trong cùng release là lựa chọn breaking change được mô tả rõ. Khi chưa có frontend/client triển khai, chi phí tương thích thấp hơn; vẫn cần test route cũ trả đúng `404/405`, không âm thầm giữ quyền cũ.

Không thấy kiến trúc đích yêu cầu Next.js hoặc server frontend production riêng. CORS của bucket và CSP cho direct upload vẫn cần, dù SPA/API cùng origin.

# E. Đánh giá an toàn chuyển đổi

## Với xác nhận hiện tại: không có dữ liệu cần giữ

Đường triển khai có thể đơn giản hơn kế hoạch backfill nhiều giai đoạn:

1. Chốt schema và contract đích.
2. Giữ lịch sử migration đã commit; bổ sung thay đổi chuyển schema có thể tái lập.
3. Khởi tạo môi trường dữ liệu sạch hoặc thực hiện cutover có kiểm soát trên môi trường hiện có.
4. Bỏ phần nhập ownership cũ thành submission approved nếu không có nhu cầu.
5. Deploy đồng bộ API, worker, scheduler và schema.
6. Chạy regression, storage integration và smoke test trước P6-R.

Đây là **khuyến nghị kế hoạch**, không phải thao tác đã thực hiện hay quyền reset được suy ra từ cuộc review.

Phases 1–5 vẫn là nền tảng đã triển khai: auth, registration concurrency, outbox, retry, fencing và test phải được kế thừa.

## Nếu vẫn giữ đường chuyển DB có dữ liệu

| Nội dung | Đánh giá |
|---|---|
| Migration lịch sử | Thiết kế yêu cầu forward-only; không thấy yêu cầu sửa sáu migration đã áp dụng |
| Expand/contract | Có giữ cột/bảng cũ tới M5, nhưng M1 rename là thay đổi không tương thích binary cũ |
| Published event | Bỏ single-Speaker constraint là đúng; zero-Speaker published event vẫn hợp lệ |
| Registrations và UUID | Rename tại chỗ giữ `id`, `pid`, trạng thái và thời gian là phương án hợp lý |
| Role conversion | Chuyển `speaker → user`, tăng token version, rồi đổi CHECK đúng thứ tự |
| Foreign key | `events.speaker_id` và các relation cũ cần gỡ cùng code/entity; không chỉ bỏ policy |
| Backfill | F02 và F10 phải sửa trước khi sử dụng |
| Maintenance | Tài liệu đã yêu cầu; script hiện hành cần sửa trước migration tương ứng |
| Coexistence | Không có bảo đảm rolling coexistence cho M1/M5; M3 rollback binary chỉ có giới hạn |
| Async jobs | Cần giữ worker class/payload tương thích và loại join/template theo `speaker_id` trước contraction |
| Rollback | Không thể coi `down` hay redeploy binary cũ là hoàn tác dữ liệu đầy đủ |

**Ownership cũ không chứng minh có topic được duyệt.** [SD §6.13.3:2435](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:2435) tạo `approved`, lấy event title làm topic và thời điểm migration làm review time. Đây là ánh xạ tổng hợp, không phải sự kiện nghiệp vụ đã được chứng minh.

Nếu sau này cần nhập lịch sử, phải giữ provenance rõ ràng và tránh trình bày dữ liệu tổng hợp như topic đã được người dùng nộp/Admin duyệt. Với xác nhận hiện tại, phương án gọn nhất là không cần ánh xạ này.

## Khả năng hoàn tác và phục hồi

| Thao tác | Có thể hoàn tác tới đâu? |
|---|---|
| Thêm bảng/cột chưa được sử dụng | Dễ hơn; có thể quay binary nếu schema vẫn tương thích |
| Rename bảng và thay uniqueness | Không thể chỉ quay binary; khi đã có lịch sử nhiều participation, mô hình cũ có thể không biểu diễn được |
| Backfill | Chỉ xóa được an toàn khi có provenance và chưa phát sinh phụ thuộc/chỉnh sửa |
| `speaker → user`, tăng token version | Không khôi phục đúng vai trò cũ nếu không giữ mapping; không nên giảm token version để “undo” |
| Drop cột/bảng | Cần backup/restore hoặc forward recovery; tái tạo DDL không phục hồi dữ liệu |
| Xóa object storage | Metadata DB không phục hồi được byte; cần backup object riêng |
| SMTP đã gửi | Không thể thu hồi bằng rollback DB |
| Presigned URL đã cấp | DB rollback không tự thu hồi URL |

Không có dữ liệu cần giữ làm giảm đáng kể rủi ro hiện tại. Sau khi bắt đầu có người dùng và file thật, các giới hạn phục hồi trên lại có hiệu lực.

# F. Ma trận truy vết yêu cầu

Các mã TC dưới đây là **test được đặc tả**, không mặc nhiên là test đã hiện thực hoặc đã chạy.

| Yêu cầu | Entity/ràng buộc | API/policy | Workflow/test | Kết luận |
|---|---|---|---|---|
| Chỉ Admin quản lý event | `created_by` để audit, không phải ownership | API-30–35; `can_manage_events` | TC-EVT, TC-AZ | Đủ ở cấp thiết kế; phải kiểm tra service |
| Speaker theo event | `event_participations.participation_type` | Apply/review không đổi role | TC-ROLE, TC-SUB | Phù hợp |
| Một user khác loại ở các event khác nhau | Unique theo event/user | API-17, API-21 | TC-PART | Phù hợp |
| Một loại hoạt động trong cùng event | Partial unique + CHECK | `participation_conflict` | TC-PART concurrency | Enforce được ở DB |
| Nhiều Speaker/event | Nhiều participation approved; counter riêng | API-40, API-16 | TC-REV, TC-PRG | Phù hợp; backfill F02 ngoại lệ |
| Title bắt buộc, description tùy chọn | `speaker_submissions`, length constraints | API-21/24 | TC-SUB validation | Phù hợp |
| Admin approve/reject | Status ở participation, review metadata ở submission | API-40/41; chống self-review | TC-REV | Phù hợp |
| Approved Speaker không quản lý event | Role không thay đổi | Admin-only event service | TC-AZ/TC-ROLE | Phù hợp |
| Publish chưa có Speaker | Bỏ `ck_events_speaker_required` | API-34 | TC-EVT-02 | Được mô tả và có test mục tiêu |
| Withdraw/reapply | Terminal participation cũ, submission mới | API-25/21 | TC-SUB, TC-PART | Domain rõ; quota cần F01 |
| Đổi topic sau approval | Không PATCH approved | Withdraw/reapply | TC-SUB/TC-REV | Trade-off rõ |
| File riêng tư | File FK, unique active/pending | API-26–29/42 | TC-FILE | Cần F01, F03–F05, F08 |
| Event cancel/complete | Effective status từ event | Chặn mutation | TC-EVT, TC-PART | Thiếu pending-file retention |
| Public program | Chỉ approved; DTO công khai riêng | API-16 | TC-PRG-01–04 | Phù hợp |
| Auth và revocation | Argon2id, JWT `tv`, request generations | Auth/current-user | Auth/stale-job tests | Mã có nền tảng; sửa F06 |
| Notification reliability | Outbox, checkpoints, leases | Publish + workers + sweep | Fan-out/lease/SMTP tests | Cần giữ và chạy hồi quy |
| Vite SPA cùng origin | Static middleware, image có frontend | API-14–48 theo màn hình | V21, E2E | Chưa có bằng chứng runtime; F12 |
| Migration trước Phase 6 | M1–M5 → P6-R → integration | Release tooling | TC-MIG | Trình tự tổng thể đúng; F11 |

# G. Kiểm thử còn thiếu hoặc cần điều chỉnh

## Phân loại bộ test hiện có

| Nhóm | Cách xử lý |
|---|---|
| Auth/JWT/token version/generation/stale auth jobs | Giữ; sửa fixture role nếu cần; không thay bằng test sơ lược |
| Outbox/retry/lease/fencing/SMTP timeout | Giữ invariant và failure injection; sửa publisher/template |
| Capacity/cancel/re-register concurrency | Giữ mục tiêu; chuyển bảng, thêm filter loại và xung đột Speaker |
| Event authorization | Thay owner-Speaker bằng Admin-only, kể cả gọi trực tiếp service |
| Global Speaker approval/profile/revoke | Hành vi cũ trở nên obsolete; thay bằng submission theo event |
| Notification summary | Giữ contract/test hiện có, sửa F09 trong thiết kế |
| Migration/storage/frontend | Bổ sung; baseline chưa chứng minh các workflow v1.3 |

Các test concurrency hiện hữu, như [registration_concurrency.rs:435](C:/cmd-folder/fcaj-sharing/web-source/tests/requests/registration_concurrency.rs:435), là tài sản cần giữ về **bất biến**, không cần giữ nguyên fixture mô hình cũ.

## Test ưu tiên cao

1. **Participation xuyên loại:** cùng user/event đồng thời register và apply; chỉ một participation hoạt động, counter không đổi sai.
2. **Sức chứa:** nhiều request tranh ghế cuối; cancel/re-register; giảm capacity trong lúc register.
3. **Speaker slots:** hai Admin duyệt slot cuối; approve/reject; approve/withdraw; giảm `max_speakers` đồng thời.
4. **Khóa tài khoản:** suspend cạnh approve; token cũ sau role conversion; request generation cũ không phát hành token mới.
5. **Quota upload:** withdraw/reapply xuyên submission và nhiều client đồng thời — F01.
6. **Complete:** barrier chứng minh idempotency; invalid content chuyển đúng trạng thái; không gọi storage trong transaction — F03.
7. **Quyền file:** owner khác, Admin qua `/me`, mixed IDs, file superseded/deleted, URL cũ — F04/F08.
8. **Cleanup:** PUT đang chạy qua expiry; retry delete; process chết giữa delete và ghi marker; file pending-submission khi event completed — F04/F05.
9. **Provider thật:** S3 và MinIO với credential giảm quyền; Content-Type ký; stat 403/404; content length; stream đọc giới hạn; CORS và hostname ký URL.
10. **Notification regression:** zero-Speaker publish; pending submissions không lọt vào email; approval sau publish không tự phát lại announcement; cancellation giữa fan-out.
11. **Crash SMTP:** worker chết sau gửi nhưng trước persist; chấp nhận khả năng gửi lặp, không assertion exactly-once.
12. **API contract:** route cũ bị gỡ đúng; notification-summary không có outbox; pagination upcoming/past.
13. **Frontend E2E:** Attendee đăng ký/hủy; Speaker nộp/sửa/rút/reapply; upload/replace; Admin review; chương trình công khai.
14. **Deployment:** API/worker cùng phiên bản; maintenance trước DDL; SPA fallback không nuốt `/api/*` hoặc health routes.

**Nếu giữ đường DB có dữ liệu**, thêm replay backfill sau chuyển trạng thái, collision, UUID preservation, counters và các gate M5. Nếu bỏ đường đó, không cần biến toàn bộ kiểm thử lịch sử thành điều kiện chặn hiện tại; vẫn cần test migration chain và schema đích.

# H. Quyết định còn mở

## Quyết định sản phẩm

- **Không có dữ liệu hiện tại cần bảo toàn:** đã được bạn xác nhận; cần phản ánh vào kế hoạch chuyển đổi.
- **Admin approve/reject:** đã là yêu cầu bắt buộc của cuộc review; không nên tiếp tục để cơ chế tự approve là một lựa chọn ngang hàng chưa quyết.
- **Đơn chưa được review khi event kết thúc:** cần quyết định disposition và retention.
- **Đổi topic sau approval:** mặc định withdraw/reapply đã rõ; cần chấp nhận việc mất slot cũ.
- **Admin không revoke approved Speaker và suspended Speaker vẫn công khai:** là lựa chọn Q42/Q45, cần được chấp nhận rõ trước vận hành.
- **Email quyết định:** Q36 cho phép MVP chỉ hiển thị trạng thái trong ứng dụng; thiếu email này không tự động là lỗi reliability.
- **Retention metadata/tệp:** thời hạn của approved files và filename metadata cần phù hợp mục đích sản phẩm.

## Quyết định kỹ thuật và bảo mật

- Quota upload đặt theo user, user/event hay cả hai.
- SLA thu hồi quyền đối với presigned URL đã phát hành.
- Cách bảo đảm object đã kiểm tra không tiếp tục bị ghi đè bằng PUT URL còn sống.
- Cách cleanup xử lý upload đang chạy và object xuất hiện lại.
- Mức kiểm tra PPTX: magic ZIP không chứng minh file là OOXML hợp lệ.
- Có cần checksum nội dung được xác minh xuyên suốt hay không. `stat`, kích thước, magic bytes và ETag không nên được mô tả như cùng một bảo đảm.
- Quyết định quét mã độc trước go-live. Hoãn scan và mở PDF trên origin storage là rủi ro được tài liệu thừa nhận; không được quảng bá như bảo đảm file an toàn.
- Hợp nhất semantics `/me` và `/admin`.

R2 — ghi đè sau complete — và việc hoãn quét mã độc đã được ghi nhận trong [SD §4.5.8:1157](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:1157). Tôi không chuyển các trade-off đã công khai này thành “lỗ hổng chưa được nhận diện”; chúng vẫn phải có quyết định chấp nhận rủi ro trước go-live.

## Những gì còn cần bằng chứng thực thi

Các mục [V18–V26](C:/cmd-folder/fcaj-sharing/web-source/docs/SYSTEM_DESIGN.md:7648) chưa được chứng minh chỉ bằng việc Loco có API tương ứng:

- Presign, signing headers, endpoint/path-style và hostname browser.
- Phân biệt missing object với permission denied bằng khóa giảm quyền.
- Download disposition và hành vi inline.
- SPA fallback, API 404 và health routes.
- YAML storage config và bounded stream reads.
- Migration/entity generation, grants và truncate order.
- Dependency audit/deny sau khi bật OpenDAL.
- Hành vi ETag khi overwrite.
- Build/test của các file WIP hiện có.

# I. Kế hoạch khắc phục theo ưu tiên

## Phải sửa trước khi chốt đặc tả triển khai

1. **F01:** thay quota theo submission bằng quota không thể reset qua reapply.
2. **F03–F05:** thống nhất lifecycle complete, capability URL và retention của đơn chưa duyệt.
3. **F06–F09:** sửa các mô tả có thể gây hồi quy auth, quyền DB, `/me` và notification-summary.
4. **F12:** đồng bộ filter UI/API.
5. Ghi nhận rõ các mặc định sản phẩm và quyết định bảo mật nào đã được chấp nhận.

## Phải hoàn thành trước khi chạy migration DB

1. Phản ánh xác nhận **không cần giữ dữ liệu** vào đường triển khai được chọn.
2. Nếu không nhập lịch sử: loại backfill ownership khỏi đường thực thi; vẫn triển khai đầy đủ chức năng Admin của phase M2.
3. Nếu giữ backfill: sửa **F02/F10**, thêm manifest và test replay.
4. Hoàn thành công cụ maintenance/cutover của **F11** trước M1.
5. Kiểm tra migration chain, entity, grants, scheduler và binary compatibility trên môi trường dùng để diễn tập.
6. Quy định cách xử lý queue/job cũ và storage cùng thời điểm cutover.

## Có thể giải quyết trong quá trình hiện thực

- Triển khai API/service theo thứ tự phụ thuộc M1–M5.
- Giữ cơ chế khóa/counter, auth generation và notification reliability hiện có.
- Bổ sung test cạnh tranh bằng barrier/lock observation, không chỉ `sleep`.
- Thực hiện V18–V26 và kiểm thử provider thật.
- Xây Vite React SPA, phục vụ qua Loco cùng origin.
- Chạy lại các gate cần thiết trên một snapshot mã nguồn ổn định.

## Có thể hoãn an toàn khi giữ đúng phạm vi MVP

- Email review decision, nếu UI đã thể hiện kết quả rõ.
- Chuyển loại participation nguyên tử.
- Admin revoke approval, nếu Product chấp nhận giới hạn.
- Public slide downloads và embedded previews — tiếp tục giữ private.
- Quy trình bảo toàn dữ liệu lịch sử, nếu đã chính thức bỏ nhu cầu này.

**Phase 6 chỉ nối lại sau khi mô hình mới, bộ hồi quy và P6-R đạt điều kiện.** Review này không thực hiện thay đổi repository, không chạy migration và không bắt đầu triển khai.
