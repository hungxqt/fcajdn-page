import { useEffect, useId, useRef, useState, type ChangeEvent } from "react";
import { RefreshCw, Trash2, UploadCloud } from "lucide-react";
import {
  ApiError,
  apiFetch,
  deleteEventBanner,
  uploadEventBanner,
} from "../../lib/api";
import { generateUploadAttemptId } from "../../lib/avatarCache";
import { getFriendlyErrorMessage } from "../../lib/errors";
import { formatFileSize } from "../../lib/format";
import type { AdminEventView, EventView } from "../../types/api";
import { EventBannerImage } from "../events/EventBannerImage";
import { Alert } from "../ui/Alert";
import { Button } from "../ui/Button";
import { Card } from "../ui/Card";
import { Input } from "../ui/Input";
import { Label } from "../ui/Label";

const MAX_BANNER_SIZE_BYTES = 5 * 1024 * 1024; // 5 MiB
const MIN_BANNER_WIDTH = 320;
const MIN_BANNER_HEIGHT = 180;
const ALLOWED_BANNER_MIME_TYPES = new Set([
  "image/jpeg",
  "image/png",
  "image/webp",
]);
const ALLOWED_BANNER_EXTENSIONS = [".jpg", ".jpeg", ".png", ".webp"];

interface DecodedDimensions {
  width: number;
  height: number;
}

function safeCreatePreviewUrl(file: File): string | null {
  if (typeof URL === "undefined" || typeof URL.createObjectURL !== "function") {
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
  if (typeof URL !== "undefined" && typeof URL.revokeObjectURL === "function") {
    try {
      URL.revokeObjectURL(url);
    } catch {
      // Ignore cleanup errors.
    }
  }
}

function validateBasicBannerFile(file: File): string | null {
  if (file.size <= 0) {
    return "Invalid cover image file (0 bytes).";
  }
  if (file.size > MAX_BANNER_SIZE_BYTES) {
    return "Cover image exceeds the 5 MiB maximum size.";
  }
  if (file.type) {
    if (!ALLOWED_BANNER_MIME_TYPES.has(file.type.toLowerCase())) {
      return "Only JPEG, PNG, or WebP image files are accepted.";
    }
    return null;
  }
  const lower = file.name.toLowerCase();
  if (!ALLOWED_BANNER_EXTENSIONS.some((ext) => lower.endsWith(ext))) {
    return "Only JPEG, PNG, or WebP image files are accepted.";
  }
  return null;
}

async function readBannerDimensionsIfSupported(file: File): Promise<{
  error: string | null;
  dimensions: DecodedDimensions | null;
}> {
  if (typeof createImageBitmap !== "function") {
    return { error: null, dimensions: null };
  }
  let bitmap: ImageBitmap | null = null;
  try {
    bitmap = await createImageBitmap(file);
    if (bitmap.width < MIN_BANNER_WIDTH || bitmap.height < MIN_BANNER_HEIGHT) {
      return {
        error: `Cover image must be at least ${MIN_BANNER_WIDTH}×${MIN_BANNER_HEIGHT} pixels (current image: ${bitmap.width}×${bitmap.height}).`,
        dimensions: null,
      };
    }
    return {
      error: null,
      dimensions: { width: bitmap.width, height: bitmap.height },
    };
  } catch {
    return {
      error:
        "Could not read the cover image file. Choose a valid JPEG, PNG, or WebP file.",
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
  const headingId = useId();
  const fileInputId = useId();
  const inputRef = useRef<HTMLInputElement | null>(null);
  const uploadAbortRef = useRef<AbortController | null>(null);
  const attemptIdRef = useRef<string | null>(null);
  const selectionEpochRef = useRef(0);

  const [selectedFile, setSelectedFile] = useState<File | null>(null);
  const [previewDims, setPreviewDims] = useState<DecodedDimensions | null>(
    null,
  );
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
      inputRef.current.value = "";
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

    const { error: dimErr, dimensions } =
      await readBannerDimensionsIfSupported(file);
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
        bannerVersion: event.banner_version ?? "0",
        attemptId,
        signal: controller.signal,
      });
      safeRevokePreviewUrl(localPreviewUrl);
      setLocalPreviewUrl(null);
      setSelectedFile(null);
      setPreviewDims(null);
      attemptIdRef.current = null;
      if (inputRef.current) {
        inputRef.current.value = "";
      }
      onEventUpdated(updated);
      setSuccessMsg("Event cover image updated.");
    } catch (err) {
      if (err instanceof DOMException && err.name === "AbortError") return;
      if (
        err instanceof ApiError &&
        (err.status === 412 ||
          err.code === "precondition_failed" ||
          err.code === "banner_version_conflict")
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
      const updated = await deleteEventBanner(
        event.id,
        event.banner_version ?? "0",
      );
      clearSelection();
      onEventUpdated(updated);
      setSuccessMsg("Event cover image removed.");
    } catch (err) {
      if (
        err instanceof ApiError &&
        (err.status === 412 ||
          err.code === "precondition_failed" ||
          err.code === "banner_version_conflict")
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
      setSuccessMsg(
        "Synced the latest cover image version. You can continue.",
      );
    } catch (err) {
      setErrorMsg(getFriendlyErrorMessage(err));
    } finally {
      setRefreshing(false);
    }
  };

  const busy = uploading || deleting || refreshing;

  return (
    <Card>
      <div
        role="region"
        aria-labelledby={headingId}
        className="ui-flex-col ui-gap-4"
      >
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
          <div>
            <h2
              id={headingId}
              className="ui-m-0 text-lg font-semibold leading-heading text-text-strong"
            >
              Event cover image (16:9)
            </h2>
            <p className="ui-m-0 ui-mt-2 text-xs text-text-subtle">
              JPEG, PNG, or WebP • Up to 5 MiB • At least 320×180
              pixels. The cover image is saved as soon as you upload or remove it.
            </p>
          </div>
          {event.banner ? (
            <span className="text-xs text-text-muted tabular-nums">
              {event.banner.width}×{event.banner.height} px •{" "}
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
                  Refresh version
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
              alt={`Preview of the new cover image for ${event.title}`}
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
            placeholderLabel="No event cover image yet. Choose a 16:9 image to feature it on the event list and detail page."
          />
        )}

        <div className="ui-flex-col ui-gap-2">
          <Label htmlFor={fileInputId}>Choose cover image file</Label>
          <Input
            ref={inputRef}
            id={fileInputId}
            type="file"
            accept="image/jpeg,image/png,image/webp,.jpg,.jpeg,.png,.webp"
            disabled={busy}
            onChange={(e) => void handleFileChange(e)}
          />
        </div>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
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
                  Upload cover image
                </Button>
                <Button
                  type="button"
                  variant="secondary"
                  disabled={busy}
                  onClick={clearSelection}
                >
                  Clear selection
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
              Delete cover image
            </Button>
          ) : null}
        </div>
      </div>
    </Card>
  );
}
