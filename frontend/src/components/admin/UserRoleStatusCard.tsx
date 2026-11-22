import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { useI18n } from '../../i18n/I18nContext';
import type { AdminUserDetailView, UserRole } from '../../types/api';

export function UserRoleStatusCard({
  detail,
  isSelf,
  isDeactivated,
  canChangeStatus,
  roleBusy,
  statusBusy,
  suspendOpen,
  suspendReason,
  suspendReasonError,
  onRoleChange,
  onOpenSuspend,
  onCloseSuspend,
  onSuspendReasonChange,
  onConfirmSuspend,
  onReactivate,
}: {
  detail: AdminUserDetailView;
  isSelf: boolean;
  isDeactivated: boolean;
  canChangeStatus: boolean;
  roleBusy: boolean;
  statusBusy: boolean;
  suspendOpen: boolean;
  suspendReason: string;
  suspendReasonError: string | null;
  onRoleChange: (nextRole: UserRole) => void;
  onOpenSuspend: () => void;
  onCloseSuspend: () => void;
  onSuspendReasonChange: (value: string) => void;
  onConfirmSuspend: () => void;
  onReactivate: () => void;
}) {
  const { t } = useI18n();
  return (
    <>
      <Card>
        <h2 className="section-title">{t('admin.users.roleStatusCard.cardTitle')}</h2>
        <div className="flex flex-col gap-4">
          <div className="field">
            <label className="field-label" htmlFor="detail-user-role">
              {t('admin.users.roleStatusCard.globalRoleLabel')}
            </label>
            <select
              id="detail-user-role"
              aria-label={t('admin.users.roleStatusCard.roleSelectAria', { name: detail.name })}
              className="select"
              value={detail.role}
              disabled={isSelf || isDeactivated || roleBusy}
              title={
                isSelf
                  ? t('admin.users.roleStatusCard.titleSelf')
                  : isDeactivated
                    ? t('admin.users.roleStatusCard.titleDeactivated')
                    : t('admin.users.roleStatusCard.titleDefault')
              }
              onChange={(e) => onRoleChange(e.target.value as UserRole)}
            >
              <option value="user">{t('admin.users.roleStatusCard.optUser')}</option>
              <option value="admin">{t('admin.users.roleStatusCard.optAdmin')}</option>
            </select>
            {isSelf ? (
              <span className="field-hint">{t('admin.users.roleStatusCard.hintSelfRole')}</span>
            ) : isDeactivated ? (
              <span className="field-hint">
                {t('admin.users.roleStatusCard.hintDeactivatedRole')}
              </span>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {canChangeStatus ? (
              detail.status === 'active' ? (
                <Button
                  variant="destructive-outline"
                  size="sm"
                  disabled={statusBusy}
                  onClick={onOpenSuspend}
                >
                  {t('admin.users.roleStatusCard.lockBtn')}
                </Button>
              ) : (
                <Button
                  variant="primary"
                  size="sm"
                  loading={statusBusy}
                  disabled={statusBusy}
                  onClick={onReactivate}
                >
                  {t('admin.users.roleStatusCard.unlockBtn')}
                </Button>
              )
            ) : (
              <span className="text-xs text-subtle">
                {isSelf
                  ? t('admin.users.roleStatusCard.noteSelfStatus')
                  : isDeactivated
                    ? t('admin.users.roleStatusCard.noteDeactivatedStatus')
                    : t('admin.users.roleStatusCard.noteOtherAdmin')}
              </span>
            )}
          </div>
        </div>
      </Card>

      <Modal
        open={suspendOpen}
        title={t('admin.users.roleStatusCard.suspendModalTitleName', { name: detail.name })}
        onClose={() => !statusBusy && onCloseSuspend()}
        footer={
          <>
            <Button
              variant="secondary"
              disabled={statusBusy}
              onClick={onCloseSuspend}
            >
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              loading={statusBusy}
              disabled={statusBusy}
              onClick={onConfirmSuspend}
            >
              {t('admin.users.roleStatusCard.confirmSuspendShort')}
            </Button>
          </>
        }
      >
        <TextareaField
          id="detail-suspend-reason"
          label={t('admin.users.roleStatusCard.suspendReasonRequiredLabel')}
          required
          placeholder={t('admin.users.roleStatusCard.suspendReasonPlaceholderShort')}
          value={suspendReason}
          error={suspendReasonError ?? undefined}
          onChange={(e) => onSuspendReasonChange(e.target.value)}
        />
      </Modal>
    </>
  );
}
