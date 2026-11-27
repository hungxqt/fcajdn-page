import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react';
import { useLocation, useNavigate, useSearchParams } from 'react-router-dom';
import { CheckCircle2, KeyRound, Lock, ShieldCheck, Unlink } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import {
  getMySecurityMethods,
  removeLocalPassword,
  setInitialPassword,
  startGoogleLink,
  unlinkGoogleOAuth,
} from '../../lib/api';
import { advanceSessionCsrfEpoch } from '../../lib/csrf';
import {
  getFriendlyErrorMessage,
  getOAuthErrorMessage,
  parseStepUpRequiredError,
  type StepUpRequiredDetails,
} from '../../lib/errors';
import { ACCOUNT_PATHS } from '../../lib/redirect';
import { formatEventDateTime } from '../../lib/format';
import { guardImeEnterSubmit } from '../../lib/formGuards';
import { redirectToOAuthAuthorizeUrl } from '../../lib/oauthRedirect';
import { validatePassword } from '../../lib/validation';
import type { SecurityMethodsView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { TextInput } from '../ui/FormFields';
import { StepUpModal } from './StepUpModal';
import { focusAccountSection, isPasswordSectionFragment } from './accountFocus';

type PendingAction =
  | { type: 'link_google' }
  | { type: 'unlink_google' }
  | { type: 'set_password'; newPassword: string }
  | { type: 'remove_password' };

export function SecurityMethodsSection({ changePassword }: { changePassword?: ReactNode } = {}) {
  const { user, setUserDirectly } = useAuth();
  const [searchParams] = useSearchParams();
  const { pathname, hash } = useLocation();
  const navigate = useNavigate();
  const [methods, setMethods] = useState<SecurityMethodsView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [banner, setBanner] = useState<{
    tone: 'success' | 'warning' | 'destructive';
    message: string;
  } | null>(() => {
    const oauthStatus = searchParams.get('oauth_status');
    const oauthError = searchParams.get('oauth_error');
    const stepUpReady = searchParams.get('step_up');
    const stepUpAction = searchParams.get('action');
    if (oauthStatus === 'linked') {
      return {
        tone: 'success',
        message: 'Google Sign-In has been linked to your account.',
      };
    }
    if (oauthError) {
      const message = getOAuthErrorMessage(oauthError);
      if (message) return { tone: 'destructive', message };
    }
    if (stepUpReady === 'ready') {
      return {
        tone: 'success',
        message: stepUpAction
          ? `Google re-authentication succeeded for ${stepUpAction.replaceAll('_', ' ')}. Submit the action again to complete it.`
          : 'Google re-authentication succeeded. Submit your sensitive action again within the next few minutes.',
      };
    }
    return null;
  });

  const [newPassword, setNewPassword] = useState('');
  const [confirmPassword, setConfirmPassword] = useState('');
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [confirmError, setConfirmError] = useState<string | null>(null);
  const [confirmRemovePassword, setConfirmRemovePassword] = useState(false);
  const [confirmUnlinkGoogle, setConfirmUnlinkGoogle] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);

  const [stepUpState, setStepUpState] = useState<{
    details: StepUpRequiredDetails;
    pending: PendingAction;
  } | null>(null);

  const mountedRef = useRef(true);
  const focusedPasswordFragment = useRef('');

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadMethods = useCallback(async (signal?: AbortSignal) => {
    setLoading(true);
    setLoadError(null);
    try {
      const data = await getMySecurityMethods(signal);
      if (!mountedRef.current || signal?.aborted) return;
      setMethods(data);
    } catch (err) {
      if (!mountedRef.current || signal?.aborted) return;
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (mountedRef.current && !signal?.aborted) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void getMySecurityMethods(controller.signal)
      .then((data) => {
        if (!mountedRef.current || controller.signal.aborted) return;
        setMethods(data);
        setLoadError(null);
      })
      .catch((err) => {
        if (!mountedRef.current || controller.signal.aborted) return;
        setLoadError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (mountedRef.current && !controller.signal.aborted) {
          setLoading(false);
        }
      });
    return () => controller.abort();
  }, [user?.id, user?.has_password, user?.mfa_enabled]);

  useEffect(() => {
    if (pathname !== ACCOUNT_PATHS.security || !isPasswordSectionFragment(hash)) {
      focusedPasswordFragment.current = '';
      return;
    }
    if (loading || focusedPasswordFragment.current === hash) return;

    focusedPasswordFragment.current = hash;
    const card = document.getElementById('security-methods');
    if (!focusAccountSection(hash, card)) focusAccountSection('#security-methods', card);
  }, [hash, loading, pathname]);

  useEffect(() => {
    if (
      !searchParams.has('oauth_status') &&
      !searchParams.has('oauth_error') &&
      !searchParams.has('step_up')
    ) {
      return;
    }
    const cleaned = new URLSearchParams(searchParams);
    cleaned.delete('oauth_status');
    cleaned.delete('oauth_error');
    cleaned.delete('step_up');
    cleaned.delete('action');
    const search = cleaned.toString();
    void navigate({ pathname, search: search ? '?' + search : '', hash }, { replace: true });
  }, [hash, navigate, pathname, searchParams]);

  const executeAction = async (pending: PendingAction, afterStepUp = false) => {
    if (pending.type === 'link_google') {
      setBusyAction('link_google');
      try {
        const res = await startGoogleLink({
          redirect_after: ACCOUNT_PATHS.security,
        });
        if (!mountedRef.current) return;
        redirectToOAuthAuthorizeUrl(res.authorize_url);
      } catch (err) {
        if (!mountedRef.current) return;
        const stepUp = parseStepUpRequiredError(err);
        if (stepUp && !afterStepUp) {
          setStepUpState({ details: stepUp, pending });
        } else {
          setBanner({ tone: 'destructive', message: getFriendlyErrorMessage(err) });
        }
        setBusyAction(null);
      }
      return;
    }

    if (pending.type === 'unlink_google') {
      setBusyAction('unlink_google');
      try {
        const res = await unlinkGoogleOAuth({});
        if (!mountedRef.current) return;
        if (res.csrf_token) advanceSessionCsrfEpoch(res.csrf_token);
        setUserDirectly(res.user);
        setConfirmUnlinkGoogle(false);
        setBanner({
          tone: 'success',
          message: 'Google Sign-In has been unlinked from your account.',
        });
        await loadMethods();
      } catch (err) {
        if (!mountedRef.current) return;
        const stepUp = parseStepUpRequiredError(err);
        if (stepUp && !afterStepUp) {
          setStepUpState({ details: stepUp, pending });
        } else {
          setBanner({ tone: 'destructive', message: getFriendlyErrorMessage(err) });
        }
      } finally {
        if (mountedRef.current) setBusyAction(null);
      }
      return;
    }

    if (pending.type === 'set_password') {
      setBusyAction('set_password');
      try {
        const res = await setInitialPassword({
          new_password: pending.newPassword,
        });
        if (!mountedRef.current) return;
        if (res.csrf_token) advanceSessionCsrfEpoch(res.csrf_token);
        setUserDirectly(res.user);
        setNewPassword('');
        setConfirmPassword('');
        setPasswordError(null);
        setConfirmError(null);
        setBanner({
          tone: 'success',
          message: 'Local password added. You can now sign in with email and password as well.',
        });
        await loadMethods();
      } catch (err) {
        if (!mountedRef.current) return;
        const stepUp = parseStepUpRequiredError(err);
        if (stepUp && !afterStepUp) {
          setStepUpState({ details: stepUp, pending });
        } else {
          setBanner({ tone: 'destructive', message: getFriendlyErrorMessage(err) });
        }
      } finally {
        if (mountedRef.current) setBusyAction(null);
      }
      return;
    }

    if (pending.type === 'remove_password') {
      setBusyAction('remove_password');
      try {
        const res = await removeLocalPassword({});
        if (!mountedRef.current) return;
        if (res.csrf_token) advanceSessionCsrfEpoch(res.csrf_token);
        setUserDirectly(res.user);
        setConfirmRemovePassword(false);
        setBanner({
          tone: 'success',
          message: 'Local password removed. Sign in with Google Sign-In or a registered passkey.',
        });
        await loadMethods();
      } catch (err) {
        if (!mountedRef.current) return;
        const stepUp = parseStepUpRequiredError(err);
        if (stepUp && !afterStepUp) {
          setStepUpState({ details: stepUp, pending });
        } else {
          setBanner({ tone: 'destructive', message: getFriendlyErrorMessage(err) });
        }
      } finally {
        if (mountedRef.current) setBusyAction(null);
      }
    }
  };

  const handleSetPasswordSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (busyAction !== null) return;
    const pwErr = validatePassword(newPassword);
    const confErr = newPassword !== confirmPassword ? 'Passwords do not match.' : null;
    setPasswordError(pwErr);
    setConfirmError(confErr);
    if (pwErr || confErr) return;

    setBanner(null);
    void executeAction({ type: 'set_password', newPassword });
  };

  const handleStepUpVerified = async () => {
    const active = stepUpState;
    setStepUpState(null);
    if (!active) return;
    await executeAction(active.pending, true);
  };

  const hasPassword = methods?.has_password;
  const google = methods?.google ?? null;

  return (
    <>
      <Card id="security-methods">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 ui-mb-3">
          <div className="ui-flex ui-items-center ui-gap-2">
            <ShieldCheck size={18} aria-hidden="true" />
            <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
              Sign-in methods &amp; connected accounts
            </h2>
          </div>
          {methods && !loading && hasPassword === false ? <Badge tone="neutral">Passwordless account</Badge> : null}
        </div>

        <p className="ui-m-0 ui-mb-4 text-sm text-text-muted">
          Manage your password, linked Google Sign-In identity, and authentication safeguards. At
          least one active sign-in method (password, linked Google account, or passkey) must always
          remain active.
        </p>

        {banner ? (
          <Alert tone={banner.tone} className="ui-mb-4">
            {banner.message}
          </Alert>
        ) : null}

        {loading ? (
          <LoadingState label="Loading sign-in methods..." />
        ) : loadError ? (
          <Alert
            tone="destructive"
            title="Couldn't load sign-in methods"
            action={<Button size="sm" variant="secondary" onClick={() => void loadMethods()}>Try again</Button>}
          >
            {loadError}
          </Alert>
        ) : methods ? (
          <div className="ui-flex-col ui-gap-4">
          <div className="rounded-md border border-solid border-border-hairline p-4 ui-flex ui-flex-col ui-gap-3">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
              <div className="ui-flex-col ui-gap-1">
                <span className="font-medium text-text-strong">Google Sign-In</span>
                {google ? (
                  <div className="text-sm text-text-muted ui-flex-col ui-gap-0-5">
                    <span>
                      Linked to{' '}
                      <strong className="wrap-anywhere text-text-strong">{google.email ?? 'Google user'}</strong>
                      {google.hosted_domain ? ` (${google.hosted_domain})` : ''}
                    </span>
                    <span className="text-xs">
                      Linked {formatEventDateTime(google.linked_at)}
                      {google.last_authenticated_at
                        ? ` · Last sign-in ${formatEventDateTime(google.last_authenticated_at)}`
                        : ''}
                    </span>
                  </div>
                ) : methods?.google_oauth_enabled ? (
                  <span className="text-xs text-text-muted">
                    Not linked. Link Google Sign-In to sign in without typing your password.
                  </span>
                ) : (
                  <span className="text-xs text-text-muted">
                    Google Sign-In is disabled in this environment.
                  </span>
                )}
              </div>

              {google ? (
                <div className="ui-flex ui-items-center ui-gap-2">
                  <Badge tone="ink">
                    <CheckCircle2 size={12} aria-hidden="true" />
                    <span>Linked</span>
                  </Badge>
                  {methods?.can_unlink_google ? (
                    confirmUnlinkGoogle ? (
                      <div className="ui-flex ui-items-center ui-gap-2">
                        <Button
                          type="button"
                          size="sm"
                          variant="destructive"
                          loading={busyAction === 'unlink_google'}
                          disabled={busyAction !== null}
                          onClick={() => void executeAction({ type: 'unlink_google' })}
                        >
                          Confirm unlink
                        </Button>
                        <Button
                          type="button"
                          size="sm"
                          variant="secondary"
                          disabled={busyAction !== null}
                          onClick={() => setConfirmUnlinkGoogle(false)}
                        >
                          Cancel
                        </Button>
                      </div>
                    ) : (
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={busyAction !== null}
                        onClick={() => {
                          setBanner(null);
                          setConfirmUnlinkGoogle(true);
                        }}
                      >
                        <Unlink size={14} aria-hidden="true" />
                        <span>Unlink Google</span>
                      </Button>
                    )
                  ) : null}
                </div>
              ) : null}

              {!google && methods?.google_oauth_enabled ? (
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  loading={busyAction === 'link_google'}
                  disabled={busyAction !== null}
                  onClick={() => {
                    setBanner(null);
                    void executeAction({ type: 'link_google' });
                  }}
                >
                  Link Google account
                </Button>
              ) : null}
            </div>

            {google && !methods?.can_unlink_google ? (
              <p className="ui-m-0 text-xs text-text-muted">
                Google Sign-In is currently your only sign-in method. Set a local password or
                register a passkey before unlinking it.
              </p>
            ) : null}
          </div>

          <div className="rounded-md border border-solid border-border-hairline p-4 ui-flex ui-flex-col ui-gap-3">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
              <div className="ui-flex ui-items-center ui-gap-2">
                <Lock size={16} aria-hidden="true" />
                <span className="font-medium text-text-strong">Local password</span>
              </div>
              <Badge tone={hasPassword ? 'ink' : 'neutral'}>
                {hasPassword ? 'Configured' : 'Not set'}
              </Badge>
            </div>

            {hasPassword ? (
              <>
                <p className="ui-m-0 text-xs text-text-muted">
                  {methods?.can_remove_password
                    ? 'You can update your password below or remove it to use Google Sign-In or passkeys only.'
                    : 'Link Google Sign-In or register a passkey before removing your local password.'}
                </p>
                {methods?.can_remove_password ? (
                  confirmRemovePassword ? (
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <Button
                        type="button"
                        size="sm"
                        variant="destructive"
                        loading={busyAction === 'remove_password'}
                        disabled={busyAction !== null}
                        onClick={() => void executeAction({ type: 'remove_password' })}
                      >
                        Confirm remove password
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="secondary"
                        disabled={busyAction !== null}
                        onClick={() => setConfirmRemovePassword(false)}
                      >
                        Cancel
                      </Button>
                    </div>
                  ) : (
                    <div>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={busyAction !== null}
                        onClick={() => {
                          setBanner(null);
                          setConfirmRemovePassword(true);
                        }}
                      >
                        <KeyRound size={14} aria-hidden="true" />
                        <span>Remove local password</span>
                      </Button>
                    </div>
                  )
                ) : null}
                {changePassword}
              </>
            ) : (
              <form
                className="form-stack"
                onSubmit={handleSetPasswordSubmit}
                onKeyDown={guardImeEnterSubmit}
                noValidate
              >
                <p className="ui-m-0 text-xs text-text-muted">
                  Add a password (at least 12 characters) so you can also sign in with email and
                  password.
                </p>
                <TextInput
                  id="set-initial-password"
                  type="password"
                  autoComplete="new-password"
                  label="New password"
                  required
                  value={newPassword}
                  onChange={(e) => {
                    setNewPassword(e.target.value);
                    if (passwordError) setPasswordError(null);
                  }}
                  error={passwordError ?? undefined}
                  hint="At least 12 characters."
                />
                <TextInput
                  id="set-initial-password-confirm"
                  type="password"
                  autoComplete="new-password"
                  label="Confirm password"
                  required
                  value={confirmPassword}
                  onChange={(e) => {
                    setConfirmPassword(e.target.value);
                    if (confirmError) setConfirmError(null);
                  }}
                  error={confirmError ?? undefined}
                />
                <div>
                  <Button
                    type="submit"
                    variant="secondary"
                    loading={busyAction === 'set_password'}
                    disabled={busyAction !== null}
                  >
                    Set local password
                  </Button>
                </div>
              </form>
            )}
          </div>
          </div>
        ) : null}
      </Card>

      {stepUpState ? (
        <StepUpModal
          open
          action={stepUpState.details.action}
          allowedMethods={stepUpState.details.allowedMethods}
          resourceScope={
            stepUpState.pending.type === 'link_google' ||
            stepUpState.pending.type === 'unlink_google'
              ? 'google'
              : null
          }
          onClose={() => setStepUpState(null)}
          onVerified={handleStepUpVerified}
        />
      ) : null}
    </>
  );
}
