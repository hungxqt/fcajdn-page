import type { LocationView } from '../types/api';

const MAPS_SEARCH_URL = 'https://www.google.com/maps/search/?api=1&query=';

export interface TicketVenue {
  name: string | null;
  address: string | null;
  /** Text used for the map search and the copy button. */
  query: string;
}

/** Venue of an in-person or hybrid event; online events and events without a venue have none. */
export function ticketVenue(location: LocationView | null | undefined): TicketVenue | null {
  if (!location || location.type === 'online') return null;
  const name = location.venue_name?.trim() || null;
  const address = location.venue_address?.trim() || null;
  if (!name && !address) return null;
  const query = name && address && !address.includes(name) ? `${name}, ${address}` : (address ?? name ?? '');
  return { name, address, query };
}

export function mapsSearchUrl(query: string): string {
  return `${MAPS_SEARCH_URL}${encodeURIComponent(query)}`;
}
