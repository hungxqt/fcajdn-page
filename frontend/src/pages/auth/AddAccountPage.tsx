import { useCallback, useEffect, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { AccountIdentity } from '../../components/auth/AccountIdentity';
import { AccountsOutOfSyncNotice } from '../../components/auth/AccountsOutOfSyncNotice';
import { LoginForm } from '../../components/auth/LoginForm';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { useAuth } from '../../context/AuthContext';
import { isAccountGroupChanged } from '../../lib/accountsApi';
import { ApiError } from '../../lib/api';
import { getFriendlyErrorMessage, getOAuthErrorMessage } from '../../lib/errors';
import { forgetGoogleReauthTarget, readGoogleReauthTarget } from '../../lib/googleReauthTarget';
import { readNextParam } from '../../lib/redirect';
import { useDocumentTitle } from '../../lib/useDocumentTitle';

const GROUP_CHANGED_NOTICE =
  'The list of accounts on this browser changed while you were signing in. Try again.';

/** `oauth_error` values this page answers with more than a message. */
const HANDLED_OAUTH_ERRORS = new Set(['account_reauth_required', 'account_group_changed']);

/**
 * Add another account (ADR-multi-account 3.9.5): the sign-in form in add mode. Also the landing
 * of a Google sign-in that needs its second factor (`?mfa=pending&next=`) or that the server
 * refused (`?oauth_error=`, with `account_id` when an admin or event-staff account must verify
 * itself first, A4).
 */
export function AddAccountPage() {
  useDocumentTitle('Add another account');
  const { user, refreshAccounts, requestAccountVerification, accounts, accountsOutOfSync } = useAuth();
  const [searchParams, setSearchParams] = useSearchParams();
  const next = readNextParam(searchParams);
  const fromPath = next ?? '/';
  const [landing] = useState(() => {
    const mfaPending = searchParams.get('mfa') === 'pending';
    return {
      mfaPending,
      oauthError: searchParams.get('oauth_error'),
      accountId: searchParams.get('account_id'),
      reauthAccountId: mfaPending ? readGoogleReauthTarget() : null,
    };
  });
  const [notice, setNotice] = useState<string | null>(null);
  const [limitReached, setLimitReached] = useState(landing.oauthError === 'account_limit_reached');

  /** Opens "Verify it's you" for a member named by the server (A4). */
  const openVerificationFor = useCallback(
    async (accountId: string) => {
      try {
        const list = await refreshAccounts();
        const member = list?.accounts.find((account) => account.id === accountId) ?? null;
        if (member) {
          requestAccountVerification(member, { fromPath });
          return;
        }
        setNotice('That account is no longer on this browser’s list of accounts.');
      } catch (err) {
        setNotice(getFriendlyErrorMessage(err));
      }
    },
    [fromPath, refreshAccounts, requestAccountVerification],
  );

  /** 409 `account_group_changed`: one more look at the list, then the out-of-sync notice (MA-T9-09). */
  const handleGroupChanged = useCallback(async () => {
    try {
      await refreshAccounts();
      setNotice(GROUP_CHANGED_NOTICE);
    } catch (err) {
      // A second 409 marks the list out of sync; the notice below offers a new list.
      setNotice(isAccountGroupChanged(err) ? null : getFriendlyErrorMessage(err));
    }
  }, [refreshAccounts]);

  // The landing parameters are read once; the address bar keeps only `next`.
  useEffect(() => {
    if (landing.mfaPending) forgetGoogleReauthTarget();
    if (!landing.mfaPending && !landing.oauthError && !landing.accountId) return;
    const params = new URLSearchParams(searchParams);
    params.delete('mfa');
    params.delete('oauth_error');
    params.delete('account_id');
    setSearchParams(params, { replace: true });
    // Only on the landing render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (!active) return;
      if (landing.oauthError === 'account_reauth_required' && landing.accountId) {
        void openVerificationFor(landing.accountId);
      } else if (landing.oauthError === 'account_group_changed') {
        void handleGroupChanged();
      } else if (landing.oauthError === 'account_limit_reached') {
        void refreshAccounts().catch(() => undefined);
      }
    });
    return () => {
      active = false;
    };
    // Only on the landing render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const onAddModeError = useCallback(
    (err: ApiError): boolean => {
      if (err.code === 'account_limit_reached') {
        setLimitReached(true);
        void refreshAccounts().catch(() => undefined);
        return false;
      }
      if (err.code === 'account_group_changed') {
        void handleGroupChanged();
        return true;
      }
      if (err.code === 'account_reauth_required' && err.status === 409) {
        const accountId = typeof err.errors?.account_id === 'string' ? err.errors.account_id : null;
        if (accountId) {
          void openVerificationFor(accountId);
          return true;
        }
      }
      return false;
    },
    [handleGroupChanged, openVerificationFor, refreshAccounts],
  );

  const initialError =
    landing.oauthError && !HANDLED_OAUTH_ERRORS.has(landing.oauthError)
      ? getOAuthErrorMessage(landing.oauthError)
      : null;
  const members = (accounts?.accounts ?? []).filter((account) => account.id !== null && !account.active);

  return (
    <div className="auth-container">
      <Card>
        <h1 className="page-title text-2xl!">Add another account</h1>
        <p className="page-subtitle">
          {user
            ? `Sign in to another account. You stay signed in as ${user.name}, and you can switch between accounts from the account menu.`
            : 'Sign in to another account. The accounts already on this browser stay signed in.'}
        </p>

        {accountsOutOfSync ? (
          <div className="mt-6">
            <AccountsOutOfSyncNotice />
          </div>
        ) : null}
        {notice ? (
          <div className="mt-6">
            <Alert tone="warning">{notice}</Alert>
          </div>
        ) : null}

        <LoginForm
          mode="add"
          fromPath={fromPath}
          startWithMfa={landing.mfaPending}
          reauthAccountId={landing.reauthAccountId}
          initialError={initialError}
          onAddModeError={onAddModeError}
        />

        {limitReached && members.length > 0 ? (
          <section aria-labelledby="add-account-limit-heading" className="mt-6 ui-flex ui-flex-col ui-gap-3">
            <h2 id="add-account-limit-heading" className="section-title m-0">
              Accounts on this browser
            </h2>
            <p className="ui-m-0 text-sm text-text-muted">
              Use one of them by signing in to it again, or remove one in Manage accounts first.
            </p>
            <ul className="ui-m-0 ui-flex list-none ui-flex-col ui-gap-2 p-0">
              {members.map((member) => (
                <li
                  key={member.id}
                  className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 rounded-md border border-solid border-border-hairline p-3"
                >
                  <AccountIdentity member={member} />
                  {member.state === 'unavailable' ? null : (
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      aria-label={`Sign in again as ${member.user.name}`}
                      onClick={() => requestAccountVerification(member, { fromPath })}
                    >
                      Sign in again
                    </Button>
                  )}
                </li>
              ))}
            </ul>
          </section>
        ) : null}

        <p className="mt-6 text-center text-sm">
          <Link to={user ? (next ?? '/') : '/accounts/choose'} className="text-text-muted underline">
            Cancel
          </Link>
          {' · '}
          <Link to="/accounts" className="text-text-muted underline">
            Manage accounts
          </Link>
        </p>
      </Card>
    </div>
  );
}
