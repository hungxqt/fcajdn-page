import { useEffect, useState } from 'react';
import { CheckCircle2, Search, UserCheck } from 'lucide-react';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { Badge } from '@/components/ui/Card';
import { LoadingState } from '@/components/ui/Feedback';
import { Modal } from '@/components/ui/Modal';
import { getFriendlyErrorMessage } from '@/lib/errors';
import { formatEventDateTime } from '@/lib/format';
import { lookupKioskGuests } from '@/lib/kioskApi';
import {
  searchOfflinePackGuests,
  type OfflineMaskedGuestMatch,
} from '@/lib/offlineCheckInStore';
import { participationRoleLabel } from '@/lib/tickets';
import type { KioskLookupItemView } from '@/types/api';

interface UnifiedLookupRow {
  key: string;
  participationId: string | null;
  name: string;
  maskedEmail: string;
  affiliation: string | null;
  ticketLast4: string | null;
  role: 'attendee' | 'speaker' | 'co_speaker';
  checkedInAt: string | null;
}

function mapOnlineRow(row: KioskLookupItemView): UnifiedLookupRow {
  return {
    key: row.participation_id,
    participationId: row.participation_id,
    name: row.name,
    maskedEmail: row.masked_email,
    affiliation: row.affiliation,
    ticketLast4: row.ticket_last4,
    role: row.type,
    checkedInAt: row.checked_in_at,
  };
}

function mapOfflineRow(row: OfflineMaskedGuestMatch): UnifiedLookupRow {
  return {
    key: row.ticket_code_hash,
    participationId: null,
    name: row.participant_name,
    maskedEmail: row.masked_email,
    affiliation: row.affiliation,
    ticketLast4: null,
    role: row.participation_type,
    checkedInAt: row.checked_in_at,
  };
}

export function KioskManualLookupModal({
  open,
  eventId,
  isOffline,
  submitting,
  onClose,
  onAdmitParticipation,
}: {
  open: boolean;
  eventId: string;
  isOffline: boolean;
  submitting: boolean;
  onClose: () => void;
  onAdmitParticipation: (participationId: string) => Promise<void>;
}) {
  if (!open) return null;
  return (
    <KioskManualLookupModalBody
      key={eventId}
      eventId={eventId}
      isOffline={isOffline}
      submitting={submitting}
      onClose={onClose}
      onAdmitParticipation={onAdmitParticipation}
    />
  );
}

function KioskManualLookupModalBody({
  eventId,
  isOffline,
  submitting,
  onClose,
  onAdmitParticipation,
}: {
  eventId: string;
  isOffline: boolean;
  submitting: boolean;
  onClose: () => void;
  onAdmitParticipation: (participationId: string) => Promise<void>;
}) {
  const [query, setQuery] = useState('');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [rows, setRows] = useState<UnifiedLookupRow[]>([]);

  useEffect(() => {
    const trimmed = query.trim();
    if (Array.from(trimmed).length < 3) return;

    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setLoading(true);
      setError(null);

      if (isOffline) {
        void searchOfflinePackGuests(eventId, trimmed)
          .then((matches) => {
            if (!controller.signal.aborted) {
              setRows(matches.map(mapOfflineRow));
            }
          })
          .catch((err) => {
            if (!controller.signal.aborted) {
              setError(getFriendlyErrorMessage(err));
            }
          })
          .finally(() => {
            if (!controller.signal.aborted) setLoading(false);
          });
      } else {
        void lookupKioskGuests(eventId, trimmed, controller.signal)
          .then((res) => {
            setRows(res.data.map(mapOnlineRow));
          })
          .catch((err) => {
            if ((err as Error)?.name === 'AbortError') return;
            // Fallback to encrypted offline pack on network interruption.
            void searchOfflinePackGuests(eventId, trimmed)
              .then((matches) => setRows(matches.map(mapOfflineRow)))
              .catch(() => setError(getFriendlyErrorMessage(err)));
          })
          .finally(() => {
            if (!controller.signal.aborted) setLoading(false);
          });
      }
    }, 220);

    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [eventId, query, isOffline]);

  return (
    <Modal
      open
      title="Find guest by name"
      size="lg"
      onClose={onClose}
      footer={
        <Button type="button" variant="outline" className="min-h-ext-48" onClick={onClose}>
          Close
        </Button>
      }
    >
      <div className="ui-flex ui-flex-col ui-gap-4">
        <div className="ui-flex ui-flex-col ui-gap-1">
          <label htmlFor="kiosk-manual-lookup-input" className="text-sm font-medium text-text-strong">
            Search name (enter at least 3 characters)
          </label>
          <div className="relative flex items-center">
            <Search className="pointer-events-none absolute left-3 size-5 text-text-subtle" aria-hidden="true" />
            <input
              id="kiosk-manual-lookup-input"
              type="search"
              autoFocus
              value={query}
              onChange={(e) => {
                const next = e.target.value;
                setQuery(next);
                if (Array.from(next.trim()).length < 3) {
                  setRows([]);
                  setError(null);
                  setLoading(false);
                }
              }}
              placeholder="e.g. Nguyen Lan"
              className="h-12 w-full rounded-md border border-solid border-border-default bg-surface-base pl-10 pr-3 text-base text-text-strong"
            />
          </div>
          <span className="text-xs text-text-muted">
            Privacy-shielded lookup displays up to 5 matches with masked email only.
          </span>
        </div>

        {error ? <Alert tone="destructive">{error}</Alert> : null}
        {loading ? <LoadingState label="Searching guest list…" /> : null}

        {!loading && Array.from(query.trim()).length >= 3 && rows.length === 0 && !error ? (
          <Alert tone="info">No eligible guest matched &ldquo;{query.trim()}&rdquo;.</Alert>
        ) : null}

        {rows.length > 0 ? (
          <ul className="m-0 flex list-none flex-col gap-2 p-0" aria-label="Matching guests">
            {rows.map((row) => (
              <li
                key={row.key}
                className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-3"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <strong className="text-base text-text-strong">{row.name}</strong>
                    <Badge tone="ink">{participationRoleLabel(row.role)}</Badge>
                    {row.ticketLast4 ? (
                      <Badge tone="outline" className="font-mono">
                        ••••{row.ticketLast4}
                      </Badge>
                    ) : null}
                  </div>
                  <p className="ui-m-0 ui-mt-1 text-xs text-text-muted">
                    {row.maskedEmail}
                    {row.affiliation ? ` · ${row.affiliation}` : ''}
                  </p>
                  {row.checkedInAt ? (
                    <p className="ui-m-0 ui-mt-1 inline-flex items-center gap-1 text-xs text-text-default">
                      <CheckCircle2 className="size-3.5" aria-hidden="true" />
                      Checked in at {formatEventDateTime(row.checkedInAt)}
                    </p>
                  ) : null}
                </div>

                {row.participationId ? (
                  <Button
                    type="button"
                    variant={row.checkedInAt ? 'outline' : 'primary'}
                    className="min-h-ext-48 px-5"
                    disabled={submitting}
                    onClick={() => onAdmitParticipation(row.participationId!)}
                  >
                    <UserCheck className="size-4" aria-hidden="true" />
                    {row.checkedInAt ? 'View receipt' : 'Check in'}
                  </Button>
                ) : (
                  <span className="text-xs font-medium text-text-muted">
                    Offline mode: scan QR or ticket code
                  </span>
                )}
              </li>
            ))}
          </ul>
        ) : null}
      </div>
    </Modal>
  );
}
