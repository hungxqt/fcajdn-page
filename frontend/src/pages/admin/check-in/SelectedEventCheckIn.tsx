import { useEffect, useRef } from 'react';
import { Link } from 'react-router-dom';
import { AlertCircle, Info, RefreshCw, ScanLine, Volume2 } from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { Checkbox } from '../../../components/ui/Checkbox';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { NativeSelect } from '../../../components/ui/NativeSelect';
import { Pagination } from '../../../components/ui/Pagination';
import { Toggle } from '../../../components/ui/Toggle';
import { CheckInResult } from '../../../components/check-in/CheckInResult';
import { QrScannerPanel } from '../../../components/check-in/QrScannerPanel';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange, formatEventDateTime } from '../../../lib/format';
import { formatTicketId, participationRoleLabel } from '../../../lib/tickets';
import type { CheckInCredential, ViewerParticipationType } from '../../../types/api';
import { ManualEntryPanel } from './ManualEntryPanel';
import type { AdminCheckInModel } from './useAdminCheckIn';

const surfaceClass = 'rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card';

export function SelectedEventCheckIn({ model }: { model: AdminCheckInModel }) {
  const { selectedEventLoading, selectedEvent, selectedEventError, availability, windowBounds,
    submitCredential, submitting, currentOutcome, historyLoading, fetchHistory, historyPage,
    historyRoleFilter, history, setHistoryRoleFilter, setHistoryPage, historyError, scanMode,
    setScanMode, feedbackEnabled, setFeedbackEnabled, setManualOpen, scannerRestartToken,
    prepareNextScan, sessionLog } = model;
  const resultRef = useRef<HTMLElement | null>(null);
  const scannerRegionRef = useRef<HTMLElement | null>(null);

  const isExpressQrResponse =
    scanMode === 'express' &&
    currentOutcome?.kind === 'response' &&
    currentOutcome.credential.method === 'qr';

  useEffect(() => {
    if (!currentOutcome || isExpressQrResponse) return;
    window.setTimeout(() => resultRef.current?.focus(), 0);
  }, [currentOutcome, isExpressQrResponse]);

  if (selectedEventLoading && !selectedEvent) return <LoadingState label="Đang tải thông tin sự kiện đã chọn..." />;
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
  const nextScanAction = scanMode === 'standard' || currentOutcome?.kind === 'error' ? (
    <Button size="lg" onClick={handleNextScan}><ScanLine className="size-ext-16" aria-hidden="true" />Quét mã tiếp theo</Button>
  ) : undefined;

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      <section className={surfaceClass} aria-labelledby="checkin-selected-event-heading">
        <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
          <div className="min-w-0">
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2"><Badge tone={eventStatusBadgeTone(selectedEvent.status)}>{eventStatusLabel(selectedEvent.status)}</Badge></div>
            <h2 id="checkin-selected-event-heading" className="ui-m-0 ui-mt-2 text-lg ui-font-semibold text-text-strong">{selectedEvent.title}</h2>
          </div>
          <Button asChild variant="outline"><Link to={`/admin/events/${encodeURIComponent(selectedEvent.id)}`}>Chi tiết sự kiện</Link></Button>
        </div>
        <dl className="ui-m-0 ui-mt-4 grid gap-x-6 gap-y-3 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-4 md:grid-cols-2">
          <div><dt className="ui-text-xs uppercase tracking-wider text-text-subtle">Thời gian diễn ra</dt><dd className="ui-m-0 ui-mt-2 font-mono ui-text-sm tabular-nums text-text-strong">{formatDateRange(selectedEvent.starts_at, selectedEvent.ends_at)}</dd></div>
          <div><dt className="ui-text-xs uppercase tracking-wider text-text-subtle">Khung giờ mở check-in</dt><dd className="ui-m-0 ui-mt-2 font-mono ui-text-sm tabular-nums text-text-strong">{windowBounds.opensAtIso && windowBounds.closesAtIso ? `${formatEventDateTime(windowBounds.opensAtIso)} – ${formatEventDateTime(windowBounds.closesAtIso)}` : '—'}</dd></div>
        </dl>
        {availability.notice ? <div className={`ui-mt-4 ui-flex ui-gap-3 rounded-md border border-solid p-4 ui-text-sm ${availability.hardBlocked ? 'border-status-error-ring bg-status-error-surface text-status-error-text' : 'border-border-default bg-surface-muted text-text-muted'}`} role={availability.hardBlocked ? 'alert' : 'note'}><Info className="size-6 shrink-0" aria-hidden="true" /><span>{availability.notice}</span></div> : null}
      </section>

      <div className="grid gap-x-6 gap-y-6 md:grid-cols-8 lg:grid-cols-12">
        <div className="ui-flex ui-flex-col ui-gap-6 md:col-span-5 lg:col-span-5">
          <section ref={scannerRegionRef} tabIndex={-1} className={`ui-flex ui-flex-col ui-gap-4 ${surfaceClass}`} aria-labelledby="checkin-scanner-heading">
            <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-4">
              <div><p className="ui-m-0 ui-text-xs uppercase tracking-wider text-text-muted">Cổng vào</p><h2 id="checkin-scanner-heading" className="ui-m-0 ui-mt-2 text-lg ui-font-semibold text-text-strong">Quét mã QR</h2></div>
              <div className="ui-flex ui-flex-wrap ui-gap-2" aria-label="Chế độ quét">
                <Toggle className="min-h-control-lg" pressed={scanMode === 'standard'} onPressedChange={() => setScanMode('standard')}>Tiêu chuẩn</Toggle>
                <Toggle className="min-h-control-lg" pressed={scanMode === 'express'} onPressedChange={() => setScanMode('express')}>Quét liên tục</Toggle>
              </div>
            </div>
            {scanMode === 'express' ? (
              <label className="ui-flex min-h-control-lg ui-items-center ui-gap-3 rounded-md bg-surface-muted px-4 ui-text-sm text-text-muted">
                <Checkbox checked={feedbackEnabled} onCheckedChange={(checked) => setFeedbackEnabled(checked === true)} />
                <Volume2 className="size-ext-16" aria-hidden="true" /> Âm thanh/Rung
              </label>
            ) : <p className="ui-m-0 ui-text-sm text-text-muted">Mỗi lượt quét dừng lại để đối chiếu kết quả trước khi tiếp tục.</p>}
            <QrScannerPanel
              key={selectedEvent.id}
              enabled={!availability.hardBlocked}
              continuous={scanMode === 'express'}
              restartToken={scannerRestartToken}
              onManualRequest={() => setManualOpen(true)}
              onDecoded={(qrPayload) => submitCredential(selectedEvent.id, { method: 'qr', qr_payload: qrPayload })}
            />
          </section>

          <CheckInResult
            focusRef={resultRef}
            outcome={currentOutcome}
            submitting={submitting}
            compact={isExpressQrResponse}
            nextScanAction={nextScanAction}
            onRetry={(credential: CheckInCredential) => { void submitCredential(selectedEvent.id, credential); }}
          />
          <ol className="sr-only" aria-label="Nhật ký kết quả quét trong phiên" aria-live="polite">
            {sessionLog.map((entry, index) => (
              <li key={`${entry.check_in.id}-${index}`}>{entry.result === 'checked_in' ? `${entry.participant.name} đã check-in` : `${entry.participant.name} đã check-in trước đó`} lúc {formatEventDateTime(entry.check_in.checked_in_at)}</li>
            ))}
          </ol>
          <ManualEntryPanel model={model} />
        </div>

        <section className={`ui-flex ui-flex-col ui-gap-4 md:col-span-3 lg:col-span-7 ${surfaceClass}`} aria-labelledby="checkin-history-heading">
          <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
            <div><p className="ui-m-0 ui-text-xs uppercase tracking-wider text-text-muted">Theo thời gian thực</p><h2 id="checkin-history-heading" className="ui-m-0 ui-mt-2 text-lg ui-font-semibold text-text-strong">Lịch sử điểm danh</h2></div>
            <Button size="lg" variant="outline" loading={historyLoading} onClick={() => void fetchHistory(selectedEvent.id, historyPage, historyRoleFilter)}><RefreshCw className="size-ext-16" aria-hidden="true" />Làm mới danh sách</Button>
          </div>
          <dl className="ui-m-0 grid grid-cols-3 gap-x-2">
            {[
              ['Tổng', history?.summary.checked_in_total ?? 0],
              ['Tham dự', history?.summary.checked_in_attendees ?? 0],
              ['Diễn giả', history?.summary.checked_in_speakers ?? 0],
            ].map(([label, value]) => <div key={label} className="rounded-md border border-solid border-border-hairline bg-surface-muted p-3"><dt className="ui-text-sm text-text-muted">{label}</dt><dd className="ui-m-0 ui-mt-2 font-mono text-lg ui-font-semibold tabular-nums text-text-strong">{value}</dd></div>)}
          </dl>
          <NativeSelect aria-label="Lọc vai trò check-in" className="min-h-control-lg w-full" value={historyRoleFilter} onChange={(event) => { setHistoryRoleFilter(event.target.value as 'all' | ViewerParticipationType); setHistoryPage(1); }}>
            <option value="all">Tất cả vai trò</option><option value="attendee">Người tham dự</option><option value="speaker">Diễn giả</option>
          </NativeSelect>
          {historyError ? <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 ui-text-sm text-status-error-text" role="alert"><AlertCircle className="size-6 shrink-0" aria-hidden="true" />{historyError}</div> : null}
          {historyLoading && !history ? <LoadingState label="Đang tải lịch sử điểm danh..." /> : !history || history.data.length === 0 ? <EmptyState title="Chưa có lượt check-in nào" description="Các lượt điểm danh thành công sẽ xuất hiện tại đây theo thời gian mới nhất." /> : (
            <div className="ui-flex ui-flex-col">
              {history.data.map((item) => (
                <article key={item.id} className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3 border-x-0 border-t-0 border-b border-solid border-border-hairline py-4 last:border-b-0">
                  <div className="min-w-0"><div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2"><strong className="truncate text-text-strong" title={item.participant.name}>{item.participant.name}</strong><Badge tone="neutral">{participationRoleLabel(item.participant.type)}</Badge></div><code className="font-mono ui-text-sm tabular-nums text-text-muted">{formatTicketId(item.ticket_id)}</code></div>
                  <div className="font-mono ui-text-sm tabular-nums text-text-muted md:text-right"><div>{formatEventDateTime(item.checked_in_at)}</div><div>{item.method === 'qr' ? 'Mã QR' : 'Mã vé'} · {item.checked_in_by.name}</div></div>
                </article>
              ))}
            </div>
          )}
          {history ? <Pagination meta={history.meta} buttonSize="lg" onPageChange={setHistoryPage} /> : null}
        </section>
      </div>
    </div>
  );
}
