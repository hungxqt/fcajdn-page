import { useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { Download } from 'lucide-react';
import { ApiError, downloadApiFile } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { reconfirmationStatusLabel, registrationStatusLabel } from '../../lib/format';
import type { AttendeeFilters } from '../../pages/admin/event-detail/useAdminEventDetail';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from '../ui/shadcn/dialog';

export type FilteredRosterExport = {
  eventId: string;
  filters: AttendeeFilters;
  count: number | null;
  refreshAttendees: () => Promise<void>;
};

type ExportSnapshot = Readonly<{
  eventId: string;
  filters: AttendeeFilters;
  count: number;
  scope: string;
}>;

export function FilteredRosterExportDialog({
  eventId,
  filters,
  count,
  refreshAttendees,
  fallbackFocusRef,
}: FilteredRosterExport & { fallbackFocusRef: RefObject<HTMLElement | null> }) {
  const scope = JSON.stringify([eventId, filters]);
  const [snapshot, setSnapshot] = useState<ExportSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{ scope: string; message: string } | null>(null);
  const requestRef = useRef<AbortController | null>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);

  if (error && error.scope !== scope) setError(null);
  if (snapshot && (snapshot.scope !== scope || snapshot.count !== count)) {
    setSnapshot(null);
    setBusy(false);
  }

  useLayoutEffect(() => {
    if (!snapshot) return;
    return () => {
      requestRef.current?.abort();
      requestRef.current = null;
    };
  }, [snapshot]);

  const closeDialog = () => {
    requestRef.current?.abort();
    requestRef.current = null;
    setSnapshot(null);
    setBusy(false);
  };

  const confirmDownload = async () => {
    if (!snapshot || requestRef.current) return;
    const controller = new AbortController();
    requestRef.current = controller;
    setBusy(true);

    try {
      await downloadApiFile(
        `/api/v1/admin/events/${encodeURIComponent(snapshot.eventId)}/registrations.csv`,
        `event-${snapshot.eventId}-registrations.csv`,
        {
          query: { ...snapshot.filters, expected_count: snapshot.count },
          accept: 'text/csv, application/json',
          signal: controller.signal,
        },
      );
      if (!controller.signal.aborted) setSnapshot(null);
    } catch (err) {
      if (controller.signal.aborted) return;
      setError({ scope: snapshot.scope, message: getFriendlyErrorMessage(err) });
      setSnapshot(null);
      if (err instanceof ApiError && err.status === 409 && err.code === 'export_count_changed') {
        void refreshAttendees();
      }
    } finally {
      if (requestRef.current === controller) {
        requestRef.current = null;
        setBusy(false);
      }
    }
  };

  return (
    <Dialog
      open={snapshot !== null}
      onOpenChange={(open) => {
        if (open && count !== null && count > 0 && !busy && !snapshot) {
          setError(null);
          setSnapshot({ eventId, filters, count, scope });
        } else if (!open) {
          closeDialog();
        }
      }}
    >
      <section aria-label="Export roster" className="ui-flex ui-flex-col ui-gap-2">
        <DialogTrigger asChild>
          <Button
            ref={triggerRef}
            className="self-start min-h-control-lg lg:min-h-control-md lg:pointer-coarse:min-h-control-lg"
            variant="outline"
            disabled={count === null || count === 0 || busy}
            aria-haspopup="dialog"
          >
            <Download className="size-ext-16" aria-hidden="true" />
            {count === null ? 'Export filtered CSV' : `Export filtered CSV (${count})`}
          </Button>
        </DialogTrigger>
        {error?.scope === scope ? <Alert tone="destructive">{error.message}</Alert> : null}
      </section>
      <DialogContent
        size="sm"
        showCloseButton={false}
        onCloseAutoFocus={() => {
          if (triggerRef.current?.disabled) fallbackFocusRef.current?.focus();
        }}
      >
        <DialogHeader className="pr-0">
          <DialogTitle>Export filtered registrations</DialogTitle>
          <DialogDescription>
            Download {snapshot?.count} matching {snapshot?.count === 1 ? 'registration' : 'registrations'} across all pages.
          </DialogDescription>
        </DialogHeader>
        {snapshot ? (
          <dl className="ui-m-0 grid ui-gap-2 ui-text-sm wrap-anywhere">
            <div>
              <dt className="font-semibold">Status</dt>
              <dd className="ui-m-0 text-text-muted">{registrationStatusLabel(snapshot.filters.status)}</dd>
            </div>
            <div>
              <dt className="font-semibold">Reconfirmation</dt>
              <dd className="ui-m-0 text-text-muted">
                {snapshot.filters.reconfirmation_status
                  ? reconfirmationStatusLabel(snapshot.filters.reconfirmation_status)
                  : 'All'}
              </dd>
            </div>
            <div>
              <dt className="font-semibold">Application age</dt>
              <dd className="ui-m-0 text-text-muted">
                {snapshot.filters.stale_hours ? `Pending > ${snapshot.filters.stale_hours}h` : 'Any age'}
              </dd>
            </div>
            <div>
              <dt className="font-semibold">Search</dt>
              <dd className="ui-m-0 text-text-muted">{snapshot.filters.q ?? 'No search'}</dd>
            </div>
            <div>
              <dt className="font-semibold">Sort by</dt>
              <dd className="ui-m-0 text-text-muted">
                {snapshot.filters.sort === 'applied_at' ? 'Oldest first' : 'Newest first'}
              </dd>
            </div>
          </dl>
        ) : null}
        <DialogFooter>
          <Button
            className="min-h-control-lg lg:min-h-control-md lg:pointer-coarse:min-h-control-lg"
            variant="outline"
            onClick={closeDialog}
          >
            Cancel
          </Button>
          <Button
            className="min-h-control-lg lg:min-h-control-md lg:pointer-coarse:min-h-control-lg"
            disabled={busy}
            loading={busy}
            onClick={() => void confirmDownload()}
          >
            Download CSV
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
