import type { ModerationBlockReason } from '../types/api';

export type ModerationDomain = 'attendee' | 'speaker';
export type ModerationActionKind = 'approve' | 'request_changes' | 'reject' | 'revoke';

/**
 * Maps backend moderation hint block codes to clear UI explanations across
 * Attendee Registration and Speaker Proposal moderation panels.
 */
export function moderationBlockedReasonLabel(
  reason: ModerationBlockReason | null | undefined,
  domain: ModerationDomain,
  action: ModerationActionKind,
): string | null {
  if (!reason) return null;

  switch (reason) {
    case 'own_application':
      if (action === 'approve') return 'You cannot approve your own application.';
      if (action === 'reject') return 'You cannot reject your own application.';
      if (action === 'revoke') return 'You cannot revoke your own application.';
      return 'You cannot moderate your own application.';
    case 'own_submission':
      return 'You cannot moderate your own speaker proposal.';
    case 'admin_only':
      return 'Only global admins can revoke participation and restrict future applications.';
    case 'event_not_open':
      return 'The event is no longer published.';
    case 'started':
    case 'event_started':
      if (action === 'approve') {
        return domain === 'attendee'
          ? 'The event has started, so this application cannot be approved.'
          : 'The event has started, so this proposal cannot be approved.';
      }
      if (action === 'request_changes') {
        return 'The event has started, so revisions can no longer be requested.';
      }
      return 'The event has already started, so approved participation cannot be rejected or revoked.';
    case 'checked_in':
      return 'This participant has already checked in at the event, so their approval cannot be rejected or revoked.';
    case 'applicant_not_active':
      return 'The applicant account is suspended.';
    case 'not_pending':
      return domain === 'attendee'
        ? 'The application is no longer pending review.'
        : 'This proposal is no longer in a status that allows this action.';
    case 'not_moderatable':
      return domain === 'attendee'
        ? 'Only pending or approved attendee registrations can be rejected or revoked.'
        : 'Only pending, revision-requested, or approved speaker proposals can be rejected or revoked.';
    default:
      return null;
  }
}
