import {
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type MutableRefObject,
  type ReactNode,
} from 'react';
import {
  UNSAFE_DataRouterContext,
  useBlocker,
  type Blocker,
  type BlockerFunction,
} from 'react-router-dom';
import { Button } from '../components/ui/Button';
import { Modal } from '../components/ui/Modal';

export interface UnsavedChangesGuardOptions {
  title?: string;
  description?: string;
}

function DataRouterBlockerBridge({
  whenRef,
  bypassRef,
  onBlockerChange,
}: {
  whenRef: MutableRefObject<boolean>;
  bypassRef: MutableRefObject<boolean>;
  onBlockerChange: (blocker: Blocker | null) => void;
}) {
  const shouldBlock = useCallback<BlockerFunction>(
    () => !bypassRef.current && whenRef.current,
    [bypassRef, whenRef],
  );
  const blocker = useBlocker(shouldBlock);

  useEffect(() => {
    onBlockerChange(blocker);
  }, [blocker, onBlockerChange]);

  useEffect(() => () => onBlockerChange(null), [onBlockerChange]);

  return null;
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
