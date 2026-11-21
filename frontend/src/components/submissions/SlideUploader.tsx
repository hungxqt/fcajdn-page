import { useEffect, useRef, useState } from 'react';
import { Download, FileText, Trash2, UploadCloud, XCircle } from 'lucide-react';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { Badge, Card } from '../ui/Card';
import { Modal } from '../ui/Modal';
import { Input } from '../ui/Input';
import { Label } from '../ui/Label';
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
  if (err instanceof ApiError) {
    if (err.status === 500 || err.code === 'internal_server_error') {
      const base =
        'The service could not process the file. Try again later or contact an admin with the request ID.';
      return err.requestId ? `${base} (Request ID: ${err.requestId})` : base;
    }
    if (phase === 'verify' && (err.status === 503 || err.code === 'service_unavailable')) {
      return 'The uploaded file could not be confirmed. Try again in a few minutes.';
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
        if (xhr.status >= 200 && xhr.status < 300) {
          setProgress(100);
          resolve();
        } else if (xhr.status === 403) {
          reject(
            new Error(
              'The object storage upload session expired or was denied (HTTP 403). Upload the file again.',
            ),
          );
        } else {
          reject(
            new Error(
              `The object storage upload failed (HTTP ${xhr.status}). Upload the file again.`,
            ),
          );
        }
      };

      xhr.onerror = () => {
        xhrRef.current = null;
        reject(new Error('Could not upload the file directly to object storage due to a network or CORS error.'));
      };

      xhr.ontimeout = () => {
        xhrRef.current = null;
        reject(new Error('The object storage upload timed out. Try again.'));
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
      setSuccessMsg('Slides uploaded and verified.');
      await onChanged();
    } catch (err) {
      setProgress(0);
      if (err instanceof DOMException && err.name === 'AbortError') {
        setPendingFileId(null);
        setFailureKind(null);
        setRetryCountdown(0);
        setStage(selectedFile ? 'selected' : 'idle');
        setErrorMsg('You canceled the upload.');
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
      setSuccessMsg('Slide file verified.');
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
        throw new Error('The server did not return a download link.');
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
      setSuccessMsg('Slide file deleted.');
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
      ? 'The event ended before the proposal was reviewed, so slide upload and deletion are closed. The current file can still be downloaded while it is retained.'
      : eventStatus === 'completed'
        ? 'The event has ended, so slides cannot be uploaded or deleted. The current file can still be downloaded.'
        : eventStatus === 'cancelled'
          ? 'The event was canceled, so slides cannot be uploaded or deleted. The current file is retained only for download during the retention period.'
          : 'Slides cannot currently be uploaded or edited for this proposal. The proposal may be rejected or withdrawn, the event may not be open, or the materials deadline may have passed.';

  return (
    <Card>
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h3 className="section-title mb-1">
            Presentation materials &amp; slides
          </h3>
          <p className="text-sm text-subtle m-0">
            Supports .pdf and .pptx files up to 25 MB. These materials are visible only to you and the organizers.
          </p>
        </div>
        {materialsClosesAt ? (
          <Badge tone="outline">Slides due: {formatEventDateTime(materialsClosesAt)}</Badge>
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
                  {retryCountdown > 0 ? `Verify again (${retryCountdown}s)` : 'Verify again'}
                </Button>
                <Button size="sm" variant="secondary" onClick={handleClearSelection}>
                  Choose another file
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
                  {retryCountdown > 0 ? `Try again (${retryCountdown}s)` : 'Try again'}
                </Button>
                <Button size="sm" variant="secondary" onClick={handleClearSelection}>
                  Choose another file
                </Button>
              </div>
            ) : undefined
          }
        >
          <div>{errorMsg}</div>
          {retryCountdown > 0 ? (
            <div className="text-xs mt-1 tabular-nums">
              Wait {retryCountdown} seconds before trying again.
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
                  {activeFile.completed_at ? ` · Completed ${formatEventDateTime(activeFile.completed_at)}` : ''}
                  {activeFile.status ? ` · Status: ${activeFile.status}` : ''}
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
                Download
              </Button>

              {canManageFiles ? (
                <Button
                  variant="destructive-outline"
                  size="sm"
                  disabled={isBusy}
                  onClick={() => setConfirmDeleteOpen(true)}
                >
                  <Trash2 size={14} />
                  Delete slides
                </Button>
              ) : null}
            </div>
          </div>

          {downloadUrl ? (
            <div className="mt-3 text-xs text-muted">
              Temporary direct download link:{' '}
              <a
                href={downloadUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="link-underline font-medium"
              >
                Open slide file
              </a>
            </div>
          ) : null}
        </div>
      ) : (
        <div className="mt-4 text-sm text-subtle">
          {eventStatus === 'completed' || eventStatus === 'cancelled'
            ? 'No slide file is available. It was not uploaded or has been removed under the retention policy.'
            : 'No slides have been uploaded for this proposal.'}
        </div>
      )}

      {canManageFiles ? (
        <div className="mt-5">
          <Label htmlFor="slide-file-input" className="mb-1 inline-block">
            {activeFile ? 'Replace with a new slide file' : 'Upload slides'}
          </Label>
          <div className="flex items-center gap-3 flex-wrap">
            <Input
              ref={inputRef}
              id="slide-file-input"
              type="file"
              accept=".pdf,.pptx,application/pdf,application/vnd.openxmlformats-officedocument.presentationml.presentation"
              disabled={isBusy}
              onChange={(e) => handleFileSelect(e.target.files)}
              className="file-input-compact"
            />

            {!isBusy ? (
              <Button onClick={handleUpload} disabled={!selectedFile || retryCountdown > 0}>
                <UploadCloud size={15} />
                {activeFile ? 'Upload & replace' : 'Upload slides'}
              </Button>
            ) : (
              <Button variant="destructive-outline" onClick={handleCancelUpload} disabled={stage !== 'uploading'}>
                <XCircle size={15} />
                Cancel upload
              </Button>
            )}
          </div>

          {selectedFile ? (
            <div className="flex items-center gap-2 text-xs text-subtle mt-2 tabular-nums flex-wrap">
              <span>
                Selected: <strong>{selectedFile.name}</strong> ({formatFileSize(selectedFile.size)})
              </span>
              {!isBusy ? (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={handleClearSelection}
                >
                  Clear selection
                </Button>
              ) : null}
            </div>
          ) : null}

          {isBusy ? (
            <div className="mt-3" aria-live="polite">
              <div className="flex items-center justify-between text-xs text-muted mb-1 tabular-nums">
                <span>
                  {stage === 'initializing'
                    ? 'Starting upload session...'
                    : stage === 'uploading'
                      ? 'Uploading directly to object storage...'
                      : 'Verifying file with the server...'}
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
        title="Confirm slide deletion"
        onClose={() => !deleting && setConfirmDeleteOpen(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setConfirmDeleteOpen(false)} disabled={deleting}>
              Keep file
            </Button>
            <Button variant="destructive" loading={deleting} onClick={handleDelete}>
              Delete slides
            </Button>
          </>
        }
      >
        <p className="text-muted m-0">
          Are you sure you want to delete <strong>{activeFile?.original_filename}</strong>? You can upload a new file while the presentation materials window is open.
        </p>
      </Modal>
    </Card>
  );
}
