import { useEffect, useState, useSyncExternalStore } from 'react';
import { getAccountContextSnapshot, subscribeAccountContext } from '@/lib/accountContext';
import { formatEventDateTime } from '@/lib/format';
import { offlineStoreIfAny } from '@/lib/offlineBridge';
import type { OwnPendingSummary } from '@/lib/offlineCheckInStore';

/**
 * The active account's own pending offline check-ins (count and earliest deadline), and never
 * another account's (ADR-multi-account 3.10.5, R2). `null` until read, and on devices without
 * offline data (the store is not even loaded there).
 */
export function useOwnPendingCheckIns(eventId?: string): OwnPendingSummary | null {
  const identity = useSyncExternalStore(subscribeAccountContext, getAccountContextSnapshot, getAccountContextSnapshot);
  const key = `${identity.current ?? ''}|${identity.mode}|${eventId ?? ''}`;
  const [state, setState] = useState<{ key: string; summary: OwnPendingSummary } | null>(null);

  useEffect(() => {
    let active = true;
    let unsubscribe = () => undefined as void;
    void offlineStoreIfAny().then((store) => {
      if (!active || !store) return;
      const load = () => {
        void store.getOwnPendingSummary(eventId).then((summary) => {
          if (!active) return;
          setState((previous) =>
            previous &&
            previous.key === key &&
            previous.summary.count === summary.count &&
            previous.summary.syncClosesAt === summary.syncClosesAt
              ? previous
              : { key, summary },
          );
        });
      };
      load();
      unsubscribe = store.subscribeOfflineCheckIns(load);
    });
    return () => {
      active = false;
      unsubscribe();
    };
  }, [eventId, key]);

  return state?.key === key ? state.summary : null;
}

/** "N check-ins recorded offline are waiting to sync (until <deadline>)". */
export function pendingCheckInsNotice(count: number, deadline: string | null): string {
  const noun = count === 1 ? 'check-in' : 'check-ins';
  const verb = count === 1 ? 'is' : 'are';
  return `${count} ${noun} recorded offline ${verb} waiting to sync${
    deadline ? ` (until ${formatEventDateTime(deadline)})` : ''
  }.`;
}
