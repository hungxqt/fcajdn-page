import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useLocation, useNavigate, useParams } from 'react-router-dom';
import { CalendarDays, MapPin, Shield } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { SafeMarkdown } from '../../components/ui/SafeMarkdown';
import { CancelParticipationModal } from '../../components/events/CancelParticipationModal';
import { EventBannerImage } from '../../components/events/EventBannerImage';
import { EventParticipationSidebar } from '../../components/events/EventParticipationSidebar';
import { ParticipationModal } from '../../components/events/ParticipationModal';
import { ProgramTab } from '../../components/events/ProgramTab';
import { RegistrationApplicationModal } from '../../components/events/RegistrationApplicationModal';
import { SpeakerCard } from '../../components/events/SpeakerCard';
import { StickyRegisterBar } from '../../components/events/StickyRegisterBar';
import { EventFeedbackPanel } from '../../components/feedback/EventFeedbackPanel';
import { useAuth } from '../../context/AuthContext';
import { ApiError, apiFetch } from '../../lib/api';
import { downloadEventIcs } from '../../lib/calendarIcs';
import { extractFieldErrors, getFriendlyErrorMessage } from '../../lib/errors';
import { computeEffectiveRegistrationStatus, formatDateRange, WAITLIST_NOTICE } from '../../lib/format';
import type { EventView, ListResponse, PublicProgramItemView, RegistrationView } from '../../types/api';

export function EventDetailPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const { user } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [programPage, setProgramPage] = useState(1);
  const [program, setProgram] = useState<ListResponse<PublicProgramItemView> | null>(null);
  const [programLoading, setProgramLoading] = useState(false);
  const [programError, setProgramError] = useState<string | null>(null);
  const [actionBusy, setActionBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [downloadingIcs, setDownloadingIcs] = useState(false);
  const downloadingIcsRef = useRef(false);
  const icsAbortRef = useRef<AbortController | null>(null);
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

  useEffect(() => {
    const previous = document.documentElement.style.scrollPaddingBottom;
    document.documentElement.style.scrollPaddingBottom = 'calc(var(--layout-sticky-bar-height) + var(--spacing-ext-16))';
    return () => { document.documentElement.style.scrollPaddingBottom = previous; };
  }, []);
  useEffect(() => () => icsAbortRef.current?.abort(), []);

  const loadEvent = useCallback(async () => {
    if (!eventId) return;
    const requestId = ++loadReqIdRef.current;
    setLoading(true);
    setLoadError(null);
    setLastClosedReg(null);
    try {
      const loadedEvent = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
      if (requestId !== loadReqIdRef.current) return;
      setEvent(loadedEvent);
      setNowMs(Date.now());
      if (user && !loadedEvent.viewer?.participation) {
        apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', { query: { event_id: loadedEvent.id, sort: '-applied_at', page: 1, page_size: 1 } })
          .then((response) => {
            if (requestId !== loadReqIdRef.current) return;
            const latest = response.data[0] ?? null;
            setLastClosedReg(latest && ['rejected', 'cancelled'].includes(latest.status) ? latest : null);
          })
          .catch(() => setLastClosedReg(null));
      }
    } catch (error) {
      if (requestId === loadReqIdRef.current) setLoadError(getFriendlyErrorMessage(error));
    } finally {
      if (requestId === loadReqIdRef.current) setLoading(false);
    }
  }, [eventId, user]);

  const loadProgram = useCallback(async () => {
    if (!eventId) return;
    setProgramLoading(true);
    setProgramError(null);
    try {
      setProgram(await apiFetch<ListResponse<PublicProgramItemView>>(`/api/v1/events/${encodeURIComponent(eventId)}/program`, { query: { page: programPage, page_size: 20 } }));
    } catch (error) { setProgramError(getFriendlyErrorMessage(error)); }
    finally { setProgramLoading(false); }
  }, [eventId, programPage]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => { if (active) void loadEvent(); });
    return () => { active = false; };
  }, [loadEvent]);
  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => { if (active) void loadProgram(); });
    return () => { active = false; };
  }, [loadProgram]);

  const handleDownloadIcs = async () => {
    if (!event || downloadingIcsRef.current) return;
    downloadingIcsRef.current = true;
    setDownloadingIcs(true);
    setActionError(null);
    const controller = new AbortController();
    icsAbortRef.current = controller;
    try { await downloadEventIcs(event.id, controller.signal); }
    catch (error) { if (!(error instanceof DOMException && error.name === 'AbortError')) setActionError(getFriendlyErrorMessage(error)); }
    finally { downloadingIcsRef.current = false; setDownloadingIcs(false); if (icsAbortRef.current === controller) icsAbortRef.current = null; }
  };

  const openApplyModal = (mode: 'apply' | 'waitlist' = 'apply') => {
    setApplyMode(mode); setApplyNotice(null); setParticipationModalOpen(false); setApplyFormError(null);
    setApplyFieldErrors({}); setActionError(null); setActionSuccess(null); setApplyModalOpen(true);
  };

  const handleApplyAttendee = async (reason: string) => {
    if (!event) return;
    setApplyFormError(null); setApplyFieldErrors({}); setActionError(null); setActionSuccess(null); setActionBusy(true);
    try {
      if (applyMode === 'waitlist') {
        const joined = await apiFetch<RegistrationView>(`/api/v1/events/${encodeURIComponent(event.id)}/waitlist`, { method: 'POST', body: { reason } });
        setApplyModalOpen(false);
        setActionSuccess(`Bạn đã vào danh sách chờ${joined.waitlist_position ? ` ở vị trí #${joined.waitlist_position}` : ''}. ${WAITLIST_NOTICE}`);
      } else {
        await apiFetch<RegistrationView>(`/api/v1/events/${encodeURIComponent(event.id)}/registrations`, { method: 'POST', body: { reason } });
        setApplyModalOpen(false);
        setActionSuccess('Đã gửi đăng ký. Chúng tôi sẽ thông báo kết quả qua email.');
      }
      await loadEvent();
    } catch (error) {
      if (error instanceof ApiError && error.code === 'event_full' && error.errors?.waitlist_available === true && applyMode === 'apply') {
        setApplyMode('waitlist'); setApplyNotice('Sự kiện vừa hết chỗ hoặc đang có người chờ. Bạn có thể vào danh sách chờ với cùng lý do đã nhập.');
      } else if (error instanceof ApiError && error.code === 'event_not_full' && applyMode === 'waitlist') {
        setApplyMode('apply'); setApplyNotice('Sự kiện vẫn còn chỗ — bạn có thể nộp đơn đăng ký tham dự trực tiếp.');
      } else if (error instanceof ApiError && error.code === 'validation_failed') {
        setApplyFieldErrors(extractFieldErrors(error)); setApplyFormError(getFriendlyErrorMessage(error));
      } else if (error instanceof ApiError && ['participation_conflict', 'already_registered', 'already_applied', 'already_waitlisted', 'event_full', 'application_limit_reached', 'event_not_open_for_registration'].includes(error.code)) {
        setApplyModalOpen(false); setActionError(getFriendlyErrorMessage(error)); await loadEvent();
      } else setApplyFormError(getFriendlyErrorMessage(error));
    } finally { setActionBusy(false); }
  };

  const handleCancelRegistration = async () => {
    const registrationId = event?.viewer?.participation?.registration_id;
    if (!registrationId) return;
    setActionError(null); setActionSuccess(null); setActionBusy(true);
    try {
      const response = await apiFetch<RegistrationView>(`/api/v1/me/registrations/${encodeURIComponent(registrationId)}/cancel`, { method: 'POST' });
      setCancelConfirmOpen(false);
      setActionSuccess(response.registered_at ? 'Đã hủy đăng ký tham dự sự kiện.' : 'Đã rút đơn đăng ký tham dự sự kiện.');
      await loadEvent();
    } catch (error) { setCancelConfirmOpen(false); setActionError(getFriendlyErrorMessage(error)); await loadEvent(); }
    finally { setActionBusy(false); }
  };

  if (loading && !event) return (
    <div className="mx-auto grid w-full max-w-container-max grid-cols-4 ui-gap-6 px-ext-16 py-7 md:grid-cols-8 md:px-7 lg:grid-cols-12 lg:px-ext-32" aria-label="Đang tải thông tin sự kiện" data-slot="event-detail-loading">
      <div className="col-span-4 ui-flex ui-flex-col ui-gap-4 md:col-span-5 lg:col-span-7">
        <div className="h-8 w-1/3 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        <div className="h-16 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        <div className="h-40 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
      </div>
      <div className="col-span-4 h-80 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none md:col-span-3 lg:col-span-5" />
    </div>
  );
  if (loadError || !event) return <Card><Alert tone="destructive">{loadError || 'Không tìm thấy sự kiện.'}</Alert><Button className="ui-mt-6" onClick={() => void loadEvent()}>Tải lại</Button></Card>;

  const isPublished = event.status === 'published';
  const canExportIcs = ['published', 'completed', 'cancelled'].includes(event.status);
  const registrationOpen = event.registration_window?.is_open ?? (isPublished && new Date(event.registration_closes_at ?? event.starts_at).getTime() > nowMs);
  const cancelWindowClosed = new Date(event.cancellation_deadline ?? event.starts_at).getTime() <= nowMs;
  const withdrawWindowClosed = new Date(event.starts_at).getTime() <= nowMs;
  const speakerQuotaFull = event.max_speakers !== null && event.approved_speaker_count >= event.max_speakers;
  const waitlistAvailable = event.registration_window?.waitlist_available ?? false;
  const canAttend = isPublished && event.seats_remaining > 0 && registrationOpen && !waitlistAvailable && (event.viewer?.can_register_as_attendee ?? true);
  const canJoinWaitlist = isPublished && registrationOpen && waitlistAvailable && (event.viewer?.can_join_waitlist ?? true);
  const canSpeak = isPublished && event.speaker_application_window.is_open && !speakerQuotaFull;
  const participation = event.viewer?.participation ?? null;
  const hasConfirmedAttendee = participation?.type === 'attendee' && participation.status === 'registered';
  const hasPendingAttendee = participation?.type === 'attendee' && participation.status === 'pending';
  const hasWaitlisted = participation?.type === 'attendee' && participation.status === 'waitlisted';
  const hasActiveSpeaker = participation?.type === 'speaker';
  const confirmedEffectiveStatus = hasConfirmedAttendee ? computeEffectiveRegistrationStatus('registered', event.status, event.starts_at, participation.effective_status, nowMs) : 'registered';
  const waitlistEffectiveStatus = hasWaitlisted ? computeEffectiveRegistrationStatus('waitlisted', event.status, event.starts_at, participation.effective_status, nowMs) : 'waitlisted';
  const pendingEffectiveStatus = hasPendingAttendee ? computeEffectiveRegistrationStatus('pending', event.status, event.starts_at, participation.effective_status, nowMs) : 'pending';
  const eventEnded = event.status === 'completed' || new Date(event.ends_at).getTime() <= nowMs;
  const canAccessFeedback = Boolean(user) && hasConfirmedAttendee && ['published', 'completed'].includes(event.status) && eventEnded;
  const cancelModalMode = hasWaitlisted ? 'waitlisted' : hasPendingAttendee ? 'pending' : 'registered';
  const uniqueSpeakers = Array.from(new Map((program?.data ?? []).map((item) => [item.speaker.id, item.speaker])).values());

  let mobileStatus = 'Đăng ký tham dự';
  let mobileAction = user ? <Button className="min-h-11" onClick={() => openApplyModal(canJoinWaitlist ? 'waitlist' : 'apply')}>{canJoinWaitlist ? 'Tham gia danh sách chờ' : 'Đăng ký'}</Button> : <Button asChild className="text-text-inverse!"><Link to="/login" state={{ from: `${location.pathname}${location.search}` }}>Đăng nhập</Link></Button>;
  if (hasConfirmedAttendee) { mobileStatus = 'Đã duyệt'; mobileAction = <Button asChild className="text-text-inverse!"><Link to="/me/participations">Mở vé QR</Link></Button>; }
  else if (hasPendingAttendee) { mobileStatus = 'Đang chờ duyệt'; mobileAction = <Button disabled aria-disabled="true">Đang chờ duyệt</Button>; }
  else if (hasWaitlisted) { mobileStatus = `Vị trí ${participation?.waitlist_position ?? '—'} trong danh sách chờ`; mobileAction = <Button variant="outline" onClick={() => setCancelConfirmOpen(true)}>Rời danh sách chờ</Button>; }
  else if (hasActiveSpeaker && participation?.submission_id) { mobileStatus = participation.status === 'approved' ? 'Bài nói đã duyệt' : 'Bài nộp của bạn'; mobileAction = <Button asChild className="text-text-inverse!"><Link to={`/me/submissions/${participation.submission_id}`}>{participation.status === 'approved' ? 'Mở vé QR' : participation.status === 'revision_requested' ? 'Chỉnh sửa bài nộp' : participation.status === 'rejected' ? 'Xem phản hồi' : 'Bài nộp đang chờ duyệt'}</Link></Button>; }
  else if (!canAttend && !canJoinWaitlist) { mobileStatus = event.status === 'cancelled' ? 'Sự kiện đã hủy' : eventEnded ? 'Sự kiện đã kết thúc' : 'Đã đóng'; mobileAction = <Button disabled aria-disabled="true">{mobileStatus}</Button>; }

  return (
    <div
      data-slot="event-detail-page"
      className="mx-auto grid w-full max-w-container-max grid-cols-4 gap-x-4 gap-y-6 px-ext-16 pt-7 md:grid-cols-8 md:gap-x-ext-16 md:px-7 lg:grid-cols-12 lg:px-ext-32"
      style={{ paddingBottom: 'calc(var(--layout-sticky-bar-height) + var(--spacing-ext-16))' }}
    >
      <header className="col-span-4 ui-flex ui-flex-col ui-gap-4 md:col-span-5 lg:col-span-7">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <Link to="/events" className="ui-flex min-h-8 ui-items-center rounded-sm text-sm text-text-muted underline underline-offset-4 focus-visible:shadow-focus">Quay lại danh sách sự kiện</Link>
          {event.viewer?.can_manage ? <Button asChild variant="outline" size="sm"><Link to={`/admin/events/${event.id}`}><Shield className="size-ext-16" aria-hidden="true" />Quản lý sự kiện</Link></Button> : null}
        </div>
        <EventBannerImage banner={event.banner} eventTitle={event.title} decorative eventStatus={event.status} rounded />
        <div className="ui-flex ui-flex-wrap ui-gap-2"><Badge tone="outline">{event.status === 'published' ? 'Sắp diễn ra' : event.status === 'completed' ? 'Đã diễn ra' : event.status === 'cancelled' ? 'Đã hủy' : 'Bản nháp'}</Badge><Badge>{event.location.type === 'in_person' ? 'Trực tiếp' : event.location.type === 'online' ? 'Trực tuyến' : 'Hybrid'}</Badge></div>
        <h1 className="ui-m-0 break-words text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">{event.title}</h1>
        <div className="grid ui-gap-3 text-sm text-text-muted sm:grid-cols-2">
          <p className="ui-m-0 ui-flex ui-items-start ui-gap-2 font-mono tabular-nums"><CalendarDays className="ui-mt-2 size-ext-16 shrink-0" aria-hidden="true" />{formatDateRange(event.starts_at, event.ends_at)}</p>
          <p className="ui-m-0 ui-flex ui-items-start ui-gap-2"><MapPin className="ui-mt-2 size-ext-16 shrink-0" aria-hidden="true" />{[event.location.venue_name, event.location.venue_address].filter(Boolean).join(' · ') || (event.location.type === 'online' ? 'Online — link hiện sau khi được duyệt' : 'Địa điểm sẽ được cập nhật')}</p>
        </div>
      </header>

      <div className="col-span-4 md:col-span-3 md:col-start-6 md:row-span-6 md:row-start-1 lg:col-span-5 lg:col-start-8">
        <EventParticipationSidebar
          event={event} user={user} locationPathWithSearch={`${location.pathname}${location.search}`}
          canExportIcs={canExportIcs} downloadingIcs={downloadingIcs} isPublished={isPublished}
          cancelWindowClosed={cancelWindowClosed} withdrawWindowClosed={withdrawWindowClosed}
          speakerQuotaFull={speakerQuotaFull} canAttend={canAttend} canJoinWaitlist={canJoinWaitlist}
          canSpeak={canSpeak} actionBusy={actionBusy} participation={participation}
          hasConfirmedAttendee={hasConfirmedAttendee} confirmedEffectiveStatus={confirmedEffectiveStatus}
          hasWaitlisted={hasWaitlisted} waitlistEffectiveStatus={waitlistEffectiveStatus}
          hasPendingAttendee={hasPendingAttendee} pendingEffectiveStatus={pendingEffectiveStatus}
          hasActiveSpeaker={hasActiveSpeaker} lastClosedReg={lastClosedReg}
          onDownloadIcs={handleDownloadIcs} onOpenApplyModal={openApplyModal}
          onOpenCancelConfirm={() => setCancelConfirmOpen(true)} onOpenParticipationCompare={() => setParticipationModalOpen(true)}
        />
      </div>

      <div className="col-span-4 ui-flex ui-flex-col ui-gap-6 md:col-span-5 lg:col-span-7">
        {event.status === 'cancelled' ? <Alert tone="destructive" title="Sự kiện đã bị hủy">{event.cancellation_reason || 'Ban tổ chức đã hủy sự kiện này.'}</Alert> : null}
        {event.status === 'completed' ? <Alert tone="info">Sự kiện này đã kết thúc.</Alert> : null}
        {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
        {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
        <section aria-labelledby="event-description"><h2 id="event-description" className="ui-mb-4 text-xl font-semibold tracking-heading text-text-strong">Giới thiệu sự kiện</h2><SafeMarkdown content={event.description} /></section>
        <section aria-labelledby="event-agenda"><h2 id="event-agenda" className="ui-mb-4 text-xl font-semibold tracking-heading text-text-strong">Chương trình</h2><ProgramTab eventId={event.id} eventStartsAt={event.starts_at} eventEndsAt={event.ends_at} program={program} loading={programLoading} error={programError} onRetry={() => void loadProgram()} onPageChange={setProgramPage} /></section>
        <section aria-labelledby="event-speakers"><h2 id="event-speakers" className="ui-mb-4 text-xl font-semibold tracking-heading text-text-strong">Diễn giả</h2>{programLoading && !program ? <div className="h-24 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" /> : uniqueSpeakers.length ? <div className="grid ui-gap-4 sm:grid-cols-2">{uniqueSpeakers.map((speaker) => <SpeakerCard key={speaker.id} speaker={speaker} />)}</div> : <p className="ui-m-0 text-text-muted">Chương trình sẽ được cập nhật.</p>}</section>
        <section aria-labelledby="event-venue"><h2 id="event-venue" className="ui-mb-4 text-xl font-semibold tracking-heading text-text-strong">Địa điểm</h2><Card compact><p className="ui-m-0 font-medium text-text-strong">{event.location.type === 'online' ? 'Online' : event.location.venue_name || 'Địa điểm sẽ được cập nhật'}</p><p className="ui-mt-2 mb-0! break-words text-sm text-text-muted">{event.location.type === 'online' ? (event.location.online_url ? 'Liên kết tham dự hiển thị trong thẻ hành động.' : 'Online — link hiện sau khi được duyệt') : event.location.venue_address || 'Địa chỉ sẽ được cập nhật.'}</p></Card></section>
        {canAccessFeedback ? <section aria-labelledby="event-feedback"><div className="ui-mb-4 ui-flex ui-items-center ui-justify-between ui-gap-3"><h2 id="event-feedback" className="ui-m-0 text-xl font-semibold tracking-heading text-text-strong">Đánh giá sự kiện &amp; Phiên trình bày</h2><div role="tablist" aria-label="Đánh giá sự kiện"><Button role="tab" aria-selected="true" variant="secondary">Đánh giá sự kiện</Button></div></div><EventFeedbackPanel eventId={event.id} programItems={program?.data} currentUserId={user?.id ?? null} /></section> : null}
      </div>

      <StickyRegisterBar status={mobileStatus}>{mobileAction}</StickyRegisterBar>
      <ParticipationModal open={participationModalOpen} eventTitle={event.title} canAttend={canAttend} canSpeak={canSpeak} registering={actionBusy} onClose={() => setParticipationModalOpen(false)} onRegisterAttendee={() => openApplyModal('apply')} onGoApplySpeaker={() => { setParticipationModalOpen(false); navigate(`/events/${event.id}/apply`); }} />
      {applyModalOpen && user ? <RegistrationApplicationModal open={applyModalOpen} eventTitle={event.title} user={user} isReapply={Boolean(lastClosedReg)} mode={applyMode} notice={applyNotice} submitting={actionBusy} formError={applyFormError} fieldErrors={applyFieldErrors} onClose={() => setApplyModalOpen(false)} onSubmit={handleApplyAttendee} /> : null}
      <CancelParticipationModal open={cancelConfirmOpen} eventTitle={event.title} busy={actionBusy} mode={cancelModalMode} onClose={() => setCancelConfirmOpen(false)} onConfirm={handleCancelRegistration} />
    </div>
  );
}
