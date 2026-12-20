import { useState } from 'react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { useAuth } from '../../context/AuthContext';
import { getFriendlyErrorMessage } from '../../lib/errors';

/**
 * Shown after a group request answered 409 `account_group_changed` twice, or when bootstrap
 * reports `out_of_sync`: the browser lost the token of its account list (ADR-multi-account 3.9.5).
 * "Start a new account list on this browser" (Regroup) keeps the current account signed in and
 * signs the other accounts of the lost list out; Regroup needs a signed-in account.
 */
export function AccountsOutOfSyncNotice() {
  const { user, regroupAccounts } = useAuth();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const regroup = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await regroupAccounts();
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Alert
      tone="warning"
      title="Your account list on this browser is out of sync"
      action={
        user ? (
          <Button type="button" size="sm" variant="secondary" loading={busy} onClick={() => void regroup()}>
            Start a new account list on this browser
          </Button>
        ) : undefined
      }
    >
      {user
        ? `This browser lost track of the accounts added to it. A new list keeps you signed in as ${user.name} and signs the other accounts out of this browser; you can add them again.`
        : 'This browser lost track of the accounts added to it. Sign in to start a new list.'}
      {error ? <span className="mt-2 block text-status-error-text">{error}</span> : null}
    </Alert>
  );
}
