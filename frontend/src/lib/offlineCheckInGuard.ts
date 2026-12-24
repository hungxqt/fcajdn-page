/**
 * The guard before account operations (ADR-multi-account 3.10.5, 3.10.6; spec 3.5).
 *
 * - Every account operation first runs the legacy v1 move after a fresh bootstrap.
 * - Switch and every sign-out (Logout Current, Logout All Accounts, Logout All Devices, removing
 *   the active account, and Logout Current with the flag off) show the active account's own
 *   pending check-ins, and only those, with the option sets of ADR 3.10.5. Other accounts'
 *   records are never listed or counted (R2), and no account operation deletes one (3.10.3).
 * - The dialog is rendered by `OfflineCheckInGuardHost` (inside `AuthProvider`); it reads
 *   IndexedDB only, so it also works with `multi_account_enabled` off.
 */
import { getOfflineOwner, getOwnPendingSummary } from './offlineCheckInStore';
import { getOfflineCheckInGuardPresenter, type OfflineGuardOperation } from './offlineGuardPresenter';
import { runLegacyMoveWithFreshBootstrap } from './offlineLegacyMove';
import type { AccountOperationInfo } from './requestIdentity';

export type { OfflineGuardOperation, OfflineGuardRequest } from './offlineGuardPresenter';

function guardedOperation(info: AccountOperationInfo): OfflineGuardOperation | null {
  switch (info.operation) {
    case 'switch':
    case 'sign_out':
    case 'sign_out_all_accounts':
    case 'sign_out_all_devices':
      return info.operation;
    case 'remove':
      // Removing the active account signs this tab out of it.
      return info.activeAccount === true ? 'sign_out' : null;
    default:
      return null;
  }
}

/** Registered through `registerBeforeAccountOperation` (AuthContext, via `offlineBridge`). */
export async function offlineCheckInGuard(info: AccountOperationInfo): Promise<boolean> {
  await runLegacyMoveWithFreshBootstrap().catch(() => undefined);
  const operation = guardedOperation(info);
  if (!operation) return true;
  const ownerPid = getOfflineOwner();
  if (!ownerPid) return true;
  const summary = await getOwnPendingSummary();
  const presenter = getOfflineCheckInGuardPresenter();
  // Nothing to lose: no dialog. Without a dialog host the operation also goes ahead, because no
  // account operation deletes a pending check-in.
  if (summary.count === 0 || !presenter) return true;
  return presenter({ operation, ownerPid, summary });
}
