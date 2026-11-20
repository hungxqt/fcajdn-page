import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { ShieldAlert, ShieldCheck } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { useAuth } from '../../context/AuthContext';
import {
  ApiError,
  getAdminEmailOwnershipSettings,
  updateAdminEmailOwnershipSettings,
} from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminEmailOwnershipSettingsView,
  EmailOwnershipPolicyKey,
} from '../../types/api';

const SETTING_LABELS: Record<EmailOwnershipPolicyKey, string> = {
  require_email_ownership_for_password_reset:
    'Yêu cầu xác minh email khi khôi phục mật khẩu',
  require_email_ownership_for_event_emails:
    'Yêu cầu xác minh email để nhận thông báo sự kiện',
  require_mfa_for_admins: 'Bắt buộc xác thực hai yếu tố (2FA) cho Quản trị viên',
};

function formatToggleTransition(oldValue: boolean, newValue: boolean): string {
  return `${oldValue ? 'Đang bật' : 'Đang tắt'} → ${newValue ? 'Đang bật' : 'Đang tắt'}`;
}

export function AdminSettingsPage() {
  useDocumentTitle('Cài đặt hệ thống');
  const { refreshUser } = useAuth();
  const [settings, setSettings] = useState<AdminEmailOwnershipSettingsView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [savingKey, setSavingKey] = useState<EmailOwnershipPolicyKey | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [callerMfaRequired, setCallerMfaRequired] = useState(false);
  const [saveSuccess, setSaveSuccess] = useState<string | null>(null);

  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const inFlightRef = useRef(false);
  const activeControllerRef = useRef<AbortController | null>(null);

  const loadSettings = useCallback(async (externalSignal?: AbortSignal) => {
    activeControllerRef.current?.abort();
    const controller = new AbortController();
    activeControllerRef.current = controller;

    const onExternalAbort = () => controller.abort();
    externalSignal?.addEventListener('abort', onExternalAbort, { once: true });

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
      ) {
        return;
      }
      setSettings(res);
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (
        controller.signal.aborted ||
        reqId !== reqSeqRef.current ||
        mutationAtStart !== mutationSeqRef.current
      ) {
        return;
      }
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      externalSignal?.removeEventListener('abort', onExternalAbort);
      if (!controller.signal.aborted && reqId === reqSeqRef.current) {
        setLoading(false);
      }
      if (activeControllerRef.current === controller) {
        activeControllerRef.current = null;
      }
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadSettings(controller.signal);
      }
    });
    return () => {
      controller.abort();
    };
  }, [loadSettings]);

  const handleToggle = async (key: EmailOwnershipPolicyKey) => {
    if (!settings || inFlightRef.current) return;

    inFlightRef.current = true;
    setSavingKey(key);
    setSaveError(null);
    setCallerMfaRequired(false);
    setSaveSuccess(null);

    const nextValue = !settings[key];
    try {
      const updated = await updateAdminEmailOwnershipSettings({ [key]: nextValue });
      mutationSeqRef.current += 1;
      setSettings(updated);
      setSaveSuccess(
        `Đã cập nhật "${SETTING_LABELS[key]}" thành ${updated[key] ? 'Đang bật' : 'Đang tắt'}.`,
      );
    } catch (err) {
      if (err instanceof ApiError && err.code === 'caller_mfa_required_first') {
        setCallerMfaRequired(true);
      } else {
        setSaveError(getFriendlyErrorMessage(err));
      }
      if (err instanceof ApiError && err.status === 403) {
        await refreshUser().catch(() => {});
      }
    } finally {
      inFlightRef.current = false;
      setSavingKey(null);
    }
  };

  if (loading && !settings) {
    return <LoadingState label="Đang tải cài đặt hệ thống..." />;
  }

  if (!settings) {
    return (
      <div className="flex flex-col gap-5">
        <div>
          <h1 className="page-title">Cài đặt hệ thống</h1>
          <p className="page-subtitle">
            Cấu hình chính sách yêu cầu chứng minh quyền sở hữu hộp thư trên toàn hệ thống.
          </p>
        </div>
        <Alert
          tone="destructive"
          title="Không tải được cài đặt hệ thống"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadSettings()}>
              Thử lại
            </Button>
          }
        >
          {loadError ?? 'Không thể đọc cấu hình hiện tại từ máy chủ.'}
        </Alert>
      </div>
    );
  }

  const resetRequired = settings.require_email_ownership_for_password_reset;
  const eventEmailsRequired = settings.require_email_ownership_for_event_emails;
  const adminMfaRequired = Boolean(settings.require_mfa_for_admins);
  const isSavingReset = savingKey === 'require_email_ownership_for_password_reset';
  const isSavingEventEmails = savingKey === 'require_email_ownership_for_event_emails';
  const isSavingAdminMfa = savingKey === 'require_mfa_for_admins';

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="page-title">Cài đặt hệ thống</h1>
          <p className="page-subtitle">
            Quản lý hai cài đặt độc lập cho yêu cầu chứng minh quyền sở hữu hộp thư (mặc định đều
            bật). Thay đổi được lưu tập trung và áp dụng ngay cho API cùng tiến trình gửi email.
          </p>
        </div>
        {settings.updated_at ? (
          <div className="text-xs text-muted tabular-nums">
            Cập nhật gần nhất: <strong>{formatEventDateTime(settings.updated_at)}</strong>
          </div>
        ) : null}
      </div>

      {callerMfaRequired ? (
        <Alert tone="warning" title="Cần kích hoạt 2FA cho tài khoản của bạn trước">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span>
              Bạn cần bật xác thực hai yếu tố (2FA) cho tài khoản Quản trị viên của chính mình
              trước khi bắt buộc chính sách này cho toàn bộ Quản trị viên.
            </span>
            <Link to="/me#mfa-security" className="btn btn-secondary btn-sm">
              Thiết lập 2FA ngay
            </Link>
          </div>
        </Alert>
      ) : null}
      {saveError ? (
        <Alert tone="destructive" title="Không thể lưu cài đặt">
          {saveError}
        </Alert>
      ) : null}
      {saveSuccess ? <Alert tone="success">{saveSuccess}</Alert> : null}

      <Card>
        <div className="flex items-start justify-between gap-4">
          <div className="flex flex-col gap-2" style={{ flex: 1, minWidth: 0 }}>
            <div className="flex flex-wrap items-center gap-2">
              <h2
                id="setting-password-reset-label"
                className="section-title"
                style={{ margin: 0 }}
              >
                {SETTING_LABELS.require_email_ownership_for_password_reset}
              </h2>
              <Badge tone={resetRequired ? 'ink' : 'neutral'}>
                {resetRequired ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                <span>{resetRequired ? 'Đang bật' : 'Đang tắt'}</span>
              </Badge>
              {isSavingReset ? (
                <span className="text-xs text-muted" role="status">
                  Đang lưu...
                </span>
              ) : null}
            </div>

            <p id="setting-password-reset-desc" className="text-sm text-muted" style={{ margin: 0 }}>
              <strong>Khi bật (mặc định):</strong> Chỉ tài khoản đang hoạt động, đã xác minh tài
              khoản và đã chứng minh quyền sở hữu hộp thư mới được gửi yêu cầu hoặc hoàn tất đặt lại
              mật khẩu qua email.{' '}
              <strong>Khi tắt:</strong> Tài khoản đang hoạt động và đã xác minh tài khoản (kể cả xác
              minh thủ công) có thể khôi phục mật khẩu qua email đã đăng ký mà không cần chứng minh
              quyền sở hữu hộp thư trước; thao tác đặt lại mật khẩu không tự động ghi nhận quyền sở
              hữu hộp thư.
            </p>
          </div>

          <button
            type="button"
            role="switch"
            className="switch-control"
            aria-checked={resetRequired}
            aria-labelledby="setting-password-reset-label"
            aria-describedby="setting-password-reset-desc"
            aria-busy={isSavingReset || undefined}
            disabled={savingKey !== null}
            onClick={() => void handleToggle('require_email_ownership_for_password_reset')}
          >
            <span className="switch-thumb" aria-hidden="true" />
          </button>
        </div>

        <Alert
          tone={resetRequired ? 'info' : 'warning'}
          title={
            resetRequired
              ? 'Hệ quả khi tắt yêu cầu này'
              : 'Cảnh báo bảo mật: Yêu cầu sở hữu hộp thư cho khôi phục mật khẩu đang tắt'
          }
          className="mt-4"
        >
          Khi tắt cài đặt này, tài khoản đang hoạt động và đã xác minh tài khoản có thể khôi phục
          mật khẩu qua email đã đăng ký mà không cần chứng minh quyền sở hữu hộp thư trước —{' '}
          <strong>
            bất kỳ ai kiểm soát địa chỉ email đã đăng ký đều có thể đặt lại mật khẩu tài khoản đó, kể
            cả khi quyền sở hữu hộp thư chưa từng được xác minh
          </strong>
          .
        </Alert>
      </Card>

      <Card>
        <div className="flex items-start justify-between gap-4">
          <div className="flex flex-col gap-2" style={{ flex: 1, minWidth: 0 }}>
            <div className="flex flex-wrap items-center gap-2">
              <h2
                id="setting-event-emails-label"
                className="section-title"
                style={{ margin: 0 }}
              >
                {SETTING_LABELS.require_email_ownership_for_event_emails}
              </h2>
              <Badge tone={eventEmailsRequired ? 'ink' : 'neutral'}>
                {eventEmailsRequired ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                <span>{eventEmailsRequired ? 'Đang bật' : 'Đang tắt'}</span>
              </Badge>
              {isSavingEventEmails ? (
                <span className="text-xs text-muted" role="status">
                  Đang lưu...
                </span>
              ) : null}
            </div>

            <p id="setting-event-emails-desc" className="text-sm text-muted" style={{ margin: 0 }}>
              <strong>Khi bật (mặc định):</strong> Email thông báo sự kiện chỉ được gửi cho tài khoản
              đang hoạt động, đã xác minh tài khoản, đã bật nhận thông báo và đã chứng minh quyền sở
              hữu hộp thư; người dùng chưa chứng minh hộp thư sẽ bị bỏ qua (skipped).{' '}
              <strong>Khi tắt:</strong> Tài khoản đang hoạt động, đã xác minh tài khoản và đã bật
              nhận thông báo vẫn nhận được email thông báo sự kiện ngay cả khi chưa chứng minh quyền
              sở hữu hộp thư. Các email đã bị bỏ qua trước đó không tự động gửi lại khi đổi cài đặt.
            </p>
          </div>

          <button
            type="button"
            role="switch"
            className="switch-control"
            aria-checked={eventEmailsRequired}
            aria-labelledby="setting-event-emails-label"
            aria-describedby="setting-event-emails-desc"
            aria-busy={isSavingEventEmails || undefined}
            disabled={savingKey !== null}
            onClick={() => void handleToggle('require_email_ownership_for_event_emails')}
          >
            <span className="switch-thumb" aria-hidden="true" />
          </button>
        </div>
      </Card>

      <Card>
        <div className="flex items-start justify-between gap-4">
          <div className="flex-1">
            <div className="flex flex-wrap items-center gap-2">
              <h2 id="setting-admin-mfa-label" className="section-title m-0">
                {SETTING_LABELS.require_mfa_for_admins}
              </h2>
              <Badge tone={adminMfaRequired ? 'ink' : 'neutral'}>
                {adminMfaRequired ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                {adminMfaRequired ? 'Đang bật' : 'Đang tắt'}
              </Badge>
            </div>
            <p id="setting-admin-mfa-desc" className="text-sm text-muted mt-2 mb-0">
              Khi bật, mọi tài khoản Quản trị viên phải kích hoạt xác thực hai yếu tố (2FA / TOTP)
              trước khi truy cập khu vực quản trị. Quản trị viên cuối cùng đang bật 2FA không thể tự
              tắt 2FA hoặc bị hạ quyền.
            </p>
          </div>

          <button
            type="button"
            role="switch"
            className="switch-control"
            aria-checked={adminMfaRequired}
            aria-labelledby="setting-admin-mfa-label"
            aria-describedby="setting-admin-mfa-desc"
            aria-busy={isSavingAdminMfa || undefined}
            disabled={savingKey !== null}
            onClick={() => void handleToggle('require_mfa_for_admins')}
          >
            <span className="switch-thumb" aria-hidden="true" />
          </button>
        </div>
      </Card>

      {settings.recent_audits.length > 0 ? (
        <Card>
          <h2 className="section-title">Lịch sử thay đổi gần đây</h2>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th scope="col">Cài đặt</th>
                  <th scope="col">Thay đổi</th>
                  <th scope="col">Người thực hiện</th>
                  <th scope="col">Thời gian</th>
                </tr>
              </thead>
              <tbody>
                {settings.recent_audits.map((audit) => (
                  <tr key={audit.id}>
                    <td className="font-medium">
                      {SETTING_LABELS[audit.setting_key] ?? audit.setting_key}
                    </td>
                    <td>{formatToggleTransition(audit.old_value, audit.new_value)}</td>
                    <td>
                      {audit.actor_name || audit.actor_email ? (
                        <div>
                          {audit.actor_name ? (
                            <div className="font-medium">{audit.actor_name}</div>
                          ) : null}
                          {audit.actor_email ? (
                            <div className="text-xs text-subtle">{audit.actor_email}</div>
                          ) : null}
                        </div>
                      ) : (
                        <span
                          className="text-xs text-subtle tabular-nums"
                          style={{ fontFamily: 'var(--font-mono)' }}
                        >
                          {audit.actor_user_id}
                        </span>
                      )}
                    </td>
                    <td className="tabular-nums text-xs text-muted">
                      {formatEventDateTime(audit.created_at)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>
      ) : null}
    </div>
  );
}
