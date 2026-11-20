import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import {
  CheckCircle2,
  Lock,
  Search,
  ShieldAlert,
  ShieldCheck,
  UserX,
} from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { TextareaField } from '../../components/ui/FormFields';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { UserAvatar } from '../../components/ui/UserAvatar';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type {
  AdminUserDetailView,
  AdminUserView,
  AdminVerificationFilter,
  AdminVerifyAccountResult,
  ListResponse,
  UserRole,
  UserStatus,
} from '../../types/api';
import { VerifyAccountModal } from '../../components/admin/VerifyAccountModal';
import {
  formatVerificationMethodLabel,
  getVerificationMethod,
  getVerificationTimestamp,
  isAccountVerified,
  validateVerifyReason,
} from '../../lib/accountVerification';

type UserSortValue = '-created_at' | 'created_at' | 'email';

export function AdminUsersPage() {
  useDocumentTitle('Quản lý người dùng');
  const { user: currentUser, refreshUser } = useAuth();
  const [qInput, setQInput] = useState('');
  const [qParam, setQParam] = useState('');
  const [role, setRole] = useState<UserRole | 'all'>('all');
  const [status, setStatus] = useState<UserStatus | 'all'>('all');
  const [verification, setVerification] = useState<AdminVerificationFilter>('all');
  const [sort, setSort] = useState<UserSortValue>('-created_at');
  const [page, setPage] = useState(1);

  const [result, setResult] = useState<ListResponse<AdminUserView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadErrorMsg, setLoadErrorMsg] = useState<string | null>(null);
  const [actionErrorMsg, setActionErrorMsg] = useState<string | null>(null);
  const [actionSuccessMsg, setActionSuccessMsg] = useState<string | null>(null);
  const [roleBusyUserId, setRoleBusyUserId] = useState<string | null>(null);

  const [selectedUser, setSelectedUser] = useState<AdminUserDetailView | null>(null);
  const [detailLoadingId, setDetailLoadingId] = useState<string | null>(null);
  const [suspendReason, setSuspendReason] = useState('');
  const [suspendErr, setSuspendErr] = useState<string | null>(null);
  const [actionBusy, setActionBusy] = useState(false);

  const [verifyTarget, setVerifyTarget] = useState<AdminUserView | null>(null);
  const [verifyReason, setVerifyReason] = useState('');
  const [verifyReasonErr, setVerifyReasonErr] = useState<string | null>(null);
  const [verifySubmitErr, setVerifySubmitErr] = useState<string | null>(null);
  const [verifyBusy, setVerifyBusy] = useState(false);

  const reqSeqRef = useRef(0);
  const mutationSeqRef = useRef(0);
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const verifyTriggerRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const nextQ = qInput.trim();
      setQParam((prev) => {
        if (prev !== nextQ) {
          setPage(1);
        }
        return nextQ;
      });
    }, 300);
    return () => window.clearTimeout(timer);
  }, [qInput]);

  const loadUsers = useCallback(
    async (signal?: AbortSignal) => {
      const reqId = ++reqSeqRef.current;
      const mutationAtStart = mutationSeqRef.current;
      await Promise.resolve();
      if (signal?.aborted || reqId !== reqSeqRef.current) return;

      setLoading(true);
      setLoadErrorMsg(null);
      try {
        const res = await apiFetch<ListResponse<AdminUserView>>('/api/v1/admin/users', {
          query: {
            q: hasMinSearchTermLength(qParam) ? qParam : undefined,
            role: role === 'all' ? undefined : role,
            status: status === 'all' ? undefined : status,
            verification: verification === 'all' ? undefined : verification,
            sort,
            page,
            page_size: 20,
          },
          signal,
        });
        if (
          signal?.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        if (res.data.length === 0 && page > 1) {
          const clampedPage = Math.max(1, res.meta.total_pages);
          if (clampedPage < page) {
            setPage(clampedPage);
            return;
          }
        }
        setResult(res);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (
          signal?.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        setLoadErrorMsg(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === reqSeqRef.current) {
          setLoading(false);
        }
      }
    },
    [qParam, role, status, verification, sort, page],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadUsers(controller.signal);
      }
    });
    return () => {
      controller.abort();
    };
  }, [loadUsers]);

  const openUserDetail = async (userId: string) => {
    setDetailLoadingId(userId);
    setSuspendReason('');
    setSuspendErr(null);
    setActionErrorMsg(null);
    try {
      const detail = await apiFetch<AdminUserDetailView>(
        `/api/v1/admin/users/${encodeURIComponent(userId)}`,
      );
      setSelectedUser(detail);
    } catch (err) {
      setActionErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setDetailLoadingId(null);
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
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(selectedUser.id)}/suspend`,
        {
          method: 'POST',
          body: { reason: suspendReason.trim() },
        },
      );
      mutationSeqRef.current += 1;
      setResult((prev) =>
        prev
          ? {
              ...prev,
              data: prev.data.map((u) => (u.id === updated.id ? { ...u, ...updated } : u)),
            }
          : prev,
      );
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
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(selectedUser.id)}/reactivate`,
        {
          method: 'POST',
        },
      );
      mutationSeqRef.current += 1;
      setResult((prev) =>
        prev
          ? {
              ...prev,
              data: prev.data.map((u) => (u.id === updated.id ? { ...u, ...updated } : u)),
            }
          : prev,
      );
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
    setActionErrorMsg(null);
    setActionSuccessMsg(null);
    try {
      const updated = await apiFetch<AdminUserView>(
        `/api/v1/admin/users/${encodeURIComponent(target.id)}/role`,
        {
          method: 'PATCH',
          body: { role: nextRole },
        },
      );
      mutationSeqRef.current += 1;
      setActionSuccessMsg(
        `Đã đổi vai trò của ${updated.name} thành ${updated.role === 'admin' ? 'Admin' : 'User'}.`,
      );
      setResult((prev) =>
        prev
          ? {
              ...prev,
              data: prev.data.map((u) => (u.id === updated.id ? { ...u, ...updated } : u)),
            }
          : prev,
      );
      if (selectedUser?.id === updated.id) {
        setSelectedUser({ ...selectedUser, ...updated });
      }
      await loadUsers();
    } catch (err) {
      setActionErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setRoleBusyUserId(null);
    }
  };

  const openVerifyModal = (target: AdminUserView, trigger: HTMLButtonElement | null) => {
    verifyTriggerRef.current = trigger;
    setSelectedUser(null);
    setVerifyTarget(target);
    setVerifyReason('');
    setVerifyReasonErr(null);
    setVerifySubmitErr(null);
  };

  const closeVerifyModal = () => {
    if (verifyBusy) return;
    setVerifyTarget(null);
    window.setTimeout(() => {
      if (verifyTriggerRef.current?.isConnected) {
        verifyTriggerRef.current.focus();
      } else {
        headingRef.current?.focus();
      }
    }, 0);
  };

  const handleConfirmVerify = async () => {
    if (!verifyTarget) return;
    const validationErr = validateVerifyReason(verifyReason);
    if (validationErr) {
      setVerifyReasonErr(validationErr);
      return;
    }

    setVerifyReasonErr(null);
    setVerifySubmitErr(null);
    setActionErrorMsg(null);
    setActionSuccessMsg(null);
    setVerifyBusy(true);

    const trimmedReason = verifyReason.trim();
    try {
      const updated = await apiFetch<AdminVerifyAccountResult>(
        `/api/v1/admin/users/${encodeURIComponent(verifyTarget.id)}/verify-account`,
        {
          method: 'POST',
          body: {
            confirm: true,
            ...(trimmedReason ? { reason: trimmedReason } : {}),
          },
          retryOnTransient: true,
        },
      );
      mutationSeqRef.current += 1;

      setResult((prev) => {
        if (!prev) return prev;
        if (verification === 'unverified') {
          const remaining = prev.data.filter((u) => u.id !== updated.id);
          return {
            ...prev,
            data: remaining,
            meta: {
              ...prev.meta,
              total_items: Math.max(0, prev.meta.total_items - 1),
            },
          };
        }
        return {
          ...prev,
          data: prev.data.map((u) => (u.id === updated.id ? { ...u, ...updated } : u)),
        };
      });

      if (selectedUser?.id === updated.id) {
        setSelectedUser({
          ...selectedUser,
          ...updated,
          verification_audit: updated.verification_audit ?? selectedUser.verification_audit ?? null,
        });
      }

      setVerifyTarget(null);
      setActionSuccessMsg(`Đã xác minh tài khoản cho ${updated.name} (${updated.email}).`);

      window.setTimeout(() => {
        if (verifyTriggerRef.current?.isConnected) {
          verifyTriggerRef.current.focus();
        } else {
          headingRef.current?.focus();
        }
      }, 0);

      await loadUsers();
    } catch (err) {
      if (err instanceof ApiError && err.status === 403) {
        setVerifyTarget(null);
        setActionErrorMsg(getFriendlyErrorMessage(err));
        await refreshUser?.().catch(() => {});
        void loadUsers();
        window.setTimeout(() => {
          headingRef.current?.focus();
        }, 0);
        return;
      }
      const fieldErrors = extractFieldErrors(err);
      if (fieldErrors.reason) {
        setVerifyReasonErr(fieldErrors.reason);
      }
      setVerifySubmitErr(getFriendlyErrorMessage(err));
    } finally {
      setVerifyBusy(false);
    }
  };

  const isViewerActiveAdmin = currentUser?.role === 'admin' && currentUser.status === 'active';

  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1
            ref={headingRef}
            tabIndex={-1}
            className="page-title outline-none"
          >
            Quản lý người dùng
          </h1>
          <p className="page-subtitle">
            Vai trò toàn cục gồm Thành viên (user) và Quản trị viên (admin). Theo dõi trạng thái xác
            minh tài khoản, đổi vai trò hoặc xem hồ sơ chi tiết.
          </p>
        </div>
        {result ? (
          <div className="text-sm text-muted tabular-nums" aria-live="polite">
            Tổng cộng: <strong className="text-primary">{result.meta.total_items}</strong> tài khoản
          </div>
        ) : null}
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <div className="search-field-wrap">
            <Search size={15} className="search-field-icon" aria-hidden="true" />
            <input
              type="search"
              aria-label="Tìm theo tên hoặc email"
              className="input input-with-search-icon"
              maxLength={100}
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder="Tìm tên hoặc email..."
              value={qInput}
              onChange={(e) => setQInput(e.target.value)}
            />
          </div>

          <select
            aria-label="Lọc vai trò"
            className="select select-min-150"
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
            className="select select-min-150"
            value={status}
            onChange={(e) => {
              setStatus(e.target.value as UserStatus | 'all');
              setPage(1);
            }}
          >
            <option value="all">Mọi trạng thái</option>
            <option value="active">Đang hoạt động</option>
            <option value="suspended">Bị khóa</option>
            <option value="deactivated">Đã đóng</option>
          </select>

          <select
            aria-label="Lọc xác minh"
            className="select select-min-170"
            value={verification}
            onChange={(e) => {
              setVerification(e.target.value as AdminVerificationFilter);
              setPage(1);
            }}
          >
            <option value="all">Tất cả xác minh</option>
            <option value="verified">Đã xác minh</option>
            <option value="unverified">Chưa xác minh</option>
          </select>

          <select
            aria-label="Sắp xếp người dùng"
            className="select select-min-150"
            value={sort}
            onChange={(e) => {
              setSort(e.target.value as UserSortValue);
              setPage(1);
            }}
          >
            <option value="-created_at">Mới tạo nhất</option>
            <option value="created_at">Cũ nhất</option>
            <option value="email">Email (A–Z)</option>
          </select>
        </div>
      </Card>

      {loadErrorMsg ? <Alert tone="destructive">{loadErrorMsg}</Alert> : null}
      {actionErrorMsg ? <Alert tone="destructive">{actionErrorMsg}</Alert> : null}
      {actionSuccessMsg ? <Alert tone="success">{actionSuccessMsg}</Alert> : null}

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

      <Modal
        open={Boolean(selectedUser)}
        title={selectedUser ? `Tài khoản: ${selectedUser.name}` : 'Chi tiết tài khoản'}
        onClose={() => !actionBusy && setSelectedUser(null)}
        footer={
          selectedUser ? (
            <>
              <Link
                to={`/admin/users/${encodeURIComponent(selectedUser.id)}`}
                className="btn btn-outline btn-sm"
              >
                Trang hồ sơ đầy đủ
              </Link>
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
              ) : selectedUser.status === 'suspended' ? (
                <Button loading={actionBusy} onClick={handleReactivate}>
                  Mở khóa tài khoản
                </Button>
              ) : null}
            </>
          ) : null
        }
      >
        {selectedUser ? (
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-3">
              <UserAvatar
                avatar={selectedUser.avatar ?? null}
                name={selectedUser.name}
                size={40}
                userId={selectedUser.id}
                decorative
              />
              <div>
                <div className="text-sm font-semibold">{selectedUser.name}</div>
                <div className="text-xs text-muted">{selectedUser.email}</div>
              </div>
            </div>
            <div className="text-sm flex flex-wrap items-center gap-2">
              <strong>Vai trò:</strong>
              <Badge tone={selectedUser.role === 'admin' ? 'ink' : 'neutral'}>
                {selectedUser.role === 'admin' ? 'Admin' : 'User'}
              </Badge>
              <Badge tone={isAccountVerified(selectedUser) ? 'ink' : 'neutral'}>
                {isAccountVerified(selectedUser) ? 'Đã xác minh' : 'Chưa xác minh'}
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
            {selectedUser.status === 'deactivated' ? (
              <Alert tone="info">
                Tài khoản đã được chủ sở hữu tự đóng vĩnh viễn
                {selectedUser.deactivated_at
                  ? ` lúc ${formatEventDateTime(selectedUser.deactivated_at)}`
                  : ''}
                {selectedUser.status_reason ? ` (lý do: ${selectedUser.status_reason})` : ''}.
              </Alert>
            ) : selectedUser.status === 'suspended' ? (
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

      <VerifyAccountModal
        open={Boolean(verifyTarget)}
        target={verifyTarget}
        reason={verifyReason}
        reasonError={verifyReasonErr}
        submitError={verifySubmitErr}
        submitting={verifyBusy}
        onReasonChange={(value) => {
          setVerifyReason(value);
          if (verifyReasonErr) setVerifyReasonErr(null);
        }}
        onClose={closeVerifyModal}
        onConfirm={() => void handleConfirmVerify()}
      />
    </div>
  );
}
