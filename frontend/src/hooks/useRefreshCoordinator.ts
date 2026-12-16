import { useEffect, useState } from 'react';
import { RefreshCoordinator } from '../lib/refreshCoordinator';

export function useRefreshCoordinator(): RefreshCoordinator {
  const [coordinator] = useState(() => new RefreshCoordinator());

  useEffect(() => {
    coordinator.resetDisposed();
    return () => {
      coordinator.dispose();
    };
  }, [coordinator]);

  return coordinator;
}
