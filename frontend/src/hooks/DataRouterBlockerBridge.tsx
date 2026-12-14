import {
  useCallback,
  useEffect,
  type MutableRefObject,
} from 'react';
import {
  useBlocker,
  type Blocker,
  type BlockerFunction,
} from 'react-router-dom';

export interface DataRouterBlockerBridgeProps {
  whenRef: MutableRefObject<boolean>;
  bypassRef: MutableRefObject<boolean>;
  onBlockerChange: (blocker: Blocker | null) => void;
}

/**
 * Bridges React Router's data-router `useBlocker` hook to `useUnsavedChangesGuard`
 * without violating fast-refresh single-component export constraints.
 */
export function DataRouterBlockerBridge({
  whenRef,
  bypassRef,
  onBlockerChange,
}: DataRouterBlockerBridgeProps) {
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
