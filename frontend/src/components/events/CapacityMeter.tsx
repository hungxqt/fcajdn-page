interface CapacityMeterProps {
  capacity: number;
  seatsRemaining: number;
  waitlistOpen?: boolean;
}

const LOW_SEAT_COUNT = 10;
const LOW_SEAT_RATIO = 0.2;

/** Registered / capacity (starts at 0/N), a fill bar for taken seats, and a coloured "spots left" line. */
export function CapacityMeter({ capacity, seatsRemaining, waitlistOpen = false }: CapacityMeterProps) {
  const safeCapacity = Math.max(0, capacity);
  const safeRemaining = Math.max(0, Math.min(seatsRemaining, safeCapacity));
  const registered = safeCapacity - safeRemaining;
  const tone =
    safeRemaining <= 0
      ? waitlistOpen ? 'warning' : 'error'
      : safeRemaining <= LOW_SEAT_COUNT || (safeCapacity > 0 && safeRemaining / safeCapacity <= LOW_SEAT_RATIO)
        ? 'warning'
        : 'success';
  const leftText =
    safeRemaining <= 0
      ? waitlistOpen ? 'Full · waitlist open' : 'Full'
      : `${safeRemaining} ${safeRemaining === 1 ? 'spot' : 'spots'} left`;

  return (
    <div className="ui-flex ui-flex-col ui-gap-2" data-slot="capacity-meter" data-tone={tone}>
      <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 text-sm text-text-muted">
        <span>Registered</span>
        <strong className="font-mono tabular-nums text-text-strong">
          {registered}/{safeCapacity}
        </strong>
      </div>
      <progress
        className="capacity-meter-bar"
        aria-label={`${registered} of ${safeCapacity} spots taken, ${safeRemaining} left`}
        max={safeCapacity || 1}
        value={registered}
      />
      <span className="capacity-meter-left text-sm font-semibold">{leftText}</span>
    </div>
  );
}
