import { useI18n } from '../../i18n/I18nContext';
import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';
import type { RegistrationView } from '../../types/api';

export function CancelRegistrationModal({
  target,
  cancelling,
  onClose,
  onConfirm,
}: {
  target: RegistrationView | null;
  cancelling: boolean;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const { t } = useI18n();

  return (
    <Modal
      open={Boolean(target)}
      title={
        target?.status === 'waitlisted'
          ? t('me.participations.cancelModal.waitlistTitle')
          : target?.status === 'pending'
            ? t('me.participations.cancelModal.pendingTitle')
            : t('me.participations.cancelModal.registeredTitle')
      }
      onClose={() => !cancelling && onClose()}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={cancelling}>
            {target?.status === 'waitlisted'
              ? t('me.participations.cancelModal.waitlistKeep')
              : target?.status === 'pending'
                ? t('me.participations.cancelModal.pendingKeep')
                : t('me.participations.cancelModal.registeredKeep')}
          </Button>
          <Button
            variant="destructive"
            loading={cancelling}
            onClick={onConfirm}
          >
            {target?.status === 'waitlisted'
              ? t('me.participations.cancelModal.waitlistConfirm')
              : target?.status === 'pending'
                ? t('me.participations.cancelModal.pendingConfirm')
                : t('me.participations.cancelModal.registeredConfirm')}
          </Button>
        </>
      }
    >
      <p className="text-muted m-0">
        {target?.status === 'waitlisted'
          ? t('me.participations.cancelModal.waitlistBodyPrefix')
          : target?.status === 'pending'
            ? t('me.participations.cancelModal.pendingBodyPrefix')
            : t('me.participations.cancelModal.registeredBodyPrefix')}
        <strong>{target?.event.title}</strong>?
      </p>
    </Modal>
  );
}
