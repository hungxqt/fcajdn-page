import { Share2, Trash2 } from 'lucide-react';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge, Card } from '../../../components/ui/Card';
import { TextInput } from '../../../components/ui/FormFields';
import { formatDateRange } from '../../../lib/format';
import type { SubmissionDetailController } from './useSubmissionDetailPage';
import type { SubmissionDetailDerived } from './derived';

export function SubmissionSchedulePanel({
  controller: c,
  derived: d,
}: {
  controller: SubmissionDetailController;
  derived: SubmissionDetailDerived;
}) {
  const { submission, eventTimezone, eventStartsAt, eventEndsAt, handleSaveSchedule, sessionStartsAt,
    setSessionStartsAt, sessionEndsAt, setSessionEndsAt, sessionRoom, setSessionRoom, displayOrderStr,
    setDisplayOrderStr, scheduleFieldErrors, savingSchedule, handleClearScheduleSlot,
    savingSlideApproval, handleToggleAdminSlideApproval, markScheduleEdited } = c;
  const {
    canClearSlot,
    speakerOptIn,
    adminSlideApproved,
    hasActiveFile,
    canApproveSlides,
    isEventPublished,
    isSelfSubmission,
  } = d;
  if (!submission) return null;
  return (
    <>
    {submission.status === 'approved' ? (
      <Card id="schedule">
        <h2 className="section-title">Lịch trình phiên &amp; Chia sẻ tài liệu</h2>
        <p className="text-sm text-subtle m-0">
          Xếp khung giờ và phòng trình bày trên chương trình sự kiện công khai.
          {eventStartsAt && eventEndsAt ? (
            <>
              {' '}
              Khung thời gian sự kiện: <strong>{formatDateRange(eventStartsAt, eventEndsAt)}</strong>{' '}
              (múi giờ nhập liệu: <strong>{eventTimezone}</strong>).
            </>
          ) : (
            <>
              {' '}
              Múi giờ nhập liệu: <strong>{eventTimezone}</strong>.
            </>
          )}
        </p>

        <form className="form-stack mt-4" onSubmit={handleSaveSchedule} noValidate>
          <div className="grid-2">
            <TextInput
              id="session-starts-at"
              type="datetime-local"
              step="any"
              label="Giờ bắt đầu phiên"
              disabled={!isEventPublished || savingSchedule}
              value={sessionStartsAt}
              onChange={(e) => {
                setSessionStartsAt(e.target.value);
                markScheduleEdited();
              }}
              error={scheduleFieldErrors.session_starts_at}
            />

            <TextInput
              id="session-ends-at"
              type="datetime-local"
              step="any"
              label="Giờ kết thúc phiên"
              disabled={!isEventPublished || savingSchedule}
              value={sessionEndsAt}
              onChange={(e) => {
                setSessionEndsAt(e.target.value);
                markScheduleEdited();
              }}
              error={scheduleFieldErrors.session_ends_at}
            />
          </div>

          <div className="grid-2">
            <TextInput
              id="session-room"
              label="Phòng / Sân khấu (tùy chọn)"
              maxLength={120}
              placeholder="VD: Hội trường A"
              disabled={!isEventPublished || savingSchedule}
              value={sessionRoom}
              onChange={(e) => {
                setSessionRoom(e.target.value);
                markScheduleEdited();
              }}
              error={scheduleFieldErrors.session_room}
            />

            <TextInput
              id="session-display-order"
              type="number"
              min={0}
              max={10000}
              label="Thứ tự hiển thị"
              disabled={!isEventPublished || savingSchedule}
              value={displayOrderStr}
              onChange={(e) => {
                setDisplayOrderStr(e.target.value);
                markScheduleEdited();
              }}
              error={scheduleFieldErrors.display_order}
              hint="Từ 0 đến 10000 (sắp xếp các phiên trùng giờ hoặc chưa xếp giờ)."
            />
          </div>

          <div className="flex items-center gap-2 flex-wrap">
            <Button
              type="submit"
              disabled={!isEventPublished || savingSchedule}
              loading={savingSchedule}
            >
              Lưu lịch phiên
            </Button>
            <Button
              type="button"
              variant="outline"
              disabled={!canClearSlot}
              onClick={handleClearScheduleSlot}
            >
              <Trash2 size={14} aria-hidden="true" />
              Xóa khung giờ
            </Button>
          </div>
        </form>

        <hr className="divider" />

        <div>
          <h3 className="section-title mb-1">Phê duyệt chia sẻ slide cho người tham dự</h3>
          <p className="text-sm text-subtle m-0">
            Cần cả diễn giả đồng ý và một Quản trị viên khác tác giả kiểm tra, phê duyệt tệp đang
            hoạt động trước khi người tham dự đã xác nhận có thể tải xuống.
          </p>

          <div className="slide-gates-grid mt-3">
            <div className="slide-gate-box">
              <span className="text-xs font-semibold text-subtle uppercase">
                Tùy chọn của diễn giả
              </span>
              <div>
                <Badge tone={speakerOptIn ? 'ink' : 'neutral'}>
                  {speakerOptIn
                    ? 'Diễn giả đã đồng ý chia sẻ slide'
                    : 'Diễn giả chưa bật chia sẻ slide'}
                </Badge>
              </div>
            </div>

            <div className="slide-gate-box">
              <span className="text-xs font-semibold text-subtle uppercase">
                Phê duyệt của Quản trị viên
              </span>
              <div>
                <Badge tone={adminSlideApproved ? 'ink' : 'outline'}>
                  {adminSlideApproved
                    ? 'Đã phê duyệt chia sẻ tệp'
                    : 'Chưa phê duyệt chia sẻ tệp'}
                </Badge>
              </div>
            </div>
          </div>

          {isSelfSubmission && !adminSlideApproved ? (
            <Alert tone="warning" className="mt-3">
              Bạn là tác giả của đề xuất này nên không thể tự phê duyệt chia sẻ slide. Vui lòng
              nhờ một Quản trị viên khác kiểm tra tệp và phê duyệt.
            </Alert>
          ) : !hasActiveFile && !adminSlideApproved ? (
            <p className="text-xs text-subtle mt-3 m-0">
              Cần có tệp slide đang hoạt động trên đề xuất này trước khi phê duyệt chia sẻ.
            </p>
          ) : null}

          <div className="mt-4">
            {adminSlideApproved ? (
              <Button
                variant="destructive-outline"
                size="sm"
                disabled={!isEventPublished || savingSlideApproval}
                loading={savingSlideApproval}
                onClick={() => handleToggleAdminSlideApproval(false)}
              >
                Thu hồi phê duyệt chia sẻ
              </Button>
            ) : (
              <Button
                variant="outline"
                size="sm"
                disabled={!canApproveSlides}
                loading={savingSlideApproval}
                onClick={() => handleToggleAdminSlideApproval(true)}
              >
                <Share2 size={14} aria-hidden="true" />
                Phê duyệt chia sẻ slide
              </Button>
            )}
          </div>
        </div>
      </Card>
    ) : null}
    </>
  );
}
