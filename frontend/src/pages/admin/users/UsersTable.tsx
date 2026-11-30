import { Link } from "react-router-dom";
import { useAdminMobileLayout } from "../../../components/admin/useAdminMobileLayout";
import {
  CheckCircle2,
  Lock,
  ShieldAlert,
  ShieldCheck,
  UserX,
} from "lucide-react";
import { AdminTableRegion } from "../../../components/admin/AdminPage";
import { Button } from "../../../components/ui/Button";
import { Badge } from "../../../components/ui/Card";
import { EmptyState, LoadingState } from "../../../components/ui/Feedback";
import { NativeSelect } from "../../../components/ui/NativeSelect";
import { PaginatedList } from "../../../components/ui/PaginatedList";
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
import { displayDayInVietnamTime, formatEventDateTime } from "../../../lib/format";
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

  const userActions = (u: AdminUserView, compact = false) => {
    const isSelf = currentUser?.id === u.id;
    const isDeactivated = u.status === "deactivated";
    const showVerifyAction =
      !isAccountVerified(u) && isViewerActiveAdmin && !isSelf && !isDeactivated;
    return (
      <>
        <Button
          variant="secondary"
          size="sm"
          loading={detailLoadingId === u.id}
          disabled={detailLoadingId !== null && detailLoadingId !== u.id}
          onClick={() => openUserDetail(u.id)}
        >
          {compact ? "Quick view" : "Details"}
        </Button>
        {!compact ? (
          <Link
            className="inline-flex h-control-sm items-center rounded-md px-1 text-sm font-medium underline underline-offset-4 hover:bg-surface-hover focus-visible:shadow-focus"
            to={`/admin/users/${encodeURIComponent(u.id)}`}
          >
            Profile
          </Link>
        ) : null}
        {showVerifyAction ? (
          <Button
            size="sm"
            className={compact ? undefined : "px-2"}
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
    <PaginatedList meta={result.meta} onPageChange={setPage}>
      {mobile ? (
        <ul role="list" aria-label="Users" className="ui-m-0 list-none rounded-md border border-solid border-border-hairline bg-surface-base p-0">
          {result.data.map((u) => {
            const verified = isAccountVerified(u);
            const verifiedAt = getVerificationTimestamp(u);
            return (
              <li key={u.id} className="border-x-0 border-t-0 border-b border-solid border-border-hairline px-3 py-2 last:border-b-0">
                <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2">
                  <Link className="wrap-anywhere font-medium underline underline-offset-4" to={`/admin/users/${encodeURIComponent(u.id)}`}>
                    {u.name}
                  </Link>
                  <UserStatusBadge user={u} />
                </div>
                <div className="wrap-anywhere text-xs text-text-muted">{u.email}</div>
                <div className="pt-1 text-xs text-text-muted">
                  {u.role === "admin" ? "Admin" : "User"} · {verified ? "Verified" : "Not verified"}
                  {currentUser?.id === u.id ? " · You" : ""}
                </div>
                <details>
                  <summary className="min-h-7 cursor-pointer text-xs font-medium outline-none focus-visible:shadow-focus">
                    Details and actions
                  </summary>
                  <div className="ui-flex-col ui-gap-2 text-xs text-text-muted">
                    {verified ? (
                      <div>
                        {formatVerificationMethodLabel(getVerificationMethod(u), true)}
                        {verifiedAt ? ` · ${formatEventDateTime(verifiedAt)}` : ""}
                      </div>
                    ) : null}
                    <div>Created: {formatEventDateTime(u.created_at)}</div>
                    <div className="ui-flex ui-flex-wrap ui-gap-2">{userActions(u, true)}</div>
                  </div>
                </details>
              </li>
            );
          })}
        </ul>
      ) : null}

      {!mobile ? (
        <AdminTableRegion label="User list">
          <Table className="min-w-full [&_td]:px-3 [&_td]:py-2 [&_th]:px-3">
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
                const verificationTime = getVerificationTimestamp(u);
                const verificationTitle = verified
                  ? [
                      formatVerificationMethodLabel(getVerificationMethod(u), true),
                      verificationTime && formatEventDateTime(verificationTime),
                    ].filter(Boolean).join(" · ")
                  : undefined;
                return (
                  <TableRow key={u.id}>
                    <TableCell className="w-full max-w-0">
                      <div className="ui-flex ui-items-center ui-gap-2">
                        <UserAvatar
                          avatar={u.avatar ?? null}
                          name={u.name}
                          size={32}
                          userId={u.id}
                          decorative
                        />
                        <div className="ui-flex min-w-0 flex-col xl:flex-row xl:items-baseline xl:gap-2">
                          <div className="ui-flex min-w-0 ui-items-baseline ui-gap-1">
                            <Link
                              to={`/admin/users/${encodeURIComponent(u.id)}`}
                              title={u.name}
                              className="min-w-0 truncate rounded-sm font-medium underline underline-offset-4 focus-visible:shadow-focus"
                            >
                              {u.name}
                            </Link>
                            {isSelf ? <span className="shrink-0 text-xs text-text-subtle">(You)</span> : null}
                          </div>
                          <span className="min-w-0 truncate text-xs text-text-subtle" title={u.email}>
                            {u.email}
                          </span>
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
                      <Badge
                        tone={verified ? "ink" : "neutral"}
                        title={verificationTitle}
                        className="whitespace-nowrap"
                      >
                        {verified ? (
                          <ShieldCheck size={13} aria-hidden="true" />
                        ) : (
                          <ShieldAlert size={13} aria-hidden="true" />
                        )}
                        <span>
                          {verified ? "Verified" : "Not verified"}
                        </span>
                      </Badge>
                    </TableCell>
                    <TableCell className="whitespace-nowrap font-mono text-xs text-text-muted">
                      <time dateTime={u.created_at} title={formatEventDateTime(u.created_at)}>
                        {displayDayInVietnamTime(u.created_at) ?? "—"}
                      </time>
                    </TableCell>
                    <TableCell className="whitespace-nowrap">
                      <div className="ui-flex flex-nowrap ui-items-center ui-gap-2">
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
    </PaginatedList>
  );
}
