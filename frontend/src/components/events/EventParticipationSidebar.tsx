import { Link } from 'react-router-dom';
import { Calendar, Mic, Ticket } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button, buttonVariants } from '../ui/Button';
import { Badge } from '../ui/Card';
import { EventActionCard } from './EventActionCard';
import { cn } from '../../lib/utils';
import {
  EXTRA_SLOT_PENDING_NOTICE,
  registrationStatusBadgeTone,
  registrationStatusLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
  WAITLIST_NOTICE,
} from '../../lib/format';
import type { EventView, RegistrationView, UserView, ViewerParticipationView } from '../../types/api';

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

export function EventParticipationSidebar(props: EventParticipationSidebarProps) {
  const {
    event, user, locationPathWithSearch, canExportIcs, downloadingIcs, isPublished,
    cancelWindowClosed, withdrawWindowClosed, speakerQuotaFull, canAttend, canJoinWaitlist,
    canSpeak, actionBusy, participation, hasConfirmedAttendee, confirmedEffectiveStatus,
    hasWaitlisted, waitlistEffectiveStatus, hasPendingAttendee, pendingEffectiveStatus,
    hasActiveSpeaker, lastClosedReg, onDownloadIcs, onOpenApplyModal, onOpenCancelConfirm,
    onOpenParticipationCompare,
  } = props;

  const disabledAction = (label: string, reason: string) => (
    <div className="flex flex-col gap-2">
      <Button disabled aria-disabled="true">{label}</Button>
      <p className="m-0 text-sm text-text-muted">{reason}</p>
    </div>
  );

  const renderActions = () => {
    if (!user) {
      return isPublished ? (
        <div className="flex flex-col gap-2">
          <Link
            to="/login"
            state={{ from: locationPathWithSearch }}
            className={cn(buttonVariants({ variant: 'primary' }), 'min-h-11')}
          >
            Đăng nhập để đăng ký
          </Link>
          <p className="m-0 text-sm text-text-muted">Bạn cần đăng nhập trước khi đăng ký.</p>
        </div>
      ) : disabledAction('Đã đóng', 'Sự kiện hiện không mở đăng ký.');
    }

    if (hasConfirmedAttendee) {
      return (
        <div className="flex flex-col gap-3">
          <Badge tone={registrationStatusBadgeTone(confirmedEffectiveStatus)}>
            <Ticket className="size-3" aria-hidden="true" />
            {registrationStatusLabel(confirmedEffectiveStatus, 'registered')}
          </Badge>
          <Link to="/me/participations" className={cn(buttonVariants({ variant: 'primary' }), 'min-h-11')}>
            Mở vé QR
          </Link>
          {isPublished && !cancelWindowClosed ? (
            <Button variant="destructive-outline" onClick={onOpenCancelConfirm}>Hủy đăng ký tham dự</Button>
          ) : <p className="m-0 text-sm text-text-muted">Đã quá hạn hủy đăng ký.</p>}
        </div>
      );
    }

    if (hasWaitlisted) {
      return (
        <div className="flex flex-col gap-3">
          <Badge tone={registrationStatusBadgeTone(waitlistEffectiveStatus)}>
            {registrationStatusLabel(waitlistEffectiveStatus, 'waitlisted')}
          </Badge>
          <p className="m-0 text-sm font-medium text-text-strong" role="status">
            Bạn đang ở vị trí {participation?.waitlist_position ?? '—'} trong danh sách chờ
          </p>
          <p className="m-0 text-sm text-text-muted">{WAITLIST_NOTICE}</p>
          {isPublished && !withdrawWindowClosed && waitlistEffectiveStatus === 'waitlisted' ? (
            <Button variant="outline" onClick={onOpenCancelConfirm}>Rời danh sách chờ</Button>
          ) : null}
        </div>
      );
    }

    if (hasPendingAttendee) {
      return (
        <div className="flex flex-col gap-3">
          <Badge tone={registrationStatusBadgeTone(pendingEffectiveStatus)}>
            {registrationStatusLabel(pendingEffectiveStatus, 'pending')}
          </Badge>
          {participation?.has_targeted_extra_slot ? <Badge tone="outline">Chờ duyệt suất bổ sung</Badge> : null}
          {disabledAction(
            'Đang chờ duyệt',
            pendingEffectiveStatus === 'event_cancelled'
              ? 'Sự kiện đã bị hủy — đơn đang chờ duyệt không còn hiệu lực xét duyệt.'
              : participation?.has_targeted_extra_slot
                ? EXTRA_SLOT_PENDING_NOTICE
                : 'Đơn đăng ký của bạn đang chờ Admin xét duyệt. Suất tham dự chưa được giữ — chưa phải vé tham dự chính thức.',
          )}
          {isPublished && !withdrawWindowClosed ? (
            <Button variant="outline" onClick={onOpenCancelConfirm}>Rút đơn đăng ký</Button>
          ) : null}
        </div>
      );
    }

    if (hasActiveSpeaker && participation) {
      const speakerLabel = participation.status === 'pending'
        ? 'Bài nộp đang chờ duyệt'
        : participation.status === 'revision_requested'
          ? 'Chỉnh sửa bài nộp'
          : participation.status === 'approved'
            ? 'Mở vé QR'
            : participation.status === 'rejected'
              ? 'Xem phản hồi'
              : submissionStatusLabel(participation.status);
      return (
        <div className="flex flex-col gap-3">
          <Badge tone={submissionStatusBadgeTone(participation.status)}><Mic className="size-3" aria-hidden="true" />Diễn giả: {submissionStatusLabel(participation.status)}</Badge>
          {participation.submission_id ? (
            <Link to={`/me/submissions/${participation.submission_id}`} className={cn(buttonVariants({ variant: 'primary' }), 'min-h-11')}>
              {speakerLabel}
            </Link>
          ) : disabledAction(speakerLabel, 'Không tìm thấy mã bài nộp để mở chi tiết.')}
        </div>
      );
    }

    if (!isPublished || event.status === 'cancelled' || event.status === 'completed') {
      return disabledAction(
        event.status === 'cancelled' ? 'Sự kiện đã hủy' : event.status === 'completed' ? 'Sự kiện đã kết thúc' : 'Đã đóng',
        event.status === 'cancelled' ? 'Ban tổ chức đã hủy sự kiện này.' : 'Sự kiện không còn nhận đăng ký.',
      );
    }

    return (
      <div className="flex flex-col gap-3">
        {lastClosedReg ? (
          <Alert tone={lastClosedReg.status === 'rejected' ? 'destructive' : 'info'}>
            {lastClosedReg.status === 'rejected' ? 'Đơn trước đây đã bị từ chối. Bạn có thể nộp đơn mới.' : 'Bạn đã hủy đơn trước đó.'}
          </Alert>
        ) : null}
        {canAttend ? (
          <Button className="min-h-11" loading={actionBusy} onClick={() => onOpenApplyModal('apply')}>
            {lastClosedReg ? 'Nộp đơn lại' : 'Đăng ký'}
          </Button>
        ) : canJoinWaitlist ? (
          <Button className="min-h-11" loading={actionBusy} onClick={() => onOpenApplyModal('waitlist')}>
            Tham gia danh sách chờ
          </Button>
        ) : disabledAction(event.seats_remaining <= 0 ? 'Đã đóng' : 'Đã đóng đăng ký', event.seats_remaining <= 0 ? 'Sự kiện đã đủ chỗ.' : 'Cổng đăng ký đã đóng.')}
        {canSpeak ? (
          <Link to={`/events/${event.id}/apply`} className={cn(buttonVariants({ variant: 'outline' }), 'min-h-11')}>
            Nộp bài Speaker
          </Link>
        ) : event.speaker_application_window.enabled ? (
          <div className="flex flex-col gap-2">
            <Button variant="outline" disabled aria-disabled="true">{speakerQuotaFull ? 'Đã đủ diễn giả' : 'Đã đóng nhận bài'}</Button>
            <p className="m-0 text-sm text-text-muted">Đợt nhận đề xuất đã đóng.</p>
          </div>
        ) : null}
        {canAttend && canSpeak ? (
          <Button variant="outline" size="sm" onClick={onOpenParticipationCompare}>So sánh hai vai trò</Button>
        ) : null}
      </div>
    );
  };

  return (
    <aside className="md:sticky md:top-[calc(var(--layout-header-height)+var(--spacing-7))]">
      <EventActionCard event={event}>
        {renderActions()}
        {canExportIcs ? (
          <Button variant="outline" loading={downloadingIcs} onClick={onDownloadIcs}>
            <Calendar className="size-ext-16" aria-hidden="true" />Thêm vào lịch (.ics)
          </Button>
        ) : null}
      </EventActionCard>
    </aside>
  );
}
