import { useEffect, useRef, useState } from 'react';
import { Download, FileText, Trash2, UploadCloud, XCircle } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import { getCurrentLocale, translate } from '../../i18n/localeStore';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { Badge, Card } from '../ui/Card';
import { Modal } from '../ui/Modal';
import { ApiError } from '../../lib/api';
import { formatEventDateTime, formatFileSize } from '../../lib/format';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { resolveSlideContentType, validateSlideFile } from '../../lib/validation';
import {
  completeSubmissionFileUpload,
  deleteSubmissionFile,
  extractPresignedDownloadUrl,
  getOwnSubmissionFileDownloadUrl,
  initSubmissionFileUpload,
} from '../../lib/submissionFilesApi';
import type { EventStatus, SubmissionFileView, SubmissionStatus } from '../../types/api';

type UploadStage = 'idle' | 'selected' | 'initializing' | 'uploading' | 'verifying' | 'error';
type UploadFailureKind = 'init' | 'put' | 'verify_transient' | 'verify_rejected' | null;

function isTransientVerifyError(err: unknown): boolean {
  if (!(err instanceof ApiError)) return false;
  return (
    err.status === 503 ||
    err.status === 500 ||
    err.status === 502 ||
    err.status === 504 ||
    err.status === 408 ||
    err.status === 429 ||
    err.status === 0
  );
}

function formatSlideErrorMessage(err: unknown, phase: 'init' | 'put' | 'verify'): string {
  const locale = getCurrentLocale();
  if (err instanceof ApiError) {
    if (err.status === 500 || err.code === 'internal_server_error') {
      const base = translate(locale, 'me.submissions.uploader.errorServer500');
      return err.requestId
        ? translate(locale, 'me.submissions.uploader.errorServer500WithReq', {
            base,
            reqId: err.requestId,
          })
        : base;
    }
    if (phase === 'verify' && (err.status === 503 || err.code === 'service_unavailable')) {
      return translate(locale, 'me.submissions.uploader.errorVerify503');
    }
  }
  return getFriendlyErrorMessage(err);
}

export function SlideUploader({
  submissionId,
  activeFile,
  canManageFiles,
  eventStatus,
  submissionStatus,
  materialsClosesAt,
  onChanged,
}: {
  submissionId: string;
  activeFile: SubmissionFileView | null;
  canManageFiles: boolean;
  eventStatus?: EventStatus;
  submissionStatus?: SubmissionStatus;
  materialsClosesAt?: string | null;
  onChanged: () => Promise<void> | void;
}) {
  const { t } = useI18n();
  const inputRef = useRef<HTMLInputElement | null>(null);
  const xhrRef = useRef<XMLHttpRequest | null>(null);

  const [selectedFile, setSelectedFile] = useState<File | null>(null);
  const [stage, setStage] = useState<UploadStage>('idle');
  const [failureKind, setFailureKind] = useState<UploadFailureKind>(null);
  const [progress, setProgress] = useState<number>(0);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [pendingFileId, setPendingFileId] = useState<string | null>(null);
  const [retryCountdown, setRetryCountdown] = useState<number>(0);
  const [downloadUrl, setDownloadUrl] = useState<string | null>(null);
  const [loadingDownload, setLoadingDownload] = useState(false);
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false);
  const [deleting, setDeleting] = useState(false);

  const isBusy = stage === 'initializing' || stage === 'uploading' || stage === 'verifying';
  const canRetryVerify =
    canManageFiles &&
    stage === 'error' &&
    failureKind === 'verify_transient' &&
    pendingFileId !== null;
  const canRetryFreshUpload =
    canManageFiles &&
    stage === 'error' &&
    failureKind !== 'verify_transient' &&
    selectedFile !== null;

  useEffect(() => {
    return () => {
      xhrRef.current?.abort();
    };
  }, []);

  useEffect(() => {
    if (retryCountdown <= 0) return;
    const timer = window.setInterval(() => {
      setRetryCountdown((prev) => (prev <= 1 ? 0 : prev - 1));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [retryCountdown]);

  const clearInputValue = () => {
    if (inputRef.current) {
      inputRef.current.value = '';
    }
  };

  const handleClearSelection = () => {
    setSelectedFile(null);
    setPendingFileId(null);
    setFailureKind(null);
    setErrorMsg(null);
    setRetryCountdown(0);
    setProgress(0);
    setStage('idle');
    clearInputValue();
  };

  const handleFileSelect = (fileList: FileList | null) => {
    setErrorMsg(null);
    setSuccessMsg(null);
    setPendingFileId(null);
    setFailureKind(null);
    setRetryCountdown(0);
    setProgress(0);
    const file = fileList?.[0] ?? null;
    if (!file) {
      setSelectedFile(null);
      setStage('idle');
      return;
    }
    const validationErr = validateSlideFile(file);
    if (validationErr) {
      setSelectedFile(null);
      setStage('idle');
      clearInputValue();
      setErrorMsg(validationErr);
      return;
    }
    setSelectedFile(file);
    setStage('selected');
  };

  const uploadViaXhr = (
    url: string,
    file: File,
    headers?: Record<string, string>,
  ): Promise<void> => {
    return new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      xhrRef.current = xhr;
      xhr.open('PUT', url, true);

      // Never send Authorization header on presigned S3/R2 object-storage PUTs.
      const resolvedHeaders = headers ? { ...headers } : {};
      const hasContentType = Object.keys(resolvedHeaders).some(
        (k) => k.toLowerCase() === 'content-type',
      );
      if (!hasContentType) {
        resolvedHeaders['Content-Type'] = resolveSlideContentType(file);
      }
      for (const [key, val] of Object.entries(resolvedHeaders)) {
        if (key.toLowerCase() === 'authorization' || key.toLowerCase() === 'host') {
          continue;
        }
        xhr.setRequestHeader(key, val);
      }

      xhr.upload.onprogress = (evt) => {
        if (evt.lengthComputable && evt.total > 0) {
          setProgress(Math.min(100, Math.round((evt.loaded / evt.total) * 100)));
        }
      };

      xhr.onload = () => {
        xhrRef.current = null;
        const locale = getCurrentLocale();
        if (xhr.status >= 200 && xhr.status < 300) {
          setProgress(100);
          resolve();
        } else if (xhr.status === 403) {
          reject(new Error(translate(locale, 'me.submissions.uploader.xhr403')));
        } else {
          reject(
            new Error(
              translate(locale, 'me.submissions.uploader.xhrHttpFail', { status: xhr.status }),
            ),
          );
        }
      };

      xhr.onerror = () => {
        xhrRef.current = null;
        reject(new Error(translate(getCurrentLocale(), 'me.submissions.uploader.xhrNetwork')));
      };

      xhr.ontimeout = () => {
        xhrRef.current = null;
        reject(new Error(translate(getCurrentLocale(), 'me.submissions.uploader.xhrTimeout')));
      };

      xhr.onabort = () => {
        xhrRef.current = null;
        reject(new DOMException('Upload cancelled', 'AbortError'));
      };

      xhr.send(file);
    });
  };

  const applyRetryDelay = (err: unknown) => {
    if (
      err instanceof ApiError &&
      (err.status === 503 || err.status === 429) &&
      err.retryAfterSeconds != null &&
      err.retryAfterSeconds > 0
    ) {
      setRetryCountdown(Math.ceil(err.retryAfterSeconds));
    }
  };

  const handleUpload = async () => {
    if (!selectedFile || !canManageFiles) return;
    setErrorMsg(null);
    setSuccessMsg(null);
    setDownloadUrl(null);
    setPendingFileId(null);
    setFailureKind(null);
    setRetryCountdown(0);
    setProgress(0);

    let phase: 'init' | 'put' | 'verify' = 'init';
    try {
      setStage('initializing');
      const contentType = resolveSlideContentType(selectedFile);
      const initRes = await initSubmissionFileUpload(submissionId, {
        filename: selectedFile.name,
        content_type: contentType,
        size_bytes: selectedFile.size,
      });

      phase = 'put';
      setPendingFileId(initRes.file.id);
      setStage('uploading');
      await uploadViaXhr(initRes.upload.url, selectedFile, initRes.upload.headers);

      phase = 'verify';
      setStage('verifying');
      await completeSubmissionFileUpload(submissionId, initRes.file.id);

      setStage('idle');
      setSelectedFile(null);
      setPendingFileId(null);
      setFailureKind(null);
      setRetryCountdown(0);
      clearInputValue();
      setSuccessMsg(translate(getCurrentLocale(), 'me.submissions.uploader.uploadSuccess'));
      await onChanged();
    } catch (err) {
      setProgress(0);
      if (err instanceof DOMException && err.name === 'AbortError') {
        setPendingFileId(null);
        setFailureKind(null);
        setRetryCountdown(0);
        setStage(selectedFile ? 'selected' : 'idle');
        setErrorMsg(translate(getCurrentLocale(), 'me.submissions.uploader.uploadAborted'));
        return;
      }

      if (phase === 'verify' && isTransientVerifyError(err)) {
        // Keep pendingFileId ONLY for transient API-27 verification failures (500/503/timeout/network).
        setFailureKind('verify_transient');
        setStage('error');
        setErrorMsg(formatSlideErrorMessage(err, 'verify'));
        applyRetryDelay(err);
        return;
      }

      // Clear pendingFileId on init errors, XHR PUT failures/timeouts, and 400/409 API-27 rejections.
      setPendingFileId(null);
      setFailureKind(phase === 'init' ? 'init' : phase === 'put' ? 'put' : 'verify_rejected');
      setStage('error');
      setErrorMsg(formatSlideErrorMessage(err, phase));
      applyRetryDelay(err);
    }
  };

  const handleRetryVerify = async () => {
    if (!pendingFileId || failureKind !== 'verify_transient' || !canManageFiles) return;
    setErrorMsg(null);
    setRetryCountdown(0);
    setStage('verifying');
    try {
      await completeSubmissionFileUpload(submissionId, pendingFileId);
      setStage('idle');
      setPendingFileId(null);
      setSelectedFile(null);
      setFailureKind(null);
      clearInputValue();
      setSuccessMsg(translate(getCurrentLocale(), 'me.submissions.uploader.verifySuccess'));
      await onChanged();
    } catch (err) {
      if (isTransientVerifyError(err)) {
        setFailureKind('verify_transient');
        setStage('error');
        setErrorMsg(formatSlideErrorMessage(err, 'verify'));
        applyRetryDelay(err);
        return;
      }
      setPendingFileId(null);
      setFailureKind('verify_rejected');
      setStage('error');
      setErrorMsg(formatSlideErrorMessage(err, 'verify'));
    }
  };

  const handleCancelUpload = () => {
    xhrRef.current?.abort();
  };

  const handleDownload = async () => {
    if (!activeFile) return;
    setErrorMsg(null);
    setLoadingDownload(true);
    try {
      const res = await getOwnSubmissionFileDownloadUrl(submissionId, activeFile.id);
      const url = extractPresignedDownloadUrl(res);
      if (!url) {
        throw new Error(translate(getCurrentLocale(), 'me.submissions.uploader.noDownloadUrl'));
      }
      setDownloadUrl(url);
      window.open(url, '_blank', 'noopener,noreferrer');
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setLoadingDownload(false);
    }
  };

  const handleDelete = async () => {
    if (!activeFile) return;
    setDeleting(true);
    setErrorMsg(null);
    try {
      await deleteSubmissionFile(submissionId, activeFile.id);
      setConfirmDeleteOpen(false);
      setDownloadUrl(null);
      setPendingFileId(null);
      setFailureKind(null);
      setRetryCountdown(0);
      if (stage === 'error') {
        setStage(selectedFile ? 'selected' : 'idle');
      }
      setSuccessMsg(translate(getCurrentLocale(), 'me.submissions.uploader.deletedSuccess'));
      await onChanged();
    } catch (err) {
      setConfirmDeleteOpen(false);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setDeleting(false);
    }
  };

  const disabledReason =
    eventStatus === 'completed' && submissionStatus === 'pending'
      ? t('me.submissions.uploader.disabledCompletedPending')
      : eventStatus === 'completed'
        ? t('me.submissions.uploader.disabledCompleted')
        : eventStatus === 'cancelled'
          ? t('me.submissions.uploader.disabledCancelled')
          : t('me.submissions.uploader.disabledDefault');

  return (
    <Card>
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h3 className="section-title mb-1">
            {t('me.submissions.uploader.title')}
          </h3>
          <p className="text-sm text-subtle m-0">
            {t('me.submissions.uploader.subtitle')}
          </p>
        </div>
        {materialsClosesAt ? (
          <Badge tone="outline">
            {t('me.submissions.uploader.deadlineBadge', {
              time: formatEventDateTime(materialsClosesAt),
            })}
          </Badge>
        ) : null}
      </div>

      {errorMsg ? (
        <Alert
          tone="destructive"
          className="mt-4"
          action={
            canRetryVerify ? (
              <div className="flex items-center gap-2 flex-wrap">
                <Button
                  size="sm"
                  variant="outline"
                  disabled={retryCountdown > 0}
                  onClick={handleRetryVerify}
                >
                  {retryCountdown > 0
                    ? t('me.submissions.uploader.reverifyCountdown', { seconds: retryCountdown })
                    : t('me.submissions.uploader.reverifyBtn')}
                </Button>
                <Button size="sm" variant="secondary" onClick={handleClearSelection}>
                  {t('me.submissions.uploader.chooseOtherFileBtn')}
                </Button>
              </div>
            ) : canRetryFreshUpload ? (
              <div className="flex items-center gap-2 flex-wrap">
                <Button
                  size="sm"
                  variant="outline"
                  disabled={retryCountdown > 0}
                  onClick={handleUpload}
                >
                  {retryCountdown > 0
                    ? t('me.submissions.uploader.retryCountdown', { seconds: retryCountdown })
                    : t('common.retry')}
                </Button>
                <Button size="sm" variant="secondary" onClick={handleClearSelection}>
                  {t('me.submissions.uploader.chooseOtherFileBtn')}
                </Button>
              </div>
            ) : undefined
          }
        >
          <div>{errorMsg}</div>
          {retryCountdown > 0 ? (
            <div className="text-xs mt-1 tabular-nums">
              {t('me.submissions.uploader.waitSeconds', { seconds: retryCountdown })}
            </div>
          ) : null}
        </Alert>
      ) : null}

      {successMsg ? (
        <Alert tone="success" className="mt-4">
          {successMsg}
        </Alert>
      ) : null}

      {activeFile ? (
        <div className="mt-4 card card-compact bg-sidebar">
          <div className="flex items-center justify-between gap-3 flex-wrap">
            <div className="flex items-start gap-3">
              <FileText size={20} className="icon-inline-top" aria-hidden="true" />
              <div>
                <div className="font-medium">{activeFile.original_filename}</div>
                <div className="text-xs text-subtle mt-1 tabular-nums">
                  {activeFile.file_kind.toUpperCase()}
                  {activeFile.size_bytes != null ? ` · ${formatFileSize(activeFile.size_bytes)}` : ''}
                  {activeFile.completed_at
                    ? t('me.submissions.uploader.completedAtMeta', {
                        time: formatEventDateTime(activeFile.completed_at),
                      })
                    : ''}
                  {activeFile.status
                    ? t('me.submissions.uploader.statusMeta', { status: activeFile.status })
                    : ''}
                </div>
              </div>
            </div>

            <div className="flex items-center gap-2 flex-wrap">
              <Button
                variant="outline"
                size="sm"
                loading={loadingDownload}
                onClick={handleDownload}
              >
                <Download size={14} />
                {t('common.download')}
              </Button>

              {canManageFiles ? (
                <Button
                  variant="destructive-outline"
                  size="sm"
                  disabled={isBusy}
                  onClick={() => setConfirmDeleteOpen(true)}
                >
                  <Trash2 size={14} />
                  {t('me.submissions.uploader.deleteSlideBtn')}
                </Button>
              ) : null}
            </div>
          </div>

          {downloadUrl ? (
            <div className="mt-3 text-xs text-muted">
              {t('me.submissions.uploader.directLinkPrefix')}{' '}
              <a
                href={downloadUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="link-underline font-medium"
              >
                {t('me.submissions.uploader.openSlideLink')}
              </a>
            </div>
          ) : null}
        </div>
      ) : (
        <div className="mt-4 text-sm text-subtle">
          {eventStatus === 'completed' || eventStatus === 'cancelled'
            ? t('me.submissions.uploader.emptyArchived')
            : t('me.submissions.uploader.emptyNone')}
        </div>
      )}

      {canManageFiles ? (
        <div className="mt-5">
          <label htmlFor="slide-file-input" className="field-label inline-block mb-1">
            {activeFile
              ? t('me.submissions.uploader.replaceInputLabel')
              : t('me.submissions.uploader.uploadInputLabel')}
          </label>
          <div className="flex items-center gap-3 flex-wrap">
            <input
              ref={inputRef}
              id="slide-file-input"
              type="file"
              accept=".pdf,.pptx,application/pdf,application/vnd.openxmlformats-officedocument.presentationml.presentation"
              disabled={isBusy}
              onChange={(e) => handleFileSelect(e.target.files)}
              className="input file-input-compact"
            />

            {!isBusy ? (
              <Button onClick={handleUpload} disabled={!selectedFile || retryCountdown > 0}>
                <UploadCloud size={15} />
                {activeFile
                  ? t('me.submissions.uploader.uploadReplaceBtn')
                  : t('me.submissions.uploader.uploadBtn')}
              </Button>
            ) : (
              <Button variant="destructive-outline" onClick={handleCancelUpload} disabled={stage !== 'uploading'}>
                <XCircle size={15} />
                {t('me.submissions.uploader.cancelUploadBtn')}
              </Button>
            )}
          </div>

          {selectedFile ? (
            <div className="flex items-center gap-2 text-xs text-subtle mt-2 tabular-nums flex-wrap">
              <span>
                {t('me.submissions.uploader.selectedPrefix')}{' '}
                <strong>{selectedFile.name}</strong> ({formatFileSize(selectedFile.size)})
              </span>
              {!isBusy ? (
                <button
                  type="button"
                  onClick={handleClearSelection}
                  className="text-xs text-subtle btn-link-inline"
                >
                  {t('me.submissions.uploader.clearSelectionBtn')}
                </button>
              ) : null}
            </div>
          ) : null}

          {isBusy ? (
            <div className="mt-3" aria-live="polite">
              <div className="flex items-center justify-between text-xs text-muted mb-1 tabular-nums">
                <span>
                  {stage === 'initializing'
                    ? t('me.submissions.uploader.stageInitializing')
                    : stage === 'uploading'
                      ? t('me.submissions.uploader.stageUploading')
                      : t('me.submissions.uploader.stageVerifying')}
                </span>
                <span>{progress}%</span>
              </div>
              <progress className="progress-native" value={progress} max={100} />
            </div>
          ) : null}
        </div>
      ) : (
        <div className="mt-4">
          <Alert tone="info">{disabledReason}</Alert>
        </div>
      )}

      <Modal
        open={confirmDeleteOpen}
        title={t('me.submissions.uploader.deleteModalTitle')}
        onClose={() => !deleting && setConfirmDeleteOpen(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setConfirmDeleteOpen(false)} disabled={deleting}>
              {t('me.submissions.uploader.keepFileBtn')}
            </Button>
            <Button variant="destructive" loading={deleting} onClick={handleDelete}>
              {t('me.submissions.uploader.deleteSlideBtn')}
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          {t('me.submissions.uploader.deleteModalBodyPrefix')}{' '}
          <strong>{activeFile?.original_filename}</strong>
          {t('me.submissions.uploader.deleteModalBodySuffix')}
        </p>
      </Modal>
    </Card>
  );
}
