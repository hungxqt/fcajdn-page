import { Link } from 'react-router-dom';
import { ArrowRight, Mic2 } from 'lucide-react';
import type { EventSummaryView } from '@/types/api';
import { formatEventDateTime } from '@/lib/eventFormat';
import { Button } from '@/components/ui/Button';

export function CfpBand({ event }: { event: EventSummaryView }) {
  return (
    <aside className="theme-stage stage-edge grid ui-gap-4 rounded-md bg-surface-inverse p-5 text-text-inverse md:grid-cols-8 md:p-7">
      <div className="md:col-span-5">
        <p className="ui-m-0 ui-mb-2 ui-flex ui-items-center ui-gap-2 text-xs font-medium uppercase tracking-heading text-text-inverse" data-slot="cfp-label">
          <Mic2 className="size-ext-16 shrink-0" aria-hidden="true" /> CFP open
        </p>
        <h2 className="ui-m-0 text-balance text-lg font-semibold leading-heading md:text-2xl">
          Share your story at {event.title}
        </h2>
        {event.speaker_application_window.closes_at ? (
          <p className="ui-m-0 ui-mt-2 font-mono text-sm text-text-inverse tabular-nums">
            Proposals accepted until {formatEventDateTime(event.speaker_application_window.closes_at)}
          </p>
        ) : null}
      </div>
      <Button asChild variant="outline" size="lg" className="whitespace-nowrap md:col-span-3">
        <Link to={`/events/${event.id}/apply`}>
          <span className="ui-flex ui-items-center ui-gap-2 text-text-strong" data-slot="button-label">
            Submit a talk
            <ArrowRight className="size-ext-16 text-text-strong" aria-hidden="true" />
          </span>
        </Link>
      </Button>
    </aside>
  );
}
