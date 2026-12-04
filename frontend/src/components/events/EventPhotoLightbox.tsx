import { useCallback, useEffect, useInsertionEffect, useRef, type KeyboardEvent } from 'react';
import { ChevronLeft, ChevronRight, Download, Flag } from 'lucide-react';
import { Button, buttonVariants } from '../ui/Button';
import { Badge } from '../ui/Card';
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '../ui/shadcn/dialog';
import type { EventPhotoItemView } from '../../types/api';

export interface EventPhotoLightboxProps {
  items: EventPhotoItemView[];
  activeIndex: number | null;
  eventTitle: string;
  photographerCredit: string | null;
  canRequestTakedown: boolean;
  onClose: () => void;
  onSelectIndex: (nextIndex: number) => void;
  onRequestTakedown: (photo: EventPhotoItemView) => void;
}

export function EventPhotoLightbox({
  items,
  activeIndex,
  eventTitle,
  photographerCredit,
  canRequestTakedown,
  onClose,
  onSelectIndex,
  onRequestTakedown,
}: EventPhotoLightboxProps) {
  const photo =
    activeIndex !== null && activeIndex >= 0 && activeIndex < items.length
      ? items[activeIndex]
      : null;
  const open = photo !== null;
  const openerRef = useRef<HTMLElement | null>(null);

  useInsertionEffect(() => {
    if (open && openerRef.current === null) {
      openerRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }
  }, [open]);

  const restoreOpenerFocus = useCallback(() => {
    const opener = openerRef.current;
    if (!opener?.isConnected) return;
    opener.focus();
    openerRef.current = null;
  }, []);

  useEffect(() => {
    if (!open) return;
    return () => {
      window.setTimeout(restoreOpenerFocus, 0);
    };
  }, [open, restoreOpenerFocus]);

  const currentIndex = activeIndex ?? 0;
  const hasPrev = currentIndex > 0;
  const hasNext = currentIndex + 1 < items.length;

  const handleKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key === 'ArrowLeft' && hasPrev) {
      event.preventDefault();
      onSelectIndex(currentIndex - 1);
    } else if (event.key === 'ArrowRight' && hasNext) {
      event.preventDefault();
      onSelectIndex(currentIndex + 1);
    }
  };

  const photoAlt = photo
    ? photo.alt_text || photo.caption || `${eventTitle} event photo ${currentIndex + 1}`
    : '';

  return (
    <Dialog
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) onClose();
      }}
    >
      <DialogContent
        size="xl"
        aria-describedby={undefined}
        onKeyDown={handleKeyDown}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          restoreOpenerFocus();
        }}
      >
        <DialogHeader>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <DialogTitle>
              {photo ? `Photo ${currentIndex + 1} of ${items.length}` : 'Event photo'}
            </DialogTitle>
            {photo?.is_featured ? <Badge tone="ink">Featured</Badge> : null}
            {photo?.is_cover ? <Badge tone="outline">Album cover</Badge> : null}
          </div>
        </DialogHeader>

        {photo ? (
          <div className="ui-flex ui-flex-col ui-gap-3 min-w-0">
            <span className="sr-only" aria-live="polite">
              Showing photo {currentIndex + 1} of {items.length}
              {photo.caption ? `: ${photo.caption}` : ''}
            </span>

            <div className="ui-flex items-center justify-center rounded-sm border border-solid border-border-hairline bg-surface-muted p-2 sm:p-3">
              <img
                src={photo.full_url}
                alt={photoAlt}
                width={photo.full_width}
                height={photo.full_height}
                decoding="async"
                className="mx-auto max-h-[65dvh] w-auto max-w-full rounded-sm object-contain"
              />
            </div>

            {photo.caption || photographerCredit ? (
              <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2 text-sm">
                {photo.caption ? (
                  <p className="ui-m-0 min-w-0 flex-1 text-text-strong wrap-anywhere">
                    {photo.caption}
                  </p>
                ) : (
                  <span />
                )}
                {photographerCredit ? (
                  <span className="ui-text-xs text-text-muted shrink-0">
                    Photo by {photographerCredit}
                  </span>
                ) : null}
              </div>
            ) : null}
          </div>
        ) : null}

        <DialogFooter className="ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
          <div className="ui-flex ui-items-center ui-gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={!hasPrev}
              onClick={() => {
                if (hasPrev) onSelectIndex(currentIndex - 1);
              }}
            >
              <ChevronLeft size={16} aria-hidden="true" />
              Previous
            </Button>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={!hasNext}
              onClick={() => {
                if (hasNext) onSelectIndex(currentIndex + 1);
              }}
            >
              Next
              <ChevronRight size={16} aria-hidden="true" />
            </Button>
          </div>

          {photo ? (
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
              {canRequestTakedown ? (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => onRequestTakedown(photo)}
                >
                  <Flag size={14} aria-hidden="true" />
                  Request removal
                </Button>
              ) : null}
              <a
                href={photo.download_url}
                download
                className={buttonVariants({ variant: 'secondary', size: 'sm' })}
              >
                <Download size={14} aria-hidden="true" />
                Download
              </a>
            </div>
          ) : null}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
