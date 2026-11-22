import { useEffect, useId, useRef, useState, type ChangeEvent } from 'react';
import { RefreshCw, Trash2, UploadCloud } from 'lucide-react';
import {
  ApiError,
  apiFetch,
  deleteEventBanner,
  uploadEventBanner,
} from '../../lib/api';
import { generateUploadAttemptId } from '../../lib/avatarCache';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatFileSize } from '../../lib/format';
import { useI18n } from '../../i18n/I18nContext';
import { getCurrentLocale, translate } from '../../i18n/localeStore';
import type { AdminEventView, EventView } from '../../types/api';
import { EventBannerImage } from '../events/EventBannerImage';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';

const MAX_BANNER_SIZE_BYTES = 5 * 1024 * 1024; // 5 MiB
const MIN_BANNER_WIDTH = 320;
const MIN_BANNER_HEIGHT = 180;
const ALLOWED_BANNER_MIME_TYPES = new Set(['image/jpeg', 'image/png', 'image/webp']);
const ALLOWED_BANNER_EXTENSIONS = ['.jpg', '.jpeg', '.png', '.webp'];

interface DecodedDimensions {
  width: number;
  height: number;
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

function validateBasicBannerFile(file: File): string | null {
  const loc = getCurrentLocale();
  if (file.size <= 0) {
    return translate(loc, 'admin.events.banner.errEmptyFile');
  }
  if (file.size > MAX_BANNER_SIZE_BYTES) {
    return translate(loc, 'admin.events.banner.errMaxSize');
  }
  if (file.type) {
    if (!ALLOWED_BANNER_MIME_TYPES.has(file.type.toLowerCase())) {
      return translate(loc, 'admin.events.banner.errBadType');
    }
    return null;
  }
  const lower = file.name.toLowerCase();
  if (!ALLOWED_BANNER_EXTENSIONS.some((ext) => lower.endsWith(ext))) {
    return translate(loc, 'admin.events.banner.errBadType');
  }
  return null;
}

async function readBannerDimensionsIfSupported(file: File): Promise<{
  error: string | null;
  dimensions: DecodedDimensions | null;
}> {
  if (typeof createImageBitmap !== 'function') {
    return { error: null, dimensions: null };
  }
  const loc = getCurrentLocale();
  let bitmap: ImageBitmap | null = null;
  try {
    bitmap = await createImageBitmap(file);
    if (bitmap.width < MIN_BANNER_WIDTH || bitmap.height < MIN_BANNER_HEIGHT) {
      return {
        error: translate(loc, 'admin.events.banner.errMinDimensions', {
          minW: MIN_BANNER_WIDTH,
          minH: MIN_BANNER_HEIGHT,
          w: bitmap.width,
          h: bitmap.height,
        }),
        dimensions: null,
      };
    }
    return {
      error: null,
      dimensions: { width: bitmap.width, height: bitmap.height },
    };
  } catch {
    return {
      error: translate(loc, 'admin.events.banner.errUnreadable'),
      dimensions: null,
    };
  } finally {
    bitmap?.close?.();
  }
}

export function EventBannerManager({
  event,
  onEventUpdated,
}: {
  event: EventView;
  onEventUpdated: (updated: AdminEventView) => void;
}) {
  const { t } = useI18n();
  const headingId = useId();
  const fileInputId = useId();
  const inputRef = useRef<HTMLInputElement | null>(null);
  const uploadAbortRef = useRef<AbortController | null>(null);
  const attemptIdRef = useRef<string | null>(null);
  const selectionEpochRef = useRef(0);

  const [selectedFile, setSelectedFile] = useState<File | null>(null);
  const [previewDims, setPreviewDims] = useState<DecodedDimensions | null>(null);
  const [localPreviewUrl, setLocalPreviewUrl] = useState<string | null>(null);
  const [uploading, setUploading] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [conflictStale, setConflictStale] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [successMsg, setSuccessMsg] = useState<string | null>(null);

  useEffect(() => {
    return () => {
      safeRevokePreviewUrl(localPreviewUrl);
    };
  }, [localPreviewUrl]);

  useEffect(() => {
    return () => {
      uploadAbortRef.current?.abort();
    };
  }, []);

  const clearSelection = () => {
    selectionEpochRef.current += 1;
    safeRevokePreviewUrl(localPreviewUrl);
    setLocalPreviewUrl(null);
    setSelectedFile(null);
    setPreviewDims(null);
    attemptIdRef.current = null;
    if (inputRef.current) {
      inputRef.current.value = '';
    }
  };

  const handleFileChange = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0] ?? null;
    setErrorMsg(null);
    setSuccessMsg(null);
    setConflictStale(false);

    if (!file) {
      clearSelection();
      return;
    }

    const epoch = ++selectionEpochRef.current;
    const basicErr = validateBasicBannerFile(file);
    if (basicErr) {
      clearSelection();
      setErrorMsg(basicErr);
      return;
    }

    const { error: dimErr, dimensions } = await readBannerDimensionsIfSupported(file);
    if (epoch !== selectionEpochRef.current) return;
    if (dimErr) {
      clearSelection();
      setErrorMsg(dimErr);
      return;
    }

    safeRevokePreviewUrl(localPreviewUrl);
    setSelectedFile(file);
    setPreviewDims(dimensions);
    setLocalPreviewUrl(safeCreatePreviewUrl(file));
    attemptIdRef.current = generateUploadAttemptId();
  };

  const handleUpload = async () => {
    if (!selectedFile || uploading || deleting || refreshing) return;

    const attemptId = attemptIdRef.current ?? generateUploadAttemptId();
    attemptIdRef.current = attemptId;

    uploadAbortRef.current?.abort();
    const controller = new AbortController();
    uploadAbortRef.current = controller;

    setUploading(true);
    setErrorMsg(null);
    setSuccessMsg(null);
    setConflictStale(false);

    try {
      const updated = await uploadEventBanner({
        eventId: event.id,
        file: selectedFile,
        bannerVersion: event.banner_version ?? '0',
        attemptId,
        signal: controller.signal,
      });
      safeRevokePreviewUrl(localPreviewUrl);
      setLocalPreviewUrl(null);
      setSelectedFile(null);
      setPreviewDims(null);
      attemptIdRef.current = null;
      if (inputRef.current) {
        inputRef.current.value = '';
      }
      onEventUpdated(updated);
      setSuccessMsg(t('admin.events.banner.uploadSuccess'));
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (
        err instanceof ApiError &&
        (err.status === 412 ||
          err.code === 'precondition_failed' ||
          err.code === 'banner_version_conflict')
      ) {
        setConflictStale(true);
        attemptIdRef.current = generateUploadAttemptId();
      }
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      if (uploadAbortRef.current === controller) {
        uploadAbortRef.current = null;
      }
      setUploading(false);
    }
  };

  const handleDelete = async () => {
    if (!event.banner || uploading || deleting || refreshing) return;

    setDeleting(true);
    setErrorMsg(null);
    setSuccessMsg(null);
    setConflictStale(false);

    try {
      const updated = await deleteEventBanner(event.id, event.banner_version ?? '0');
      clearSelection();
      onEventUpdated(updated);
      setSuccessMsg(t('admin.events.banner.removeSuccess'));
    } catch (err) {
      if (
        err instanceof ApiError &&
        (err.status === 412 ||
          err.code === 'precondition_failed' ||
          err.code === 'banner_version_conflict')
      ) {
        setConflictStale(true);
      }
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setDeleting(false);
    }
  };

  const handleRefreshEvent = async () => {
    if (refreshing) return;
    setRefreshing(true);
    setErrorMsg(null);
    try {
      const fresh = await apiFetch<AdminEventView>(
        `/api/v1/events/${encodeURIComponent(event.id)}`,
      );
      setConflictStale(false);
      onEventUpdated(fresh);
      setSuccessMsg(t('admin.events.banner.refreshSuccess'));
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setRefreshing(false);
    }
  };

  const busy = uploading || deleting || refreshing;

  return (
    <Card>
      <div role="region" aria-labelledby={headingId} className="flex flex-col gap-4">
        <div className="flex items-start justify-between gap-3 flex-wrap">
          <div>
            <h2 id={headingId} className="section-title mb-0">
              {t('admin.events.banner.heading')}
            </h2>
            <p className="text-xs text-subtle mt-1 mb-0">{t('admin.events.banner.subtitle')}</p>
          </div>
          {event.banner ? (
            <span className="text-xs text-muted tabular-nums">
              {event.banner.width}×{event.banner.height} px •{' '}
              {formatFileSize(event.banner.size_bytes)}
            </span>
          ) : null}
        </div>

        {errorMsg ? (
          <Alert
            tone="destructive"
            action={
              conflictStale ? (
                <Button
                  type="button"
                  size="sm"
                  variant="secondary"
                  loading={refreshing}
                  onClick={() => void handleRefreshEvent()}
                >
                  <RefreshCw size={14} aria-hidden="true" />
                  {t('admin.events.banner.refreshVersionBtn')}
                </Button>
              ) : undefined
            }
          >
            {errorMsg}
          </Alert>
        ) : null}

        {successMsg ? <Alert tone="success">{successMsg}</Alert> : null}

        {localPreviewUrl && selectedFile ? (
          <div className="event-banner-frame event-banner-frame-rounded">
            <img
              className="event-banner-img"
              src={localPreviewUrl}
              alt={t('admin.events.banner.previewAlt', { title: event.title })}
              width={previewDims?.width ?? 1600}
              height={previewDims?.height ?? 900}
            />
          </div>
        ) : (
          <EventBannerImage
            banner={event.banner}
            eventTitle={event.title}
            eventStatus={event.status}
            rounded
            showPlaceholder
            placeholderLabel={t('admin.events.banner.placeholderLabel')}
          />
        )}

        <div className="field">
          <label className="field-label" htmlFor={fileInputId}>
            {t('admin.events.banner.selectLabel')}
          </label>
          <input
            ref={inputRef}
            id={fileInputId}
            type="file"
            accept="image/jpeg,image/png,image/webp,.jpg,.jpeg,.png,.webp"
            className="input"
            disabled={busy}
            onChange={(e) => void handleFileChange(e)}
          />
        </div>

        <div className="flex items-center justify-between gap-2 flex-wrap">
          <div className="flex items-center gap-2 flex-wrap">
            {selectedFile ? (
              <>
                <Button
                  type="button"
                  variant="primary"
                  loading={uploading}
                  disabled={busy}
                  onClick={() => void handleUpload()}
                >
                  <UploadCloud size={15} aria-hidden="true" />
                  {t('admin.events.banner.uploadBtn')}
                </Button>
                <Button
                  type="button"
                  variant="secondary"
                  disabled={busy}
                  onClick={clearSelection}
                >
                  {t('admin.events.banner.cancelSelectBtn')}
                </Button>
              </>
            ) : null}
          </div>

          {event.banner ? (
            <Button
              type="button"
              variant="destructive-outline"
              loading={deleting}
              disabled={busy}
              onClick={() => void handleDelete()}
            >
              <Trash2 size={15} aria-hidden="true" />
              {t('admin.events.banner.removeBtn')}
            </Button>
          ) : null}
        </div>
      </div>
    </Card>
  );
}
