import { Suspense, useEffect, useRef, useState } from 'react';
import { lazyNamed } from '@/lib/lazyRoute';
import {
  setOfflineCheckInGuardDialogLoader,
  setOfflineCheckInGuardPresenter,
  type OfflineGuardRequest,
} from '@/lib/offlineGuardPresenter';

const loadOfflineCheckInGuardDialog = () => import('./OfflineCheckInGuardDialog');
const OfflineCheckInGuardDialog = lazyNamed(loadOfflineCheckInGuardDialog, 'OfflineCheckInGuardDialog');

interface PendingGuard {
  request: OfflineGuardRequest;
  resolve: (proceed: boolean) => void;
}

/** Renders the offline check-in guard (ADR-multi-account 3.10.5) when an account operation asks. */
export function OfflineCheckInGuardHost() {
  const [pending, setPending] = useState<PendingGuard | null>(null);
  const pendingRef = useRef<PendingGuard | null>(null);

  useEffect(() => {
    const unregisterLoader = setOfflineCheckInGuardDialogLoader(loadOfflineCheckInGuardDialog);
    const unregister = setOfflineCheckInGuardPresenter(
      (request) =>
        new Promise<boolean>((resolve) => {
          // One guard at a time: an older question is answered "cancel".
          pendingRef.current?.resolve(false);
          const next = { request, resolve };
          pendingRef.current = next;
          setPending(next);
        }),
    );
    return () => {
      unregister();
      unregisterLoader();
      pendingRef.current?.resolve(false);
      pendingRef.current = null;
    };
  }, []);

  if (!pending) return null;
  return (
    <Suspense fallback={null}>
      <OfflineCheckInGuardDialog
        key={pending.request.operation}
        request={pending.request}
        onResolve={(proceed) => {
          if (pendingRef.current === pending) pendingRef.current = null;
          setPending(null);
          pending.resolve(proceed);
        }}
      />
    </Suspense>
  );
}
