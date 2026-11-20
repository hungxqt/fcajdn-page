import { useCallback, useEffect, useMemo, useState } from 'react';
import { CalendarDays, RefreshCw } from 'lucide-react';
import { Link } from 'react-router-dom';
import { apiFetch, ApiError } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { ListResponse, RegistrationView, TicketView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { StatusBadge } from '../ui/status-badge';
import { ActiveTicketHero } from '../tickets/ActiveTicketHero';
import { findUpcomingTicketRegistration, UpcomingTicketBanner } from '../tickets/UpcomingTicketBanner';
import { AccountFrame } from './AccountFrame';

export function MeOverview() {
  const [registrations, setRegistrations] = useState<RegistrationView[]>([]);
  const [ticket, setTicket] = useState<TicketView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [ticketUnavailable, setTicketUnavailable] = useState(false);
  const now = useMemo(() => new Date(), []);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    setTicketUnavailable(false);
    try {
      const response = await apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
        query: { sort: 'event_starts_at', page: 1, page_size: 100 },
      });
      setRegistrations(response.data);
      const active = response.data
        .filter((item) => item.status === 'registered' && new Date(item.event.ends_at) > now)
        .sort((a, b) => new Date(a.event.starts_at).getTime() - new Date(b.event.starts_at).getTime())[0];
      if (!active) {
        setTicket(null);
        return;
      }
      try {
        const nextTicket = await apiFetch<TicketView>(
          `/api/v1/me/participations/${encodeURIComponent(active.id)}/ticket`,
        );
        setTicket(nextTicket);
      } catch (ticketError) {
        setTicket(null);
        if (ticketError instanceof ApiError && ticketError.code === 'ticket_not_issued') {
          setTicketUnavailable(true);
        } else {
          throw ticketError;
        }
      }
    } catch (loadError) {
      setError(getFriendlyErrorMessage(loadError));
    } finally {
      setLoading(false);
    }
  }, [now]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const upcoming = registrations
    .filter((item) => new Date(item.event.ends_at) > now && item.status !== 'cancelled' && item.status !== 'rejected')
    .sort((a, b) => new Date(a.event.starts_at).getTime() - new Date(b.event.starts_at).getTime());
  const bannerRegistration = findUpcomingTicketRegistration(registrations, now);

  return (
    <AccountFrame>
      <header>
        <h1 className="m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">Vé của tôi</h1>
        <p className="ui-m-0 ui-mt-2 text-base text-text-muted">Mở mã QR hoặc lưu vé trên thiết bị trước khi đến sự kiện.</p>
      </header>

      {bannerRegistration ? <UpcomingTicketBanner registration={bannerRegistration} now={now} /> : null}

      {loading ? (
        <div className="grid ui-gap-6" role="status" aria-label="Đang tải vé">
          <div className="h-ext-64 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
          <div className="h-[220px] animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        </div>
      ) : error ? (
        <Alert tone="destructive" action={<Button variant="outline" size="sm" onClick={() => void load()}><RefreshCw className="size-ext-16" aria-hidden="true" /> Thử lại</Button>}>
          Không tải được vé của bạn. {error}
        </Alert>
      ) : ticket ? (
        <ActiveTicketHero ticket={ticket} />
      ) : (
        <div className="rounded-md border border-solid border-border-hairline bg-surface-base p-7 shadow-card">
          <h2 className="m-0 text-lg font-semibold text-text-strong">Bạn chưa có vé sắp diễn ra.</h2>
          {ticketUnavailable ? <p className="ui-m-0 ui-mt-2 text-sm text-text-muted">Đơn của bạn đã được duyệt nhưng vé chưa được cấp. Hãy thử lại sau.</p> : null}
          <Link to="/events" className="[margin-top:var(--spacing-5)] ui-flex min-h-ext-48 ui-items-center rounded-lg border border-solid border-action-primary bg-action-primary px-7 py-2 text-sm font-medium text-text-inverse no-underline outline-none hover:bg-action-primary-hover focus-visible:shadow-focus">Khám phá sự kiện</Link>
        </div>
      )}

      <section aria-labelledby="upcoming-title">
        <div className="ui-mb-4 ui-flex ui-items-center ui-justify-between ui-gap-3">
          <h2 id="upcoming-title" className="m-0 text-lg font-semibold tracking-heading text-text-strong">Sắp diễn ra</h2>
          <Link to="/me/participations" className="text-sm font-medium text-text-default outline-none hover:underline focus-visible:shadow-focus">Xem tất cả</Link>
        </div>
        {loading ? null : upcoming.length === 0 ? (
          <p className="m-0 rounded-md bg-surface-muted p-5 text-sm text-text-muted">Không có lượt tham gia sắp tới.</p>
        ) : (
          <ul className="m-0 grid list-none ui-gap-3 p-0">
            {upcoming.map((registration) => (
              <li key={registration.id} className="grid ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-5 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center">
                <div className="min-w-0">
                  <Link to={`/events/${registration.event.id}`} className="break-words font-semibold text-text-strong outline-none hover:underline focus-visible:shadow-focus">{registration.event.title}</Link>
                  <div className="ui-mt-2 ui-flex ui-items-center ui-gap-2 font-mono text-sm tabular-nums text-text-subtle"><CalendarDays className="size-ext-16" aria-hidden="true" />{formatEventDateTime(registration.event.starts_at)}</div>
                </div>
                <StatusBadge status={registration.status} effectiveStatus={registration.effective_status} eventEndsAt={registration.event.ends_at} />
              </li>
            ))}
          </ul>
        )}
      </section>
    </AccountFrame>
  );
}
