import { useCallback, useEffect, useRef, useState } from 'react';
import { Camera, Check, Share2, Sparkles } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { ApiError } from '../../lib/api';
import { getPublicEventPhotos } from '../../lib/eventPhotosApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { EventPhotoGalleryView, EventPhotoItemView } from '../../types/api';
import { EventPhotoLightbox } from './EventPhotoLightbox';
import { PhotoTakedownDialog } from './PhotoTakedownDialog';

const GALLERY_PAGE_SIZE = 24;

export interface EventPhotoGallerySectionProps {
  eventId: string;
  eventTitle: string;
  onAvailabilityChange?: (available: boolean) => void;
}

export function EventPhotoGallerySection(props: EventPhotoGallerySectionProps) {
  return <EventPhotoGalleryInner key={props.eventId} {...props} />;
}

function EventPhotoGalleryInner({
  eventId,
  eventTitle,
  onAvailabilityChange,
}: EventPhotoGallerySectionProps) {
  const [gallery, setGallery] = useState<EventPhotoGalleryView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [hiddenOrNotFound, setHiddenOrNotFound] = useState(false);
  const [featuredOnly, setFeaturedOnly] = useState(false);
  const [page, setPage] = useState(1);
  const [knownNonEmptyAlbum, setKnownNonEmptyAlbum] = useState(false);

  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);
  const [takedownPhoto, setTakedownPhoto] = useState<EventPhotoItemView | null>(null);
  const [takedownNotice, setTakedownNotice] = useState<string | null>(null);
  const [copiedShareLink, setCopiedShareLink] = useState(false);
  const galleryRef = useRef(gallery);
  useEffect(() => {
    galleryRef.current = gallery;
  }, [gallery]);

  const loadPhotos = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && galleryRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setError(null);
      }
      try {
        const res = await getPublicEventPhotos(
          eventId,
          { featuredOnly, page, pageSize: GALLERY_PAGE_SIZE },
          signal,
        );
        if (signal?.aborted) return;
        setGallery(res);
        setError(null);
        setHiddenOrNotFound(false);
        if (res.total > 0) {
          setKnownNonEmptyAlbum(true);
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted) return;
        if (err instanceof ApiError && err.status === 404) {
          setGallery(null);
          setHiddenOrNotFound(true);
          setKnownNonEmptyAlbum(false);
        } else if (!skipSpinner) {
          setError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setLoading(false);
        }
      }
    },
    [eventId, featuredOnly, page],
  );

  useEventStream({
    module: 'realtime.event_resources',
    topics: [`event:${eventId}:photos`],
    onEvent: () => void loadPhotos(undefined, true),
    onResync: () => void loadPhotos(undefined, true),
  });

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadPhotos(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadPhotos]);

  const hasPhotosToShow = Boolean(
    gallery && !hiddenOrNotFound && (gallery.total > 0 || (featuredOnly && knownNonEmptyAlbum)),
  );
  // Report only once the first request has settled, so the parent can tell "still loading" from
  // "nothing to show". A load error counts as shown: this section renders the error and retry.
  const settled = !(loading && !gallery) || hiddenOrNotFound;
  const showsContent = hasPhotosToShow || (Boolean(error) && !hiddenOrNotFound);

  useEffect(() => {
    if (settled) onAvailabilityChange?.(showsContent);
  }, [settled, showsContent, onAvailabilityChange]);

  const handleShareAlbum = async () => {
    const url = `${window.location.origin}${window.location.pathname}#photos`;
    try {
      if (navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
        await navigator.clipboard.writeText(url);
      }
      setCopiedShareLink(true);
      window.setTimeout(() => setCopiedShareLink(false), 3000);
    } catch {
      setCopiedShareLink(false);
    }
  };

  if (hiddenOrNotFound) {
    return null;
  }

  if (loading && !gallery) {
    return null;
  }

  if (!error && gallery && gallery.total === 0 && !featuredOnly) {
    return null;
  }

  const totalPages = gallery
    ? Math.max(1, Math.ceil(gallery.total / Math.max(1, gallery.page_size)))
    : 1;

  return (
    <article
      id="photos"
      aria-labelledby="after-event-photos-heading"
      data-slot="after-event-photos"
      className="ui-flex ui-flex-col ui-gap-4 border-t border-solid border-border-hairline pt-5"
    >
      <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
        <div className="ui-flex ui-flex-col ui-gap-1 min-w-0">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <h4
              id="after-event-photos-heading"
              className="ui-m-0 ui-flex ui-items-center ui-gap-2 text-base font-semibold text-text-strong"
            >
              <Camera size={16} aria-hidden="true" />
              Event photos
            </h4>
            {gallery ? (
              <Badge tone="neutral">
                {gallery.total} {gallery.total === 1 ? 'photo' : 'photos'}
              </Badge>
            ) : null}
            {gallery?.album.visibility === 'participants_only' ? (
              <Badge tone="outline">Participants only</Badge>
            ) : null}
          </div>
          {gallery?.album.photographer_credit ? (
            <p className="ui-m-0 ui-text-xs text-text-muted">
              Photography by {gallery.album.photographer_credit}
            </p>
          ) : null}
        </div>

        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <div className="ui-flex ui-items-center ui-gap-1.5" role="group" aria-label="Filter photos">
            <Button
              type="button"
              size="sm"
              variant={!featuredOnly ? 'primary' : 'outline'}
              aria-pressed={!featuredOnly}
              onClick={() => {
                setFeaturedOnly(false);
                setPage(1);
                setLightboxIndex(null);
              }}
            >
              All photos
            </Button>
            <Button
              type="button"
              size="sm"
              variant={featuredOnly ? 'primary' : 'outline'}
              aria-pressed={featuredOnly}
              onClick={() => {
                setFeaturedOnly(true);
                setPage(1);
                setLightboxIndex(null);
              }}
            >
              <Sparkles size={14} aria-hidden="true" />
              Featured
            </Button>
          </div>
          <Button
            type="button"
            size="sm"
            variant="secondary"
            onClick={() => void handleShareAlbum()}
          >
            {copiedShareLink ? (
              <>
                <Check size={14} aria-hidden="true" />
                Link copied
              </>
            ) : (
              <>
                <Share2 size={14} aria-hidden="true" />
                Share album
              </>
            )}
          </Button>
        </div>
      </div>

      <span className="sr-only" aria-live="polite">
        {copiedShareLink ? 'Album link copied to clipboard.' : ''}
      </span>

      {gallery?.album.album_note ? (
        <p className="ui-m-0 rounded-sm border border-solid border-border-hairline bg-surface-muted px-3.5 py-2.5 ui-text-sm text-text-default wrap-anywhere">
          {gallery.album.album_note}
        </p>
      ) : null}

      {takedownNotice ? <Alert tone="success">{takedownNotice}</Alert> : null}

      {error ? (
        <Alert
          tone="destructive"
          title="Could not load event photos"
          action={
            <Button type="button" size="sm" variant="outline" onClick={() => void loadPhotos()}>
              Retry
            </Button>
          }
        >
          {error}
        </Alert>
      ) : null}

      {loading ? <LoadingState label="Loading photos…" /> : null}

      {!loading && gallery && gallery.items.length === 0 && featuredOnly ? (
        <Alert
          tone="info"
          action={
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={() => {
                setFeaturedOnly(false);
                setPage(1);
              }}
            >
              Show all photos
            </Button>
          }
        >
          No photos have been marked as featured yet.
        </Alert>
      ) : null}

      {gallery && gallery.items.length > 0 ? (
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 sm:gap-4 lg:grid-cols-4">
          {gallery.items.map((item, idx) => (
            <button
              key={item.id}
              type="button"
              onClick={() => setLightboxIndex(idx)}
              aria-label={
                item.caption
                  ? `Open photo ${idx + 1}: ${item.caption}`
                  : `Open photo ${idx + 1} of ${gallery.items.length}`
              }
              className="group ui-flex ui-flex-col overflow-hidden rounded-md border border-solid border-border-hairline bg-surface-muted p-0 text-left transition-shadow duration-instant hover:shadow-ring focus-visible:outline-hidden focus-visible:shadow-focus motion-reduce:transition-none"
            >
              <div className="relative aspect-[4/3] w-full overflow-hidden bg-surface-hover">
                <img
                  src={item.thumb_url}
                  alt={item.alt_text || item.caption || `${eventTitle} event photo ${idx + 1}`}
                  width={item.thumb_width}
                  height={item.thumb_height}
                  loading="lazy"
                  decoding="async"
                  className="h-full w-full object-cover"
                />
                {item.is_featured || item.is_cover ? (
                  <div className="pointer-events-none absolute left-2 top-2 ui-flex ui-flex-wrap ui-gap-1">
                    {item.is_featured ? <Badge tone="ink">Featured</Badge> : null}
                    {item.is_cover ? <Badge tone="outline">Cover</Badge> : null}
                  </div>
                ) : null}
              </div>
              {item.caption ? (
                <span className="line-clamp-2 px-2.5 py-2 ui-text-xs text-text-default wrap-anywhere">
                  {item.caption}
                </span>
              ) : null}
            </button>
          ))}
        </div>
      ) : null}

      {gallery && totalPages > 1 ? (
        <Pagination
          meta={{
            page: gallery.page,
            page_size: gallery.page_size,
            total_items: gallery.total,
            total_pages: totalPages,
          }}
          onPageChange={(nextPage) => {
            setPage(nextPage);
            setLightboxIndex(null);
          }}
        />
      ) : null}

      <EventPhotoLightbox
        items={gallery?.items ?? []}
        activeIndex={lightboxIndex}
        eventTitle={eventTitle}
        photographerCredit={gallery?.album.photographer_credit ?? null}
        canRequestTakedown={Boolean(gallery?.can_request_takedown)}
        onClose={() => setLightboxIndex(null)}
        onSelectIndex={setLightboxIndex}
        onRequestTakedown={(photo) => {
          setTakedownNotice(null);
          setTakedownPhoto(photo);
        }}
      />

      <PhotoTakedownDialog
        eventId={eventId}
        eventTitle={eventTitle}
        photo={takedownPhoto}
        onClose={() => setTakedownPhoto(null)}
        onSubmitted={() => {
          setTakedownPhoto(null);
          setLightboxIndex(null);
          setTakedownNotice(
            'Removal request submitted. Organizers will review it and remove the photo if approved.',
          );
        }}
      />
    </article>
  );
}
