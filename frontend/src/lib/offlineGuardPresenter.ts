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
