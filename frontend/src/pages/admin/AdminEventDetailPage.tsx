import { useCallback, useEffect, useState } from 'react';
import { Link, useNavigate, useParams } from 'react-router-dom';
import { Edit3, Globe, QrCode, Trash2, XCircle } from 'lucide-react';
import { Badge, Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Alert } from '../../components/ui/Alert';
import { Modal } from '../../components/ui/Modal';
import { TextareaField } from '../../components/ui/FormFields';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Pagination } from '../../components/ui/Pagination';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  computeEffectiveRegistrationStatus,
  computeEffectiveSubmissionStatus,
  eventStatusBadgeTone,
  eventStatusLabel,
  formatDateRange,
  formatEventDateTime,
  formatLocationLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
  submissionStatusBadgeTone,
  submissionStatusLabel,
} from '../../lib/format';
import type {
  AdminSpeakerSubmissionSummaryView,
  AttendeeListResponse,
  EventView,
  ListResponse,
  NotificationSummaryView,
  RegistrationStatus,
} from '../../types/api';

export function AdminEventDetailPage() {
  const { eventId } = useParams<{ eventId: string }>();
  const navigate = useNavigate();

  const [event, setEvent] = useState<EventView | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);

  const [activeTab, setActiveTab] = useState<'attendees' | 'submissions' | 'notifications'>(
    'attendees',
  );

  // Attendees
  const [attendeeStatus, setAttendeeStatus] = useState<RegistrationStatus>('registered');
  const [attendeeSort, setAttendeeSort] = useState<'-applied_at' | 'applied_at'>('-applied_at');
  const [attendeePage, setAttendeePage] = useState(1);
  const [attendees, setAttendees] = useState<AttendeeListResponse | null>(null);
  const [attendeesLoading, setAttendeesLoading] = useState(false);

  // Submissions for this event
  const [submissions, setSubmissions] =
    useState<ListResponse<AdminSpeakerSubmissionSummaryView> | null>(null);
  const [subPage, setSubPage] = useState(1);
  const [subsLoading, setSubsLoading] = useState(false);

  // Notification summary
  const [notifSummary, setNotifSummary] = useState<NotificationSummaryView | null>(null);

  // Lifecycle modals
  const [publishOpen, setPublishOpen] = useState(false);
  const [cancelOpen, setCancelOpen] = useState(false);
  const [cancelReason, setCancelReason] = useState('');
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [busyAction, setBusyAction] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);

  const loadEvent = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setLoading(true);
    setLoadError(null);
    try {
      const ev = await apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(eventId)}`);
      setEvent(ev);
      if (ev.status !== 'draft') {
        apiFetch<NotificationSummaryView>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/notification-summary`,
        )
          .then((ns) => setNotifSummary(ns))
          .catch(() => undefined);
      }
    } catch (err) {
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      setLoading(false);
    }
  }, [eventId]);

  const loadAttendees = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setAttendeesLoading(true);
    try {
      const res = await apiFetch<AttendeeListResponse>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/registrations`,
        {
          query: {
            status: attendeeStatus,
            sort: attendeeSort,
            page: attendeePage,
            page_size: 20,
          },
        },
      );
      setAttendees(res);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setAttendeesLoading(false);
    }
  }, [eventId, attendeeStatus, attendeeSort, attendeePage]);

  const loadEventSubmissions = useCallback(async () => {
    if (!eventId) return;
    await Promise.resolve();
    setSubsLoading(true);
    try {
      const res = await apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>(
        '/api/v1/admin/speaker-submissions',
        {
          query: {
            event_id: eventId,
            sort: '-submitted_at',
            page: subPage,
            page_size: 20,
          },
        },
      );
      setSubmissions(res);
    } catch (err) {
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setSubsLoading(false);
    }
  }, [eventId, subPage]);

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
      if (active) void loadAttendees();
    });
    return () => {
      active = false;
    };
  }, [loadAttendees]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void loadEventSubmissions();
    });
    return () => {
      active = false;
    };
  }, [loadEventSubmissions]);

  const handlePublish = async () => {
    if (!event) return;
    setBusyAction(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await apiFetch<EventView>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/publish`,
        { method: 'POST' },
      );
      setEvent(updated);
      setPublishOpen(false);
      setActionSuccess('Đã công bố sự kiện và đưa thông báo vào hàng đợi gửi email.');
      void loadEvent();
    } catch (err) {
      setPublishOpen(false);
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setBusyAction(false);
    }
  };

  const handleCancelEvent = async () => {
    if (!event) return;
    if (!cancelReason.trim()) {
      setActionError('Vui lòng nhập lý do hủy sự kiện.');
      return;
    }
    setBusyAction(true);
    setActionError(null);
    setActionSuccess(null);
    try {
      const updated = await apiFetch<EventView>(
        `/api/v1/admin/events/${encodeURIComponent(event.id)}/cancel`,
        { method: 'POST', body: { reason: cancelReason.trim() } },
      );
      setEvent(updated);
      setCancelOpen(false);
      setCancelReason('');
      setActionSuccess('Sự kiện đã được hủy.');
      void loadEvent();
    } catch (err) {
      setCancelOpen(false);
      setActionError(getFriendlyErrorMessage(err));
    } finally {
      setBusyAction(false);
    }
  };

  const handleDeleteDraft = async () => {
    if (!event) return;
    setBusyAction(true);
    setActionError(null);
    try {
      await apiFetch(`/api/v1/admin/events/${encodeURIComponent(event.id)}`, {
        method: 'DELETE',
      });
      navigate('/admin/events', { replace: true });
    } catch (err) {
      setDeleteOpen(false);
      setActionError(getFriendlyErrorMessage(err));
      setBusyAction(false);
    }
  };

  if (loading && !event) {
    return <LoadingState label="Đang tải chi tiết sự kiện..." />;
  }

  if (loadError || !event) {
    return <Alert tone="destructive">{loadError || 'Không tìm thấy sự kiện.'}</Alert>;
  }

  return (
    <div className="flex flex-col gap-5">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link to="/admin/events" className="text-sm text-subtle" style={{ textDecoration: 'underline' }}>
          ← Danh sách sự kiện Admin
        </Link>
        <Link to={`/events/${event.id}`} className="text-sm text-subtle" style={{ textDecoration: 'underline' }}>
          Xem trang công khai
        </Link>
      </div>

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

      <Card>
        <div className="flex items-start justify-between gap-4 flex-wrap">
          <div>
            <Badge tone={eventStatusBadgeTone(event.status)}>
              {eventStatusLabel(event.status)}
            </Badge>
            <h1 className="page-title mt-3">{event.title}</h1>
            <div className="text-sm text-muted mt-2 tabular-nums">
              {formatDateRange(event.starts_at, event.ends_at)} ·{' '}
              {formatLocationLabel(event.location)}
            </div>
            {event.location.online_url ? (
              <div className="text-xs text-subtle mt-1">URL trực tuyến: {event.location.online_url}</div>
            ) : null}
          </div>

          <div className="flex items-center gap-2 flex-wrap">
            <Link
              to={`/admin/check-in?event_id=${encodeURIComponent(event.id)}`}
              className="btn btn-secondary btn-sm"
            >
              <QrCode size={14} aria-hidden="true" />
              Check-in
            </Link>
            {event.status === 'draft' || event.status === 'published' ? (
              <Link to={`/admin/events/${event.id}/edit`} className="btn btn-outline btn-sm">
                <Edit3 size={14} />
                Chỉnh sửa
              </Link>
            ) : null}
            {event.status === 'draft' ? (
              <>
                <Button size="sm" onClick={() => setPublishOpen(true)}>
                  <Globe size={14} />
                  Công bố
                </Button>
                <Button
                  variant="destructive-outline"
                  size="sm"
                  onClick={() => setDeleteOpen(true)}
                >
                  <Trash2 size={14} />
                  Xóa nháp
                </Button>
              </>
            ) : null}
            {event.status === 'published' ? (
              <Button
                variant="destructive-outline"
                size="sm"
                onClick={() => setCancelOpen(true)}
              >
                <XCircle size={14} />
                Hủy sự kiện
              </Button>
            ) : null}
          </div>
        </div>

        <div
          className="mt-5"
          style={{
            display: 'grid',
            gridTemplateColumns: 'repeat(auto-fit, minmax(170px, 1fr))',
            gap: 14,
          }}
        >
          <div className="stat-card">
            <div className="stat-label">Đơn chờ duyệt</div>
            <div className="stat-value">
              {attendees?.summary?.pending ?? event.pending_application_count ?? 0}
            </div>
            <Link
              to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
              className="text-xs underline mt-1"
              style={{ display: 'inline-block' }}
            >
              Mở hàng chờ duyệt
            </Link>
          </div>
          <div className="stat-card">
            <div className="stat-label">Đã xác nhận</div>
            <div className="stat-value">
              {event.registered_count} / {event.capacity}
            </div>
          </div>
          <div className="stat-card">
            <div className="stat-label">Chỗ còn lại</div>
            <div className="stat-value">{event.seats_remaining}</div>
          </div>
          <div className="stat-card">
            <div className="stat-label">Diễn giả đã duyệt</div>
            <div className="stat-value">
              {event.approved_speaker_count}
              {event.max_speakers ? ` / ${event.max_speakers}` : ''}
            </div>
          </div>
          <div className="stat-card">
            <div className="stat-label">Cổng diễn giả</div>
            <div className="stat-value" style={{ fontSize: 18 }}>
              {event.speaker_application_window.enabled
                ? event.speaker_application_window.is_open
                  ? 'Đang mở'
                  : 'Đã đóng'
                : 'Tắt'}
            </div>
          </div>
        </div>
      </Card>

      <div className="tabs" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'attendees'}
          className={`tab-btn ${activeTab === 'attendees' ? 'active' : ''}`}
          onClick={() => setActiveTab('attendees')}
        >
          Người tham dự ({attendees?.meta.total_items ?? 0})
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'submissions'}
          className={`tab-btn ${activeTab === 'submissions' ? 'active' : ''}`}
          onClick={() => setActiveTab('submissions')}
        >
          Đề xuất diễn giả ({submissions?.meta.total_items ?? 0})
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'notifications'}
          className={`tab-btn ${activeTab === 'notifications' ? 'active' : ''}`}
          onClick={() => setActiveTab('notifications')}
        >
          Thông báo email
        </button>
      </div>

      {activeTab === 'attendees' ? (
        <div className="flex flex-col gap-4">
          <Card compact>
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-wrap items-center gap-2">
                <select
                  aria-label="Lọc trạng thái người tham dự"
                  className="select"
                  style={{ width: 'auto', minWidth: 210 }}
                  value={attendeeStatus}
                  onChange={(e) => {
                    setAttendeeStatus(e.target.value as RegistrationStatus);
                    setAttendeePage(1);
                  }}
                >
                  <option value="pending">
                    Chờ duyệt
                    {attendees?.summary ? ` (${attendees.summary.pending})` : ''}
                  </option>
                  <option value="registered">
                    Đã được duyệt
                    {attendees?.summary ? ` (${attendees.summary.registered})` : ''}
                  </option>
                  <option value="rejected">
                    Bị từ chối
                    {attendees?.summary ? ` (${attendees.summary.rejected})` : ''}
                  </option>
                  <option value="cancelled">
                    Đã hủy
                    {attendees?.summary ? ` (${attendees.summary.cancelled})` : ''}
                  </option>
                </select>

                <select
                  aria-label="Sắp xếp người tham dự"
                  className="select"
                  style={{ width: 'auto', minWidth: 170 }}
                  value={attendeeSort}
                  onChange={(e) => {
                    setAttendeeSort(e.target.value as '-applied_at' | 'applied_at');
                    setAttendeePage(1);
                  }}
                >
                  <option value="-applied_at">Mới nhất trước</option>
                  <option value="applied_at">Cũ nhất trước</option>
                </select>
              </div>

              <Link
                to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
                className="btn btn-outline btn-sm"
              >
                Mở hàng chờ duyệt
              </Link>
            </div>
          </Card>

          {attendeesLoading && !attendees ? (
            <LoadingState label="Đang tải danh sách người tham dự..." />
          ) : !attendees || attendees.data.length === 0 ? (
            <EmptyState title="Chưa có người tham dự trong mục này" />
          ) : (
            <>
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>Họ tên</th>
                      <th>Email</th>
                      <th>Trạng thái</th>
                      <th>Lý do tham gia</th>
                      <th>Thời gian</th>
                      <th>Thao tác</th>
                    </tr>
                  </thead>
                  <tbody>
                    {attendees.data.map((row) => {
                      const effectiveStatus = computeEffectiveRegistrationStatus(
                        row.status,
                        event.status,
                        event.starts_at,
                        row.effective_status,
                      );
                      const reasonText = row.application?.reason?.trim();
                      const reasonChars = reasonText ? Array.from(reasonText) : [];
                      const previewReason =
                        reasonChars.length > 90
                          ? `${reasonChars.slice(0, 90).join('')}…`
                          : reasonText;
                      return (
                        <tr key={row.id}>
                          <td className="font-medium">{row.attendee.name}</td>
                          <td>{row.attendee.email}</td>
                          <td>
                            <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                              {registrationStatusLabel(effectiveStatus, row.status)}
                            </Badge>
                          </td>
                          <td className="text-xs text-muted" style={{ maxWidth: 260 }}>
                            {previewReason || 'Đăng ký trực tiếp (phiên bản trước)'}
                          </td>
                          <td className="tabular-nums text-xs text-muted">
                            {row.applied_at ? (
                              <div>Nộp: {formatEventDateTime(row.applied_at)}</div>
                            ) : null}
                            {row.registered_at ? (
                              <div>
                                Duyệt: {formatEventDateTime(row.registered_at)}
                              </div>
                            ) : (
                              <div>Duyệt: —</div>
                            )}
                          </td>
                          <td>
                            <Link
                              to={`/admin/registrations/${row.id}`}
                              className="btn btn-outline btn-sm"
                            >
                              Chi tiết
                            </Link>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
              <Pagination meta={attendees.meta} onPageChange={setAttendeePage} />
            </>
          )}
        </div>
      ) : null}

      {activeTab === 'submissions' ? (
        <div className="flex flex-col gap-4">
          {subsLoading && !submissions ? (
            <LoadingState label="Đang tải đề xuất diễn giả..." />
          ) : !submissions || submissions.data.length === 0 ? (
            <EmptyState title="Chưa có đề xuất diễn giả nào cho sự kiện này" />
          ) : (
            <>
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>Chủ đề</th>
                      <th>Ứng viên</th>
                      <th>Trạng thái</th>
                      <th>Slide</th>
                      <th>Thao tác</th>
                    </tr>
                  </thead>
                  <tbody>
                    {submissions.data.map((sub) => {
                      const effectiveStatus = computeEffectiveSubmissionStatus(
                        sub.status,
                        sub.event?.status ?? event.status,
                        sub.effective_status,
                      );
                      const canReviewSub =
                        sub.status === 'pending' &&
                        (sub.event?.status ?? event.status) === 'published';

                      return (
                        <tr key={sub.id}>
                          <td className="font-medium">{sub.topic_title}</td>
                          <td>
                            <div>{sub.applicant.name}</div>
                            <div className="text-xs text-subtle">{sub.applicant.email}</div>
                          </td>
                          <td>
                            <Badge tone={submissionStatusBadgeTone(effectiveStatus)}>
                              {submissionStatusLabel(effectiveStatus)}
                            </Badge>
                          </td>
                          <td>{sub.has_file ? 'Có tệp' : 'Chưa có'}</td>
                          <td>
                            <Link
                              to={`/admin/submissions/${sub.id}`}
                              className={
                                canReviewSub
                                  ? 'btn btn-primary btn-sm'
                                  : 'btn btn-secondary btn-sm'
                              }
                            >
                              {canReviewSub ? 'Xem & Duyệt' : 'Xem chi tiết'}
                            </Link>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
              <Pagination meta={submissions.meta} onPageChange={setSubPage} />
            </>
          )}
        </div>
      ) : null}

      {activeTab === 'notifications' ? (
        <Card>
          <h2 className="section-title">Tiến độ gửi thông báo email công bố</h2>
          {notifSummary ? (
            <div className="grid-4 mt-3">
              <div className="stat-card">
                <div className="stat-label">Trạng thái Outbox</div>
                <div className="stat-value" style={{ fontSize: 18 }}>
                  {notifSummary.outbox_status ?? 'Chưa kích hoạt'}
                </div>
              </div>
              <div className="stat-card">
                <div className="stat-label">Tổng người nhận</div>
                <div className="stat-value">{notifSummary.total}</div>
              </div>
              <div className="stat-card">
                <div className="stat-label">Đã gửi</div>
                <div className="stat-value">{notifSummary.sent}</div>
              </div>
              <div className="stat-card">
                <div className="stat-label">Thất bại / Bỏ qua</div>
                <div className="stat-value">
                  {notifSummary.failed} / {notifSummary.skipped}
                </div>
              </div>
            </div>
          ) : (
            <p className="text-muted" style={{ margin: 0 }}>
              Chưa có thống kê gửi email (sự kiện ở trạng thái bản nháp).
            </p>
          )}
          <div className="mt-4">
            <Link to={`/admin/notifications?event_id=${event.id}`} className="btn btn-outline btn-sm">
              Xem chi tiết nhật ký gửi email
            </Link>
          </div>
        </Card>
      ) : null}

      <Modal
        open={publishOpen}
        title="Công bố sự kiện"
        onClose={() => !busyAction && setPublishOpen(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setPublishOpen(false)} disabled={busyAction}>
              Hủy
            </Button>
            <Button loading={busyAction} onClick={handlePublish}>
              Xác nhận công bố
            </Button>
          </>
        }
      >
        <p className="text-muted" style={{ margin: 0 }}>
          Sau khi công bố <strong>{event.title}</strong>, sự kiện sẽ hiển thị công khai và hệ thống sẽ gửi email thông báo tới người dùng đã đăng ký nhận tin.
        </p>
      </Modal>

      <Modal
        open={cancelOpen}
        title="Hủy sự kiện"
        onClose={() => !busyAction && setCancelOpen(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setCancelOpen(false)} disabled={busyAction}>
              Quay lại
            </Button>
            <Button variant="destructive" loading={busyAction} onClick={handleCancelEvent}>
              Xác nhận hủy sự kiện
            </Button>
          </>
        }
      >
        <TextareaField
          id="cancel-event-reason"
          label="Lý do hủy sự kiện"
          required
          placeholder="Nhập lý do hiển thị cho người tham dự và diễn giả..."
          value={cancelReason}
          onChange={(e) => setCancelReason(e.target.value)}
        />
      </Modal>

      <Modal
        open={deleteOpen}
        title="Xóa bản nháp sự kiện"
        onClose={() => !busyAction && setDeleteOpen(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setDeleteOpen(false)} disabled={busyAction}>
              Giữ lại
            </Button>
            <Button variant="destructive" loading={busyAction} onClick={handleDeleteDraft}>
              Xóa vĩnh viễn
            </Button>
          </>
        }
      >
        <p className="text-muted" style={{ margin: 0 }}>
          Bạn có chắc chắn muốn xóa bản nháp <strong>{event.title}</strong>? Thao tác này không thể hoàn tác.
        </p>
      </Modal>
    </div>
  );
}
