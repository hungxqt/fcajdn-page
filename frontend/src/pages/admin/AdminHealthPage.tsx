import { useCallback, useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";
import { AlertTriangle, CheckCircle2, RotateCw } from "lucide-react";
import { Alert } from "../../components/ui/Alert";
import { buttonVariants, Button } from "../../components/ui/Button";
import { Badge, Card } from "../../components/ui/Card";
import { LoadingState } from "../../components/ui/Feedback";
import { getAdminOpsHealth } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { formatEventDateTime } from "../../lib/format";
import type { AdminOpsHealthView } from "../../types/api";

interface BreachMeta {
  title: string;
  description: string;
  linkTo: string;
  linkLabel: string;
}

const BREACH_METADATA: Record<string, BreachMeta> = {
  outbox_failed_gt_0: {
    title: "Outbox có bản ghi thất bại",
    description:
      "Một hoặc nhiều sự kiện outbox không thể phân phát xuống hàng đợi email.",
    linkTo: "/admin/notifications",
    linkLabel: "Kiểm tra giám sát email",
  },
  outbox_oldest_unfinished_age_gt_threshold: {
    title: "Outbox xử lý chậm bất thường",
    description:
      "Có sự kiện outbox chưa hoàn tất vượt quá ngưỡng thời gian chờ.",
    linkTo: "/admin/notifications",
    linkLabel: "Xem nhật ký email",
  },
  outbox_expired_leases_5m_gt_0: {
    title: "Outbox hết hạn lease worker",
    description:
      "Worker xử lý outbox có thể đã dừng giữa chừng trong 5 phút gần đây.",
    linkTo: "/admin/notifications",
    linkLabel: "Xem giám sát email",
  },
  email_failed_1h_gt_5pct: {
    title: "Tỷ lệ gửi email lỗi vượt ngưỡng 5% (1h)",
    description:
      "Kiểm tra cấu hình SMTP và danh sách email thất bại để gửi lại.",
    linkTo: "/admin/notifications?status=failed",
    linkLabel: "Xem email thất bại",
  },
  email_pending_stale_1h_gt_0: {
    title: "Có email chờ gửi tồn đọng trên 1 giờ",
    description:
      "Hàng đợi gửi email có bản ghi bị kẹt ở trạng thái chờ quá 1 giờ.",
    linkTo: "/admin/notifications?status=pending",
    linkLabel: "Xem email đang chờ",
  },
  email_expired_leases_5m_gt_0: {
    title: "Worker gửi email hết hạn lease",
    description:
      "Phát hiện tác vụ gửi email hết hạn lease trong 5 phút gần nhất.",
    linkTo: "/admin/notifications?status=sending",
    linkLabel: "Xem email đang gửi",
  },
  queue_backlog_5m_gt_0: {
    title: "Hàng đợi nền tồn đọng trên 5 phút",
    description:
      "Các tác vụ nền trong pg_loco_queue đang chờ xử lý quá 5 phút.",
    linkTo: "/admin/notifications",
    linkLabel: "Kiểm tra hàng đợi",
  },
  queue_failed_1h_gt_0: {
    title: "Hàng đợi nền có tác vụ lỗi (1h)",
    description: "Có công việc nền thất bại trong 1 giờ qua.",
    linkTo: "/admin/notifications?status=failed",
    linkLabel: "Kiểm tra email thất bại",
  },
  queue_table_missing: {
    title: "Thiếu bảng hàng đợi pg_loco_queue",
    description: "Không tìm thấy hoặc không thể đọc bảng hàng đợi nền.",
    linkTo: "/admin/events",
    linkLabel: "Quay lại sự kiện",
  },
  registration_counter_drift_gt_0: {
    title: "Lệch bộ đếm người tham dự (registered_count)",
    description:
      "Số registered_count trên sự kiện không khớp số bản ghi đã xác nhận.",
    linkTo: "/admin/events",
    linkLabel: "Kiểm tra sự kiện",
  },
  approved_speaker_count_drift_gt_0: {
    title: "Lệch bộ đếm diễn giả (approved_speaker_count)",
    description:
      "Số approved_speaker_count trên sự kiện không khớp số diễn giả đã duyệt.",
    linkTo: "/admin/review",
    linkLabel: "Kiểm tra diễn giả",
  },
  published_without_outbox_gt_0: {
    title: "Sự kiện công bố thiếu outbox thông báo",
    description:
      "Có sự kiện đang mở chưa có sự kiện outbox event.published tương ứng.",
    linkTo: "/admin/events",
    linkLabel: "Kiểm tra sự kiện",
  },
  attendee_without_application_gt_0: {
    title: "Tham dự viên thiếu hồ sơ đơn đăng ký",
    description:
      "Phát hiện bản ghi tham dự thiếu dòng attendee_applications đi kèm.",
    linkTo: "/admin/registrations",
    linkLabel: "Mở hàng chờ tham dự",
  },
  attendee_decision_mismatch_gt_0: {
    title: "Trạng thái tham dự lệch quyết định duyệt",
    description:
      "Trạng thái event_participations không khớp kết quả xét duyệt.",
    linkTo: "/admin/registrations",
    linkLabel: "Mở hàng chờ tham dự",
  },
  attendee_self_review_gt_0: {
    title: "Phát hiện tự xét duyệt đơn tham dự",
    description: "Có bản ghi có actor xét duyệt trùng với người nộp đơn.",
    linkTo: "/admin/audit-logs",
    linkLabel: "Xem nhật ký quản trị",
  },
  active_participation_duplicates_gt_0: {
    title: "Trùng lặp tham gia đang hoạt động",
    description:
      "Phát hiện người dùng có nhiều hơn một bản ghi tham gia hoạt động trên cùng sự kiện.",
    linkTo: "/admin/registrations",
    linkLabel: "Kiểm tra đăng ký",
  },
  waitlisted_with_active_conflict_gt_0: {
    title: "Danh sách chờ xung đột bản ghi hoạt động",
    description:
      "Có bản ghi waitlisted trùng người dùng với bản ghi hoạt động khác trên cùng sự kiện.",
    linkTo: "/admin/waitlist",
    linkLabel: "Mở danh sách chờ",
  },
  waitlisted_without_application_gt_0: {
    title: "Danh sách chờ thiếu hồ sơ hoặc mốc thời gian",
    description:
      "Phát hiện dòng waitlisted thiếu attendee_applications hoặc waitlisted_at.",
    linkTo: "/admin/waitlist",
    linkLabel: "Mở danh sách chờ",
  },
  orphan_requested_fallbacks_gt_0: {
    title: "Dự phòng tham dự bị treo (orphan fallback)",
    description:
      "Có yêu cầu dự phòng còn ở trạng thái requested dù đề xuất diễn giả đã kết thúc.",
    linkTo: "/admin/review",
    linkLabel: "Kiểm tra đề xuất diễn giả",
  },
  activated_fallback_mismatch_gt_0: {
    title: "Sai lệch liên kết dự phòng đã kích hoạt",
    description:
      "Bản ghi fallback đã kích hoạt nhưng thiếu liên kết attendee_applications khớp.",
    linkTo: "/admin/registrations",
    linkLabel: "Kiểm tra đăng ký",
  },
  submission_files_stale_pending_gt_0: {
    title: "Tệp slide pending quá hạn chưa dọn",
    description:
      "Có tệp slide ở trạng thái pending quá thời hạn tải lên + ân hạn.",
    linkTo: "/admin/review",
    linkLabel: "Kiểm tra đề xuất",
  },
  submission_files_unpurged_24h_gt_0: {
    title: "Tệp slide đã thu hồi chưa xóa khỏi lưu trữ (>24h)",
    description:
      "Tệp slide hết hạn/xóa quá 24 giờ vẫn chưa được xóa vật lý trên S3.",
    linkTo: "/admin/review",
    linkLabel: "Kiểm tra đề xuất",
  },
  avatars_stale_pending_gt_0: {
    title: "Ảnh đại diện pending quá hạn chưa dọn",
    description:
      "Có phiên tải ảnh đại diện pending chưa được đánh dấu hết hạn.",
    linkTo: "/admin/users",
    linkLabel: "Quản lý người dùng",
  },
  avatars_retired_unpurged_24h_gt_0: {
    title: "Ảnh đại diện cũ chưa xóa khỏi lưu trữ (>24h)",
    description:
      "Có ảnh đại diện đã ngừng dùng quá 24 giờ chưa được xóa khỏi S3.",
    linkTo: "/admin/users",
    linkLabel: "Quản lý người dùng",
  },
  event_banners_stale_pending_gt_0: {
    title: "Ảnh bìa sự kiện pending quá hạn chưa dọn",
    description: "Có phiên tải ảnh bìa sự kiện pending chưa được dọn sạch.",
    linkTo: "/admin/events",
    linkLabel: "Quản lý sự kiện",
  },
  event_banners_retired_unpurged_24h_gt_0: {
    title: "Ảnh bìa sự kiện cũ chưa xóa khỏi lưu trữ (>24h)",
    description:
      "Có ảnh bìa đã thay thế/gỡ bỏ quá 24 giờ chưa được xóa khỏi S3.",
    linkTo: "/admin/events",
    linkLabel: "Quản lý sự kiện",
  },
};

function describeBreach(code: string): BreachMeta {
  if (BREACH_METADATA[code]) {
    return BREACH_METADATA[code];
  }
  return {
    title: `Ngưỡng cảnh báo: ${code}`,
    description:
      "Chỉ số vận hành vượt ngưỡng cho phép. Vui lòng kiểm tra nhật ký hệ thống.",
    linkTo: "/admin/notifications",
    linkLabel: "Kiểm tra chi tiết",
  };
}

function formatAgeSeconds(secs: number): string {
  if (!Number.isFinite(secs) || secs <= 0) return "0 giây";
  if (secs < 60) return `${Math.round(secs)} giây`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins} phút`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  return remMins > 0 ? `${hours} giờ ${remMins} phút` : `${hours} giờ`;
}

export function AdminHealthPage() {
  const [data, setData] = useState<AdminOpsHealthView | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const reqSeqRef = useRef(0);
  const activeControllerRef = useRef<AbortController | null>(null);

  const loadHealth = useCallback(
    async (externalSignal?: AbortSignal, isManualRefresh = false) => {
      activeControllerRef.current?.abort();
      const controller = new AbortController();
      activeControllerRef.current = controller;

      const onExternalAbort = () => controller.abort();
      externalSignal?.addEventListener("abort", onExternalAbort, {
        once: true,
      });

      const reqId = ++reqSeqRef.current;

      try {
        await Promise.resolve();
        if (controller.signal.aborted || reqId !== reqSeqRef.current) return;

        if (isManualRefresh) {
          setRefreshing(true);
        } else {
          setLoading(true);
        }
        setErrorMsg(null);

        const res = await getAdminOpsHealth(controller.signal);
        if (controller.signal.aborted || reqId !== reqSeqRef.current) {
          return;
        }
        setData(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === "AbortError") return;
        if (controller.signal.aborted || reqId !== reqSeqRef.current) {
          return;
        }
        setErrorMsg(getFriendlyErrorMessage(err));
      } finally {
        externalSignal?.removeEventListener("abort", onExternalAbort);
        if (!controller.signal.aborted && reqId === reqSeqRef.current) {
          setLoading(false);
          setRefreshing(false);
        }
        if (activeControllerRef.current === controller) {
          activeControllerRef.current = null;
        }
      }
    },
    [],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadHealth(controller.signal, false);
      }
    });
    return () => {
      controller.abort();
    };
  }, [loadHealth]);

  if (loading && !data) {
    return <LoadingState label="Đang kiểm tra sức khỏe hệ thống..." />;
  }

  if (!data) {
    return (
      <div className="ui-flex-col ui-gap-6 min-w-0">
        <div className="grid min-w-0 grid-cols-1 ui-gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start">
          <div>
            <h1 className="ui-m-0 text-2xl font-semibold leading-heading tracking-heading text-text-strong sm:text-5xl">
              Sức khỏe hệ thống
            </h1>
            <p className="ui-m-0 ui-mt-2 max-w-3xl text-base text-text-muted">
              Theo dõi hàng đợi, outbox email, dọn dẹp lưu trữ và toàn vẹn dữ
              liệu theo thời gian thực.
            </p>
          </div>
          <Button
            variant="outline"
            size="lg"
            onClick={() => void loadHealth(undefined, true)}
          >
            <RotateCw size={14} aria-hidden="true" />
            Làm mới
          </Button>
        </div>
        <Alert
          tone="destructive"
          title="Không tải được trạng thái sức khỏe hệ thống"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void loadHealth(undefined, true)}
            >
              Thử lại
            </Button>
          }
        >
          {errorMsg ?? "Không thể kết nối máy chủ."}
        </Alert>
      </div>
    );
  }

  const hardInvariants: Array<{ key: string; label: string; value: number }> = [
    {
      key: "registration_counter_drift",
      label: "Đồng bộ bộ đếm registered_count",
      value: data.invariants.registration_counter_drift,
    },
    {
      key: "approved_speaker_count_drift",
      label: "Đồng bộ bộ đếm approved_speaker_count",
      value: data.invariants.approved_speaker_count_drift,
    },
    {
      key: "published_without_outbox",
      label: "Sự kiện công bố có outbox tương ứng",
      value: data.invariants.published_without_outbox,
    },
    {
      key: "attendee_without_application",
      label: "Tham dự viên có hồ sơ attendee_applications",
      value: data.invariants.attendee_without_application,
    },
    {
      key: "attendee_decision_mismatch",
      label: "Trạng thái tham dự khớp quyết định duyệt",
      value: data.invariants.attendee_decision_mismatch,
    },
    {
      key: "attendee_self_review",
      label: "Không có tự xét duyệt đơn tham dự",
      value: data.invariants.attendee_self_review,
    },
    {
      key: "active_participation_duplicates",
      label: "Duy nhất tham gia hoạt động mỗi sự kiện",
      value: data.invariants.active_participation_duplicates,
    },
    {
      key: "waitlisted_with_active_conflict",
      label: "Danh sách chờ không xung đột bản ghi hoạt động",
      value: data.invariants.waitlisted_with_active_conflict,
    },
    {
      key: "waitlisted_without_application",
      label: "Danh sách chờ có đầy đủ hồ sơ & mốc chờ",
      value: data.invariants.waitlisted_without_application,
    },
    {
      key: "orphan_requested_fallbacks",
      label: "Không có dự phòng requested bị treo",
      value: data.invariants.orphan_requested_fallbacks,
    },
    {
      key: "activated_fallback_mismatch",
      label: "Liên kết dự phòng đã kích hoạt hợp lệ",
      value: data.invariants.activated_fallback_mismatch,
    },
  ];

  return (
    <div className="ui-flex-col ui-gap-6 min-w-0">
      <div className="grid min-w-0 grid-cols-1 ui-gap-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start">
        <div>
          <h1 className="ui-m-0 text-2xl font-semibold leading-heading tracking-heading text-text-strong sm:text-5xl">
            Sức khỏe hệ thống
          </h1>
          <p className="ui-m-0 ui-mt-2 max-w-3xl text-base text-text-muted tabular-nums">
            Kiểm tra gần nhất:{" "}
            <strong>{formatEventDateTime(data.generated_at)}</strong>
          </p>
        </div>
        <Button
          variant="outline"
          size="lg"
          loading={refreshing}
          disabled={refreshing}
          onClick={() => void loadHealth(undefined, true)}
        >
          <RotateCw size={14} aria-hidden="true" />
          Làm mới
        </Button>
      </div>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

      <Alert
        tone={data.healthy ? "success" : "destructive"}
        title={
          data.healthy
            ? "Hệ thống hoạt động bình thường"
            : `Hệ thống đang ở trạng thái suy giảm (${data.breaches.length} ngưỡng cảnh báo)`
        }
      >
        {data.healthy
          ? "Tất cả ngưỡng hàng đợi, phân phát email, dọn dẹp lưu trữ và toàn vẹn dữ liệu đều đạt chuẩn."
          : "Phát hiện các chỉ số vượt ngưỡng cần Quản trị viên kiểm tra và xử lý."}
      </Alert>

      {data.breaches.length > 0 ? (
        <div className="ui-flex-col ui-gap-3">
          {data.breaches.map((breachCode) => {
            const meta = describeBreach(breachCode);
            return (
              <Alert
                key={breachCode}
                tone="destructive"
                title={meta.title}
                action={
                  <Link
                    to={meta.linkTo}
                    className={buttonVariants({
                      variant: "outline",
                      size: "sm",
                    })}
                  >
                    {meta.linkLabel}
                  </Link>
                }
              >
                <div>{meta.description}</div>
                <div className="ui-mt-2 font-mono text-xs">
                  Mã cảnh báo: {breachCode}
                </div>
              </Alert>
            );
          })}
        </div>
      ) : null}

      {data.invariants.waitlist_promotion_stall > 0 ? (
        <Alert
          tone="warning"
          title={`Cảnh báo tham khảo: ${data.invariants.waitlist_promotion_stall} sự kiện có tồn đọng chuyển danh sách chờ`}
          action={
            <Link
              to="/admin/waitlist"
              className={buttonVariants({ variant: "outline", size: "sm" })}
            >
              Mở danh sách chờ
            </Link>
          }
        >
          Chỉ số tham khảo (advisory): có sự kiện đang mở còn suất xem xét trống
          trong khi ứng viên danh sách chờ vẫn đang đợi. Cảnh báo này không đánh
          dấu hệ thống lỗi.
        </Alert>
      ) : null}

      <div className="grid grid-cols-1 ui-gap-6 xl:grid-cols-2">
        <Card>
          <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
            Outbox sự kiện
          </h2>
          <div className="ui-flex-col ui-gap-3 tabular-nums">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Đang chờ (Pending)</span>
              <strong>{data.outbox.pending}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Đang xử lý (Processing)</span>
              <strong>{data.outbox.processing}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Thất bại (Failed)</span>
              <strong
                className={
                  data.outbox.failed > 0 ? "text-status-error-text" : undefined
                }
              >
                {data.outbox.failed}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Bản ghi cũ nhất chưa xong</span>
              <strong>
                {formatAgeSeconds(data.outbox.oldest_unfinished_age_secs)}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Hết hạn lease (5 phút)</span>
              <strong>{data.outbox.expired_leases_5m}</strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
            Phân phát Email
          </h2>
          <div className="ui-flex-col ui-gap-3 tabular-nums">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Đang chờ (Pending)</span>
              <strong>{data.email_notifications.pending}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Đang gửi (Sending)</span>
              <strong>{data.email_notifications.sending}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Đã gửi (1 giờ qua)</span>
              <strong>{data.email_notifications.sent_1h}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Thất bại (1 giờ qua)</span>
              <strong
                className={
                  data.email_notifications.failed_1h > 0
                    ? "text-status-error-text"
                    : undefined
                }
              >
                {data.email_notifications.failed_1h}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Chờ gửi quá 1 giờ</span>
              <strong>{data.email_notifications.pending_stale_1h}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Hết hạn lease (5 phút)</span>
              <strong>{data.email_notifications.expired_leases_5m}</strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
            Hàng đợi nền (Queue)
          </h2>
          <div className="ui-flex-col ui-gap-3 tabular-nums">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Đang xếp hàng (Queued)</span>
              <strong>{data.queue.queued}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Tồn đọng quá 5 phút</span>
              <strong
                className={
                  data.queue.backlog_5m > 0
                    ? "text-status-error-text"
                    : undefined
                }
              >
                {data.queue.backlog_5m}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Thất bại (1 giờ qua)</span>
              <strong>{data.queue.failed_1h}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Tổng thất bại</span>
              <strong>{data.queue.failed_total}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Trạng thái bảng hàng đợi</span>
              <strong>
                {data.queue.table_missing ? "Thiếu bảng" : "Sẵn sàng"}
              </strong>
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
            Hồ sơ chờ duyệt &amp; Lưu trữ S3
          </h2>
          <div className="ui-flex-col ui-gap-3 tabular-nums">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">
                Đơn tham dự đang chờ duyệt
              </span>
              <strong>{data.invariants.pending_application_count}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Đơn chờ lâu nhất</span>
              <strong>
                {formatAgeSeconds(data.invariants.pending_oldest_age_secs)}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Slide pending quá hạn</span>
              <strong>
                {data.storage_cleanup.submission_files_stale_pending}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">
                Slide chưa xóa S3 (1h / 24h)
              </span>
              <strong>
                {data.storage_cleanup.submission_files_unpurged_1h} /{" "}
                {data.storage_cleanup.submission_files_unpurged_24h}
              </strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">Avatar pending quá hạn</span>
              <strong>{data.storage_cleanup.avatars_stale_pending}</strong>
            </div>
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
              <span className="text-text-muted">
                Avatar cũ chưa xóa S3 (1h / 24h)
              </span>
              <strong>
                {data.storage_cleanup.avatars_retired_unpurged_1h} /{" "}
                {data.storage_cleanup.avatars_retired_unpurged_24h}
              </strong>
            </div>
            {data.storage_cleanup.event_banners_stale_pending !== undefined ||
            data.storage_cleanup.event_banners_retired_unpurged_24h !==
              undefined ? (
              <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 border-b border-solid border-border-hairline pb-3 last:border-b-0 last:pb-0">
                <span className="text-text-muted">
                  Banner pending / chưa xóa 24h
                </span>
                <strong>
                  {data.storage_cleanup.event_banners_stale_pending ?? 0} /{" "}
                  {data.storage_cleanup.event_banners_retired_unpurged_24h ?? 0}
                </strong>
              </div>
            ) : null}
          </div>
        </Card>
      </div>

      <Card>
        <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
          Kiểm tra toàn vẹn dữ liệu (Invariants)
        </h2>
        <div className="ui-flex-col ui-gap-3 tabular-nums">
          {hardInvariants.map((item) => (
            <div
              key={item.key}
              className="ui-flex ui-items-center ui-justify-between ui-gap-4 rounded-md bg-surface-muted px-4 py-3"
            >
              <span className="text-sm font-medium text-text-default">
                {item.label}
              </span>
              {item.value === 0 ? (
                <Badge tone="outline">
                  <CheckCircle2 size={12} aria-hidden="true" />
                  Đạt
                </Badge>
              ) : (
                <Badge tone="destructive">
                  <AlertTriangle size={12} aria-hidden="true" />
                  Lệch: {item.value}
                </Badge>
              )}
            </div>
          ))}
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 rounded-md bg-surface-muted px-4 py-3">
            <span className="text-sm font-medium text-text-default">
              Tồn đọng tự động chuyển danh sách chờ (tham khảo)
            </span>
            {data.invariants.waitlist_promotion_stall === 0 ? (
              <Badge tone="outline">
                <CheckCircle2 size={12} aria-hidden="true" />
                Đạt
              </Badge>
            ) : (
              <Badge tone="outline" className="badge-warning">
                <AlertTriangle size={12} aria-hidden="true" />
                Cảnh báo: {data.invariants.waitlist_promotion_stall}
              </Badge>
            )}
          </div>
        </div>
      </Card>
    </div>
  );
}
