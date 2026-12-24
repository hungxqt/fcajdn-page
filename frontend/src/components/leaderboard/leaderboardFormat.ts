import { ACCOUNT_PATHS } from '../../lib/redirect';
import type { LeaderboardRangeView } from '../../types/api';

/** The leaderboard opt-in lives in the member profile section of account settings. */
export const LEADERBOARD_SETTING_HREF = `${ACCOUNT_PATHS.profile}#member-profile`;

export function contributionsHref(memberId: string): string {
  return `/members/${encodeURIComponent(memberId)}/contributions`;
}

export function eventsContributedLabel(count: number): string {
  return `${count.toLocaleString('en-US')} ${count === 1 ? 'event' : 'events'} contributed`;
}

export function formatPoints(points: number): string {
  return points.toLocaleString('en-US');
}

/** `+10`, `-5`, `0`. */
export function formatSignedPoints(points: number): string {
  return points > 0 ? `+${formatPoints(points)}` : formatPoints(points);
}

/** Why a signed-in member has no rank, in the order the API reports it. */
export function ineligibleReasonText(reason: string | null | undefined): string {
  switch (reason) {
    case 'profile_private':
      return 'Your public profile is private, so you are not shown on the leaderboard.';
    case 'not_opted_in':
      return 'You have not chosen to appear on the community leaderboard.';
    case 'no_points':
      return 'You have no points in this period yet.';
    default:
      return 'You are not on the leaderboard for this period.';
  }
}

/** "Showing ranks 4–28 of 34 ranked members", from `list_range` and `ranked_members`. */
export function rankRangeText(range: LeaderboardRangeView | null, rankedMembers: number): string | null {
  if (!range) return null;
  const members = rankedMembers === 1 ? 'ranked member' : 'ranked members';
  return `Showing ranks ${range.first}\u2013${range.last} of ${rankedMembers.toLocaleString('en-US')} ${members}`;
}
