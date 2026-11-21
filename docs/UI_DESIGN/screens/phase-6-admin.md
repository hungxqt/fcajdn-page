# Phase 6 — Admin operations

**Concept.** Dense neutral data views let an administrator inspect an applicant, make one accountable decision, and move through the queue without hiding the result. Applies decisions **#4** (automatic FIFO plus explicit manual override), **#7** (Standard default, no offline queue), plus #1–#8.

## Admin layout and DataTable conventions
Use `AdminSidebar`/`EventSubNav` from phase 3. All content obeys 4/8/12 grid, 16/24/32px insets, 24/40px section gap. `DataTable` is `@tanstack/react-table` + shadcn primitives: labelled search, filter controls, sortable headers with `aria-sort`, selection checkbox, 44px minimum rows (32px visual dense controls retain 44px touch hit box), pagination with total and page, and contained `overflow-x:auto`. A bottom fade/scroll cue appears whenever columns overflow. Never clip columns as the current `.table-wrap` does (radius finding D2). Rows have hairline dividers, hover `surface.muted`, focus ring on the row action. Cards/tables/forms are solid; only the floating bulk bar, dropdowns and sheets use glass with fallbacks.

Data views universally define default, hover, focus-visible, active, disabled, loading skeleton, error alert/retry and empty state; long names truncate with title/expand control. Tokens: `radius.md` content surfaces, `radius.lg` buttons/statuses, `shadow.focus`, `shadow.card`, `glass.bg-strong`, `typography.body-sm/label-md/caption`, mono/tabular date fields.

## `ApprovalSplitWorkbench`
**Routes/purpose:** `/admin/registrations`, `/admin/waitlist`, `/admin/review` share selection, review and accountable bulk workflow.

**API fields/types:** registrations use `AdminRegistrationView.id,status,effective_status,queue_category,priority_rank,ahead_count,pending_since,is_stalled,applied_at,applicant,applicant_attendance,event,application,review` and `AdminRegistrationsQueryParams`; waitlist uses `WaitlistItemView.id,event_id,event_title,event_starts_at,event_capacity,event_registered_count,seats_remaining,active_pending_count,open_general_review_slots,user,status,effective_status,reason,waitlisted_at,fifo_position,is_eligible_for_auto_promote,can_promote_fifo,can_promote_with_override` and `AdminWaitlistQueryParams`; submissions use `AdminSpeakerSubmissionSummaryView.id,event,applicant,topic_title,tags,status,effective_status,has_file,submitted_at,reviewed_at`. Cite types exactly named above.

```text
1440: [table / filters / bulk selection: 7 columns][sticky inspector: 5]
768:  [table/list: 8] [inspector opens overlay]
375:  [filters] [application cards: 4] -> [bottom-sheet inspector]
```

The desktop inspector stays pinned below shell/subnav and changes on selected row. At mobile each card shows applicant, event, status, applied date and three labelled actions; details open a bottom sheet with title, close button, focus trap and return focus. Selection checkbox never triggers row inspection.

Keys only act when focus is inside the workbench, no text field/contenteditable is focused, a row is selected, and the action is currently enabled: `J` next row, `K` previous, `A` approve, `W` waitlist/promote, `R` reject. Display a discoverable `Phím tắt` button/dialog and announce result in a live region. Before destructive/bulk actions, use `OutboxConfirmDialog`.

Registration copy: `Duyệt`, `Đưa vào danh sách chờ`, `Từ chối`. Waitlist promotion copy is `Đưa lên chờ duyệt`, never “cấp chỗ”; show FIFO position and override reason input for an out-of-order action (decision #4). Batch promotion warns when 409 requires `confirm_over_capacity`; it only resubmits after explicit confirmation. Submission copy: `Duyệt bài nộp`, `Yêu cầu chỉnh sửa`, `Từ chối`.

## `ApplicantInspectorPanel`, `BulkActionBar`, `OutboxConfirmDialog`
**Inspector fields:** applicant `name,email,status`, attendance `checked_in_count,tracked_completed_registered_count,no_show_count`; application reason, applied/waitlisted/promoted/reviewed timestamps, reviewer name, review note, event capacity and priority/review hint. Types: `AdminRegistrationApplicantView`, `ApplicantAttendanceBriefView`, `AdminRegistrationApplicationDetail`, `AdminRegistrationEventSummary`, `AdminRegistrationReviewHints`, `AdminApplicantView`, `AdminSpeakerSubmissionView`.

Use definition list labels, monospace times, status text+icon, and clear reason/capacity warnings. Empty selection: `Chọn một hồ sơ để xem chi tiết.`; unavailable action tells why from `approve_blocked_reason`, rather than disabling silently.

`BulkActionBar` floats above table selection and uses `glass.bg-strong` / `blur.md` or fallback. Copy `Đã chọn {n} hồ sơ`, then available operation pills and `Bỏ chọn`. It has no destructive shortcut. `OutboxConfirmDialog` is mandatory before approve/reject/send-email batch effects: heading `Xác nhận {action}`, recipient count, human-readable active filters, affected-record list/summary, template preview with a clearly labelled preview mode, optional required note/reason, `Hủy`, and explicit final verb (`Duyệt {n} hồ sơ`, never `OK`). Dialog uses solid surface and glass scrim, focus trap/Esc/return focus; error remains inside dialog and permits retry.

## Check-in — `/admin/check-in`
**Purpose:** admit verified participants with an observable result. Default is **Standard** (decision #7): each scan stops on a full result card, then operator selects `Quét mã tiếp theo`. `Express` is an explicit toggle: continuous scans show brief toast plus sound/vibration when available, with an accessible text result log. Top mobile shortcut is `Quét QR` and is a 44px target.

**API fields/types:** request `CheckInCredential` (`qr_payload` or `ticket_id`); response `CheckInResponse.result,ticket_id,participant.name,type,check_in.id,checked_in_at,method,checked_in_by`; history `CheckInHistoryResponse.data,meta,summary.checked_in_total,checked_in_attendees,checked_in_speakers`; types `CheckInMethod`, `CheckInReceiptView`, `CheckInHistoryItemView`, `CheckInSummaryView`, `PageMeta`.

375: scanner/result/history each 4 columns; manual entry secondary drawer. 768: scanner 5/history 3. 1440: scanner/result 5, history 7. Manual label `Mã vé`; scanner permissions explain why camera is needed. Success says `{name} đã check-in lúc {time}`; duplicate says `{name} đã check-in trước đó lúc {time}`; network failure exactly `Chưa xác nhận kết quả. Thử lại cùng mã vé.` plus `Thử lại`. No optimistic check-in and no offline queue (decision #7). Use `role=status` for successes, `role=alert` for failure.

## Other admin screens
- **Events** `/admin/events`, `/admin/events/new`, `/admin/events/:id`, `/admin/events/:id/edit`: table/form/detail with `AdminEventSummaryView`/`AdminEventView` and `EventMutationPayload`; list uses contained table, forms one primary save region, fields labelled, EventSubNav on detail children.
- **Users** `/admin/users`, `/admin/users/:id`: DataTable/detail using `AdminUserView`, `AdminUserDetailView`, `UserAttendanceSummaryView`; preserve status/verification audit, never infer a user action from color.
- **Notifications** `/admin/notifications`: `AdminEmailView` table and `NotificationSummaryView`; batch email only through `OutboxConfirmDialog` preview/count/filter contract.
- **Settings** `/admin/settings`: grouped solid form cards from `AdminEmailOwnershipSettingsView` and patch payload; destructive/reversible copy makes scope clear.
- **Health** `/admin/health`: dense read-only status rows with textual health state, timestamps and retry. API fields: `AdminOpsHealthView.healthy,generated_at,breaches,outbox,email_notifications,queue,invariants,storage_cleanup`; nested metric types `AdminOpsOutboxHealth`, `AdminOpsEmailHealth`, `AdminOpsQueueHealth`, `AdminOpsInvariantsHealth`, `AdminOpsStorageCleanupHealth`. A failed health fetch is an alert with `Thử lại`; values never use color alone.
- **Audit logs** `/admin/audit-logs`: searchable contained table. API fields: `ListResponse<AdminAuditLogView>.data/meta`, `AdminAuditLogView.id,action,actor,target,metadata,created_at`, and filters `AdminAuditLogQueryParams.action,target_type,actor_id,target_id,from,to,page,page_size`; nested types `AdminAuditActorView`, `AdminAuditTargetView`. Timestamp is mono, actor/action/resource columns, expandable metadata details, and no alteration controls.

**Accessibility/out of scope:** tables have captions/labels, sortable/filter controls describe state, sheet/dialog focus behavior is Radix-compliant, actions remain reachable by pointer and keyboard, and 375px has no page horizontal scroll. Refactoring large files, endpoint changes, adding offline admission, and changing authorization/business rules are out of scope for this screen specification.
