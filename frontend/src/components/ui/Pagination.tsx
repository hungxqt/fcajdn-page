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
      aria-label="Phân trang"
    >
      <span className="text-sm text-subtle tabular-nums">
        Trang {meta.page} / {meta.total_pages} · Tổng {meta.total_items} mục
      </span>
      <div className="flex items-center gap-2">
        <Button
          variant="outline"
          size={buttonSize}
          disabled={meta.page <= 1}
          onClick={() => onPageChange(meta.page - 1)}
        >
          <ChevronLeft size={15} />
          Trước
        </Button>
        <Button
          variant="outline"
          size={buttonSize}
          disabled={meta.page >= meta.total_pages}
          onClick={() => onPageChange(meta.page + 1)}
        >
          Sau
          <ChevronRight size={15} />
        </Button>
      </div>
    </nav>
  );
}
