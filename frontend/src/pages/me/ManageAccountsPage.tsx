import { useEffect, useState } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { AccountIdentity } from '../../components/auth/AccountIdentity';
import { AccountsOutOfSyncNotice } from '../../components/auth/AccountsOutOfSyncNotice';
import { AccountFrame } from '../../components/me/AccountFrame';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { ConfirmDialog } from '../../components/ui/ConfirmDialog';
import { LoadingState } from '../../components/ui/Feedback';
import { toast } from '../../components/ui/shadcn/toast';
import { useAuth } from '../../context/AuthContext';
import { isAccountGroupChanged, isSwitchBlockedByLimit, memberReauthLabel } from '../../lib/accountsApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { AccountMemberView } from '../../types/api';

/**
 * Manage accounts (ADR-multi-account 3.9.5): the accounts signed in on this browser, with
 * switch, sign in again, remove and "Sign out of all accounts on this browser". It works in
 * chooser state too, so it lives outside `/me/profile`.
 */
export function ManageAccountsPage() {
  useDocumentTitle('Manage accounts');
  const {
    user,
    accounts,
    accountsOutOfSync,
    refreshAccounts,
    switchAccount,
    requestAccountVerification,
    removeAccount,
    logoutAllAccounts,
    switchingAccountId,
  } = useAuth();
  const navigate = useNavigate();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [removeTarget, setRemoveTarget] = useState<AccountMemberView | null>(null);
  const [removing, setRemoving] = useState(false);
  const [signingOutAll, setSigningOutAll] = useState(false);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(async () => {
      if (!active) return;
      try {
        await refreshAccounts();
      } catch (err) {
        // A list that answered 409 twice is out of sync: the notice says so and offers Regroup.
        if (active && !isAccountGroupChanged(err)) setError(getFriendlyErrorMessage(err));
      } finally {
        if (active) setLoading(false);
      }
    });
    return () => {
      active = false;
    };
  }, [refreshAccounts]);

  const list = accounts?.accounts ?? [];
  const limitBlocksSwitch = isSwitchBlockedByLimit(accounts);
  const busy = switchingAccountId !== null || removing || signingOutAll;

  const confirmRemove = async () => {
    const target = removeTarget;
    if (!target || removing) return;
    setRemoving(true);
    setError(null);
    try {
      const result = await removeAccount(target);
      setRemoveTarget(null);
      if (result) toast.success(`${target.user.name} was removed from this browser.`);
    } catch (err) {
      setRemoveTarget(null);
      // Out of sync after a second 409: the notice explains it and offers a new list.
      if (!isAccountGroupChanged(err)) setError(getFriendlyErrorMessage(err));
    } finally {
      setRemoving(false);
    }
  };

  const signOutAll = async () => {
    if (signingOutAll) return;
    setSigningOutAll(true);
    setError(null);
    try {
      const result = await logoutAllAccounts();
      if (result === 'signed_out') navigate('/events');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSigningOutAll(false);
    }
  };

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-col ui-gap-6">
        <header className="ui-flex ui-flex-wrap ui-items-end ui-justify-between ui-gap-4">
          <div>
            <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">
              Manage accounts
            </h1>
            <p className="ui-m-0 ui-mt-2 text-sm text-text-muted">
              Accounts signed in on this browser. Each account keeps its own sign-in, and switching
              between them does not sign any of them out.
            </p>
          </div>
          <Button asChild variant="secondary" size="sm">
            <Link to="/accounts/add">Add another account</Link>
          </Button>
        </header>

        {accountsOutOfSync ? <AccountsOutOfSyncNotice /> : null}
        {error ? (
          <Alert tone="destructive" title="That did not work">
            {error}
          </Alert>
        ) : null}
        {limitBlocksSwitch ? (
          <Alert tone="info">Remove an account to switch. This browser already holds the most accounts it can.</Alert>
        ) : null}

        <Card className="ui-flex ui-flex-col ui-gap-3">
          {loading && list.length === 0 ? (
            <LoadingState label="Loading accounts…" />
          ) : list.length === 0 ? (
            // A signed-in list always holds the active account: empty means it did not load.
            <p className="ui-m-0 text-sm text-text-muted">
              {accountsOutOfSync || error
                ? 'The accounts on this browser could not be listed.'
                : 'No accounts are signed in on this browser.'}
            </p>
          ) : (
            <ul aria-label="Accounts on this browser" className="ui-m-0 ui-flex list-none ui-flex-col ui-gap-3 p-0">
              {list.map((member) => (
                <li
                  key={member.id ?? `active-${member.user.id}`}
                  className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 rounded-md border border-solid border-border-hairline p-3"
                >
                  <AccountIdentity member={member} avatar={member.active ? (user?.avatar ?? null) : null} />
                  <div className="ui-flex ui-flex-wrap ui-gap-2">
                    {!member.active && member.id !== null && member.state === 'ready' ? (
                      <Button
                        type="button"
                        size="sm"
                        variant="secondary"
                        loading={switchingAccountId === member.id}
                        disabled={busy || limitBlocksSwitch}
                        aria-label={`Switch to ${member.user.name}`}
                        onClick={() => void switchAccount(member, { fromPath: '/' })}
                      >
                        Switch
                      </Button>
                    ) : null}
                    {member.id !== null && member.state === 'reauth_required' ? (
                      <Button
                        type="button"
                        size="sm"
                        variant="secondary"
                        disabled={busy}
                        aria-label={`${memberReauthLabel(member)}: ${member.user.name}`}
                        onClick={() => requestAccountVerification(member, { fromPath: '/' })}
                      >
                        {memberReauthLabel(member)}
                      </Button>
                    ) : null}
                    {member.id !== null ? (
                      <Button
                        type="button"
                        size="sm"
                        variant="destructive-outline"
                        disabled={busy}
                        aria-label={`Remove ${member.user.name}`}
                        onClick={() => setRemoveTarget(member)}
                      >
                        Remove
                      </Button>
                    ) : null}
                  </div>
                </li>
              ))}
            </ul>
          )}
        </Card>

        <Card className="ui-flex ui-flex-col ui-gap-3">
          <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
            Sign out of all accounts on this browser
          </h2>
          <p className="ui-m-0 text-sm text-text-muted">
            Signs every account above out of this browser. To end the sessions of one account on
            all your devices, use Sign out of all devices in its security settings.
          </p>
          <div>
            <Button
              type="button"
              variant="destructive-outline"
              loading={signingOutAll}
              disabled={busy && !signingOutAll}
              onClick={() => void signOutAll()}
            >
              Sign out of all accounts on this browser
            </Button>
          </div>
        </Card>
      </div>

      <ConfirmDialog
        open={removeTarget !== null}
        destructive
        busy={removing}
        title={removeTarget ? `Remove ${removeTarget.user.name} from this browser?` : 'Remove account?'}
        description={
          removeTarget
            ? `${removeTarget.user.name} is signed out on this browser. You can add the account again later.${removeTarget.active ? ' This is the account you are using now.' : ''}`
            : ''
        }
        confirmLabel="Remove"
        cancelLabel="Keep"
        onConfirm={() => void confirmRemove()}
        onCancel={() => setRemoveTarget(null)}
      />
    </AccountFrame>
  );
}
