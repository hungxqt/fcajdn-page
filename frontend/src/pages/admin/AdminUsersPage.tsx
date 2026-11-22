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
import { useI18n } from '../../i18n/I18nContext';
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
  const { locale, t } = useI18n();
  useDocumentTitle(t('routes.adminUsers'));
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
      setActionErrorMsg(getFriendlyErrorMessage(err, locale));
    } finally {
      setDetailLoadingId(null);
    }
  };

  const handleSuspend = async () => {
    if (!selectedUser) return;
    if (!suspendReason.trim()) {
      setSuspendErr(t('admin.users.list.suspendReasonRequired'));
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
      setSuspendErr(getFriendlyErrorMessage(err, locale));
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
      setSuspendErr(getFriendlyErrorMessage(err, locale));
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
        t('admin.users.list.roleChangedMsg', {
          name: updated.name,
          role:
            updated.role === 'admin'
              ? t('admin.users.list.compactRoleAdmin')
              : t('admin.users.list.compactRoleUser'),
        }),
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
      setActionErrorMsg(getFriendlyErrorMessage(err, locale));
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
      setActionSuccessMsg(
        t('admin.users.list.verifiedSuccessMsg', { name: updated.name, email: updated.email }),
      );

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
        setActionErrorMsg(getFriendlyErrorMessage(err, locale));
        await refreshUser?.().catch(() => {});
        void loadUsers();
        window.setTimeout(() => {
          headingRef.current?.focus();
        }, 0);
        return;
      }
      const fieldErrors = extractFieldErrors(err, locale);
      if (fieldErrors.reason) {
        setVerifyReasonErr(fieldErrors.reason);
      }
      setVerifySubmitErr(getFriendlyErrorMessage(err, locale));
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
            {t('admin.users.list.pageTitle')}
          </h1>
          <p className="page-subtitle">{t('admin.users.list.subtitleExact')}</p>
        </div>
        {result ? (
          <div className="text-sm text-muted tabular-nums" aria-live="polite">
            {t('admin.users.list.totalPrefix')}{' '}
            <strong className="text-primary">{result.meta.total_items}</strong>{' '}
            {t('admin.users.list.totalSuffix')}
          </div>
        ) : null}
      </div>

      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <div className="search-field-wrap">
            <Search size={15} className="search-field-icon" aria-hidden="true" />
            <input
              type="search"
              aria-label={t('admin.users.list.searchLabel')}
              className="input input-with-search-icon"
              maxLength={100}
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder={t('admin.users.list.searchPlaceholderExact')}
              value={qInput}
              onChange={(e) => setQInput(e.target.value)}
            />
          </div>

          <select
            aria-label={t('admin.users.list.roleAria')}
            className="select select-min-150"
            value={role}
            onChange={(e) => {
              setRole(e.target.value as UserRole | 'all');
              setPage(1);
            }}
          >
            <option value="all">{t('admin.users.list.roleAllExact')}</option>
            <option value="user">{t('admin.users.list.roleOptUserExact')}</option>
            <option value="admin">{t('admin.users.list.roleOptAdminExact')}</option>
          </select>

          <select
            aria-label={t('admin.users.list.statusAria')}
            className="select select-min-150"
            value={status}
            onChange={(e) => {
              setStatus(e.target.value as UserStatus | 'all');
              setPage(1);
            }}
          >
            <option value="all">{t('admin.users.list.statusAllExact')}</option>
            <option value="active">{t('admin.users.list.statusActive')}</option>
            <option value="suspended">{t('admin.users.list.statusSuspended')}</option>
            <option value="deactivated">{t('admin.users.list.statusDeactivated')}</option>
          </select>

          <select
            aria-label={t('admin.users.list.verifiedAria')}
            className="select select-min-170"
            value={verification}
            onChange={(e) => {
              setVerification(e.target.value as AdminVerificationFilter);
              setPage(1);
            }}
          >
            <option value="all">{t('admin.users.list.verifiedAllExact')}</option>
            <option value="verified">{t('admin.users.list.verifiedOnly')}</option>
            <option value="unverified">{t('admin.users.list.unverifiedOnly')}</option>
          </select>

          <select
            aria-label={t('admin.users.list.sortAria')}
            className="select select-min-150"
            value={sort}
            onChange={(e) => {
              setSort(e.target.value as UserSortValue);
              setPage(1);
            }}
          >
            <option value="-created_at">{t('admin.users.list.sortNewest')}</option>
            <option value="created_at">{t('admin.users.list.sortOldest')}</option>
            <option value="email">{t('admin.users.list.sortEmail')}</option>
          </select>
        </div>
      </Card>

      {loadErrorMsg ? <Alert tone="destructive">{loadErrorMsg}</Alert> : null}
      {actionErrorMsg ? <Alert tone="destructive">{actionErrorMsg}</Alert> : null}
      {actionSuccessMsg ? <Alert tone="success">{actionSuccessMsg}</Alert> : null}

      {loading && !result ? (
        <LoadingState label={t('admin.users.list.loading')} />
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title={t('admin.users.list.emptyTitleExact')}
          description={t('admin.users.list.emptyDescExact')}
        />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.adminUsers')}>
            <table className="table table-responsive-cards admin-users-table">
              <thead>
                <tr>
                  <th scope="col">{t('tables.cols.member')}</th>
                  <th scope="col">{t('tables.cols.role')}</th>
                  <th scope="col">{t('tables.cols.status')}</th>
                  <th scope="col">{t('tables.cols.verification')}</th>
                  <th scope="col">{t('tables.cols.createdAt')}</th>
                  <th scope="col">{t('tables.cols.actions')}</th>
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
                      <td data-label={t('tables.cols.member')}>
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
                              {isSelf ? (
                                <span className="text-xs text-subtle">
                                  {' '}
                                  {t('admin.users.list.selfParens')}
                                </span>
                              ) : null}
                            </div>
                            <div className="text-xs text-subtle">{u.email}</div>
                          </div>
                        </div>
                      </td>
                      <td data-label={t('tables.cols.role')}>
                        <select
                          aria-label={t('admin.users.roleStatusCard.roleSelectAria', { name: u.name })}
                          className="select select-compact-role"
                          value={u.role}
                          disabled={isSelf || isDeactivated || roleBusyUserId === u.id}
                          title={
                            isSelf
                              ? t('admin.users.roleStatusCard.titleSelf')
                              : isDeactivated
                                ? t('admin.users.roleStatusCard.titleDeactivated')
                                : t('admin.users.roleStatusCard.titleDefault')
                          }
                          onChange={(e) => {
                            void handleRoleChange(u, e.target.value as UserRole);
                          }}
                        >
                          <option value="user">{t('admin.users.list.compactRoleUser')}</option>
                          <option value="admin">{t('admin.users.list.compactRoleAdmin')}</option>
                        </select>
                      </td>
                      <td data-label={t('tables.cols.status')}>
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
                              ? t('admin.users.list.statusBadgeActive')
                              : u.status === 'deactivated'
                                ? t('admin.users.list.statusBadgeDeactivated')
                                : t('admin.users.list.statusBadgeSuspended')}
                          </span>
                        </Badge>
                      </td>
                      <td data-label={t('tables.cols.verification')}>
                        <div className="flex flex-col items-start gap-1">
                          <Badge tone={verified ? 'ink' : 'neutral'}>
                            {verified ? (
                              <ShieldCheck size={13} aria-hidden="true" />
                            ) : (
                              <ShieldAlert size={13} aria-hidden="true" />
                            )}
                            <span>
                              {verified
                                ? t('admin.users.list.verifiedOnly')
                                : t('admin.users.list.unverifiedOnly')}
                            </span>
                          </Badge>
                          {verified ? (
                            <span className="text-xs text-subtle tabular-nums">
                              {formatVerificationMethodLabel(method, true)}
                              {verifiedAt ? ` · ${formatEventDateTime(verifiedAt, locale)}` : ''}
                            </span>
                          ) : null}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.createdAt')} className="tabular-nums text-xs text-muted">
                        {formatEventDateTime(u.created_at, locale)}
                      </td>
                      <td data-label={t('tables.cols.actions')}>
                        <div className="flex flex-wrap items-center gap-2">
                          <Button
                            variant="secondary"
                            size="sm"
                            loading={detailLoadingId === u.id}
                            disabled={detailLoadingId !== null && detailLoadingId !== u.id}
                            onClick={() => openUserDetail(u.id)}
                          >
                            {t('admin.users.list.viewBtn')}
                          </Button>
                          <Link
                            to={`/admin/users/${encodeURIComponent(u.id)}`}
                            className="btn btn-outline btn-sm"
                          >
                            {t('admin.users.list.profileLinkBtn')}
                          </Link>
                          {showVerifyAction ? (
                            <Button
                              variant="primary"
                              size="sm"
                              onClick={(e) => openVerifyModal(u, e.currentTarget)}
                            >
                              {t('admin.users.list.verifyActionBtn')}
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
        title={
          selectedUser
            ? t('admin.users.list.modalTitleWithName', { name: selectedUser.name })
            : t('admin.users.list.modalTitleFallback')
        }
        onClose={() => !actionBusy && setSelectedUser(null)}
        footer={
          selectedUser ? (
            <>
              <Link
                to={`/admin/users/${encodeURIComponent(selectedUser.id)}`}
                className="btn btn-outline btn-sm"
              >
                {t('admin.users.list.fullProfileBtn')}
              </Link>
              <Button
                variant="secondary"
                onClick={() => setSelectedUser(null)}
                disabled={actionBusy}
              >
                {t('common.close')}
              </Button>
              {selectedUser.status === 'active' ? (
                <Button variant="destructive" loading={actionBusy} onClick={handleSuspend}>
                  {t('admin.users.list.lockBtn')}
                </Button>
              ) : selectedUser.status === 'suspended' ? (
                <Button loading={actionBusy} onClick={handleReactivate}>
                  {t('admin.users.list.unlockBtn')}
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
              <strong>{t('admin.users.list.modalRoleLabel')}</strong>
              <Badge tone={selectedUser.role === 'admin' ? 'ink' : 'neutral'}>
                {selectedUser.role === 'admin'
                  ? t('admin.users.list.compactRoleAdmin')
                  : t('admin.users.list.compactRoleUser')}
              </Badge>
              <Badge tone={isAccountVerified(selectedUser) ? 'ink' : 'neutral'}>
                {isAccountVerified(selectedUser)
                  ? t('admin.users.list.verifiedOnly')
                  : t('admin.users.list.unverifiedOnly')}
              </Badge>
            </div>
            <div className="text-sm tabular-nums">
              <strong>{t('admin.users.list.modalRegsLabel')}</strong> {selectedUser.registration_count}
              {selectedUser.pending_application_count !== undefined
                ? t('admin.users.list.modalPendingSuffix', {
                    count: selectedUser.pending_application_count,
                  })
                : ''}
              {selectedUser.speaker_submission_count !== undefined
                ? t('admin.users.list.modalSpeakerSuffix', {
                    count: selectedUser.speaker_submission_count,
                  })
                : ''}
            </div>
            {selectedUser.status === 'deactivated' ? (
              <Alert tone="info">
                {t('admin.users.list.modalDeactivatedBefore')}
                {selectedUser.deactivated_at
                  ? t('admin.users.list.modalDeactivatedAt', {
                      time: formatEventDateTime(selectedUser.deactivated_at, locale),
                    })
                  : ''}
                {selectedUser.status_reason
                  ? t('admin.users.list.modalDeactivatedReason', {
                      reason: selectedUser.status_reason,
                    })
                  : ''}
                .
              </Alert>
            ) : selectedUser.status === 'suspended' ? (
              <Alert tone="destructive">
                {t('admin.users.list.modalSuspendedPrefix')}
                {selectedUser.status_reason ? `: ${selectedUser.status_reason}` : '.'}
              </Alert>
            ) : (
              <TextareaField
                id="suspend-reason"
                label={t('admin.users.list.suspendReasonLabel')}
                required
                placeholder={t('admin.users.list.suspendReasonPlaceholder')}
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
