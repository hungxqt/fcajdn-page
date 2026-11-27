import { useCheckInProgress } from './useCheckInProgress';

interface CheckInProgressProps {
  eventId: string;
  revision: number;
  browserOffline: boolean;
}

export function CheckInProgress({ eventId, revision, browserOffline }: CheckInProgressProps) {
  const { summary, error } = useCheckInProgress(eventId, revision);
  const offline = browserOffline || error === 'offline';
  const hint = offline ? 'Offline' : error && summary ? 'Update delayed' : null;

  if (!summary) {
    return (
      <p className="ui-m-0 ui-text-sm text-text-muted" role="status">
        {offline ? 'Check-in progress unavailable · Offline' : error ? 'Check-in progress unavailable' : 'Loading check-in progress…'}
      </p>
    );
  }

  const { checked_in_attendees, confirmed_attendees, checked_in_speakers, approved_speakers } = summary;
  const checkedIn = checked_in_attendees + checked_in_speakers;
  const confirmed = confirmed_attendees + approved_speakers;

  return (
    <div className="ui-flex ui-flex-col ui-gap-1">
      <p className="ui-m-0 ui-text-sm text-text-strong tabular-nums">
        {`Checked in: ${checked_in_attendees}/${confirmed_attendees} guests · ${checked_in_speakers}/${approved_speakers} speakers`}
        {hint ? <span className="text-text-muted" role="status">{` · ${hint}`}</span> : null}
      </p>
      <progress
        aria-label="Total check-in progress"
        aria-valuetext={`${checkedIn} of ${confirmed} checked in`}
        className="block h-1 w-full appearance-none overflow-hidden rounded-lg border-0 bg-border-hairline [&::-webkit-progress-bar]:bg-border-hairline [&::-webkit-progress-value]:rounded-lg [&::-webkit-progress-value]:bg-action-primary [&::-moz-progress-bar]:rounded-lg [&::-moz-progress-bar]:bg-action-primary"
        value={checkedIn}
        max={Math.max(confirmed, 1)}
      />
    </div>
  );
}
