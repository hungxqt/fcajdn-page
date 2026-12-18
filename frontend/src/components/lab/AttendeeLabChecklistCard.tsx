import { useCallback, useEffect, useId, useState } from 'react';
import { CheckCircle2, Clock, ExternalLink } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Badge, Card } from '../ui/Card';
import { Checkbox } from '../ui/Checkbox';
import { SafeMarkdown } from '../ui/SafeMarkdown';
import { StatusPill } from '../ui/StatusPill';
import { getEventLabChecklist, toggleEventLabChecklistProgress } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { EventLabChecklistItemView, EventLabChecklistView, EventStatus } from '../../types/api';
import { getLabChecklistCategoryMeta } from '../checklists/labCategories';

function recomputeChecklistSummary(
  view: EventLabChecklistView,
  nextItems: EventLabChecklistItemView[],
): EventLabChecklistView {
  let completedTotal = 0;
  let completedRequired = 0;
  for (const item of nextItems) {
    if (item.completed) {
      completedTotal += 1;
      if (item.is_required) {
        completedRequired += 1;
      }
    }
  }
  const myReady =
    view.total_items === 0
      ? true
      : view.required_items > 0
        ? completedRequired >= view.required_items
        : completedTotal >= view.total_items;

  return {
    ...view,
    items: nextItems,
    my_completed_items: completedTotal,
    my_completed_required_items: completedRequired,
    my_ready: myReady,
  };
}

function isSafeHttpsUrl(raw: string | null | undefined): raw is string {
  return Boolean(raw && /^https:\/\//i.test(raw));
}

export interface AttendeeLabChecklistCardProps {
  eventId: string;
  eventStatus: EventStatus;
  scrollOnHash?: boolean;
}

/**
 * Interactive attendee/speaker pre-event lab preparation checklist rendered inside
 * `/me/events/:eventId#lab-checklist`. Hidden cleanly when an event has zero active items.
 */
export function AttendeeLabChecklistCard({
  eventId,
  eventStatus,
  scrollOnHash = false,
}: AttendeeLabChecklistCardProps) {
  const [checklist, setChecklist] = useState<EventLabChecklistView | null>(null);
  const [pendingIds, setPendingIds] = useState<ReadonlySet<string>>(() => new Set());
  const [toggleError, setToggleError] = useState<string | null>(null);
  const [announcement, setAnnouncement] = useState('');
  const baseId = useId();
  const progressId = `${baseId}-progress`;
  const titleId = 'lab-checklist-title';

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

  useEffect(() => {
    if (scrollOnHash && checklist && checklist.total_items > 0) {
      document.getElementById('lab-checklist')?.scrollIntoView?.({ block: 'start' });
    }
  }, [scrollOnHash, checklist]);

  if (!checklist || checklist.total_items === 0) {
    return null;
  }

  const requiredItems = checklist.required_items;
  const completedRequired = checklist.my_completed_required_items ?? 0;
  const completedTotal = checklist.my_completed_items ?? 0;
  const optionalTotal = checklist.total_items - requiredItems;
  const optionalDone = completedTotal - completedRequired;

  const progressMax = requiredItems > 0 ? requiredItems : checklist.total_items;
  const progressValue = requiredItems > 0 ? completedRequired : completedTotal;
  const isReady = checklist.my_ready === true;

  const remainingMinutes = checklist.items.reduce((sum, item) => {
    if (item.completed) return sum;
    return sum + (item.estimated_minutes ?? 0);
  }, 0);

  const handleToggle = async (item: EventLabChecklistItemView, nextCompleted: boolean) => {
    if (!checklist.can_track_progress || pendingIds.has(item.id)) return;
    const previous = checklist;
    setToggleError(null);
    setPendingIds((prev) => new Set(prev).add(item.id));

    const optimisticItems = previous.items.map((entry) =>
      entry.id === item.id
        ? {
            ...entry,
            completed: nextCompleted,
            completed_at: nextCompleted ? new Date().toISOString() : null,
          }
        : entry,
    );
    const optimisticView = recomputeChecklistSummary(previous, optimisticItems);
    setChecklist(optimisticView);

    try {
      const updated = await toggleEventLabChecklistProgress(eventId, item.id, nextCompleted);
      setChecklist(updated);
      if (updated.my_ready && !previous.my_ready) {
        setAnnouncement('All required workshop setup steps are complete.');
      } else if (nextCompleted) {
        setAnnouncement(`Completed ${item.title}.`);
      } else {
        setAnnouncement(`Marked ${item.title} incomplete.`);
      }
    } catch (err) {
      setChecklist(previous);
      setToggleError(getFriendlyErrorMessage(err));
    } finally {
      setPendingIds((prev) => {
        const next = new Set(prev);
        next.delete(item.id);
        return next;
      });
    }
  };

  return (
    <section
      id="lab-checklist"
      aria-labelledby={titleId}
      className="ui-flex ui-flex-col ui-gap-3 scroll-mt-24"
      data-slot="lab-checklist-section"
    >
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <h2 id={titleId} className="ui-m-0 text-lg font-semibold tracking-heading text-text-strong">
          Pre-event lab checklist
        </h2>
        {isReady ? (
          <StatusPill tone="success">
            <CheckCircle2 size={14} className="mr-1 inline" aria-hidden="true" />
            All required setup complete!
          </StatusPill>
        ) : requiredItems > 0 ? (
          <Badge tone="neutral">
            {completedRequired} of {requiredItems} required complete
          </Badge>
        ) : (
          <Badge tone="neutral">
            {completedTotal} of {checklist.total_items} optional complete
          </Badge>
        )}
      </div>

      <Card compact className="ui-flex ui-flex-col ui-gap-4">
        <div className="ui-flex ui-flex-col ui-gap-2">
          <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2">
            <label htmlFor={progressId} className="ui-text-sm font-medium text-text-strong">
              {requiredItems > 0
                ? `${completedRequired} of ${requiredItems} required steps done${
                    optionalTotal > 0 ? ` (${optionalDone} of ${optionalTotal} optional)` : ''
                  }`
                : `${completedTotal} of ${checklist.total_items} optional steps done`}
            </label>
            {checklist.total_estimated_minutes > 0 ? (
              <span className="inline-flex ui-items-center ui-gap-1 ui-text-xs text-text-muted">
                <Clock size={14} aria-hidden="true" />
                {remainingMinutes > 0
                  ? `~${remainingMinutes} min remaining`
                  : 'Estimated setup time complete'}
              </span>
            ) : null}
          </div>
          <progress
            id={progressId}
            className="lab-progress-bar"
            value={progressValue}
            max={progressMax}
            data-complete={isReady ? 'true' : undefined}
          />
          <p className="sr-only" aria-live="polite" role="status">
            {announcement}
          </p>
        </div>

        {!checklist.can_track_progress ? (
          <Alert tone="info">
            {eventStatus === 'cancelled'
              ? 'This event was cancelled. Lab checklist progress is read-only.'
              : 'This event has concluded. Lab checklist progress is read-only.'}
          </Alert>
        ) : null}

        {toggleError ? <Alert tone="destructive">{toggleError}</Alert> : null}

        <div className="ui-flex ui-flex-col ui-gap-3">
          {checklist.items.map((item) => {
            const checkId = `${baseId}-item-${item.id}`;
            const busy = pendingIds.has(item.id);
            const checked = Boolean(item.completed);
            const catMeta = getLabChecklistCategoryMeta(item.category);
            const CatIcon = catMeta.Icon;

            return (
              <div
                key={item.id}
                className="rounded-md border border-solid border-border-hairline bg-surface-base p-3"
                data-completed={checked ? 'true' : 'false'}
              >
                <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
                  <label
                    htmlFor={checkId}
                    className="lab-checklist-toggle-label flex-1 min-w-0"
                    data-disabled={!checklist.can_track_progress ? 'true' : undefined}
                  >
                    <Checkbox
                      id={checkId}
                      checked={checked}
                      disabled={!checklist.can_track_progress || busy}
                      onCheckedChange={(next) => void handleToggle(item, next === true)}
                    />
                    <span className="ui-flex ui-flex-col ui-gap-1 pt-0.5 min-w-0">
                      <span
                        className={
                          checked
                            ? 'ui-text-sm font-medium text-text-muted line-through'
                            : 'ui-text-sm font-medium text-text-strong'
                        }
                      >
                        {item.title}
                      </span>
                      <span className="ui-flex ui-flex-wrap ui-items-center ui-gap-1.5">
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
                      </span>
                    </span>
                  </label>

                  {isSafeHttpsUrl(item.resource_url) ? (
                    <a
                      href={item.resource_url}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex min-h-ext-48 ui-items-center ui-gap-1 rounded-sm px-2.5 py-1.5 ui-text-xs font-medium text-text-strong underline hover:bg-surface-muted focus-visible:shadow-focus"
                    >
                      <span>{item.resource_label?.trim() || 'Open guide'}</span>
                      <ExternalLink size={12} aria-hidden="true" />
                    </a>
                  ) : null}
                </div>

                {item.description ? (
                  <div className="mt-2 pl-9 ui-text-xs text-text-muted">
                    <SafeMarkdown content={item.description} />
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      </Card>
    </section>
  );
}
