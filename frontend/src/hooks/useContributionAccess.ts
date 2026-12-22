import { useEffect, useSyncExternalStore } from 'react';
import { useSafeAuthUser } from '../components/admin/useSafeAuthUser';
import { getContributionAccess } from '../lib/contributionsApi';
import type { AdminContributionAccessView } from '../types/api';

export type ContributionAccessStatus = 'idle' | 'loading' | 'ready' | 'failed';

interface AccessSnapshot {
  /** The admin the cached answer belongs to. */
  userId: string | null;
  status: ContributionAccessStatus;
  access: AdminContributionAccessView | null;
}

const IDLE: AccessSnapshot = { userId: null, status: 'idle', access: null };

let snapshot: AccessSnapshot = IDLE;
let inflight: Promise<void> | null = null;
const listeners = new Set<() => void>();

function publish(next: AccessSnapshot) {
  snapshot = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getSnapshot() {
  return snapshot;
}

/** Grants only what the response states explicitly; any other shape means no capability. */
function normalize(raw: unknown): AdminContributionAccessView {
  const value = (raw ?? {}) as Partial<AdminContributionAccessView>;
  const capabilities = Array.isArray(value.capabilities)
    ? value.capabilities.filter((c): c is string => typeof c === 'string')
    : [];
  return {
    capabilities,
    can_view: value.can_view === true,
    can_manage: value.can_manage === true,
    can_configure: value.can_configure === true,
  };
}

/** Forget the cached capabilities (sign-out, account switch, or a 403 that says they changed). */
export function clearContributionAccess(): void {
  inflight = null;
  if (snapshot !== IDLE) publish(IDLE);
}

/**
 * Loads `GET /api/v1/admin/contributions/access` once per session for the signed-in admin. The
 * answer is kept in a module cache until sign-out or another account signs in. A failed fetch
 * reports no capability, so capability-gated links stay hidden, and is retried on the next mount.
 */
export function ensureContributionAccess(userId: string): Promise<void> {
  if (snapshot.userId === userId && snapshot.status === 'ready') return Promise.resolve();
  if (inflight && snapshot.userId === userId) return inflight;
  publish({ userId, status: 'loading', access: null });
  // Through `Promise.resolve()` so that a synchronous failure still lands in the failure branch:
  // the admin navigation must never break because this optional request failed.
  const request = Promise.resolve()
    .then(() => getContributionAccess())
    .then(
      (access) => {
        if (snapshot.userId === userId) publish({ userId, status: 'ready', access: normalize(access) });
      },
      () => {
        if (snapshot.userId === userId) publish({ userId, status: 'failed', access: null });
      },
    )
    .finally(() => {
      if (inflight === request) inflight = null;
    });
  inflight = request;
  return request;
}

export function resetContributionAccessForTests(): void {
  snapshot = IDLE;
  inflight = null;
  listeners.clear();
}

export interface ContributionAccess {
  status: ContributionAccessStatus;
  access: AdminContributionAccessView | null;
  /** The admin holds at least one `contributions.*` capability. */
  hasAny: boolean;
  canView: boolean;
  canManage: boolean;
  canConfigure: boolean;
}

export function useContributionAccess(): ContributionAccess {
  const user = useSafeAuthUser();
  const adminId = user?.role === 'admin' ? user.id : null;
  const current = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);

  useEffect(() => {
    if (adminId === null) {
      clearContributionAccess();
      return;
    }
    if (snapshot.userId !== adminId || snapshot.status === 'failed' || snapshot.status === 'idle') {
      void ensureContributionAccess(adminId);
    }
  }, [adminId]);

  const access = adminId !== null && current.userId === adminId ? current.access : null;
  const status: ContributionAccessStatus =
    adminId !== null && current.userId === adminId ? current.status : 'idle';
  return {
    status,
    access,
    hasAny: Boolean(access && access.capabilities.length > 0),
    canView: access?.can_view === true,
    canManage: access?.can_manage === true,
    canConfigure: access?.can_configure === true,
  };
}
