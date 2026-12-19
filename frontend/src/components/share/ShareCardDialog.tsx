import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
} from 'react';
import { Check, Copy, Download, ExternalLink, Image as ImageIcon, RotateCcw } from 'lucide-react';
import { QRCodeSVG } from 'qrcode.react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Label } from '../ui/Label';
import { Textarea } from '../ui/Textarea';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../ui/shadcn/dialog';
import {
  SHARE_CARD_DIMENSIONS,
  buildFacebookShareUrl,
  buildLinkedInShareUrl,
  buildShareCaption,
  buildShareCardFilename,
  defaultShareCardOptions,
  getQrTargetUrl,
  getShareCardCapabilities,
  getShareTargetUrl,
  renderShareCardToBlob,
  type ShareCardFormat,
  type ShareCardOptions,
  type ShareCardPayload,
  type ShareCardVisibilityOptions,
} from '../../lib/shareCards';
import { QR } from '../../lib/theme/palette.generated';

export interface ShareCardDialogProps {
  open: boolean;
  onClose: () => void;
  payload: ShareCardPayload | null;
}

function getPayloadKey(payload: ShareCardPayload | null): string {
  if (!payload) return 'none';
  switch (payload.type) {
    case 'attendance_certificate':
    case 'speaker_certificate':
      return `${payload.type}:${payload.certificateCode}`;
    case 'event_recap':
      return `${payload.type}:${payload.eventId}:${payload.roleSummary}`;
    case 'community_milestone':
      return `${payload.type}:${payload.milestoneSlug}:${payload.metricValue}`;
    case 'earned_badge':
      return `${payload.type}:${payload.badgeSlug}`;
  }
}

interface PreviewRenderState {
  renderKey: string;
  url: string | null;
  blob: Blob | null;
  error: string | null;
}

function ShareCardDialogBody({ payload }: { payload: ShareCardPayload }) {
  const captionInputId = useId();
  const qrWrapperId = useId();

  const qrContainerRef = useRef<HTMLDivElement>(null);
  const previewUrlRef = useRef<string | null>(null);
  const renderSeqRef = useRef(0);
  const copyTimerRef = useRef<number | null>(null);
  const copyCountRef = useRef(0);

  const [options, setOptions] = useState<ShareCardOptions>(() =>
    defaultShareCardOptions(payload.type),
  );
  const [caption, setCaption] = useState(() =>
    buildShareCaption(payload, defaultShareCardOptions(payload.type).visibility),
  );
  const [captionEdited, setCaptionEdited] = useState(false);
  const [previewState, setPreviewState] = useState<PreviewRenderState | null>(null);
  const [downloading, setDownloading] = useState(false);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const [copyStatus, setCopyStatus] = useState<{
    state: 'idle' | 'copied' | 'error';
    message: string;
  }>({ state: 'idle', message: '' });

  const revokePreviewUrl = useCallback(() => {
    if (previewUrlRef.current) {
      URL.revokeObjectURL(previewUrlRef.current);
      previewUrlRef.current = null;
    }
  }, []);

  useEffect(() => {
    return () => {
      revokePreviewUrl();
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    };
  }, [revokePreviewUrl]);

  const payloadKey = getPayloadKey(payload);
  const currentRenderKey = useMemo(
    () => `${payloadKey}:${JSON.stringify(options)}`,
    [payloadKey, options],
  );
  const qrTargetUrl = useMemo(() => getQrTargetUrl(payload), [payload]);
  const capabilities = useMemo(() => getShareCardCapabilities(payload), [payload]);

  // Debounced live PNG preview generation on option/payload changes.
  useEffect(() => {
    const seq = ++renderSeqRef.current;

    const timer = window.setTimeout(() => {
      const svgEl = qrContainerRef.current?.querySelector('svg') ?? null;
      void renderShareCardToBlob(payload, options, svgEl)
        .then((blob) => {
          if (seq !== renderSeqRef.current) return;
          const nextUrl = URL.createObjectURL(blob);
          revokePreviewUrl();
          previewUrlRef.current = nextUrl;
          setPreviewState({
            renderKey: currentRenderKey,
            url: nextUrl,
            blob,
            error: null,
          });
        })
        .catch((err) => {
          if (seq !== renderSeqRef.current) return;
          setPreviewState({
            renderKey: currentRenderKey,
            url: null,
            blob: null,
            error:
              err instanceof Error
                ? err.message
                : 'Canvas preview is unavailable in this browser. You can still copy your caption or share the verification link.',
          });
        });
    }, 80);

    return () => {
      window.clearTimeout(timer);
    };
  }, [payload, options, currentRenderKey, revokePreviewUrl]);

  const rendering = previewState?.renderKey !== currentRenderKey;
  const previewUrl = previewState?.url ?? null;
  const previewBlob = previewState?.renderKey === currentRenderKey ? previewState.blob : null;
  const renderError =
    downloadError ?? (previewState?.renderKey === currentRenderKey ? previewState.error : null);

  const updateVisibility = (key: keyof ShareCardVisibilityOptions, checked: boolean) => {
    setDownloadError(null);
    setOptions((prev) => {
      const nextVis = { ...prev.visibility, [key]: checked };
      if (!captionEdited) {
        setCaption(buildShareCaption(payload, nextVis));
      }
      return { ...prev, visibility: nextVis };
    });
  };

  const setFormat = (format: ShareCardFormat) => {
    setDownloadError(null);
    setOptions((prev) => ({ ...prev, format }));
  };

  const handleFormatKeyDown = (event: KeyboardEvent<HTMLButtonElement>, current: ShareCardFormat) => {
    if (
      event.key === 'ArrowLeft' ||
      event.key === 'ArrowRight' ||
      event.key === 'ArrowUp' ||
      event.key === 'ArrowDown'
    ) {
      event.preventDefault();
      setFormat(current === 'landscape' ? 'square' : 'landscape');
    }
  };

  const handleDownloadPng = async () => {
    if (downloading) return;
    setDownloading(true);
    setDownloadError(null);
    try {
      const svgEl = qrContainerRef.current?.querySelector('svg') ?? null;
      const blob = previewBlob ?? (await renderShareCardToBlob(payload, options, svgEl));
      const downloadUrl = URL.createObjectURL(blob);
      try {
        const anchor = document.createElement('a');
        anchor.href = downloadUrl;
        anchor.download = buildShareCardFilename(payload, options.format);
        document.body.appendChild(anchor);
        anchor.click();
        anchor.remove();
      } finally {
        URL.revokeObjectURL(downloadUrl);
      }
    } catch (err) {
      setDownloadError(
        err instanceof Error
          ? err.message
          : 'Could not generate PNG file in this browser.',
      );
    } finally {
      setDownloading(false);
    }
  };

  const handleCopyCaption = async () => {
    if (!caption.trim()) return;
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error('Clipboard API unavailable');
      }
      await navigator.clipboard.writeText(caption);
      copyCountRef.current += 1;
      const suffix = copyCountRef.current % 2 === 1 ? '' : '\u00A0';
      setCopyStatus({
        state: 'copied',
        message: `Caption copied to clipboard.${suffix}`,
      });
      copyTimerRef.current = window.setTimeout(() => {
        setCopyStatus({ state: 'idle', message: '' });
      }, 2800);
    } catch {
      setCopyStatus({
        state: 'error',
        message: 'Could not access clipboard — please select the caption above and copy manually.',
      });
    }
  };

  const handleResetCaption = () => {
    setCaption(buildShareCaption(payload, options.visibility));
    setCaptionEdited(false);
  };

  const dims = SHARE_CARD_DIMENSIONS[options.format];
  const shareUrl = getShareTargetUrl(payload);
  const linkedInUrl = buildLinkedInShareUrl(shareUrl);
  const facebookUrl = buildFacebookShareUrl(shareUrl, caption);

  const allCheckboxItems: Array<{
    key: keyof ShareCardVisibilityOptions;
    label: string;
    visible: boolean;
  }> = [
    { key: 'showRecipientName', label: 'Show recipient name', visible: capabilities.hasRecipient },
    { key: 'showDate', label: 'Show event date', visible: capabilities.hasDate },
    { key: 'showTopicTitle', label: 'Show talk topic', visible: capabilities.hasTopicTitle },
    {
      key: 'showCheckInStatus',
      label: 'Show check-in status',
      visible: capabilities.hasCheckInStatus,
    },
    {
      key: 'showActivityStats',
      label: 'Show talk, Q&A, and badge counts',
      visible: capabilities.hasActivityStats,
    },
    {
      key: 'showVerificationQr',
      label: 'Include verification QR code',
      visible: capabilities.hasVerificationQr,
    },
    {
      key: 'showVerificationCode',
      label: 'Show verification code',
      visible: capabilities.hasVerificationCode,
    },
    { key: 'showDescription', label: 'Show description', visible: capabilities.hasDescription },
    {
      key: 'showAwardedDate',
      label: 'Show awarded date',
      visible: capabilities.hasAwardedDate,
    },
  ];
  const checkboxItems = allCheckboxItems.filter((item) => item.visible);

  return (
    <>
      {/* Offscreen QR vector source serialized into Canvas 2D */}
      <div id={qrWrapperId} ref={qrContainerRef} className="sr-only" aria-hidden="true">
        {qrTargetUrl ? (
          <QRCodeSVG
            value={qrTargetUrl}
            size={256}
            bgColor={QR.background}
            fgColor={QR.foreground}
            level="M"
            includeMargin={false}
          />
        ) : null}
      </div>

      <div className="grid grid-cols-1 ui-gap-5 lg:grid-cols-[minmax(0,1.25fr)_minmax(0,1fr)]">
        {/* Left column: live PNG preview */}
        <div className="ui-flex ui-flex-col ui-gap-3 min-w-0">
          <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
            <span className="ui-text-xs ui-font-semibold uppercase tracking-label text-text-muted">
              Live preview ({dims.width} × {dims.height} px)
            </span>
            {rendering ? (
              <span className="ui-text-xs text-text-subtle">Rendering…</span>
            ) : null}
          </div>

          {renderError ? (
            <Alert tone="warning" title="Image preview unavailable">
              {renderError}
            </Alert>
          ) : (
            <div className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3 ui-flex ui-items-center ui-justify-center min-h-ext-188">
              {previewUrl ? (
                <img
                  src={previewUrl}
                  alt={`Share card preview for ${payload.type.replace(/_/g, ' ')} (${dims.width} by ${dims.height} PNG)`}
                  className="block max-h-[340px] w-full object-contain rounded-sm border border-solid border-border-hairline bg-surface-base"
                />
              ) : (
                <div className="ui-flex ui-flex-col ui-items-center ui-gap-2 py-8 text-text-muted">
                  <ImageIcon className="size-6" aria-hidden="true" />
                  <span className="ui-text-xs">Preparing PNG preview…</span>
                </div>
              )}
            </div>
          )}

          <p className="ui-m-0 ui-text-xs text-text-muted">
            LinkedIn and Facebook open your public link in a new tab. Download the PNG above to
            attach the visual card directly to your post.
          </p>
        </div>

        {/* Right column: controls & caption */}
        <div className="ui-flex ui-flex-col ui-gap-4 min-w-0">
          <fieldset className="m-0 border-0 p-0 ui-flex ui-flex-col ui-gap-2">
            <legend className="ui-text-xs ui-font-semibold uppercase tracking-label text-text-muted p-0 mb-1">
              Aspect ratio
            </legend>
            <div
              role="radiogroup"
              aria-label="Share card aspect ratio"
              className="grid grid-cols-2 ui-gap-2"
            >
              <button
                type="button"
                role="radio"
                aria-checked={options.format === 'landscape'}
                tabIndex={options.format === 'landscape' ? 0 : -1}
                onClick={() => setFormat('landscape')}
                onKeyDown={(e) => handleFormatKeyDown(e, 'landscape')}
                className={
                  options.format === 'landscape'
                    ? 'rounded-md border border-solid border-action-primary bg-action-primary px-3 py-2 text-left text-text-inverse shadow-ring outline-hidden focus-visible:shadow-focus'
                    : 'rounded-md border border-solid border-border-default bg-surface-base px-3 py-2 text-left text-text-default hover:bg-surface-muted outline-hidden focus-visible:shadow-focus'
                }
              >
                <span className="block ui-text-xs ui-font-semibold">Landscape (1200×630)</span>
                <span
                  className={
                    options.format === 'landscape'
                      ? 'block ui-text-xs text-text-inverse/80'
                      : 'block ui-text-xs text-text-muted'
                  }
                >
                  LinkedIn / OG feed
                </span>
              </button>

              <button
                type="button"
                role="radio"
                aria-checked={options.format === 'square'}
                tabIndex={options.format === 'square' ? 0 : -1}
                onClick={() => setFormat('square')}
                onKeyDown={(e) => handleFormatKeyDown(e, 'square')}
                className={
                  options.format === 'square'
                    ? 'rounded-md border border-solid border-action-primary bg-action-primary px-3 py-2 text-left text-text-inverse shadow-ring outline-hidden focus-visible:shadow-focus'
                    : 'rounded-md border border-solid border-border-default bg-surface-base px-3 py-2 text-left text-text-default hover:bg-surface-muted outline-hidden focus-visible:shadow-focus'
                }
              >
                <span className="block ui-text-xs ui-font-semibold">Square (1080×1080)</span>
                <span
                  className={
                    options.format === 'square'
                      ? 'block ui-text-xs text-text-inverse/80'
                      : 'block ui-text-xs text-text-muted'
                  }
                >
                  Facebook / Mobile post
                </span>
              </button>
            </div>
          </fieldset>

          {checkboxItems.length > 0 ? (
            <fieldset className="m-0 border-0 p-0 ui-flex ui-flex-col ui-gap-2">
              <legend className="ui-text-xs ui-font-semibold uppercase tracking-label text-text-muted p-0 mb-1">
                Card details
              </legend>
              <div className="ui-flex ui-flex-col ui-gap-2">
                {checkboxItems.map((item) => {
                  const cbId = `share-card-opt-${item.key}`;
                  const checked = options.visibility[item.key];
                  return (
                    <label
                      key={item.key}
                      htmlFor={cbId}
                      className="ui-flex min-h-6 ui-items-center ui-gap-2.5 cursor-pointer select-none ui-text-sm text-text-default"
                    >
                      <input
                        id={cbId}
                        type="checkbox"
                        checked={checked}
                        onChange={(e) => updateVisibility(item.key, e.target.checked)}
                        className="peer sr-only"
                      />
                      <span
                        aria-hidden="true"
                        className={
                          checked
                            ? 'ui-inline-flex size-6 min-w-6 shrink-0 ui-items-center ui-justify-center rounded-xs border border-solid border-action-primary bg-action-primary text-text-inverse shadow-ring peer-focus-visible:shadow-focus'
                            : 'ui-inline-flex size-6 min-w-6 shrink-0 ui-items-center ui-justify-center rounded-xs border border-solid border-border-default bg-surface-base text-transparent shadow-ring peer-hover:bg-surface-muted peer-focus-visible:shadow-focus'
                        }
                      >
                        {checked ? <Check className="size-3.5" /> : null}
                      </span>
                      <span>{item.label}</span>
                    </label>
                  );
                })}
              </div>
            </fieldset>
          ) : null}

          <div className="ui-flex ui-flex-col ui-gap-2">
            <div className="ui-flex ui-items-center ui-justify-between ui-gap-2">
              <Label htmlFor={captionInputId}>Post caption</Label>
              {captionEdited ? (
                <button
                  type="button"
                  onClick={handleResetCaption}
                  className="ui-inline-flex ui-items-center ui-gap-1 rounded-xs border-0 bg-transparent p-0 ui-text-xs text-text-muted underline underline-offset-4 hover:text-text-strong focus-visible:shadow-focus"
                >
                  <RotateCcw className="size-3" aria-hidden="true" />
                  Reset caption
                </button>
              ) : null}
            </div>
            <Textarea
              id={captionInputId}
              rows={4}
              value={caption}
              onChange={(e) => {
                setCaption(e.target.value);
                setCaptionEdited(true);
              }}
            />
            <div role="status" aria-live="polite" className="min-h-5 ui-text-xs">
              {copyStatus.state === 'copied' ? (
                <span className="text-status-success-text">{copyStatus.message}</span>
              ) : copyStatus.state === 'error' ? (
                <span className="text-status-error-text">{copyStatus.message}</span>
              ) : null}
            </div>
          </div>
        </div>
      </div>

      <DialogFooter className="ui-flex-wrap ui-justify-between ui-gap-2">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Button
            type="button"
            size="sm"
            loading={downloading}
            disabled={downloading || Boolean(renderError)}
            onClick={() => void handleDownloadPng()}
          >
            <Download className="size-4" aria-hidden="true" />
            Download PNG
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void handleCopyCaption()}
          >
            {copyStatus.state === 'copied' ? (
              <Check className="size-4" aria-hidden="true" />
            ) : (
              <Copy className="size-4" aria-hidden="true" />
            )}
            {copyStatus.state === 'copied' ? 'Copied caption' : 'Copy caption'}
          </Button>
        </div>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <Button asChild variant="secondary" size="sm">
            <a href={linkedInUrl} target="_blank" rel="noopener noreferrer">
              <ExternalLink className="size-4" aria-hidden="true" />
              Share on LinkedIn
            </a>
          </Button>
          <Button asChild variant="secondary" size="sm">
            <a href={facebookUrl} target="_blank" rel="noopener noreferrer">
              <ExternalLink className="size-4" aria-hidden="true" />
              Share on Facebook
            </a>
          </Button>
        </div>
      </DialogFooter>
    </>
  );
}

export function ShareCardDialog({ open, onClose, payload }: ShareCardDialogProps) {
  const headingId = useId();
  const descriptionId = useId();
  const bodyKey = getPayloadKey(payload);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <DialogContent
        size="xl"
        aria-labelledby={headingId}
        aria-describedby={descriptionId}
        {...({ closedby: 'any' } as Record<string, unknown>)}
      >
        <DialogHeader>
          <DialogTitle id={headingId}>Share card studio</DialogTitle>
          <DialogDescription id={descriptionId}>
            Preview your high-resolution FCAJ Da Nang card, choose which details to include, and
            download a PNG for LinkedIn or Facebook.
          </DialogDescription>
        </DialogHeader>

        {open && payload ? <ShareCardDialogBody key={bodyKey} payload={payload} /> : null}
      </DialogContent>
    </Dialog>
  );
}
