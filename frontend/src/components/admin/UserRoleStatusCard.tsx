import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { TextareaField } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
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
  return (
    <>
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
              disabled={isSelf || isDeactivated || roleBusy}
              title={
                isSelf
                  ? 'Không thể tự đổi vai trò của chính mình'
                  : isDeactivated
                    ? 'Không thể đổi vai trò của tài khoản đã đóng'
                    : 'Đổi vai trò người dùng'
              }
              onChange={(e) => onRoleChange(e.target.value as UserRole)}
            >
              <option value="user">Thành viên (user)</option>
              <option value="admin">Quản trị viên (admin)</option>
            </select>
            {isSelf ? (
              <span className="field-hint">Bạn không thể tự thay đổi vai trò của chính mình.</span>
            ) : isDeactivated ? (
              <span className="field-hint">
                Không thể thay đổi vai trò của tài khoản đã tự đóng.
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
                  Khóa tài khoản
                </Button>
              ) : (
                <Button
                  variant="primary"
                  size="sm"
                  loading={statusBusy}
                  disabled={statusBusy}
                  onClick={onReactivate}
                >
                  Mở khóa tài khoản
                </Button>
              )
            ) : (
              <span className="text-xs text-subtle">
                {isSelf
                  ? 'Không thể tự khóa tài khoản của chính mình.'
                  : isDeactivated
                    ? 'Tài khoản đã được chủ sở hữu tự đóng vĩnh viễn và không thể kích hoạt lại.'
                    : 'Không thể khóa hoặc mở khóa tài khoản Admin khác qua giao diện.'}
              </span>
            )}
          </div>
        </div>
      </Card>

      <Modal
        open={suspendOpen}
        title={`Tạm khóa tài khoản: ${detail.name}`}
        onClose={() => !statusBusy && onCloseSuspend()}
        footer={
          <>
            <Button
              variant="secondary"
              disabled={statusBusy}
              onClick={onCloseSuspend}
            >
              Hủy
            </Button>
            <Button
              variant="destructive"
              loading={statusBusy}
              disabled={statusBusy}
              onClick={onConfirmSuspend}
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
          onChange={(e) => onSuspendReasonChange(e.target.value)}
        />
      </Modal>
    </>
  );
}
