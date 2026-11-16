import { useCallback, useEffect, useState } from 'react';
import { Search } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { TextareaField } from '../../components/ui/FormFields';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type {
  AdminUserDetailView,
  AdminUserView,
  ListResponse,
  UserRole,
  UserStatus,
} from '../../types/api';

export function AdminUsersPage() {
  const { user: currentUser } = useAuth();
  const [qInput, setQInput] = useState('');
  const [qParam, setQParam] = useState('');
  const [role, setRole] = useState<UserRole | 'all'>('all');
  const [status, setStatus] = useState<UserStatus | 'all'>('all');
  const [page, setPage] = useState(1);

  const [result, setResult] = useState<ListResponse<AdminUserView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [roleSuccessMsg, setRoleSuccessMsg] = useState<string | null>(null);
  const [roleBusyUserId, setRoleBusyUserId] = useState<string | null>(null);

  const [selectedUser, setSelectedUser] = useState<AdminUserDetailView | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [suspendReason, setSuspendReason] = useState('');
  const [suspendErr, setSuspendErr] = useState<string | null>(null);
  const [actionBusy, setActionBusy] = useState(false);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setQParam(qInput.trim());
      setPage(1);
    }, 300);
    return () => window.clearTimeout(timer);
  }, [qInput]);

  const loadUsers = useCallback(async () => {
    await Promise.resolve();
    setLoading(true);
    setErrorMsg(null);
    try {
      const res = await apiFetch<ListResponse<AdminUserView>>('/api/v1/admin/users', {
        query: {
          q: qParam.length >= 2 ? qParam : undefined,
          role: role === 'all' ? undefined : role,
          status: status === 'all' ? undefined : status,
          sort: '-created_at',
          page,
          page_size: 20,
        },
      });
      setResult(res);
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [qParam, role, status, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadUsers();
    });
    return () => {
      active = false;
    };
  }, [loadUsers]);

  const openUserDetail = async (userId: string) => {
    setDetailLoading(true);
    setSuspendReason('');
    setSuspendErr(null);
    try {
      const detail = await apiFetch<AdminUserDetailView>(
        `/api/v1/admin/users/${encodeURIComponent(userId)}`,
      );
      setSelectedUser(detail);
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setDetailLoading(false);
    }
  };

  const handleSuspend = async () => {
    if (!selectedUser) return;
    if (!suspendReason.trim()) {
      setSuspendErr('Vui lòng nhập lý do khóa tài khoản.');
      return;
    }
    setSuspendErr(null);
    setActionBusy(true);
    try {
      await apiFetch(`/api/v1/admin/users/${encodeURIComponent(selectedUser.id)}/suspend`, {
        method: 'POST',
        body: { reason: suspendReason.trim() },
      });
      setSelectedUser(null);
      await loadUsers();
    } catch (err) {
      setSuspendErr(getFriendlyErrorMessage(err));
    } finally {
      setActionBusy(false);
    }
  };

  const handleReactivate = async () => {
    if (!selectedUser) return;
    setActionBusy(true);
    try {
      await apiFetch(`/api/v1/admin/users/${encodeURIComponent(selectedUser.id)}/reactivate`, {
        method: 'POST',
      });
      setSelectedUser(null);
      await loadUsers();
    } catch (err) {
      setSuspendErr(getFriendlyErrorMessage(err));
    } finally {
      setActionBusy(false);
    }
  };

  const handleRoleChange = async (target: AdminUserView, nextRole: UserRole) => {
    if (target.role === nextRole) return;
    setRoleBusyUserId(target.id);
    setErrorMsg(null);
    setRoleSuccessMsg(null);
    try {
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(target.id)}/role`,
        {
          method: 'PATCH',
          body: { role: nextRole },
        },
      );
      setRoleSuccessMsg(
        `Đã đổi vai trò của ${updated.name} thành ${updated.role === 'admin' ? 'Admin' : 'User'}.`,
      );
      if (selectedUser?.id === updated.id) {
        setSelectedUser({ ...selectedUser, ...updated });
      }
      await loadUsers();
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setRoleBusyUserId(null);
    }
  };

  return (
    <div className="flex flex-col gap-5">
      <div>
        <h1 className="page-title">Quản lý người dùng</h1>
        <p className="page-subtitle">
          Vai trò toàn cục gồm Thành viên (user) và Quản trị viên (admin). Bạn có thể đổi vai trò cho
          các tài khoản khác ngay trong danh sách.
        </p>
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <div style={{ flex: '1 1 240px', position: 'relative' }}>
            <Search
              size={15}
              style={{
                position: 'absolute',
                left: 14,
                top: '50%',
                transform: 'translateY(-50%)',
                color: 'var(--text-subtle)',
              }}
              aria-hidden="true"
            />
            <input
              type="search"
              aria-label="Tìm theo tên hoặc email"
              className="input"
              style={{ paddingLeft: 38 }}
              placeholder="Tìm tên hoặc email..."
              value={qInput}
              onChange={(e) => setQInput(e.target.value)}
            />
          </div>

          <select
            aria-label="Lọc vai trò"
            className="select"
            style={{ width: 'auto', minWidth: 160 }}
            value={role}
            onChange={(e) => {
              setRole(e.target.value as UserRole | 'all');
              setPage(1);
            }}
          >
            <option value="all">Mọi vai trò</option>
            <option value="user">Thành viên (user)</option>
            <option value="admin">Quản trị viên (admin)</option>
          </select>

          <select
            aria-label="Lọc trạng thái"
            className="select"
            style={{ width: 'auto', minWidth: 160 }}
            value={status}
            onChange={(e) => {
              setStatus(e.target.value as UserStatus | 'all');
              setPage(1);
            }}
          >
            <option value="all">Mọi trạng thái</option>
            <option value="active">Đang hoạt động</option>
            <option value="suspended">Bị khóa</option>
          </select>
        </div>
      </Card>

      {errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}
      {roleSuccessMsg ? <Alert tone="success">{roleSuccessMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label="Đang tải danh sách người dùng..." />
      ) : !result || result.data.length === 0 ? (
        <EmptyState title="Không tìm thấy người dùng phù hợp" />
      ) : (
        <>
          <div className="table-wrap">
            <table className="table">
              <thead>
                <tr>
                  <th>Thành viên</th>
                  <th>Vai trò</th>
                  <th>Trạng thái</th>
                  <th>Xác thực email</th>
                  <th>Ngày tạo</th>
                  <th>Thao tác</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((u) => {
                  const isSelf = currentUser?.id === u.id;
                  return (
                    <tr key={u.id}>
                      <td>
                        <div className="font-medium">
                          {u.name}
                          {isSelf ? <span className="text-xs text-subtle"> (Bạn)</span> : null}
                        </div>
                        <div className="text-xs text-subtle">{u.email}</div>
                      </td>
                      <td>
                        <select
                          aria-label={`Vai trò của ${u.name}`}
                          className="select"
                          style={{ width: 'auto', minWidth: 132, minHeight: 34, padding: '6px 10px' }}
                          value={u.role}
                          disabled={isSelf || roleBusyUserId === u.id}
                          title={
                            isSelf
                              ? 'Không thể tự đổi vai trò của chính mình'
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
                    <td>
                      <Badge tone={u.status === 'active' ? 'outline' : 'destructive'}>
                        {u.status === 'active' ? 'Hoạt động' : 'Tạm khóa'}
                      </Badge>
                    </td>
                    <td>{u.email_verified ? 'Đã xác nhận' : 'Chưa'}</td>
                    <td className="tabular-nums text-xs text-muted">
                      {formatEventDateTime(u.created_at)}
                    </td>
                    <td>
                      <Button
                        variant="secondary"
                        size="sm"
                        loading={detailLoading}
                        onClick={() => openUserDetail(u.id)}
                      >
                        Chi tiết
                      </Button>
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

      <Modal
        open={Boolean(selectedUser)}
        title={selectedUser ? `Tài khoản: ${selectedUser.name}` : 'Chi tiết tài khoản'}
        onClose={() => !actionBusy && setSelectedUser(null)}
        footer={
          selectedUser ? (
            <>
              <Button
                variant="secondary"
                onClick={() => setSelectedUser(null)}
                disabled={actionBusy}
              >
                Đóng
              </Button>
              {selectedUser.status === 'active' ? (
                <Button variant="destructive" loading={actionBusy} onClick={handleSuspend}>
                  Khóa tài khoản
                </Button>
              ) : (
                <Button loading={actionBusy} onClick={handleReactivate}>
                  Mở khóa tài khoản
                </Button>
              )}
            </>
          ) : null
        }
      >
        {selectedUser ? (
          <div className="flex flex-col gap-3">
            <div className="text-sm">
              <strong>Email:</strong> {selectedUser.email}
            </div>
            <div className="text-sm flex items-center gap-2">
              <strong>Vai trò:</strong>
              <Badge tone={selectedUser.role === 'admin' ? 'ink' : 'neutral'}>
                {selectedUser.role === 'admin' ? 'Admin' : 'User'}
              </Badge>
            </div>
            <div className="text-sm tabular-nums">
              <strong>Lượt đăng ký tham dự:</strong> {selectedUser.registration_count}
              {selectedUser.pending_application_count !== undefined
                ? ` · Đơn chờ duyệt: ${selectedUser.pending_application_count}`
                : ''}
              {selectedUser.speaker_submission_count !== undefined
                ? ` · Đề xuất diễn giả: ${selectedUser.speaker_submission_count}`
                : ''}
            </div>
            {selectedUser.status === 'suspended' ? (
              <Alert tone="destructive">
                Đã bị khóa{selectedUser.status_reason ? `: ${selectedUser.status_reason}` : '.'}
              </Alert>
            ) : (
              <TextareaField
                id="suspend-reason"
                label="Lý do tạm khóa tài khoản"
                required
                placeholder="Nhập lý do khóa tài khoản..."
                value={suspendReason}
                onChange={(e) => setSuspendReason(e.target.value)}
                error={suspendErr ?? undefined}
              />
            )}
          </div>
        ) : null}
      </Modal>
    </div>
  );
}
