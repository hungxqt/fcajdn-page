import type { LocationView, TicketView } from '../../types/api';
import { ActiveTicketHero } from './ActiveTicketHero';

/** Backward-compatible ticket entry point used by the deep-link page and tests. */
export function EventTicket({ ticket, location = null }: { ticket: TicketView; location?: LocationView | null }) {
  return <ActiveTicketHero ticket={ticket} compact location={location} />;
}
