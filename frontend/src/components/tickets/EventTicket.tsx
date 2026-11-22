import type { TicketView } from '../../types/api';
import { ActiveTicketHero } from './ActiveTicketHero';

/** Backward-compatible ticket entry point used by the deep-link page and tests. */
export function EventTicket({ ticket }: { ticket: TicketView }) {
  return <ActiveTicketHero ticket={ticket} compact />;
}
