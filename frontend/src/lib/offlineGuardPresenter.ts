/**
 * Where the offline check-in guard (ADR-multi-account 3.10.5) shows its dialog: the guard logic
 * loads on demand, while `OfflineCheckInGuardHost` (inside `AuthProvider`) registers here.
 */
import type { OwnPendingSummary } from './offlineCheckInStore';

export type OfflineGuardOperation = 'switch' | 'sign_out' | 'sign_out_all_accounts' | 'sign_out_all_devices';

export interface OfflineGuardRequest {
  operation: OfflineGuardOperation;
  ownerPid: string;
  summary: OwnPendingSummary;
}

/** Resolves `true` to go ahead with the operation, `false` to cancel it. */
export type OfflineGuardPresenter = (request: OfflineGuardRequest) => Promise<boolean>;

let presenter: OfflineGuardPresenter | null = null;

export function setOfflineCheckInGuardPresenter(next: OfflineGuardPresenter | null): () => void {
  presenter = next;
  return () => {
    if (presenter === next) presenter = null;
  };
}

export function getOfflineCheckInGuardPresenter(): OfflineGuardPresenter | null {
  return presenter;
}

let dialogLoader: (() => Promise<unknown>) | null = null;
let warmWanted = false;
let warming: Promise<unknown> | null = null;

/** Registered by `OfflineCheckInGuardHost`: loads the dialog's code. */
export function setOfflineCheckInGuardDialogLoader(next: (() => Promise<unknown>) | null): () => void {
  dialogLoader = next;
  if (next && warmWanted) warmOfflineCheckInGuard();
  return () => {
    if (dialogLoader === next) dialogLoader = null;
  };
}

/**
 * Loads the guard's code (logic and dialog) once, while the browser is online. There is no
 * service worker, so code that never loaded cannot load after the connection drops; a device that
 * can record check-ins offline loads it early, so the guard still opens offline.
 */
export function warmOfflineCheckInGuard(): void {
  warmWanted = true;
  if (warming || !dialogLoader) return;
  if (typeof navigator !== 'undefined' && navigator.onLine === false) return;
  warming = Promise.all([import('./offlineCheckInGuard'), dialogLoader()]).catch(() => {
    warming = null;
  });
}
