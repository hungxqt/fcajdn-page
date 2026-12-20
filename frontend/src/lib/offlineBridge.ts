/**
 * The page's link to offline check-in v2 (ADR-multi-account 3.10). The store, sync, legacy move
 * and guard load on demand, and only on a device that holds offline data (or once a page loaded
 * the store), so pages of visitors without offline data carry none of that code.
 */
import type { BootstrapAuthResult } from './csrf';
import { warmOfflineCheckInGuard } from './offlineGuardPresenter';
import { offlineDataMayExist } from './offlineStoreProbe';
import { registerSessionEndHandler, type AccountOperationInfo } from './requestIdentity';

type StoreModule = typeof import('./offlineCheckInStore');
type SyncModule = typeof import('./offlineSync');

let storeLoaded = false;

export function loadOfflineStore(): Promise<StoreModule> {
  return import('./offlineCheckInStore').then((module) => {
    storeLoaded = true;
    // This device may hold offline data: the guard must still open after the connection drops.
    warmOfflineCheckInGuard();
    return module;
  });
}

function loadOfflineSync(): Promise<SyncModule> {
  return import('./offlineSync');
}

/** The store, when this device may hold offline data; `null` otherwise. */
export async function offlineStoreIfAny(): Promise<StoreModule | null> {
  if (storeLoaded || (await offlineDataMayExist())) return loadOfflineStore();
  return null;
}

function isOnline(): boolean {
  return typeof navigator === 'undefined' || navigator.onLine !== false;
}

/** INV-17: every roster not owned by `activeOwner` goes (`null`: every roster). */
export async function purgeRostersNotOwnedBy(activeOwner: string | null): Promise<void> {
  const store = await offlineStoreIfAny();
  if (store) await store.purgeRostersNotOwnedBy(activeOwner);
}

/** The active owner's pending check-ins sync from any page while online (ADR 3.10.5). */
export async function syncOfflineCheckInsWhenOnline(): Promise<void> {
  if (!isOnline() || !(await offlineStoreIfAny())) return;
  const sync = await loadOfflineSync();
  await sync.syncOwnPendingCheckIns();
}

/**
 * After a bootstrap was applied: the first one of a page load runs the legacy v1 move (ADR
 * 3.10.6); every one that shows a signed-in owner syncs that owner's records while online, and
 * the first also fetches the server deadlines of quarantined records (A13).
 */
export function afterOfflineBootstrap(
  boot: BootstrapAuthResult,
  options: { firstOfPage: boolean; signedIn: boolean },
): void {
  void (async () => {
    if (!(await offlineStoreIfAny())) return;
    if (options.firstOfPage) {
      const legacy = await import('./offlineLegacyMove');
      await legacy.runLegacyMoveAfterBootstrap(boot).catch(() => undefined);
    }
    if (!options.signedIn) return;
    await syncOfflineCheckInsWhenOnline().catch(() => undefined);
    if (options.firstOfPage && isOnline()) {
      const sync = await loadOfflineSync();
      await sync.refreshQuarantineDeadlines().catch(() => undefined);
    }
  })().catch(() => undefined);
}

/**
 * The guard before account operations (registered by AuthContext): the legacy move and the
 * own-records dialog, loaded only where offline data may exist.
 */
export async function offlineAccountOperationGuard(info: AccountOperationInfo): Promise<boolean> {
  if (!(await offlineStoreIfAny())) return true;
  const guard = await import('./offlineCheckInGuard');
  return guard.offlineCheckInGuard(info);
}

/** At page start, and every minute: the store's own checks (retention, rosters) and the `online` trigger. */
export function startOfflineLifecycle(intervalMs = 60_000): () => void {
  const maintain = () => {
    void offlineStoreIfAny()
      .then((store) => store?.runOfflineStoreMaintenance())
      .catch(() => undefined);
  };
  maintain();
  const timer = setInterval(maintain, intervalMs);
  if (typeof window === 'undefined') return () => clearInterval(timer);
  const onOnline = () => {
    void syncOfflineCheckInsWhenOnline().catch(() => undefined);
  };
  window.addEventListener('online', onOnline);
  return () => {
    clearInterval(timer);
    window.removeEventListener('online', onOnline);
  };
}

// A session that ended takes every roster with it (ADR 3.10.4, replacing the v1 wipe of D12).
// Pending check-ins are not touched (3.10.3).
registerSessionEndHandler(() => purgeRostersNotOwnedBy(null));
