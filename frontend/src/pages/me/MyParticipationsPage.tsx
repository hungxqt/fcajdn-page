import { useCallback, useEffect, useMemo, useState } from 'react';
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
  computeEffectiveSubmissionStatus,
  formatDateRange,
  formatEventDateTime,
  registrationStatusLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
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
  const [regStatus, setRegStatus] = useState<'all' | 'registered' | 'cancelled'>('all');
  const [regTime, setRegTime] = useState<'upcoming' | 'past' | 'all'>('all');
  const [regPage, setRegPage] = useState(1);
  const [regs, setRegs] = useState<ListResponse<RegistrationView> | null>(null);
  const [regsLoading, setRegsLoading] = useState(true);
  const [regsError, setRegsError] = useState<string | null>(null);
  const [cancelTarget, setCancelTarget] = useState<RegistrationView | null>(null);
  const [cancelling, setCancelling] = useState(false);

  // Speaker submissions filters & state
  const [subStatus, setSubStatus] = useState<string>('all');
  const [subTime, setSubTime] = useState<'all' | 'upcoming' | 'past'>('all');
  const [subPage, setSubPage] = useState(1);
  const [subs, setSubs] = useState<ListResponse<SpeakerSubmissionView> | null>(null);
  const [subsLoading, setSubsLoading] = useState(true);
  const [subsError, setSubsError] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const loadRegistrations = useCallback(async () => {
    await Promise.resolve();
    setRegsLoading(true);
    setRegsError(null);
    try {
      const res = await apiFetch<ListResponse<RegistrationView>>('/api/v1/me/registrations', {
        query: {
          status: regStatus === 'all' ? undefined : regStatus,
          time: regTime,
          sort: '-registered_at',
          page: regPage,
          page_size: 20,
        },
      });
      setRegs(res);
      setNowMs(Date.now());
    } catch (err) {
      setRegsError(getFriendlyErrorMessage(err));
    } finally {
      setRegsLoading(false);
    }
  }, [regStatus, regTime, regPage]);

  const loadSubmissions = useCallback(async () => {
    await Promise.resolve();
    setSubsLoading(true);
    setSubsError(null);
    try {
      const res = await apiFetch<ListResponse<SpeakerSubmissionView>>(
        '/api/v1/me/speaker-submissions',
        {
          query: {
            status: subStatus === 'all' ? undefined : subStatus,
            page: subPage,
            page_size: 20,
          },
        },
      );
      setSubs(res);
      setNowMs(Date.now());
    } catch (err) {
      setSubsError(getFriendlyErrorMessage(err));
    } finally {
      setSubsLoading(false);
    }
  }, [subStatus, subPage]);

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

  const filteredSubmissions = useMemo(() => {
    if (!subs) return [];
    if (subTime === 'all') return subs.data;
    return subs.data.filter((item) => {
      const starts = new Date(item.event.starts_at).getTime();
      return subTime === 'upcoming' ? starts >= nowMs : starts < nowMs;
    });
  }, [subs, subTime, nowMs]);

  const handleConfirmCancelRegistration = async () => {
    if (!cancelTarget) return;
    setCancelling(true);
    setRegsError(null);
    try {
      await apiFetch(`/api/v1/me/registrations/${encodeURIComponent(cancelTarget.id)}/cancel`, {
        method: 'POST',
      });
      setCancelTarget(null);
      await loadRegistrations();
    } catch (err) {
      setCancelTarget(null);
      setRegsError(getFriendlyErrorMessage(err));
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
            Theo dõi vé tham dự sự kiện và các đề xuất diễn giả bạn đã gửi.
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
                  setRegStatus(e.target.value as 'all' | 'registered' | 'cancelled');
                  setRegPage(1);
                }}
              >
                <option value="all">Tất cả trạng thái</option>
                <option value="registered">Đang đăng ký</option>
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
            </div>
          </Card>

          {regsError ? <Alert tone="destructive">{regsError}</Alert> : null}

          {regsLoading && !regs ? (
            <LoadingState label="Đang tải danh sách đăng ký..." />
          ) : !regs || regs.data.length === 0 ? (
            <EmptyState
              title="Bạn chưa có đăng ký tham dự nào"
              description="Tìm sự kiện bạn quan tâm và đặt chỗ ngay."
              action={
                <Link to="/events" className="btn btn-primary">
                  Xem danh sách sự kiện
                </Link>
              }
            />
          ) : (
            <>
              <div className="flex flex-col gap-3">
                {regs.data.map((reg) => {
                  const canCancel =
                    reg.effective_status === 'registered' &&
                    (!reg.can_cancel_until ||
                      new Date(reg.can_cancel_until).getTime() > nowMs);
                  return (
                    <Card key={reg.id} compact>
                      <div className="flex items-start justify-between gap-4 flex-wrap">
                        <div>
                          <div className="flex items-center gap-2 flex-wrap">
                            <Badge
                              tone={
                                reg.effective_status === 'registered'
                                  ? 'ink'
                                  : reg.effective_status === 'event_cancelled' ||
                                      reg.effective_status === 'cancelled'
                                    ? 'destructive'
                                    : 'outline'
                              }
                            >
                              {registrationStatusLabel(reg.effective_status, reg.status)}
                            </Badge>
                            <span className="text-xs text-subtle tabular-nums">
                              Đăng ký lúc {formatEventDateTime(reg.registered_at)}
                            </span>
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
                        </div>

                        <div className="flex items-center gap-2">
                          <Link to={`/events/${reg.event.id}`} className="btn btn-secondary btn-sm">
                            Xem sự kiện
                          </Link>
                          {canCancel ? (
                            <Button
                              variant="destructive-outline"
                              size="sm"
                              onClick={() => setCancelTarget(reg)}
                            >
                              Hủy đăng ký
                            </Button>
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
                onChange={(e) => setSubTime(e.target.value as 'all' | 'upcoming' | 'past')}
              >
                <option value="all">Tất cả thời gian</option>
                <option value="upcoming">Sự kiện sắp tới</option>
                <option value="past">Sự kiện đã qua</option>
              </select>
            </div>
          </Card>

          {subsError ? <Alert tone="destructive">{subsError}</Alert> : null}

          {subsLoading && !subs ? (
            <LoadingState label="Đang tải danh sách đề xuất diễn giả..." />
          ) : filteredSubmissions.length === 0 ? (
            <EmptyState
              title="Chưa có đề xuất diễn giả nào"
              description="Chọn một sự kiện đang mở cổng đăng ký diễn giả để gửi chủ đề chia sẻ của bạn."
              action={
                <Link to="/events" className="btn btn-primary">
                  Tìm sự kiện mở cổng diễn giả
                </Link>
              }
            />
          ) : (
            <>
              <div className="flex flex-col gap-3">
                {filteredSubmissions.map((sub) => {
                  const effective = computeEffectiveSubmissionStatus(
                    sub.status,
                    sub.event.status,
                    sub.effective_status,
                  );
                  return (
                    <Card key={sub.id} compact>
                      <div className="flex items-start justify-between gap-4 flex-wrap">
                        <div style={{ flex: 1, minWidth: 240 }}>
                          <div className="flex items-center gap-2 flex-wrap">
                            <Badge tone={submissionStatusBadgeTone(effective)}>
                              {submissionStatusLabel(effective)}
                            </Badge>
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

                        <div className="flex items-center gap-2">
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
              {subs ? <Pagination meta={subs.meta} onPageChange={setSubPage} /> : null}
            </>
          )}
        </div>
      )}

      <Modal
        open={Boolean(cancelTarget)}
        title="Xác nhận hủy đăng ký"
        onClose={() => !cancelling && setCancelTarget(null)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setCancelTarget(null)} disabled={cancelling}>
              Giữ đăng ký
            </Button>
            <Button
              variant="destructive"
              loading={cancelling}
              onClick={handleConfirmCancelRegistration}
            >
              Hủy đăng ký
            </Button>
          </>
        }
      >
        <p className="text-muted" style={{ margin: 0 }}>
          Bạn có chắc muốn hủy đăng ký tham dự sự kiện <strong>{cancelTarget?.event.title}</strong>?
        </p>
      </Modal>
    </div>
  );
}
