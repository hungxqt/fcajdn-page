import { useCallback, useEffect, useState } from "react";
import { useAdminMobileLayout } from "../../components/admin/useAdminMobileLayout";
import { useSearchParams } from "react-router-dom";
import { MailPlus, RotateCw } from "lucide-react";
import { ManualEmailModal } from "../../components/admin/ManualEmailModal";
import {
  AdminFilterBar,
  AdminFilterField,
  AdminMobileCard,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from "../../components/admin/AdminPage";
import { Alert } from "../../components/ui/Alert";
import { Button } from "../../components/ui/Button";
import { Badge } from "../../components/ui/Card";
import { EmptyState, LoadingState } from "../../components/ui/Feedback";
import { NativeSelect } from "../../components/ui/NativeSelect";
import { Pagination } from "../../components/ui/Pagination";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../components/ui/shadcn/table";
import { apiFetch, resendAdminEmailNotification } from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import {
  EMAIL_NOTIFICATION_TYPES,
  emailNotificationTypeLabel,
  emailSkippedReasonLabel,
  formatEventDateTime,
} from "../../lib/format";
import type { AdminEmailView, ListResponse } from "../../types/api";

function EmailStatus({ row }: { row: AdminEmailView }) {
  return (
    <Badge
      tone={
        row.status === "sent"
          ? "ink"
          : row.status === "failed"
            ? "destructive"
            : "neutral"
      }
    >
      {row.status}
    </Badge>
  );
}

export function AdminNotificationsPage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const status = searchParams.get("status") || "all";
  const notificationType = searchParams.get("notification_type") || "";
  const eventIdFilter = searchParams.get("event_id") || "";
  const page = Math.max(1, Number(searchParams.get("page") || "1") || 1);
  const [result, setResult] = useState<ListResponse<AdminEmailView> | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [retryingId, setRetryingId] = useState<string | null>(null);
  const [actionMsg, setActionMsg] = useState<string | null>(null);
  const [manualModalOpen, setManualModalOpen] = useState(false);

  const loadEmails = useCallback(async () => {
    await Promise.resolve();
    setLoading(true);
    setErrorMsg(null);
    try {
      setResult(
        await apiFetch<ListResponse<AdminEmailView>>(
          "/api/v1/admin/email-notifications",
          {
            query: {
              status,
              notification_type: notificationType || undefined,
              event_id: eventIdFilter || undefined,
              sort: "-created_at",
              page,
              page_size: 20,
            },
          },
        ),
      );
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [status, notificationType, eventIdFilter, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEmails();
    });
    return () => {
      active = false;
    };
  }, [loadEmails]);

  const handleRetry = async (id: string) => {
    setRetryingId(id);
    setErrorMsg(null);
    setActionMsg(null);
    try {
      await resendAdminEmailNotification(id);
      setActionMsg("Đã đưa email vào hàng đợi gửi lại.");
      await loadEmails();
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setRetryingId(null);
    }
  };
  const updateParam = (key: string, val: string) => {
    const next = new URLSearchParams(searchParams);
    if (val) next.set(key, val);
    else next.delete(key);
    if (key !== "page") next.set("page", "1");
    setSearchParams(next);
  };
  const matchedFilteredEvent = eventIdFilter
    ? (result?.data.find((row) => row.event?.id === eventIdFilter)?.event ??
      null)
    : null;
  const mobile = useAdminMobileLayout();
  const canRetry = (row: AdminEmailView) =>
    row.status === "failed" ||
    row.status === "sent" ||
    row.status === "skipped";

  return (
    <AdminPage>
      <AdminPageHeader
        title="Giám sát gửi email"
        description="Theo dõi trạng thái gửi, gửi email thủ công và đưa các email đã kết thúc vào hàng đợi gửi lại."
        meta={
          result ? (
            <>
              Tổng cộng:{" "}
              <strong className="text-text-strong">
                {result.meta.total_items}
              </strong>{" "}
              email
            </>
          ) : undefined
        }
        actions={
          <Button size="lg" onClick={() => setManualModalOpen(true)}>
            <MailPlus size={14} aria-hidden="true" />
            Gửi email thủ công
          </Button>
        }
      />
      <AdminFilterBar>
        <AdminFilterField label="Trạng thái" htmlFor="notification-status">
          <NativeSelect
            id="notification-status"
            aria-label="Lọc trạng thái gửi email"
            value={status}
            onChange={(e) => updateParam("status", e.target.value)}
          >
            <option value="all">Tất cả trạng thái</option>
            <option value="failed">Thất bại (failed)</option>
            <option value="pending">Đang chờ (pending)</option>
            <option value="sending">Đang gửi (sending)</option>
            <option value="sent">Đã gửi (sent)</option>
            <option value="skipped">Bỏ qua (skipped)</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Loại thông báo" htmlFor="notification-type">
          <NativeSelect
            id="notification-type"
            aria-label="Lọc loại thông báo"
            value={notificationType}
            onChange={(e) => updateParam("notification_type", e.target.value)}
          >
            <option value="">Tất cả loại email</option>
            {EMAIL_NOTIFICATION_TYPES.map((type) => (
              <option key={type} value={type}>
                {emailNotificationTypeLabel(type)}
              </option>
            ))}
          </NativeSelect>
        </AdminFilterField>
        {eventIdFilter ? (
          <div className="ui-flex ui-items-end">
            <Button
              variant="secondary"
              size="lg"
              onClick={() => updateParam("event_id", "")}
            >
              Xóa bộ lọc sự kiện ({eventIdFilter.slice(0, 8)}…)
            </Button>
          </div>
        ) : null}
      </AdminFilterBar>
      {errorMsg ? (
        <Alert
          tone="destructive"
          title="Không tải được. Thử lại."
          action={
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void loadEmails()}
            >
              Thử lại
            </Button>
          }
        >
          {errorMsg}
        </Alert>
      ) : null}
      {actionMsg ? <Alert tone="success">{actionMsg}</Alert> : null}
      {errorMsg && !result ? null : loading && !result ? (
        <LoadingState label="Đang tải nhật ký gửi email..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="Chưa có email."
          description="Không có bản ghi phù hợp với bộ lọc hiện tại."
        />
      ) : (
        <>
          {mobile ? (
            <div className="ui-flex-col ui-gap-4">
              {result.data.map((row) => (
                <AdminMobileCard
                  key={row.id}
                  title={row.recipient_email}
                  subtitle={emailNotificationTypeLabel(row.notification_type)}
                  status={<EmailStatus row={row} />}
                  summary={
                    <span className="tabular-nums">
                      Số lần thử: <strong>{row.attempts}</strong>
                    </span>
                  }
                  details={
                    <div className="ui-flex-col ui-gap-2">
                      <div>
                        {row.skipped_reason
                          ? (emailSkippedReasonLabel(row.skipped_reason) ??
                            row.skipped_reason)
                          : (row.last_error ?? "Không có lỗi.")}
                      </div>
                      <div className="font-mono">
                        {formatEventDateTime(row.sent_at || row.created_at)}
                      </div>
                    </div>
                  }
                  actions={
                    canRetry(row) ? (
                      <Button
                        size="lg"
                        variant="outline"
                        loading={retryingId === row.id}
                        onClick={() => void handleRetry(row.id)}
                      >
                        <RotateCw size={13} aria-hidden="true" />
                        Gửi lại
                      </Button>
                    ) : undefined
                  }
                />
              ))}
            </div>
          ) : null}
          {!mobile ? (
            <AdminTableRegion label="Nhật ký gửi email">
              <Table className="min-w-full">
                <TableHeader>
                  <TableRow>
                    <TableHead>Người nhận</TableHead>
                    <TableHead>Loại</TableHead>
                    <TableHead>Trạng thái</TableHead>
                    <TableHead>Số lần thử</TableHead>
                    <TableHead>Lỗi / Lý do bỏ qua</TableHead>
                    <TableHead>Thời gian</TableHead>
                    <TableHead>Thao tác</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {result.data.map((row) => (
                    <TableRow key={row.id}>
                      <TableCell className="whitespace-normal font-medium">
                        {row.recipient_email}
                      </TableCell>
                      <TableCell
                        className="whitespace-normal"
                        title={row.notification_type}
                      >
                        {emailNotificationTypeLabel(row.notification_type)}
                      </TableCell>
                      <TableCell>
                        <EmailStatus row={row} />
                      </TableCell>
                      <TableCell className="tabular-nums">
                        {row.attempts}
                      </TableCell>
                      <TableCell className="whitespace-normal text-xs">
                        {row.skipped_reason
                          ? (emailSkippedReasonLabel(row.skipped_reason) ??
                            row.skipped_reason)
                          : (row.last_error ?? "—")}
                      </TableCell>
                      <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                        {formatEventDateTime(row.sent_at || row.created_at)}
                      </TableCell>
                      <TableCell>
                        {canRetry(row) ? (
                          <Button
                            variant="outline"
                            size="sm"
                            loading={retryingId === row.id}
                            onClick={() => void handleRetry(row.id)}
                          >
                            <RotateCw size={13} aria-hidden="true" />
                            Gửi lại
                          </Button>
                        ) : (
                          "—"
                        )}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </AdminTableRegion>
          ) : null}
          <Pagination
            meta={result.meta}
            onPageChange={(p) => updateParam("page", String(p))}
          />
        </>
      )}
      <ManualEmailModal
        open={manualModalOpen}
        onClose={() => setManualModalOpen(false)}
        onDispatched={() => void loadEmails()}
        initialEvent={
          matchedFilteredEvent
            ? { id: matchedFilteredEvent.id, title: matchedFilteredEvent.title }
            : null
        }
      />
    </AdminPage>
  );
}
