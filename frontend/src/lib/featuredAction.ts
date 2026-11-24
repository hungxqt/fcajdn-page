import type { EventSummaryView } from '@/types/api';

export interface FeaturedAction {
  label: string;
  /** True only for the call to register, so tests and styling can tell it apart. */
  isRegister: boolean;
}

/**
 * The single call to action on an event card.
 *
 * "Register now" appears only while the event is published and the registration window is open and
 * the viewer has no application yet. Anyone who already has a row sees where it stands instead,
 * and everything else just opens the event page.
 */
export function featuredAction(
  event: Pick<EventSummaryView, 'status'> & {
    registration_window?: Partial<EventSummaryView['registration_window']> | null;
  },
  viewer?: {
    attendee_participation?: { status: string } | null;
    speaker_participation?: { status: string } | null;
    participation?: { type: string; status: string } | null;
  } | null,
): FeaturedAction {
  const open = (label: string): FeaturedAction => ({ label, isRegister: false });
  if (event.status !== 'published') return open('View event');

  const attendee = viewer?.attendee_participation ?? (viewer?.participation?.type === 'attendee' ? viewer.participation : null);
  const speaker = viewer?.speaker_participation ?? (viewer?.participation?.type === 'speaker' ? viewer.participation : null);

  if (attendee?.status === 'registered') return open('View ticket');
  if (attendee?.status === 'pending') return open('View registration');
  if (attendee?.status === 'revoked') return open('View event');
  if (speaker?.status === 'approved') return open('View ticket');
  // A pending speaker proposal does not stop the person from registering to attend.

  if (event.registration_window?.is_open) return { label: 'Register now', isRegister: true };
  return open('View event');
}
