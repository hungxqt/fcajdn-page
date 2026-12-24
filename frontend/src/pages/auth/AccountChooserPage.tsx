import { useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { LoaderCircle } from 'lucide-react';
import { AccountIdentity } from '../../components/auth/AccountIdentity';
import { AccountsOutOfSyncNotice } from '../../components/auth/AccountsOutOfSyncNotice';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { useAuth } from '../../context/AuthContext';
import { isAccountGroupChanged } from '../../lib/accountsApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { readNextParam, withNextParam } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { AccountMemberView } from '../../types/api';

const rowButtonClass =
  'ui-m-0 ui-flex w-full ui-items-center ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-3 text-left font-sans text-text-default outline-hidden transition-colors duration-instant hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover disabled:cursor-not-allowed disabled:opacity-50 motion-reduce:transition-none';

/**
 * The account chooser (ADR-multi-account 3.9.5): shown after "Sign out" when other accounts stay
 * signed in on this browser, and when a signed-in page meets that state. A ready account switches
 * at once; one that needs a sign-in opens "Verify it's you".
 */
export function AccountChooserPage() {
  useDocumentTitle('Choose an account');
  const {
    user,
    accounts,
    accountsOutOfSync,
    refreshAccounts,
    switchAccount,
    requestAccountVerification,
    switchingAccountId,
  } = useAuth();
  const [searchParams] = useSearchParams();
  const next = readNextParam(searchParams);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(async () => {
      if (!active) return;
      try {
        await refreshAccounts();
        if (active) setLoadError(null);
      } catch (err) {
        // A list that answered 409 twice is out of sync: the notice says so.
        if (active && !isAccountGroupChanged(err)) setLoadError(getFriendlyErrorMessage(err));
      } finally {
        if (active) setLoading(false);
      }
    });
    return () => {
      active = false;
    };
  }, [refreshAccounts]);

  const choose = (member: AccountMemberView) => {
    if (member.state === 'ready') {
      void switchAccount(member, { fromPath: next ?? '/' });
    } else if (member.state === 'reauth_required') {
      requestAccountVerification(member, { fromPath: next ?? '/' });
    }
  };

  const members = (accounts?.accounts ?? []).filter((member) => member.id !== null);

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Choose an account</h1>
        <p className="page-subtitle">
          {user
            ? `You are signed in as ${user.name}. Choose an account to switch to.`
            : 'Choose an account to continue. These accounts are still signed in on this browser.'}
        </p>

        {accountsOutOfSync ? (
          <div className="mt-6">
            <AccountsOutOfSyncNotice />
          </div>
        ) : null}

        <div className="mt-6">
          {loading && members.length === 0 ? (
            <LoadingState label="Loading accounts…" />
          ) : loadError && members.length === 0 ? (
            <Alert tone="destructive" title="Could not load the accounts on this browser">
              {loadError}
            </Alert>
          ) : members.length === 0 ? (
            accountsOutOfSync ? null : (
              <p className="ui-m-0 text-sm text-text-muted">No other accounts are signed in on this browser.</p>
            )
          ) : (
            <ul aria-label="Accounts on this browser" className="ui-m-0 ui-flex list-none ui-flex-col ui-gap-2 p-0">
              {members.map((member) => {
                const busy = switchingAccountId === member.id;
                return (
                  <li key={member.id}>
                    <button
                      type="button"
                      className={rowButtonClass}
                      disabled={member.active || member.state === 'unavailable' || switchingAccountId !== null}
                      aria-busy={busy || undefined}
                      onClick={() => choose(member)}
                    >
                      <AccountIdentity member={member} avatar={member.active ? (user?.avatar ?? null) : null} />
                      {busy ? (
                        <LoaderCircle aria-hidden="true" className="size-5 shrink-0 animate-spin motion-reduce:animate-none" />
                      ) : null}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </div>

        <div className="mt-6 ui-flex ui-flex-col ui-gap-2">
          <Button asChild variant="secondary">
            <Link to={withNextParam('/accounts/add', next)}>Add another account</Link>
          </Button>
          {user ? null : (
            <Button asChild variant="outline">
              <Link to={withNextParam('/login', next)}>Use another account</Link>
            </Button>
          )}
          <Link to="/accounts" className="mt-2 text-center text-sm text-text-muted underline">
            Manage accounts
          </Link>
        </div>
      </Card>
    </div>
  );
}
