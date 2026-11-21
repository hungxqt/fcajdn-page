import { ChevronLeft, ChevronRight } from 'lucide-react';
import { Button, type ButtonSize } from './Button';
import type { PageMeta } from '../../types/api';

export function Pagination({
  meta,
  onPageChange,
  buttonSize = 'sm',
}: {
  meta: PageMeta;
  onPageChange: (nextPage: number) => void;
  buttonSize?: ButtonSize;
}) {
  if (meta.total_pages <= 1) return null;
  return (
    <nav
      className="flex items-center justify-between gap-3 mt-6 flex-wrap"
      aria-label="Pagination"
    >
      <span className="text-sm text-subtle tabular-nums">
        Page {meta.page} of {meta.total_pages} · {meta.total_items} total items
      </span>
      <div className="flex items-center gap-2">
        <Button
          variant="outline"
          size={buttonSize}
          disabled={meta.page <= 1}
          onClick={() => onPageChange(meta.page - 1)}
        >
          <ChevronLeft size={15} />
          Previous
        </Button>
        <Button
          variant="outline"
          size={buttonSize}
          disabled={meta.page >= meta.total_pages}
          onClick={() => onPageChange(meta.page + 1)}
        >
          Next
          <ChevronRight size={15} />
        </Button>
      </div>
    </nav>
  );
}
