import { Link } from 'react-router-dom';
import { Calendar, Mic, Ticket, Users } from 'lucide-react';
import { Badge, Card } from '../ui/Card';
import { Button } from '../ui/Button';
import {
  EXTRA_SLOT_PENDING_NOTICE,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
  WAITLIST_NOTICE,
} from '../../lib/format';
import type {
  EventView,
  RegistrationView,
  UserView,
  ViewerParticipationView,
} from '../../types/api';

interface EventParticipationSidebarProps {
  event: EventView;
  user: UserView | null;
  locationPathWithSearch: string;
  canExportIcs: boolean;
  downloadingIcs: boolean;
  isPublished: boolean;
  cancelWindowClosed: boolean;
  withdrawWindowClosed: boolean;
  speakerQuotaFull: boolean;
  canAttend: boolean;
  canJoinWaitlist: boolean;
  canSpeak: boolean;
  actionBusy: boolean;
  participation: ViewerParticipationView | null;
  hasConfirmedAttendee: boolean;
  confirmedEffectiveStatus: string;
  hasWaitlisted: boolean;
  waitlistEffectiveStatus: string;
  hasPendingAttendee: boolean;
  pendingEffectiveStatus: string;
  hasActiveSpeaker: boolean;
  lastClosedReg: RegistrationView | null;
  onDownloadIcs: () => void;
  onOpenApplyModal: (mode: 'apply' | 'waitlist') => void;
  onOpenCancelConfirm: () => void;
  onOpenParticipationCompare: () => void;
}

/** Renders the event detail sidebar with capacity stats, calendar export, and viewer participation actions. */
export function EventParticipationSidebar({
  event,
  user,
  locationPathWithSearch,
  canExportIcs,
  downloadingIcs,
  isPublished,
  cancelWindowClosed,
  withdrawWindowClosed,
  speakerQuotaFull,
  canAttend,
  canJoinWaitlist,
  canSpeak,
  actionBusy,
  participation,
  hasConfirmedAttendee,
  confirmedEffectiveStatus,
  hasWaitlisted,
  waitlistEffectiveStatus,
  hasPendingAttendee,
  pendingEffectiveStatus,
  hasActiveSpeaker,
  lastClosedReg,
  onDownloadIcs,
  onOpenApplyModal,
  onOpenCancelConfirm,
  onOpenParticipationCompare,
}: EventParticipationSidebarProps) {
  return (
    <aside className="flex flex-col gap-4">
      <Card>
        <h2 className="section-title">Tham gia sự kiện</h2>

        <div className="flex flex-col gap-2 text-sm text-muted tabular-nums">
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-2">
              <Users size={15} aria-hidden="true" />
              Số chỗ còn lại
            </span>
            <strong>
              {event.seats_remaining} / {event.capacity}
            </strong>
          </div>

          {event.registration_closes_at ? (
            <div className="flex items-center justify-between text-xs text-subtle">
              <span>Hạn đăng ký</span>
              <span>{formatEventDateTime(event.registration_closes_at)}</span>
            </div>
          ) : null}

          {event.cancellation_deadline ? (
            <div className="flex items-center justify-between text-xs text-subtle">
              <span>Hạn hủy đăng ký</span>
              <span>{formatEventDateTime(event.cancellation_deadline)}</span>
            </div>
          ) : null}

          {event.speaker_application_window.enabled ? (
            <div className="flex items-center justify-between text-xs text-subtle">
              <span>Hạn nộp đề xuất diễn giả</span>
              <span>
                {event.speaker_application_window.closes_at
                  ? formatEventDateTime(event.speaker_application_window.closes_at)
                  : 'Tới khi bắt đầu'}
              </span>
            </div>
          ) : null}
        </div>

        {canExportIcs ? (
          <div className="mt-4">
            <Button variant="outline" loading={downloadingIcs} onClick={onDownloadIcs}>
              <Calendar size={15} aria-hidden="true" />
              Thêm vào lịch (.ics)
            </Button>
          </div>
        ) : null}

        <hr className="divider" />

        {!user ? (
          isPublished ? (
            <div className="flex flex-col gap-2">
              <Link
                to="/login"
                state={{ from: locationPathWithSearch }}
                className="btn btn-primary"
              >
                Đăng nhập để đăng ký
              </Link>
              <p className="text-xs text-subtle m-0">
                Bạn cần đăng nhập để nộp đơn tham dự hoặc gửi đề xuất diễn giả.
              </p>
            </div>
          ) : (
            <p className="text-sm text-subtle m-0">Sự kiện hiện không mở đăng ký.</p>
          )
        ) : hasConfirmedAttendee ? (
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone={registrationStatusBadgeTone(confirmedEffectiveStatus)}>
                <Ticket size={13} aria-hidden="true" />
                {registrationStatusLabel(confirmedEffectiveStatus, 'registered')}
              </Badge>
              {confirmedEffectiveStatus !== 'registered' ? (
                <Badge tone="ink">Đã xác nhận tham dự</Badge>
              ) : null}
            </div>
            <p className="text-xs text-subtle m-0">
              Mỗi người dùng chỉ tham gia với 1 vai trò (Người tham dự hoặc Diễn giả) cho mỗi sự kiện.
            </p>
            {isPublished && !cancelWindowClosed ? (
              <Button variant="destructive-outline" onClick={onOpenCancelConfirm}>
                Hủy đăng ký tham dự
              </Button>
            ) : (
              <span className="text-xs text-subtle">
                Đã quá hạn hủy đăng ký hoặc sự kiện không còn mở.
              </span>
            )}
            <Link to="/me/participations" className="btn btn-secondary">
              Xem vé trong Tham gia của tôi
            </Link>
          </div>
        ) : hasWaitlisted ? (
          <div className="flex flex-col gap-3">
            <span role="status" aria-live="polite">
              <Badge tone={registrationStatusBadgeTone(waitlistEffectiveStatus)}>
                <Ticket size={13} aria-hidden="true" />
                {registrationStatusLabel(waitlistEffectiveStatus, 'waitlisted')}
                {waitlistEffectiveStatus === 'waitlisted' && participation?.waitlist_position
                  ? ` · vị trí #${participation.waitlist_position}`
                  : ''}
              </Badge>
            </span>
            <p className="text-xs text-subtle m-0">
              {waitlistEffectiveStatus === 'waitlist_expired'
                ? 'Sự kiện đã bắt đầu khi bạn vẫn đang trong danh sách chờ.'
                : waitlistEffectiveStatus === 'event_completed'
                  ? 'Sự kiện đã kết thúc khi bạn vẫn đang trong danh sách chờ.'
                  : waitlistEffectiveStatus === 'event_cancelled'
                    ? 'Sự kiện đã bị hủy — danh sách chờ không còn hiệu lực.'
                    : WAITLIST_NOTICE}
            </p>
            <Link to="/me/participations" className="btn btn-secondary">
              Xem trong Tham gia của tôi
            </Link>
            {isPublished && !withdrawWindowClosed && waitlistEffectiveStatus === 'waitlisted' ? (
              <Button variant="destructive-outline" onClick={onOpenCancelConfirm}>
                Rời danh sách chờ
              </Button>
            ) : null}
          </div>
        ) : hasPendingAttendee ? (
          <div className="flex flex-col gap-3">
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone={registrationStatusBadgeTone(pendingEffectiveStatus)}>
                <Ticket size={13} aria-hidden="true" />
                {registrationStatusLabel(pendingEffectiveStatus, 'pending')}
              </Badge>
              {pendingEffectiveStatus === 'pending' &&
              Boolean(
                (
                  participation as
                    | (ViewerParticipationView & { has_targeted_extra_slot?: boolean })
                    | null
                )?.has_targeted_extra_slot,
              ) ? (
                <Badge tone="outline">Chờ duyệt suất bổ sung</Badge>
              ) : null}
            </div>
            <p className="text-xs text-subtle m-0">
              {pendingEffectiveStatus === 'application_expired'
                ? 'Sự kiện đã bắt đầu khi đơn vẫn đang chờ duyệt nên không thể phê duyệt hoặc rút đơn.'
                : pendingEffectiveStatus === 'event_cancelled'
                  ? 'Sự kiện đã bị hủy — đơn đang chờ duyệt không còn hiệu lực xét duyệt.'
                  : pendingEffectiveStatus === 'event_completed'
                    ? 'Sự kiện đã kết thúc khi đơn vẫn đang chờ duyệt.'
                    : (
                          participation as
                            | (ViewerParticipationView & { has_targeted_extra_slot?: boolean })
                            | null
                        )?.has_targeted_extra_slot
                      ? EXTRA_SLOT_PENDING_NOTICE
                      : 'Đơn đăng ký của bạn đang chờ Admin xét duyệt. Suất tham dự chưa được giữ — chưa phải vé tham dự chính thức.'}
            </p>
            <Link to="/me/participations" className="btn btn-secondary">
              Xem đơn của tôi
            </Link>
            {isPublished && !withdrawWindowClosed ? (
              <Button variant="destructive-outline" onClick={onOpenCancelConfirm}>
                Rút đơn đăng ký
              </Button>
            ) : null}
            {event.speaker_application_window.enabled ? (
              <div className="flex flex-col gap-1 pt-2 border-top-hairline">
                <Button variant="outline" disabled>
                  <Mic size={15} />
                  Đăng ký làm diễn giả
                </Button>
                <span className="text-xs text-subtle">
                  Bạn đang có đơn tham dự chờ duyệt — hãy rút đơn trước nếu muốn nộp đề xuất diễn giả.
                </span>
              </div>
            ) : null}
          </div>
        ) : hasActiveSpeaker && participation ? (
          <div className="flex flex-col gap-3">
            <Badge tone={submissionStatusBadgeTone(participation.status)}>
              <Mic size={13} aria-hidden="true" />
              Diễn giả: {submissionStatusLabel(participation.status)}
            </Badge>
            <p className="text-xs text-subtle m-0">
              Bạn đã gửi đề xuất diễn giả cho sự kiện này nên không cần đăng ký tham dự.
            </p>
            {participation.submission_id ? (
              <Link
                to={`/me/submissions/${participation.submission_id}`}
                className="btn btn-primary"
              >
                Xem / Quản lý đề xuất &amp; Slide
              </Link>
            ) : null}
          </div>
        ) : !isPublished ? (
          <p className="text-sm text-subtle m-0">Sự kiện hiện không ở trạng thái mở đăng ký.</p>
        ) : (
          <div className="flex flex-col gap-3">
            {lastClosedReg ? (
              <div className="flex flex-col gap-1">
                <div>
                  <Badge tone={registrationStatusBadgeTone(lastClosedReg.status)}>
                    {registrationStatusLabel(lastClosedReg.status, lastClosedReg.status)}
                  </Badge>
                </div>
                <p className="text-xs text-subtle m-0">
                  {lastClosedReg.status === 'rejected'
                    ? 'Đơn trước đây đã bị từ chối. Bạn có thể xem phản hồi ở Tham gia của tôi hoặc nộp đơn mới để được xét duyệt lại.'
                    : 'Bạn đã hủy/rút đơn trước đó. Nộp đơn lại sẽ tạo đơn mới và cần Admin xét duyệt.'}
                </p>
              </div>
            ) : null}

            {canAttend ? (
              <Button loading={actionBusy} onClick={() => onOpenApplyModal('apply')}>
                <Ticket size={15} />
                {lastClosedReg ? 'Nộp đơn lại' : 'Đăng ký tham dự'}
              </Button>
            ) : canJoinWaitlist ? (
              <div className="flex flex-col gap-1">
                <Button loading={actionBusy} onClick={() => onOpenApplyModal('waitlist')}>
                  <Ticket size={15} />
                  Tham gia danh sách chờ
                </Button>
                <span className="text-xs text-subtle">{WAITLIST_NOTICE}</span>
              </div>
            ) : (
              <Button disabled>
                {event.seats_remaining <= 0 ? 'Sự kiện đã hết chỗ' : 'Đã đóng đăng ký tham dự'}
              </Button>
            )}

            {event.speaker_application_window.enabled ? (
              canSpeak ? (
                <Link to={`/events/${event.id}/apply`} className="btn btn-outline">
                  <Mic size={15} />
                  Đăng ký làm diễn giả
                </Link>
              ) : (
                <Button variant="outline" disabled>
                  {speakerQuotaFull ? 'Đã đủ diễn giả' : 'Đã đóng nhận đề xuất diễn giả'}
                </Button>
              )
            ) : null}

            {canAttend && canSpeak ? (
              <button
                type="button"
                className="text-xs text-subtle btn-link-inline"
                onClick={onOpenParticipationCompare}
              >
                Phân vân giữa Tham dự và Diễn giả? Xem so sánh vai trò
              </button>
            ) : null}
          </div>
        )}
      </Card>
    </aside>
  );
}
