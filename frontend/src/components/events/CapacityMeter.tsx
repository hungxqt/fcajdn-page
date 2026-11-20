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
        <span>Sức chứa</span>
        <strong className="font-mono tabular-nums text-text-strong">
          Còn {safeRemaining}/{safeCapacity} chỗ
        </strong>
      </div>
      <progress
        className="h-1 w-full overflow-hidden rounded-lg accent-action-primary"
        aria-label={`Còn ${safeRemaining} trên ${safeCapacity} chỗ`}
        max={safeCapacity || 1}
        value={occupied}
      />
    </div>
  );
}
