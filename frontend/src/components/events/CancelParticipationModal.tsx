import { useI18n } from '../../i18n/I18nContext';
import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';

interface CancelParticipationModalProps {
  open: boolean;
  eventTitle: string;
  busy: boolean;
  mode: 'waitlisted' | 'pending' | 'registered';
  onClose: () => void;
  onConfirm: () => void;
}

/** Confirmation modal for leaving the waitlist, withdrawing a pending application, or cancelling a ticket. */
export function CancelParticipationModal({
  open,
  eventTitle,
  busy,
  mode,
  onClose,
  onConfirm,
}: CancelParticipationModalProps) {
  const { t } = useI18n();
  const isWaitlisted = mode === 'waitlisted';
  const isPending = mode === 'pending';

  return (
    <Modal
      open={open}
      title={
        isWaitlisted
          ? t('pub.modals.cancelWaitlistTitle')
          : isPending
            ? t('pub.modals.cancelPendingTitle')
            : t('pub.modals.cancelRegTitle')
      }
      onClose={() => {
        if (!busy) onClose();
      }}
      footer={
        <>
          <Button variant="secondary" onClick={onClose} disabled={busy}>
            {isWaitlisted
              ? t('pub.modals.stayWaitlistBtn')
              : isPending
                ? t('pub.modals.keepPendingBtn')
                : t('pub.modals.keepTicketBtn')}
          </Button>
          <Button variant="destructive" loading={busy} onClick={onConfirm}>
            {isWaitlisted
              ? t('pub.modals.confirmLeaveWaitlistBtn')
              : isPending
                ? t('pub.modals.confirmWithdrawBtn')
                : t('pub.modals.confirmCancelRegBtn')}
          </Button>
        </>
      }
    >
      <p className="text-muted m-0">
        {isWaitlisted ? (
          <>
            {t('pub.modals.leaveWaitlistBodyPrefix')} <strong>{eventTitle}</strong>
            {t('pub.modals.leaveWaitlistBodySuffix')}
          </>
        ) : isPending ? (
          <>
            {t('pub.modals.withdrawBodyPrefix')} <strong>{eventTitle}</strong>
            {t('pub.modals.withdrawBodySuffix')}
          </>
        ) : (
          <>
            {t('pub.modals.cancelRegBodyPrefix')} <strong>{eventTitle}</strong>
            {t('pub.modals.cancelRegBodySuffix')}
          </>
        )}
      </p>
    </Modal>
  );
}
