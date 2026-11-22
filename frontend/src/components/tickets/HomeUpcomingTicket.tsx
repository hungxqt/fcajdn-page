import { useEffect, useMemo, useState } from 'react';
import { useAuth } from '../../context/AuthContext';
import { apiFetch } from '../../lib/api';
import type { ListResponse, RegistrationView } from '../../types/api';
import { findUpcomingTicketRegistration, UpcomingTicketBanner } from './UpcomingTicketBanner';

/**
 * Homepage slot for signed-in members (review F-06, decision #2): shows the
 * UpcomingTicketBanner when an approved ticket starts within 72 hours.
 * Renders nothing for guests, while loading, or when the request fails,
 * so the public homepage never depends on member data.
 */
export function HomeUpcomingTicket() {
  const { user } = useAuth();
  const [registrations, setRegistrations] = useState<RegistrationView[]>([]);
  const now = useMemo(() => new Date(), []);

  useEffect(() => {
    if (!user) return;
    const controller = new AbortController();
    apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
      query: { sort: 'event_starts_at', page: 1, page_size: 100 },
      signal: controller.signal,
    })
      .then((response) => setRegistrations(response.data))
      .catch(() => setRegistrations([]));
    return () => controller.abort();
  }, [user]);

  const registration = user ? findUpcomingTicketRegistration(registrations, now) : null;
  if (!registration) return null;
  return <UpcomingTicketBanner registration={registration} now={now} />;
}
