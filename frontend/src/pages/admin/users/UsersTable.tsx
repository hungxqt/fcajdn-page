import { Link } from 'react-router-dom';
import { CheckCircle2, Lock, ShieldAlert, ShieldCheck, UserX } from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { Pagination } from '../../../components/ui/Pagination';
import { UserAvatar } from '../../../components/ui/UserAvatar';
import { formatEventDateTime } from '../../../lib/format';
import { formatVerificationMethodLabel, getVerificationMethod, getVerificationTimestamp,
  isAccountVerified } from '../../../lib/accountVerification';
import type { UserRole } from '../../../types/api';
import type { AdminUsersModel } from './useAdminUsers';

export function UsersTable({ model }: { model: AdminUsersModel }) {
  const { loading, result, currentUser, isViewerActiveAdmin, roleBusyUserId, handleRoleChange,
    detailLoadingId, openUserDetail, openVerifyModal, setPage } = model;
  return (
<>
      {loading && !result ? (
        <LoadingState label="Đang tải danh sách người dùng..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title="Không tìm thấy người dùng phù hợp"
          description="Thử thay đổi từ khóa tìm kiếm hoặc bộ lọc xác minh, vai trò, trạng thái."
        />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table admin-users-table">
              <thead>
                <tr>
                  <th>Thành viên</th>
                  <th>Vai trò</th>
                  <th>Trạng thái</th>
                  <th>Xác minh tài khoản</th>
                  <th>Ngày tạo</th>
                  <th>Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((u) => {
                  const isSelf = currentUser?.id === u.id;
                  const isDeactivated = u.status === 'deactivated';
                  const verified = isAccountVerified(u);
                  const method = getVerificationMethod(u);
                  const verifiedAt = getVerificationTimestamp(u);
                  const showVerifyAction = !verified && isViewerActiveAdmin && !isSelf && !isDeactivated;

                  return (
                    <tr key={u.id}>
                      <td data-label="Thành viên">
                        <div className="flex items-center gap-3">
                          <UserAvatar
                            avatar={u.avatar ?? null}
                            name={u.name}
                            size={32}
                            userId={u.id}
                            decorative
                          />
                          <div className="min-w-0">
                            <div className="font-medium">
                              <Link
                                to={`/admin/users/${encodeURIComponent(u.id)}`}
                                className="link-underline"
                              >
                                {u.name}
                              </Link>
                              {isSelf ? <span className="text-xs text-subtle"> (Bạn)</span> : null}
                            </div>
                            <div className="text-xs text-subtle">{u.email}</div>
                          </div>
                        </div>
                      </td>
                      <td data-label="Vai trò">
                        <select
                          aria-label={`Vai trò của ${u.name}`}
                          className="select select-compact-role"
                          value={u.role}
                          disabled={isSelf || isDeactivated || roleBusyUserId === u.id}
                          title={
                            isSelf
                              ? 'Không thể tự đổi vai trò của chính mình'
                              : isDeactivated
                                ? 'Không thể đổi vai trò của tài khoản đã đóng'
                                : 'Đổi vai trò người dùng'
                          }
                          onChange={(e) => {
                            void handleRoleChange(u, e.target.value as UserRole);
                          }}
                        >
                          <option value="user">User</option>
                          <option value="admin">Admin</option>
                        </select>
                      </td>
                      <td data-label="Trạng thái">
                        <Badge
                          tone={
                            u.status === 'active'
                              ? 'outline'
                              : u.status === 'deactivated'
                                ? 'neutral'
                                : 'destructive'
                          }
                        >
                          {u.status === 'active' ? (
                            <CheckCircle2 size={13} aria-hidden="true" />
                          ) : u.status === 'deactivated' ? (
                            <UserX size={13} aria-hidden="true" />
                          ) : (
                            <Lock size={13} aria-hidden="true" />
                          )}
                          <span>
                            {u.status === 'active'
                              ? 'Hoạt động'
                              : u.status === 'deactivated'
                                ? 'Đã đóng'
                                : 'Tạm khóa'}
                          </span>
                        </Badge>
                      </td>
                      <td data-label="Xác minh tài khoản">
                        <div className="flex flex-col items-start gap-1">
                          <Badge tone={verified ? 'ink' : 'neutral'}>
                            {verified ? (
                              <ShieldCheck size={13} aria-hidden="true" />
                            ) : (
                              <ShieldAlert size={13} aria-hidden="true" />
                            )}
                            <span>{verified ? 'Đã xác minh' : 'Chưa xác minh'}</span>
                          </Badge>
                          {verified ? (
                            <span className="text-xs text-subtle tabular-nums">
                              {formatVerificationMethodLabel(method, true)}
                              {verifiedAt ? ` · ${formatEventDateTime(verifiedAt)}` : ''}
                            </span>
                          ) : null}
                        </div>
                      </td>
                      <td data-label="Ngày tạo" className="tabular-nums text-xs text-muted">
                        {formatEventDateTime(u.created_at)}
                      </td>
                      <td data-label="Thao tác">
                        <div className="flex flex-wrap items-center gap-2">
                          <Button
                            variant="secondary"
                            size="sm"
                            loading={detailLoadingId === u.id}
                            disabled={detailLoadingId !== null && detailLoadingId !== u.id}
                            onClick={() => openUserDetail(u.id)}
                          >
                            Chi tiết
                          </Button>
                          <Link
                            to={`/admin/users/${encodeURIComponent(u.id)}`}
                            className="btn btn-outline btn-sm"
                          >
                            Hồ sơ
                          </Link>
                          {showVerifyAction ? (
                            <Button
                              variant="primary"
                              size="sm"
                              onClick={(e) => openVerifyModal(u, e.currentTarget)}
                            >
                              Xác minh tài khoản
                            </Button>
                          ) : null}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <Pagination meta={result.meta} onPageChange={setPage} />
        </>
      )}
</>
  );
}
