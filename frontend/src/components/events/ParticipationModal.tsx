import { Mic, Ticket } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Modal } from '../ui/Modal';

export function ParticipationModal({
  open,
  eventTitle,
  canAttend,
  canSpeak,
  registering,
  onClose,
  onRegisterAttendee,
  onGoApplySpeaker,
}: {
  open: boolean;
  eventTitle: string;
  canAttend: boolean;
  canSpeak: boolean;
  registering: boolean;
  onClose: () => void;
  onRegisterAttendee: () => void;
  onGoApplySpeaker: () => void;
}) {
  const { t } = useI18n();
  return (
    <Modal
      open={open}
      title={t('pub.modals.roleTitle')}
      onClose={() => !registering && onClose()}
      footer={
        <Button variant="secondary" onClick={onClose} disabled={registering}>
          {t('common.close')}
        </Button>
      }
    >
      <p className="text-muted m-0 mb-3">
        {t('pub.modals.roleIntroPrefix')} <strong>{eventTitle}</strong>{' '}
        {t('pub.modals.roleIntroSuffix')}
      </p>

      <Alert tone="info" className="mb-4">
        {t('pub.modals.roleTip')}
      </Alert>

      <div className="flex flex-col gap-3">
        {canAttend ? (
          <div className="card card-compact flex items-center justify-between gap-3 flex-wrap">
            <div>
              <div className="font-semibold flex items-center gap-2">
                <Ticket size={16} aria-hidden="true" />
                {t('pub.modals.attendeeTitle')}
              </div>
              <div className="text-xs text-subtle mt-1">
                {t('pub.modals.attendeeDesc')}
              </div>
            </div>
            <Button onClick={onRegisterAttendee} loading={registering}>
              {t('pub.modals.attendeeCta')}
            </Button>
          </div>
        ) : null}

        {canSpeak ? (
          <div className="card card-compact flex items-center justify-between gap-3 flex-wrap">
            <div>
              <div className="font-semibold flex items-center gap-2">
                <Mic size={16} aria-hidden="true" />
                {t('pub.modals.speakerTitle')}
              </div>
              <div className="text-xs text-subtle mt-1">
                {t('pub.modals.speakerDesc')}
              </div>
            </div>
            <Button variant="outline" onClick={onGoApplySpeaker} disabled={registering}>
              {t('pub.modals.speakerCta')}
            </Button>
          </div>
        ) : null}
      </div>
    </Modal>
  );
}
