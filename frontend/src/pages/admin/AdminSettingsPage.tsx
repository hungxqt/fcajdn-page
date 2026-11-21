import { useCallback, useEffect, useRef, useState } from "react";
import { useAdminMobileLayout } from "../../components/admin/useAdminMobileLayout";
import { ShieldAlert, ShieldCheck } from "lucide-react";
import {
  AdminMobileCard,
  AdminPage,
  AdminPageHeader,
  AdminTableRegion,
} from "../../components/admin/AdminPage";
import { Alert } from "../../components/ui/Alert";
import { Button } from "../../components/ui/Button";
import { Badge, Card } from "../../components/ui/Card";
import { LoadingState } from "../../components/ui/Feedback";
import { Toggle } from "../../components/ui/Toggle";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../components/ui/shadcn/table";
import { useAuth } from "../../context/AuthContext";
import {
  ApiError,
  getAdminEmailOwnershipSettings,
  updateAdminEmailOwnershipSettings,
} from "../../lib/api";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { formatEventDateTime } from "../../lib/format";
import type {
  AdminEmailOwnershipSettingsView,
  EmailOwnershipPolicyKey,
} from "../../types/api";

const SETTING_LABELS: Record<EmailOwnershipPolicyKey, string> = {
  require_email_ownership_for_password_reset:
    "Yêu cầu xác minh email khi khôi phục mật khẩu",
  require_email_ownership_for_event_emails:
    "Yêu cầu xác minh email để nhận thông báo sự kiện",
};
const SETTING_DESCRIPTIONS: Record<EmailOwnershipPolicyKey, string> = {
  require_email_ownership_for_password_reset:
    "Khi bật, chỉ tài khoản đang hoạt động, đã xác minh và đã chứng minh quyền sở hữu hộp thư mới có thể đặt lại mật khẩu qua email.",
  require_email_ownership_for_event_emails:
    "Khi bật, email sự kiện chỉ được gửi cho tài khoản đủ điều kiện và đã chứng minh quyền sở hữu hộp thư.",
};
function formatToggleTransition(oldValue: boolean, newValue: boolean): string {
  return `${oldValue ? "Đang bật" : "Đang tắt"} → ${newValue ? "Đang bật" : "Đang tắt"}`;
}

export function AdminSettingsPage() {
  const { refreshUser } = useAuth();
  const [settings, setSettings] =
    useState<AdminEmailOwnershipSettingsView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [savingKey, setSavingKey] = useState<EmailOwnershipPolicyKey | null>(
    null,
  );
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);
  const mobile = useAdminMobileLayout();
  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const inFlightRef = useRef(false);
  const activeControllerRef = useRef<AbortController | null>(null);

  const loadSettings = useCallback(async (externalSignal?: AbortSignal) => {
    activeControllerRef.current?.abort();
    const controller = new AbortController();
    activeControllerRef.current = controller;
    const onExternalAbort = () => controller.abort();
    externalSignal?.addEventListener("abort", onExternalAbort, { once: true });
    const reqId = ++reqSeqRef.current;
    const mutationAtStart = mutationSeqRef.current;
    try {
      await Promise.resolve();
      if (controller.signal.aborted || reqId !== reqSeqRef.current) return;
      setLoading(true);
      setLoadError(null);
      const res = await getAdminEmailOwnershipSettings(controller.signal);
      if (
        controller.signal.aborted ||
        reqId !== reqSeqRef.current ||
        mutationAtStart !== mutationSeqRef.current
      )
        return;
      setSettings(res);
    } catch (err) {
      if (err instanceof DOMException && err.name === "AbortError") return;
      if (
        !controller.signal.aborted &&
        reqId === reqSeqRef.current &&
        mutationAtStart === mutationSeqRef.current
      )
        setLoadError(getFriendlyErrorMessage(err));
    } finally {
      externalSignal?.removeEventListener("abort", onExternalAbort);
      if (!controller.signal.aborted && reqId === reqSeqRef.current)
        setLoading(false);
      if (activeControllerRef.current === controller)
        activeControllerRef.current = null;
    }
  }, []);
  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) void loadSettings(controller.signal);
    });
    return () => controller.abort();
  }, [loadSettings]);

  const handleToggle = async (key: EmailOwnershipPolicyKey) => {
    if (!settings || inFlightRef.current) return;
    inFlightRef.current = true;
    setSavingKey(key);
    setSaveError(null);
    setSaveSuccess(null);
    const nextValue = !settings[key];
    try {
      const updated = await updateAdminEmailOwnershipSettings({
        [key]: nextValue,
      });
      mutationSeqRef.current += 1;
      setSettings(updated);
      setSaveSuccess(
        `Đã cập nhật "${SETTING_LABELS[key]}" thành ${updated[key] ? "Đang bật" : "Đang tắt"}.`,
      );
    } catch (err) {
      setSaveError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && err.status === 403)
        await refreshUser().catch(() => {});
    } finally {
      inFlightRef.current = false;
      setSavingKey(null);
    }
  };

  if (loading && !settings)
    return <LoadingState label="Đang tải cài đặt hệ thống..." />;
  if (!settings)
    return (
      <AdminPage>
        <AdminPageHeader
          title="Cài đặt hệ thống"
          description="Cấu hình chính sách chứng minh quyền sở hữu hộp thư trên toàn hệ thống."
        />
        <Alert
          tone="destructive"
          title="Không tải được cài đặt hệ thống"
          action={
            <Button
              size="sm"
              variant="secondary"
              onClick={() => void loadSettings()}
            >
              Thử lại
            </Button>
          }
        >
          {loadError ?? "Không thể đọc cấu hình hiện tại từ máy chủ."}
        </Alert>
      </AdminPage>
    );

  const renderSetting = (key: EmailOwnershipPolicyKey) => {
    const enabled = settings[key];
    const saving = savingKey === key;
    const settingId =
      key === "require_email_ownership_for_password_reset"
        ? "setting-password-reset"
        : "setting-event-emails";
    return (
      <Card key={key} className="ui-flex-col ui-gap-4">
        <div className="grid min-w-0 grid-cols-[minmax(0,1fr)_auto] ui-gap-4">
          <div className="min-w-0">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              <h2
                id={`${settingId}-label`}
                className="ui-m-0 text-lg font-semibold leading-heading text-text-strong"
              >
                {SETTING_LABELS[key]}
              </h2>
              <Badge tone={enabled ? "ink" : "neutral"}>
                {enabled ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                <span>{enabled ? "Đang bật" : "Đang tắt"}</span>
              </Badge>
              {saving ? (
                <span className="text-xs text-text-muted" role="status">
                  Đang lưu...
                </span>
              ) : null}
            </div>
            <p
              id={`${settingId}-desc`}
              className="ui-m-0 ui-mt-2 text-sm text-text-muted"
            >
              {SETTING_DESCRIPTIONS[key]}
            </p>
          </div>
          <Toggle
            role="switch"
            selected={enabled}
            aria-checked={enabled}
            aria-labelledby={`${settingId}-label`}
            aria-describedby={`${settingId}-desc`}
            aria-busy={saving || undefined}
            disabled={savingKey !== null}
            onClick={() => void handleToggle(key)}
            className="min-h-control-lg w-ext-48 min-w-ext-48 border-transparent bg-transparent p-0 data-[state=off]:justify-start data-[state=on]:justify-end data-[state=on]:border-transparent data-[state=on]:bg-transparent"
          >
            <span className="sr-only">{enabled ? "Tắt" : "Bật"}</span>
            <span
              aria-hidden="true"
              className={`ui-flex ui-items-center h-control-sm w-ext-48 rounded-lg p-1 ${enabled ? "ui-justify-end bg-action-primary" : "ui-justify-start bg-surface-hover"}`}
            >
              <span className="size-6 rounded-lg border border-solid border-border-default bg-surface-base shadow-card" />
            </span>
          </Toggle>
        </div>
        {key === "require_email_ownership_for_password_reset" ? (
          <Alert
            tone={enabled ? "info" : "warning"}
            title={enabled ? "Hệ quả khi tắt yêu cầu này" : "Cảnh báo bảo mật"}
          >
            Khi tắt, bất kỳ ai kiểm soát địa chỉ email đã đăng ký đều có thể đặt
            lại mật khẩu tài khoản đó, kể cả khi quyền sở hữu hộp thư chưa từng
            được xác minh.
          </Alert>
        ) : (
          <p className="ui-m-0 text-sm text-text-muted">
            Các email đã bị bỏ qua trước đó không tự động gửi lại khi đổi cài
            đặt.
          </p>
        )}
      </Card>
    );
  };

  return (
    <AdminPage>
      <AdminPageHeader
        title="Cài đặt hệ thống"
        description="Quản lý hai chính sách sở hữu hộp thư độc lập. Thay đổi được lưu tập trung và áp dụng ngay."
        meta={
          settings.updated_at ? (
            <>
              Cập nhật gần nhất:{" "}
              <strong>{formatEventDateTime(settings.updated_at)}</strong>
            </>
          ) : undefined
        }
      />
      {saveError ? (
        <Alert tone="destructive" title="Không thể lưu cài đặt">
          {saveError}
        </Alert>
      ) : null}
      {saveSuccess ? <Alert tone="success">{saveSuccess}</Alert> : null}
      {renderSetting("require_email_ownership_for_password_reset")}
      {renderSetting("require_email_ownership_for_event_emails")}
      {settings.recent_audits.length > 0 ? (
        <section className="ui-flex-col ui-gap-4">
          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            Lịch sử thay đổi gần đây
          </h2>
          {mobile ? (
            <div className="ui-flex-col ui-gap-4">
              {settings.recent_audits.map((audit) => (
                <AdminMobileCard
                  key={audit.id}
                  title={SETTING_LABELS[audit.setting_key] ?? audit.setting_key}
                  subtitle={formatEventDateTime(audit.created_at)}
                  summary={formatToggleTransition(
                    audit.old_value,
                    audit.new_value,
                  )}
                  details={
                    audit.actor_name || audit.actor_email || audit.actor_user_id
                  }
                />
              ))}
            </div>
          ) : null}
          {!mobile ? (
            <AdminTableRegion label="Lịch sử thay đổi cài đặt">
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>Cài đặt</TableHead>
                    <TableHead>Thay đổi</TableHead>
                    <TableHead>Người thực hiện</TableHead>
                    <TableHead>Thời gian</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {settings.recent_audits.map((audit) => (
                    <TableRow key={audit.id}>
                      <TableCell className="whitespace-normal font-medium">
                        {SETTING_LABELS[audit.setting_key] ?? audit.setting_key}
                      </TableCell>
                      <TableCell>
                        {formatToggleTransition(
                          audit.old_value,
                          audit.new_value,
                        )}
                      </TableCell>
                      <TableCell className="whitespace-normal">
                        {audit.actor_name ||
                          audit.actor_email ||
                          audit.actor_user_id}
                      </TableCell>
                      <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                        {formatEventDateTime(audit.created_at)}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </AdminTableRegion>
          ) : null}
        </section>
      ) : null}
    </AdminPage>
  );
}
