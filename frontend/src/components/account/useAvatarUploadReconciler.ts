import { useCallback, useEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';
import { useAuth } from '../../context/AuthContext';
import { useI18n } from '../../i18n/I18nContext';
import { getCurrentLocale, translate } from '../../i18n/localeStore';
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
import type {
  AvatarUploadErrorPayload,
  AvatarUploadStatusView,
  UserView,
} from '../../types/api';
import {
  MAX_RECONCILE_LOOPS,
  safeCreatePreviewUrl,
  safeRevokePreviewUrl,
  validateAvatarFile,
} from './avatarFileValidation';
import type { EditorPhase } from './avatarFileValidation';

export interface UseAvatarUploadReconcilerResult {
  user: UserView | null;
  inputRef: RefObject<HTMLInputElement | null>;
  selectedFile: File | null;
  localPreviewUrl: string | null;
  phase: EditorPhase;
  progress: number;
  errorMsg: string | null;
  infoMsg: string | null;
  successMsg: string | null;
  unresolvedAttemptId: string | null;
  otherPendingAttempt: AvatarUploadErrorPayload | null;
  canImmediateRetry: boolean;
  retryCountdown: number;
  cancellingOther: boolean;
  isBusy: boolean;
  blockedByReconciliation: boolean;
  statusText: string | null;
  describedByIds: string[];
  handleFileSelect: (fileList: FileList | null) => void;
  handleSaveUpload: () => Promise<void>;
  handleCancelClick: () => void;
  handleAbandonOtherPending: () => Promise<void>;
  handleRemoveAvatar: () => Promise<void>;
  reconcileAttempt: (
    attemptId: string,
    options?: { fromCancel?: boolean },
  ) => Promise<'committed' | 'resolved' | 'pending_reconcile'>;
}

/** Manages avatar file selection, chunked upload state, 412 conflict recovery, and attempt reconciliation. */
export function useAvatarUploadReconciler(): UseAvatarUploadReconcilerResult {
  const { user, refreshUser, setUserDirectly } = useAuth();
  const { t } = useI18n();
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
            setErrorMsg(translate(getCurrentLocale(), 'me.avatar.reconcileSyncError'));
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
              ? translate(getCurrentLocale(), 'me.avatar.reconcileCommittedCancel')
              : translate(getCurrentLocale(), 'me.avatar.reconcileCommittedPrev'),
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
              ? translate(getCurrentLocale(), 'me.avatar.reconcileRetiredCancel')
              : translate(getCurrentLocale(), 'me.avatar.reconcileRetiredPrev'),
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
              ? translate(getCurrentLocale(), 'me.avatar.reconcileRetiredCancel')
              : translate(getCurrentLocale(), 'me.avatar.reconcileCleanedPrev'),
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
              setSuccessMsg(translate(getCurrentLocale(), 'me.avatar.reconcileAlreadyCommitted'));
              return 'committed';
            }
            if (abandonErr.status === 412 || abandonErr.code === 'avatar_version_conflict') {
              if (loop < MAX_RECONCILE_LOOPS) {
                continue;
              }
              setUnresolvedAttemptId(attemptId);
              setPhase('needs_reconciliation');
              setErrorMsg(translate(getCurrentLocale(), 'me.avatar.reconcileVersionConflict'));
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
    if (!user) return;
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
          setInfoMsg(translate(getCurrentLocale(), 'me.avatar.abortCancelled'));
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
              setSuccessMsg(translate(getCurrentLocale(), 'me.avatar.abortCommitted'));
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
      setSuccessMsg(translate(getCurrentLocale(), 'me.avatar.uploadSuccess'));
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
      setErrorMsg(translate(getCurrentLocale(), 'me.avatar.conflict412Save'));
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
      setErrorMsg(translate(getCurrentLocale(), 'me.avatar.inProgressOther'));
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
    if (!user || !selectedFile || isBusy || blockedByReconciliation || retryCountdown > 0) return;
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
    if (!user || !otherPendingAttempt || isBusy) return;
    setCancellingOther(true);
    setErrorMsg(null);
    setInfoMsg(null);

    const version = user.avatar_version ?? '0';
    try {
      const res = await abandonAvatarUpload(otherPendingAttempt.attempt_id, version);
      if (!mountedRef.current) return;
      applyStatusSnapshot(res);
      setOtherPendingAttempt(null);
      setInfoMsg(translate(getCurrentLocale(), 'me.avatar.abandonOtherDone'));
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof ApiError) {
        if (err.code === 'avatar_already_committed') {
          await refreshUser();
          if (!mountedRef.current) return;
          setOtherPendingAttempt(null);
          setInfoMsg(translate(getCurrentLocale(), 'me.avatar.abandonOtherCommitted'));
          return;
        }
        if (err.status === 412 || err.code === 'avatar_version_conflict') {
          await refreshUser();
          if (!mountedRef.current) return;
          setOtherPendingAttempt(null);
          setErrorMsg(translate(getCurrentLocale(), 'me.avatar.abandonOtherVersionConflict'));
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
    if (!user || !user.avatar || isBusy || blockedByReconciliation) return;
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
      setSuccessMsg(translate(getCurrentLocale(), 'me.avatar.removedSuccess'));
    } catch (err) {
      if (!mountedRef.current) return;
      if (err instanceof ApiError && (err.status === 412 || err.code === 'avatar_version_conflict')) {
        const latest = await refreshUser();
        if (!mountedRef.current) return;
        if (latest && !latest.avatar) {
          setPhase('idle');
          setInfoMsg(translate(getCurrentLocale(), 'me.avatar.alreadyRemovedInfo'));
          return;
        }
        setPhase('conflict_412');
        setErrorMsg(translate(getCurrentLocale(), 'me.avatar.conflict412Remove'));
        return;
      }
      setPhase('idle');
      setErrorMsg(getFriendlyErrorMessage(err));
    }
  };

  const statusText =
    phase === 'uploading'
      ? t('me.avatar.statusUploading', { progress })
      : phase === 'processing'
        ? t('me.avatar.statusProcessing')
        : phase === 'reconciling'
          ? t('me.avatar.statusReconciling')
          : phase === 'cancelling'
            ? t('me.avatar.statusCancelling')
            : phase === 'removing'
              ? t('me.avatar.statusRemoving')
              : null;

  const describedByIds = ['avatar-file-hint'];
  if (errorMsg) {
    describedByIds.push('avatar-editor-error');
  }

  return {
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
  };
}
