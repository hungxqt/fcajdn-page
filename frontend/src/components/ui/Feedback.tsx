import type { ReactNode } from 'react';
import { Loader2 } from 'lucide-react';

export function LoadingState({ label = 'Đang tải dữ liệu...' }: { label?: string }) {
  return (
    <div className="card flex items-center justify-center gap-3" role="status" aria-live="polite">
      <Loader2 size={18} className="spin" aria-hidden="true" />
      <span className="text-muted">{label}</span>
    </div>
  );
}

export function EmptyState({
  title,
  description,
  action,
}: {
  title: string;
  description?: string;
  action?: ReactNode;
}) {
  return (
    <div className="card flex flex-col items-start gap-2">
      <div className="font-semibold" style={{ fontSize: 16 }}>
        {title}
      </div>
      {description ? <p className="text-muted" style={{ margin: 0 }}>{description}</p> : null}
      {action ? <div className="mt-2">{action}</div> : null}
    </div>
  );
}
