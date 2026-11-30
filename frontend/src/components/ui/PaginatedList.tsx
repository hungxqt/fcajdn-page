import { useLayoutEffect, useRef, type ReactNode } from 'react';
import type { PageMeta } from '../../types/api';
import type { ButtonSize } from './Button';
import { Pagination } from './Pagination';

export function PaginatedList({
  meta,
  onPageChange,
  buttonSize,
  children,
}: {
  meta?: PageMeta;
  onPageChange: (page: number) => void;
  buttonSize?: ButtonSize;
  children: ReactNode;
}) {
  const top = useRef<HTMLDivElement>(null);
  const requestedFromBottom = useRef<number | null>(null);
  const page = meta?.page;

  useLayoutEffect(() => {
    if (requestedFromBottom.current !== page || !top.current) return;
    requestedFromBottom.current = null;
    top.current.focus({ preventScroll: true });
    top.current.scrollIntoView?.({ block: 'start' });
  }, [page]);

  const hasMorePages = meta && meta.total_pages > 1;

  return (
    <>
      {hasMorePages ? (
        <div
          ref={top}
          tabIndex={-1}
          role="group"
          aria-label={`Top pagination, page ${meta.page} of ${meta.total_pages}`}
          className="mb-2 flow-root rounded-md [&>nav]:mt-0 focus-visible:shadow-focus"
        >
          <Pagination
            meta={meta}
            buttonSize={buttonSize}
            onPageChange={(next) => {
              requestedFromBottom.current = null;
              onPageChange(next);
            }}
          />
        </div>
      ) : null}
      {children}
      {hasMorePages ? (
        <Pagination
          meta={meta}
          buttonSize={buttonSize}
          onPageChange={(next) => {
            requestedFromBottom.current = next;
            onPageChange(next);
          }}
        />
      ) : null}
    </>
  );
}
