import { useCallback, useEffect, useId, useRef, useState, type ChangeEvent, type DragEvent } from 'react';
import { RefreshCw, Upload, X } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { TextInput } from '../ui/FormFields';
import {
  EVENT_PHOTO_MAX_BYTES,
  createPhotoUploadAttemptId,
  isSupportedEventPhotoFile,
  uploadAdminEventPhoto,
} from '../../lib/eventPhotosApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatFileSize } from '../../lib/format';
import type { AdminEventPhotoView } from '../../types/api';

const MAX_CONCURRENT_UPLOADS = 2;

export type PhotoQueueItemStatus = 'queued' | 'uploading' | 'done' | 'failed' | 'rejected';

export interface PhotoQueueItem {
  localId: string;
  file: File;
  attemptId: string;
  caption: string;
  altText: string;
  status: PhotoQueueItemStatus;
  errorMessage: string | null;
}

export interface AdminPhotoUploadQueueProps {
  eventId: string;
  canUpload: boolean;
  activeCount: number;
  maxPhotosPerEvent: number;
  onUploaded: (photo: AdminEventPhotoView) => void;
}

export function AdminPhotoUploadQueue({
  eventId,
  canUpload,
  activeCount,
  maxPhotosPerEvent,
  onUploaded,
}: AdminPhotoUploadQueueProps) {
  const inputId = useId();
  const captionId = `${inputId}-caption`;
  const altId = `${inputId}-alt`;
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const controllersRef = useRef<Map<string, AbortController>>(new Map());
  const inFlightCountRef = useRef(0);

  const [queue, setQueue] = useState<PhotoQueueItem[]>([]);
  const [isDragging, setIsDragging] = useState(false);
  const [defaultCaption, setDefaultCaption] = useState('');
  const [defaultAltText, setDefaultAltText] = useState('');

  useEffect(() => {
    const controllers = controllersRef.current;
    return () => {
      for (const ctrl of controllers.values()) {
        ctrl.abort();
      }
      controllers.clear();
    };
  }, [eventId]);

  const remainingSlots = Math.max(0, maxPhotosPerEvent - activeCount);
  const quotaReached = remainingSlots === 0;

  const enqueueFiles = useCallback(
    (files: File[]) => {
      if (!canUpload || files.length === 0) return;
      const batchCaption = defaultCaption.trim().slice(0, 300);
      const batchAlt = defaultAltText.trim().slice(0, 300);

      setQueue((prev) => {
        const nextItems: PhotoQueueItem[] = files.map((file) => {
          const localId = createPhotoUploadAttemptId();
          const attemptId = createPhotoUploadAttemptId();
          if (file.size === 0) {
            return {
              localId,
              file,
              attemptId,
              caption: batchCaption,
              altText: batchAlt,
              status: 'rejected',
              errorMessage: 'The selected file is empty.',
            };
          }
          if (!isSupportedEventPhotoFile(file)) {
            return {
              localId,
              file,
              attemptId,
              caption: batchCaption,
              altText: batchAlt,
              status: 'rejected',
              errorMessage: 'Only JPEG, PNG, or WebP images are supported.',
            };
          }
          if (file.size > EVENT_PHOTO_MAX_BYTES) {
            return {
              localId,
              file,
              attemptId,
              caption: batchCaption,
              altText: batchAlt,
              status: 'rejected',
              errorMessage: 'File exceeds the 10 MiB upload limit.',
            };
          }
          if (quotaReached) {
            return {
              localId,
              file,
              attemptId,
              caption: batchCaption,
              altText: batchAlt,
              status: 'rejected',
              errorMessage: `Photo limit reached (${maxPhotosPerEvent} photos max). Delete a photo before uploading more.`,
            };
          }
          return {
            localId,
            file,
            attemptId,
            caption: batchCaption,
            altText: batchAlt,
            status: 'queued',
            errorMessage: null,
          };
        });
        return [...prev, ...nextItems];
      });
    },
    [canUpload, defaultAltText, defaultCaption, maxPhotosPerEvent, quotaReached],
  );

  const startItemUpload = useCallback(
    async (item: PhotoQueueItem) => {
      const controller = new AbortController();
      controllersRef.current.set(item.localId, controller);
      let released = false;
      const releaseSlot = () => {
        if (released) return;
        released = true;
        controllersRef.current.delete(item.localId);
        inFlightCountRef.current = Math.max(0, inFlightCountRef.current - 1);
      };
      try {
        const uploaded = await uploadAdminEventPhoto({
          eventId,
          file: item.file,
          attemptId: item.attemptId,
          caption: item.caption || undefined,
          altText: item.altText || undefined,
          signal: controller.signal,
        });
        releaseSlot();
        if (controller.signal.aborted) return;
        setQueue((prev) =>
          prev.map((q) =>
            q.localId === item.localId
              ? { ...q, status: 'done', errorMessage: null }
              : q,
          ),
        );
        onUploaded(uploaded);
      } catch (err) {
        releaseSlot();
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (controller.signal.aborted) return;
        setQueue((prev) =>
          prev.map((q) =>
            q.localId === item.localId
              ? { ...q, status: 'failed', errorMessage: getFriendlyErrorMessage(err) }
              : q,
          ),
        );
      } finally {
        releaseSlot();
      }
    },
    [eventId, onUploaded],
  );

  useEffect(() => {
    if (inFlightCountRef.current >= MAX_CONCURRENT_UPLOADS) return;
    const queuedItems = queue.filter((item) => item.status === 'queued');
    if (queuedItems.length === 0) return;

    const available = MAX_CONCURRENT_UPLOADS - inFlightCountRef.current;
    const toStart = queuedItems.slice(0, available);
    if (toStart.length === 0) return;

    const startIds = new Set(toStart.map((item) => item.localId));
    inFlightCountRef.current += toStart.length;
    setQueue((prev) =>
      prev.map((item) =>
        startIds.has(item.localId)
          ? { ...item, status: 'uploading', errorMessage: null }
          : item,
      ),
    );
    for (const item of toStart) {
      void startItemUpload(item);
    }
  }, [queue, startItemUpload]);

  const handleFileChange = (e: ChangeEvent<HTMLInputElement>) => {
    const picked = e.target.files ? Array.from(e.target.files) : [];
    enqueueFiles(picked);
    e.target.value = '';
  };

  const handleDrop = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setIsDragging(false);
    if (!canUpload) return;
    const dropped = Array.from(e.dataTransfer.files ?? []);
    enqueueFiles(dropped);
  };

  const handleRetryFailed = () => {
    setQueue((prev) =>
      prev.map((item) =>
        item.status === 'failed'
          ? { ...item, status: 'queued', errorMessage: null }
          : item,
      ),
    );
  };

  const handleRetrySingle = (localId: string) => {
    setQueue((prev) =>
      prev.map((item) =>
        item.localId === localId && item.status === 'failed'
          ? { ...item, status: 'queued', errorMessage: null }
          : item,
      ),
    );
  };

  const handleRemoveItem = (localId: string) => {
    const ctrl = controllersRef.current.get(localId);
    if (ctrl) {
      ctrl.abort();
      controllersRef.current.delete(localId);
    }
    setQueue((prev) => prev.filter((item) => item.localId !== localId));
  };

  const handleClearCompleted = () => {
    setQueue((prev) => prev.filter((item) => item.status !== 'done' && item.status !== 'rejected'));
  };

  const failedCount = queue.filter((i) => i.status === 'failed').length;
  const finishedOrRejectedCount = queue.filter(
    (i) => i.status === 'done' || i.status === 'rejected',
  ).length;

  return (
    <Card className="ui-flex ui-flex-col ui-gap-4">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <div className="ui-flex ui-flex-col ui-gap-0.5">
          <h3 className="ui-m-0 text-base font-semibold text-text-strong">Upload photos</h3>
          <p className="ui-m-0 ui-text-xs text-text-muted">
            JPEG, PNG, or WebP up to 10 MiB per file. Metadata and GPS coordinates are stripped automatically.
          </p>
        </div>
        <Badge tone={quotaReached ? 'destructive' : 'neutral'}>
          {activeCount} / {maxPhotosPerEvent} used
        </Badge>
      </div>

      {!canUpload ? (
        <Alert tone="warning">
          Photo uploads are only available for draft, published, or completed events while uploads are enabled.
        </Alert>
      ) : null}

      {quotaReached ? (
        <Alert tone="warning">
          This event has reached the maximum of {maxPhotosPerEvent} photos. Delete a photo before uploading more.
        </Alert>
      ) : null}

      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <TextInput
          id={captionId}
          label="Default caption for batch (optional)"
          maxLength={300}
          value={defaultCaption}
          disabled={!canUpload || quotaReached}
          placeholder="Opening keynote welcome"
          onChange={(e) => setDefaultCaption(e.target.value)}
        />
        <TextInput
          id={altId}
          label="Default alt text for batch (optional)"
          maxLength={300}
          value={defaultAltText}
          disabled={!canUpload || quotaReached}
          placeholder="Speaker presenting on stage with slides"
          onChange={(e) => setDefaultAltText(e.target.value)}
        />
      </div>

      <div
        onDragOver={(e) => {
          e.preventDefault();
          if (canUpload && !quotaReached) setIsDragging(true);
        }}
        onDragLeave={() => setIsDragging(false)}
        onDrop={handleDrop}
        className={`ui-flex ui-flex-col ui-items-center ui-justify-center ui-gap-3 rounded-md border border-dashed p-5 text-center transition-colors ${
          isDragging
            ? 'border-action-primary bg-surface-muted'
            : 'border-border-default bg-surface-base'
        }`}
      >
        <input
          ref={fileInputRef}
          id={inputId}
          type="file"
          multiple
          accept="image/jpeg,image/png,image/webp"
          disabled={!canUpload || quotaReached}
          onChange={handleFileChange}
          className="sr-only"
        />
        <Upload size={22} className="text-text-muted" aria-hidden="true" />
        <div className="ui-flex ui-flex-col ui-gap-1">
          <span className="ui-text-sm ui-font-medium text-text-strong">
            Drop event photos here or browse files
          </span>
          <span className="ui-text-xs text-text-subtle">
            Up to 2 uploads run concurrently with automatic retry-safe attempt IDs.
          </span>
        </div>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={!canUpload || quotaReached}
          onClick={() => fileInputRef.current?.click()}
        >
          Select photos
        </Button>
      </div>

      {queue.length > 0 ? (
        <div className="ui-flex ui-flex-col ui-gap-2.5">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
            <span className="ui-text-xs ui-font-semibold text-text-muted" role="status" aria-live="polite">
              Upload queue ({queue.length})
            </span>
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              {failedCount > 0 ? (
                <Button type="button" size="sm" variant="outline" onClick={handleRetryFailed}>
                  <RefreshCw size={13} aria-hidden="true" />
                  Retry failed ({failedCount})
                </Button>
              ) : null}
              {finishedOrRejectedCount > 0 ? (
                <Button type="button" size="sm" variant="secondary" onClick={handleClearCompleted}>
                  Clear completed
                </Button>
              ) : null}
            </div>
          </div>

          <ul className="ui-m-0 list-none p-0 ui-flex ui-flex-col ui-gap-2">
            {queue.map((item) => (
              <li
                key={item.localId}
                className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 rounded-sm border border-solid border-border-hairline bg-surface-muted px-3 py-2"
              >
                <div className="min-w-0 ui-flex-1">
                  <div className="ui-text-xs ui-font-medium text-text-strong truncate">
                    {item.file.name}
                  </div>
                  <div className="ui-text-xs text-text-subtle">
                    {formatFileSize(item.file.size)}
                    {item.caption ? ` · "${item.caption}"` : ''}
                  </div>
                  {item.errorMessage ? (
                    <div className="ui-text-xs text-status-error-text mt-0.5 wrap-anywhere">
                      {item.errorMessage}
                    </div>
                  ) : null}
                </div>

                <div className="ui-flex ui-items-center ui-gap-2 shrink-0">
                  <Badge
                    tone={
                      item.status === 'done'
                        ? 'ink'
                        : item.status === 'failed' || item.status === 'rejected'
                          ? 'destructive'
                          : 'neutral'
                    }
                  >
                    {item.status === 'queued'
                      ? 'Queued'
                      : item.status === 'uploading'
                        ? 'Uploading…'
                        : item.status === 'done'
                          ? 'Uploaded'
                          : item.status === 'failed'
                            ? 'Failed'
                            : 'Rejected'}
                  </Badge>
                  {item.status === 'failed' ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      onClick={() => handleRetrySingle(item.localId)}
                    >
                      Retry
                    </Button>
                  ) : null}
                  {item.status !== 'uploading' ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="secondary"
                      aria-label={`Remove ${item.file.name} from queue`}
                      onClick={() => handleRemoveItem(item.localId)}
                    >
                      <X size={13} aria-hidden="true" />
                    </Button>
                  ) : null}
                </div>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
    </Card>
  );
}
