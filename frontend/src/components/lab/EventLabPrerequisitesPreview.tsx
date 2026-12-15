import { useCallback, useEffect, useId, useState } from 'react';
import { ChevronDown, ChevronUp, Clock, ExternalLink, ListChecks } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import { getEventLabChecklist } from '../../lib/api';
import type { EventLabChecklistView } from '../../types/api';
import { getLabChecklistCategoryMeta } from '../checklists/labCategories';

function isSafeHttpsUrl(raw: string | null | undefined): raw is string {
  return Boolean(raw && /^https:\/\//i.test(raw));
}

/**
 * Lightweight read-only preview on the public Event Detail page (`/events/:eventId`)
 * so prospective applicants can review workshop prerequisites before registering.
 */
export function EventLabPrerequisitesPreview({ eventId }: { eventId: string }) {
  const [checklist, setChecklist] = useState<EventLabChecklistView | null>(null);
  const [expanded, setExpanded] = useState(true);
  const panelId = useId();
  const headingId = useId();

  const loadChecklist = useCallback(
    (signal?: AbortSignal, silent = false) => {
      if (!eventId) return;
      getEventLabChecklist(eventId, signal)
        .then((res) => {
          if (signal?.aborted) return;
          if (!res || !Array.isArray(res.items) || res.total_items <= 0) {
            setChecklist(null);
            return;
          }
          setChecklist(res);
        })
        .catch(() => {
          if (!signal?.aborted && !silent) {
            setChecklist(null);
          }
        });
    },
    [eventId],
  );

  useEffect(() => {
    if (!eventId) return undefined;
    const controller = new AbortController();
    loadChecklist(controller.signal, false);
    return () => controller.abort();
  }, [eventId, loadChecklist]);

  useEventStream({
    module: 'realtime.event_resources',
    topics: [`event:${eventId}:lab`],
    enabled: Boolean(eventId),
    onEvent: () => loadChecklist(undefined, true),
    onResync: () => loadChecklist(undefined, true),
  });

  if (!checklist || checklist.total_items === 0) {
    return null;
  }

  return (
    <section aria-labelledby={headingId} className="ui-flex ui-flex-col ui-gap-3">
      <Card compact className="ui-flex ui-flex-col ui-gap-3">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <h2
              id={headingId}
              className="ui-m-0 inline-flex ui-items-center ui-gap-2 text-base font-semibold tracking-heading text-text-strong"
            >
              <ListChecks size={18} aria-hidden="true" />
              Workshop prerequisites
            </h2>
            <Badge tone="neutral">
              {checklist.required_items > 0
                ? `${checklist.required_items} required of ${checklist.total_items}`
                : `${checklist.total_items} optional`}
            </Badge>
            {checklist.total_estimated_minutes > 0 ? (
              <span className="inline-flex ui-items-center ui-gap-1 ui-text-xs text-text-muted">
                <Clock size={14} aria-hidden="true" />
                ~{checklist.total_estimated_minutes} min total
              </span>
            ) : null}
          </div>
          <Button
            type="button"
            variant="outline"
            size="sm"
            aria-expanded={expanded}
            aria-controls={panelId}
            onClick={() => setExpanded((prev) => !prev)}
          >
            {expanded ? (
              <>
                Hide steps <ChevronUp size={14} aria-hidden="true" />
              </>
            ) : (
              <>
                Show steps <ChevronDown size={14} aria-hidden="true" />
              </>
            )}
          </Button>
        </div>

        {expanded ? (
          <div id={panelId} className="ui-flex ui-flex-col ui-gap-2">
            <p className="ui-m-0 ui-text-xs text-text-muted">
              Review these tools and setup steps before applying. Once your participation is
              confirmed, you can check off your progress from My events.
            </p>
            <ul className="ui-m-0 grid list-none gap-2 p-0">
              {checklist.items.map((item) => {
                const catMeta = getLabChecklistCategoryMeta(item.category);
                const CatIcon = catMeta.Icon;
                return (
                  <li
                    key={item.id}
                    className="rounded-sm border border-solid border-border-hairline bg-surface-muted/40 p-3"
                  >
                    <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
                      <div className="ui-flex ui-flex-col ui-gap-1 min-w-0 flex-1">
                        <span className="ui-text-sm font-medium text-text-strong">
                          {item.title}
                        </span>
                        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-1.5">
                          <Badge tone="neutral">
                            <CatIcon size={12} aria-hidden="true" />
                            <span>{catMeta.label}</span>
                          </Badge>
                          {item.is_required ? (
                            <Badge tone="ink">Required</Badge>
                          ) : (
                            <Badge tone="outline">Optional</Badge>
                          )}
                          {item.estimated_minutes ? (
                            <span className="ui-text-xs text-text-muted">
                              ~{item.estimated_minutes} min
                            </span>
                          ) : null}
                        </div>
                      </div>
                      {isSafeHttpsUrl(item.resource_url) ? (
                        <a
                          href={item.resource_url}
                          target="_blank"
                          rel="noopener noreferrer"
                          className="inline-flex ui-items-center ui-gap-1 ui-text-xs font-medium text-text-strong underline"
                        >
                          <span>{item.resource_label?.trim() || 'Open guide'}</span>
                          <ExternalLink size={12} aria-hidden="true" />
                        </a>
                      ) : null}
                    </div>
                    {item.description ? (
                      <div className="mt-1.5 ui-text-xs text-text-muted">
                        <SafeMarkdown content={item.description} />
                      </div>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          </div>
        ) : null}
      </Card>
    </section>
  );
}
