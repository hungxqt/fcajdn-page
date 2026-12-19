import {
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from 'react';
import {
  UNSAFE_DataRouterContext,
  type Blocker,
} from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Modal } from '../components/ui/Modal';
import { DataRouterBlockerBridge } from './DataRouterBlockerBridge';

export interface UnsavedChangesGuardOptions {
  title?: string;
  description?: string;
}

interface RegisteredGuard {
  bypassRef: { current: boolean };
}

/** Guards of this tab whose form currently has unsaved changes (ADR-multi-account 3.9.3). */
const activeGuards = new Set<RegisteredGuard>();

/** True while any mounted form of this tab has unsaved changes that are not bypassed. */
export function hasActiveUnsavedChanges(): boolean {
  for (const guard of activeGuards) {
    if (!guard.bypassRef.current) return true;
  }
  return false;
}

/**
 * Lets the next navigation or reload through every guard of this tab, without the
 * `beforeunload` prompt or the in-app blocker ("Reload as <B>" in the transition overlay).
 */
export function bypassAllUnsavedChanges(): void {
  for (const guard of activeGuards) {
    guard.bypassRef.current = true;
  }
}

/**
 * Guards a form against accidental tab close (`beforeunload`) and in-app React Router navigation
 * (`useBlocker` when mounted inside a Data Router such as `createBrowserRouter` / `createMemoryRouter`).
 * Safely falls back to `beforeunload`-only under legacy `<MemoryRouter>` unit tests.
 */
export function useUnsavedChangesGuard(
  when: boolean,
  options?: UnsavedChangesGuardOptions,
): { dialog: ReactNode; bypassNextNavigation: () => void } {
  const dataRouterContext = useContext(UNSAFE_DataRouterContext);
  const hasDataRouter = dataRouterContext !== null;
  const [blocker, setBlocker] = useState<Blocker | null>(null);
  const stayButtonRef = useRef<HTMLButtonElement | null>(null);
  const whenRef = useRef(when);
  const bypassRef = useRef(false);

  useEffect(() => {
    whenRef.current = when;
    if (!when) {
      bypassRef.current = false;
    }
  }, [when]);

  useEffect(() => {
    if (!when) return undefined;
    const guard: RegisteredGuard = { bypassRef };
    activeGuards.add(guard);
    return () => {
      activeGuards.delete(guard);
    };
  }, [when]);

  const bypassNextNavigation = useCallback(() => {
    bypassRef.current = true;
  }, []);

  useEffect(() => {
    if (!when || typeof window === 'undefined') return undefined;
    const handleBeforeUnload = (event: BeforeUnloadEvent) => {
      if (bypassRef.current) return;
      event.preventDefault();
      event.returnValue = '';
    };
    window.addEventListener('beforeunload', handleBeforeUnload);
    return () => {
      window.removeEventListener('beforeunload', handleBeforeUnload);
    };
  }, [when]);

  const title = options?.title ?? 'Leave without saving?';
  const description =
    options?.description ??
    'You have unsaved changes on this page. Leaving now will discard them.';
  const isBlocked = Boolean(hasDataRouter && blocker?.state === 'blocked');

  const dialog = (
    <>
      {hasDataRouter ? (
        <DataRouterBlockerBridge
          whenRef={whenRef}
          bypassRef={bypassRef}
          onBlockerChange={setBlocker}
        />
      ) : null}
      <Modal
        open={isBlocked}
        size="sm"
        title={title}
        initialFocusRef={stayButtonRef}
        onClose={() => blocker?.reset?.()}
        footer={
          <>
            <Button
              ref={stayButtonRef}
              type="button"
              variant="secondary"
              onClick={() => blocker?.reset?.()}
            >
              Stay on page
            </Button>
            <Button
              type="button"
              variant="destructive"
              onClick={() => blocker?.proceed?.()}
            >
              Leave page
            </Button>
          </>
        }
      >
        <p className="ui-m-0 text-sm text-text-muted">{description}</p>
      </Modal>
    </>
  );

  return { dialog, bypassNextNavigation };
}
