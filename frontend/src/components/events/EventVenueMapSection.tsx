import { useCallback, useEffect, useId, useState } from 'react';
import { Map } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Card } from '../ui/Card';
import { Badge } from '../ui/Card';
import { getEventVenueMap } from '../../lib/api';
import type { EventVenueMapView, VenueMapZone } from '../../types/api';

const KIND_LABELS: Record<VenueMapZone['kind'], string> = {
  stage: 'Main stage',
  seating: 'Seating area',
  check_in: 'Check-in desk',
  booth: 'Booth / sponsor',
  restroom: 'Restroom',
  exit: 'Emergency / exit',
  other: 'Zone',
};

export function EventVenueMapSection({ eventId }: { eventId: string }) {
  const [venueMap, setVenueMap] = useState<EventVenueMapView | null>(null);
  const [selectedZoneId, setSelectedZoneId] = useState<string | null>(null);
  const titleId = useId();
  const tableCaptionId = useId();

  const loadVenueMap = useCallback(
    (signal?: AbortSignal, silent = false) => {
      getEventVenueMap(eventId, signal)
        .then((res) => {
          if (signal?.aborted) return;
          if (res && Array.isArray(res.zones) && res.zones.length > 0) {
            setVenueMap(res);
            setSelectedZoneId((prev) =>
              prev && res.zones.some((z) => z.id === prev)
                ? prev
                : (res.zones[0]?.id ?? null),
            );
          } else {
            setVenueMap(null);
          }
        })
        .catch(() => {
          if (!signal?.aborted && !silent) setVenueMap(null);
        });
    },
    [eventId],
  );

  useEffect(() => {
    const controller = new AbortController();
    loadVenueMap(controller.signal, false);
    return () => controller.abort();
  }, [loadVenueMap]);

  useEventStream({
    module: 'realtime.event_details',
    topics: [`event:${eventId}:detail`],
    onEvent: () => loadVenueMap(undefined, true),
    onResync: () => loadVenueMap(undefined, true),
  });

  if (!venueMap) return null;

  const selectedZone = venueMap.zones.find((z) => z.id === selectedZoneId) ?? null;

  return (
    <section aria-labelledby={titleId} data-slot="event-venue-map">
      <h2 id={titleId} className="ui-mb-4 flex items-center gap-2 text-lg font-semibold tracking-heading text-text-strong">
        <Map className="size-5" aria-hidden="true" />
        Venue layout: {venueMap.title}
      </h2>

      <Card className="ui-flex ui-flex-col ui-gap-4">
        <svg
          viewBox={`0 0 ${venueMap.width} ${venueMap.height}`}
          className="venue-map-svg"
          role="img"
          aria-labelledby={titleId}
        >
          <title>{venueMap.title}</title>
          {venueMap.zones.map((zone) => {
            const isSelected = zone.id === selectedZoneId;
            return (
              <g
                key={zone.id}
                role="button"
                tabIndex={0}
                aria-pressed={isSelected}
                aria-label={`${zone.label} (${KIND_LABELS[zone.kind]})`}
                className="venue-map-zone"
                data-color={zone.color_token}
                data-selected={isSelected ? 'true' : 'false'}
                onClick={() => setSelectedZoneId(zone.id)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    setSelectedZoneId(zone.id);
                  }
                }}
              >
                <rect
                  x={zone.x}
                  y={zone.y}
                  width={zone.width}
                  height={zone.height}
                  rx={8}
                  strokeWidth={isSelected ? 3 : 1.5}
                  className="venue-map-zone-rect"
                />
                <text x={zone.x + 12} y={zone.y + 24} className="venue-map-zone-label">
                  {zone.label}
                </text>
                <text x={zone.x + 12} y={zone.y + 42} className="venue-map-zone-meta">
                  {KIND_LABELS[zone.kind]}
                  {zone.capacity ? ` · cap ${zone.capacity}` : ''}
                </text>
              </g>
            );
          })}
        </svg>

        {selectedZone ? (
          <ui-card variant="highlight" role="region" aria-live="polite">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
              <strong className="text-text-strong">{selectedZone.label}</strong>
              <div className="ui-flex ui-items-center ui-gap-2">
                <Badge tone="outline">{KIND_LABELS[selectedZone.kind]}</Badge>
                {selectedZone.capacity ? (
                  <Badge tone="neutral">Capacity: {selectedZone.capacity}</Badge>
                ) : null}
              </div>
            </div>
            {selectedZone.description ? (
              <p className="ui-m-0 mt-2 text-sm text-text-muted">{selectedZone.description}</p>
            ) : null}
          </ui-card>
        ) : null}

        <div tabIndex={0} role="region" aria-labelledby={tableCaptionId} className="wave5-table-wrapper">
          <table className="wave5-table wave5-table-stacked">
            <caption id={tableCaptionId} className="sr-only">
              Venue zones for {venueMap.title}
            </caption>
            <thead>
              <tr>
                <th scope="col">Zone</th>
                <th scope="col">Type</th>
                <th scope="col">Capacity</th>
                <th scope="col">Notes</th>
              </tr>
            </thead>
            <tbody>
              {venueMap.zones.map((zone) => (
                <tr key={zone.id}>
                  <th scope="row">
                    <button
                      type="button"
                      className="border-0 bg-transparent p-0 text-left font-semibold text-text-strong underline underline-offset-2 cursor-pointer"
                      onClick={() => setSelectedZoneId(zone.id)}
                    >
                      {zone.label}
                    </button>
                  </th>
                  <td data-label="Type">{KIND_LABELS[zone.kind]}</td>
                  <td data-label="Capacity" className="tabular-nums">
                    {zone.capacity ?? '—'}
                  </td>
                  <td data-label="Notes">{zone.description || '—'}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Card>
    </section>
  );
}
