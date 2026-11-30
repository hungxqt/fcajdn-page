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
  if (isSelf || isDeactivated) return null;

  return (
    <>
      <Card compact>
        <details>
          <summary className="min-h-7 cursor-pointer font-semibold text-text-strong outline-none focus-visible:shadow-focus">
            Role &amp; account status
          </summary>
          <div className="ui-flex-col ui-gap-4 pt-3">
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
                disabled={roleBusy}
                onChange={(e) => onRoleChange(e.target.value as UserRole)}
              >
                <option value="user">User</option>
                <option value="admin">Admin</option>
              </NativeSelect>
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
                  Suspension controls are available for non-admin accounts.
                </span>
              )}
            </div>
          </div>
        </details>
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
