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
          Role &amp; account status
        </h2>
        <div className="ui-flex-col ui-gap-4">
          <div className="ui-flex-col ui-gap-2">
            <label
              className="text-sm font-medium text-text-default"
              htmlFor="detail-user-role"
            >
              Global role
            </label>
            <NativeSelect
              id="detail-user-role"
              aria-label={`Role for ${detail.name}`}
              value={detail.role}
              disabled={isSelf || isDeactivated || roleBusy}
              title={
                isSelf
                  ? "You cannot change your own role"
                  : isDeactivated
                    ? "You cannot change the role of a deactivated account"
                    : "Change user role"
              }
              onChange={(e) => onRoleChange(e.target.value as UserRole)}
            >
              <option value="user">User</option>
              <option value="admin">Admin</option>
            </NativeSelect>
            {isSelf ? (
              <span className="text-xs text-text-muted">
                You cannot change your own role.
              </span>
            ) : isDeactivated ? (
              <span className="text-xs text-text-muted">
                The role of a self-deactivated account cannot be changed.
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
                  Suspend account
                </Button>
              ) : (
                <Button
                  variant="primary"
                  size="lg"
                  loading={statusBusy}
                  disabled={statusBusy}
                  onClick={onReactivate}
                >
                  Reactivate account
                </Button>
              )
            ) : (
              <span className="text-xs text-subtle">
                {isSelf
                  ? "You cannot suspend your own account."
                  : isDeactivated
                    ? "The account was permanently deactivated by its owner and cannot be reactivated."
                    : "Another admin account cannot be suspended or reactivated from this interface."}
              </span>
            )}
          </div>
        </div>
      </Card>

      <Modal
        open={suspendOpen}
        title={`Suspend account: ${detail.name}`}
        onClose={() => !statusBusy && onCloseSuspend()}
        footer={
          <>
            <Button
              variant="secondary"
              disabled={statusBusy}
              onClick={onCloseSuspend}
            >
              Cancel
            </Button>
            <Button
              variant="destructive"
              loading={statusBusy}
              disabled={statusBusy}
              onClick={onConfirmSuspend}
            >
              Confirm suspension
            </Button>
          </>
        }
      >
        <TextareaField
          id="detail-suspend-reason"
          label="Suspension reason"
          required
          placeholder="Enter the reason for suspending the account..."
          value={suspendReason}
          error={suspendReasonError ?? undefined}
          onChange={(e) => onSuspendReasonChange(e.target.value)}
        />
      </Modal>
    </>
  );
}
