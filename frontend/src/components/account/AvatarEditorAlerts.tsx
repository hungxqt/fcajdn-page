import { RefreshCw } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import { formatEventDateTime } from '../../lib/format';
import type { AvatarUploadErrorPayload } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import type { EditorPhase } from './avatarFileValidation';

interface AvatarEditorAlertsProps {
  phase: EditorPhase;
  errorMsg: string | null;
  infoMsg: string | null;
  successMsg: string | null;
  unresolvedAttemptId: string | null;
  otherPendingAttempt: AvatarUploadErrorPayload | null;
  canImmediateRetry: boolean;
  selectedFile: File | null;
  cancellingOther: boolean;
  isBusy: boolean;
  blockedByReconciliation: boolean;
  retryCountdown: number;
  onReconcile: (attemptId: string) => void;
  onAbandonOtherPending: () => void;
  onRetryUpload: () => void;
}

/** Renders destructive, info, and success status alerts for AvatarEditor actions. */
export function AvatarEditorAlerts({
  phase,
  errorMsg,
  infoMsg,
  successMsg,
  unresolvedAttemptId,
  otherPendingAttempt,
  canImmediateRetry,
  selectedFile,
  cancellingOther,
  isBusy,
  blockedByReconciliation,
  retryCountdown,
  onReconcile,
  onAbandonOtherPending,
  onRetryUpload,
}: AvatarEditorAlertsProps) {
  const { t } = useI18n();

  return (
    <>
      {errorMsg ? (
        <Alert
          tone="destructive"
          className="mt-4"
          action={
            phase === 'needs_reconciliation' && unresolvedAttemptId ? (
              <Button size="sm" variant="outline" onClick={() => onReconcile(unresolvedAttemptId)}>
                <RefreshCw size={14} aria-hidden="true" />
                {t('me.avatar.reconcileBtn')}
              </Button>
            ) : otherPendingAttempt ? (
              <Button
                size="sm"
                variant="outline"
                loading={cancellingOther}
                onClick={onAbandonOtherPending}
              >
                {t('me.avatar.abandonOtherBtn')}
              </Button>
            ) : canImmediateRetry && selectedFile ? (
              <Button
                size="sm"
                variant="outline"
                disabled={isBusy || blockedByReconciliation || retryCountdown > 0}
                onClick={onRetryUpload}
              >
                {t('me.avatar.retryNowBtn')}
              </Button>
            ) : undefined
          }
        >
          <div id="avatar-editor-error">{errorMsg}</div>
          {otherPendingAttempt?.upload_expires_at ? (
            <div className="text-xs mt-1">
              {t('me.avatar.expiresAt', {
                time: formatEventDateTime(otherPendingAttempt.upload_expires_at),
              })}
            </div>
          ) : null}
          {retryCountdown > 0 ? (
            <div className="text-xs mt-1 tabular-nums">
              {t('me.avatar.waitSeconds', { seconds: retryCountdown })}
            </div>
          ) : null}
        </Alert>
      ) : null}

      {infoMsg ? (
        <Alert tone="info" className="mt-4">
          {infoMsg}
        </Alert>
      ) : null}

      {successMsg ? (
        <Alert tone="success" className="mt-4">
          {successMsg}
        </Alert>
      ) : null}
    </>
  );
}
