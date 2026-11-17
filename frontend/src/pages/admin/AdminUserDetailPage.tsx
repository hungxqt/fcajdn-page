import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { Link, useParams } from 'react-router-dom';
import {
  ArrowLeft,
  CheckCircle2,
  Lock,
  MailCheck,
  MailQuestion,
  ShieldAlert,
  ShieldCheck,
} from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import { UserAvatar } from '../../components/ui/UserAvatar';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch, getAdminEmailOwnershipSettings } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { countChars } from '../../lib/validation';
import type {
  AccountVerificationMethod,
  AdminEmailOwnershipSettingsView,
  AdminUserDetailView,
  AdminUserView,
  AdminVerifyAccountResult,
  UserRole,
  VerificationAuditView,
} from '../../types/api';

export const VERIFY_REASON_MAX = 1000;
export const VERIFY_ACCOUNT_NOTICE =
  'Admin xác minh tài khoản; không chứng minh sở hữu hộp thư; không duyệt đăng ký sự kiện.';

// eslint-disable-next-line react-refresh/only-export-components
export function isAccountVerified(
  user: Pick<AdminUserView, 'email_verified' | 'verification'>,
): boolean {
  return user.verification ? user.verification.status === 'verified' : user.email_verified;
}

// eslint-disable-next-line react-refresh/only-export-components
export function getVerificationTimestamp(
  user: Pick<AdminUserView, 'email_verified_at' | 'verification'>,
): string | null {
  return user.verification?.verified_at ?? user.email_verified_at ?? null;
}

// eslint-disable-next-line react-refresh/only-export-components
export function getVerificationMethod(
  user: Pick<AdminUserView, 'verification'>,
): AccountVerificationMethod | string | null {
  return user.verification?.method ?? null;
}

// eslint-disable-next-line react-refresh/only-export-components
export function formatVerificationMethodLabel(
  method: AccountVerificationMethod | string | null | undefined,
  verified: boolean,
): string {
  if (!verified) return 'Chưa xác minh';
  if (method === 'email_link') return 'Qua liên kết email';
  if (method === 'admin_manual') return 'Thủ công bởi Admin';
  if (method == null) return 'Không rõ (dữ liệu trước revision)';
  return method;
}

// eslint-disable-next-line react-refresh/only-export-components
export function formatAuditSourceLabel(source: string): string {
  switch (source) {
    case 'verify_email':
      return 'Xác minh email ban đầu (verify_email)';
    case 'establish_email_ownership':
      return 'Chứng minh sở hữu hộp thư (establish_email_ownership)';
    case 'admin_manual':
      return 'Admin xác minh thủ công (admin_manual)';
    default:
      return source;
  }
}

// eslint-disable-next-line react-refresh/only-export-components
export function validateVerifyReason(reason: string): string | null {
  if (reason.includes('\0')) {
    return 'Lý do chứa ký tự không hợp lệ.';
  }
  const len = countChars(reason.trim());
  if (len > VERIFY_REASON_MAX) {
    return `Lý do xác minh tối đa ${VERIFY_REASON_MAX} ký tự.`;
  }
  return null;
}

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  const selector =
    'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]), select:not([disabled]), [tabindex]:not([tabindex="-1"])';
  return Array.from(container.querySelectorAll<HTMLElement>(selector)).filter(
    (el) => !el.hasAttribute('disabled') && el.getAttribute('aria-hidden') !== 'true',
  );
}

export function VerifyAccountModal({
  open,
  target,
  reason,
  reasonError,
  submitError,
  submitting,
  onReasonChange,
  onClose,
  onConfirm,
}: {
  open: boolean;
  target: AdminUserView | null;
  reason: string;
  reasonError: string | null;
  submitError: string | null;
  submitting: boolean;
  onReasonChange: (value: string) => void;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const panelRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const panel = panelRef.current;
    if (!panel) return;

    const reasonInput = panel.querySelector<HTMLTextAreaElement>('#verify-account-reason');
    if (reasonInput) {
      reasonInput.focus();
    } else {
      const focusables = getFocusableElements(panel);
      focusables[0]?.focus();
    }

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (!submitting) {
          e.preventDefault();
          onClose();
        }
        return;
      }
      if (e.key !== 'Tab') return;
      const focusables = getFocusableElements(panel);
      if (focusables.length === 0) return;
      const first = focusables[0];
      const last = focusables[focusables.length - 1];
      const active = document.activeElement as HTMLElement | null;

      if (e.shiftKey) {
        if (!active || active === first || !panel.contains(active)) {
          e.preventDefault();
          last.focus();
        }
      } else if (!active || active === last || !panel.contains(active)) {
        e.preventDefault();
        first.focus();
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [open, submitting, onClose]);

  if (!open || !target) return null;

  const trimmedLength = countChars(reason.trim());

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-labelledby="verify-account-modal-title"
      aria-describedby="verify-account-modal-desc"
      onClick={(e) => {
        if (e.target === e.currentTarget && !submitting) {
          onClose();
        }
      }}
    >
      <div ref={panelRef} className="modal-panel">
        <div className="flex items-center justify-between gap-3">
          <h2 id="verify-account-modal-title" className="section-title" style={{ margin: 0 }}>
            Xác minh tài khoản thủ công
          </h2>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            aria-label="Đóng hộp thoại xác minh tài khoản"
            disabled={submitting}
            onClick={onClose}
          >
            Đóng
          </button>
        </div>

        <div id="verify-account-modal-desc" className="mt-4 flex flex-col gap-3">
          <div className="card card-compact" style={{ boxShadow: 'none' }}>
            <div className="text-sm font-semibold">{target.name}</div>
            <div className="text-xs text-muted">{target.email}</div>
          </div>

          <Alert tone="warning" title="Lưu ý phạm vi xác minh">
            {VERIFY_ACCOUNT_NOTICE}
          </Alert>

          {target.status === 'suspended' ? (
            <Alert tone="destructive" title="Tài khoản đang bị tạm khóa">
              Tài khoản này vẫn bị khóa và không thể đăng nhập sau khi xác minh.
              {target.status_reason ? ` Lý do khóa hiện tại: ${target.status_reason}` : ''}
            </Alert>
          ) : null}

          {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

          <TextareaField
            id="verify-account-reason"
            label="Lý do xác minh (tùy chọn)"
            rows={3}
            placeholder="VD: Đã đối chiếu thông tin người dùng qua kênh hỗ trợ nội bộ..."
            value={reason}
            disabled={submitting}
            error={reasonError ?? undefined}
            hint={`Không bắt buộc · tối đa ${VERIFY_REASON_MAX} ký tự (${trimmedLength}/${VERIFY_REASON_MAX}).`}
            onChange={(e) => onReasonChange(e.target.value)}
          />
        </div>

        <div className="mt-6 flex items-center justify-end gap-2 flex-wrap">
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            Hủy
          </Button>
          <Button variant="primary" loading={submitting} disabled={submitting} onClick={onConfirm}>
            Xác nhận xác minh
          </Button>
        </div>
      </div>
    </div>
  );
}

function AuditDetails({
  audit,
  emptyFallback,
}: {
  audit: VerificationAuditView | null | undefined;
  emptyFallback: ReactNode;
}) {
  if (!audit) {
    return <div className="text-sm text-muted">{emptyFallback}</div>;
  }

  return (
    <dl
      className="flex flex-col gap-2 text-sm"
      style={{ margin: 0 }}
    >
      <div className="flex flex-wrap justify-between gap-2">
        <dt className="text-muted">Phương thức:</dt>
        <dd className="font-medium" style={{ margin: 0 }}>
          {formatVerificationMethodLabel(audit.method, true)}
        </dd>
      </div>
      <div className="flex flex-wrap justify-between gap-2">
        <dt className="text-muted">Nguồn ghi nhận:</dt>
        <dd className="font-medium" style={{ margin: 0 }}>
          {formatAuditSourceLabel(audit.source)}
        </dd>
      </div>
      <div className="flex flex-wrap justify-between gap-2">
        <dt className="text-muted">Thời điểm:</dt>
        <dd className="tabular-nums font-medium" style={{ margin: 0 }}>
          {formatEventDateTime(audit.verified_at)}
        </dd>
      </div>
      <div className="flex flex-wrap justify-between gap-2">
        <dt className="text-muted">Mã người thực hiện (actor):</dt>
        <dd className="tabular-nums text-xs" style={{ margin: 0, fontFamily: 'var(--font-mono)' }}>
          {audit.actor_user_id ?? 'Hệ thống (liên kết email công khai)'}
        </dd>
      </div>
      <div className="flex flex-col gap-1">
        <dt className="text-muted">Lý do:</dt>
        <dd
          style={{
            margin: 0,
            whiteSpace: 'pre-wrap',
            wordBreak: 'break-word',
          }}
        >
          {audit.reason ?? 'Không có'}
        </dd>
      </div>
    </dl>
  );
}

export function AdminUserDetailPage() {
  const { userId } = useParams<{ userId: string }>();
  const { user: currentUser, refreshUser } = useAuth();

  const [detail, setDetail] = useState<AdminUserDetailView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [roleBusy, setRoleBusy] = useState(false);

  const [verifyOpen, setVerifyOpen] = useState(false);
  const [verifyReason, setVerifyReason] = useState('');
  const [verifyReasonError, setVerifyReasonError] = useState<string | null>(null);
  const [verifySubmitError, setVerifySubmitError] = useState<string | null>(null);
  const [verifyBusy, setVerifyBusy] = useState(false);

  const [suspendOpen, setSuspendOpen] = useState(false);
  const [suspendReason, setSuspendReason] = useState('');
  const [suspendReasonError, setSuspendReasonError] = useState<string | null>(null);
  const [statusBusy, setStatusBusy] = useState(false);

  const [policySettings, setPolicySettings] = useState<AdminEmailOwnershipSettingsView | null>(
    null,
  );
  const [policyError, setPolicyError] = useState<string | null>(null);

  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const verifyTriggerRef = useRef<HTMLButtonElement | null>(null);

  const loadDetail = useCallback(
    async (signal?: AbortSignal) => {
      if (!userId) return;
      const reqId = ++reqSeqRef.current;
      const mutationAtStart = mutationSeqRef.current;
      setLoading(true);
      setLoadError(null);
      try {
        const res = await apiFetch<AdminUserDetailView>(
          `/api/v1/admin/users/${encodeURIComponent(userId)}`,
          { signal },
        );
        if (
          signal?.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        setDetail(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (
          signal?.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        setLoadError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === reqSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [userId],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadDetail(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadDetail]);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(async () => {
      if (controller.signal.aborted) return;
      try {
        const res = await getAdminEmailOwnershipSettings(controller.signal);
        if (!controller.signal.aborted) {
          setPolicySettings(res);
          setPolicyError(null);
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!controller.signal.aborted) {
          setPolicyError(getFriendlyErrorMessage(err));
        }
      }
    });
    return () => controller.abort();
  }, []);

  const handleRoleChange = async (nextRole: UserRole) => {
    if (!detail || detail.role === nextRole) return;
    setRoleBusy(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(detail.id)}/role`,
        {
          method: 'PATCH',
          body: { role: nextRole },
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setActionSuccess(
        `Đã đổi vai trò của ${updated.name} thành ${updated.role === 'admin' ? 'Admin' : 'User'}.`,
      );
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setRoleBusy(false);
    }
  };

  const openVerifyModal = (trigger: HTMLButtonElement | null) => {
    verifyTriggerRef.current = trigger;
    setVerifyReason('');
    setVerifyReasonError(null);
    setVerifySubmitError(null);
    setVerifyOpen(true);
  };

  const closeVerifyModal = () => {
    if (verifyBusy) return;
    setVerifyOpen(false);
    window.setTimeout(() => {
      if (verifyTriggerRef.current?.isConnected) {
        verifyTriggerRef.current.focus();
      } else {
        headingRef.current?.focus();
      }
    }, 0);
  };

  const handleConfirmVerify = async () => {
    if (!detail) return;
    const validationErr = validateVerifyReason(verifyReason);
    if (validationErr) {
      setVerifyReasonError(validationErr);
      return;
    }

    setVerifyReasonError(null);
    setVerifySubmitError(null);
    setActionError(null);
    setActionSuccess(null);
    setVerifyBusy(true);

    const trimmedReason = verifyReason.trim();
    try {
      const result = await apiFetch<AdminVerifyAccountResult>(
        `/api/v1/admin/users/${encodeURIComponent(detail.id)}/verify-account`,
        {
          method: 'POST',
          body: {
            confirm: true,
            ...(trimmedReason ? { reason: trimmedReason } : {}),
          },
          retryOnTransient: true,
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) =>
        prev
          ? {
              ...prev,
              ...result,
              verification_audit: result.verification_audit ?? prev.verification_audit ?? null,
            }
          : null,
      );
      setVerifyOpen(false);
      setActionSuccess(`Đã xác minh tài khoản cho ${result.name} (${result.email}).`);
      window.setTimeout(() => {
        headingRef.current?.focus();
      }, 0);
    } catch (err) {
      if (err instanceof ApiError && err.status === 403) {
        setVerifyOpen(false);
        setActionError(getFriendlyErrorMessage(err));
        await refreshUser?.().catch(() => {});
        void loadDetail();
        window.setTimeout(() => {
          headingRef.current?.focus();
        }, 0);
        return;
      }
      const fieldErrors = extractFieldErrors(err);
      if (fieldErrors.reason) {
        setVerifyReasonError(fieldErrors.reason);
      }
      setVerifySubmitError(getFriendlyErrorMessage(err));
    } finally {
      setVerifyBusy(false);
    }
  };

  const handleSuspend = async () => {
    if (!detail) return;
    const trimmed = suspendReason.trim();
    if (!trimmed) {
      setSuspendReasonError('Vui lòng nhập lý do khóa tài khoản.');
      return;
    }
    if (suspendReason.includes('\0')) {
      setSuspendReasonError('Lý do chứa ký tự không hợp lệ.');
      return;
    }
    if (countChars(trimmed) > 1000) {
      setSuspendReasonError('Lý do khóa tài khoản tối đa 1000 ký tự.');
      return;
    }

    setSuspendReasonError(null);
    setActionError(null);
    setActionSuccess(null);
    setStatusBusy(true);
    try {
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(detail.id)}/suspend`,
        {
          method: 'POST',
          body: { reason: trimmed },
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setSuspendOpen(false);
      setSuspendReason('');
      setActionSuccess(`Đã tạm khóa tài khoản ${updated.name}.`);
    } catch (err) {
      setSuspendReasonError(getFriendlyErrorMessage(err));
    } finally {
      setStatusBusy(false);
    }
  };

  const handleReactivate = async () => {
    if (!detail) return;
    setActionError(null);
    setActionSuccess(null);
    setStatusBusy(true);
    try {
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(detail.id)}/reactivate`,
        {
          method: 'POST',
        },
      );
      mutationSeqRef.current += 1;
      setDetail((prev) => (prev ? { ...prev, ...updated } : null));
      setActionSuccess(`Đã mở khóa tài khoản ${updated.name}.`);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setStatusBusy(false);
    }
  };

  if (loading && !detail) {
    return <LoadingState label="Đang tải chi tiết tài khoản..." />;
  }

  if (loadError) {
    return (
      <div className="flex flex-col gap-4">
        <Link to="/admin/users" className="btn btn-outline btn-sm" style={{ width: 'fit-content' }}>
          <ArrowLeft size={14} aria-hidden="true" />
          <span>Quay lại danh sách người dùng</span>
        </Link>
        <Alert
          tone="destructive"
          title="Không tải được chi tiết tài khoản"
          action={
            <Button size="sm" variant="secondary" onClick={() => void loadDetail()}>
              Thử lại
            </Button>
          }
        >
          {loadError}
        </Alert>
      </div>
    );
  }

  if (!detail) {
    return <EmptyState title="Không tìm thấy người dùng" />;
  }

  const isSelf = currentUser?.id === detail.id;
  const isViewerActiveAdmin = currentUser?.role === 'admin' && currentUser.status !== 'suspended';
  const verified = isAccountVerified(detail);
  const verificationMethod = getVerificationMethod(detail);
  const verifiedAt = getVerificationTimestamp(detail);
  const ownershipProven = detail.email_ownership?.status === 'proven';
  const canVerifyManually = !verified && isViewerActiveAdmin && !isSelf;
  const canChangeStatus = !isSelf && detail.role !== 'admin';

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <Link to="/admin/users" className="btn btn-outline btn-sm">
          <ArrowLeft size={14} aria-hidden="true" />
          <span>Quay lại danh sách người dùng</span>
        </Link>
        {canVerifyManually ? (
          <Button
            variant="primary"
            size="sm"
            onClick={(e) => openVerifyModal(e.currentTarget)}
          >
            <ShieldCheck size={15} aria-hidden="true" />
            <span>Xác minh tài khoản</span>
          </Button>
        ) : null}
      </div>

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}

      <Card>
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex items-start gap-4">
            <UserAvatar
              avatar={detail.avatar ?? null}
              name={detail.name}
              size={96}
              userId={detail.id}
              decorative
            />
            <div className="flex flex-col gap-2">
              <div className="flex flex-wrap items-center gap-2">
                <h1
                  ref={headingRef}
                  tabIndex={-1}
                  className="page-title"
                  style={{ fontSize: 24, outline: 'none' }}
                >
                  {detail.name}
                </h1>
                {isSelf ? <Badge tone="neutral">Bạn</Badge> : null}
              </div>
              <div className="text-sm text-muted">{detail.email}</div>
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone={detail.role === 'admin' ? 'ink' : 'neutral'}>
                  Vai trò: {detail.role === 'admin' ? 'Admin' : 'User'}
                </Badge>
                <Badge tone={detail.status === 'active' ? 'outline' : 'destructive'}>
                  {detail.status === 'active' ? (
                    <CheckCircle2 size={13} aria-hidden="true" />
                  ) : (
                    <Lock size={13} aria-hidden="true" />
                  )}
                  <span>{detail.status === 'active' ? 'Đang hoạt động' : 'Tạm khóa'}</span>
                </Badge>
                <Badge tone={verified ? 'ink' : 'neutral'}>
                  {verified ? (
                    <ShieldCheck size={13} aria-hidden="true" />
                  ) : (
                    <ShieldAlert size={13} aria-hidden="true" />
                  )}
                  <span>{verified ? 'Đã xác minh tài khoản' : 'Chưa xác minh tài khoản'}</span>
                </Badge>
                <Badge tone={ownershipProven ? 'ink' : 'outline'}>
                  {ownershipProven ? (
                    <MailCheck size={13} aria-hidden="true" />
                  ) : (
                    <MailQuestion size={13} aria-hidden="true" />
                  )}
                  <span>
                    {ownershipProven
                      ? 'Đã chứng minh sở hữu hộp thư'
                      : 'Chưa chứng minh sở hữu hộp thư'}
                  </span>
                </Badge>
              </div>
              <div className="flex flex-wrap gap-4 text-xs text-muted tabular-nums mt-1">
                <span>Ngày tạo: {formatEventDateTime(detail.created_at)}</span>
                <span>
                  Đăng nhập gần nhất:{' '}
                  {detail.last_login_at ? formatEventDateTime(detail.last_login_at) : 'Chưa từng đăng nhập'}
                </span>
              </div>
              <div className="text-xs text-subtle">
                Ảnh đại diện chỉ hiển thị để đối chiếu; quản trị viên không thể chỉnh sửa hoặc xóa ảnh
                đại diện của người khác.
              </div>
            </div>
          </div>
        </div>
      </Card>

      {detail.status === 'suspended' ? (
        <Alert tone="destructive" title="Tài khoản đang bị tạm khóa">
          <div>
            {detail.status_reason ? `Lý do: ${detail.status_reason}` : 'Không có ghi chú lý do.'}
          </div>
          {detail.status_changed_at ? (
            <div className="text-xs mt-1 tabular-nums">
              Cập nhật lúc: {formatEventDateTime(detail.status_changed_at)}
            </div>
          ) : null}
        </Alert>
      ) : null}

      <div className="grid-2">
        <Card>
          <h2 className="section-title">Trạng thái xác minh tài khoản</h2>
          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
              <span className="text-muted">Trạng thái:</span>
              <Badge tone={verified ? 'ink' : 'neutral'}>
                {verified ? (
                  <ShieldCheck size={13} aria-hidden="true" />
                ) : (
                  <ShieldAlert size={13} aria-hidden="true" />
                )}
                <span>{verified ? 'Đã xác minh' : 'Chưa xác minh'}</span>
              </Badge>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
              <span className="text-muted">Phương thức:</span>
              <span className="font-medium">
                {formatVerificationMethodLabel(verificationMethod, verified)}
              </span>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
              <span className="text-muted">Thời điểm xác minh:</span>
              <span className="tabular-nums font-medium">
                {verifiedAt ? formatEventDateTime(verifiedAt) : '—'}
              </span>
            </div>

            <hr className="divider" style={{ margin: '8px 0' }} />
            <div className="text-xs font-semibold text-subtle" style={{ textTransform: 'uppercase' }}>
              Nhật ký xác minh tài khoản
            </div>
            <AuditDetails
              audit={detail.verification_audit}
              emptyFallback={
                verified
                  ? 'Không rõ (dữ liệu trước revision)'
                  : 'Tài khoản chưa được xác minh.'
              }
            />

            {canVerifyManually ? (
              <div className="mt-2">
                <Button
                  variant="primary"
                  size="sm"
                  onClick={(e) => openVerifyModal(e.currentTarget)}
                >
                  <ShieldCheck size={15} aria-hidden="true" />
                  <span>Xác minh tài khoản</span>
                </Button>
              </div>
            ) : null}
          </div>
        </Card>

        <Card>
          <h2 className="section-title">Chứng nhận sở hữu hộp thư (Email Ownership)</h2>
          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
              <span className="text-muted">Trạng thái:</span>
              <Badge tone={ownershipProven ? 'ink' : 'outline'}>
                {ownershipProven ? (
                  <MailCheck size={13} aria-hidden="true" />
                ) : (
                  <MailQuestion size={13} aria-hidden="true" />
                )}
                <span>{ownershipProven ? 'Đã chứng minh' : 'Chưa chứng minh'}</span>
              </Badge>
            </div>
            <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
              <span className="text-muted">Thời điểm chứng minh:</span>
              <span className="tabular-nums font-medium">
                {detail.email_ownership?.verified_at
                  ? formatEventDateTime(detail.email_ownership.verified_at)
                  : '—'}
              </span>
            </div>

            <Alert tone="info">
              <div>
                Xác minh tài khoản thủ công chỉ cho phép đăng nhập và{' '}
                <strong>không chứng minh quyền sở hữu hộp thư</strong>.{' '}
                {policySettings ? (
                  <>
                    Theo cấu hình hiện tại:{' '}
                    {policySettings.require_email_ownership_for_password_reset
                      ? 'đặt lại mật khẩu qua email đang yêu cầu chứng minh hộp thư nên xác minh thủ công không mở khóa tính năng này; '
                      : 'đặt lại mật khẩu qua email đang tắt yêu cầu chứng minh hộp thư nên tài khoản đã xác minh thủ công vẫn có thể đặt lại mật khẩu qua email; '}
                    {policySettings.require_email_ownership_for_event_emails
                      ? 'email thông báo sự kiện đang yêu cầu chứng minh hộp thư.'
                      : 'email thông báo sự kiện đang tắt yêu cầu chứng minh hộp thư.'}{' '}
                    Điều chỉnh tại{' '}
                    <Link
                      to="/admin/settings"
                      style={{ textDecoration: 'underline', fontWeight: 500 }}
                    >
                      Cài đặt hệ thống
                    </Link>
                    .
                  </>
                ) : policyError ? (
                  <>
                    Không tải được chính sách toàn cục hiện tại ({policyError}); việc mở khóa đặt
                    lại mật khẩu qua email và nhận email thông báo sự kiện phụ thuộc vào cấu hình
                    tại{' '}
                    <Link
                      to="/admin/settings"
                      style={{ textDecoration: 'underline', fontWeight: 500 }}
                    >
                      Cài đặt hệ thống
                    </Link>
                    .
                  </>
                ) : (
                  <>
                    Việc mở khóa đặt lại mật khẩu qua email và nhận email thông báo sự kiện phụ
                    thuộc vào cấu hình toàn cục tại{' '}
                    <Link
                      to="/admin/settings"
                      style={{ textDecoration: 'underline', fontWeight: 500 }}
                    >
                      Cài đặt hệ thống
                    </Link>
                    .
                  </>
                )}
              </div>
            </Alert>

            <hr className="divider" style={{ margin: '8px 0' }} />
            <div className="text-xs font-semibold text-subtle" style={{ textTransform: 'uppercase' }}>
              Nhật ký sở hữu hộp thư
            </div>
            <AuditDetails
              audit={detail.ownership_audit}
              emptyFallback="Chưa có bằng chứng sở hữu hộp thư được ghi nhận."
            />
          </div>
        </Card>
      </div>

      <div className="grid-2">
        <Card>
          <h2 className="section-title">Quản trị vai trò &amp; trạng thái tài khoản</h2>
          <div className="flex flex-col gap-4">
            <div className="field">
              <label className="field-label" htmlFor="detail-user-role">
                Vai trò toàn cục
              </label>
              <select
                id="detail-user-role"
                aria-label={`Vai trò của ${detail.name}`}
                className="select"
                value={detail.role}
                disabled={isSelf || roleBusy}
                title={
                  isSelf ? 'Không thể tự đổi vai trò của chính mình' : 'Đổi vai trò người dùng'
                }
                onChange={(e) => void handleRoleChange(e.target.value as UserRole)}
              >
                <option value="user">Thành viên (user)</option>
                <option value="admin">Quản trị viên (admin)</option>
              </select>
              {isSelf ? (
                <span className="field-hint">Bạn không thể tự thay đổi vai trò của chính mình.</span>
              ) : null}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {canChangeStatus ? (
                detail.status === 'active' ? (
                  <Button
                    variant="destructive-outline"
                    size="sm"
                    disabled={statusBusy}
                    onClick={() => {
                      setSuspendReason('');
                      setSuspendReasonError(null);
                      setSuspendOpen(true);
                    }}
                  >
                    Khóa tài khoản
                  </Button>
                ) : (
                  <Button
                    variant="primary"
                    size="sm"
                    loading={statusBusy}
                    disabled={statusBusy}
                    onClick={() => void handleReactivate()}
                  >
                    Mở khóa tài khoản
                  </Button>
                )
              ) : (
                <span className="text-xs text-subtle">
                  {isSelf
                    ? 'Không thể tự khóa tài khoản của chính mình.'
                    : 'Không thể khóa hoặc mở khóa tài khoản Admin khác qua giao diện.'}
                </span>
              )}
            </div>
          </div>
        </Card>

        <Card>
          <h2 className="section-title">Hoạt động tham gia sự kiện</h2>
          <div className="grid-3">
            <div className="stat-card" style={{ padding: '14px 16px' }}>
              <div className="stat-label">Đăng ký tham dự</div>
              <div className="stat-value">{detail.registration_count}</div>
            </div>
            <div className="stat-card" style={{ padding: '14px 16px' }}>
              <div className="stat-label">Đơn chờ duyệt</div>
              <div className="stat-value">{detail.pending_application_count ?? 0}</div>
            </div>
            <div className="stat-card" style={{ padding: '14px 16px' }}>
              <div className="stat-label">Đề xuất diễn giả</div>
              <div className="stat-value">{detail.speaker_submission_count ?? 0}</div>
            </div>
          </div>
        </Card>
      </div>

      <VerifyAccountModal
        open={verifyOpen}
        target={detail}
        reason={verifyReason}
        reasonError={verifyReasonError}
        submitError={verifySubmitError}
        submitting={verifyBusy}
        onReasonChange={(value) => {
          setVerifyReason(value);
          if (verifyReasonError) setVerifyReasonError(null);
        }}
        onClose={closeVerifyModal}
        onConfirm={() => void handleConfirmVerify()}
      />

      <Modal
        open={suspendOpen}
        title={`Tạm khóa tài khoản: ${detail.name}`}
        onClose={() => !statusBusy && setSuspendOpen(false)}
        footer={
          <>
            <Button
              variant="secondary"
              disabled={statusBusy}
              onClick={() => setSuspendOpen(false)}
            >
              Hủy
            </Button>
            <Button
              variant="destructive"
              loading={statusBusy}
              disabled={statusBusy}
              onClick={() => void handleSuspend()}
            >
              Xác nhận khóa
            </Button>
          </>
        }
      >
        <TextareaField
          id="detail-suspend-reason"
          label="Lý do tạm khóa tài khoản"
          required
          placeholder="Nhập lý do khóa tài khoản..."
          value={suspendReason}
          error={suspendReasonError ?? undefined}
          onChange={(e) => {
            setSuspendReason(e.target.value);
            if (suspendReasonError) setSuspendReasonError(null);
          }}
        />
      </Modal>
    </div>
  );
}
