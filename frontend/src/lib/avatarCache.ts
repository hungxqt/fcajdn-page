import { clearSession, getAccessToken } from './storage';
import type { AvatarView } from '../types/api';

const MAX_CONCURRENT_AVATAR_FETCHES = 4;
const MAX_CACHE_ENTRIES = 200;
const AVATAR_UPLOAD_ATTEMPT_KEY = 'eventhub_avatar_upload_attempt';
const UUID_V4_PATTERN =
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

type UnauthorizedCallback = () => void;
let onUnauthorizedCallback: UnauthorizedCallback | null = null;

export function setAvatarUnauthorizedHandler(cb: UnauthorizedCallback | null): void {
  onUnauthorizedCallback = cb;
}

interface CacheEntry {
  blobUrl: string;
  avatarId: string;
  sessionKey: string;
  userKey: string | null;
}

interface InFlightEntry {
  promise: Promise<string | null>;
  controller: AbortController;
  waiters: number;
  cancelled: boolean;
}

interface QueueItem {
  cacheKey: string;
  avatarId: string;
  url: string;
  sessionKey: string;
  token: string;
  userKey: string | null;
  entry: InFlightEntry;
  resolve: (url: string | null) => void;
}

const sessionKeyMap = new Map<string, string>();
let nextSessionSeq = 0;
let activeSessionKey: string | null = null;

const blobCache = new Map<string, CacheEntry>();
const failedKeys = new Set<string>();
const inFlightMap = new Map<string, InFlightEntry>();
const latestAvatarByUser = new Map<string, string>();
const pendingQueue: QueueItem[] = [];
let activeFetches = 0;

function getSessionKeyForToken(token: string): string {
  let key = sessionKeyMap.get(token);
  if (!key) {
    nextSessionSeq += 1;
    key = `s${nextSessionSeq}`;
    sessionKeyMap.set(token, key);
  }
  return key;
}

function makeCacheKey(sessionKey: string, avatarId: string): string {
  return `${sessionKey}::${avatarId}`;
}

function parseUserKeyFromAvatarUrl(url: string): string | null {
  const match = /^\/api\/v1\/users\/([^/]+)\/avatar\/[^/?#]+/.exec(url);
  return match ? match[1] : null;
}

export function isSafeSameOriginApiUrl(url: string): boolean {
  if (!url || !url.startsWith('/api/') || url.startsWith('//') || url.includes('\\')) {
    return false;
  }
  try {
    const parsed = new URL(url, 'https://same-origin.local');
    return parsed.origin === 'https://same-origin.local' && parsed.pathname.startsWith('/api/');
  } catch {
    return false;
  }
}

function safeRevokeObjectUrl(url: string): void {
  try {
    if (typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
      URL.revokeObjectURL(url);
    }
  } catch {
    // Ignore revoke failures in constrained environments.
  }
}

function deleteCacheEntry(cacheKey: string): void {
  const entry = blobCache.get(cacheKey);
  if (entry) {
    blobCache.delete(cacheKey);
    safeRevokeObjectUrl(entry.blobUrl);
  }
}

function ensureActiveSession(token: string | null): string | null {
  if (!token) {
    if (activeSessionKey !== null) {
      clearAvatarCache();
    }
    return null;
  }
  const sessionKey = getSessionKeyForToken(token);
  if (activeSessionKey !== null && activeSessionKey !== sessionKey) {
    clearAvatarCache();
  }
  activeSessionKey = sessionKey;
  return sessionKey;
}

function evictIfOverCapacity(): void {
  while (blobCache.size >= MAX_CACHE_ENTRIES) {
    const oldestKey = blobCache.keys().next().value;
    if (!oldestKey) break;
    deleteCacheEntry(oldestKey);
  }
}

function pumpQueue(): void {
  while (activeFetches < MAX_CONCURRENT_AVATAR_FETCHES && pendingQueue.length > 0) {
    const item = pendingQueue.shift()!;
    if (item.entry.cancelled || item.entry.waiters <= 0) {
      inFlightMap.delete(item.cacheKey);
      item.resolve(null);
      continue;
    }

    activeFetches += 1;
    void executeAvatarFetch(item).finally(() => {
      activeFetches = Math.max(0, activeFetches - 1);
      pumpQueue();
    });
  }
}

async function executeAvatarFetch(item: QueueItem): Promise<void> {
  const { cacheKey, avatarId, url, sessionKey, token, userKey, entry, resolve } = item;
  try {
    if (entry.cancelled || activeSessionKey !== sessionKey) {
      resolve(null);
      return;
    }

    const res = await fetch(url, {
      method: 'GET',
      headers: {
        Authorization: `Bearer ${token}`,
      },
      signal: entry.controller.signal,
    });

    if (entry.cancelled || activeSessionKey !== sessionKey) {
      resolve(null);
      return;
    }

    if (res.status === 401) {
      failedKeys.add(cacheKey);
      clearSession();
      clearAvatarCache();
      onUnauthorizedCallback?.();
      resolve(null);
      return;
    }

    if (!res.ok) {
      failedKeys.add(cacheKey);
      resolve(null);
      return;
    }

    const contentType = res.headers?.get?.('content-type')?.toLowerCase() ?? '';
    if (contentType && !contentType.startsWith('image/') && contentType !== 'application/octet-stream') {
      failedKeys.add(cacheKey);
      resolve(null);
      return;
    }

    const blob = await res.blob();
    if (entry.cancelled || activeSessionKey !== sessionKey) {
      resolve(null);
      return;
    }

    if (!blob || blob.size <= 0) {
      failedKeys.add(cacheKey);
      resolve(null);
      return;
    }

    if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') {
      failedKeys.add(cacheKey);
      resolve(null);
      return;
    }

    const blobUrl = URL.createObjectURL(blob);
    if (entry.cancelled || activeSessionKey !== sessionKey) {
      safeRevokeObjectUrl(blobUrl);
      resolve(null);
      return;
    }

    evictIfOverCapacity();
    blobCache.set(cacheKey, { blobUrl, avatarId, sessionKey, userKey });
    resolve(blobUrl);
  } catch (err) {
    if (!(err instanceof DOMException && err.name === 'AbortError')) {
      failedKeys.add(cacheKey);
    }
    resolve(null);
  } finally {
    inFlightMap.delete(cacheKey);
  }
}

export function getCachedAvatarBlobUrl(avatarId: string): string | null {
  const sessionKey = ensureActiveSession(getAccessToken());
  if (!sessionKey) return null;
  const cacheKey = makeCacheKey(sessionKey, avatarId);
  if (failedKeys.has(cacheKey)) return null;
  const cached = blobCache.get(cacheKey);
  if (!cached) return null;
  // Refresh LRU order
  blobCache.delete(cacheKey);
  blobCache.set(cacheKey, cached);
  return cached.blobUrl;
}

export function revokeAvatarCacheEntry(avatarId: string): void {
  for (const [key, entry] of Array.from(blobCache.entries())) {
    if (entry.avatarId === avatarId) {
      deleteCacheEntry(key);
    }
  }
  for (const key of Array.from(failedKeys.values())) {
    if (key.endsWith(`::${avatarId}`)) {
      failedKeys.delete(key);
    }
  }
  const inFlightKeys = Array.from(inFlightMap.keys()).filter((k) => k.endsWith(`::${avatarId}`));
  for (const key of inFlightKeys) {
    const inFlight = inFlightMap.get(key);
    if (inFlight) {
      inFlight.cancelled = true;
      inFlight.controller.abort();
      inFlightMap.delete(key);
    }
  }
}

export function revokeUserPreviousAvatar(
  previousAvatarId: string | null | undefined,
  nextAvatarId: string | null | undefined,
): void {
  if (previousAvatarId && previousAvatarId !== nextAvatarId) {
    revokeAvatarCacheEntry(previousAvatarId);
  }
}

export function markAvatarLoadFailed(avatarId: string): void {
  const token = getAccessToken();
  const sessionKey = token ? getSessionKeyForToken(token) : activeSessionKey;
  if (sessionKey) {
    const cacheKey = makeCacheKey(sessionKey, avatarId);
    failedKeys.add(cacheKey);
    deleteCacheEntry(cacheKey);
  } else {
    revokeAvatarCacheEntry(avatarId);
  }
}

export function clearAvatarCache(): void {
  for (const item of pendingQueue.splice(0, pendingQueue.length)) {
    item.entry.cancelled = true;
    item.entry.controller.abort();
    item.resolve(null);
  }
  for (const entry of inFlightMap.values()) {
    entry.cancelled = true;
    entry.controller.abort();
  }
  inFlightMap.clear();
  for (const key of Array.from(blobCache.keys())) {
    deleteCacheEntry(key);
  }
  failedKeys.clear();
  latestAvatarByUser.clear();
  activeSessionKey = null;
}

export function acquireAvatarBlobUrl(
  avatar: Pick<AvatarView, 'id' | 'url'>,
  options?: { userId?: string },
): { promise: Promise<string | null>; cancel: () => void } {
  const token = getAccessToken();
  const sessionKey = ensureActiveSession(token);
  if (!token || !sessionKey) {
    return { promise: Promise.resolve(null), cancel: () => {} };
  }

  if (!isSafeSameOriginApiUrl(avatar.url)) {
    return { promise: Promise.resolve(null), cancel: () => {} };
  }

  const userKey = options?.userId ?? parseUserKeyFromAvatarUrl(avatar.url);
  if (userKey) {
    const scopedUserKey = `${sessionKey}::${userKey}`;
    const prevAvatarId = latestAvatarByUser.get(scopedUserKey);
    if (prevAvatarId && prevAvatarId !== avatar.id) {
      revokeAvatarCacheEntry(prevAvatarId);
    }
    latestAvatarByUser.set(scopedUserKey, avatar.id);
  }

  const cacheKey = makeCacheKey(sessionKey, avatar.id);
  if (failedKeys.has(cacheKey)) {
    return { promise: Promise.resolve(null), cancel: () => {} };
  }

  const cached = blobCache.get(cacheKey);
  if (cached) {
    blobCache.delete(cacheKey);
    blobCache.set(cacheKey, cached);
    return { promise: Promise.resolve(cached.blobUrl), cancel: () => {} };
  }

  let inFlight = inFlightMap.get(cacheKey);
  let shouldPump = false;
  if (!inFlight) {
    const controller = new AbortController();
    let resolveFn: (url: string | null) => void = () => {};
    const promise = new Promise<string | null>((resolve) => {
      resolveFn = resolve;
    });

    inFlight = {
      promise,
      controller,
      waiters: 0,
      cancelled: false,
    };
    inFlightMap.set(cacheKey, inFlight);

    pendingQueue.push({
      cacheKey,
      avatarId: avatar.id,
      url: avatar.url,
      sessionKey,
      token,
      userKey,
      entry: inFlight,
      resolve: resolveFn,
    });
    shouldPump = true;
  }

  inFlight.waiters += 1;
  if (shouldPump) {
    pumpQueue();
  }
  let released = false;
  const cancel = () => {
    if (released) return;
    released = true;
    if (!inFlight) return;
    inFlight.waiters = Math.max(0, inFlight.waiters - 1);
    if (inFlight.waiters === 0 && inFlightMap.get(cacheKey) === inFlight) {
      inFlight.cancelled = true;
      inFlight.controller.abort();
      inFlightMap.delete(cacheKey);
    }
  };

  return { promise: inFlight.promise, cancel };
}

export function generateUploadAttemptId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

interface StoredAttemptRecord {
  attemptId: string;
  userId?: string;
}

export function savePendingAvatarAttempt(attemptId: string, userId?: string): void {
  if (!UUID_V4_PATTERN.test(attemptId)) return;
  try {
    const payload: StoredAttemptRecord = userId ? { attemptId, userId } : { attemptId };
    window.sessionStorage.setItem(AVATAR_UPLOAD_ATTEMPT_KEY, JSON.stringify(payload));
  } catch {
    // Ignore storage unavailability in restricted browsing contexts.
  }
}

export function loadPendingAvatarAttempt(userId?: string): string | null {
  try {
    const raw = window.sessionStorage.getItem(AVATAR_UPLOAD_ATTEMPT_KEY);
    if (!raw) return null;
    if (UUID_V4_PATTERN.test(raw)) {
      return raw;
    }
    const parsed = JSON.parse(raw) as Partial<StoredAttemptRecord> | null;
    if (!parsed || typeof parsed.attemptId !== 'string' || !UUID_V4_PATTERN.test(parsed.attemptId)) {
      clearPendingAvatarAttempt();
      return null;
    }
    if (userId && parsed.userId && parsed.userId !== userId) {
      return null;
    }
    return parsed.attemptId;
  } catch {
    return null;
  }
}

export function clearPendingAvatarAttempt(): void {
  try {
    window.sessionStorage.removeItem(AVATAR_UPLOAD_ATTEMPT_KEY);
  } catch {
    // Ignore storage unavailability.
  }
}
