import { useEffect, useState } from 'react';
import { Lightbulb, X } from 'lucide-react';
import { Button } from './Button';
import { useOptionalAuth } from '@/context/AuthContext';
import { dismissMyUiHint, getMyUiHints } from '@/lib/api';

let cachedDismissedKeys: Set<string> | null = null;
let cachedForUserId: string | null = null;

export interface ContextHintBannerProps {
  hintKey: string;
  title: string;
  description: string;
}

/**
 * Context-aware onboarding hint persisted server-side via `/api/v1/me/ui-hints`.
 * Falls back silently to non-persistent dismiss for unauthenticated visitors.
 */
export function ContextHintBanner({ hintKey, title, description }: ContextHintBannerProps) {
  const auth = useOptionalAuth();
  const userId = auth?.user?.id ?? null;

  const [dismissed, setDismissed] = useState<boolean>(() =>
    Boolean(userId && cachedForUserId === userId && cachedDismissedKeys?.has(hintKey)),
  );
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!userId) {
      cachedForUserId = null;
      cachedDismissedKeys = null;
      void Promise.resolve().then(() => setDismissed(false));
      return;
    }
    if (cachedForUserId === userId && cachedDismissedKeys) {
      const alreadyDismissed = cachedDismissedKeys.has(hintKey);
      void Promise.resolve().then(() => setDismissed(alreadyDismissed));
      return;
    }
    const controller = new AbortController();
    getMyUiHints(controller.signal)
      .then((res) => {
        if (controller.signal.aborted || !res || !Array.isArray(res.dismissed_keys)) return;
        cachedForUserId = userId;
        cachedDismissedKeys = new Set(res.dismissed_keys);
        setDismissed(cachedDismissedKeys.has(hintKey));
      })
      .catch(() => undefined);
    return () => controller.abort();
  }, [hintKey, userId]);

  if (dismissed) return null;

  const handleDismiss = async () => {
    setDismissed(true);
    if (!userId) return;
    setBusy(true);
    try {
      const res = await dismissMyUiHint(hintKey);
      cachedForUserId = userId;
      cachedDismissedKeys = new Set(res.dismissed_keys);
    } catch {
      // Best-effort hint dismissal; keep hidden in current UI session.
    } finally {
      setBusy(false);
    }
  };

  return (
    <aside
      aria-label={title}
      data-slot="context-hint-banner"
      className="flex items-start justify-between gap-3 rounded-md border border-dashed border-border-default bg-surface-muted p-4 text-sm text-text-default"
    >
      <div className="flex items-start gap-3 min-w-0">
        <Lightbulb className="mt-0.5 size-ext-16 shrink-0 text-text-muted" aria-hidden="true" />
        <div className="min-w-0">
          <div className="font-semibold text-text-strong">{title}</div>
          <p className="m-0 mt-1 text-text-muted">{description}</p>
        </div>
      </div>
      <Button
        type="button"
        variant="secondary"
        size="sm"
        aria-label={`Dismiss tip: ${title}`}
        disabled={busy}
        onClick={() => void handleDismiss()}
      >
        <X className="size-ext-16" aria-hidden="true" />
        Dismiss
      </Button>
    </aside>
  );
}
