import { useEffect, useRef, useState, type RefObject } from 'react';
import { Link } from 'react-router-dom';
import {
  AlertCircle,
  CloudDownload,
  CloudOff,
  Info,
  MonitorSmartphone,
  Printer,
  ScanLine,
  Settings,
  Trash2,
  UploadCloud,
  Volume2,
} from 'lucide-react';
import { BadgeExportModal } from '../../../components/admin/badges/BadgeExportModal';
import { OfflineDiscardDialog } from '../../../components/check-in/OfflineDiscardDialog';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { Checkbox } from '../../../components/ui/Checkbox';
import { LoadingState } from '../../../components/ui/Feedback';
import { LiveStatusBadge } from '../../../components/ui/LiveStatusBadge';
import { Toggle } from '../../../components/ui/Toggle';
import { CheckInResult } from '../../../components/check-in/CheckInResult';
import { QrScannerPanel } from '../../../components/check-in/QrScannerPanel';
import { pendingCheckInsNotice } from '../../../hooks/useOwnPendingCheckIns';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange, formatEventDateTime } from '../../../lib/format';
import { CheckInHistoryPanel } from './CheckInHistoryPanel';
import { GuestSearchPanel } from './GuestSearchPanel';
import { CheckInProgress } from './CheckInProgress';
import { KioskSettingsModal } from './KioskSettingsModal';
import { ManualEntryPanel } from './ManualEntryPanel';
import type { AdminCheckInModel } from './useAdminCheckIn';

const surfaceClass = 'rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card';

function TimeRange({ start, end }: { start: string | null; end: string | null }) {
  const [from, to] = start && end ? formatDateRange(start, end).split(' – ') : ['—'];
  return (
    <dd className="ui-m-0 mt-1 font-mono text-sm tabular-nums text-text-strong">
      <span className="inline-block whitespace-nowrap">{from}</span>
      {to ? <> <span className="inline-block whitespace-nowrap">– {to}</span></> : null}
    </dd>
  );
}

export function SelectedEventCheckIn({ model, changeEventButtonRef }: {
  model: AdminCheckInModel;
  changeEventButtonRef: RefObject<HTMLButtonElement | null>;
}) {
  const { selectedEventLoading, selectedEvent, selectedEventError, availability, windowBounds,
    submitCredential, retryCredential, submitting, currentOutcome, scanMode,
    setScanMode, feedbackEnabled, setFeedbackEnabled, setManualOpen, scannerRestartToken,
    prepareNextScan, sessionLog, isGlobalAdmin, browserOffline, isOffline, primeAudio, playFeedback, offlinePackSummary,
    pendingCount, pendingDeadline, quarantinedCount, sessionEndsSoon, renewingSession, renewError, extendSession,
    downloadingPack, packError, syncingOutbox, syncError, lastSyncReport, downloadPack,
    removePack, syncPendingNow } = model;
  const resultRef = useRef<HTMLElement | null>(null);
  const scannerRegionRef = useRef<HTMLElement | null>(null);
  const [badgesOpen, setBadgesOpen] = useState(false);
  const [kioskSettingsOpen, setKioskSettingsOpen] = useState(false);
  const [discardOpen, setDiscardOpen] = useState(false);

  const canConfigureKiosk = Boolean(
    selectedEvent &&
      (isGlobalAdmin ||
        ('staff_role' in selectedEvent && selectedEvent.staff_role === 'co_organizer')),
  );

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

  const checkInOpen = !availability.hardBlocked;
  const { canDownloadPack } = availability;
  const showOfflinePack = canDownloadPack || offlinePackSummary || pendingCount > 0 || quarantinedCount > 0
    || packError || syncError || lastSyncReport;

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
      {checkInOpen ? <div className="ui-flex min-w-0 ui-flex-col ui-gap-6 md:col-span-4 lg:col-span-5">
        <section ref={scannerRegionRef} tabIndex={-1} className={`ui-flex ui-flex-col ui-gap-2 sm:ui-gap-4 ${surfaceClass}`} aria-labelledby="checkin-scanner-heading">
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
            enabled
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
      </div> : null}

      <div className={`ui-flex min-w-0 ui-flex-col ui-gap-6 ${checkInOpen ? 'md:col-span-4 lg:col-span-7' : 'md:col-span-full'}`}>
        <section className={`@container ${surfaceClass}`} aria-labelledby="checkin-selected-event-heading">
          <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
            <div className="min-w-0">
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                <Badge tone={eventStatusBadgeTone(selectedEvent.status)}>{eventStatusLabel(selectedEvent.status)}</Badge>
                <LiveStatusBadge module="realtime.checkin" showWhenPaused={false} />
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
                {pendingCount > 0 ? (
                  <Badge tone="ink" className="tabular-nums">
                    {pendingCount} queued offline
                  </Badge>
                ) : null}
              </div>
              <h2 id="checkin-selected-event-heading" className="ui-m-0 ui-mt-2 text-lg ui-font-semibold text-text-strong">{selectedEvent.title}</h2>
            </div>
            <div className="flex flex-wrap gap-2">
              {!isGlobalAdmin ? (
                <Button asChild variant="outline" size="lg"><Link to={`/events/${encodeURIComponent(selectedEvent.id)}`}>Public page</Link></Button>
              ) : null}
              <Button
                ref={changeEventButtonRef}
                variant="outline"
                size="lg"
                aria-expanded={model.chooserOpen}
                aria-controls={model.chooserOpen ? 'checkin-event-chooser' : undefined}
                onClick={() => model.setChooserOpen(!model.chooserOpen)}
              >
                Change event
              </Button>
              {selectedEvent.status !== 'draft' && selectedEvent.status !== 'cancelled' ? (
                <Button asChild variant="outline" size="lg">
                  <Link to={`/admin/check-in/kiosk?event=${encodeURIComponent(selectedEvent.id)}`}>
                    <MonitorSmartphone className="size-4" aria-hidden="true" />
                    Open Kiosk Mode
                  </Link>
                </Button>
              ) : null}
              {canConfigureKiosk ? (
                <>
                  <Button
                    type="button"
                    variant="outline"
                    size="lg"
                    onClick={() => setKioskSettingsOpen(true)}
                  >
                    <Settings className="size-4" aria-hidden="true" />
                    Kiosk Settings
                  </Button>
                  <Button
                    type="button"
                    variant="outline"
                    size="lg"
                    onClick={() => setBadgesOpen(true)}
                  >
                    <Printer className="size-4" aria-hidden="true" />
                    Print Name Badges
                  </Button>
                </>
              ) : null}
            </div>
          </div>
          <dl className="ui-m-0 ui-mt-4 grid gap-x-6 gap-y-3 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-4 @xl:grid-cols-2">
            <div><dt className="ui-text-xs uppercase tracking-wider text-text-subtle">Event time</dt><TimeRange start={selectedEvent.starts_at} end={selectedEvent.ends_at} /></div>
            <div><dt className="ui-text-xs uppercase tracking-wider text-text-subtle">Check-in window</dt><TimeRange start={windowBounds.opensAtIso} end={windowBounds.closesAtIso} /></div>
          </dl>
          {availability.notice ? <div className="mt-3 flex items-center gap-2 rounded-md bg-surface-muted p-2 text-sm text-text-muted" role="status"><Info className="size-4 shrink-0" aria-hidden="true" /><span>{availability.notice}</span></div> : null}

          {showOfflinePack ? <div className="mt-4 flex flex-col gap-2 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-3">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
              <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 text-sm text-text-muted">
                <strong className="text-text-strong">Offline verification pack</strong>
                {offlinePackSummary ? (
                  <>
                    <span className="whitespace-nowrap text-xs">Cached <time dateTime={offlinePackSummary.downloadedAt} className="font-mono tabular-nums">{formatEventDateTime(offlinePackSummary.downloadedAt)}</time></span>
                    <span className="whitespace-nowrap text-xs">Sync closes <time dateTime={offlinePackSummary.syncClosesAt} className="font-mono tabular-nums">{formatEventDateTime(offlinePackSummary.syncClosesAt)}</time></span>
                  </>
                ) : canDownloadPack ? <span>Download before using offline.</span> : null}
              </div>
              <div className="flex flex-wrap items-center gap-2 empty:hidden">
                {canDownloadPack ? (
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
                {pendingCount > 0 ? (
                  <Button
                    size="sm"
                    loading={syncingOutbox}
                    disabled={browserOffline}
                    onClick={() => void syncPendingNow()}
                  >
                    <UploadCloud className="size-4" aria-hidden="true" />
                    Sync {pendingCount} offline check-ins
                  </Button>
                ) : null}
                {pendingCount > 0 ? (
                  <Button
                    size="sm"
                    variant="destructive-outline"
                    disabled={browserOffline || syncingOutbox}
                    onClick={() => setDiscardOpen(true)}
                  >
                    <Trash2 className="size-4" aria-hidden="true" />
                    Discard check-ins
                  </Button>
                ) : null}
              </div>
            </div>

            {pendingCount > 0 ? (
              <p className="ui-m-0 text-sm text-text-muted" role="status">
                {pendingCheckInsNotice(pendingCount, pendingDeadline)}
              </p>
            ) : null}
            {quarantinedCount > 0 ? (
              // Quarantined records cannot be read, so they offer no Discard and leave at their deadline (A13).
              <p className="ui-m-0 text-sm text-text-muted" role="status">
                {quarantinedCount} {quarantinedCount === 1 ? 'check-in' : 'check-ins'} could not be read and cannot be synced.
              </p>
            ) : null}
            {offlinePackSummary && sessionEndsSoon ? (
              <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-3 rounded-md bg-surface-muted p-3 text-sm text-text-muted">
                <span>Your session ends soon. Extend it to keep the offline attendee list available.</span>
                <Button size="sm" variant="outline" loading={renewingSession} disabled={browserOffline} onClick={() => void extendSession()}>
                  Extend session
                </Button>
                {renewError ? <span className="text-status-error-text" role="alert">{renewError}</span> : null}
              </div>
            ) : null}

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
          </div> : null}
        </section>
        <CheckInHistoryPanel eventId={selectedEvent.id} model={model} />
      </div>

      {canConfigureKiosk ? (
        <>
          <BadgeExportModal
            open={badgesOpen}
            eventId={selectedEvent.id}
            eventTitle={selectedEvent.title}
            onClose={() => setBadgesOpen(false)}
          />
          <KioskSettingsModal
            open={kioskSettingsOpen}
            eventId={selectedEvent.id}
            eventTitle={selectedEvent.title}
            onClose={() => setKioskSettingsOpen(false)}
          />
        </>
      ) : null}
      <OfflineDiscardDialog
        open={discardOpen}
        eventId={selectedEvent.id}
        eventTitle={selectedEvent.title}
        onClose={() => setDiscardOpen(false)}
        onDiscarded={() => setDiscardOpen(false)}
      />
    </div>
  );
}
