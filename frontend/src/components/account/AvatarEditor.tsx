import { useCallback, useEffect, useRef, useState } from 'react';
import { Loader2, RefreshCw, Trash2, UploadCloud, XCircle } from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import {
  abandonAvatarUpload,
  ApiError,
  deleteMyAvatar,
  getAvatarUploadStatus,
  uploadAvatarFile,
} from '../../lib/api';
import {
  clearPendingAvatarAttempt,
  generateUploadAttemptId,
  loadPendingAvatarAttempt,
  savePendingAvatarAttempt,
} from '../../lib/avatarCache';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime, formatFileSize } from '../../lib/format';
import type { AvatarUploadErrorPayload, AvatarUploadStatusView, UserView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { UserAvatar } from '../ui/UserAvatar';

const MAX_AVATAR_SIZE_BYTES = 2 * 1024 * 1024; // 2 MiB
const ALLOWED_AVATAR_MIME_TYPES = new Set(['image/jpeg', 'image/png', 'image/webp']);
const ALLOWED_AVATAR_EXTENSIONS = ['.jpg', '.jpeg', '.png', '.webp'];
const MAX_RECONCILE_LOOPS = 2;

type EditorPhase =
  | 'idle'
  | 'uploading'
  | 'processing'
  | 'reconciling'
  | 'cancelling'
  | 'removing'
  | 'needs_reconciliation'
  | 'conflict_412';

function validateAvatarFile(file: File): string | null {
  if (file.size <= 0) {
    return 'Tệp ảnh không hợp lệ (dung lượng 0 byte).';
  }
  if (file.size > MAX_AVATAR_SIZE_BYTES) {
    return 'Ảnh vượt quá dung lượng tối đa 2 MiB.';
  }
  if (file.type) {
    if (!ALLOWED_AVATAR_MIME_TYPES.has(file.type.toLowerCase())) {
      return 'Chỉ chấp nhận tệp ảnh JPEG, PNG hoặc WebP.';
    }
    return null;
  }
  const lower = file.name.toLowerCase();
  if (!ALLOWED_AVATAR_EXTENSIONS.some((ext) => lower.endsWith(ext))) {
    return 'Chỉ chấp nhận tệp ảnh JPEG, PNG hoặc WebP.';
  }
  return null;
}

function safeCreatePreviewUrl(file: File): string | null {
  if (typeof URL === 'undefined' || typeof URL.createObjectURL !== 'function') {
    return null;
  }
  try {
    return URL.createObjectURL(file);
  } catch {
    return null;
  }
}

function safeRevokePreviewUrl(url: string | null): void {
  if (!url) return;
  if (typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
    try {
      URL.revokeObjectURL(url);
    } catch {
      // Ignore cleanup errors.
    }
  }
}

export function AvatarEditor() {
  const { user, refreshUser, setUserDirectly } = useAuth();
  const inputRef = useRef<HTMLInputElement | null>(null);
  const uploadAbortRef = useRef<AbortController | null>(null);
  const inFlightAttemptRef = useRef<{ attemptId: string; baseVersion: string } | null>(null);
  const userAbortedRef = useRef(false);
  const mountedRef = useRef(true);
  const initializedUserRef = useRef<string | null>(null);

  const [selectedFile, setSelectedFile] = useState<File | null>(null);
  const [localPreviewUrl, setLocalPreviewUrl] = useState<string | null>(null);
  const [phase, setPhase] = useState<EditorPhase>('idle');
  const [progress, setProgress] = useState<number>(0);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [infoMsg, setInfoMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [unresolvedAttemptId, setUnresolvedAttemptId] = useState<string | null>(() =>
    user ? loadPendingAvatarAttempt(user.id) : null,
  );
  const [otherPendingAttempt, setOtherPendingAttempt] =
    useState<AvatarUploadErrorPayload | null>(null);
  const [canImmediateRetry, setCanImmediateRetry] = useState(false);
  const [retryCountdown, setRetryCountdown] = useState<number>(0);
  const [cancellingOther, setCancellingOther] = useState(false);

  const clearInputValue = () => {
    if (inputRef.current) {
      inputRef.current.value = '';
    }
  };

  const resetLocalSelection = useCallback(() => {
    setSelectedFile(null);
    setLocalPreviewUrl((prev) => {
      safeRevokePreviewUrl(prev);
      return null;
    });
    clearInputValue();
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      uploadAbortRef.current?.abort();
    };
  }, []);

  useEffect(() => {
    return () => {
      safeRevokePreviewUrl(localPreviewUrl);
    };
  }, [localPreviewUrl]);

  useEffect(() => {
    if (retryCountdown <= 0) return;
    const timer = window.setInterval(() => {
      setRetryCountdown((prev) => (prev <= 1 ? 0 : prev - 1));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [retryCountdown]);

  const applyStatusSnapshot = useCallback(
    (statusView: AvatarUploadStatusView, baseUser?: UserView | null) => {
      const targetUser = baseUser ?? user;
      if (!targetUser) return;
      setUserDirectly({
        ...targetUser,
        avatar_version: statusView.avatar_version,
        avatar: statusView.avatar,
      });
    },
    [user, setUserDirectly],
  );

  const reconcileAttempt = useCallback(
    async (
      attemptId: string,
      options?: { fromCancel?: boolean },
    ): Promise<'committed' | 'resolved' | 'pending_reconcile'> => {
      if (!user) return 'pending_reconcile';
      setPhase('reconciling');
      setErrorMsg(null);
      setInfoMsg(null);

      for (let loop = 1; loop <= MAX_RECONCILE_LOOPS; loop += 1) {
        if (!mountedRef.current) return 'pending_reconcile';

        let statusRes: AvatarUploadStatusView | 'not_found';
        let latestMe;
        try {
          latestMe = await refreshUser();
          if (!latestMe) {
            if (!mountedRef.current) return 'pending_reconcile';
            setUnresolvedAttemptId(attemptId);
            setPhase('needs_reconciliation');
            setErrorMsg('Không thể đồng bộ trạng thái tài khoản. Vui lòng bấm Kiểm tra lại.');
            return 'pending_reconcile';
          }
          try {
            statusRes = await getAvatarUploadStatus(attemptId);
          } catch (statusErr) {
            if (statusErr instanceof ApiError && statusErr.status === 404) {
              statusRes = 'not_found';
            } else {
              throw statusErr;
            }
          }
        } catch (err) {
          if (!mountedRef.current) return 'pending_reconcile';
          setUnresolvedAttemptId(attemptId);
          setPhase('needs_reconciliation');
          setErrorMsg(getFriendlyErrorMessage(err));
          return 'pending_reconcile';
        }

        if (!mountedRef.current) return 'pending_reconcile';

        if (statusRes !== 'not_found' && statusRes.status === 'active') {
          clearPendingAvatarAttempt();
          setUnresolvedAttemptId(null);
          applyStatusSnapshot(statusRes, latestMe);
          await refreshUser();
          if (!mountedRef.current) return 'committed';
          resetLocalSelection();
          setPhase('idle');
          setCanImmediateRetry(false);
          setSuccessMsg(
            options?.fromCancel
              ? 'Ảnh đại diện đã kịp hoàn tất lưu trước khi hủy.'
              : 'Ảnh đại diện từ lần tải trước đã hoàn tất lưu thành công.',
          );
          return 'committed';
        }

        if (statusRes !== 'not_found' && statusRes.status === 'retired') {
          clearPendingAvatarAttempt();
          setUnresolvedAttemptId(null);
          applyStatusSnapshot(statusRes, latestMe);
          setPhase('idle');
          setCanImmediateRetry(Boolean(selectedFile));
          setInfoMsg(
            options?.fromCancel
              ? 'Đã hủy lần tải ảnh.'
              : 'Lần tải ảnh trước đã kết thúc. Bạn có thể chọn hoặc lưu ảnh mới.',
          );
          return 'resolved';
        }

        // Step 4: pending or 404 -> abandon via API-60 with latest version
        const versionToMatch =
          latestMe.avatar_version ??
          (statusRes !== 'not_found' ? statusRes.avatar_version : undefined) ??
          '0';

        try {
          const abandonRes = await abandonAvatarUpload(attemptId, versionToMatch);
          if (!mountedRef.current) return 'pending_reconcile';
          clearPendingAvatarAttempt();
          setUnresolvedAttemptId(null);
          applyStatusSnapshot(abandonRes, latestMe);
          setPhase('idle');
          setCanImmediateRetry(Boolean(selectedFile));
          setInfoMsg(
            options?.fromCancel
              ? 'Đã hủy lần tải ảnh.'
              : 'Đã dọn lần tải ảnh dở dang trước đó. Bạn có thể tải ảnh mới.',
          );
          return 'resolved';
        } catch (abandonErr) {
          if (!mountedRef.current) return 'pending_reconcile';
          if (abandonErr instanceof ApiError) {
            if (abandonErr.code === 'avatar_already_committed') {
              clearPendingAvatarAttempt();
              setUnresolvedAttemptId(null);
              await refreshUser();
              if (!mountedRef.current) return 'committed';
              resetLocalSelection();
              setPhase('idle');
              setCanImmediateRetry(false);
              setSuccessMsg('Ảnh đại diện đã hoàn tất lưu thành công.');
              return 'committed';
            }
            if (abandonErr.status === 412 || abandonErr.code === 'avatar_version_conflict') {
              if (loop < MAX_RECONCILE_LOOPS) {
                continue;
              }
              setUnresolvedAttemptId(attemptId);
              setPhase('needs_reconciliation');
              setErrorMsg(
                'Không thể đồng bộ phiên bản ảnh đại diện sau 2 lần kiểm tra. Vui lòng bấm Kiểm tra lại.',
              );
              return 'pending_reconcile';
            }
          }
          setUnresolvedAttemptId(attemptId);
          setPhase('needs_reconciliation');
          setErrorMsg(getFriendlyErrorMessage(abandonErr));
          return 'pending_reconcile';
        }
      }

      return 'pending_reconcile';
    },
    [applyStatusSnapshot, refreshUser, resetLocalSelection, selectedFile, user],
  );

  useEffect(() => {
    if (!user) {
      initializedUserRef.current = null;
      return;
    }
    if (initializedUserRef.current === user.id) return;
    initializedUserRef.current = user.id;

    const pending = loadPendingAvatarAttempt(user.id);
    if (pending) {
      Promise.resolve().then(() => {
        if (mountedRef.current) {
          setUnresolvedAttemptId(pending);
          void reconcileAttempt(pending);
        }
      });
    }
  }, [user, reconcileAttempt]);

  if (!user) return null;

  const isBusy =
    phase === 'uploading' ||
    phase === 'processing' ||
    phase === 'reconciling' ||
    phase === 'cancelling' ||
    phase === 'removing' ||
    cancellingOther;

  const blockedByReconciliation =
    unresolvedAttemptId !== null || phase === 'needs_reconciliation' || phase === 'reconciling';

  const handleFileSelect = (fileList: FileList | null) => {
    setErrorMsg(null);
    setInfoMsg(null);
    setSuccessMsg(null);
    setCanImmediateRetry(false);
    setOtherPendingAttempt(null);
    if (phase === 'conflict_412') {
      setPhase('idle');
    }

    const file = fileList?.[0] ?? null;
    if (!file) {
      resetLocalSelection();
      return;
    }

    const validationError = validateAvatarFile(file);
    if (validationError) {
      resetLocalSelection();
      setErrorMsg(validationError);
      return;
    }

    const preview = safeCreatePreviewUrl(file);
    setSelectedFile(file);
    setLocalPreviewUrl((prev) => {
      safeRevokePreviewUrl(prev);
      return preview;
    });
  };

  const executeUploadAttempt = async (
    file: File,
    avatarVersion: string,
    autoRetriedCount: number,
  ): Promise<void> => {
    const attemptId = generateUploadAttemptId();
    savePendingAvatarAttempt(attemptId, user.id);

    const controller = new AbortController();
    uploadAbortRef.current = controller;
    inFlightAttemptRef.current = { attemptId, baseVersion: avatarVersion };
    userAbortedRef.current = false;

    setPhase('uploading');
    setProgress(0);
    setErrorMsg(null);
    setInfoMsg(null);
    setSuccessMsg(null);
    setOtherPendingAttempt(null);
    setCanImmediateRetry(false);

    const outcome = await uploadAvatarFile({
      file,
      avatarVersion,
      attemptId,
      signal: controller.signal,
      onProgress: (pct) => {
        if (mountedRef.current) {
          setProgress(pct);
        }
      },
      onUploadBytesComplete: () => {
        if (mountedRef.current && !userAbortedRef.current) {
          setPhase('processing');
        }
      },
    });

    if (uploadAbortRef.current === controller) {
      uploadAbortRef.current = null;
    }

    if (!mountedRef.current) {
      return;
    }

    if (outcome.kind === 'aborted') {
      inFlightAttemptRef.current = null;
      if (userAbortedRef.current) {
        setPhase('cancelling');
        try {
          const abandonRes = await abandonAvatarUpload(attemptId, avatarVersion);
          if (!mountedRef.current) return;
          clearPendingAvatarAttempt();
          setUnresolvedAttemptId(null);
          applyStatusSnapshot(abandonRes);
          setPhase('idle');
          setInfoMsg('Đã hủy tải ảnh lên.');
        } catch (abandonErr) {
          if (!mountedRef.current) return;
          if (abandonErr instanceof ApiError) {
            if (abandonErr.code === 'avatar_already_committed') {
              clearPendingAvatarAttempt();
              setUnresolvedAttemptId(null);
              await refreshUser();
              if (!mountedRef.current) return;
              resetLocalSelection();
              setPhase('idle');
              setSuccessMsg('Ảnh đã kịp lưu hoàn tất trước khi hủy.');
              return;
            }
            if (abandonErr.status === 412 || abandonErr.code === 'avatar_version_conflict') {
              await reconcileAttempt(attemptId, { fromCancel: true });
              return;
            }
          }
          setUnresolvedAttemptId(attemptId);
          setPhase('needs_reconciliation');
          setErrorMsg(getFriendlyErrorMessage(abandonErr));
        }
      }
      return;
    }

    inFlightAttemptRef.current = null;

    if (outcome.kind === 'success') {
      clearPendingAvatarAttempt();
      setUnresolvedAttemptId(null);
      setUserDirectly(outcome.user);
      resetLocalSelection();
      setPhase('idle');
      setProgress(0);
      setSuccessMsg('Cập nhật ảnh đại diện thành công.');
      return;
    }

    if (outcome.kind === 'validation_rejected') {
      clearPendingAvatarAttempt();
      setUnresolvedAttemptId(null);
      setPhase('idle');
      setProgress(0);
      setErrorMsg(getFriendlyErrorMessage(outcome.error));
      return;
    }

    if (outcome.kind === 'unauthorized' || outcome.kind === 'forbidden') {
      clearPendingAvatarAttempt();
      setUnresolvedAttemptId(null);
      setPhase('idle');
      setProgress(0);
      setErrorMsg(getFriendlyErrorMessage(outcome.error));
      return;
    }

    if (outcome.kind === 'rate_limited') {
      clearPendingAvatarAttempt();
      setUnresolvedAttemptId(null);
      setPhase('idle');
      setProgress(0);
      if (outcome.retryAfterSeconds && outcome.retryAfterSeconds > 0) {
        setRetryCountdown(Math.ceil(outcome.retryAfterSeconds));
      }
      setErrorMsg(getFriendlyErrorMessage(outcome.error));
      return;
    }

    if (outcome.kind === 'version_conflict') {
      clearPendingAvatarAttempt();
      setUnresolvedAttemptId(null);
      await refreshUser();
      if (!mountedRef.current) return;
      setPhase('conflict_412');
      setProgress(0);
      setErrorMsg(
        'Ảnh đại diện vừa thay đổi ở nơi khác. Hệ thống đã tải trạng thái mới nhất — vui lòng kiểm tra và bấm Lưu ảnh lại nếu bạn vẫn muốn thay thế.',
      );
      return;
    }

    if (outcome.kind === 'in_progress') {
      if (outcome.pendingUpload?.attempt_id === attemptId) {
        await reconcileAttempt(attemptId);
        return;
      }
      clearPendingAvatarAttempt();
      setUnresolvedAttemptId(null);
      setPhase('idle');
      setProgress(0);
      setOtherPendingAttempt(outcome.pendingUpload);
      setErrorMsg('Đang có một lần tải ảnh chưa hoàn tất từ phiên hoặc tab khác.');
      return;
    }

    if (outcome.kind === 'retired_failure') {
      clearPendingAvatarAttempt();
      setUnresolvedAttemptId(null);
      const is503Retired = outcome.error.status === 503;
      if (is503Retired && autoRetriedCount === 0 && !userAbortedRef.current) {
        await executeUploadAttempt(file, avatarVersion, 1);
        return;
      }
      setPhase('idle');
      setProgress(0);
      setCanImmediateRetry(true);
      setErrorMsg(getFriendlyErrorMessage(outcome.error));
      return;
    }

    // Uncertain outcome: 408 / 502 / 504 / 500 / 503 without retired / network error
    setProgress(0);
    setUnresolvedAttemptId(attemptId);
    await reconcileAttempt(attemptId);
  };

  const handleSaveUpload = async () => {
    if (!selectedFile || isBusy || blockedByReconciliation || retryCountdown > 0) return;
    await executeUploadAttempt(selectedFile, user.avatar_version ?? '0', 0);
  };

  const handleCancelClick = () => {
    if (phase === 'uploading' || phase === 'processing') {
      userAbortedRef.current = true;
      uploadAbortRef.current?.abort();
      return;
    }
    if (!isBusy) {
      resetLocalSelection();
      setErrorMsg(null);
      setInfoMsg(null);
      setCanImmediateRetry(false);
    }
  };

  const handleAbandonOtherPending = async () => {
    if (!otherPendingAttempt || isBusy) return;
    setCancellingOther(true);
    setErrorMsg(null);
    setInfoMsg(null);

    const version = user.avatar_version ?? '0';
    try {
      const res = await abandonAvatarUpload(otherPendingAttempt.attempt_id, version);
      if (!mountedRef.current) return;
      applyStatusSnapshot(res);
      setOtherPendingAttempt(null);
      setInfoMsg('Đã hủy lần tải ảnh đang chờ. Bạn có thể thử lưu ảnh lại ngay.');
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof ApiError) {
        if (err.code === 'avatar_already_committed') {
          await refreshUser();
          if (!mountedRef.current) return;
          setOtherPendingAttempt(null);
          setInfoMsg('Lần tải ảnh đang chờ đã hoàn tất lưu trước đó.');
          return;
        }
        if (err.status === 412 || err.code === 'avatar_version_conflict') {
          await refreshUser();
          if (!mountedRef.current) return;
          setOtherPendingAttempt(null);
          setErrorMsg(
            'Trạng thái ảnh đại diện vừa thay đổi. Hệ thống đã đồng bộ lại — vui lòng thử lại.',
          );
          return;
        }
      }
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      if (mountedRef.current) {
        setCancellingOther(false);
      }
    }
  };

  const handleRemoveAvatar = async () => {
    if (!user.avatar || isBusy || blockedByReconciliation) return;
    setPhase('removing');
    setErrorMsg(null);
    setInfoMsg(null);
    setSuccessMsg(null);
    setOtherPendingAttempt(null);

    try {
      const updated = await deleteMyAvatar(user.avatar_version ?? '0');
      if (!mountedRef.current) return;
      setUserDirectly(updated);
      resetLocalSelection();
      setPhase('idle');
      setSuccessMsg('Đã xóa ảnh đại diện.');
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof ApiError && (err.status === 412 || err.code === 'avatar_version_conflict')) {
        const latest = await refreshUser();
        if (!mountedRef.current) return;
        if (latest && !latest.avatar) {
          setPhase('idle');
          setInfoMsg('Ảnh đại diện đã được gỡ trước đó.');
          return;
        }
        setPhase('conflict_412');
        setErrorMsg(
          'Ảnh đại diện vừa thay đổi ở phiên khác. Vui lòng kiểm tra ảnh hiện tại và xác nhận lại nếu bạn vẫn muốn xóa.',
        );
        return;
      }
      setPhase('idle');
      setErrorMsg(getFriendlyErrorMessage(err));
    }
  };

  const statusText =
    phase === 'uploading'
      ? `Đang tải ảnh lên (${progress}%)...`
      : phase === 'processing'
        ? 'Đang xử lý ảnh...'
        : phase === 'reconciling'
          ? 'Đang kiểm tra trạng thái lần tải ảnh...'
          : phase === 'cancelling'
            ? 'Đang hủy lần tải ảnh...'
            : phase === 'removing'
              ? 'Đang xóa ảnh đại diện...'
              : null;

  const describedByIds = ['avatar-file-hint'];
  if (errorMsg) {
    describedByIds.push('avatar-editor-error');
  }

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

      {errorMsg ? (
        <Alert
          tone="destructive"
          className="mt-4"
          action={
            phase === 'needs_reconciliation' && unresolvedAttemptId ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() => void reconcileAttempt(unresolvedAttemptId)}
              >
                <RefreshCw size={14} aria-hidden="true" />
                Kiểm tra lại
              </Button>
            ) : otherPendingAttempt ? (
              <Button
                size="sm"
                variant="outline"
                loading={cancellingOther}
                onClick={() => void handleAbandonOtherPending()}
              >
                Hủy lần tải đang chờ
              </Button>
            ) : canImmediateRetry && selectedFile ? (
              <Button
                size="sm"
                variant="outline"
                disabled={isBusy || blockedByReconciliation || retryCountdown > 0}
                onClick={() => void handleSaveUpload()}
              >
                Thử lại ngay
              </Button>
            ) : undefined
          }
        >
          <div id="avatar-editor-error">{errorMsg}</div>
          {otherPendingAttempt?.upload_expires_at ? (
            <div className="text-xs mt-1">
              Hết hạn chờ lúc: {formatEventDateTime(otherPendingAttempt.upload_expires_at)}
            </div>
          ) : null}
          {retryCountdown > 0 ? (
            <div className="text-xs mt-1 tabular-nums">
              Vui lòng chờ {retryCountdown} giây trước khi thử lại.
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
