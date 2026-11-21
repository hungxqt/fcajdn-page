import { Button } from "../ui/Button";
import { NativeSelect } from "../ui/NativeSelect";
import { Card } from "../ui/Card";
import { TextareaField } from "../ui/FormFields";
import { Modal } from "../ui/Modal";
import type { AdminUserDetailView, UserRole } from "../../types/api";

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
        <h2 className="ui-m-0 ui-mb-4 text-lg font-semibold leading-heading text-text-strong">
          Quản trị vai trò &amp; trạng thái tài khoản
        </h2>
        <div className="ui-flex-col ui-gap-4">
          <div className="ui-flex-col ui-gap-2">
            <label
              className="text-sm font-medium text-text-default"
              htmlFor="detail-user-role"
            >
              Vai trò toàn cục
            </label>
            <NativeSelect
              id="detail-user-role"
              aria-label={`Vai trò của ${detail.name}`}
              value={detail.role}
              disabled={isSelf || isDeactivated || roleBusy}
              title={
                isSelf
                  ? "Không thể tự đổi vai trò của chính mình"
                  : isDeactivated
                    ? "Không thể đổi vai trò của tài khoản đã đóng"
                    : "Đổi vai trò người dùng"
              }
              onChange={(e) => onRoleChange(e.target.value as UserRole)}
            >
              <option value="user">Thành viên (user)</option>
              <option value="admin">Quản trị viên (admin)</option>
            </NativeSelect>
            {isSelf ? (
              <span className="text-xs text-text-muted">
                Bạn không thể tự thay đổi vai trò của chính mình.
              </span>
            ) : isDeactivated ? (
              <span className="text-xs text-text-muted">
                Không thể thay đổi vai trò của tài khoản đã tự đóng.
              </span>
            ) : null}
          </div>

          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            {canChangeStatus ? (
              detail.status === "active" ? (
                <Button
                  variant="destructive-outline"
                  size="lg"
                  disabled={statusBusy}
                  onClick={onOpenSuspend}
                >
                  Khóa tài khoản
                </Button>
              ) : (
                <Button
                  variant="primary"
                  size="lg"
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
                  ? "Không thể tự khóa tài khoản của chính mình."
                  : isDeactivated
                    ? "Tài khoản đã được chủ sở hữu tự đóng vĩnh viễn và không thể kích hoạt lại."
                    : "Không thể khóa hoặc mở khóa tài khoản Admin khác qua giao diện."}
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
