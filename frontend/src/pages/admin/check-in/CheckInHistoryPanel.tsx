import { AlertCircle, RefreshCw } from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { NativeSelect } from '../../../components/ui/NativeSelect';
import { Pagination } from '../../../components/ui/Pagination';
import { formatCheckInMethodLabel, formatEventDateTime } from '../../../lib/format';
import { formatTicketId, participationRoleLabel } from '../../../lib/tickets';
import type { ViewerParticipationType } from '../../../types/api';
import { ParticipantName } from './ParticipantName';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function CheckInHistoryPanel({ eventId, model }: { eventId: string; model: AdminCheckInModel }) {
  const {
    availability, fetchHistory, history, historyError, historyLoading, historyPage,
    historyRoleFilter, isGlobalAdmin, setHistoryPage, setHistoryRoleFilter,
  } = model;

  return (
    <section className="@container flex flex-col gap-3 rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card" aria-labelledby="checkin-history-heading">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 id="checkin-history-heading" className="ui-m-0 text-lg font-semibold text-text-strong">Check-in history</h2>
        <Button size="lg" variant="outline" loading={historyLoading} onClick={() => void fetchHistory(eventId, historyPage, historyRoleFilter)}>
          <RefreshCw className="size-ext-16" aria-hidden="true" />Refresh list
        </Button>
      </div>
      {availability.hardBlocked && history ? (
        <dl className="ui-m-0 flex flex-wrap items-baseline gap-x-4 gap-y-1 text-sm">
          {[
            ['Total', history.summary.checked_in_total],
            ['Attendees', history.summary.checked_in_attendees],
            ['Speakers', history.summary.checked_in_speakers],
          ].map(([label, value]) => (
            <div key={label} className="flex items-baseline gap-1.5">
              <dt className="text-text-muted">{label}</dt>
              <dd className="ui-m-0 font-mono font-semibold tabular-nums text-text-strong">{value}</dd>
            </div>
          ))}
        </dl>
      ) : null}
      <div className="grid grid-cols-1 gap-2 [&>nav]:mt-0! md:grid-cols-[auto_minmax(0,1fr)] md:items-center md:[&>nav]:justify-end! md:[&>nav]:text-end md:[&>nav>div]:flex-wrap md:[&>nav>div]:justify-end">
        <NativeSelect aria-label="Filter check-ins by role" className="min-h-control-lg" value={historyRoleFilter} onChange={(event) => { setHistoryRoleFilter(event.target.value as 'all' | ViewerParticipationType); setHistoryPage(1); }}>
          <option value="all">All roles</option>
          <option value="attendee">Attendee</option>
          <option value="speaker">Speaker</option>
        </NativeSelect>
        {history && 'page' in history.meta ? <Pagination meta={history.meta} onPageChange={setHistoryPage} /> : null}
      </div>
      {historyError ? <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 ui-text-sm text-status-error-text" role="alert"><AlertCircle className="size-6 shrink-0" aria-hidden="true" />{historyError}</div> : null}
      {historyLoading && !history ? <LoadingState label="Loading check-in history..." /> : !history || history.data.length === 0 ? (
        <EmptyState title="No check-ins yet" description="Successful check-ins appear here, newest first." />
      ) : (
        <ul key={`${historyRoleFilter}:${'page' in history.meta ? history.meta.page : 1}`} role="list" aria-label="Check-ins" tabIndex={0} className="ui-m-0 max-h-96 list-none overflow-y-auto p-0 focus-visible:shadow-focus">
          {history.data.map((item) => {
            const method = item.method === 'manual_search' ? formatCheckInMethodLabel(item.method) : item.method === 'qr' ? 'QR code' : 'Ticket code';
            const checkInActor = `${method} · ${item.checked_in_by.name}`;
            const checkInTime = formatEventDateTime(item.checked_in_at);
            return (
              <li key={item.id} className="grid min-h-control-lg grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2 gap-y-1 border-x-0 border-t-0 border-b border-solid border-border-hairline py-2 last:border-b-0 @3xl:grid-cols-[minmax(0,1.2fr)_auto_minmax(0,1fr)_auto] @3xl:gap-x-4">
                <div className="flex min-w-0 items-center gap-1.5">
                  <ParticipantName name={item.participant.name} userId={isGlobalAdmin ? item.participant.user_id : undefined} />
                  <Badge tone="neutral" className="shrink-0 px-1.5 py-0">{participationRoleLabel(item.participant.type)}</Badge>
                </div>
                <time
                  dateTime={item.checked_in_at}
                  title={checkInTime}
                  className="min-w-0 justify-self-end truncate font-mono tabular-nums ui-text-xs text-text-muted @3xl:col-start-4 @3xl:row-start-1"
                >
                  {checkInTime}
                </time>
                <div className="col-span-2 flex min-w-0 items-center justify-between gap-2 ui-text-xs text-text-muted @3xl:contents!">
                  <code className="shrink-0 whitespace-nowrap font-mono tabular-nums @3xl:col-start-2 @3xl:row-start-1">{formatTicketId(item.ticket_id)}</code>
                  <span className="min-w-0 truncate text-end @3xl:col-start-3 @3xl:row-start-1" title={checkInActor}>{checkInActor}</span>
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
