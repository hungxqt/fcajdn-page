import { useEffect, useRef } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { useI18n } from '../../i18n/I18nContext';
import { getVerifyAccountNotice, VERIFY_REASON_MAX } from '../../lib/accountVerification';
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
  const { t } = useI18n();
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
            {t('admin.users.verifyModal.title')}
          </h2>
          <button
            type="button"
            className="btn btn-secondary btn-sm"
            aria-label={t('admin.users.verifyModal.closeAria')}
            disabled={submitting}
            onClick={onClose}
          >
            {t('common.close')}
          </button>
        </div>

        <div id="verify-account-modal-desc" className="mt-4 flex flex-col gap-3">
          <div className="card card-compact shadow-none">
            <div className="text-sm font-semibold">{target.name}</div>
            <div className="text-xs text-muted">{target.email}</div>
          </div>

          <Alert tone="warning" title={t('admin.users.verifyModal.scopeTitle')}>
            {getVerifyAccountNotice()}
          </Alert>

          {target.status === 'deactivated' ? (
            <Alert tone="info" title={t('admin.users.verifyModal.deactivatedTitle')}>
              {t('admin.users.verifyModal.deactivatedBody')}
            </Alert>
          ) : target.status === 'suspended' ? (
            <Alert tone="destructive" title={t('admin.users.verifyModal.suspendedTitle')}>
              {t('admin.users.verifyModal.suspendedBody')}
              {target.status_reason
                ? `${t('admin.users.verifyModal.suspendedReasonPrefix')}${target.status_reason}`
                : ''}
            </Alert>
          ) : null}

          {submitError ? <Alert tone="destructive">{submitError}</Alert> : null}

          <TextareaField
            id="verify-account-reason"
            label={t('admin.users.verifyModal.reasonLabelOpt')}
            rows={3}
            placeholder={t('admin.users.verifyModal.reasonPlaceholderOpt')}
            value={reason}
            disabled={submitting}
            error={reasonError ?? undefined}
            hint={t('admin.users.verifyModal.reasonHintOpt', {
              count: trimmedLength,
              max: VERIFY_REASON_MAX,
            })}
            onChange={(e) => onReasonChange(e.target.value)}
          />
        </div>

        <div className="mt-6 flex items-center justify-end gap-2 flex-wrap">
          <Button variant="secondary" disabled={submitting} onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" loading={submitting} disabled={submitting} onClick={onConfirm}>
            {t('admin.users.verifyModal.submitBtn')}
          </Button>
        </div>
      </div>
    </div>
  );
}
