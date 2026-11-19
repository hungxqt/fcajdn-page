import { useEffect, useRef } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { VERIFY_ACCOUNT_NOTICE, VERIFY_REASON_MAX } from '../../lib/accountVerification';
import { countChars } from '../../lib/validation';
import type { AdminUserView } from '../../types/api';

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
          <h2 id="verify-account-modal-title" className="section-title m-0">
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
          <div className="card card-compact shadow-none">
            <div className="text-sm font-semibold">{target.name}</div>
            <div className="text-xs text-muted">{target.email}</div>
          </div>

          <Alert tone="warning" title="Lưu ý phạm vi xác minh">
            {VERIFY_ACCOUNT_NOTICE}
          </Alert>

          {target.status === 'deactivated' ? (
            <Alert tone="info" title="Tài khoản đã tự đóng vĩnh viễn">
              Tài khoản này đã bị chủ sở hữu tự đóng vĩnh viễn và không thể xác minh hoặc kích hoạt lại.
            </Alert>
          ) : target.status === 'suspended' ? (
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
