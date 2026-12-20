import { Modal } from '../ui/Modal';
import { LoginForm } from './LoginForm';
import type { AccountVerificationRequest } from '../../context/AuthContext';
import { memberReauthLabel } from '../../lib/accountsApi';

export interface VerifyAccountDialogProps {
  request: AccountVerificationRequest;
  onClose: () => void;
}

/**
 * "Verify it's you" / "Sign in again" for one account of this browser's list (ADR-multi-account
 * 3.5.4, 3.9.5). Every request names that member (`reauth_account_id`), so the server holds an
 * admin or event-staff account to step-up strength: password with its 2FA step, a passkey
 * challenge that requires user verification for that user, or a fresh Google sign-in. The
 * one-tap passkey autofill of the sign-in page is never offered here.
 */
export function VerifyAccountDialog({ request, onClose }: VerifyAccountDialogProps) {
  const { member } = request;
  const title = memberReauthLabel(member);
  const privileged = member.privileged && member.reason !== 'locked';

  return (
    <Modal open size="sm" title={title} onClose={onClose}>
      <div className="ui-flex ui-flex-col ui-gap-2">
        <p className="ui-m-0 text-sm text-text-muted">
          Sign in as <strong className="text-text-strong">{member.user.name}</strong> ({member.user.email}) to
          use this account on this browser.
        </p>
        {privileged ? (
          <p className="ui-m-0 text-sm text-text-muted">
            This account has admin or event staff access, so it needs a full sign-in each time you
            switch to it.
          </p>
        ) : null}
        <LoginForm
          mode="reauth"
          account={member}
          allowedMethods={request.allowedMethods}
          fromPath={request.fromPath ?? null}
          fromOverlay={request.fromOverlay === true}
        />
      </div>
    </Modal>
  );
}
