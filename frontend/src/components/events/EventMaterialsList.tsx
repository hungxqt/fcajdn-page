import type { ReactNode } from 'react';
import { ExternalLink, type LucideIcon } from 'lucide-react';
import { Button } from '../ui/Button';

/**
 * One row of a resource list: icon, then title, description and status, then the actions (to the
 * right from 640px, below the text on phones). `expanded` is optional content under the text.
 */
export function HubRow({
  id,
  icon: Icon,
  title,
  titleAs: TitleTag = 'p',
  description,
  status,
  actions,
  expanded,
}: {
  id?: string;
  icon: LucideIcon;
  title: ReactNode;
  titleAs?: 'p' | 'h4';
  description?: ReactNode;
  status?: ReactNode;
  actions?: ReactNode;
  expanded?: { id: string; open: boolean; content: ReactNode };
}) {
  return (
    <li id={id} className="after-event-row" data-slot="after-event-row">
      <Icon className="after-event-row-icon size-ext-16" aria-hidden="true" />
      <div className="min-w-0 ui-flex ui-flex-col ui-gap-1">
        <TitleTag className="ui-m-0 break-words text-base font-semibold text-text-strong">{title}</TitleTag>
        {description ? <p className="ui-m-0 break-words ui-text-sm text-text-muted">{description}</p> : null}
        {status ? (
          <p className="ui-m-0 break-words ui-text-sm text-text-muted" data-slot="after-event-row-status">
            {status}
          </p>
        ) : null}
      </div>
      {actions ? <div className="after-event-row-actions">{actions}</div> : null}
      {expanded ? (
        <div id={expanded.id} className="after-event-row-extra" hidden={!expanded.open}>
          {expanded.open ? expanded.content : null}
        </div>
      ) : null}
    </li>
  );
}

/** Outline button for a link that leaves the site; the accessible name keeps the visible label. */
export function ExternalAction({ href, label, accessibleLabel }: { href: string; label: string; accessibleLabel: string }) {
  return (
    <Button asChild variant="outline" className="ui-touch-target">
      <a href={href} target="_blank" rel="noopener noreferrer" aria-label={`${accessibleLabel} (opens in a new tab)`}>
        {label}
        <ExternalLink size={14} aria-hidden="true" />
      </a>
    </Button>
  );
}
