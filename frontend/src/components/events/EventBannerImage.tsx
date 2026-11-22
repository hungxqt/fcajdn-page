import { useEffect, useState } from 'react';
import { useI18n } from '../../i18n/I18nContext';
import { fetchDraftBannerBlobUrl } from '../../lib/api';
import type { EventBannerView, EventStatus } from '../../types/api';

function safeRevokeBlobUrl(url: string | null): void {
  if (!url) return;
  if (typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
    try {
      URL.revokeObjectURL(url);
    } catch {
      // Ignore cleanup errors.
    }
  }
}

export interface EventBannerImageProps {
  banner?: EventBannerView | null;
  eventTitle: string;
  eventStatus?: EventStatus;
  rounded?: boolean;
  priority?: 'high' | 'default';
  showPlaceholder?: boolean;
  placeholderLabel?: string;
  className?: string;
}

export function EventBannerImage({
  banner,
  eventTitle,
  eventStatus,
  rounded = false,
  priority = 'default',
  showPlaceholder = false,
  placeholderLabel,
  className = '',
}: EventBannerImageProps) {
  const { t } = useI18n();
  const resolvedPlaceholder = placeholderLabel ?? t('pub.banner.noBanner');
  const bannerUrl = banner?.url ?? null;
  const requiresAuthFetch = Boolean(bannerUrl && eventStatus === 'draft');

  const [draftBlob, setDraftBlob] = useState<{ forUrl: string; url: string } | null>(null);
  const [failedDraftUrl, setFailedDraftUrl] = useState<string | null>(null);
  const [failedImgSrc, setFailedImgSrc] = useState<string | null>(null);

  useEffect(() => {
    if (!requiresAuthFetch || !bannerUrl) {
      return undefined;
    }

    let active = true;
    let ownedObjectUrl: string | null = null;
    const controller = new AbortController();

    fetchDraftBannerBlobUrl(bannerUrl, controller.signal)
      .then((blobUrl) => {
        if (!active) {
          if (blobUrl) safeRevokeBlobUrl(blobUrl);
          return;
        }
        if (blobUrl) {
          ownedObjectUrl = blobUrl;
          setDraftBlob({ forUrl: bannerUrl, url: blobUrl });
          setFailedDraftUrl(null);
        } else {
          setDraftBlob(null);
          setFailedDraftUrl(bannerUrl);
        }
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (active) {
          setDraftBlob(null);
          setFailedDraftUrl(bannerUrl);
        }
      });

    return () => {
      active = false;
      controller.abort();
      if (ownedObjectUrl) {
        safeRevokeBlobUrl(ownedObjectUrl);
      }
    };
  }, [requiresAuthFetch, bannerUrl]);

  const frameClass = [
    'event-banner-frame',
    rounded ? 'event-banner-frame-rounded' : '',
    className,
  ]
    .filter(Boolean)
    .join(' ');

  if (!bannerUrl) {
    if (!showPlaceholder) return null;
    return (
      <div className={frameClass}>
        <div className="event-banner-placeholder">{resolvedPlaceholder}</div>
      </div>
    );
  }

  const resolvedSrc = requiresAuthFetch
    ? draftBlob?.forUrl === bannerUrl
      ? draftBlob.url
      : null
    : bannerUrl;

  if (!resolvedSrc) {
    const label =
      requiresAuthFetch && failedDraftUrl === bannerUrl
        ? t('pub.banner.draftFailed')
        : t('pub.banner.draftLoading');
    return (
      <div className={frameClass}>
        <div className="event-banner-placeholder">{label}</div>
      </div>
    );
  }

  if (failedImgSrc === resolvedSrc) {
    return (
      <div className={frameClass}>
        <div className="event-banner-placeholder">{t('pub.banner.unavailable')}</div>
      </div>
    );
  }

  const width = banner?.width && banner.width > 0 ? banner.width : 1600;
  const height = banner?.height && banner.height > 0 ? banner.height : 900;

  return (
    <div className={frameClass}>
      <img
        className="event-banner-img"
        src={resolvedSrc}
        alt={t('pub.banner.alt', { title: eventTitle })}
        width={width}
        height={height}
        {...(priority === 'high'
          ? { fetchPriority: 'high' as const }
          : { loading: 'lazy' as const, decoding: 'async' as const })}
        onError={() => setFailedImgSrc(resolvedSrc)}
      />
    </div>
  );
}
