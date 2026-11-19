import { Loader2, Trash2, UploadCloud, XCircle } from 'lucide-react';
import { formatEventDateTime, formatFileSize } from '../../lib/format';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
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
    <Card>
      <div className="flex items-start justify-between gap-4 flex-wrap">
        <div>
          <h2 className="section-title" style={{ marginBottom: 4 }}>
            Ảnh đại diện
          </h2>
          <p id="avatar-file-hint" className="text-sm text-subtle" style={{ margin: 0 }}>
            JPEG, PNG hoặc WebP · tối đa 2 MiB · 32–4096 px · ảnh tĩnh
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

      <div className="mt-4 flex items-start gap-5 flex-wrap">
        <UserAvatar
          avatar={user.avatar ?? null}
          name={user.name}
          userId={user.id}
          size={96}
          previewUrl={localPreviewUrl}
        />

        <div className="flex-col gap-3" style={{ flex: '1 1 260px', minWidth: 0 }}>
          {user.avatar && !selectedFile ? (
            <div className="text-xs text-subtle tabular-nums">
              Ảnh hiện tại: WebP · {user.avatar.width}×{user.avatar.height} px ·{' '}
              {formatFileSize(user.avatar.size_bytes)} · Cập nhật{' '}
              {formatEventDateTime(user.avatar.updated_at)}
            </div>
          ) : null}

          <div className="field">
            <label htmlFor="avatar-file-input" className="field-label">
              {user.avatar ? 'Thay ảnh' : 'Chọn ảnh'}
            </label>
            <input
              ref={inputRef}
              id="avatar-file-input"
              type="file"
              accept="image/jpeg,image/png,image/webp"
              disabled={isBusy || blockedByReconciliation}
              aria-describedby={describedByIds.join(' ')}
              aria-invalid={Boolean(errorMsg) || undefined}
              className="input"
              style={{ maxWidth: 420, padding: '8px 12px' }}
              onChange={(e) => handleFileSelect(e.target.files)}
            />
          </div>

          {selectedFile ? (
            <div className="text-xs text-muted tabular-nums">
              Đã chọn: <strong>{selectedFile.name}</strong> ({formatFileSize(selectedFile.size)})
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
                  {phase === 'conflict_412' ? 'Xác nhận lưu ảnh' : 'Lưu ảnh'}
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
                  Hủy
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
                {phase === 'conflict_412' ? 'Xác nhận xóa ảnh' : 'Xóa ảnh'}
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
                  <div className="progress-track" aria-hidden="true">
                    <div className="progress-fill" style={{ width: `${progress}%` }} />
                  </div>
                ) : null}
              </div>
            ) : null}
          </div>
        </div>
      </div>
    </Card>
  );
}
