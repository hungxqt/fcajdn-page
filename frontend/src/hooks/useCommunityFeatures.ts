import { useEffect, useSyncExternalStore } from 'react';
import { useLocation } from 'react-router-dom';
import { getContributionsConfig } from '../lib/contributionsApi';
import type { ContributionsConfigView } from '../types/api';

/** A failed config fetch is retried by the first navigation this long after the failure. */
export const COMMUNITY_CONFIG_RETRY_MS = 60_000;

export type CommunityConfigStatus = 'idle' | 'loading' | 'ready' | 'failed';

interface CommunityConfigSnapshot {
  status: CommunityConfigStatus;
  config: ContributionsConfigView | null;
}

const IDLE: CommunityConfigSnapshot = { status: 'idle', config: null };

let snapshot: CommunityConfigSnapshot = IDLE;
let failedAt: number | null = null;
let inflight: Promise<void> | null = null;
const listeners = new Set<() => void>();

function publish(next: CommunityConfigSnapshot) {
  snapshot = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getSnapshot() {
  return snapshot;
}

/**
 * Loads `/api/v1/community/contributions/config` once per app session. A successful response is
 * kept for the session. A failure (network error, 429, 5xx or anything else) reports the
 * leaderboard as disabled and records the time; the first call 60 s or more later fetches again.
 */
export function ensureCommunityConfig(now: number = Date.now()): Promise<void> {
  if (snapshot.status === 'ready') return Promise.resolve();
  if (inflight) return inflight;
  if (snapshot.status === 'failed' && failedAt !== null && now - failedAt < COMMUNITY_CONFIG_RETRY_MS) {
    return Promise.resolve();
  }
  publish({ status: 'loading', config: null });
  inflight = getContributionsConfig()
    .then(
      (config) => {
        failedAt = null;
        publish({ status: 'ready', config });
      },
      () => {
        failedAt = Date.now();
        publish({ status: 'failed', config: null });
      },
    )
    .finally(() => {
      inflight = null;
    });
  return inflight;
}

export function resetCommunityFeaturesForTests(): void {
  snapshot = IDLE;
  failedAt = null;
  inflight = null;
  listeners.clear();
}

export interface CommunityFeatures {
  status: CommunityConfigStatus;
  config: ContributionsConfigView | null;
  /** True only after a successful config response that reports the switch on. */
  leaderboardEnabled: boolean;
}

export function useCommunityFeatures(): CommunityFeatures {
  const { key } = useLocation();
  const current = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);

  useEffect(() => {
    void ensureCommunityConfig();
  }, [key]);

  return {
    status: current.status,
    config: current.config,
    leaderboardEnabled: current.config?.leaderboard_enabled === true,
  };
}
