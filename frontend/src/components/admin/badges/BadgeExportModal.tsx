import { useEffect, useMemo, useState } from 'react';
import { createPortal } from 'react-dom';
import { Printer } from 'lucide-react';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { Badge } from '@/components/ui/Card';
import { LoadingState } from '@/components/ui/Feedback';
import { Modal } from '@/components/ui/Modal';
import { getFriendlyErrorMessage } from '@/lib/errors';
import { listEventBadges } from '@/lib/kioskApi';
import type { BadgeLayout, BadgeRoleKind, BadgeRosterResponse } from '@/types/api';
import { BADGE_LAYOUT_OPTIONS } from './badgeLayouts';
import { BadgeSheetRenderer } from './BadgeSheetRenderer';

const ROLE_FILTER_OPTIONS: Array<{ value: BadgeRoleKind | ''; label: string }> = [
  { value: '', label: 'All roles (deduplicated)' },
  { value: 'speaker', label: 'Speakers' },
  { value: 'co_speaker', label: 'Co-speakers' },
  { value: 'staff', label: 'Event staff' },
  { value: 'volunteer', label: 'Volunteers' },
  { value: 'attendee', label: 'Attendees' },
];

export function BadgeExportModal({
  open,
  eventId,
  eventTitle,
  initialLayout = 'a4_8up',
  onClose,
}: {
  open: boolean;
  eventId: string;
  eventTitle: string;
  initialLayout?: BadgeLayout;
  onClose: () => void;
}) {
  if (!open) return null;
  return (
    <BadgeExportModalBody
      key={`${eventId}:${initialLayout}`}
      eventId={eventId}
      eventTitle={eventTitle}
      initialLayout={initialLayout}
      onClose={onClose}
    />
  );
}

function BadgeExportModalBody({
  eventId,
  eventTitle,
  initialLayout,
  onClose,
}: {
  eventId: string;
  eventTitle: string;
  initialLayout: BadgeLayout;
  onClose: () => void;
}) {
  const [role, setRole] = useState<BadgeRoleKind | ''>('');
  const [checkedInFilter, setCheckedInFilter] = useState<'all' | 'true' | 'false'>('all');
  const [includeSecondary, setIncludeSecondary] = useState(true);
  const [layout, setLayout] = useState<BadgeLayout>(initialLayout);
  const [page, setPage] = useState(1);
  const [loading, setLoading] = useState(Boolean(eventId));
  const [error, setError] = useState<string | null>(null);
  const [roster, setRoster] = useState<BadgeRosterResponse | null>(null);

  useEffect(() => {
    if (!eventId) return;
    const controller = new AbortController();
    void listEventBadges(
      eventId,
      {
        role,
        checked_in:
          checkedInFilter === 'all' ? null : checkedInFilter === 'true',
        include_secondary: includeSecondary,
        layout,
        page,
        page_size: 100,
      },
      controller.signal,
    )
      .then((res) => {
        setRoster(res);
        setError(null);
      })
      .catch((err) => {
        if ((err as Error)?.name === 'AbortError') return;
        setError(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      });
    return () => controller.abort();
  }, [eventId, role, checkedInFilter, includeSecondary, layout, page]);

  const badges = useMemo(() => roster?.data ?? [], [roster]);

  return (
    <>
      <Modal
        open
        title={`Print Name Badges · ${eventTitle}`}
        size="xl"
        onClose={onClose}
        footer={
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3 w-full">
            <div className="ui-flex ui-items-center ui-gap-2">
              {roster && roster.meta.total_pages > 1 ? (
                <>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={page <= 1 || loading}
                    onClick={() => {
                      setLoading(true);
                      setError(null);
                      setPage((p) => Math.max(1, p - 1));
                    }}
                  >
                    Previous sheet batch
                  </Button>
                  <span className="text-sm text-text-muted tabular-nums">
                    Batch {roster.meta.page} / {roster.meta.total_pages} ({roster.meta.total_items}{' '}
                    people)
                  </span>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={page >= roster.meta.total_pages || loading}
                    onClick={() => {
                      setLoading(true);
                      setError(null);
                      setPage((p) => p + 1);
                    }}
                  >
                    Next sheet batch
                  </Button>
                </>
              ) : (
                <span className="text-sm text-text-muted tabular-nums">
                  {roster ? `${roster.meta.total_items} deduplicated badges ready` : ''}
                </span>
              )}
            </div>
            <div className="ui-flex ui-gap-2">
              <Button type="button" variant="outline" onClick={onClose}>
                Close
              </Button>
              <Button
                type="button"
                variant="primary"
                disabled={loading || badges.length === 0}
                onClick={() => window.print()}
              >
                <Printer className="size-4" aria-hidden="true" />
                Print badges
              </Button>
            </div>
          </div>
        }
      >
        <div className="ui-flex ui-flex-col ui-gap-4">
          <div className="grid gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-3 sm:grid-cols-2 lg:grid-cols-4">
            <label className="ui-flex ui-flex-col ui-gap-1 text-sm">
              <span className="font-medium text-text-strong">Role filter</span>
              <select
                value={role}
                onChange={(e) => {
                  setLoading(true);
                  setError(null);
                  setPage(1);
                  setRole(e.target.value as BadgeRoleKind | '');
                }}
                className="h-10 rounded-md border border-solid border-border-default bg-surface-base px-2 text-text-strong"
              >
                {ROLE_FILTER_OPTIONS.map((opt) => (
                  <option key={opt.value || 'all'} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>

            <label className="ui-flex ui-flex-col ui-gap-1 text-sm">
              <span className="font-medium text-text-strong">Check-in status</span>
              <select
                value={checkedInFilter}
                onChange={(e) => {
                  setLoading(true);
                  setError(null);
                  setPage(1);
                  setCheckedInFilter(e.target.value as 'all' | 'true' | 'false');
                }}
                className="h-10 rounded-md border border-solid border-border-default bg-surface-base px-2 text-text-strong"
              >
                <option value="all">All confirmed guests & staff</option>
                <option value="true">Checked in only</option>
                <option value="false">Not yet checked in</option>
              </select>
            </label>

            <label className="ui-flex ui-flex-col ui-gap-1 text-sm">
              <span className="font-medium text-text-strong">Print sheet / label</span>
              <select
                value={layout}
                onChange={(e) => {
                  setLoading(true);
                  setError(null);
                  setLayout(e.target.value as BadgeLayout);
                }}
                className="h-10 rounded-md border border-solid border-border-default bg-surface-base px-2 text-text-strong"
              >
                {BADGE_LAYOUT_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>

            <label className="ui-flex ui-items-center ui-gap-2 pt-5 text-sm text-text-default">
              <input
                type="checkbox"
                checked={includeSecondary}
                onChange={(e) => {
                  setLoading(true);
                  setError(null);
                  setIncludeSecondary(e.target.checked);
                }}
              />
              <span>Show secondary role pill for dual-role people</span>
            </label>
          </div>

          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-xs text-text-muted">
            <Badge tone="neutral">Precedence: Speaker &gt; Co-Speaker &gt; Staff &gt; Attendee</Badge>
            <span>Each person receives one primary badge without duplicates.</span>
          </div>

          {error ? <Alert tone="destructive">{error}</Alert> : null}
          {loading ? <LoadingState label="Loading badge roster…" /> : null}

          {!loading && !error && badges.length === 0 ? (
            <Alert tone="info">No badges match the current role or check-in filters.</Alert>
          ) : null}

          {!loading && badges.length > 0 ? (
            <div className="max-h-[52vh] overflow-auto rounded-md border border-solid border-border-hairline bg-surface-muted p-4">
              <BadgeSheetRenderer
                badges={badges}
                eventTitle={roster?.event_title || eventTitle}
                layout={layout}
                showSecondaryRole={includeSecondary}
              />
            </div>
          ) : null}
        </div>
      </Modal>

      {badges.length > 0 && typeof document !== 'undefined'
        ? createPortal(
            <BadgeSheetRenderer
              badges={badges}
              eventTitle={roster?.event_title || eventTitle}
              layout={layout}
              showSecondaryRole={includeSecondary}
              portalMode
            />,
            document.body,
          )
        : null}
    </>
  );
}
