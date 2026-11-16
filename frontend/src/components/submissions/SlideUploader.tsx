import { useEffect, useRef, useState } from 'react';
import { Download, FileText, Trash2, UploadCloud, XCircle } from 'lucide-react';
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
  if (err instanceof ApiError) {
    if (err.status === 500 || err.code === 'internal_server_error') {
      const base =
        'Hệ thống chưa xử lý được tệp. Hãy thử lại sau hoặc báo quản trị kèm mã yêu cầu.';
      return err.requestId ? `${base} (Mã yêu cầu: ${err.requestId})` : base;
    }
    if (phase === 'verify' && (err.status === 503 || err.code === 'service_unavailable')) {
      return 'Chưa xác nhận được tệp vừa tải lên. Hãy thử lại sau ít phút.';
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
              'Phiên tải tệp lên kho lưu trữ đã hết hạn hoặc bị từ chối (HTTP 403). Vui lòng tải lại tệp.',
            ),
          );
        } else {
          reject(
            new Error(
              `Tải tệp lên kho lưu trữ thất bại (HTTP ${xhr.status}). Vui lòng tải lại tệp.`,
            ),
          );
        }
      };

      xhr.onerror = () => {
        xhrRef.current = null;
        reject(new Error('Không thể tải tệp trực tiếp lên kho lưu trữ (lỗi mạng hoặc CORS).'));
      };

      xhr.ontimeout = () => {
        xhrRef.current = null;
        reject(new Error('Quá thời gian tải tệp lên kho lưu trữ. Vui lòng thử lại.'));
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
      setSuccessMsg('Tải slide thuyết trình lên và xác minh thành công.');
      await onChanged();
    } catch (err) {
      setProgress(0);
      if (err instanceof DOMException && err.name === 'AbortError') {
        setPendingFileId(null);
        setFailureKind(null);
        setRetryCountdown(0);
        setStage(selectedFile ? 'selected' : 'idle');
        setErrorMsg('Bạn đã hủy quá trình tải tệp lên.');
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
      setSuccessMsg('Xác minh tệp slide thành công.');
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
        throw new Error('Không nhận được liên kết tải xuống từ máy chủ.');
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
      setSuccessMsg('Đã xóa tệp slide thuyết trình.');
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
      ? 'Sự kiện đã kết thúc trước khi đề xuất được xét duyệt, nên bộ tải lên và xóa slide đã đóng. Tệp hiện hành (nếu có) vẫn có thể tải xuống trong thời hạn lưu trữ trước khi hệ thống tự động dọn.'
      : eventStatus === 'completed'
        ? 'Sự kiện đã kết thúc nên không thể tải lên hoặc xóa slide; tệp hiện hành (nếu có) vẫn có thể tải xuống.'
        : eventStatus === 'cancelled'
          ? 'Sự kiện đã bị hủy nên không thể tải lên hoặc xóa slide; tệp hiện hành (nếu có) chỉ giữ để tải xuống trong thời hạn lưu trữ.'
          : 'Hiện không thể tải lên hoặc chỉnh sửa slide cho đề xuất này (đã bị từ chối/rút, sự kiện chưa mở hoặc đã quá hạn nộp tài liệu).';

  return (
    <Card>
      <div className="flex items-start justify-between gap-3 flex-wrap">
        <div>
          <h3 className="section-title" style={{ marginBottom: 4 }}>
            Tài liệu &amp; Slide thuyết trình
          </h3>
          <p className="text-sm text-subtle" style={{ margin: 0 }}>
            Hỗ trợ định dạng .pdf hoặc .pptx (tối đa 25 MB). Tài liệu này chỉ dành cho Ban tổ chức và bạn.
          </p>
        </div>
        {materialsClosesAt ? (
          <Badge tone="outline">Hạn nộp slide: {formatEventDateTime(materialsClosesAt)}</Badge>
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
                  {retryCountdown > 0 ? `Xác minh lại (${retryCountdown}s)` : 'Xác minh lại'}
                </Button>
                <Button size="sm" variant="secondary" onClick={handleClearSelection}>
                  Chọn tệp khác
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
                  {retryCountdown > 0 ? `Thử lại (${retryCountdown}s)` : 'Thử lại'}
                </Button>
                <Button size="sm" variant="secondary" onClick={handleClearSelection}>
                  Chọn tệp khác
                </Button>
              </div>
            ) : undefined
          }
        >
          <div>{errorMsg}</div>
          {retryCountdown > 0 ? (
            <div className="text-xs mt-1 tabular-nums">
              Vui lòng chờ {retryCountdown} giây trước khi thử lại.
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
        <div
          className="mt-4 card card-compact"
          style={{ background: 'var(--bg-sidebar)' }}
        >
          <div className="flex items-center justify-between gap-3 flex-wrap">
            <div className="flex items-start gap-3">
              <FileText size={20} style={{ marginTop: 2 }} aria-hidden="true" />
              <div>
                <div className="font-medium">{activeFile.original_filename}</div>
                <div className="text-xs text-subtle mt-1 tabular-nums">
                  {activeFile.file_kind.toUpperCase()}
                  {activeFile.size_bytes != null ? ` · ${formatFileSize(activeFile.size_bytes)}` : ''}
                  {activeFile.completed_at ? ` · Hoàn tất ${formatEventDateTime(activeFile.completed_at)}` : ''}
                  {activeFile.status ? ` · Trạng thái: ${activeFile.status}` : ''}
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
                Tải xuống
              </Button>

              {canManageFiles ? (
                <Button
                  variant="destructive-outline"
                  size="sm"
                  disabled={isBusy}
                  onClick={() => setConfirmDeleteOpen(true)}
                >
                  <Trash2 size={14} />
                  Xóa slide
                </Button>
              ) : null}
            </div>
          </div>

          {downloadUrl ? (
            <div className="mt-3 text-xs text-muted">
              Liên kết tải trực tiếp (hiệu lực ngắn hạn):{' '}
              <a
                href={downloadUrl}
                target="_blank"
                rel="noopener noreferrer"
                style={{ textDecoration: 'underline', fontWeight: 500 }}
              >
                Mở tệp slide
              </a>
            </div>
          ) : null}
        </div>
      ) : (
        <div className="mt-4 text-sm text-subtle">
          {eventStatus === 'completed' || eventStatus === 'cancelled'
            ? 'Không có tệp slide khả dụng (chưa tải lên hoặc đã được dọn theo thời hạn lưu trữ).'
            : 'Chưa có tệp slide nào được tải lên cho đề xuất này.'}
        </div>
      )}

      {canManageFiles ? (
        <div className="mt-5">
          <label htmlFor="slide-file-input" className="field-label" style={{ display: 'block', marginBottom: 8 }}>
            {activeFile ? 'Thay thế bằng tệp slide mới' : 'Tải lên tệp slide'}
          </label>
          <div className="flex items-center gap-3 flex-wrap">
            <input
              ref={inputRef}
              id="slide-file-input"
              type="file"
              accept=".pdf,.pptx,application/pdf,application/vnd.openxmlformats-officedocument.presentationml.presentation"
              disabled={isBusy}
              onChange={(e) => handleFileSelect(e.target.files)}
              className="input"
              style={{ maxWidth: 420, padding: '8px 12px' }}
            />

            {!isBusy ? (
              <Button onClick={handleUpload} disabled={!selectedFile || retryCountdown > 0}>
                <UploadCloud size={15} />
                {activeFile ? 'Tải lên & thay thế' : 'Tải slide lên'}
              </Button>
            ) : (
              <Button variant="destructive-outline" onClick={handleCancelUpload} disabled={stage !== 'uploading'}>
                <XCircle size={15} />
                Hủy tải lên
              </Button>
            )}
          </div>

          {selectedFile ? (
            <div className="flex items-center gap-2 text-xs text-subtle mt-2 tabular-nums flex-wrap">
              <span>
                Đã chọn: <strong>{selectedFile.name}</strong> ({formatFileSize(selectedFile.size)})
              </span>
              {!isBusy ? (
                <button
                  type="button"
                  onClick={handleClearSelection}
                  className="text-xs text-subtle"
                  style={{
                    background: 'none',
                    border: 'none',
                    padding: 0,
                    textDecoration: 'underline',
                    cursor: 'pointer',
                  }}
                >
                  Bỏ chọn
                </button>
              ) : null}
            </div>
          ) : null}

          {isBusy ? (
            <div className="mt-3" aria-live="polite">
              <div className="flex items-center justify-between text-xs text-muted mb-1 tabular-nums">
                <span>
                  {stage === 'initializing'
                    ? 'Đang khởi tạo phiên tải lên...'
                    : stage === 'uploading'
                      ? 'Đang tải trực tiếp lên kho lưu trữ...'
                      : 'Đang xác minh tệp với máy chủ...'}
                </span>
                <span>{progress}%</span>
              </div>
              <div className="progress-track">
                <div className="progress-fill" style={{ width: `${progress}%` }} />
              </div>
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
        title="Xác nhận xóa slide"
        onClose={() => !deleting && setConfirmDeleteOpen(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setConfirmDeleteOpen(false)} disabled={deleting}>
              Giữ lại
            </Button>
            <Button variant="destructive" loading={deleting} onClick={handleDelete}>
              Xóa slide
            </Button>
          </>
        }
      >
        <p className="text-muted" style={{ margin: 0 }}>
          Bạn có chắc chắn muốn xóa tệp slide <strong>{activeFile?.original_filename}</strong>? Bạn có thể tải tệp mới lên nếu thời hạn nộp tài liệu vẫn mở.
        </p>
      </Modal>
    </Card>
  );
}
