import { AlertCircle, Search } from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { Pagination } from '../../../components/ui/Pagination';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange } from '../../../lib/format';
import type { EventStatus } from '../../../types/api';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function EventChooser({ model }: { model: AdminCheckInModel }) {
  const { selectedEvent, selectedEventId, chooserOpen, setChooserOpen, searchInput, setSearchInput, statusFilter,
    setStatusFilter, eventsResult, eventsLoading, eventsError, setEventsPage, handleSelectEvent } = model;
  return (
<>
      {/* 1. Event Chooser */}
      <section className="checkin-card" aria-labelledby="checkin-event-chooser-heading">
        <div className="checkin-section-header">
          <h2 id="checkin-event-chooser-heading" className="checkin-section-title">
            1. Sự kiện
          </h2>
          {selectedEvent ? (
            <Button
              variant="secondary"
              className="checkin-btn-compact"
              onClick={() => setChooserOpen((prev) => !prev)}
            >
              {chooserOpen ? 'Thu gọn danh sách' : 'Đổi sự kiện'}
            </Button>
          ) : null}
        </div>

        {chooserOpen ? (
          <>
            <div className="checkin-chooser-filters">
              <div className="checkin-search-wrap">
                <Search size={16} className="checkin-search-icon" aria-hidden="true" />
                <input
                  type="search"
                  aria-label="Tìm kiếm sự kiện check-in"
                  className="input checkin-control checkin-search-input"
                  placeholder="Tìm theo tên sự kiện..."
                  value={searchInput}
                  onChange={(e) => setSearchInput(e.target.value)}
                />
              </div>

              <select
                aria-label="Lọc trạng thái sự kiện"
                className="select checkin-control"
                value={statusFilter}
                onChange={(e) => {
                  setStatusFilter(e.target.value as EventStatus | 'all');
                  setEventsPage(1);
                }}
              >
                <option value="all">Tất cả trạng thái</option>
                <option value="published">Đang mở</option>
                <option value="completed">Đã kết thúc</option>
                <option value="cancelled">Đã hủy</option>
                <option value="draft">Bản nháp</option>
              </select>
            </div>

            {eventsError ? (
              <div className="checkin-notice checkin-notice-error" role="alert">
                <AlertCircle size={18} className="checkin-notice-icon" aria-hidden="true" />
                <div className="checkin-notice-body">{eventsError}</div>
              </div>
            ) : null}

            {eventsLoading && !eventsResult ? (
              <LoadingState label="Đang tải danh sách sự kiện..." />
            ) : !eventsResult || eventsResult.data.length === 0 ? (
              <EmptyState
                title="Không tìm thấy sự kiện phù hợp"
                description="Thử từ khóa khác hoặc điều chỉnh bộ lọc trạng thái sự kiện."
              />
            ) : (
              <>
                <div className="checkin-event-list">
                  {eventsResult.data.map((ev) => {
                    const isSelected = ev.id === selectedEventId;
                    return (
                      <button
                        key={ev.id}
                        type="button"
                        aria-label={`Chọn ${ev.title}`}
                        aria-pressed={isSelected}
                        className={`checkin-event-option ${isSelected ? 'selected' : ''}`}
                        onClick={() => handleSelectEvent(ev.id)}
                      >
                        <div className="checkin-event-option-info">
                          <span className="checkin-event-option-title">{ev.title}</span>
                          <span className="checkin-event-option-meta tabular-nums">
                            {formatDateRange(ev.starts_at, ev.ends_at)}
                          </span>
                        </div>
                        <Badge tone={eventStatusBadgeTone(ev.status)}>
                          {eventStatusLabel(ev.status)}
                        </Badge>
                      </button>
                    );
                  })}
                </div>
                <Pagination meta={eventsResult.meta} onPageChange={setEventsPage} />
              </>
            )}
          </>
        ) : null}
      </section>
</>
  );
}
