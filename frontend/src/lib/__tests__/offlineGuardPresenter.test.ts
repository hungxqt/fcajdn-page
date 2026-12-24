import { afterEach, describe, expect, it, vi } from 'vitest';

/**
 * The guard of ADR-multi-account 3.10.5 (MA-T13-06) must still open after the connection drops:
 * its code loads while the browser is online, because nothing serves chunks offline.
 */
describe('warmOfflineCheckInGuard', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.resetModules();
  });

  it('loads the guard dialog code once while online, also when the host registers later', async () => {
    const { setOfflineCheckInGuardDialogLoader, warmOfflineCheckInGuard } = await import('../offlineGuardPresenter');
    const loader = vi.fn(() => Promise.resolve({}));

    warmOfflineCheckInGuard();
    expect(loader).not.toHaveBeenCalled();
    const unregister = setOfflineCheckInGuardDialogLoader(loader);
    expect(loader).toHaveBeenCalledTimes(1);
    warmOfflineCheckInGuard();
    expect(loader).toHaveBeenCalledTimes(1);
    unregister();
  });

  it('loads nothing while offline and loads on the next call once online', async () => {
    const { setOfflineCheckInGuardDialogLoader, warmOfflineCheckInGuard } = await import('../offlineGuardPresenter');
    const onLine = vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const loader = vi.fn(() => Promise.resolve({}));
    const unregister = setOfflineCheckInGuardDialogLoader(loader);

    warmOfflineCheckInGuard();
    expect(loader).not.toHaveBeenCalled();
    onLine.mockReturnValue(true);
    warmOfflineCheckInGuard();
    expect(loader).toHaveBeenCalledTimes(1);
    unregister();
  });
});
