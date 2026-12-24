/**
 * Whether this device holds offline check-in data at all, checked without loading the offline
 * store (it loads on demand) and without creating a database. Most visitors never had offline
 * data, so every page can ask cheaply.
 */

/** The v2 store and the legacy v1 database (ADR-multi-account 3.10.2, 3.10.6). */
const OFFLINE_DATABASE_NAMES = ['eventhub-offline-check-in-v2', 'eventhub-offline-check-in'] as const;

let override: boolean | null = null;

function databaseExists(name: string): Promise<boolean> {
  if (typeof indexedDB === 'undefined') return Promise.resolve(false);
  return new Promise<boolean>((resolve) => {
    let request: IDBOpenDBRequest;
    try {
      request = indexedDB.open(name);
    } catch {
      resolve(false);
      return;
    }
    // Missing: abort, so asking never creates it.
    request.onupgradeneeded = () => request.transaction?.abort();
    request.onsuccess = () => {
      request.result.close();
      resolve(true);
    };
    request.onerror = () => resolve(false);
  });
}

/** True when an offline check-in database exists on this device. */
export async function offlineDataMayExist(): Promise<boolean> {
  if (override !== null) return override;
  for (const name of OFFLINE_DATABASE_NAMES) {
    if (await databaseExists(name)) return true;
  }
  return false;
}

/** Test helper: an injected store backend counts as existing data (`null` asks IndexedDB again). */
export function setOfflineProbeOverrideForTests(value: boolean | null): void {
  override = value;
}
