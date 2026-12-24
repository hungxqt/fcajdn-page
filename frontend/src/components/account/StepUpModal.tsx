import { useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { KeyRound, ShieldCheck } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { TextInput } from '../ui/FormFields';
import { Modal } from '../ui/Modal';
import { useAuth } from '../../context/AuthContext';
import { useRateLimitCooldown } from '../../hooks/useRateLimitCooldown';
import {
  ApiError,
  beginPasskeyStepUp,
  finishPasskeyStepUp,
  startGoogleStepUp,
  verifyPasswordStepUp,
} from '../../lib/api';
import { getFriendlyErrorMessage, type StepUpAllowedMethod } from '../../lib/errors';
import { guardImeEnterSubmit } from '../../lib/formGuards';
import { redirectToOAuthAuthorizeUrl } from '../../lib/oauthRedirect';
import {
  getPasskeyCapabilities,
  parseRequestOptions,
  safeSignalUnknownCredential,
  serializeCredentialToJSON,
} from '../../lib/webauthn';
import type { StepUpProofResponse } from '../../types/api';

const STEP_UP_ACTION_DESCRIPTIONS: Record<string, string> = {
  email_ownership_request: 'Confirm your identity before sending an email ownership verification link.',
  email_change: 'Verify your identity before changing the email address on this account.',
  email_change_request: 'Verify your identity before changing the email address on this account.',
  account_deactivate: 'Verify your identity before permanently deactivating this account.',
  totp_setup: 'Verify your identity before enrolling a TOTP authenticator app.',
  totp_disable: 'Verify your identity before disabling two-factor authentication.',
  passkey_register: 'Verify your identity before registering a new passkey.',
  passkey_delete: 'Verify your identity before removing a registered passkey.',
  data_export: 'Verify your identity before downloading your personal data export.',
  oauth_link: 'Verify your identity before linking Google Sign-In to this account.',
  oauth_unlink: 'Verify your identity before unlinking Google Sign-In.',
  password_remove: 'Verify your identity before removing your local password.',
  password_set: 'Verify your identity before setting a local password.',
  admin_security_action: 'Verify your identity before changing contribution points or a protected admin setting.',
};

interface StepUpModalProps {
  open: boolean;
  action: string;
  allowedMethods: StepUpAllowedMethod[];
  resourceScope?: string | null;
  googleRedirectAfter?: string;
  onClose: () => void;
  onVerified: (proof: StepUpProofResponse) => void | Promise<void>;
}

export function StepUpModal({
  open,
  action,
  allowedMethods,
  resourceScope = null,
  googleRedirectAfter = '/settings/notifications',
  onClose,
  onVerified,
}: StepUpModalProps) {
  const { user, googleOAuthEnabled } = useAuth();
  const [webauthnSupported, setWebauthnSupported] = useState(false);
  const [selectedMethod, setSelectedMethod] = useState<StepUpAllowedMethod>('password');
  const [password, setPassword] = useState('');
  const [passwordError, setPasswordError] = useState<string | null>(null);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [busyMethod, setBusyMethod] = useState<StepUpAllowedMethod | null>(null);

  const mountedRef = useRef(true);
  const passkeyAbortRef = useRef<AbortController | null>(null);
  const cooldown = useRateLimitCooldown();

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      passkeyAbortRef.current?.abort();
    };
  }, []);

  useEffect(() => {
    let active = true;
    void getPasskeyCapabilities()
      .then((cap) => {
        if (active && mountedRef.current) {
          setWebauthnSupported(cap.supported);
        }
      })
      .catch(() => {
        if (active && mountedRef.current) {
          setWebauthnSupported(false);
        }
      });
    return () => {
      active = false;
    };
  }, []);

  const availableMethods = useMemo(() => {
    const out: StepUpAllowedMethod[] = [];
    if (allowedMethods.includes('password') && user?.has_password) {
      out.push('password');
    }
    if (allowedMethods.includes('passkey') && webauthnSupported) {
      out.push('passkey');
    }
    if (allowedMethods.includes('google_oauth') && googleOAuthEnabled) {
      out.push('google_oauth');
    }
    return out;
  }, [allowedMethods, googleOAuthEnabled, user?.has_password, webauthnSupported]);

  useEffect(() => {
    if (!open) {
      passkeyAbortRef.current?.abort();
      passkeyAbortRef.current = null;
    }
  }, [open]);

  if (!open) return null;

  const busy = busyMethod !== null;
  const effectiveMethod = availableMethods.includes(selectedMethod)
    ? selectedMethod
    : availableMethods[0] ?? null;

  const handlePasswordSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || cooldown.isCoolingDown) return;
    if (!password) {
      setPasswordError('Enter your current password.');
      return;
    }
    setPasswordError(null);
    setErrorBanner(null);
    setBusyMethod('password');
    try {
      const proof = await verifyPasswordStepUp({
        action,
        resource_scope: resourceScope,
        current_password: password,
      });
      if (!mountedRef.current) return;
      setPassword('');
      await onVerified(proof);
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof ApiError && err.retryAfterSeconds && err.retryAfterSeconds > 0) {
        cooldown.startCooldown(err.retryAfterSeconds);
      }
      setErrorBanner(getFriendlyErrorMessage(err));
    } finally {
      if (mountedRef.current) {
        setBusyMethod(null);
      }
    }
  };

  const handlePasskeyVerify = async () => {
    if (busy || cooldown.isCoolingDown) return;
    passkeyAbortRef.current?.abort();
    const controller = new AbortController();
    passkeyAbortRef.current = controller;

    setErrorBanner(null);
    setBusyMethod('passkey');
    let serverChallengeRpId: string | undefined;
    let submittedCredentialId: string | undefined;
    try {
      const begin = await beginPasskeyStepUp({
        action,
        resource_scope: resourceScope,
      });
      if (controller.signal.aborted || !mountedRef.current) return;
      const publicKey = parseRequestOptions(begin.options);
      serverChallengeRpId = publicKey.rpId;

      const assertion = await navigator.credentials.get({
        publicKey,
        signal: controller.signal,
      });
      if (!(assertion instanceof PublicKeyCredential)) {
        throw new Error('Your browser did not return a passkey assertion.');
      }
      submittedCredentialId = assertion.id;
      const serialized = serializeCredentialToJSON(assertion);
      const proof = await finishPasskeyStepUp({
        action,
        resource_scope: resourceScope,
        challenge_id: begin.challenge_id,
        credential: serialized,
      });
      if (!mountedRef.current) return;
      await onVerified(proof);
    } catch (err) {
      if (!mountedRef.current) return;
      if (
        err instanceof DOMException &&
        (err.name === 'AbortError' || err.name === 'NotAllowedError')
      ) {
        setErrorBanner('Passkey verification was cancelled or timed out. You can try again.');
      } else {
        if (
          err instanceof ApiError &&
          err.code === 'passkey_not_found' &&
          serverChallengeRpId &&
          submittedCredentialId
        ) {
          void safeSignalUnknownCredential(serverChallengeRpId, submittedCredentialId);
        }
        if (err instanceof ApiError && err.retryAfterSeconds && err.retryAfterSeconds > 0) {
          cooldown.startCooldown(err.retryAfterSeconds);
        }
        setErrorBanner(getFriendlyErrorMessage(err));
      }
    } finally {
      if (passkeyAbortRef.current === controller) {
        passkeyAbortRef.current = null;
      }
      if (mountedRef.current) {
        setBusyMethod(null);
      }
    }
  };

  const handleGoogleVerify = async () => {
    if (busy || cooldown.isCoolingDown) return;
    setErrorBanner(null);
    setBusyMethod('google_oauth');
    try {
      const start = await startGoogleStepUp({
        action,
        resource_scope: resourceScope,
        redirect_after: googleRedirectAfter,
      });
      if (!mountedRef.current) return;
      redirectToOAuthAuthorizeUrl(start.authorize_url);
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof ApiError && err.retryAfterSeconds && err.retryAfterSeconds > 0) {
        cooldown.startCooldown(err.retryAfterSeconds);
      }
      setErrorBanner(getFriendlyErrorMessage(err));
      setBusyMethod(null);
    }
  };

  const actionSummary =
    STEP_UP_ACTION_DESCRIPTIONS[action] ??
    'Verify your identity again to continue this sensitive security action.';

  return (
    <Modal
      open={open}
      size="md"
      title="Verify your identity"
      onClose={() => {
        if (!busy) {
          passkeyAbortRef.current?.abort();
          onClose();
        }
      }}
      footer={
        <>
          <Button type="button" variant="secondary" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          {effectiveMethod === 'password' ? (
            <Button
              type="submit"
              form="step-up-password-form"
              loading={busyMethod === 'password'}
              disabled={busy || cooldown.isCoolingDown}
            >
              {cooldown.isCoolingDown ? `Wait ${cooldown.remainingSeconds}s` : 'Confirm password'}
            </Button>
          ) : null}
        </>
      }
    >
      <div className="min-w-0 ui-flex ui-flex-col ui-gap-4">
        <div className="ui-flex ui-items-start ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-3.5 text-sm text-text-muted">
          <ShieldCheck className="mt-0.5 size-4 shrink-0 text-text-strong" aria-hidden="true" />
          <p className="ui-m-0 leading-body-sm">{actionSummary}</p>
        </div>

        {errorBanner ? (
          <Alert tone="destructive">
            {errorBanner}
            {cooldown.isCoolingDown ? ` Try again in ${cooldown.remainingSeconds}s.` : ''}
          </Alert>
        ) : null}

        {availableMethods.length > 1 ? (
          <div className="ui-flex ui-flex-wrap ui-gap-2" role="tablist" aria-label="Verification method">
            {availableMethods.includes('password') ? (
              <Button
                type="button"
                size="sm"
                variant={effectiveMethod === 'password' ? 'primary' : 'outline'}
                disabled={busy}
                onClick={() => {
                  setErrorBanner(null);
                  setSelectedMethod('password');
                }}
              >
                Password
              </Button>
            ) : null}
            {availableMethods.includes('passkey') ? (
              <Button
                type="button"
                size="sm"
                variant={effectiveMethod === 'passkey' ? 'primary' : 'outline'}
                disabled={busy}
                onClick={() => {
                  setErrorBanner(null);
                  setSelectedMethod('passkey');
                }}
              >
                Passkey
              </Button>
            ) : null}
            {availableMethods.includes('google_oauth') ? (
              <Button
                type="button"
                size="sm"
                variant={effectiveMethod === 'google_oauth' ? 'primary' : 'outline'}
                disabled={busy}
                onClick={() => {
                  setErrorBanner(null);
                  setSelectedMethod('google_oauth');
                }}
              >
                Google Sign-In
              </Button>
            ) : null}
          </div>
        ) : null}

        {effectiveMethod === 'password' ? (
          <form
            id="step-up-password-form"
            className="form-stack"
            onSubmit={handlePasswordSubmit}
            onKeyDown={guardImeEnterSubmit}
            noValidate
          >
            <TextInput
              id="step-up-current-password"
              type="password"
              autoComplete="current-password"
              label="Current password"
              required
              autoFocus
              value={password}
              onChange={(e) => {
                setPassword(e.target.value);
                if (passwordError) setPasswordError(null);
              }}
              error={passwordError ?? undefined}
            />
          </form>
        ) : null}

        {effectiveMethod === 'passkey' ? (
          <div className="ui-flex ui-flex-col ui-gap-3">
            <p className="ui-m-0 text-sm text-text-muted">
              Confirm with a registered passkey using user verification on this device.
            </p>
            <div>
              <Button
                type="button"
                variant="primary"
                loading={busyMethod === 'passkey'}
                disabled={busy || cooldown.isCoolingDown}
                onClick={() => void handlePasskeyVerify()}
              >
                <KeyRound size={15} aria-hidden="true" />
                <span>Verify with passkey</span>
              </Button>
            </div>
          </div>
        ) : null}

        {effectiveMethod === 'google_oauth' ? (
          <div className="ui-flex ui-flex-col ui-gap-3">
            <p className="ui-m-0 text-sm text-text-muted">
              You will be redirected to Google to confirm a fresh sign-in for the linked Google
              account, then returned to complete this action.
            </p>
            <div>
              <Button
                type="button"
                variant="primary"
                loading={busyMethod === 'google_oauth'}
                disabled={busy || cooldown.isCoolingDown}
                onClick={() => void handleGoogleVerify()}
              >
                <span>Re-authenticate with Google</span>
              </Button>
            </div>
          </div>
        ) : null}

        {effectiveMethod === null ? (
          <Alert tone="warning">
            No compatible verification method is available in this browser for your account. Add a
            local password, register a passkey, or enable Google Sign-In first.
          </Alert>
        ) : null}
      </div>
    </Modal>
  );
}
