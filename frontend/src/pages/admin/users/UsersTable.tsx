import { Link } from "react-router-dom";
import { useAdminMobileLayout } from "../../../components/admin/useAdminMobileLayout";
import {
  CheckCircle2,
  Lock,
  ShieldAlert,
  ShieldCheck,
  UserX,
} from "lucide-react";
import {
  AdminMobileCard,
  AdminTableRegion,
} from "../../../components/admin/AdminPage";
import { Button } from "../../../components/ui/Button";
import { Badge } from "../../../components/ui/Card";
import { EmptyState, LoadingState } from "../../../components/ui/Feedback";
import { NativeSelect } from "../../../components/ui/NativeSelect";
import { Pagination } from "../../../components/ui/Pagination";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../../../components/ui/shadcn/table";
import { UserAvatar } from "../../../components/ui/UserAvatar";
import {
  formatVerificationMethodLabel,
  getVerificationMethod,
  getVerificationTimestamp,
  isAccountVerified,
} from "../../../lib/accountVerification";
import { formatEventDateTime } from "../../../lib/format";
import type { AdminUserView, UserRole } from "../../../types/api";
import type { AdminUsersModel } from "./useAdminUsers";

function UserStatusBadge({ user }: { user: AdminUserView }) {
  return (
    <Badge
      tone={
        user.status === "active"
          ? "outline"
          : user.status === "deactivated"
            ? "neutral"
            : "destructive"
      }
    >
      {user.status === "active" ? (
        <CheckCircle2 size={13} aria-hidden="true" />
      ) : user.status === "deactivated" ? (
        <UserX size={13} aria-hidden="true" />
      ) : (
        <Lock size={13} aria-hidden="true" />
      )}
      <span>
        {user.status === "active"
          ? "Active"
          : user.status === "deactivated"
            ? "Deactivated"
            : "Suspended"}
      </span>
    </Badge>
  );
}

export function UsersTable({ model }: { model: AdminUsersModel }) {
  const {
    loading,
    result,
    currentUser,
    isViewerActiveAdmin,
    roleBusyUserId,
    handleRoleChange,
    detailLoadingId,
    openUserDetail,
    openVerifyModal,
    setPage,
  } = model;

  const mobile = useAdminMobileLayout();

  const userActions = (u: AdminUserView, mobile = false) => {
    const isSelf = currentUser?.id === u.id;
    const isDeactivated = u.status === "deactivated";
    const showVerifyAction =
      !isAccountVerified(u) && isViewerActiveAdmin && !isSelf && !isDeactivated;
    return (
      <>
        <Button
          variant="secondary"
          size={mobile ? "lg" : "sm"}
          loading={detailLoadingId === u.id}
          disabled={detailLoadingId !== null && detailLoadingId !== u.id}
          onClick={() => openUserDetail(u.id)}
        >
          {mobile ? "Quick view" : "Details"}
        </Button>
        <Button asChild variant="outline" size={mobile ? "lg" : "sm"}>
          <Link to={`/admin/users/${encodeURIComponent(u.id)}`}>
            {mobile ? "Open profile" : "Profile"}
          </Link>
        </Button>
        {showVerifyAction ? (
          <Button
            size={mobile ? "lg" : "sm"}
            onClick={(e) => openVerifyModal(u, e.currentTarget)}
          >
            Verify account
          </Button>
        ) : null}
      </>
    );
  };

  if (loading && !result)
    return <LoadingState label="Loading users..." />;
  if (!result || result.data.length === 0) {
    return (
      <EmptyState
        title="No matching users."
        description="Try a different keyword or adjust the current filters."
      />
    );
  }

  return (
    <>
      {mobile ? (
        <div className="ui-flex-col ui-gap-4">
          {result.data.map((u) => {
            const method = getVerificationMethod(u);
            const verifiedAt = getVerificationTimestamp(u);
            return (
              <AdminMobileCard
                key={u.id}
                title={
                  <Link
                    className="underline underline-offset-4"
                    to={`/admin/users/${encodeURIComponent(u.id)}`}
                  >
                    {u.name}
                  </Link>
                }
                subtitle={u.email}
                status={<UserStatusBadge user={u} />}
                summary={
                  <span>
                    Role:{" "}
                    <strong>{u.role === "admin" ? "Admin" : "User"}</strong>
                  </span>
                }
                details={
                  <div className="ui-flex-col ui-gap-2">
                    <div>
                      {isAccountVerified(u) ? (
                        <>
                          <ShieldCheck size={13} aria-hidden="true" /> Verified
                          minh · {formatVerificationMethodLabel(method, true)}
                          {verifiedAt
                            ? ` · ${formatEventDateTime(verifiedAt)}`
                            : ""}
                        </>
                      ) : (
                        <>
                          <ShieldAlert size={13} aria-hidden="true" /> Not verified
                          minh
                        </>
                      )}
                    </div>
                    <div className="tabular-nums">
                      Created: {formatEventDateTime(u.created_at)}
                    </div>
                  </div>
                }
                actions={userActions(u, true)}
              />
            );
          })}
        </div>
      ) : null}

      {!mobile ? (
        <AdminTableRegion label="User list">
          <Table className="min-w-full">
            <TableHeader>
              <TableRow>
                <TableHead>Member</TableHead>
                <TableHead>Role</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Verification</TableHead>
                <TableHead>Created</TableHead>
                <TableHead>Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {result.data.map((u) => {
                const isSelf = currentUser?.id === u.id;
                const isDeactivated = u.status === "deactivated";
                const verified = isAccountVerified(u);
                const verificationMethod = getVerificationMethod(u);
                const verificationTime = getVerificationTimestamp(u);
                return (
                  <TableRow key={u.id}>
                    <TableCell className="whitespace-normal">
                      <div className="ui-flex ui-items-center ui-gap-3">
                        <UserAvatar
                          avatar={u.avatar ?? null}
                          name={u.name}
                          size={32}
                          userId={u.id}
                          decorative
                        />
                        <div className="min-w-0">
                          <Link
                            to={`/admin/users/${encodeURIComponent(u.id)}`}
                            className="ui-flex min-h-7 ui-items-center font-medium underline underline-offset-4"
                          >
                            {u.name}
                          </Link>
                          {isSelf ? (
                            <span className="text-xs text-text-subtle">
                              {" "}
                              (You)
                            </span>
                          ) : null}
                          <div
                            className="whitespace-nowrap text-xs text-text-subtle"
                            title={u.email}
                          >
                            {u.email}
                          </div>
                        </div>
                      </div>
                    </TableCell>
                    <TableCell>
                      <NativeSelect
                        aria-label={`Role for ${u.name}`}
                        value={u.role}
                        disabled={
                          isSelf || isDeactivated || roleBusyUserId === u.id
                        }
                        title={
                          isSelf
                            ? "You cannot change your own role"
                            : isDeactivated
                              ? "You cannot change the role of a deactivated account"
                              : "Change user role"
                        }
                        onChange={(e) =>
                          void handleRoleChange(u, e.target.value as UserRole)
                        }
                      >
                        <option value="user">User</option>
                        <option value="admin">Admin</option>
                      </NativeSelect>
                    </TableCell>
                    <TableCell>
                      <UserStatusBadge user={u} />
                    </TableCell>
                    <TableCell data-label="Account verification">
                      <Badge tone={verified ? "ink" : "neutral"}>
                        {verified ? (
                          <ShieldCheck size={13} aria-hidden="true" />
                        ) : (
                          <ShieldAlert size={13} aria-hidden="true" />
                        )}
                        <span>
                          {verified ? "Verified" : "Not verified"}
                        </span>
                      </Badge>
                      {verified ? (
                        <div className="pt-1 text-xs text-text-subtle tabular-nums">
                          {formatVerificationMethodLabel(
                            verificationMethod,
                            true,
                          )}
                          {verificationTime
                            ? ` · ${formatEventDateTime(verificationTime)}`
                            : ""}
                        </div>
                      ) : null}
                    </TableCell>
                    <TableCell className="whitespace-normal font-mono text-xs text-text-muted">
                      {formatEventDateTime(u.created_at)}
                    </TableCell>
                    <TableCell>
                      <div className="ui-flex ui-flex-wrap ui-gap-2">
                        {userActions(u)}
                      </div>
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        </AdminTableRegion>
      ) : null}
      <Pagination meta={result.meta} onPageChange={setPage} />
    </>
  );
}
