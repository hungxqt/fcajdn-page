import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { Download, KeyRound, Laptop, RefreshCw, Trash2 } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { ConfirmDialog } from '../ui/ConfirmDialog';
import { LoadingState } from '../ui/Feedback';
import { TextInput } from '../ui/FormFields';
import { useAuth } from '../../context/AuthContext';
import {
  beginPasskeyRegistration,
  deletePasskey,
  exportMyPersonalData,
  finishPasskeyRegistration,
  listMyPasskeys,
  listMySessions,
  renamePasskey,
  renewCurrentSession,
  revokeMySession,
} from '../../lib/api';
import {
  getFriendlyErrorMessage,
  parseStepUpRequiredError,
  type StepUpRequiredDetails,
} from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import { StepUpModal } from '../account/StepUpModal';
import {
  getPasskeyCapabilities,
  parseCreationOptions,
  safeSignalAllAcceptedCredentials,
  safeSignalUnknownCredential,
  serializeCredentialToJSON,
} from '../../lib/webauthn';
import type {
  ActiveSessionView,
  PasskeyView,
} from '../../types/api';

export function MyAccountSecurityExtensions() {
  const { user } = useAuth();
  const [stepUpState, setStepUpState] = useState<{
    details: StepUpRequiredDetails;
    pending:
      | { type: 'register_passkey' }
      | { type: 'delete_passkey'; passkey: PasskeyView }
      | { type: 'data_export' };
  } | null>(null);
  const [sessions, setSessions] = useState<ActiveSessionView[]>([]);
  const [sessionsLoading, setSessionsLoading] = useState(true);
  const [sessionError, setSessionError] = useState<string | null>(null);
  const [sessionMsg, setSessionMsg] = useState<string | null>(null);
  const [revokingId, setRevokingId] = useState<string | null>(null);
  const [confirmRevokeSession, setConfirmRevokeSession] = useState<ActiveSessionView | null>(null);
  const [renewing, setRenewing] = useState(false);

  const [passkeys, setPasskeys] = useState<PasskeyView[]>([]);
  const [rpId, setRpId] = useState<string>('');
  const [userIdB64, setUserIdB64] = useState<string>('');
  const [passkeysLoading, setPasskeysLoading] = useState(true);
  const [platformSupported, setPlatformSupported] = useState(false);
  const [passkeyBusy, setPasskeyBusy] = useState(false);
  const [passkeyError, setPasskeyError] = useState<string | null>(null);
  const [passkeyMsg, setPasskeyMsg] = useState<string | null>(null);
  const [newNickname, setNewNickname] = useState('');
  const [editingPasskeyId, setEditingPasskeyId] = useState<string | null>(null);
  const [editingNickname, setEditingNickname] = useState('');
  const [confirmDeletePasskey, setConfirmDeletePasskey] = useState<PasskeyView | null>(null);

  const [exportPassword, setExportPassword] = useState('');
  const [exportBusy, setExportBusy] = useState(false);
  const [exportError, setExportError] = useState<string | null>(null);
  const [exportSuccess, setExportSuccess] = useState<string | null>(null);

  const loadSessions = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    setSessionsLoading(true);
    setSessionError(null);
    try {
      const res = await listMySessions(signal);
      setSessions(Array.isArray(res?.data) ? res.data : []);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setSessionError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted) setSessionsLoading(false);
    }
  }, []);

  const loadPasskeys = useCallback(async (signal?: AbortSignal) => {
    await Promise.resolve();
    if (signal?.aborted) return;
    setPasskeysLoading(true);
    setPasskeyError(null);
    try {
      const res = await listMyPasskeys(signal);
      const list = Array.isArray(res?.data) ? res.data : [];
      setPasskeys(list);
      setRpId(res?.rp_id ?? '');
      setUserIdB64(res?.user_id_b64url ?? '');
      if (res?.rp_id && res?.user_id_b64url) {
        void safeSignalAllAcceptedCredentials(
          res.rp_id,
          res.user_id_b64url,
          list.map((p) => p.credential_id),
        );
      }
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setPasskeyError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted) setPasskeysLoading(false);
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadSessions(controller.signal);
        void loadPasskeys(controller.signal);
      }
    });
    void getPasskeyCapabilities().then((caps) => {
      if (!controller.signal.aborted) {
        setPlatformSupported(caps.supported && caps.platformAuthenticator);
      }
    });
    return () => controller.abort();
  }, [loadPasskeys, loadSessions]);

  const handleRenewSession = async () => {
    if (renewing) return;
    setRenewing(true);
    setSessionError(null);
    setSessionMsg(null);
    try {
      const res = await renewCurrentSession();
      setSessionMsg(`Current session extended until ${formatEventDateTime(res.expires_at)}.`);
      await loadSessions();
    } catch (err) {
      setSessionError(getFriendlyErrorMessage(err));
    } finally {
      setRenewing(false);
    }
  };

  const handleConfirmRevokeSession = async () => {
    if (!confirmRevokeSession) return;
    setRevokingId(confirmRevokeSession.id);
    setSessionError(null);
    try {
      await revokeMySession(confirmRevokeSession.id);
      setConfirmRevokeSession(null);
      setSessionMsg('Device session signed out.');
      await loadSessions();
    } catch (err) {
      setSessionError(getFriendlyErrorMessage(err));
    } finally {
      setRevokingId(null);
    }
  };

  const executeRegisterPasskey = async (afterStepUp = false) => {
    setPasskeyBusy(true);
    setPasskeyError(null);
    setPasskeyMsg(null);
    try {
      const begin = await beginPasskeyRegistration({});
      const publicKey = parseCreationOptions(begin.options);
      let credential: PublicKeyCredential | null = null;
      try {
        credential = (await navigator.credentials.create({
          publicKey,
        })) as PublicKeyCredential | null;
      } catch (webAuthnErr) {
        const name = (webAuthnErr as { name?: string })?.name;
        if (name === 'InvalidStateError') {
          setPasskeyError('A passkey for this account already exists on this authenticator.');
        } else if (name === 'NotAllowedError') {
          setPasskeyError('Passkey setup was cancelled or timed out.');
        } else {
          setPasskeyError('Passkey creation could not be completed on this device.');
        }
        return;
      }
      if (!credential) return;

      const encoded = serializeCredentialToJSON(credential);
      try {
        await finishPasskeyRegistration({
          challenge_id: begin.challenge_id,
          nickname: newNickname.trim() || null,
          credential: encoded,
        });
        setNewNickname('');
        setPasskeyMsg('Passkey registered.');
        await loadPasskeys();
      } catch (serverErr) {
        const optionRpId = publicKey.rp?.id ?? rpId;
        void safeSignalUnknownCredential(optionRpId, String(encoded.id ?? ''));
        setPasskeyError(getFriendlyErrorMessage(serverErr));
      }
    } catch (err) {
      const stepUp = parseStepUpRequiredError(err);
      if (stepUp && !afterStepUp) {
        setStepUpState({ details: stepUp, pending: { type: 'register_passkey' } });
        return;
      }
      setPasskeyError(getFriendlyErrorMessage(err));
    } finally {
      setPasskeyBusy(false);
    }
  };

  const handleRegisterPasskey = async () => {
    if (passkeyBusy) return;
    await executeRegisterPasskey();
  };

  const handleSaveRename = async (e: FormEvent, passkeyId: string) => {
    e.preventDefault();
    if (!editingNickname.trim()) return;
    setPasskeyBusy(true);
    setPasskeyError(null);
    try {
      await renamePasskey(passkeyId, editingNickname.trim());
      setEditingPasskeyId(null);
      setEditingNickname('');
      setPasskeyMsg('Passkey nickname updated.');
      await loadPasskeys();
    } catch (err) {
      setPasskeyError(getFriendlyErrorMessage(err));
    } finally {
      setPasskeyBusy(false);
    }
  };

  const executeDeletePasskey = async (target: PasskeyView, afterStepUp = false) => {
    setPasskeyBusy(true);
    setPasskeyError(null);
    try {
      await deletePasskey(target.id, {});
      const remaining = passkeys.filter((p) => p.id !== target.id);
      setConfirmDeletePasskey(null);
      setPasskeys(remaining);
      setPasskeyMsg('Passkey removed.');
      void safeSignalAllAcceptedCredentials(
        rpId,
        userIdB64,
        remaining.map((p) => p.credential_id),
      );
    } catch (err) {
      const stepUp = parseStepUpRequiredError(err);
      if (stepUp && !afterStepUp) {
        setConfirmDeletePasskey(null);
        setStepUpState({
          details: stepUp,
          pending: { type: 'delete_passkey', passkey: target },
        });
        return;
      }
      setConfirmDeletePasskey(null);
      setPasskeyError(getFriendlyErrorMessage(err));
    } finally {
      setPasskeyBusy(false);
    }
  };

  const handleConfirmDeletePasskey = async () => {
    if (!confirmDeletePasskey) return;
    await executeDeletePasskey(confirmDeletePasskey);
  };

  const executeDataExport = async (afterStepUp = false) => {
    setExportBusy(true);
    setExportError(null);
    setExportSuccess(null);
    try {
      const snapshot = await exportMyPersonalData(
        !afterStepUp && exportPassword ? { current_password: exportPassword } : {},
      );
      setExportPassword('');
      const blob = new Blob([JSON.stringify(snapshot, null, 2)], { type: 'application/json' });
      const blobUrl = URL.createObjectURL(blob);
      try {
        const anchor = document.createElement('a');
        anchor.href = blobUrl;
        anchor.download = 'fcaj-personal-data-export.json';
        anchor.className = 'sr-only';
        document.body.appendChild(anchor);
        anchor.click();
        anchor.remove();
      } finally {
        URL.revokeObjectURL(blobUrl);
      }
      setExportSuccess('Your personal data archive download has started.');
    } catch (err) {
      const stepUp = parseStepUpRequiredError(err);
      if (stepUp && !afterStepUp) {
        setStepUpState({ details: stepUp, pending: { type: 'data_export' } });
        return;
      }
      setExportError(getFriendlyErrorMessage(err));
    } finally {
      setExportBusy(false);
    }
  };

  const handleDataExport = async (e: FormEvent) => {
    e.preventDefault();
    if (exportBusy) return;
    await executeDataExport();
  };

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      {/* Multi-device active sessions (F35) */}
      <Card>
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
          <div>
            <h3 className="section-title [margin-bottom:var(--spacing-0-5)]">
              Active sessions &amp; devices
            </h3>
            <p className="text-sm text-text-muted ui-m-0">
              Review signed-in sessions and revoke access to any device you no longer recognize.
            </p>
          </div>
          {sessions.some((s) => s.is_current && s.can_renew) ? (
            <Button size="sm" variant="outline" loading={renewing} onClick={() => void handleRenewSession()}>
              <RefreshCw className="size-ext-16" aria-hidden="true" />
              Extend current session
            </Button>
          ) : null}
        </div>
        {sessionMsg ? <Alert tone="success" className="mt-3">{sessionMsg}</Alert> : null}
        {sessionError ? <Alert tone="destructive" className="mt-3">{sessionError}</Alert> : null}
        <div className="mt-4 ui-flex ui-flex-col ui-gap-3">
          {sessionsLoading ? (
            <LoadingState label="Loading active sessions..." />
          ) : sessions.length === 0 ? (
            <p className="ui-m-0 text-sm text-text-muted">No active sessions reported.</p>
          ) : (
            sessions.map((session) => (
              <Card compact key={session.id} className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                <div className="min-w-0">
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                    <Laptop className="size-ext-16 shrink-0" aria-hidden="true" />
                    <strong className="text-text-strong">
                      {session.device_label || 'Browser session'}
                    </strong>
                    {session.is_current ? <Badge tone="ink">This device</Badge> : null}
                    <Badge tone="outline">{session.auth_method}</Badge>
                  </div>
                  <div className="text-xs text-text-subtle mt-1 tabular-nums">
                    Last seen {formatEventDateTime(session.last_seen_at)} · Expires{' '}
                    {formatEventDateTime(session.expires_at)}
                  </div>
                </div>
                {!session.is_current ? (
                  <Button
                    type="button"
                    size="sm"
                    variant="destructive-outline"
                    disabled={revokingId === session.id}
                    onClick={() => setConfirmRevokeSession(session)}
                  >
                    Revoke
                  </Button>
                ) : null}
              </Card>
            ))
          )}
        </div>
      </Card>

      {/* WebAuthn Passkeys (F35) */}
      <Card>
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
          <div>
            <h3 className="section-title [margin-bottom:var(--spacing-0-5)]">Passkeys</h3>
            <p className="text-sm text-text-muted ui-m-0">
              Sign in quickly and safely with Touch ID, Face ID, Windows Hello, or a hardware security key.
            </p>
          </div>
        </div>
        {passkeyMsg ? <Alert tone="success" className="mt-3">{passkeyMsg}</Alert> : null}
        {passkeyError ? <Alert tone="destructive" className="mt-3">{passkeyError}</Alert> : null}

        {platformSupported ? (
          <div className="mt-4 ui-flex ui-flex-wrap ui-items-end ui-gap-3">
            <div className="flex-1 min-w-48">
              <TextInput
                id="passkey-nickname-input"
                label="Device nickname (optional)"
                maxLength={80}
                placeholder="e.g. Work laptop or YubiKey"
                value={newNickname}
                onChange={(e) => setNewNickname(e.target.value)}
              />
            </div>
            <Button
              type="button"
              loading={passkeyBusy}
              onClick={() => void handleRegisterPasskey()}
            >
              <KeyRound className="size-ext-16" aria-hidden="true" />
              Create passkey
            </Button>
          </div>
        ) : (
          <Alert tone="info" className="mt-4">
            This browser or device does not advertise a platform passkey authenticator. Use two-factor authentication (TOTP) above to secure your account.
          </Alert>
        )}

        <div className="mt-4 ui-flex ui-flex-col ui-gap-3">
          {passkeysLoading ? (
            <LoadingState label="Loading registered passkeys..." />
          ) : passkeys.length === 0 ? (
            <p className="ui-m-0 text-sm text-text-muted">No passkeys registered yet.</p>
          ) : (
            passkeys.map((pk) => (
              <Card compact key={pk.id} className="ui-flex ui-flex-col ui-gap-2">
                <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
                  <div>
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <strong className="text-text-strong">{pk.nickname}</strong>
                      {pk.provider_name ? <Badge tone="outline">{pk.provider_name}</Badge> : null}
                      {pk.backup_state ? <Badge tone="neutral">Synced</Badge> : null}
                    </div>
                    <div className="text-xs text-text-subtle mt-1 tabular-nums">
                      Registered {formatEventDateTime(pk.created_at)}
                      {pk.last_used_at ? ` · Last used ${formatEventDateTime(pk.last_used_at)}` : ''}
                    </div>
                  </div>
                  <div className="ui-flex ui-items-center ui-gap-2">
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      onClick={() => {
                        setEditingPasskeyId(pk.id);
                        setEditingNickname(pk.nickname);
                      }}
                    >
                      Rename
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant="destructive-outline"
                      onClick={() => setConfirmDeletePasskey(pk)}
                    >
                      <Trash2 className="size-ext-16" aria-hidden="true" />
                      Remove
                    </Button>
                  </div>
                </div>
                {editingPasskeyId === pk.id ? (
                  <form className="ui-flex ui-flex-wrap ui-items-end ui-gap-2 pt-2" onSubmit={(e) => void handleSaveRename(e, pk.id)}>
                    <div className="flex-1 min-w-40">
                      <TextInput
                        id={`rename-passkey-${pk.id}`}
                        label="Passkey name"
                        maxLength={80}
                        required
                        value={editingNickname}
                        onChange={(e) => setEditingNickname(e.target.value)}
                      />
                    </div>
                    <Button type="submit" size="sm" loading={passkeyBusy}>Save</Button>
                    <Button type="button" size="sm" variant="secondary" onClick={() => setEditingPasskeyId(null)}>Cancel</Button>
                  </form>
                ) : null}
              </Card>
            ))
          )}
        </div>
      </Card>

      {/* Self-service Data Export (F38) */}
      <Card>
        <h3 className="section-title [margin-bottom:var(--spacing-0-5)]">Download your data</h3>
        <p className="text-sm text-text-muted ui-m-0">
          Export a machine-readable JSON copy of your profile, registrations, speaker proposals, attendance check-ins, certificates, Q&amp;A activity, and notification preferences.
        </p>
        {exportError ? <Alert tone="destructive" className="mt-3">{exportError}</Alert> : null}
        {exportSuccess ? <Alert tone="success" className="mt-3">{exportSuccess}</Alert> : null}
        <form className="mt-4 ui-flex ui-flex-wrap ui-items-end ui-gap-3" onSubmit={handleDataExport} noValidate>
          {user?.has_password !== false ? (
            <div className="flex-1 min-w-48">
              <TextInput
                id="data-export-password"
                type="password"
                autoComplete="current-password"
                label="Confirm current password (or leave blank to verify via passkey / Google)"
                value={exportPassword}
                onChange={(e) => setExportPassword(e.target.value)}
              />
            </div>
          ) : null}
          <Button
            type="submit"
            variant="outline"
            loading={exportBusy}
            disabled={exportBusy}
          >
            <Download className="size-ext-16" aria-hidden="true" />
            Download JSON export
          </Button>
        </form>
      </Card>

      <ConfirmDialog
        open={Boolean(confirmRevokeSession)}
        title="Revoke device session"
        description={`Sign out "${confirmRevokeSession?.device_label || 'Browser session'}" immediately? That browser will need to sign in again.`}
        confirmLabel="Revoke session"
        destructive
        busy={revokingId !== null}
        onConfirm={() => void handleConfirmRevokeSession()}
        onCancel={() => setConfirmRevokeSession(null)}
      />

      <ConfirmDialog
        open={Boolean(confirmDeletePasskey)}
        title="Remove passkey"
        description={`Remove passkey "${confirmDeletePasskey?.nickname}" from your account?`}
        confirmLabel="Remove passkey"
        destructive
        busy={passkeyBusy}
        onConfirm={() => void handleConfirmDeletePasskey()}
        onCancel={() => setConfirmDeletePasskey(null)}
      />

      {stepUpState ? (
        <StepUpModal
          open
          action={stepUpState.details.action}
          allowedMethods={stepUpState.details.allowedMethods}
          resourceScope={
            stepUpState.pending.type === 'delete_passkey' ? stepUpState.pending.passkey.id : null
          }
          onClose={() => setStepUpState(null)}
          onVerified={async () => {
            const active = stepUpState;
            setStepUpState(null);
            if (active.pending.type === 'register_passkey') {
              await executeRegisterPasskey(true);
            } else if (active.pending.type === 'delete_passkey') {
              await executeDeletePasskey(active.pending.passkey, true);
            } else if (active.pending.type === 'data_export') {
              await executeDataExport(true);
            }
          }}
        />
      ) : null}
    </div>
  );
}
