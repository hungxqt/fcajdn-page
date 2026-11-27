import { Loader2, Trash2, UploadCloud, XCircle } from 'lucide-react';
import { formatEventDateTime, formatFileSize } from '../../lib/format';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { Input } from '../ui/Input';
import { Label } from '../ui/Label';
import { UserAvatar } from '../ui/UserAvatar';
import { AvatarEditorAlerts } from './AvatarEditorAlerts';
import { useAvatarUploadReconciler } from './useAvatarUploadReconciler';

/** Renders the profile avatar preview, validation, upload progress, and recovery controls. */
export function AvatarEditor() {
  const {
    user,
    inputRef,
    selectedFile,
    localPreviewUrl,
    phase,
    progress,
    errorMsg,
    infoMsg,
    successMsg,
    unresolvedAttemptId,
    otherPendingAttempt,
    canImmediateRetry,
    retryCountdown,
    cancellingOther,
    isBusy,
    blockedByReconciliation,
    statusText,
    describedByIds,
    handleFileSelect,
    handleSaveUpload,
    handleCancelClick,
    handleAbandonOtherPending,
    handleRemoveAvatar,
    reconcileAttempt,
  } = useAvatarUploadReconciler();

  if (!user) return null;

  return (
    <Card id="profile-photo">
      <div className="flex items-start justify-between gap-4 flex-wrap">
        <div>
          <h2 className="section-title mb-0-5!">
            Profile photo
          </h2>
          <p id="avatar-file-hint" className="text-sm text-subtle m-0!">
            JPEG, PNG, or WebP · up to 2 MiB · 32–4096 px · still images only
          </p>
        </div>
      </div>

      <AvatarEditorAlerts
        phase={phase}
        errorMsg={errorMsg}
        infoMsg={infoMsg}
        successMsg={successMsg}
        unresolvedAttemptId={unresolvedAttemptId}
        otherPendingAttempt={otherPendingAttempt}
        canImmediateRetry={canImmediateRetry}
        selectedFile={selectedFile}
        cancellingOther={cancellingOther}
        isBusy={isBusy}
        blockedByReconciliation={blockedByReconciliation}
        retryCountdown={retryCountdown}
        onReconcile={(attemptId) => void reconcileAttempt(attemptId)}
        onAbandonOtherPending={() => void handleAbandonOtherPending()}
        onRetryUpload={() => void handleSaveUpload()}
      />

      <div className="mt-4 flex flex-col gap-4">
        <div className="flex flex-wrap items-center gap-4">
        <UserAvatar
          avatar={user.avatar ?? null}
          name={user.name}
          userId={user.id}
          size={96}
          previewUrl={localPreviewUrl}
        />

          <Button
            type="button"
            variant="secondary"
            className="account-touch-target"
            disabled={isBusy || blockedByReconciliation}
            aria-describedby={describedByIds.join(' ')}
            onClick={() => inputRef.current?.click()}
          >
            Change photo
          </Button>
        </div>

        <div className="min-w-0 ui-flex-col ui-gap-3">
          {user.avatar && !selectedFile ? (
            <div className="text-xs text-subtle tabular-nums">
              Current photo: WebP · {user.avatar.width}×{user.avatar.height} px ·{' '}
              {formatFileSize(user.avatar.size_bytes)} · Updated{' '}
              {formatEventDateTime(user.avatar.updated_at)}
            </div>
          ) : null}

          {/* The native picker is visually hidden; "Change photo" opens it and the label keeps its accessible name. */}
          <div className="sr-only">
            <Label htmlFor="avatar-file-input">
              {user.avatar ? 'Replace photo' : 'Choose photo'}
            </Label>
            <Input
              ref={inputRef}
              id="avatar-file-input"
              type="file"
              tabIndex={-1}
              accept="image/jpeg,image/png,image/webp"
              disabled={isBusy || blockedByReconciliation}
              aria-describedby={describedByIds.join(' ')}
              aria-invalid={Boolean(errorMsg) || undefined}
              onChange={(e) => handleFileSelect(e.target.files)}
            />
          </div>

          {selectedFile ? (
            <div className="text-xs text-muted tabular-nums">
              Selected: <strong>{selectedFile.name}</strong> ({formatFileSize(selectedFile.size)})
            </div>
          ) : null}

          <div className="flex items-center gap-2 flex-wrap">
            {selectedFile ? (
              <>
                <Button
                  variant="primary"
                  size="sm"
                  loading={phase === 'uploading' || phase === 'processing'}
                  disabled={isBusy || blockedByReconciliation || retryCountdown > 0}
                  onClick={() => void handleSaveUpload()}
                >
                  <UploadCloud size={15} aria-hidden="true" />
                  {phase === 'conflict_412' ? 'Confirm save' : 'Save photo'}
                </Button>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={
                    phase === 'reconciling' || phase === 'cancelling' || phase === 'removing'
                  }
                  onClick={handleCancelClick}
                >
                  <XCircle size={15} aria-hidden="true" />
                  Cancel
                </Button>
              </>
            ) : null}

            {user.avatar && phase !== 'uploading' && phase !== 'processing' ? (
              <Button
                variant="destructive-outline"
                size="sm"
                loading={phase === 'removing'}
                disabled={isBusy || blockedByReconciliation}
                onClick={() => void handleRemoveAvatar()}
              >
                <Trash2 size={14} aria-hidden="true" />
                {phase === 'conflict_412' ? 'Confirm deletion' : 'Delete photo'}
              </Button>
            ) : null}
          </div>

          <div aria-live="polite" className="text-xs text-muted">
            {statusText ? (
              <div className="flex flex-col gap-2 mt-1">
                <div className="flex items-center gap-2" role="status">
                  <Loader2 size={15} className="spin" aria-hidden="true" />
                  <span>{statusText}</span>
                </div>
                {phase === 'uploading' || phase === 'processing' ? (
                  <progress
                    className="w-full"
                    value={progress}
                    max={100}
                    aria-label="Profile photo upload progress"
                  />
                ) : null}
              </div>
            ) : null}
          </div>
        </div>
      </div>
    </Card>
  );
}
