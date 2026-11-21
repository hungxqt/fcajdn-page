import { useEffect, useRef, useState } from 'react';
import { ChevronRight } from 'lucide-react';
import type { LocationType } from '@/types/api';
import { Button } from '@/components/ui/Button';

export type QuickFilter = LocationType | 'available';

const options: Array<{ value: QuickFilter; label: string }> = [
  { value: 'in_person', label: 'In person' },
  { value: 'online', label: 'Online' },
  { value: 'hybrid', label: 'Hybrid' },
  { value: 'available', label: 'Spots available' },
];

export function QuickFilterBar({
  active,
  onToggle,
}: {
  active: QuickFilter[];
  onToggle: (filter: QuickFilter) => void;
}) {
  const scrollerRef = useRef<HTMLDivElement>(null);
  const [canScroll, setCanScroll] = useState(false);

  useEffect(() => {
    const scroller = scrollerRef.current;
    if (!scroller) return;
    const update = () => setCanScroll(scroller.scrollLeft + scroller.clientWidth < scroller.scrollWidth - 1);
    update();
    scroller.addEventListener('scroll', update, { passive: true });
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(update);
    observer?.observe(scroller);
    return () => {
      scroller.removeEventListener('scroll', update);
      observer?.disconnect();
    };
  }, []);

  const scrollNext = () => scrollerRef.current?.scrollBy({ left: scrollerRef.current.clientWidth / 2, behavior: 'smooth' });

  return (
    <div className="ui-flex ui-gap-2 min-w-0 items-stretch" aria-label="Quick filters" data-slot="quick-filter-bar">
      <div
        ref={scrollerRef}
        data-slot="quick-filter-scroller"
        className="ui-flex ui-flex-1 ui-gap-2 min-w-0 overflow-x-auto border-0 border-r border-solid border-border-hairline pr-2"
      >
        {options.map((option) => {
          const selected = active.includes(option.value);
          return (
            <Button
              key={option.value}
              type="button"
              variant={selected ? 'primary' : 'outline'}
              aria-pressed={selected}
              onClick={() => onToggle(option.value)}
              className="min-h-ext-48 shrink-0"
            >
              {option.label}
            </Button>
          );
        })}
      </div>
      <Button
        type="button"
        variant="outline"
        size="sm"
        aria-label="View more filters"
        disabled={!canScroll}
        onClick={scrollNext}
        className="h-ext-48 w-ext-48 shrink-0"
      >
        <ChevronRight className="size-ext-16" aria-hidden="true" />
      </Button>
    </div>
  );
}
