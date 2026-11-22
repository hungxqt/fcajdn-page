import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useI18n } from '../../i18n/I18nContext';
import type { PageMeta } from '../../types/api';
import { Button } from './Button';

export function Pagination({
  meta,
  onPageChange,
}: {
  meta: PageMeta;
  onPageChange: (nextPage: number) => void;
}) {
  const { t } = useI18n();
  if (meta.total_pages <= 1) return null;
  return (
    <nav
      className="flex items-center justify-between gap-3 mt-6 flex-wrap"
      aria-label={t('pagination.ariaLabel')}
    >
      <span className="text-sm text-subtle tabular-nums">
        {t('pagination.summary', {
          page: meta.page,
          totalPages: meta.total_pages,
          total: meta.total_items,
        })}
      </span>
      <div className="flex items-center gap-2">
        <Button
          variant="outline"
          size="sm"
          disabled={meta.page <= 1}
          onClick={() => onPageChange(meta.page - 1)}
        >
          <ChevronLeft size={15} aria-hidden="true" />
          {t('pagination.prev')}
        </Button>
        <Button
          variant="outline"
          size="sm"
          disabled={meta.page >= meta.total_pages}
          onClick={() => onPageChange(meta.page + 1)}
        >
          {t('pagination.next')}
          <ChevronRight size={15} aria-hidden="true" />
        </Button>
      </div>
    </nav>
  );
}
