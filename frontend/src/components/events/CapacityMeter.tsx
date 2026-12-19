import type { EventView } from '../../types/api';

/** From this share of the capacity taken, the count and the bar use the warning colour. */
const NEARLY_FULL_SHARE = 0.9;

/**
 * Spots remaining, with a bar of the share of the capacity already taken. The same row for every
 * viewer: "Fully booked" with a full bar once no spot is left (approvals above the capacity
 * included). Pending applications hold no seat, so the backend does not count them.
 */
function SpotsRemaining({ capacity, remaining }: { capacity: number; remaining: number }) {
  const left = Math.max(0, remaining);
  const taken = Math.max(0, Math.min(capacity, capacity - left));
  const state = left === 0 ? 'full' : taken / capacity >= NEARLY_FULL_SHARE ? 'nearly-full' : 'available';
  return (
    <div className="ui-flex ui-flex-col ui-gap-2" data-slot="spots-remaining" data-state={state}>
      <p className="ui-m-0 ui-flex ui-items-baseline ui-justify-between ui-gap-3 text-sm">
        {state === 'full' ? (
          <span className="font-semibold text-text-strong">Fully booked</span>
        ) : (
          <>
            <span className="text-text-muted">Spots remaining</span>
            <span
              className={`font-semibold tabular-nums ${state === 'nearly-full' ? 'text-status-warning-text' : 'text-text-strong'}`}
              data-slot="spots-remaining-count"
            >
              {left}
            </span>
          </>
        )}
      </p>
      <progress
        className="capacity-meter-bar"
        max={capacity}
        value={taken}
        aria-label="Spots taken"
        aria-valuetext={`${taken} of ${capacity}`}
      />
    </div>
  );
}

/**
 * Seats on the event page. Everyone sees the spots remaining while the backend sends them (a
 * published event before its registration deadline); admins also see the capacity and the
 * confirmed attendees. Without seat data nothing renders.
 */
export function CapacityMeter({ event }: { event: Pick<EventView, 'capacity' | 'registered_count' | 'seats_remaining'> }) {
  const remaining = event.seats_remaining;
  if (typeof remaining !== 'number' || event.capacity <= 0) return null;
  const confirmed = event.registered_count;
  return (
    <div className="ui-flex ui-flex-col ui-gap-2" data-slot="capacity-meter">
      {typeof confirmed === 'number' ? (
        <dl className="ui-m-0 ui-flex ui-flex-col ui-gap-1 text-sm" data-scope="admin">
          {([
            ['Event capacity', event.capacity],
            ['Confirmed attendees', confirmed],
          ] as const).map(([label, value]) => (
            <div key={label} className="ui-flex ui-items-baseline ui-justify-between ui-gap-3">
              <dt className="text-text-muted">{label}</dt>
              <dd className="ui-m-0 font-semibold tabular-nums text-text-strong">{value}</dd>
            </div>
          ))}
        </dl>
      ) : null}
      <SpotsRemaining capacity={event.capacity} remaining={remaining} />
      {typeof confirmed === 'number' && confirmed > event.capacity ? (
        <p className="ui-m-0 text-xs text-text-muted">Confirmed attendance is above the event capacity.</p>
      ) : null}
    </div>
  );
}
