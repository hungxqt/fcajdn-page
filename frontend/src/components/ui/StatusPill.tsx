import type { ReactNode } from 'react';
import { Ban, CircleCheck, CircleDashed, CircleX, Clock, Hourglass, ListOrdered } from 'lucide-react';
import { statusToneClass, type StatusTone } from '@/lib/statusTone';

const toneIcon: Record<StatusTone, typeof Clock> = {
  success: CircleCheck,
  warning: Hourglass,
  info: ListOrdered,
  error: CircleX,
  done: CircleDashed,
  neutral: Ban,
};

/** Coloured status pill with an icon so the meaning does not rely on colour alone. */
export function StatusPill({ tone, children }: { tone: StatusTone; children: ReactNode }) {
  const Icon = toneIcon[tone];
  return (
    <span
      className={`ui-flex ui-items-center ui-gap-1 self-start rounded-lg border border-solid px-3 py-1 text-xs font-semibold ${statusToneClass[tone]}`}
      data-slot="status-pill"
      data-tone={tone}
    >
      <Icon className="size-ext-16 shrink-0" aria-hidden="true" />
      {children}
    </span>
  );
}
