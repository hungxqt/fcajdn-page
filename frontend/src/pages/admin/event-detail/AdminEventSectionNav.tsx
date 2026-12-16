import { Badge } from "../../../components/ui/Card";
import type { EventSectionGroup } from "./eventSectionGroups";
import type { AdminEventTab } from "./useAdminEventDetail";

import type { EventStatus } from "../../../types/api";

const phaseGroups = {
  draft: "program",
  published: "live",
  completed: "post-event",
  cancelled: "post-event",
} satisfies Record<EventStatus, EventSectionGroup["id"]>;

const groupLabels = {
  people: "People",
  program: "Before the event",
  live: "During the event",
  "post-event": "After the event",
} satisfies Record<EventSectionGroup["id"], string>;

export function AdminEventSectionNav({
  sectionId,
  groups,
  eventStatus,
  activeTab,
  onSelectTab,
}: {
  sectionId: string;
  groups: EventSectionGroup[];
  eventStatus: EventStatus;
  activeTab: AdminEventTab;
  onSelectTab: (tab: AdminEventTab) => void;
}) {
  const phase = phaseGroups[eventStatus];
  const orderedGroups = [...groups].sort((a, b) => Number(b.id === phase) - Number(a.id === phase));
  const flatTabs = orderedGroups.flatMap((group) => group.items);

  return (
    <div
      role="tablist"
      aria-label="Event management sections"
      data-slot="event-section-nav"
      className="min-w-0 divide-y divide-border-hairline rounded-md border border-solid border-border-hairline bg-surface-base"
      onKeyDown={(e) => {
        if (flatTabs.length === 0) return;
        const rawCurrent = flatTabs.findIndex((item) => item.key === activeTab);
        const current = rawCurrent === -1 ? 0 : rawCurrent;
        const rtl =
          typeof window !== "undefined" &&
          window.getComputedStyle(e.currentTarget).direction === "rtl";
        let next: number;
        switch (e.key) {
          case "ArrowLeft":
            next = rtl
              ? (current + 1) % flatTabs.length
              : (current + flatTabs.length - 1) % flatTabs.length;
            break;
          case "ArrowRight":
            next = rtl
              ? (current + flatTabs.length - 1) % flatTabs.length
              : (current + 1) % flatTabs.length;
            break;
          case "Home":
            next = 0;
            break;
          case "End":
            next = flatTabs.length - 1;
            break;
          default:
            return;
        }
        e.preventDefault();
        onSelectTab(flatTabs[next].key);
        const target =
          e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]')[
            next
          ];
        target?.focus();
        target?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
      }}
    >
      {orderedGroups.map((group) => (
        <div
          key={group.id}
          role="presentation"
          className="grid gap-2 px-3 py-2 sm:grid-cols-[7.75rem_minmax(0,1fr)] sm:items-center sm:gap-3"
        >
          <span
            role="presentation"
            className="text-[11px] font-semibold uppercase tracking-wider text-text-muted"
          >
            {groupLabels[group.id]}
          </span>
          <div
            role="presentation"
            className="ui-flex ui-flex-wrap ui-items-center gap-1.5"
          >
            {group.items.map((item) => {
              const selected = activeTab === item.key;
              const Icon = item.icon;
              return (
                <button
                  key={item.key}
                  type="button"
                  id={`${sectionId}-tab-${item.key}`}
                  data-slot="event-section-tab"
                  role="tab"
                  aria-selected={selected}
                  aria-controls={`${sectionId}-panel-${item.key}`}
                  tabIndex={selected ? 0 : -1}
                  onClick={(e) => {
                    onSelectTab(item.key);
                    e.currentTarget.scrollIntoView?.({
                      block: "nearest",
                      inline: "nearest",
                    });
                  }}
                  className='relative ui-inline-flex min-h-10 box-border appearance-none cursor-pointer ui-items-center gap-1.5 min-w-0 max-w-full rounded-md border border-solid border-transparent bg-transparent px-2.5 py-1.5 font-sans text-sm font-medium leading-label text-text-muted outline-hidden transition-colors duration-instant hover:bg-surface-muted hover:text-text-strong focus-visible:shadow-focus motion-reduce:transition-none sm:min-h-9 after:pointer-events-none after:content-[""] after:absolute after:inset-x-2 after:bottom-0 after:border-b-2 after:border-transparent aria-selected:border-action-primary aria-selected:bg-action-primary aria-selected:text-text-inverse aria-selected:hover:bg-action-primary-hover aria-selected:after:border-current'
                >
                  <Icon
                    size={14}
                    aria-hidden="true"
                    className="shrink-0"
                  />
                  <span className="wrap-anywhere text-left">{item.key === "notifications" ? "Email log" : item.label}</span>
                  {item.overdueCount ? (
                    <Badge
                      tone="destructive"
                      aria-label={`${item.overdueCount} overdue prep tasks`}
                    >
                      {item.overdueCount}
                    </Badge>
                  ) : null}
                </button>
              );
            })}
          </div>
        </div>
      ))}
    </div>
  );
}
