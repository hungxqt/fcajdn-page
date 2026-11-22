import { Button } from '../ui/Button';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { useI18n } from '../../i18n/I18nContext';
import type { EventView } from '../../types/api';

export function AdminEventLifecycleModals({
  event,
  busyAction,
  publishOpen,
  cancelOpen,
  cancelReason,
  deleteOpen,
  onClosePublish,
  onConfirmPublish,
  onCloseCancel,
  onCancelReasonChange,
  onConfirmCancel,
  onCloseDelete,
  onConfirmDelete,
}: {
  event: EventView;
  busyAction: boolean;
  publishOpen: boolean;
  cancelOpen: boolean;
  cancelReason: string;
  deleteOpen: boolean;
  onClosePublish: () => void;
  onConfirmPublish: () => void;
  onCloseCancel: () => void;
  onCancelReasonChange: (val: string) => void;
  onConfirmCancel: () => void;
  onCloseDelete: () => void;
  onConfirmDelete: () => void;
}) {
  const { t } = useI18n();
  return (
    <>
      <Modal
        open={publishOpen}
        title={t('admin.events.lifecycle.publishTitle')}
        onClose={() => !busyAction && onClosePublish()}
        footer={
          <>
            <Button variant="secondary" onClick={onClosePublish} disabled={busyAction}>
              {t('common.cancel')}
            </Button>
            <Button loading={busyAction} onClick={onConfirmPublish}>
              {t('admin.events.lifecycle.publishConfirm')}
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          {t('admin.events.lifecycle.publishBodyBefore')}
          <strong>{event.title}</strong>
          {t('admin.events.lifecycle.publishBodyAfter')}
        </p>
      </Modal>

      <Modal
        open={cancelOpen}
        title={t('admin.events.lifecycle.cancelTitle')}
        onClose={() => !busyAction && onCloseCancel()}
        footer={
          <>
            <Button variant="secondary" onClick={onCloseCancel} disabled={busyAction}>
              {t('admin.events.lifecycle.cancelBack')}
            </Button>
            <Button variant="destructive" loading={busyAction} onClick={onConfirmCancel}>
              {t('admin.events.lifecycle.cancelConfirm')}
            </Button>
          </>
        }
      >
        <TextareaField
          id="cancel-event-reason"
          label={t('admin.events.lifecycle.cancelReasonLabel')}
          required
          placeholder={t('admin.events.lifecycle.cancelReasonPlaceholder')}
          value={cancelReason}
          onChange={(e) => onCancelReasonChange(e.target.value)}
        />
      </Modal>

      <Modal
        open={deleteOpen}
        title={t('admin.events.lifecycle.deleteTitle')}
        onClose={() => !busyAction && onCloseDelete()}
        footer={
          <>
            <Button variant="secondary" onClick={onCloseDelete} disabled={busyAction}>
              {t('admin.events.lifecycle.deleteKeep')}
            </Button>
            <Button variant="destructive" loading={busyAction} onClick={onConfirmDelete}>
              {t('admin.events.lifecycle.deleteConfirm')}
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          {t('admin.events.lifecycle.deleteBodyBefore')}
          <strong>{event.title}</strong>
          {t('admin.events.lifecycle.deleteBodyAfter')}
        </p>
      </Modal>
    </>
  );
}
