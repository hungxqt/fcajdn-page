interface CapacityMeterProps {
  capacity: number;
  seatsRemaining: number;
}

export function CapacityMeter({ capacity, seatsRemaining }: CapacityMeterProps) {
  const safeCapacity = Math.max(0, capacity);
  const safeRemaining = Math.max(0, Math.min(seatsRemaining, safeCapacity));
  const occupied = safeCapacity > 0 ? safeCapacity - safeRemaining : 0;

  return (
    <div className="ui-flex ui-flex-col ui-gap-2" data-slot="capacity-meter">
      <div className="ui-flex ui-items-center ui-justify-between ui-gap-4 text-sm text-text-muted">
        <span>Capacity</span>
        <strong className="font-mono tabular-nums text-text-strong">
          {safeRemaining}/{safeCapacity} spots remaining
        </strong>
      </div>
      <progress
        className="h-1 w-full overflow-hidden rounded-lg accent-action-primary"
        aria-label={`${safeRemaining} of ${safeCapacity} spots remaining`}
        max={safeCapacity || 1}
        value={occupied}
      />
    </div>
  );
}
