import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { Calendar, ExternalLink, MapPin, Mic, Shield, Ticket, Users } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { LoadingState } from '../../components/ui/Feedback';
import { Modal } from '../../components/ui/Modal';
import { ProgramTab } from '../../components/events/ProgramTab';
import { ParticipationModal } from '../../components/events/ParticipationModal';
import { RegistrationApplicationModal } from '../../components/events/RegistrationApplicationModal';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveRegistrationStatus,
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
  formatEventDateTime,
  formatLocationLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
  WAITLIST_NOTICE,
} from '../../lib/format';
import type {
  EventView,
  ListResponse,
  PublicProgramItemView,
  RegistrationView,
} from '../../types/api';

export function EventDetailPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const { user } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();

  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [activeTab, setActiveTab] = useState<'overview' | 'program'>('overview');
  const [programPage, setProgramPage] = useState(1);
  const [program, setProgram] = useState<ListResponse<PublicProgramItemView> | null>(null);
  const [programLoading, setProgramLoading] = useState(false);
  const [programError, setProgramError] = useState<string | null>(null);

  const [actionBusy, setActionBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [participationModalOpen, setParticipationModalOpen] = useState(false);
  const [applyModalOpen, setApplyModalOpen] = useState(false);
  const [applyMode, setApplyMode] = useState<'apply' | 'waitlist'>('apply');
  const [applyNotice, setApplyNotice] = useState<string | null>(null);
  const [applyFormError, setApplyFormError] = useState<string | null>(null);
  const [applyFieldErrors, setApplyFieldErrors] = useState<Record<string, string>>({});
  const [cancelConfirmOpen, setCancelConfirmOpen] = useState(false);
  const [lastClosedReg, setLastClosedReg] = useState<RegistrationView | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const loadReqIdRef = useRef(0);

  const loadEvent = useCallback(async () => {
    if (!eventId) return;
    const reqId = ++loadReqIdRef.current;
    await Promise.resolve();
    if (reqId !== loadReqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    setLastClosedReg(null);
    try {
      const ev = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
      if (reqId !== loadReqIdRef.current) return;
      setEvent(ev);
      setNowMs(Date.now());
      if (user && !ev.viewer?.participation) {
        apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
          query: {
            event_id: ev.id,
            sort: '-applied_at',
            page: 1,
            page_size: 1,
          },
        })
          .then((res) => {
            if (reqId !== loadReqIdRef.current) return;
            const latest = res.data[0] ?? null;
            if (latest && (latest.status === 'rejected' || latest.status === 'cancelled')) {
              setLastClosedReg(latest);
            } else {
              setLastClosedReg(null);
            }
          })
          .catch(() => {
            if (reqId !== loadReqIdRef.current) return;
            setLastClosedReg(null);
          });
      }
    } catch (err) {
      if (reqId !== loadReqIdRef.current) return;
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === loadReqIdRef.current) {
        setLoading(false);
      }
    }
  }, [eventId, user]);

  const loadProgram = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setProgramLoading(true);
    setProgramError(null);
    try {
      const res = await apiFetch<ListResponse<PublicProgramItemView>>(
        `/api/v1/events/${encodeURIComponent(eventId)}/program`,
        { query: { page: programPage, page_size: 20 } },
      );
      setProgram(res);
    } catch (err) {
      setProgramError(getFriendlyErrorMessage(err));
    } finally {
      setProgramLoading(false);
    }
  }, [eventId, programPage]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEvent();
    });
    return () => {
      active = false;
    };
  }, [loadEvent]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadProgram();
    });
    return () => {
      active = false;
    };
  }, [loadProgram]);

  const openApplyModal = (mode: 'apply' | 'waitlist' = 'apply') => {
    setApplyMode(mode);
    setApplyNotice(null);
    setParticipationModalOpen(false);
    setApplyFormError(null);
    setApplyFieldErrors({});
    setActionError(null);
    setActionSuccess(null);
    setApplyModalOpen(true);
  };

  const handleApplyAttendee = async (reason: string) => {
    if (!event) return;
    setApplyFormError(null);
    setApplyFieldErrors({});
    setActionError(null);
    setActionSuccess(null);
    setActionBusy(true);
    try {
      if (applyMode === 'waitlist') {
        const joined = await apiFetch<RegistrationView>(
          `/api/v1/events/${encodeURIComponent(event.id)}/waitlist`,
          {
            method: 'POST',
            body: { reason },
          },
        );
        setApplyModalOpen(false);
        setActionSuccess(
          `Bạn đã vào danh sách chờ${joined.waitlist_position ? ` ở vị trí #${joined.waitlist_position}` : ''}. ${WAITLIST_NOTICE}`,
        );
      } else {
        await apiFetch<RegistrationView>(
          `/api/v1/events/${encodeURIComponent(event.id)}/registrations`,
          {
            method: 'POST',
            body: { reason },
          },
        );
        setApplyModalOpen(false);
        setActionSuccess(
          'Đơn của bạn đã được gửi và đang chờ duyệt. Suất tham dự chưa được giữ.',
        );
      }
      await loadEvent();
    } catch (err) {
      if (
        err instanceof ApiError &&
        err.code === 'event_full' &&
        err.errors?.waitlist_available === true &&
        applyMode === 'apply'
      ) {
        // Keep the modal (and the typed reason) open and offer the waiting list instead.
        setApplyMode('waitlist');
        setApplyNotice(
          'Sự kiện vừa hết chỗ hoặc đang có người chờ. Bạn có thể vào danh sách chờ với cùng lý do đã nhập.',
        );
      } else if (err instanceof ApiError && err.code === 'event_not_full' && applyMode === 'waitlist') {
        setApplyMode('apply');
        setApplyNotice('Sự kiện vẫn còn chỗ — bạn có thể nộp đơn đăng ký tham dự trực tiếp.');
      } else if (err instanceof ApiError && err.code === 'validation_failed') {
        setApplyFieldErrors(extractFieldErrors(err));
        setApplyFormError(getFriendlyErrorMessage(err));
      } else if (
        err instanceof ApiError &&
        (err.code === 'participation_conflict' ||
          err.code === 'already_registered' ||
          err.code === 'already_applied' ||
          err.code === 'already_waitlisted' ||
          err.code === 'event_full' ||
          err.code === 'application_limit_reached' ||
          err.code === 'event_not_open_for_registration')
      ) {
        setApplyModalOpen(false);
        setActionError(getFriendlyErrorMessage(err));
        await loadEvent();
      } else {
        setApplyFormError(getFriendlyErrorMessage(err));
      }
    } finally {
      setActionBusy(false);
    }
  };

  const handleCancelRegistration = async () => {
    const regId = event?.viewer?.participation?.registration_id;
    if (!regId) return;
    setActionError(null);
    setActionSuccess(null);
    setActionBusy(true);
    try {
      const res = await apiFetch<RegistrationView>(
        `/api/v1/me/registrations/${encodeURIComponent(regId)}/cancel`,
        {
          method: 'POST',
        },
      );
      setCancelConfirmOpen(false);
      setActionSuccess(
        res.registered_at
          ? 'Đã hủy đăng ký tham dự sự kiện.'
          : 'Đã rút đơn đăng ký tham dự sự kiện.',
      );
      await loadEvent();
    } catch (err) {
      setCancelConfirmOpen(false);
      setActionError(getFriendlyErrorMessage(err));
      if (
        err instanceof ApiError &&
        (err.code === 'withdrawal_window_closed' ||
          err.code === 'cancellation_window_closed' ||
          err.code === 'registration_not_active' ||
          err.code === 'event_not_open_for_registration')
      ) {
        await loadEvent();
      }
    } finally {
      setActionBusy(false);
    }
  };

  if (loading && !event) {
    return <LoadingState label="Đang tải thông tin sự kiện..." />;
  }

  if (loadError || !event) {
    return (
      <Card>
        <Alert tone="destructive">{loadError || 'Không tìm thấy sự kiện.'}</Alert>
        <div className="mt-4">
          <Link to="/events" className="btn btn-primary">
            Quay lại danh sách sự kiện
          </Link>
        </div>
      </Card>
    );
  }

  const isPublished = event.status === 'published';
  const regWindowOpen = event.registration_window
    ? event.registration_window.is_open
    : isPublished &&
      new Date(event.registration_closes_at ?? event.starts_at).getTime() > nowMs;
  const cancelWindowClosed =
    new Date(event.cancellation_deadline ?? event.starts_at).getTime() <= nowMs;
  const withdrawWindowClosed = new Date(event.starts_at).getTime() <= nowMs;
  const speakerQuotaFull =
    event.max_speakers !== null && event.approved_speaker_count >= event.max_speakers;

  const waitlistAvailable = event.registration_window?.waitlist_available ?? false;
  const canAttend = isPublished && event.seats_remaining > 0 && regWindowOpen && !waitlistAvailable;
  const canJoinWaitlist =
    isPublished && regWindowOpen && waitlistAvailable && (event.viewer?.can_join_waitlist ?? true);
  const canSpeak = isPublished && event.speaker_application_window.is_open && !speakerQuotaFull;

  const participation = event.viewer?.participation ?? null;
  const hasConfirmedAttendee =
    participation?.type === 'attendee' && participation.status === 'registered';
  const hasPendingAttendee =
    participation?.type === 'attendee' && participation.status === 'pending';
  const hasWaitlisted =
    participation?.type === 'attendee' && participation.status === 'waitlisted';
  const waitlistEffectiveStatus = hasWaitlisted
    ? computeEffectiveRegistrationStatus(
        'waitlisted',
        event.status,
        event.starts_at,
        participation?.effective_status,
        nowMs,
      )
    : 'waitlisted';
  const hasActiveSpeaker =
    participation?.type === 'speaker' &&
    (participation.status === 'pending' || participation.status === 'approved');
  const pendingEffectiveStatus = hasPendingAttendee
    ? computeEffectiveRegistrationStatus('pending', event.status, event.starts_at, undefined, nowMs)
    : 'pending';

  const programCount = program?.meta.total_items ?? event.approved_speaker_count;

  return (
    <div className="flex flex-col gap-6">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link to="/events" className="text-sm text-subtle" style={{ textDecoration: 'underline' }}>
          ← Quay lại danh sách sự kiện
        </Link>

        {event.viewer?.can_manage ? (
          <Link to={`/admin/events/${event.id}`} className="btn btn-outline btn-sm">
            <Shield size={14} />
            Quản lý sự kiện (Admin)
          </Link>
        ) : null}
      </div>

      {event.status === 'cancelled' ? (
        <Alert tone="destructive" title="Sự kiện đã bị hủy">
          {event.cancellation_reason
            ? `Lý do: ${event.cancellation_reason}`
            : 'Ban tổ chức đã hủy sự kiện này.'}
          {event.cancelled_at
            ? ` (${formatEventDateTime(event.cancelled_at)})`
            : ''}
        </Alert>
      ) : null}

      {event.status === 'completed' ? (
        <Alert tone="info">Sự kiện này đã kết thúc.</Alert>
      ) : null}

      {event.status === 'draft' ? (
        <Alert tone="warning">
          Sự kiện đang ở trạng thái Bản nháp (chỉ Admin có thể xem trước).
        </Alert>
      ) : null}

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

      <div className="grid-3" style={{ alignItems: 'start' }}>
        <div style={{ gridColumn: 'span 2' }} className="flex flex-col gap-5">
          <Card>
            <div className="flex items-center gap-2 flex-wrap">
              <Badge tone={eventStatusBadgeTone(event.status)}>
                {eventStatusLabel(event.status)}
              </Badge>
              {event.speaker_application_window.is_open ? (
                <Badge tone="outline">Đang nhận đề xuất diễn giả</Badge>
              ) : null}
            </div>

            <h1 className="page-title mt-4">{event.title}</h1>

            <div className="flex flex-col gap-2 mt-4 text-sm text-muted">
              <div className="flex items-start gap-2">
                <Calendar size={16} style={{ marginTop: 2, flexShrink: 0 }} aria-hidden="true" />
                <span className="tabular-nums">
                  {formatDateRange(event.starts_at, event.ends_at)}
                </span>
              </div>
              <div className="flex items-start gap-2">
                <MapPin size={16} style={{ marginTop: 2, flexShrink: 0 }} aria-hidden="true" />
                <span>{formatLocationLabel(event.location)}</span>
              </div>
              {event.location.online_url &&
              (event.viewer?.can_manage ||
                hasConfirmedAttendee ||
                (participation?.type === 'speaker' && participation.status === 'approved')) ? (
                <div className="flex items-center gap-2">
                  <ExternalLink size={16} style={{ flexShrink: 0 }} aria-hidden="true" />
                  <a
                    href={event.location.online_url}
                    target="_blank"
                    rel="noopener noreferrer"
                    style={{ textDecoration: 'underline', fontWeight: 500 }}
                  >
                    Liên kết tham dự trực tuyến
                  </a>
                </div>
              ) : null}
            </div>
          </Card>

          <div className="tabs" role="tablist" aria-label="Thông tin sự kiện">
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'overview'}
              className={`tab-btn ${activeTab === 'overview' ? 'active' : ''}`}
              onClick={() => setActiveTab('overview')}
            >
              Tổng quan sự kiện
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === 'program'}
              className={`tab-btn ${activeTab === 'program' ? 'active' : ''}`}
              onClick={() => setActiveTab('program')}
            >
              Chương trình &amp; Diễn giả ({programCount})
            </button>
          </div>

          {activeTab === 'overview' ? (
            <Card>
              <h2 className="section-title">Giới thiệu sự kiện</h2>
              <div style={{ whiteSpace: 'pre-line', color: 'var(--text-secondary)' }}>
                {event.description}
              </div>
            </Card>
          ) : (
            <ProgramTab
              program={program}
              loading={programLoading}
              error={programError}
              onPageChange={setProgramPage}
            />
          )}
        </div>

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

            <hr className="divider" />

            {!user ? (
              isPublished ? (
                <div className="flex flex-col gap-2">
                  <Link
                    to="/login"
                    state={{ from: `${location.pathname}${location.search}` }}
                    className="btn btn-primary"
                  >
                    Đăng nhập để đăng ký
                  </Link>
                  <p className="text-xs text-subtle" style={{ margin: 0 }}>
                    Bạn cần đăng nhập để nộp đơn tham dự hoặc gửi đề xuất diễn giả.
                  </p>
                </div>
              ) : (
                <p className="text-sm text-subtle" style={{ margin: 0 }}>
                  Sự kiện hiện không mở đăng ký.
                </p>
              )
            ) : hasConfirmedAttendee ? (
              <div className="flex flex-col gap-3">
                <Badge tone="ink">
                  <Ticket size={13} aria-hidden="true" />
                  {registrationStatusLabel('registered', 'registered')}
                </Badge>
                <p className="text-xs text-subtle" style={{ margin: 0 }}>
                  Mỗi người dùng chỉ tham gia với 1 vai trò (Người tham dự hoặc Diễn giả) cho mỗi sự kiện.
                </p>
                {isPublished && !cancelWindowClosed ? (
                  <Button
                    variant="destructive-outline"
                    onClick={() => setCancelConfirmOpen(true)}
                  >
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
                <p className="text-xs text-subtle" style={{ margin: 0 }}>
                  {waitlistEffectiveStatus === 'waitlist_expired'
                    ? 'Sự kiện đã bắt đầu khi bạn vẫn đang trong danh sách chờ.'
                    : WAITLIST_NOTICE}
                </p>
                <Link to="/me/participations" className="btn btn-secondary">
                  Xem trong Tham gia của tôi
                </Link>
                {isPublished && !withdrawWindowClosed ? (
                  <Button
                    variant="destructive-outline"
                    onClick={() => setCancelConfirmOpen(true)}
                  >
                    Rời danh sách chờ
                  </Button>
                ) : null}
              </div>
            ) : hasPendingAttendee ? (
              <div className="flex flex-col gap-3">
                <Badge tone={registrationStatusBadgeTone(pendingEffectiveStatus)}>
                  <Ticket size={13} aria-hidden="true" />
                  {registrationStatusLabel(pendingEffectiveStatus, 'pending')}
                </Badge>
                <p className="text-xs text-subtle" style={{ margin: 0 }}>
                  {pendingEffectiveStatus === 'application_expired'
                    ? 'Sự kiện đã bắt đầu khi đơn vẫn đang chờ duyệt nên không thể phê duyệt hoặc rút đơn.'
                    : pendingEffectiveStatus === 'event_cancelled'
                      ? 'Sự kiện đã bị hủy — đơn đang chờ duyệt không còn hiệu lực xét duyệt.'
                      : pendingEffectiveStatus === 'event_completed'
                        ? 'Sự kiện đã kết thúc khi đơn vẫn đang chờ duyệt.'
                        : 'Đơn đăng ký của bạn đang chờ Admin xét duyệt. Suất tham dự chưa được giữ.'}
                </p>
                <Link to="/me/participations" className="btn btn-secondary">
                  Xem đơn của tôi
                </Link>
                {isPublished && !withdrawWindowClosed ? (
                  <Button
                    variant="destructive-outline"
                    onClick={() => setCancelConfirmOpen(true)}
                  >
                    Rút đơn đăng ký
                  </Button>
                ) : null}
                {event.speaker_application_window.enabled ? (
                  <div className="flex flex-col gap-1 pt-2" style={{ borderTop: '1px solid var(--border-hairline)' }}>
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
            ) : hasActiveSpeaker ? (
              <div className="flex flex-col gap-3">
                <Badge tone={submissionStatusBadgeTone(participation!.status)}>
                  <Mic size={13} aria-hidden="true" />
                  Diễn giả: {submissionStatusLabel(participation!.status)}
                </Badge>
                <p className="text-xs text-subtle" style={{ margin: 0 }}>
                  Bạn đã gửi đề xuất diễn giả cho sự kiện này nên không cần đăng ký tham dự.
                </p>
                {participation?.submission_id ? (
                  <Link
                    to={`/me/submissions/${participation.submission_id}`}
                    className="btn btn-primary"
                  >
                    Xem / Quản lý đề xuất &amp; Slide
                  </Link>
                ) : null}
              </div>
            ) : !isPublished ? (
              <p className="text-sm text-subtle" style={{ margin: 0 }}>
                Sự kiện hiện không ở trạng thái mở đăng ký.
              </p>
            ) : (
              <div className="flex flex-col gap-3">
                {lastClosedReg ? (
                  <div className="flex flex-col gap-1">
                    <div>
                      <Badge tone={registrationStatusBadgeTone(lastClosedReg.status)}>
                        {registrationStatusLabel(lastClosedReg.status, lastClosedReg.status)}
                      </Badge>
                    </div>
                    <p className="text-xs text-subtle" style={{ margin: 0 }}>
                      {lastClosedReg.status === 'rejected'
                        ? 'Đơn trước đây đã bị từ chối. Bạn có thể xem phản hồi ở Tham gia của tôi hoặc nộp đơn mới để được xét duyệt lại.'
                        : 'Bạn đã hủy/rút đơn trước đó. Nộp đơn lại sẽ tạo đơn mới và cần Admin xét duyệt.'}
                    </p>
                  </div>
                ) : null}

                {canAttend ? (
                  <Button loading={actionBusy} onClick={() => openApplyModal('apply')}>
                    <Ticket size={15} />
                    {lastClosedReg ? 'Nộp đơn lại' : 'Đăng ký tham dự'}
                  </Button>
                ) : canJoinWaitlist ? (
                  <div className="flex flex-col gap-1">
                    <Button loading={actionBusy} onClick={() => openApplyModal('waitlist')}>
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
                    className="text-xs text-subtle"
                    style={{
                      background: 'none',
                      border: 'none',
                      padding: 0,
                      textAlign: 'left',
                      textDecoration: 'underline',
                      cursor: 'pointer',
                    }}
                    onClick={() => setParticipationModalOpen(true)}
                  >
                    Phân vân giữa Tham dự và Diễn giả? Xem so sánh vai trò
                  </button>
                ) : null}
              </div>
            )}
          </Card>
        </aside>
      </div>

      <ParticipationModal
        open={participationModalOpen}
        eventTitle={event.title}
        canAttend={canAttend}
        canSpeak={canSpeak}
        registering={actionBusy}
        onClose={() => setParticipationModalOpen(false)}
        onRegisterAttendee={() => openApplyModal('apply')}
        onGoApplySpeaker={() => {
          setParticipationModalOpen(false);
          navigate(`/events/${event.id}/apply`);
        }}
      />

      {applyModalOpen ? (
        <RegistrationApplicationModal
          open={applyModalOpen}
          eventTitle={event.title}
          isReapply={Boolean(lastClosedReg)}
          mode={applyMode}
          notice={applyNotice}
          submitting={actionBusy}
          formError={applyFormError}
          fieldErrors={applyFieldErrors}
          onClose={() => setApplyModalOpen(false)}
          onSubmit={handleApplyAttendee}
        />
      ) : null}

      <Modal
        open={cancelConfirmOpen}
        title={
          hasWaitlisted
            ? 'Rời danh sách chờ'
            : hasPendingAttendee
              ? 'Rút đơn đăng ký tham dự'
              : 'Hủy đăng ký tham dự'
        }
        onClose={() => !actionBusy && setCancelConfirmOpen(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setCancelConfirmOpen(false)} disabled={actionBusy}>
              {hasWaitlisted ? 'Ở lại danh sách chờ' : hasPendingAttendee ? 'Giữ đơn' : 'Giữ vé'}
            </Button>
            <Button variant="destructive" loading={actionBusy} onClick={handleCancelRegistration}>
              {hasWaitlisted
                ? 'Xác nhận rời danh sách chờ'
                : hasPendingAttendee
                  ? 'Xác nhận rút đơn'
                  : 'Xác nhận hủy đăng ký'}
            </Button>
          </>
        }
      >
        <p className="text-muted" style={{ margin: 0 }}>
          {hasWaitlisted ? (
            <>
              Bạn sẽ rời danh sách chờ của <strong>{event.title}</strong>. Nếu tham gia lại, bạn sẽ
              đứng cuối danh sách.
            </>
          ) : hasPendingAttendee ? (
            <>
              Sau khi rút đơn đăng ký tham dự <strong>{event.title}</strong>, bạn có thể nộp đơn lại
              hoặc gửi đề xuất làm diễn giả nếu cổng vẫn đang mở.
            </>
          ) : (
            <>
              Sau khi hủy đăng ký tham dự <strong>{event.title}</strong>, chỗ ngồi của bạn sẽ được
              giải phóng và bạn có thể nộp đơn đăng ký lại (cần duyệt lại) hoặc gửi đề xuất làm diễn
              giả nếu cổng còn mở.
            </>
          )}
        </p>
      </Modal>
    </div>
  );
}
