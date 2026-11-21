import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { SelectField, TextInput } from '../../../components/ui/FormFields';
import { PROMOTION_NOTICE } from '../../../lib/format';
import type { WaitlistController } from './useWaitlistPage';

export function WaitlistFilters({ controller: c }: { controller: WaitlistController; }) {
  const {
    eventId, lifecycle, sourceType, applicantStatus, searchDraft, setSearchDraft, sort, setParam,
    filteredEventSample, filteredEventExpired, batchCount, setBatchCount, promoteNext, busyId,
    filteredEventLockedExplain,
  } = c;
  return (
    <>
      <div>
        <h1 className="page-title">Danh sách chờ</h1>
        <p className="page-subtitle">
          Thứ tự FIFO theo thời điểm vào danh sách chờ. {PROMOTION_NOTICE}
        </p>
      </div>

      <Card>
        <form
          className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3 [&_[data-slot=input]]:min-h-control-lg [&_[data-slot=native-select]]:min-h-control-lg"
          onSubmit={(e) => {
            e.preventDefault();
            setParam('q', searchDraft.trim());
          }}
        >
          <TextInput
            id="waitlist-event"
            label="Mã sự kiện (event_id)"
            value={eventId}
            onChange={(e) => setParam('event_id', e.target.value.trim())}
            placeholder="UUID sự kiện"
          />
          <SelectField
            id="waitlist-lifecycle"
            label="Vòng đời sự kiện"
            value={lifecycle}
            onChange={(e) =>
              setParam('lifecycle', e.target.value === 'all' ? '' : e.target.value)
            }
          >
            <option value="all">Tất cả</option>
            <option value="active">Đang mở xử lý</option>
            <option value="expired">Đã qua giờ / Đã đóng</option>
          </SelectField>
          <SelectField
            id="waitlist-source"
            label="Nguồn"
            value={sourceType}
            onChange={(e) => setParam('source_type', e.target.value)}
          >
            <option value="">Tất cả</option>
            <option value="direct">Đăng ký trực tiếp</option>
            <option value="speaker_fallback">Dự phòng từ đơn trình bày</option>
          </SelectField>
          <SelectField
            id="waitlist-applicant-status"
            label="Tài khoản"
            value={applicantStatus}
            onChange={(e) => setParam('applicant_status', e.target.value)}
          >
            <option value="">Tất cả</option>
            <option value="active">Đang hoạt động</option>
            <option value="suspended">Bị tạm khóa</option>
            <option value="deactivated">Đã đóng</option>
          </SelectField>
          <TextInput
            id="waitlist-q"
            label="Tìm theo tên, email hoặc sự kiện"
            type="search"
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            placeholder="Tìm theo tên, email hoặc sự kiện..."
            value={searchDraft}
            maxLength={100}
            onChange={(e) => setSearchDraft(e.target.value)}
          />
          <SelectField
            id="waitlist-sort"
            label="Sắp xếp"
            value={sort}
            onChange={(e) => setParam('sort', e.target.value)}
          >
            <option value="waitlisted_at">Vào sớm nhất trước (FIFO)</option>
            <option value="-waitlisted_at">Vào gần nhất trước</option>
          </SelectField>
          <div className="ui-flex ui-items-end">
            <Button type="submit" size="lg" variant="secondary">
              Lọc
            </Button>
          </div>
        </form>

        {eventId ? (
          <div className="mt-4 flex flex-col gap-2">
            {filteredEventSample ? (
              <div className="text-xs text-muted pill-balance-row tabular-nums">
                <span>
                  Sự kiện: <strong>{filteredEventSample.event_title}</strong>
                </span>
                <span>
                  · Ghế thường: {filteredEventSample.event_registered_count}/
                  {filteredEventSample.event_capacity} (còn {filteredEventSample.seats_remaining}{' '}
                  chỗ)
                </span>
                {filteredEventSample.open_general_review_slots !== undefined ? (
                  <span>
                    · Slot xem xét chung trống:{' '}
                    <strong>{filteredEventSample.open_general_review_slots}</strong>
                  </span>
                ) : null}
                {(filteredEventSample.allocated_extra_count ?? 0) > 0 ? (
                  <Badge tone="outline">
                    {filteredEventSample.allocated_extra_count} suất bổ sung đang mở
                  </Badge>
                ) : null}
                {!filteredEventExpired && (filteredEventSample.stalled_pending_count ?? 0) > 0 ? (
                  <Badge tone="destructive">
                    {filteredEventSample.stalled_pending_count} đơn chờ duyệt quá hạn
                  </Badge>
                ) : null}
              </div>
            ) : null}
            <form className="flex items-end gap-2 flex-wrap" onSubmit={promoteNext}>
              <TextInput
                id="waitlist-batch-count"
                label="Chuyển N người đầu danh sách sang chờ duyệt"
                type="number"
                min={1}
                max={50}
                disabled={filteredEventExpired}
                value={batchCount}
                onChange={(e) => setBatchCount(e.target.value)}
              />
              <Button
                type="submit"
                loading={busyId === 'batch'}
                disabled={busyId !== null || filteredEventExpired}
              >
                Chuyển theo FIFO
              </Button>
            </form>
            {filteredEventLockedExplain ? (
              <p className="text-xs text-subtle m-0">{filteredEventLockedExplain}</p>
            ) : null}
          </div>
        ) : (
          <p className="text-xs text-subtle mt-3 mb-0">
            Chọn một sự kiện (event_id) để chuyển hàng loạt theo FIFO. Bạn cũng có thể tích chọn các
            ứng viên cùng sự kiện bên dưới để cấp suất bổ sung đích danh.
          </p>
        )}
      </Card>
    </>
  );
}
