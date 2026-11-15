import { useRef, useState } from 'react';
import { Download, FileText, Trash2, UploadCloud, XCircle } from 'lucide-react';
import { Button } from '../ui/Button';
import { Alert } from '../ui/Alert';
import { Badge, Card } from '../ui/Card';
import { Modal } from '../ui/Modal';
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
import type { SubmissionFileView } from '../../types/api';

type UploadStage = 'idle' | 'initializing' | 'uploading' | 'verifying' | 'error';

export function SlideUploader({
  submissionId,
  activeFile,
  canManageFiles,
  materialsClosesAt,
  onChanged,
}: {
  submissionId: string;
  activeFile: SubmissionFileView | null;
  canManageFiles: boolean;
  materialsClosesAt?: string | null;
  onChanged: () => Promise<void> | void;
}) {
  const inputRef = useRef<HTMLInputElement | null>(null);
  const xhrRef = useRef<XMLHttpRequest | null>(null);

  const [selectedFile, setSelectedFile] = useState<File | null>(null);
  const [stage, setStage] = useState<UploadStage>('idle');
  const [progress, setProgress] = useState<number>(0);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);
  const [pendingFileId, setPendingFileId] = useState<string | null>(null);
  const [downloadUrl, setDownloadUrl] = useState<string | null>(null);
  const [loadingDownload, setLoadingDownload] = useState(false);
  const [confirmDeleteOpen, setConfirmDeleteOpen] = useState(false);
  const [deleting, setDeleting] = useState(false);

  const isBusy = stage === 'initializing' || stage === 'uploading' || stage === 'verifying';

  const handleFileSelect = (fileList: FileList | null) => {
    setErrorMsg(null);
    setSuccessMsg(null);
    const file = fileList?.[0] ?? null;
    if (!file) {
      setSelectedFile(null);
      return;
    }
    const validationErr = validateSlideFile(file);
    if (validationErr) {
      setSelectedFile(null);
      setErrorMsg(validationErr);
      return;
    }
    setSelectedFile(file);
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
        } else {
          reject(
            new Error(
              `Tải tệp lên kho lưu trữ thất bại (HTTP ${xhr.status}). Liên kết tải lên có thể đã hết hạn.`,
            ),
          );
        }
      };

      xhr.onerror = () => {
        xhrRef.current = null;
        reject(new Error('Không thể tải tệp trực tiếp lên kho lưu trữ (lỗi mạng hoặc CORS).'));
      };

      xhr.onabort = () => {
        xhrRef.current = null;
        reject(new DOMException('Upload cancelled', 'AbortError'));
      };

      xhr.send(file);
    });
  };

  const handleUpload = async () => {
    if (!selectedFile || !canManageFiles) return;
    setErrorMsg(null);
    setSuccessMsg(null);
    setDownloadUrl(null);
    setProgress(0);

    try {
      setStage('initializing');
      const contentType = resolveSlideContentType(selectedFile);
      const initRes = await initSubmissionFileUpload(submissionId, {
        filename: selectedFile.name,
        content_type: contentType,
        size_bytes: selectedFile.size,
      });

      setPendingFileId(initRes.file.id);
      setStage('uploading');
      await uploadViaXhr(initRes.upload.url, selectedFile, initRes.upload.headers);

      setStage('verifying');
      await completeSubmissionFileUpload(submissionId, initRes.file.id);

      setStage('idle');
      setSelectedFile(null);
      setPendingFileId(null);
      if (inputRef.current) {
        inputRef.current.value = '';
      }
      setSuccessMsg('Tải slide thuyết trình lên và xác minh thành công.');
      await onChanged();
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') {
        setStage('idle');
        setProgress(0);
        setErrorMsg('Bạn đã hủy quá trình tải tệp lên.');
        return;
      }
      setStage('error');
      setErrorMsg(getFriendlyErrorMessage(err));
    }
  };

  const handleRetryVerify = async () => {
    const fileIdToVerify = pendingFileId ?? activeFile?.id;
    if (!fileIdToVerify) return;
    setErrorMsg(null);
    setStage('verifying');
    try {
      await completeSubmissionFileUpload(submissionId, fileIdToVerify);
      setStage('idle');
      setPendingFileId(null);
      setSelectedFile(null);
      setSuccessMsg('Xác minh tệp slide thành công.');
      await onChanged();
    } catch (err) {
      setStage('error');
      setErrorMsg(getFriendlyErrorMessage(err));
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
      setSuccessMsg('Đã xóa tệp slide thuyết trình.');
      await onChanged();
    } catch (err) {
      setConfirmDeleteOpen(false);
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setDeleting(false);
    }
  };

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
            pendingFileId && stage === 'error' ? (
              <Button size="sm" variant="outline" onClick={handleRetryVerify}>
                Xác minh lại
              </Button>
            ) : undefined
          }
        >
          {errorMsg}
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
          Chưa có tệp slide nào được tải lên cho đề xuất này.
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
              <Button onClick={handleUpload} disabled={!selectedFile}>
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
            <div className="text-xs text-subtle mt-2 tabular-nums">
              Đã chọn: <strong>{selectedFile.name}</strong> ({formatFileSize(selectedFile.size)})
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
          <Alert tone="info">
            Hiện không thể tải lên hoặc chỉnh sửa slide cho đề xuất này (đã bị từ chối/rút, sự kiện chưa mở hoặc đã quá hạn nộp tài liệu).
          </Alert>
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
