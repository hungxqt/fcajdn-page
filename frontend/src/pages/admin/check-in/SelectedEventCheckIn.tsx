import { useEffect, useRef } from 'react';
import { Link } from 'react-router-dom';
import {
  AlertCircle,
  CloudDownload,
  CloudOff,
  Info,
  RefreshCw,
  ScanLine,
  Trash2,
  UploadCloud,
  Volume2,
} from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { Checkbox } from '../../../components/ui/Checkbox';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { NativeSelect } from '../../../components/ui/NativeSelect';
import { Pagination } from '../../../components/ui/Pagination';
import { Toggle } from '../../../components/ui/Toggle';
import { CheckInResult } from '../../../components/check-in/CheckInResult';
import { QrScannerPanel } from '../../../components/check-in/QrScannerPanel';
import { eventStatusBadgeTone, eventStatusLabel, formatCheckInMethodLabel, formatDateRange, formatEventDateTime } from '../../../lib/format';
import { formatTicketId, participationRoleLabel } from '../../../lib/tickets';
import type { ViewerParticipationType } from '../../../types/api';
import { GuestSearchPanel } from './GuestSearchPanel';
import { CheckInProgress } from './CheckInProgress';
import { ManualEntryPanel } from './ManualEntryPanel';
import type { AdminCheckInModel } from './useAdminCheckIn';

const surfaceClass = 'rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card';

export function SelectedEventCheckIn({ model }: { model: AdminCheckInModel }) {
  const { selectedEventLoading, selectedEvent, selectedEventError, availability, windowBounds,
    submitCredential, retryCredential, submitting, currentOutcome, historyLoading, fetchHistory, historyPage,
    historyRoleFilter, history, setHistoryRoleFilter, setHistoryPage, historyError, scanMode,
    setScanMode, feedbackEnabled, setFeedbackEnabled, setManualOpen, scannerRestartToken,
    prepareNextScan, sessionLog, isGlobalAdmin, browserOffline, isOffline, primeAudio, playFeedback, offlinePackSummary, offlineOutbox,
    downloadingPack, packError, syncingOutbox, syncError, lastSyncReport, downloadPack,
    removePack, syncPendingNow } = model;
  const resultRef = useRef<HTMLElement | null>(null);
  const scannerRegionRef = useRef<HTMLElement | null>(null);

  const isExpressQr = scanMode === 'express' && currentOutcome?.credential.method === 'qr';
  const isExpressQrResponse = isExpressQr && currentOutcome?.kind === 'response';

  useEffect(() => {
    if (!currentOutcome || isExpressQrResponse) return;
    window.setTimeout(() => resultRef.current?.focus(), 0);
  }, [currentOutcome, isExpressQrResponse]);

  if (selectedEventLoading && !selectedEvent) return <LoadingState label="Loading selected event..." />;
  if (selectedEventError && !selectedEvent) {
    return <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 text-status-error-text" role="alert"><AlertCircle className="size-6 shrink-0" aria-hidden="true" />{selectedEventError}</div>;
  }
  if (!selectedEvent) return null;

  const handleNextScan = () => {
    const returnToManualEntry = currentOutcome?.credential.method === 'manual';
    prepareNextScan();
    if (returnToManualEntry) {
      setManualOpen(true);
      window.setTimeout(() => model.manualInputRef.current?.focus(), 0);
    }
  };
  const nextScanAction = scanMode === 'standard' || currentOutcome?.kind === 'error' || currentOutcome?.kind === 'uncertain' ? (
    <Button size="lg" onClick={handleNextScan}><ScanLine className="size-ext-16" aria-hidden="true" />Scan next code</Button>
  ) : undefined;

  return (
    <div className="grid gap-x-6 gap-y-6 md:grid-cols-8 lg:grid-cols-12">
      <div className="ui-flex ui-flex-col ui-gap-6 md:col-span-4 lg:col-span-5">
        <section ref={scannerRegionRef} tabIndex={-1} className={`ui-flex ui-flex-col ui-gap-2 max-sm:p-3 sm:ui-gap-4 ${surfaceClass}`} aria-labelledby="checkin-scanner-heading">
          <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-2">
            <h2 id="checkin-scanner-heading" className="ui-m-0 text-lg ui-font-semibold text-text-strong max-sm:sr-only">Scan QR code</h2>
            <div className="ui-flex ui-flex-wrap ui-gap-2" aria-label="Scan mode">
              <Toggle className="min-h-control-lg max-sm:px-2" pressed={scanMode === 'standard'} onPressedChange={() => setScanMode('standard')}>Standard</Toggle>
              <Toggle className="min-h-control-lg max-sm:px-2" pressed={scanMode === 'express'} onPressedChange={() => setScanMode('express')}>Express</Toggle>
            </div>
            {scanMode === 'express' ? (
              <label className="ui-flex min-h-control-lg ui-items-center ui-gap-2 rounded-md bg-surface-muted px-2 sm:px-4 ui-text-sm text-text-muted">
                <Checkbox checked={feedbackEnabled} onCheckedChange={(checked) => setFeedbackEnabled(checked === true)} />
                <Volume2 className="size-ext-16" aria-hidden="true" />
                <span className="max-sm:sr-only">Sound/Vibration</span>
              </label>
            ) : null}
          </div>
          {scanMode === 'standard' ? <p className="ui-m-0 ui-text-sm text-text-muted max-sm:sr-only">Each scan pauses so you can review the result before continuing.</p> : null}
          {model.selectedEventId === selectedEvent.id ? <CheckInProgress key={`progress-${selectedEvent.id}`} eventId={selectedEvent.id} revision={model.progressRevision} browserOffline={browserOffline} /> : null}
          <QrScannerPanel
            key={selectedEvent.id}
            enabled={!availability.hardBlocked}
            continuous={scanMode === 'express'}
            restartToken={scannerRestartToken}
            onCameraRequest={primeAudio}
            onInvalidCode={() => playFeedback('error')}
            onManualRequest={() => setManualOpen(true)}
            onDecoded={(qrPayload) => submitCredential(selectedEvent.id, { method: 'qr', qr_payload: qrPayload })}
          />
        </section>

        <CheckInResult
          focusRef={resultRef}
          outcome={currentOutcome}
          submitting={submitting}
          compact={isExpressQrResponse}
          express={isExpressQr}
          nextScanAction={nextScanAction}
          onRetry={(credential) => { void retryCredential(selectedEvent.id, credential); }}
        />
        <ol className="sr-only" aria-label="Scan results this session" aria-live="polite">
          {sessionLog.map((entry, index) => (
            <li key={`${entry.check_in.id}-${index}`}>{entry.result === 'checked_in' ? `${entry.participant.name} checked in` : `${entry.participant.name} was already checked in`} at {formatEventDateTime(entry.check_in.checked_in_at)}</li>
          ))}
        </ol>
        <ManualEntryPanel model={model}>
          {model.selectedEventId === selectedEvent.id ? (
            <GuestSearchPanel key={`${selectedEvent.id}:${isOffline}`} eventId={selectedEvent.id} model={model} />
          ) : null}
        </ManualEntryPanel>
      </div>

      <div className="ui-flex min-w-0 ui-flex-col ui-gap-6 md:col-span-4 lg:col-span-7">
        <section className={surfaceClass} aria-labelledby="checkin-selected-event-heading">
          <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
            <div className="min-w-0">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                <Badge tone={eventStatusBadgeTone(selectedEvent.status)}>{eventStatusLabel(selectedEvent.status)}</Badge>
                {isOffline ? (
                  <Badge tone="outline">
                    <CloudOff className="size-3.5" aria-hidden="true" />
                    Offline mode
                  </Badge>
                ) : null}
                {offlinePackSummary ? (
                  <Badge tone="neutral">
                    Offline pack ready ({offlinePackSummary.totalEntries} tickets)
                  </Badge>
                ) : null}
                {offlineOutbox.length > 0 ? (
                  <Badge tone="ink" className="tabular-nums">
                    {offlineOutbox.length} queued offline
                  </Badge>
                ) : null}
              </div>
              <h2 id="checkin-selected-event-heading" className="ui-m-0 ui-mt-2 text-lg ui-font-semibold text-text-strong">{selectedEvent.title}</h2>
            </div>
            {isGlobalAdmin ? (
              <Button asChild variant="outline"><Link to={`/admin/events/${encodeURIComponent(selectedEvent.id)}`}>Event details</Link></Button>
            ) : (
              <Button asChild variant="outline"><Link to={`/events/${encodeURIComponent(selectedEvent.id)}`}>Public page</Link></Button>
            )}
          </div>
          <dl className="ui-m-0 ui-mt-4 grid gap-x-6 gap-y-3 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-4 md:grid-cols-2">
            <div><dt className="ui-text-xs uppercase tracking-wider text-text-subtle">Event time</dt><dd className="ui-m-0 ui-mt-2 font-mono ui-text-sm tabular-nums text-text-strong">{formatDateRange(selectedEvent.starts_at, selectedEvent.ends_at)}</dd></div>
            <div><dt className="ui-text-xs uppercase tracking-wider text-text-subtle">Check-in window</dt><dd className="ui-m-0 ui-mt-2 font-mono ui-text-sm tabular-nums text-text-strong">{windowBounds.opensAtIso && windowBounds.closesAtIso ? `${formatEventDateTime(windowBounds.opensAtIso)} – ${formatEventDateTime(windowBounds.closesAtIso)}` : '—'}</dd></div>
          </dl>
          {availability.notice ? <div className={`ui-mt-4 ui-flex ui-gap-3 rounded-md border border-solid p-4 ui-text-sm ${availability.hardBlocked ? 'border-status-error-ring bg-status-error-surface text-status-error-text' : 'border-border-default bg-surface-muted text-text-muted'}`} role={availability.hardBlocked ? 'alert' : 'note'}><Info className="size-6 shrink-0" aria-hidden="true" /><span>{availability.notice}</span></div> : null}

          <div className="ui-mt-4 ui-flex ui-flex-col ui-gap-3 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-4">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
              <div className="text-sm text-text-muted">
                <strong className="text-text-strong">Offline verification pack</strong>
                {offlinePackSummary ? (
                  <span className="ml-2 font-mono text-xs tabular-nums">
                    Cached {formatEventDateTime(offlinePackSummary.downloadedAt)} · Sync window closes {formatEventDateTime(offlinePackSummary.syncClosesAt)}
                  </span>
                ) : (
                  <span className="ml-2">Preload encrypted ticket hashes before gate check-in in case of venue Wi-Fi loss.</span>
                )}
              </div>
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                {selectedEvent.status === 'published' ? (
                  <Button
                    size="sm"
                    variant="outline"
                    loading={downloadingPack}
                    disabled={browserOffline}
                    onClick={() => void downloadPack()}
                  >
                    <CloudDownload className="size-4" aria-hidden="true" />
                    {offlinePackSummary ? 'Refresh offline pack' : 'Download offline pack'}
                  </Button>
                ) : null}
                {offlinePackSummary ? (
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={downloadingPack}
                    onClick={() => void removePack()}
                  >
                    <Trash2 className="size-4" aria-hidden="true" />
                    Clear cached pack
                  </Button>
                ) : null}
                {offlineOutbox.length > 0 ? (
                  <Button
                    size="sm"
                    loading={syncingOutbox}
                    disabled={browserOffline}
                    onClick={() => void syncPendingNow()}
                  >
                    <UploadCloud className="size-4" aria-hidden="true" />
                    Sync {offlineOutbox.length} offline check-ins
                  </Button>
                ) : null}
              </div>
            </div>

            {packError ? (
              <div className="ui-flex ui-gap-2 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-3 ui-text-sm text-status-error-text" role="alert">
                <AlertCircle className="size-5 shrink-0" aria-hidden="true" />
                <span>{packError}</span>
              </div>
            ) : null}
            {syncError ? (
              <div className="ui-flex ui-gap-2 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-3 ui-text-sm text-status-error-text" role="alert">
                <AlertCircle className="size-5 shrink-0" aria-hidden="true" />
                <span>Offline sync error: {syncError}</span>
              </div>
            ) : null}
            {lastSyncReport ? (
              <div
                className="rounded-md border border-solid border-border-hairline bg-surface-muted p-4 ui-text-sm"
                role="status"
                aria-live="polite"
              >
                <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 font-medium text-text-strong">
                  <span>Sync summary:</span>
                  <Badge tone="ink" className="tabular-nums">{lastSyncReport.checked_in_count} checked in</Badge>
                  <Badge tone="neutral" className="tabular-nums">{lastSyncReport.already_checked_in_count} already checked in</Badge>
                  {lastSyncReport.conflict_count > 0 ? (
                    <Badge tone="outline" className="tabular-nums">{lastSyncReport.conflict_count} conflicts</Badge>
                  ) : null}
                </div>
                {lastSyncReport.results.some((item) => item.outcome === 'conflict') ? (
                  <ul className="ui-m-0 ui-mt-2 list-disc pl-5 text-xs text-status-error-text">
                    {lastSyncReport.results
                      .filter((item) => item.outcome === 'conflict')
                      .map((item, idx) => (
                        <li key={`${item.ticket_id}-${idx}`}>
                          <code>{item.ticket_id}</code>: {item.reason ?? 'conflict'}
                        </li>
                      ))}
                  </ul>
                ) : null}
              </div>
            ) : null}
          </div>
        </section>
        <section className={`ui-flex ui-flex-col ui-gap-4 ${surfaceClass}`} aria-labelledby="checkin-history-heading">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
            <div><p className="ui-m-0 ui-text-xs uppercase tracking-wider text-text-muted">Real time</p><h2 id="checkin-history-heading" className="ui-m-0 ui-mt-2 text-lg ui-font-semibold text-text-strong">Check-in history</h2></div>
            <Button size="lg" variant="outline" loading={historyLoading} onClick={() => void fetchHistory(selectedEvent.id, historyPage, historyRoleFilter)}><RefreshCw className="size-ext-16" aria-hidden="true" />Refresh list</Button>
          </div>
          <dl className="ui-m-0 grid grid-cols-3 gap-x-2">
            {[
              ['Total', history?.summary.checked_in_total ?? 0],
              ['Attendees', history?.summary.checked_in_attendees ?? 0],
              ['Speakers', history?.summary.checked_in_speakers ?? 0],
            ].map(([label, value]) => <div key={label} className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3"><dt className="ui-text-sm text-text-muted">{label}</dt><dd className="ui-m-0 ui-mt-2 font-mono text-lg ui-font-semibold tabular-nums text-text-strong">{value}</dd></div>)}
          </dl>
          <NativeSelect aria-label="Filter check-ins by role" className="min-h-control-lg w-full" value={historyRoleFilter} onChange={(event) => { setHistoryRoleFilter(event.target.value as 'all' | ViewerParticipationType); setHistoryPage(1); }}>
            <option value="all">All roles</option><option value="attendee">Attendee</option><option value="speaker">Speaker</option>
          </NativeSelect>
          {historyError ? <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 ui-text-sm text-status-error-text" role="alert"><AlertCircle className="size-6 shrink-0" aria-hidden="true" />{historyError}</div> : null}
          {historyLoading && !history ? <LoadingState label="Loading check-in history..." /> : !history || history.data.length === 0 ? <EmptyState title="No check-ins yet" description="Successful check-ins appear here, newest first." /> : (
            <div className="ui-flex ui-flex-col">
              {history.data.map((item) => (
                <article key={item.id} className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3 border-x-0 border-t-0 border-b border-solid border-border-hairline py-4 last:border-b-0">
                  <div className="min-w-0"><div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2"><strong className="truncate text-text-strong" title={item.participant.name}>{item.participant.name}</strong><Badge tone="neutral">{participationRoleLabel(item.participant.type)}</Badge></div><code className="font-mono ui-text-sm tabular-nums text-text-muted">{formatTicketId(item.ticket_id)}</code></div>
                  <div className="font-mono ui-text-sm tabular-nums text-text-muted md:text-right"><div>{formatEventDateTime(item.checked_in_at)}</div><div>{item.method === 'manual_search' ? formatCheckInMethodLabel(item.method) : item.method === 'qr' ? 'QR code' : 'Ticket code'} · {item.checked_in_by.name}</div></div>
                </article>
              ))}
            </div>
          )}
          {history && 'page' in history.meta ? <Pagination meta={history.meta} buttonSize="lg" onPageChange={setHistoryPage} /> : null}
        </section>
      </div>
    </div>
  );
}
