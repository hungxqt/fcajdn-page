import { Link } from 'react-router-dom';
import { ScrollText } from 'lucide-react';
import { AdminEventAttendeesTab } from '../../../components/admin/AdminEventAttendeesTab';
import { AdminEventHeaderStats } from '../../../components/admin/AdminEventHeaderStats';
import { AdminEventLifecycleModals } from '../../../components/admin/AdminEventLifecycleModals';
import { AdminEventNotificationsTab } from '../../../components/admin/AdminEventNotificationsTab';
import { AdminEventSubmissionsTab } from '../../../components/admin/AdminEventSubmissionsTab';
import { CloneEventModal } from '../../../components/admin/CloneEventModal';
import { ManualEmailModal } from '../../../components/admin/ManualEmailModal';
import { AdminEventFeedbackTab } from '../../../components/feedback/AdminEventFeedbackTab';
import { Alert } from '../../../components/ui/Alert';
import { apiFetch } from '../../../lib/api';
import type { NotificationSummaryView } from '../../../types/api';
import type { AdminEventDetailModel } from './useAdminEventDetail';

export function AdminEventDetailView({ model }: { model: AdminEventDetailModel }) {
  const { user, nowMs, event, activeTab, setActiveTab, attendeeStatus, setAttendeeStatus,
    attendeeSearchInput, setAttendeeSearchInput, attendeeSort, setAttendeeSort, setAttendeePage,
    attendees, attendeesLoading, csvInclude, setCsvInclude, exportingCsv, submissions, setSubPage,
    subsLoading, notifSummary, setNotifSummary, publishOpen, setPublishOpen, cancelOpen,
    setCancelOpen, cancelReason, setCancelReason, deleteOpen, setDeleteOpen, cloneOpen,
    setCloneOpen, manualEmailOpen, setManualEmailOpen, busyAction, actionError, actionSuccess,
    handleExportRosterCsv, handlePublish, handleCancelEvent, handleDeleteDraft, capacityBreakdown,
    capacityError, adjustOpen, setAdjustOpen, adjustCapacityInput, setAdjustCapacityInput,
    adjustVenueLimitInput, setAdjustVenueLimitInput, adjustReasonInput, setAdjustReasonInput,
    adjustFieldErrors, setAdjustFieldErrors, adjustFormError, adjustSubmitting, extraSlotFilter,
    setExtraSlotFilter, setExtraSlotsPage, extraSlots, extraSlotsLoading, extraSlotsError,
    revokeTarget, setRevokeTarget, revokeReason, setRevokeReason, revokeError, setRevokeError,
    revoking, openAdjustModal, handleAdjustCapacitySubmit, openRevokeModal, handleRevokeSubmit } = model;
  if (!event) return null;
  return (
    <div className="flex flex-col gap-5">
      <div className="flex items-center justify-between gap-3 flex-wrap">
        <Link to="/admin/events" className="text-sm text-subtle link-underline">
          ← Danh sách sự kiện Admin
        </Link>
        <div className="flex items-center gap-3 flex-wrap">
          <Link
            to={`/admin/audit-logs?target_type=event&target_id=${encodeURIComponent(event.id)}`}
            className="text-sm text-subtle link-underline inline-flex items-center gap-1"
          >
            <ScrollText size={14} aria-hidden="true" />
            Xem nhật ký quản trị
          </Link>
          <Link to={`/events/${event.id}`} className="text-sm text-subtle link-underline">
            Xem trang công khai
          </Link>
        </div>
      </div>

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

      <AdminEventHeaderStats
        event={event}
        attendeeSummary={attendees?.summary}
        user={user}
        nowMs={nowMs}
        capacityBreakdown={capacityBreakdown}
        capacityError={capacityError}
        extraSlots={extraSlots}
        extraSlotsLoading={extraSlotsLoading}
        extraSlotsError={extraSlotsError}
        extraSlotFilter={extraSlotFilter}
        adjustOpen={adjustOpen}
        adjustCapacityInput={adjustCapacityInput}
        adjustVenueLimitInput={adjustVenueLimitInput}
        adjustReasonInput={adjustReasonInput}
        adjustFieldErrors={adjustFieldErrors}
        adjustFormError={adjustFormError}
        adjustSubmitting={adjustSubmitting}
        revokeTarget={revokeTarget}
        revokeReason={revokeReason}
        revokeError={revokeError}
        revoking={revoking}
        onOpenClone={() => setCloneOpen(true)}
        onOpenPublish={() => setPublishOpen(true)}
        onOpenDelete={() => setDeleteOpen(true)}
        onOpenCancel={() => setCancelOpen(true)}
        onOpenAdjustModal={openAdjustModal}
        onCloseAdjustModal={() => setAdjustOpen(false)}
        onAdjustCapacityInputChange={(val) => {
          setAdjustCapacityInput(val);
          if (adjustFieldErrors.capacity) {
            setAdjustFieldErrors((prev) => ({ ...prev, capacity: '' }));
          }
        }}
        onAdjustVenueLimitInputChange={(val) => {
          setAdjustVenueLimitInput(val);
          if (adjustFieldErrors.venue_capacity_limit) {
            setAdjustFieldErrors((prev) => ({ ...prev, venue_capacity_limit: '' }));
          }
        }}
        onAdjustReasonInputChange={(val) => {
          setAdjustReasonInput(val);
          if (adjustFieldErrors.reason) {
            setAdjustFieldErrors((prev) => ({ ...prev, reason: '' }));
          }
        }}
        onSubmitAdjustCapacity={(e) => void handleAdjustCapacitySubmit(e)}
        onExtraSlotFilterChange={(filter) => {
          setExtraSlotFilter(filter);
          setExtraSlotsPage(1);
        }}
        onExtraSlotsPageChange={setExtraSlotsPage}
        onOpenRevokeModal={openRevokeModal}
        onCloseRevokeModal={() => setRevokeTarget(null)}
        onRevokeReasonChange={(val) => {
          setRevokeReason(val);
          if (revokeError) setRevokeError(null);
        }}
        onSubmitRevoke={(e) => void handleRevokeSubmit(e)}
      />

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
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'feedback'}
          className={`tab-btn ${activeTab === 'feedback' ? 'active' : ''}`}
          onClick={() => setActiveTab('feedback')}
        >
          Đánh giá
        </button>
      </div>

      {activeTab === 'attendees' ? (
        <AdminEventAttendeesTab
          event={event}
          attendees={attendees}
          attendeesLoading={attendeesLoading}
          attendeeStatus={attendeeStatus}
          attendeeSearchInput={attendeeSearchInput}
          attendeeSort={attendeeSort}
          csvInclude={csvInclude}
          exportingCsv={exportingCsv}
          onSearchInputChange={setAttendeeSearchInput}
          onStatusChange={(status) => {
            setAttendeeStatus(status);
            setAttendeePage(1);
          }}
          onSortChange={(sort) => {
            setAttendeeSort(sort);
            setAttendeePage(1);
          }}
          onCsvIncludeChange={setCsvInclude}
          onExportRosterCsv={() => void handleExportRosterCsv()}
          onPageChange={setAttendeePage}
        />
      ) : null}

      {activeTab === 'submissions' ? (
        <AdminEventSubmissionsTab
          event={event}
          submissions={submissions}
          subsLoading={subsLoading}
          onPageChange={setSubPage}
        />
      ) : null}

      {activeTab === 'notifications' ? (
        <AdminEventNotificationsTab
          event={event}
          notifSummary={notifSummary}
          onOpenManualEmail={() => setManualEmailOpen(true)}
        />
      ) : null}

      {activeTab === 'feedback' ? (
        <AdminEventFeedbackTab eventId={event.id} eventStatus={event.status} />
      ) : null}

      <AdminEventLifecycleModals
        event={event}
        busyAction={busyAction}
        publishOpen={publishOpen}
        cancelOpen={cancelOpen}
        cancelReason={cancelReason}
        deleteOpen={deleteOpen}
        onClosePublish={() => setPublishOpen(false)}
        onConfirmPublish={() => void handlePublish()}
        onCloseCancel={() => setCancelOpen(false)}
        onCancelReasonChange={setCancelReason}
        onConfirmCancel={() => void handleCancelEvent()}
        onCloseDelete={() => setDeleteOpen(false)}
        onConfirmDelete={() => void handleDeleteDraft()}
      />

      <CloneEventModal
        open={cloneOpen}
        source={event}
        onClose={() => setCloneOpen(false)}
      />

      <ManualEmailModal
        open={manualEmailOpen}
        onClose={() => setManualEmailOpen(false)}
        initialEvent={{ id: event.id, title: event.title, status: event.status }}
        onDispatched={() => {
          if (event.status !== 'draft') {
            apiFetch<NotificationSummaryView>(
              `/api/v1/admin/events/${encodeURIComponent(event.id)}/notification-summary`,
            )
              .then((ns) => setNotifSummary(ns))
              .catch(() => undefined);
          }
        }}
      />
    </div>
  );
}
