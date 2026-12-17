import type { EventView } from '../../types/api';

/**
 * Event capacity for everyone; admins also see confirmed attendees, spots remaining and a bar.
 * Public payloads never carry counts (`INV-10`, CAP-01), so a public viewer sees the capacity
 * only and never a made-up fill level. Pending applications are not counted as confirmed.
 */
export function CapacityMeter({ event }: { event: Pick<EventView, 'capacity' | 'registered_count' | 'seats_remaining'> }) {
  const confirmed = event.registered_count;
  const remaining = event.seats_remaining;
  if (typeof confirmed !== 'number' || typeof remaining !== 'number') {
    return (
      <p className="ui-m-0 ui-flex ui-items-baseline ui-justify-between ui-gap-3 text-sm" data-slot="capacity-meter">
        <span className="text-text-muted">Event capacity</span>
        <span className="font-semibold tabular-nums text-text-strong">{event.capacity}</span>
      </p>
    );
  }
  const filled = Math.min(confirmed, event.capacity);
  return (
    <div className="ui-flex ui-flex-col ui-gap-2" data-slot="capacity-meter" data-scope="admin">
      <dl className="ui-m-0 ui-flex ui-flex-col ui-gap-1 text-sm">
        {([
          ['Event capacity', event.capacity],
          ['Confirmed attendees', confirmed],
          ['Spots remaining', remaining],
        ] as const).map(([label, value]) => (
          <div key={label} className="ui-flex ui-items-baseline ui-justify-between ui-gap-3">
            <dt className="text-text-muted">{label}</dt>
            <dd className="ui-m-0 font-semibold tabular-nums text-text-strong">{value}</dd>
          </div>
        ))}
      </dl>
      <progress
        className="capacity-meter-bar"
        max={Math.max(event.capacity, 1)}
        value={filled}
        aria-label={`${confirmed} of ${event.capacity} spots confirmed`}
      />
      {confirmed > event.capacity ? (
        <p className="ui-m-0 text-xs text-text-muted">Confirmed attendance is above the event capacity.</p>
      ) : null}
    </div>
  );
}
