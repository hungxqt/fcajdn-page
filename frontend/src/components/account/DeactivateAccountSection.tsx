import { useState, type FormEvent } from 'react';
import { useNavigate } from 'react-router-dom';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { ApiError, deactivateMyAccount } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextInput, TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';

export function DeactivateAccountSection() {
  const { user, logout } = useAuth();
  const { t } = useI18n();
  const navigate = useNavigate();

  const [modalOpen, setModalOpen] = useState(false);
  const [currentPassword, setCurrentPassword] = useState('');
  const [reason, setReason] = useState('');
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<Record<string, string>>({});

  if (!user) return null;

  const openModal = () => {
    setErrorMsg(null);
    setFieldErrors({});
    setCurrentPassword('');
    setReason('');
    setModalOpen(true);
  };

  const closeModal = () => {
    if (submitting) return;
    setModalOpen(false);
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);

    const errs: Record<string, string> = {};
    if (!currentPassword) {
      errs.current_password = t('me.account.deactivate.currentPasswordRequired');
    }
    if (reason.trim().length > 500) {
      errs.reason = t('me.account.deactivate.reasonMaxError');
    }
    setFieldErrors(errs);
    if (Object.keys(errs).length > 0) return;

    setSubmitting(true);
    try {
      await deactivateMyAccount(currentPassword, reason);
      logout();
      navigate('/login', {
        replace: true,
        state: { accountDeactivated: true },
      });
    } catch (err) {
      const mappedFields = extractFieldErrors(err);
      if (
        err instanceof ApiError &&
        (err.code === 'invalid_current_password' || err.code === 'invalid_credentials') &&
        !mappedFields.current_password
      ) {
        mappedFields.current_password = getFriendlyErrorMessage(err);
      }
      setFieldErrors(mappedFields);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <>
      <Card id="deactivate-account" className="danger-zone-card">
        <div className="flex items-start justify-between gap-4 flex-wrap">
          <div className="summary-copy-block">
            <h2 className="section-title mb-0">{t('me.account.deactivate.title')}</h2>
            <p className="text-sm text-muted mt-2 mb-0">
              {t('me.account.deactivate.intro')}
            </p>
            <ul className="text-sm text-muted mt-2 mb-0 bullet-list">
              <li>{t('me.account.deactivate.bulletSessions')}</li>
              <li>{t('me.account.deactivate.bulletParticipations')}</li>
              <li>{t('me.account.deactivate.bulletLastAdmin')}</li>
            </ul>
          </div>
          <Button type="button" variant="destructive-outline" onClick={openModal}>
            {t('me.account.deactivate.openModalBtn')}
          </Button>
        </div>
      </Card>

      <Modal open={modalOpen} title={t('me.account.deactivate.modalTitle')} onClose={closeModal}>
        <form className="form-stack" onSubmit={handleSubmit} noValidate>
          <Alert tone="destructive">
            {t('me.account.deactivate.modalWarningPrefix')}{' '}
            <strong>{user.email}</strong> {t('me.account.deactivate.modalWarningSuffix')}
          </Alert>

          {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}

          <TextInput
            id="deactivate-current-password"
            type="password"
            autoComplete="current-password"
            label={t('me.account.deactivate.currentPasswordLabel')}
            required
            value={currentPassword}
            onChange={(e) => setCurrentPassword(e.target.value)}
            error={fieldErrors.current_password}
          />

          <TextareaField
            id="deactivate-reason"
            label={t('me.account.deactivate.reasonLabel')}
            maxLength={500}
            rows={3}
            placeholder={t('me.account.deactivate.reasonPlaceholder')}
            value={reason}
            onChange={(e) => setReason(e.target.value)}
            error={fieldErrors.reason}
          />

          <div className="flex items-center justify-end gap-2 flex-wrap mt-2">
            <Button
              type="button"
              variant="secondary"
              autoFocus
              disabled={submitting}
              onClick={closeModal}
            >
              {t('me.account.deactivate.keepBtn')}
            </Button>
            <Button type="submit" variant="destructive" loading={submitting}>
              {t('me.account.deactivate.confirmBtn')}
            </Button>
          </div>
        </form>
      </Modal>
    </>
  );
}
