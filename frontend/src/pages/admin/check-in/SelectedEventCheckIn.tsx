import { Link } from 'react-router-dom';
import { AlertCircle, Info, RefreshCw } from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { Pagination } from '../../../components/ui/Pagination';
import { CheckInResult } from '../../../components/check-in/CheckInResult';
import { QrScannerPanel } from '../../../components/check-in/QrScannerPanel';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange, formatEventDateTime } from '../../../lib/format';
import { formatTicketId, participationRoleLabel } from '../../../lib/tickets';
import type { CheckInCredential, ViewerParticipationType } from '../../../types/api';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function SelectedEventCheckIn({ model }: { model: AdminCheckInModel }) {
  const { selectedEventLoading, selectedEvent, selectedEventError, availability, windowBounds,
    submitCredential, manualInputRef, manualFieldError, describedByIds, manualInput, setManualInput,
    setManualFieldError, submitting, handleManualSubmit, currentOutcome, historyLoading, fetchHistory,
    historyPage, historyRoleFilter, history, setHistoryRoleFilter, setHistoryPage, historyError } = model;
  return (
    <>
      {/* Selected Event Banner + Controls + Result + History */}
      {selectedEventLoading && !selectedEvent ? (
        <LoadingState label="Đang tải thông tin sự kiện đã chọn..." />
      ) : selectedEventError && !selectedEvent ? (
        <div className="checkin-notice checkin-notice-error" role="alert">
          <AlertCircle size={18} className="checkin-notice-icon" aria-hidden="true" />
          <div className="checkin-notice-body">{selectedEventError}</div>
        </div>
      ) : selectedEvent ? (
        <>
          <section className="checkin-selected-banner" aria-labelledby="checkin-selected-event-heading">
            <div className="checkin-selected-top">
              <div className="checkin-selected-badges">
                <Badge tone={eventStatusBadgeTone(selectedEvent.status)}>
                  {eventStatusLabel(selectedEvent.status)}
                </Badge>
              </div>
              <Link
                to={`/admin/events/${encodeURIComponent(selectedEvent.id)}`}
                className="ticket-back-link"
              >
                Chi tiết sự kiện →
              </Link>
            </div>

            <h2 id="checkin-selected-event-heading" className="checkin-selected-title">
              {selectedEvent.title}
            </h2>

            <div className="checkin-window-grid">
              <div className="checkin-window-item">
                <span className="checkin-window-label">Thời gian diễn ra</span>
                <span className="checkin-window-value tabular-nums">
                  {formatDateRange(selectedEvent.starts_at, selectedEvent.ends_at)}
                </span>
              </div>
              <div className="checkin-window-item">
                <span className="checkin-window-label">Khung giờ mở check-in</span>
                <span className="checkin-window-value tabular-nums">
                  {windowBounds.opensAtIso && windowBounds.closesAtIso
                    ? `${formatEventDateTime(windowBounds.opensAtIso)} – ${formatEventDateTime(windowBounds.closesAtIso)}`
                    : '—'}
                </span>
              </div>
            </div>

            {availability.notice ? (
              <div
                className={`checkin-notice ${availability.hardBlocked ? 'checkin-notice-error' : 'checkin-notice-warning'}`}
                role="note"
              >
                <Info size={18} className="checkin-notice-icon" aria-hidden="true" />
                <div className="checkin-notice-body">{availability.notice}</div>
              </div>
            ) : null}
          </section>

          {/* Camera QR Scanner */}
          <section className="checkin-card" aria-labelledby="checkin-scanner-heading">
            <h2 id="checkin-scanner-heading" className="checkin-section-title">
              2. Quét mã QR bằng camera
            </h2>
            <QrScannerPanel
              key={selectedEvent.id}
              enabled={!availability.hardBlocked}
              onDecoded={(qrPayload) => {
                void submitCredential(selectedEvent.id, {
                  method: 'qr',
                  qr_payload: qrPayload,
                });
              }}
            />
          </section>

          {/* Manual ID Check-in Form */}
          <section className="checkin-card" aria-labelledby="checkin-manual-heading">
            <h2 id="checkin-manual-heading" className="checkin-section-title">
              3. Nhập thủ công
            </h2>

            <form className="checkin-manual-form" onSubmit={handleManualSubmit} noValidate>
              <div className="field">
                <label className="field-label" htmlFor="manual-ticket-id">
                  Mã vé (Ticket ID)
                </label>
                <div className="checkin-manual-row">
                  <input
                    ref={manualInputRef}
                    id="manual-ticket-id"
                    type="text"
                    className={`input checkin-code-input ${manualFieldError ? 'input-error' : ''}`}
                    placeholder="7A2F-9C10-BD63-E084-52AC"
                    maxLength={64}
                    autoComplete="off"
                    autoCorrect="off"
                    autoCapitalize="characters"
                    spellCheck={false}
                    disabled={availability.hardBlocked}
                    aria-invalid={Boolean(manualFieldError) || undefined}
                    aria-describedby={describedByIds || undefined}
                    value={manualInput}
                    onChange={(e) => {
                      setManualInput(e.target.value);
                      if (manualFieldError) setManualFieldError(null);
                    }}
                  />
                  <Button
                    type="submit"
                    variant="primary"
                    className="checkin-btn"
                    loading={submitting}
                    disabled={availability.hardBlocked}
                  >
                    Check-in
                  </Button>
                </div>
                <span id="manual-ticket-id-hint" className="field-hint">
                  Chấp nhận mã có hoặc không có dấu gạch ngang (20 ký tự 0-9, A-F). Nhấn Enter để gửi.
                </span>
                {manualFieldError ? (
                  <span id="manual-ticket-id-error" className="field-error" role="alert">
                    {manualFieldError}
                  </span>
                ) : null}
              </div>
            </form>
          </section>

          {/* Check-in Result */}
          <CheckInResult
            outcome={currentOutcome}
            submitting={submitting}
            onRetry={(credential: CheckInCredential) => {
              void submitCredential(selectedEvent.id, credential);
            }}
          />

          {/* Recent Attendance History */}
          <section className="checkin-card" aria-labelledby="checkin-history-heading">
            <div className="checkin-section-header">
              <h2 id="checkin-history-heading" className="checkin-section-title">
                Lịch sử điểm danh
              </h2>
              <Button
                variant="outline"
                className="checkin-btn-compact"
                loading={historyLoading}
                onClick={() => void fetchHistory(selectedEvent.id, historyPage, historyRoleFilter)}
              >
                <RefreshCw size={15} aria-hidden="true" />
                <span>Làm mới danh sách</span>
              </Button>
            </div>

            <div className="checkin-summary-grid">
              <div className="checkin-stat-box">
                <span className="checkin-stat-label">Tổng đã check-in</span>
                <span className="checkin-stat-value tabular-nums">
                  {history?.summary.checked_in_total ?? 0}
                </span>
              </div>
              <div className="checkin-stat-box">
                <span className="checkin-stat-label">Người tham dự</span>
                <span className="checkin-stat-value tabular-nums">
                  {history?.summary.checked_in_attendees ?? 0}
                </span>
              </div>
              <div className="checkin-stat-box">
                <span className="checkin-stat-label">Diễn giả</span>
                <span className="checkin-stat-value tabular-nums">
                  {history?.summary.checked_in_speakers ?? 0}
                </span>
              </div>
            </div>

            <div className="checkin-history-toolbar">
              <select
                aria-label="Lọc vai trò check-in"
                className="select checkin-control checkin-role-select"
                value={historyRoleFilter}
                onChange={(e) => {
                  setHistoryRoleFilter(e.target.value as 'all' | ViewerParticipationType);
                  setHistoryPage(1);
                }}
              >
                <option value="all">Tất cả vai trò</option>
                <option value="attendee">Người tham dự</option>
                <option value="speaker">Diễn giả</option>
              </select>
            </div>

            {historyError ? (
              <div className="checkin-notice checkin-notice-error" role="alert">
                <AlertCircle size={18} className="checkin-notice-icon" aria-hidden="true" />
                <div className="checkin-notice-body">{historyError}</div>
              </div>
            ) : null}

            {historyLoading && !history ? (
              <LoadingState label="Đang tải lịch sử điểm danh..." />
            ) : !history || history.data.length === 0 ? (
              <EmptyState
                title="Chưa có lượt check-in nào"
                description="Các lượt điểm danh thành công sẽ xuất hiện tại đây theo thời gian mới nhất."
              />
            ) : (
              <>
                <div className="checkin-history-list">
                  {history.data.map((item) => (
                    <div key={item.id} className="checkin-history-row">
                      <div className="checkin-history-main">
                        <div className="checkin-history-person">
                          <span className="checkin-history-name">{item.participant.name}</span>
                          <Badge tone="neutral">
                            {participationRoleLabel(item.participant.type)}
                          </Badge>
                        </div>
                        <div className="checkin-history-sub">
                          Mã vé:{' '}
                          <code className="checkin-result-code">
                            {formatTicketId(item.ticket_id)}
                          </code>
                        </div>
                      </div>
                      <div className="checkin-history-right tabular-nums">
                        <span>{formatEventDateTime(item.checked_in_at)}</span>
                        <span>
                          {item.method === 'qr' ? 'Mã QR' : 'Mã vé'} · {item.checked_in_by.name}
                        </span>
                      </div>
                    </div>
                  ))}
                </div>
                <Pagination meta={history.meta} onPageChange={setHistoryPage} />
              </>
            )}
          </section>
        </>
      ) : null}
    </>
  );
}
