import { useCallback, useEffect, useRef, useState } from 'react';
import { useAuth } from '../../../context/AuthContext';
import { useEventStream } from '../../../hooks/useEventStream';
import { ApiError, apiFetch } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../../lib/errors';
import { hasMinSearchTermLength } from '../../../lib/search';
import { validateVerifyReason } from '../../../lib/accountVerification';
import type { AdminUserDetailView, AdminUserView, AdminVerificationFilter,
  AdminVerifyAccountResult, ListResponse, UserRole, UserStatus } from '../../../types/api';

export type UserSortValue = '-created_at' | 'created_at' | 'email';
export function useAdminUsers() {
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
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);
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
    async (signal?: AbortSignal, silent = false) => {
      const reqId = ++reqSeqRef.current;
      const mutationAtStart = mutationSeqRef.current;
      await Promise.resolve();
      if (signal?.aborted || reqId !== reqSeqRef.current) return;
      const skipSpinner = silent && resultRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setLoadErrorMsg(null);
      }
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
        setLoadErrorMsg(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (
          signal?.aborted ||
          reqId !== reqSeqRef.current ||
          mutationAtStart !== mutationSeqRef.current
        ) {
          return;
        }
        if (!skipSpinner) setLoadErrorMsg(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && reqId === reqSeqRef.current && !skipSpinner) {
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

  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: ['admin:users'],
    onEvent: () => void loadUsers(undefined, true),
    onResync: () => void loadUsers(undefined, true),
  });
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
      setSuspendErr('Enter a reason for suspending the account.');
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
        `Changed role for ${updated.name} to ${updated.role === 'admin' ? 'Admin' : 'User'}.`,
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
      setActionSuccessMsg(`Verified account for ${updated.name} (${updated.email}).`);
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
  return {
    currentUser, qInput, setQInput, role, setRole, status, setStatus, verification,
    setVerification, sort, setSort, page, setPage, result, loading, loadErrorMsg,
    actionErrorMsg, actionSuccessMsg, roleBusyUserId, selectedUser, setSelectedUser,
    detailLoadingId, suspendReason, setSuspendReason, suspendErr, actionBusy,
    verifyTarget, verifyReason, setVerifyReason, verifyReasonErr, setVerifyReasonErr,
    verifySubmitErr, verifyBusy, headingRef, openUserDetail, handleSuspend,
    handleReactivate, handleRoleChange, openVerifyModal, closeVerifyModal, handleConfirmVerify,
    isViewerActiveAdmin,
  };
}

export type AdminUsersModel = ReturnType<typeof useAdminUsers>;
