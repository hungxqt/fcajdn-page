import { Link } from 'react-router-dom';
import { ArrowRight, Mic2 } from 'lucide-react';
import type { EventSummaryView } from '@/types/api';
import { formatEventDateTime } from '@/lib/eventFormat';
import { Button } from '@/components/ui/Button';

export function CfpBand({ event }: { event: EventSummaryView }) {
  return (
    <aside className="grid gap-5 rounded-md bg-surface-inverse p-5 text-text-inverse md:grid-cols-8 md:items-center md:p-7">
      <div className="md:col-span-6">
        <p className="mt-0 mb-2 inline-flex items-center gap-2 text-xs font-medium uppercase tracking-heading text-text-inverse">
          <Mic2 className="size-ext-16" aria-hidden="true" /> CFP đang mở
        </p>
        <h2 className="m-0 text-balance text-lg font-semibold leading-heading md:text-2xl">
          Chia sẻ câu chuyện của bạn tại {event.title}
        </h2>
        {event.speaker_application_window.closes_at ? (
          <p className="mt-2 mb-0 font-mono text-sm text-text-inverse tabular-nums">
            Nhận đề xuất đến {formatEventDateTime(event.speaker_application_window.closes_at)}
          </p>
        ) : null}
      </div>
      <Button asChild variant="outline" size="lg" className="md:col-span-2">
        <Link to={`/events/${event.id}/apply`}>
          Nộp đề xuất speaker
          <ArrowRight className="size-ext-16" aria-hidden="true" />
        </Link>
      </Button>
    </aside>
  );
}
