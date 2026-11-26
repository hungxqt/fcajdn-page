interface CapacityMeterProps {
  capacity: number;
  seatsRemaining: number;
}

/**
 * Public seat state (CAP-01): the public event page never shows how many seats are taken or left.
 * Only a full event is announced, so guests know they cannot register; otherwise nothing renders.
 */
export function CapacityMeter({ capacity, seatsRemaining }: CapacityMeterProps) {
  if (Math.min(seatsRemaining, Math.max(0, capacity)) > 0) return null;
  return (
    <div className="ui-flex ui-flex-col ui-gap-2" data-slot="capacity-meter" data-tone="error">
      <span className="capacity-meter-left text-sm font-semibold">Full</span>
    </div>
  );
}
