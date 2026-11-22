import { Link } from "react-router-dom";
import { useRef } from "react";
import { ScrollText } from "lucide-react";
import { AdminPage } from "../../../components/admin/AdminPage";
import { AdminEventAttendeesTab } from "../../../components/admin/AdminEventAttendeesTab";
import { AdminEventHeaderStats } from "../../../components/admin/AdminEventHeaderStats";
import { AdminEventLifecycleModals } from "../../../components/admin/AdminEventLifecycleModals";
import { AdminEventNotificationsTab } from "../../../components/admin/AdminEventNotificationsTab";
import { AdminEventSubmissionsTab } from "../../../components/admin/AdminEventSubmissionsTab";
import { AdminEventAnnouncementsSection } from "../../../components/announcements/AdminEventAnnouncementsSection";
import { CloneEventModal } from "../../../components/admin/CloneEventModal";
import { ManualEmailModal } from "../../../components/admin/ManualEmailModal";
import { AdminEventFeedbackTab } from "../../../components/feedback/AdminEventFeedbackTab";
import { Alert } from "../../../components/ui/Alert";
import { Button } from "../../../components/ui/Button";
import { Toggle } from "../../../components/ui/Toggle";
import { apiFetch } from "../../../lib/api";
import type { NotificationSummaryView } from "../../../types/api";
import type { AdminEventDetailModel } from "./useAdminEventDetail";

export function AdminEventDetailView({
  model,
}: {
  model: AdminEventDetailModel;
}) {
  const {
    user,
    nowMs,
    event,
    activeTab,
    setActiveTab,
    attendeeStatus,
    setAttendeeStatus,
    attendeeStaleOnly,
    setAttendeeStaleOnly,
    attendeeSearchInput,
    setAttendeeSearchInput,
    attendeeSort,
    setAttendeeSort,
    setAttendeePage,
    attendees,
    attendeesLoading,
    csvInclude,
    setCsvInclude,
    exportingCsv,
    submissions,
    setSubPage,
    subsLoading,
    notifSummary,
    setNotifSummary,
    publishOpen,
    setPublishOpen,
    cancelOpen,
    setCancelOpen,
    cancelReason,
    setCancelReason,
    deleteOpen,
    setDeleteOpen,
    deleteError,
    setDeleteError,
    cloneOpen,
    setCloneOpen,
    manualEmailOpen,
    setManualEmailOpen,
    busyAction,
    actionError,
    actionSuccess,
    handleExportRosterCsv,
    handlePublish,
    handleCancelEvent,
    handleDeleteDraft,
    refreshAfterBatchReview,
    capacityBreakdown,
    capacityError,
    adjustOpen,
    setAdjustOpen,
    adjustCapacityInput,
    setAdjustCapacityInput,
    adjustVenueLimitInput,
    setAdjustVenueLimitInput,
    adjustReasonInput,
    setAdjustReasonInput,
    adjustFieldErrors,
    setAdjustFieldErrors,
    adjustFormError,
    adjustSubmitting,
    extraSlotFilter,
    setExtraSlotFilter,
    setExtraSlotsPage,
    extraSlots,
    extraSlotsLoading,
    extraSlotsError,
    revokeTarget,
    setRevokeTarget,
    revokeReason,
    setRevokeReason,
    revokeError,
    setRevokeError,
    revoking,
    openAdjustModal,
    handleAdjustCapacitySubmit,
    openRevokeModal,
    handleRevokeSubmit,
  } = model;
  const cloneTriggerRef = useRef<HTMLButtonElement | null>(null);
  if (!event) return null;
  const eventStalledCount =
    'stalled_pending_count' in event ? event.stalled_pending_count : 0;
  const eventStaleCount =
    'stale_pending_count' in event ? event.stale_pending_count : 0;
  const stalePendingCount =
    capacityBreakdown?.stalled_pending_count ??
    attendees?.summary?.stale_pending_count ??
    eventStalledCount ??
    eventStaleCount ??
    0;
  return (
    <AdminPage>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <Button asChild variant="outline" size="sm">
          <Link to="/admin/events">← Admin events</Link>
        </Button>
        <div className="ui-flex ui-flex-wrap ui-gap-2">
          <Button asChild variant="outline" size="sm">
            <Link
              to={`/admin/audit-logs?target_type=event&target_id=${encodeURIComponent(event.id)}`}
            >
              <ScrollText size={14} aria-hidden="true" />
              View audit log
            </Link>
          </Button>
          <Button asChild variant="secondary" size="sm">
            <Link to={`/events/${event.id}`}>View public page</Link>
          </Button>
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
        onOpenClone={(trigger) => {
          cloneTriggerRef.current = trigger;
          setCloneOpen(true);
        }}
        onOpenPublish={() => setPublishOpen(true)}
        onOpenDelete={() => {
          setDeleteError(null);
          setDeleteOpen(true);
        }}
        onOpenCancel={() => setCancelOpen(true)}
        onOpenAdjustModal={openAdjustModal}
        onCloseAdjustModal={() => setAdjustOpen(false)}
        onAdjustCapacityInputChange={(val) => {
          setAdjustCapacityInput(val);
          if (adjustFieldErrors.capacity) {
            setAdjustFieldErrors((prev) => ({ ...prev, capacity: "" }));
          }
        }}
        onAdjustVenueLimitInputChange={(val) => {
          setAdjustVenueLimitInput(val);
          if (adjustFieldErrors.venue_capacity_limit) {
            setAdjustFieldErrors((prev) => ({
              ...prev,
              venue_capacity_limit: "",
            }));
          }
        }}
        onAdjustReasonInputChange={(val) => {
          setAdjustReasonInput(val);
          if (adjustFieldErrors.reason) {
            setAdjustFieldErrors((prev) => ({ ...prev, reason: "" }));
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

      <div
        className="min-w-0 overflow-x-auto pb-1"
        role="region"
        aria-label="Event management sections"
        tabIndex={0}
      >
        <div
          className="ui-flex ui-gap-1 w-max rounded-lg bg-surface-muted p-1"
          role="tablist"
          aria-label="Event management content"
        >
          <Toggle
            role="tab"
            variant="tab"
            selected={activeTab === "attendees"}
            aria-selected={activeTab === "attendees"}
            onClick={() => setActiveTab("attendees")}
          >
            Attendees ({attendees?.meta.total_items ?? 0})
          </Toggle>
          <Toggle
            role="tab"
            variant="tab"
            selected={activeTab === "submissions"}
            aria-selected={activeTab === "submissions"}
            onClick={() => setActiveTab("submissions")}
          >
            Speaker proposals ({submissions?.meta.total_items ?? 0})
          </Toggle>
          <Toggle
            role="tab"
            variant="tab"
            selected={activeTab === "notifications"}
            aria-selected={activeTab === "notifications"}
            onClick={() => setActiveTab("notifications")}
          >
            Email notifications
          </Toggle>
          <Toggle
            role="tab"
            variant="tab"
            selected={activeTab === "feedback"}
            aria-selected={activeTab === "feedback"}
            onClick={() => setActiveTab("feedback")}
          >
            Feedback
          </Toggle>
        </div>
      </div>
      {stalePendingCount > 0 ? (
        <Alert
          tone="warning"
          title="Pending approval backlog"
          action={
            !(
              activeTab === "attendees" &&
              attendeeStatus === "pending" &&
              attendeeStaleOnly
            ) ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  setActiveTab("attendees");
                  setAttendeeStatus("pending");
                  setAttendeeStaleOnly(true);
                  setAttendeePage(1);
                }}
              >
                Filter &gt; 48h
              </Button>
            ) : undefined
          }
        >
          <strong className="tabular-nums">{stalePendingCount}</strong> applications
          have been pending review for over 48 hours. Switch to Pending review to
          filter and process them in batch.
        </Alert>
      ) : null}

      {activeTab === "attendees" ? (
        <AdminEventAttendeesTab
          event={event}
          attendees={attendees}
          attendeesLoading={attendeesLoading}
          attendeeStatus={attendeeStatus}
          attendeeStaleOnly={attendeeStaleOnly}
          stalePendingCount={stalePendingCount}
          attendeeSearchInput={attendeeSearchInput}
          attendeeSort={attendeeSort}
          csvInclude={csvInclude}
          exportingCsv={exportingCsv}
          generalRegisteredCount={
            attendees?.summary?.general_registered ??
            capacityBreakdown?.general_registered_count ??
            event.registered_count
          }
          onSearchInputChange={setAttendeeSearchInput}
          onStatusChange={(status) => {
            setAttendeeStatus(status);
            if (status !== "pending") {
              setAttendeeStaleOnly(false);
            }
            setAttendeePage(1);
          }}
          onToggleStaleOnly={() => {
            const next = !(attendeeStatus === "pending" && attendeeStaleOnly);
            if (next) {
              setAttendeeStatus("pending");
            }
            setAttendeeStaleOnly(next);
            setAttendeePage(1);
          }}
          onSortChange={(sort) => {
            setAttendeeSort(sort);
            setAttendeePage(1);
          }}
          onCsvIncludeChange={setCsvInclude}
          onExportRosterCsv={() => void handleExportRosterCsv()}
          onPageChange={setAttendeePage}
          onBatchRefresh={refreshAfterBatchReview}
        />
      ) : null}
      {activeTab === "submissions" ? (
        <AdminEventSubmissionsTab
          event={event}
          submissions={submissions}
          subsLoading={subsLoading}
          onPageChange={setSubPage}
        />
      ) : null}
      {activeTab === "notifications" ? (
        <div className="ui-flex ui-flex-col ui-gap-6">
          <AdminEventNotificationsTab
            event={event}
            notifSummary={notifSummary}
            onOpenManualEmail={() => setManualEmailOpen(true)}
          />
          <AdminEventAnnouncementsSection event={event} />
        </div>
      ) : null}
      {activeTab === "feedback" ? (
        <AdminEventFeedbackTab eventId={event.id} eventStatus={event.status} />
      ) : null}
      <AdminEventLifecycleModals
        event={event}
        busyAction={busyAction}
        publishOpen={publishOpen}
        cancelOpen={cancelOpen}
        cancelReason={cancelReason}
        deleteOpen={deleteOpen}
        deleteError={deleteError}
        onClosePublish={() => setPublishOpen(false)}
        onConfirmPublish={() => void handlePublish()}
        onCloseCancel={() => setCancelOpen(false)}
        onCancelReasonChange={setCancelReason}
        onConfirmCancel={() => void handleCancelEvent()}
        onCloseDelete={() => {
          setDeleteOpen(false);
          setDeleteError(null);
        }}
        onConfirmDelete={() => void handleDeleteDraft()}
      />

      <CloneEventModal
        open={cloneOpen}
        source={event}
        onClose={() => setCloneOpen(false)}
        returnFocusRef={cloneTriggerRef}
      />

      <ManualEmailModal
        open={manualEmailOpen}
        onClose={() => setManualEmailOpen(false)}
        initialEvent={{
          id: event.id,
          title: event.title,
          status: event.status,
        }}
        onDispatched={() => {
          if (event.status !== "draft") {
            apiFetch<NotificationSummaryView>(
              `/api/v1/admin/events/${encodeURIComponent(event.id)}/notification-summary`,
            )
              .then((ns) => setNotifSummary(ns))
              .catch(() => undefined);
          }
        }}
      />
    </AdminPage>
  );
}
