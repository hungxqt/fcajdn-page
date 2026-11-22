import { useState, type FormEvent } from 'react';
import { useI18n } from '../../i18n/I18nContext';
import { getWaitlistNotice } from '../../lib/format';
import {
  countChars,
  REGISTRATION_REASON_MAX,
  REGISTRATION_REASON_MIN,
  validateRegistrationReason,
} from '../../lib/validation';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';

export function RegistrationApplicationModal({
  open,
  eventTitle,
  isReapply = false,
  mode = 'apply',
  notice = null,
  submitting,
  formError,
  fieldErrors,
  onClose,
  onSubmit,
}: {
  open: boolean;
  eventTitle: string;
  isReapply?: boolean;
  /** v1.7: `waitlist` submits to API-65 instead of API-17; the typed reason is kept. */
  mode?: 'apply' | 'waitlist';
  notice?: string | null;
  submitting: boolean;
  formError: string | null;
  fieldErrors: Record<string, string>;
  onClose: () => void;
  onSubmit: (reason: string) => Promise<void> | void;
}) {
  const { locale, t } = useI18n();
  const [reason, setReason] = useState('');
  const [localError, setLocalError] = useState<string | null>(null);

  if (!open) return null;

  const trimmedLength = countChars(reason.trim());
  const reasonError = localError ?? fieldErrors.reason;

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const err = validateRegistrationReason(reason);
    if (err) {
      setLocalError(err);
      return;
    }
    setLocalError(null);
    await onSubmit(reason.trim());
  };

  return (
    <Modal
      open={open}
      title={
        mode === 'waitlist'
          ? t('pub.modals.appWaitlistTitle')
          : isReapply
            ? t('pub.modals.appReapplyTitle')
            : t('pub.modals.appNewTitle')
      }
      onClose={() => !submitting && onClose()}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={submitting}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" form="registration-apply-form" loading={submitting}>
            {mode === 'waitlist'
              ? t('pub.modals.appWaitlistSubmit')
              : isReapply
                ? t('pub.modals.appReapplySubmit')
                : t('pub.modals.appNewSubmit')}
          </Button>
        </>
      }
    >
      <form id="registration-apply-form" className="form-stack" onSubmit={handleSubmit} noValidate>
        <p className="text-muted m-0">
          {t('pub.modals.eventPrefix')} <strong>{eventTitle}</strong>
        </p>

        {notice ? (
          <div role="status" aria-live="polite">
            <Alert tone="warning">{notice}</Alert>
          </div>
        ) : null}

        {mode === 'waitlist' ? (
          <Alert tone="info">
            {t('pub.modals.waitlistAlertPrefix')} {getWaitlistNotice(locale)}
          </Alert>
        ) : (
          <Alert tone="info">
            {t('pub.modals.applyNoticeMain')}
            {isReapply ? t('pub.modals.applyNoticeReapply') : ''}
          </Alert>
        )}

        {formError ? <Alert tone="destructive">{formError}</Alert> : null}

        <TextareaField
          id="registration-reason"
          label={t('pub.modals.reasonLabel')}
          required
          rows={4}
          placeholder={t('pub.modals.reasonPlaceholder')}
          value={reason}
          onChange={(e) => {
            setReason(e.target.value);
            if (localError) setLocalError(null);
          }}
          error={reasonError}
          hint={t('pub.modals.reasonHint', {
            length: trimmedLength,
            max: REGISTRATION_REASON_MAX,
            min: REGISTRATION_REASON_MIN,
          })}
        />
      </form>
    </Modal>
  );
}
