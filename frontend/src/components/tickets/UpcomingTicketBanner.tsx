import { Clock3, Ticket } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Button } from '../ui/Button';
import type { RegistrationView } from '../../types/api';

const WINDOW_MS = 72 * 60 * 60 * 1000;

// Exported for the homepage slot and account overview selection.
// eslint-disable-next-line react-refresh/only-export-components
export function findUpcomingTicketRegistration(
  registrations: RegistrationView[],
  now = new Date(),
): RegistrationView | null {
  const nowMs = now.getTime();
  return (
    registrations
      .filter((registration) => {
        const startsAt = new Date(registration.event.starts_at).getTime();
        const endsAt = new Date(registration.event.ends_at).getTime();
        return (
          registration.status === 'registered' &&
          startsAt - nowMs <= WINDOW_MS &&
          endsAt > nowMs
        );
      })
      .sort(
        (a, b) =>
          new Date(a.event.starts_at).getTime() - new Date(b.event.starts_at).getTime(),
      )[0] ?? null
  );
}

function relativeStart(startsAt: string, now: Date) {
  const difference = new Date(startsAt).getTime() - now.getTime();
  if (difference <= 0) return null;
  const minutes = Math.max(1, Math.ceil(difference / 60000));
  if (minutes < 60) return `${minutes} phút`;
  const hours = Math.max(1, Math.floor(minutes / 60));
  if (hours < 48) return `${hours} giờ`;
  return `${Math.floor(hours / 24)} ngày`;
}

export function UpcomingTicketBanner({
  registration,
  now = new Date(),
}: {
  registration: RegistrationView;
  now?: Date;
}) {
  const startsIn = relativeStart(registration.event.starts_at, now);
  return (
    <aside className="grid ui-gap-4 rounded-md border border-solid border-border-focus bg-surface-base p-5 shadow-card sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center" aria-label="Vé sắp diễn ra">
      <div className="ui-flex min-w-0 ui-gap-3">
        <Clock3 className="[margin-top:var(--spacing-1)] size-6 shrink-0 text-text-strong" aria-hidden="true" />
        <div className="min-w-0">
          <div className="font-semibold text-text-strong">{startsIn ? `Sự kiện bắt đầu trong ${startsIn}` : 'Sự kiện đang diễn ra'}</div>
          <p className="ui-m-0 [margin-top:var(--spacing-1)] text-sm text-text-muted">Hãy lưu vé để dùng khi mất mạng.</p>
        </div>
      </div>
      <Button asChild className="min-h-ext-48 w-full sm:w-auto">
        <Link to={`/me/participations/${encodeURIComponent(registration.id)}/ticket`}>
          <Ticket className="size-ext-16" aria-hidden="true" /> Mở vé QR
        </Link>
      </Button>
    </aside>
  );
}
