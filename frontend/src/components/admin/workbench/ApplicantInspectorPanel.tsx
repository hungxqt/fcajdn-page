import { ExternalLink } from 'lucide-react';
import type { ReactNode } from 'react';
import { Button } from '@/components/ui/Button';

export interface InspectorField { label: string; value: ReactNode; mono?: boolean }

export function ApplicantInspectorPanel({ title, subtitle, fields, warning, actions, detailHref }: { title: string; subtitle?: string; fields: InspectorField[]; warning?: ReactNode; actions?: ReactNode; detailHref?: string }) {
  return (
    <aside className="ui-flex ui-flex-col ui-gap-4 min-w-0 wrap-anywhere rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card" aria-label={`Applicant ${title}`} data-slot="applicant-inspector">
      <header>
        <p className="ui-m-0 text-xs font-medium uppercase tracking-wide text-text-muted">Selected applicant</p>
        <h2 className="ui-m-0 ui-mt-2 text-lg font-semibold leading-heading tracking-heading text-text-strong text-balance">Applicant · {title}</h2>
        {subtitle ? <p className="ui-m-0 ui-mt-2 text-sm text-text-muted">{subtitle}</p> : null}
      </header>
      {warning ? <div className="rounded-md bg-surface-muted p-4 text-sm text-text-default">{warning}</div> : null}
      <dl className="ui-m-0 ui-flex ui-flex-col ui-gap-3">
        {fields.map((field) => <div key={field.label} className="pb-3 last:pb-0"><dt className="text-xs font-medium uppercase tracking-wide text-text-muted">{field.label}</dt><dd className={`ui-m-0 ui-mt-2 whitespace-pre-wrap text-sm text-text-default ${field.mono ? 'font-mono tabular-nums' : ''}`}>{field.value}</dd></div>)}
      </dl>
      {actions ? <div className="ui-flex ui-flex-wrap ui-gap-2">{actions}</div> : null}
      {detailHref ? <Button asChild variant="outline" size="sm"><a href={detailHref}>Open details page <ExternalLink className="size-ext-16" aria-hidden="true" /></a></Button> : null}
    </aside>
  );
}
