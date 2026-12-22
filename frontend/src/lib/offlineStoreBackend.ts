/**
 * Storage backends of the offline check-in store (ADR-multi-account 3.10.2, revision 4 A15).
 *
 * Browsers use IndexedDB. Tests inject the Map-based backend, because jsdom has no IndexedDB and
 * the stack takes no new packages; several instances can share one Map to simulate a restart.
 * There is no in-memory fallback here: when IndexedDB is missing or fails, every write rejects
 * with `OfflineStorageUnavailableError` and reads find nothing.
 *
 * Reads never create a database: a page that only checks whether offline data exists leaves no
 * database behind. The legacy v1 database is opened without a schema, so it is never created or
 * upgraded from this bundle.
 */

export const OFFLINE_V2_DB_NAME = 'eventhub-offline-check-in-v2';
export const OFFLINE_V2_DB_VERSION = 1;
export const OFFLINE_V2_STORE_NAMES = [
  'keys',
  'rosters',
  'pending',
  'quarantine',
  'owner_state',
  'meta',
] as const;

export type OfflineStoreName = (typeof OFFLINE_V2_STORE_NAMES)[number];

/** IndexedDB is missing, refused to open, or failed a write (quota, private mode, corruption). */
export class OfflineStorageUnavailableError extends Error {
  constructor(message = 'This device cannot store offline check-ins.', options?: { cause?: unknown }) {
    super(message, options);
    this.name = 'OfflineStorageUnavailableError';
  }
}

export function isOfflineStorageUnavailableError(err: unknown): err is OfflineStorageUnavailableError {
  return err instanceof OfflineStorageUnavailableError;
}

export interface OfflineStoreEntry<T> {
  key: string;
  value: T;
}

/** The operations of one transaction. */
export interface OfflineStoreTransaction<S extends string = OfflineStoreName> {
  get<T>(store: S, key: string): Promise<T | undefined>;
  put(store: S, key: string, value: unknown): Promise<void>;
  delete(store: S, key: string): Promise<void>;
  /** Entries whose key starts with `prefix` (all entries without one), in key order. */
  list<T>(store: S, prefix?: string): Promise<Array<OfflineStoreEntry<T>>>;
}

export interface OfflineStoreBackend<S extends string = OfflineStoreName>
  extends OfflineStoreTransaction<S> {
  /**
   * Runs `fn` in one read-write transaction over `stores`, so it can re-read a value before it
   * writes it. `fn` may await only this transaction's own calls (IndexedDB commits a transaction
   * as soon as nothing is pending); nothing is written when `fn` throws.
   */
  transaction<R>(stores: readonly S[], fn: (tx: OfflineStoreTransaction<S>) => Promise<R>): Promise<R>;
  /** True when the database exists. Checking creates nothing. */
  exists(): Promise<boolean>;
  /** Deletes the whole database (used for the legacy v1 database only). */
  destroy(): Promise<void>;
}

// ---------------------------------------------------------------------------------------------
// IndexedDB
// ---------------------------------------------------------------------------------------------

export interface IndexedDbBackendOptions<S extends string> {
  name: string;
  /** Version and stores created by the first write; `null` opens an existing database only. */
  schema: { version: number; stores: readonly S[] } | null;
}

function requestResult<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error('IndexedDB request failed.'));
  });
}

function listIn<T>(objectStore: IDBObjectStore, prefix?: string): Promise<Array<OfflineStoreEntry<T>>> {
  const range = prefix ? IDBKeyRange.bound(prefix, `${prefix}\uffff`) : undefined;
  return Promise.all([
    requestResult(objectStore.getAllKeys(range)),
    requestResult(objectStore.getAll(range)),
  ]).then(([keys, values]) =>
    keys.map((key, index) => ({ key: String(key), value: values[index] as T })),
  );
}

export function createIndexedDbBackend<S extends string>(
  options: IndexedDbBackendOptions<S>,
): OfflineStoreBackend<S> {
  const { name, schema } = options;
  let database: IDBDatabase | null = null;
  let opening: Promise<IDBDatabase | null> | null = null;

  const factory = (): IDBFactory | null => (typeof indexedDB === 'undefined' ? null : indexedDB);

  function openOnce(create: boolean): Promise<IDBDatabase | null> {
    const idb = factory();
    if (!idb) {
      return create ? Promise.reject(new OfflineStorageUnavailableError()) : Promise.resolve(null);
    }
    return new Promise<IDBDatabase | null>((resolve, reject) => {
      let request: IDBOpenDBRequest;
      let missing = false;
      try {
        request = create && schema ? idb.open(name, schema.version) : idb.open(name);
      } catch (err) {
        if (create) reject(new OfflineStorageUnavailableError(undefined, { cause: err }));
        else resolve(null);
        return;
      }
      request.onupgradeneeded = (event) => {
        if (!create || !schema || event.oldVersion !== 0) {
          // A read must not create the database, and this bundle never upgrades one.
          missing = event.oldVersion === 0;
          request.transaction?.abort();
          return;
        }
        const upgrading = request.result;
        for (const store of schema.stores) {
          if (!upgrading.objectStoreNames.contains(store)) upgrading.createObjectStore(store);
        }
      };
      request.onsuccess = () => {
        const opened = request.result;
        // A newer version elsewhere wants to upgrade: let it, and reopen on the next call.
        opened.onversionchange = () => {
          opened.close();
          if (database === opened) database = null;
        };
        opened.onclose = () => {
          if (database === opened) database = null;
        };
        database = opened;
        resolve(opened);
      };
      request.onerror = () => {
        if (missing || !create) resolve(null);
        else reject(new OfflineStorageUnavailableError(undefined, { cause: request.error }));
      };
    });
  }

  async function getDatabase(create: boolean): Promise<IDBDatabase | null> {
    if (database) return database;
    if (opening) {
      const found = await opening;
      if (found || !create) return found;
    }
    const attempt = openOnce(create);
    opening = attempt;
    try {
      return await attempt;
    } finally {
      if (opening === attempt) opening = null;
    }
  }

  function run<R>(
    db: IDBDatabase,
    stores: readonly S[],
    mode: IDBTransactionMode,
    fn: (tx: OfflineStoreTransaction<S>) => Promise<R>,
  ): Promise<R> {
    return new Promise<R>((resolve, reject) => {
      let tx: IDBTransaction;
      try {
        tx = db.transaction(stores as unknown as string[], mode);
      } catch (err) {
        reject(new OfflineStorageUnavailableError(undefined, { cause: err }));
        return;
      }
      let outcome: { ok: true; value: R } | { ok: false; error: unknown } | null = null;
      const api: OfflineStoreTransaction<S> = {
        get: <T,>(store: S, key: string) =>
          requestResult(tx.objectStore(store).get(key)) as Promise<T | undefined>,
        put: (store: S, key: string, value: unknown) =>
          requestResult(tx.objectStore(store).put(value, key)).then(() => undefined),
        delete: (store: S, key: string) =>
          requestResult(tx.objectStore(store).delete(key)).then(() => undefined),
        list: <T,>(store: S, prefix?: string) => listIn<T>(tx.objectStore(store), prefix),
      };
      let work: Promise<R>;
      try {
        work = fn(api);
      } catch (err) {
        work = Promise.reject(err);
      }
      work.then(
        (value) => {
          outcome = { ok: true, value };
        },
        (error: unknown) => {
          outcome = { ok: false, error };
          try {
            tx.abort();
          } catch {
            // Already finished.
          }
        },
      );
      tx.oncomplete = () => {
        if (outcome?.ok) resolve(outcome.value);
        else if (outcome) reject(outcome.error);
        else reject(new Error('The offline store transaction finished before its work did.'));
      };
      tx.onabort = () => {
        if (outcome && !outcome.ok) reject(outcome.error);
        else reject(new OfflineStorageUnavailableError(undefined, { cause: tx.error }));
      };
    });
  }

  return {
    async get<T>(store: S, key: string): Promise<T | undefined> {
      const db = await getDatabase(false);
      if (!db) return undefined;
      return run(db, [store], 'readonly', (tx) => tx.get<T>(store, key));
    },
    async put(store: S, key: string, value: unknown): Promise<void> {
      const db = await getDatabase(true);
      if (!db) throw new OfflineStorageUnavailableError();
      await run(db, [store], 'readwrite', (tx) => tx.put(store, key, value));
    },
    async delete(store: S, key: string): Promise<void> {
      const db = await getDatabase(false);
      if (!db) return;
      await run(db, [store], 'readwrite', (tx) => tx.delete(store, key));
    },
    async list<T>(store: S, prefix?: string): Promise<Array<OfflineStoreEntry<T>>> {
      const db = await getDatabase(false);
      if (!db) return [];
      return run(db, [store], 'readonly', (tx) => tx.list<T>(store, prefix));
    },
    async transaction<R>(
      stores: readonly S[],
      fn: (tx: OfflineStoreTransaction<S>) => Promise<R>,
    ): Promise<R> {
      const db = await getDatabase(true);
      if (!db) throw new OfflineStorageUnavailableError();
      return run(db, stores, 'readwrite', fn);
    },
    async exists(): Promise<boolean> {
      return (await getDatabase(false)) !== null;
    },
    async destroy(): Promise<void> {
      database?.close();
      database = null;
      const idb = factory();
      if (!idb) return;
      await new Promise<void>((resolve) => {
        const request = idb.deleteDatabase(name);
        request.onsuccess = () => resolve();
        request.onerror = () => resolve();
        // Another tab still holds the database: the browser deletes it once that tab closes it.
        request.onblocked = () => resolve();
      });
    },
  };
}

// ---------------------------------------------------------------------------------------------
// Map backend (tests only)
// ---------------------------------------------------------------------------------------------

/** Shared state of Map backends; pass the same Map to several backends to simulate a restart. */
export type MemoryOfflineStoreData = Map<string, Map<string, unknown>>;

const memoryLocks = new WeakMap<MemoryOfflineStoreData, Promise<void>>();

function withMemoryLock<R>(data: MemoryOfflineStoreData, run: () => Promise<R>): Promise<R> {
  const previous = memoryLocks.get(data) ?? Promise.resolve();
  const next = previous.then(run, run);
  memoryLocks.set(
    data,
    next.then(
      () => undefined,
      () => undefined,
    ),
  );
  return next;
}

/**
 * For tests only: a backend over plain Maps with IndexedDB's transaction semantics (atomic,
 * serialized read-write transactions; reads outside a transaction see committed data).
 */
export function createMemoryOfflineStoreBackend<S extends string = OfflineStoreName>(
  data: MemoryOfflineStoreData = new Map(),
): OfflineStoreBackend<S> {
  const storeMap = (store: string): Map<string, unknown> => {
    let map = data.get(store);
    if (!map) {
      map = new Map();
      data.set(store, map);
    }
    return map;
  };
  const listCommitted = <T,>(store: string, prefix?: string): Array<OfflineStoreEntry<T>> =>
    Array.from(storeMap(store).entries())
      .filter(([key]) => !prefix || key.startsWith(prefix))
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([key, value]) => ({ key, value: value as T }));

  const runTransaction = <R,>(fn: (tx: OfflineStoreTransaction<S>) => Promise<R>): Promise<R> =>
    withMemoryLock(data, async () => {
      const writes = new Map<string, { store: string; key: string; value?: unknown; deleted: boolean }>();
      const slot = (store: string, key: string) => `${store}\u0000${key}`;
      const api: OfflineStoreTransaction<S> = {
        get: async <T,>(store: S, key: string) => {
          const pending = writes.get(slot(store, key));
          if (pending) return (pending.deleted ? undefined : pending.value) as T | undefined;
          return storeMap(store).get(key) as T | undefined;
        },
        put: async (store: S, key: string, value: unknown) => {
          writes.set(slot(store, key), { store, key, value, deleted: false });
        },
        delete: async (store: S, key: string) => {
          writes.set(slot(store, key), { store, key, deleted: true });
        },
        list: async <T,>(store: S, prefix?: string) => {
          const merged = new Map(listCommitted<T>(store, prefix).map((entry) => [entry.key, entry.value]));
          for (const write of writes.values()) {
            if (write.store !== store || (prefix && !write.key.startsWith(prefix))) continue;
            if (write.deleted) merged.delete(write.key);
            else merged.set(write.key, write.value as T);
          }
          return Array.from(merged.entries())
            .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
            .map(([key, value]) => ({ key, value }));
        },
      };
      const result = await fn(api);
      for (const write of writes.values()) {
        if (write.deleted) storeMap(write.store).delete(write.key);
        else storeMap(write.store).set(write.key, write.value);
      }
      return result;
    });

  return {
    get: async <T,>(store: S, key: string) => storeMap(store).get(key) as T | undefined,
    put: (store: S, key: string, value: unknown) => runTransaction((tx) => tx.put(store, key, value)),
    delete: (store: S, key: string) => runTransaction((tx) => tx.delete(store, key)),
    list: async <T,>(store: S, prefix?: string) => listCommitted<T>(store, prefix),
    transaction: <R,>(_stores: readonly S[], fn: (tx: OfflineStoreTransaction<S>) => Promise<R>) =>
      runTransaction(fn),
    exists: async () => Array.from(data.values()).some((map) => map.size > 0),
    destroy: async () => {
      data.clear();
    },
  };
}

// ---------------------------------------------------------------------------------------------
// The v2 backend of this page
// ---------------------------------------------------------------------------------------------

let v2Backend: OfflineStoreBackend | null = null;

/** IndexedDB `eventhub-offline-check-in-v2`, unless a test injected another backend. */
export function getOfflineStoreBackend(): OfflineStoreBackend {
  v2Backend ??= createIndexedDbBackend<OfflineStoreName>({
    name: OFFLINE_V2_DB_NAME,
    schema: { version: OFFLINE_V2_DB_VERSION, stores: OFFLINE_V2_STORE_NAMES },
  });
  return v2Backend;
}

/** Test helper: inject a backend (`null` restores IndexedDB). */
export function setOfflineStoreBackendForTests(backend: OfflineStoreBackend | null): void {
  v2Backend = backend;
}
