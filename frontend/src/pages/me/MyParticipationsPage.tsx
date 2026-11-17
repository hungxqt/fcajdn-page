import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { FileText, Mic, Ticket } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { Modal } from '../../components/ui/Modal';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveRegistrationStatus,
  computeEffectiveSubmissionStatus,
  formatDateRange,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
  fallbackStatusLabel,
  PROMOTION_NOTICE,
  speakerApplicationStatusLabel,
  WAITLIST_NOTICE,
  submissionStatusBadgeTone,
} from '../../lib/format';
import type { ListResponse, RegistrationView, SpeakerSubmissionView } from '../../types/api';

export function MyParticipationsPage({
  defaultTab = 'registrations',
}: {
  defaultTab?: 'registrations' | 'submissions';
}) {
  const [searchParams, setSearchParams] = useSearchParams();
  const activeTab =
    (searchParams.get('tab') as 'registrations' | 'submissions' | null) || defaultTab;

  // Attendee registrations filters & state
  const [regStatus, setRegStatus] = useState<
    'all' | 'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled'
  >('all');
  const [regTime, setRegTime] = useState<'upcoming' | 'past' | 'all'>('all');
  const [regSort, setRegSort] = useState<
    '-applied_at' | 'applied_at' | 'event_starts_at' | '-event_starts_at'
  >('-applied_at');
  const [regPage, setRegPage] = useState(1);
  const [regs, setRegs] = useState<ListResponse<RegistrationView> | null>(null);
  const [regsLoading, setRegsLoading] = useState(true);
  const [regsError, setRegsError] = useState<string | null>(null);
  const [regSuccess, setRegSuccess] = useState<string | null>(null);
  const [cancelTarget, setCancelTarget] = useState<RegistrationView | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const regsReqIdRef = useRef(0);

  // Speaker submissions filters & state
  const subEventId = searchParams.get('event_id') || undefined;
  const [subStatus, setSubStatus] = useState<string>('all');
  const [subTime, setSubTime] = useState<'all' | 'upcoming' | 'past'>('all');
  const [subSort, setSubSort] = useState<
    '-submitted_at' | 'submitted_at' | 'event_starts_at' | '-event_starts_at'
  >('-submitted_at');
  const [subPage, setSubPage] = useState(1);
  const [subs, setSubs] = useState<ListResponse<SpeakerSubmissionView> | null>(null);
  const [subsLoading, setSubsLoading] = useState(true);
  const [subsError, setSubsError] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const subsReqIdRef = useRef(0);

  const loadRegistrations = useCallback(async () => {
    const reqId = ++regsReqIdRef.current;
    await Promise.resolve();
    if (reqId !== regsReqIdRef.current) return;
    setRegsLoading(true);
    setRegsError(null);
    try {
      const res = await apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
        query: {
          status: regStatus === 'all' ? undefined : regStatus,
          time: regTime,
          sort: regSort,
          page: regPage,
          page_size: 20,
        },
      });
      if (reqId !== regsReqIdRef.current) return;
      setRegs(res);
      setNowMs(Date.now());
    } catch (err) {
      if (reqId !== regsReqIdRef.current) return;
      setRegsError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === regsReqIdRef.current) {
        setRegsLoading(false);
      }
    }
  }, [regStatus, regTime, regSort, regPage]);

  const loadSubmissions = useCallback(async () => {
    const reqId = ++subsReqIdRef.current;
    await Promise.resolve();
    if (reqId !== subsReqIdRef.current) return;
    setSubsLoading(true);
    setSubsError(null);
    try {
      const res = await apiFetch<ListResponse<SpeakerSubmissionView>>(
        '/api/v1/me/speaker-submissions',
        {
          query: {
            status: subStatus === 'all' ? undefined : subStatus,
            time: subTime,
            event_id: subEventId,
            sort: subSort,
            page: subPage,
            page_size: 20,
          },
        },
      );
      if (reqId !== subsReqIdRef.current) return;
      setSubs(res);
      setNowMs(Date.now());
    } catch (err) {
      if (reqId !== subsReqIdRef.current) return;
      setSubsError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === subsReqIdRef.current) {
        setSubsLoading(false);
      }
    }
  }, [subStatus, subTime, subEventId, subSort, subPage]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadRegistrations();
    });
    return () => {
      active = false;
    };
  }, [loadRegistrations]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadSubmissions();
    });
    return () => {
      active = false;
    };
  }, [loadSubmissions]);

  const hasRegFilter = regStatus !== 'all' || regTime !== 'all';
  const hasSubFilter = subStatus !== 'all' || subTime !== 'all' || Boolean(subEventId);

  const handleConfirmCancelRegistration = async () => {
    if (!cancelTarget) return;
    setCancelling(true);
    setRegsError(null);
    setRegSuccess(null);
    try {
      const res = await apiFetch<RegistrationView>(
        `/api/v1/me/registrations/${encodeURIComponent(cancelTarget.id)}/cancel`,
        {
          method: 'POST',
        },
      );
      const wasWaitlisted = cancelTarget.status === 'waitlisted';
      setCancelTarget(null);
      setRegSuccess(
        wasWaitlisted
          ? 'Đã rời danh sách chờ.'
          : res.registered_at
            ? 'Đã hủy đăng ký tham dự sự kiện.'
            : 'Đã rút đơn đăng ký tham dự.',
      );
      await loadRegistrations();
    } catch (err) {
      setCancelTarget(null);
      setRegsError(getFriendlyErrorMessage(err));
      await loadRegistrations();
    } finally {
      setCancelling(false);
    }
  };

  const switchTab = (tab: 'registrations' | 'submissions') => {
    const next = new URLSearchParams(searchParams);
    next.set('tab', tab);
    setSearchParams(next, { replace: true });
  };

  return (
    <div className="flex flex-col gap-6">
      <div className="page-header" style={{ marginBottom: 0 }}>
        <div>
          <h1 className="page-title">Tham gia của tôi</h1>
          <p className="page-subtitle">
            Theo dõi lịch sử đơn đăng ký tham dự, kết quả xét duyệt và đề xuất diễn giả bạn đã gửi.
          </p>
        </div>
        <Link to="/events" className="btn btn-primary">
          Khám phá sự kiện mới
        </Link>
      </div>

      <div className="tabs" role="tablist" aria-label="Loại hình tham gia">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'registrations'}
          className={`tab-btn ${activeTab === 'registrations' ? 'active' : ''}`}
          onClick={() => switchTab('registrations')}
        >
          <span className="flex items-center gap-2">
            <Ticket size={14} />
            Đăng ký tham dự ({regs?.meta.total_items ?? 0})
          </span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'submissions'}
          className={`tab-btn ${activeTab === 'submissions' ? 'active' : ''}`}
          onClick={() => switchTab('submissions')}
        >
          <span className="flex items-center gap-2">
            <Mic size={14} />
            Đề xuất diễn giả ({subs?.meta.total_items ?? 0})
          </span>
        </button>
      </div>

      {activeTab === 'registrations' ? (
        <div className="flex flex-col gap-4">
          <Card compact>
            <div className="flex flex-wrap items-center gap-3">
              <select
                aria-label="Lọc trạng thái đăng ký"
                className="select"
                style={{ width: 'auto', minWidth: 180 }}
                value={regStatus}
                onChange={(e) => {
                  setRegStatus(
                    e.target.value as 'all' | 'waitlisted' | 'pending' | 'registered' | 'rejected' | 'cancelled',
                  );
                  setRegPage(1);
                }}
              >
                <option value="all">Tất cả trạng thái</option>
                <option value="waitlisted">Danh sách chờ</option>
                <option value="pending">Chờ duyệt</option>
                <option value="registered">Đã được duyệt</option>
                <option value="rejected">Bị từ chối</option>
                <option value="cancelled">Đã hủy</option>
              </select>

              <select
                aria-label="Lọc thời gian sự kiện"
                className="select"
                style={{ width: 'auto', minWidth: 180 }}
                value={regTime}
                onChange={(e) => {
                  setRegTime(e.target.value as 'upcoming' | 'past' | 'all');
                  setRegPage(1);
                }}
              >
                <option value="all">Tất cả thời gian</option>
                <option value="upcoming">Sắp diễn ra</option>
                <option value="past">Đã qua</option>
              </select>

              <select
                aria-label="Sắp xếp đăng ký"
                className="select"
                style={{ width: 'auto', minWidth: 190 }}
                value={regSort}
                onChange={(e) => {
                  setRegSort(
                    e.target.value as
                      | '-applied_at'
                      | 'applied_at'
                      | 'event_starts_at'
                      | '-event_starts_at',
                  );
                  setRegPage(1);
                }}
              >
                <option value="-applied_at">Mới nộp nhất trước</option>
                <option value="applied_at">Nộp sớm nhất trước</option>
                <option value="event_starts_at">Sự kiện gần nhất</option>
                <option value="-event_starts_at">Sự kiện xa nhất</option>
              </select>
            </div>
          </Card>

          {regsError ? <Alert tone="destructive">{regsError}</Alert> : null}
          {regSuccess ? <Alert tone="success">{regSuccess}</Alert> : null}

          {regsLoading && !regs ? (
            <LoadingState label="Đang tải danh sách đăng ký..." />
          ) : !regs || regs.data.length === 0 ? (
            hasRegFilter ? (
              <EmptyState
                title="Không có đơn đăng ký phù hợp bộ lọc"
                description="Thử thay đổi bộ lọc trạng thái hoặc khoảng thời gian sự kiện."
                action={
                  <Button
                    variant="outline"
                    onClick={() => {
                      setRegStatus('all');
                      setRegTime('all');
                      setRegSort('-applied_at');
                      setRegPage(1);
                    }}
                  >
                    Xóa bộ lọc
                  </Button>
                }
              />
            ) : (
              <EmptyState
                title="Bạn chưa có đơn đăng ký tham dự nào"
                description="Tìm sự kiện bạn quan tâm và nộp đơn tham dự ngay."
                action={
                  <Link to="/events" className="btn btn-primary">
                    Xem danh sách sự kiện
                  </Link>
                }
              />
            )
          ) : (
            <>
              <div className="flex flex-col gap-3">
                {regs.data.map((reg) => {
                  const effective = computeEffectiveRegistrationStatus(
                    reg.status,
                    reg.event.status,
                    reg.event.starts_at,
                    reg.effective_status,
                    nowMs,
                  );
                  const canWithdrawPending =
                    reg.status === 'pending' &&
                    effective === 'pending' &&
                    reg.event.status === 'published' &&
                    (!reg.can_cancel_until ||
                      new Date(reg.can_cancel_until).getTime() > nowMs);
                  const canLeaveWaitlist =
                    reg.status === 'waitlisted' &&
                    effective === 'waitlisted' &&
                    reg.event.status === 'published' &&
                    (!reg.can_cancel_until ||
                      new Date(reg.can_cancel_until).getTime() > nowMs);
                  const fromFallback = reg.application?.source_type === 'speaker_fallback';
                  const promoted = Boolean(reg.application?.promoted_at);
                  const canCancelConfirmed =
                    reg.status === 'registered' &&
                    effective === 'registered' &&
                    reg.event.status === 'published' &&
                    (!reg.can_cancel_until ||
                      new Date(reg.can_cancel_until).getTime() > nowMs);
                  const canReapply =
                    (reg.status === 'rejected' || reg.status === 'cancelled') &&
                    reg.event.status === 'published';
                  const canViewTicket =
                    reg.status === 'registered' ||
                    (reg.status === 'cancelled' && Boolean(reg.registered_at));
                  const appliedAt = reg.applied_at ?? reg.registered_at;

                  return (
                    <Card key={reg.id} compact>
                      <div className="flex items-start justify-between gap-4 flex-wrap">
                        <div style={{ flex: 1, minWidth: 240 }}>
                          <div className="flex items-center gap-2 flex-wrap">
                            <Badge tone={registrationStatusBadgeTone(effective)}>
                              {registrationStatusLabel(effective, reg.status)}
                              {effective === 'waitlisted' && reg.waitlist_position
                                ? ` · vị trí #${reg.waitlist_position}`
                                : ''}
                            </Badge>
                            {fromFallback ? <Badge tone="outline">Dự phòng từ đơn trình bày</Badge> : null}
                            {appliedAt ? (
                              <span className="text-xs text-subtle tabular-nums">
                                Nộp đơn lúc {formatEventDateTime(appliedAt)}
                              </span>
                            ) : null}
                            {reg.registered_at && reg.application ? (
                              <span className="text-xs text-subtle tabular-nums">
                                · Xác nhận lúc {formatEventDateTime(reg.registered_at)}
                              </span>
                            ) : null}
                          </div>
                          <Link
                            to={`/events/${reg.event.id}`}
                            style={{
                              display: 'block',
                              marginTop: 8,
                              fontSize: 16,
                              fontWeight: 600,
                              textDecoration: 'underline',
                            }}
                          >
                            {reg.event.title}
                          </Link>
                          <div className="text-sm text-muted mt-1 tabular-nums">
                            {formatDateRange(reg.event.starts_at, reg.event.ends_at)}
                          </div>

                          {effective === 'waitlisted' ? (
                            <div className="mt-2 text-xs text-subtle" role="note">
                              {WAITLIST_NOTICE}
                            </div>
                          ) : effective === 'waitlist_expired' ? (
                            <div className="mt-2 text-xs text-subtle">
                              Sự kiện đã bắt đầu khi bạn vẫn đang trong danh sách chờ.
                            </div>
                          ) : effective === 'pending' && promoted ? (
                            <div className="mt-2 text-xs text-subtle" role="note">
                              Bạn đã được chuyển từ danh sách chờ sang chờ duyệt. {PROMOTION_NOTICE}
                            </div>
                          ) : effective === 'pending' ? (
                            <div className="mt-2 text-xs text-subtle">
                              Đơn đã nộp và đang chờ Admin xét duyệt — suất tham dự chưa được giữ.
                            </div>
                          ) : effective === 'application_expired' ? (
                            <div className="mt-2 text-xs text-subtle">
                              Sự kiện đã bắt đầu khi đơn vẫn đang chờ duyệt — không thể phê duyệt hoặc rút đơn.
                            </div>
                          ) : reg.status === 'pending' && effective === 'event_completed' ? (
                            <div className="mt-2 text-xs text-subtle">
                              Sự kiện đã kết thúc khi đơn vẫn đang chờ duyệt.
                            </div>
                          ) : reg.status === 'pending' && effective === 'event_cancelled' ? (
                            <div className="mt-2 text-xs text-subtle">
                              Sự kiện đã bị hủy — đơn đang chờ duyệt không còn hiệu lực xét duyệt.
                            </div>
                          ) : null}

                          {reg.application?.reason ? (
                            <div
                              className="mt-2 text-xs"
                              style={{
                                background: 'var(--bg-subtle)',
                                borderRadius: 12,
                                padding: '8px 12px',
                                whiteSpace: 'pre-line',
                              }}
                            >
                              <strong>Lý do tham gia:</strong> {reg.application.reason}
                            </div>
                          ) : null}

                          {reg.application?.review_note ? (
                            <div
                              className="mt-2 text-xs"
                              style={{
                                background:
                                  reg.status === 'rejected'
                                    ? 'var(--destructive-bg)'
                                    : 'var(--bg-subtle)',
                                border:
                                  reg.status === 'rejected'
                                    ? '1px solid var(--destructive-border)'
                                    : undefined,
                                color:
                                  reg.status === 'rejected' ? 'var(--destructive)' : undefined,
                                borderRadius: 12,
                                padding: '8px 12px',
                                whiteSpace: 'pre-line',
                              }}
                            >
                              <strong>Phản hồi xét duyệt:</strong> {reg.application.review_note}
                            </div>
                          ) : null}
                        </div>

                        <div className="flex items-center gap-2 flex-wrap">
                          {canViewTicket ? (
                            <Link
                              to={`/me/participations/${encodeURIComponent(reg.id)}/ticket`}
                              className={
                                effective === 'registered'
                                  ? 'btn btn-primary btn-sm'
                                  : 'btn btn-outline btn-sm'
                              }
                            >
                              <Ticket size={14} aria-hidden="true" />
                              Xem vé
                            </Link>
                          ) : null}
                          <Link to={`/events/${reg.event.id}`} className="btn btn-secondary btn-sm">
                            Xem sự kiện
                          </Link>
                          {canWithdrawPending ? (
                            <Button
                              variant="destructive-outline"
                              size="sm"
                              onClick={() => setCancelTarget(reg)}
                            >
                              Rút đơn
                            </Button>
                          ) : null}
                          {canLeaveWaitlist ? (
                            <Button
                              variant="destructive-outline"
                              size="sm"
                              onClick={() => setCancelTarget(reg)}
                            >
                              Rời danh sách chờ
                            </Button>
                          ) : null}
                          {canCancelConfirmed ? (
                            <Button
                              variant="destructive-outline"
                              size="sm"
                              onClick={() => setCancelTarget(reg)}
                            >
                              Hủy đăng ký
                            </Button>
                          ) : null}
                          {canReapply ? (
                            <Link to={`/events/${reg.event.id}`} className="btn btn-outline btn-sm">
                              Nộp đơn lại
                            </Link>
                          ) : null}
                        </div>
                      </div>
                    </Card>
                  );
                })}
              </div>
              <Pagination meta={regs.meta} onPageChange={setRegPage} />
            </>
          )}
        </div>
      ) : (
        <div className="flex flex-col gap-4">
          <Card compact>
            <div className="flex flex-wrap items-center gap-3">
              <select
                aria-label="Lọc trạng thái đề xuất"
                className="select"
                style={{ width: 'auto', minWidth: 180 }}
                value={subStatus}
                onChange={(e) => {
                  setSubStatus(e.target.value);
                  setSubPage(1);
                }}
              >
                <option value="all">Tất cả trạng thái</option>
                <option value="pending">Chờ duyệt</option>
                <option value="approved">Đã duyệt</option>
                <option value="rejected">Bị từ chối</option>
                <option value="withdrawn">Đã rút</option>
              </select>

              <select
                aria-label="Lọc thời gian sự kiện"
                className="select"
                style={{ width: 'auto', minWidth: 180 }}
                value={subTime}
                onChange={(e) => {
                  setSubTime(e.target.value as 'all' | 'upcoming' | 'past');
                  setSubPage(1);
                }}
              >
                <option value="all">Tất cả thời gian</option>
                <option value="upcoming">Sự kiện sắp tới</option>
                <option value="past">Sự kiện đã qua</option>
              </select>

              <select
                aria-label="Sắp xếp đề xuất"
                className="select"
                style={{ width: 'auto', minWidth: 190 }}
                value={subSort}
                onChange={(e) => {
                  setSubSort(
                    e.target.value as
                      | '-submitted_at'
                      | 'submitted_at'
                      | 'event_starts_at'
                      | '-event_starts_at',
                  );
                  setSubPage(1);
                }}
              >
                <option value="-submitted_at">Mới nộp nhất trước</option>
                <option value="submitted_at">Nộp sớm nhất trước</option>
                <option value="event_starts_at">Sự kiện gần nhất</option>
                <option value="-event_starts_at">Sự kiện xa nhất</option>
              </select>
            </div>
          </Card>

          {subsError ? <Alert tone="destructive">{subsError}</Alert> : null}

          {subsLoading && !subs ? (
            <LoadingState label="Đang tải danh sách đề xuất diễn giả..." />
          ) : !subs || subs.data.length === 0 ? (
            hasSubFilter ? (
              <EmptyState
                title="Không có đề xuất diễn giả phù hợp bộ lọc"
                description="Thử thay đổi bộ lọc trạng thái hoặc khoảng thời gian sự kiện."
                action={
                  <Button
                    variant="outline"
                    onClick={() => {
                      setSubStatus('all');
                      setSubTime('all');
                      setSubSort('-submitted_at');
                      setSubPage(1);
                      if (subEventId) {
                        const next = new URLSearchParams(searchParams);
                        next.delete('event_id');
                        setSearchParams(next, { replace: true });
                      }
                    }}
                  >
                    Xóa bộ lọc
                  </Button>
                }
              />
            ) : (
              <EmptyState
                title="Chưa có đề xuất diễn giả nào"
                description="Chọn một sự kiện đang mở cổng đăng ký diễn giả để gửi chủ đề chia sẻ của bạn."
                action={
                  <Link to="/events" className="btn btn-primary">
                    Tìm sự kiện mở cổng diễn giả
                  </Link>
                }
              />
            )
          ) : (
            <>
              <div className="flex flex-col gap-3">
                {subs.data.map((sub) => {
                  const effective = computeEffectiveSubmissionStatus(
                    sub.status,
                    sub.event.status,
                    sub.effective_status,
                  );
                  const canViewSpeakerTicket =
                    Boolean(sub.participation_id) &&
                    (sub.status === 'approved' ||
                      (sub.status === 'withdrawn' && Boolean(sub.reviewed_at)));
                  return (
                    <Card key={sub.id} compact>
                      <div className="flex items-start justify-between gap-4 flex-wrap">
                        <div style={{ flex: 1, minWidth: 240 }}>
                          <div className="flex items-center gap-2 flex-wrap">
                            <Badge tone={submissionStatusBadgeTone(effective)}>
                              {speakerApplicationStatusLabel(effective)}
                            </Badge>
                            {sub.attendee_fallback?.intent_status ? (
                              <Badge tone="outline">
                                {fallbackStatusLabel(
                                  sub.attendee_fallback.effective_status ??
                                    sub.attendee_fallback.intent_status,
                                  sub.attendee_fallback.activated_participation_status,
                                )}
                              </Badge>
                            ) : null}
                            {sub.file ? (
                              <Badge tone="outline">
                                <FileText size={12} aria-hidden="true" />
                                {sub.file.original_filename}
                              </Badge>
                            ) : null}
                            <span className="text-xs text-subtle tabular-nums">
                              Nộp lúc {formatEventDateTime(sub.submitted_at)}
                            </span>
                          </div>

                          <Link
                            to={`/me/submissions/${sub.id}`}
                            style={{
                              display: 'block',
                              marginTop: 8,
                              fontSize: 16,
                              fontWeight: 600,
                              textDecoration: 'underline',
                            }}
                          >
                            {sub.topic_title}
                          </Link>

                          <div className="text-sm text-muted mt-1">
                            Sự kiện: <strong>{sub.event.title}</strong> ·{' '}
                            <span className="tabular-nums">
                              {formatEventDateTime(sub.event.starts_at)}
                            </span>
                          </div>

                          {sub.status === 'pending' && effective === 'event_completed' ? (
                            <div className="mt-2 text-xs text-subtle">
                              Sự kiện đã kết thúc khi đề xuất đang chờ duyệt — không thể chỉnh sửa,
                              rút hoặc tải slide mới; slide hiện có (nếu còn trong thời hạn lưu trữ)
                              vẫn có thể tải xuống.
                            </div>
                          ) : sub.status === 'pending' && effective === 'event_cancelled' ? (
                            <div className="mt-2 text-xs text-subtle">
                              Sự kiện đã bị hủy — đề xuất không còn hiệu lực xét duyệt, chỉnh sửa
                              hoặc tải slide mới.
                            </div>
                          ) : null}

                          {sub.review_note ? (
                            <div
                              className="mt-2 text-xs"
                              style={{
                                background: 'var(--bg-subtle)',
                                borderRadius: 12,
                                padding: '8px 12px',
                              }}
                            >
                              <strong>Phản hồi xét duyệt:</strong> {sub.review_note}
                            </div>
                          ) : null}
                        </div>

                        <div className="flex items-center gap-2 flex-wrap">
                          {canViewSpeakerTicket ? (
                            <Link
                              to={`/me/participations/${encodeURIComponent(sub.participation_id)}/ticket`}
                              className="btn btn-outline btn-sm"
                            >
                              <Ticket size={14} aria-hidden="true" />
                              Xem vé
                            </Link>
                          ) : null}
                          <Link
                            to={`/me/submissions/${sub.id}`}
                            className="btn btn-primary btn-sm"
                          >
                            Chi tiết &amp; Slide
                          </Link>
                        </div>
                      </div>
                    </Card>
                  );
                })}
              </div>
              <Pagination meta={subs.meta} onPageChange={setSubPage} />
            </>
          )}
        </div>
      )}

      <Modal
        open={Boolean(cancelTarget)}
        title={
          cancelTarget?.status === 'waitlisted'
            ? 'Xác nhận rời danh sách chờ'
            : cancelTarget?.status === 'pending'
              ? 'Xác nhận rút đơn đăng ký'
              : 'Xác nhận hủy đăng ký'
        }
        onClose={() => !cancelling && setCancelTarget(null)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setCancelTarget(null)} disabled={cancelling}>
              {cancelTarget?.status === 'waitlisted'
                ? 'Ở lại danh sách chờ'
                : cancelTarget?.status === 'pending'
                  ? 'Giữ đơn'
                  : 'Giữ đăng ký'}
            </Button>
            <Button
              variant="destructive"
              loading={cancelling}
              onClick={handleConfirmCancelRegistration}
            >
              {cancelTarget?.status === 'waitlisted'
                ? 'Rời danh sách chờ'
                : cancelTarget?.status === 'pending'
                  ? 'Rút đơn'
                  : 'Hủy đăng ký'}
            </Button>
          </>
        }
      >
        <p className="text-muted" style={{ margin: 0 }}>
          {cancelTarget?.status === 'waitlisted'
            ? 'Bạn có chắc muốn rời danh sách chờ của sự kiện '
            : cancelTarget?.status === 'pending'
              ? 'Bạn có chắc muốn rút đơn đăng ký tham dự sự kiện '
              : 'Bạn có chắc muốn hủy đăng ký tham dự sự kiện '}
          <strong>{cancelTarget?.event.title}</strong>?
        </p>
      </Modal>
    </div>
  );
}
