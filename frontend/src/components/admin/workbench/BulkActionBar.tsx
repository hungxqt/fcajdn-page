import { X } from 'lucide-react';
import type { ReactNode } from 'react';
import { Button } from '@/components/ui/Button';

export function BulkActionBar({ count, children, onClear }: { count: number; children?: ReactNode; onClear: () => void }) {
  if (count === 0) return null;
  return (
    <div className="glass-strong sticky bottom-4 z-20 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 rounded-md border border-solid border-glass-border px-4 py-3 shadow-overlay" role="region" aria-label="Thao tác hàng loạt" data-slot="bulk-action-bar">
      <strong className="font-sans text-sm text-text-strong">Đã chọn {count} hồ sơ</strong>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
        {children}
        <Button className="ui-touch-target" size="sm" variant="outline" onClick={onClear}><X className="size-ext-16" aria-hidden="true" /> Bỏ chọn</Button>
      </div>
    </div>
  );
}
