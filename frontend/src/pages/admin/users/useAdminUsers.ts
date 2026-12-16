import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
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
  const [searchParams, setSearchParams] = useSearchParams();
  const rawQuery = searchParams.get('q')?.trim() ?? '';
  const qParam = hasMinSearchTermLength(rawQuery) ? rawQuery : '';
  const roleParam = searchParams.get('role');
  const role = roleParam === 'admin' || roleParam === 'user' ? roleParam : 'all';
  const statusParam = searchParams.get('status');
  const status = statusParam === 'active' || statusParam === 'suspended' || statusParam === 'deactivated'
    ? statusParam : 'all';
  const verificationParam = searchParams.get('verification');
  const verification = verificationParam === 'verified' || verificationParam === 'unverified'
    ? verificationParam : 'all';
  const sortParam = searchParams.get('sort');
  const sort = sortParam === 'created_at' || sortParam === 'email' ? sortParam : '-created_at';
  const rawPage = Number(searchParams.get('page'));
  const page = Number.isSafeInteger(rawPage) && rawPage >= 1 ? rawPage : 1;
  const filterCount = Number(Boolean(qParam)) + Number(role !== 'all') +
    Number(status !== 'all') + Number(verification !== 'all') + Number(sort !== '-created_at');
  const requestKey = JSON.stringify([qParam, role, status, verification, sort, page]);
  const [draftQuery, setDraftQuery] = useState({ source: qParam, value: qParam });
  if (draftQuery.source !== qParam) setDraftQuery({ source: qParam, value: qParam });
  const qInput = draftQuery.source === qParam ? draftQuery.value : qParam;
  const setQInput = (value: string) => setDraftQuery({ source: qParam, value });

  const pageToFocus = useRef<number | null>(null);
  const updateParam = useCallback((key: string, value: string, replace = false) => {
    const next = new URLSearchParams(searchParams);
    if (key !== 'page') {
      pageToFocus.current = null;
      next.delete('page');
    }
    if (value) next.set(key, value);
    else next.delete(key);
    if (next.toString() !== searchParams.toString()) setSearchParams(next, { replace });
  }, [searchParams, setSearchParams]);
  const setRole = (value: UserRole | 'all') => updateParam('role', value === 'all' ? '' : value);
  const setStatus = (value: UserStatus | 'all') => updateParam('status', value === 'all' ? '' : value);
  const setVerification = (value: AdminVerificationFilter) => updateParam('verification', value === 'all' ? '' : value);
  const setSort = (value: UserSortValue) => updateParam('sort', value === '-created_at' ? '' : value);
  const searchTerm = qInput.trim();
  const appliedSearch = hasMinSearchTermLength(searchTerm) ? searchTerm : '';
  const applySearch = () => {
    if (appliedSearch !== qParam) updateParam('q', appliedSearch);
  };
  const clearFilters = () => {
    pageToFocus.current = null;
    setQInput('');
    const next = new URLSearchParams(searchParams);
    for (const key of ['q', 'role', 'status', 'verification', 'sort', 'page']) next.delete(key);
    setSearchParams(next);
  };

  const [storedResult, setResult] = useState<ListResponse<AdminUserView> | null>(null);
  const [loadedKey, setLoadedKey] = useState<string | null>(null);
  const result = loadedKey === requestKey ? storedResult : null;
  const [loadingCurrent, setLoading] = useState(true);
  const [loadFailure, setLoadFailure] = useState<{ key: string; message: string } | null>(null);
  const loadErrorMsg = loadFailure?.key === requestKey ? loadFailure.message : null;
  const loading = loadingCurrent || (loadedKey !== requestKey && !loadErrorMsg);
  const [refreshKey, setRefreshKey] = useState(0);
  const retryUsers = () => setRefreshKey((value) => value + 1);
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
  const mutationSeqRef = useRef(0);
  const headingRef = useRef<HTMLHeadingElement | null>(null);
  const setPage = (value: number) => {
    pageToFocus.current = value;
    headingRef.current?.focus({ preventScroll: true });
    updateParam('page', value > 1 ? String(value) : '');
  };
  useLayoutEffect(() => {
    if (pageToFocus.current !== page || loadErrorMsg) {
      pageToFocus.current = null;
      return;
    }
    if (!result?.data.length) return;
    pageToFocus.current = null;
    if (document.activeElement !== headingRef.current) return;
    const pagination = headingRef.current?.closest('[data-slot="admin-page"]')
      ?.querySelector<HTMLElement>('[aria-label^="Top pagination, page "]');
    pagination?.focus({ preventScroll: true });
    pagination?.scrollIntoView?.({ block: 'start' });
  }, [loadErrorMsg, page, result]);
  const verifyTriggerRef = useRef<HTMLButtonElement | null>(null);
  const [streamRevision, setStreamRevision] = useState(0);
  const loadedRequest = useRef<string | null>(null);
  const loadKey = JSON.stringify([requestKey, refreshKey]);

  useEffect(() => {
    if (appliedSearch === qParam) return;
    const timer = window.setTimeout(() => updateParam('q', appliedSearch), 300);
    return () => window.clearTimeout(timer);
  }, [appliedSearch, qParam, updateParam]);

  useLayoutEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const silent = loadedRequest.current === loadKey;
    if (!silent) loadedRequest.current = null;

    void Promise.resolve().then(async () => {
      if (signal.aborted) return;
      const mutationAtStart = mutationSeqRef.current;
      if (!silent) {
        setLoading(true);
        setLoadFailure(null);
      }
      try {
        const res = await apiFetch<ListResponse<AdminUserView>>('/api/v1/admin/users', {
          query: {
            q: qParam || undefined,
            role: role === 'all' ? undefined : role,
            status: status === 'all' ? undefined : status,
            verification: verification === 'all' ? undefined : verification,
            sort,
            page,
            page_size: 20,
          },
          signal,
        });
        if (signal.aborted || mutationAtStart !== mutationSeqRef.current) return;
        if (res.data.length === 0 && page > 1) {
          const clampedPage = Math.max(1, res.meta.total_pages);
          if (clampedPage < page) {
            updateParam('page', clampedPage > 1 ? String(clampedPage) : '', true);
            return;
          }
        }
        loadedRequest.current = loadKey;
        setLoadedKey(requestKey);
        setResult(res);
        setLoadFailure(null);
      } catch (err) {
        if (!signal.aborted && !silent && mutationAtStart === mutationSeqRef.current &&
            !(err instanceof DOMException && err.name === 'AbortError')) {
          setLoadFailure({ key: requestKey, message: getFriendlyErrorMessage(err) });
        }
      } finally {
        if (!signal.aborted && !silent) setLoading(false);
      }
    });

    return () => controller.abort();
  }, [qParam, role, status, verification, sort, page, requestKey, updateParam, loadKey, streamRevision]);

  const reloadFromStream = () => setStreamRevision((value) => value + 1);
  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: ['admin:users'],
    onEvent: reloadFromStream,
    onResync: reloadFromStream,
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
      retryUsers();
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
      retryUsers();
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
      retryUsers();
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
      retryUsers();
    } catch (err) {
      if (err instanceof ApiError && err.status === 403) {
        setVerifyTarget(null);
        setActionErrorMsg(getFriendlyErrorMessage(err));
        await refreshUser?.().catch(() => {});
        retryUsers();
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
    filterCount, applySearch, clearFilters, retryUsers,
    actionErrorMsg, actionSuccessMsg, roleBusyUserId, selectedUser, setSelectedUser,
    detailLoadingId, suspendReason, setSuspendReason, suspendErr, actionBusy,
    verifyTarget, verifyReason, setVerifyReason, verifyReasonErr, setVerifyReasonErr,
    verifySubmitErr, verifyBusy, headingRef, openUserDetail, handleSuspend,
    handleReactivate, handleRoleChange, openVerifyModal, closeVerifyModal, handleConfirmVerify,
    isViewerActiveAdmin,
  };
}

export type AdminUsersModel = ReturnType<typeof useAdminUsers>;
