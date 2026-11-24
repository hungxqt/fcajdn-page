import { Link } from "react-router-dom";
import { useRef } from "react";
import { ScrollText } from "lucide-react";
import { AdminPage } from "../../../components/admin/AdminPage";
import { AdminEventAttendeesTab } from "../../../components/admin/AdminEventAttendeesTab";
import { AdminEventAgendaTab } from "../../../components/admin/AdminEventAgendaTab";
import { AdminEventHeaderStats } from "../../../components/admin/AdminEventHeaderStats";
import { AdminEventIntakeTab } from "../../../components/admin/AdminEventIntakeTab";
import { AdminEventLifecycleModals } from "../../../components/admin/AdminEventLifecycleModals";
import { AdminEventNotificationsTab } from "../../../components/admin/AdminEventNotificationsTab";
import { AdminEventLiveOpsTab } from "../../../components/admin/AdminEventLiveOpsTab";
import { AdminEventRecapTab } from "../../../components/admin/AdminEventRecapTab";
import { AdminEventStaffTab } from "../../../components/admin/AdminEventStaffTab";
import { AdminEventSubmissionsTab } from "../../../components/admin/AdminEventSubmissionsTab";
import { AdminEventAnnouncementsSection } from "../../../components/announcements/AdminEventAnnouncementsSection";
import { CloneEventModal } from "../../../components/admin/CloneEventModal";
import { ManualEmailModal } from "../../../components/admin/ManualEmailModal";
import { AdminEventFeedbackTab } from "../../../components/feedback/AdminEventFeedbackTab";
import { CuratedRegistrationControls } from "./CuratedRegistrationControls";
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
    loadAttendees,
    loadEvent,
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
  } = model;
  const cloneTriggerRef = useRef<HTMLButtonElement | null>(null);
  if (!event) return null;
  const stalePendingCount =
    attendees?.summary?.stale_pending_count ??
    event.stale_pending_count ??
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
      />

      <CuratedRegistrationControls
        eventId={event.id}
        eventStatus={event.status}
        onUpdated={() => Promise.all([loadEvent(), loadAttendees()]).then(() => undefined)}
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
            selected={activeTab === "agenda"}
            aria-selected={activeTab === "agenda"}
            onClick={() => setActiveTab("agenda")}
          >
            Agenda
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
          <Toggle
            role="tab"
            variant="tab"
            selected={activeTab === "recap"}
            aria-selected={activeTab === "recap"}
            onClick={() => setActiveTab("recap")}
          >
            Recap &amp; recording
          </Toggle>
          <Toggle
            role="tab"
            variant="tab"
            selected={activeTab === "live"}
            aria-selected={activeTab === "live"}
            onClick={() => setActiveTab("live")}
          >
            Live Q&amp;A &amp; map
          </Toggle>
          <Toggle
            role="tab"
            variant="tab"
            selected={activeTab === "intake"}
            aria-selected={activeTab === "intake"}
            onClick={() => setActiveTab("intake")}
          >
            Intake questions{event.intake_questions?.length ? ` (${event.intake_questions.length})` : ""}
          </Toggle>
          {model.user?.role === "admin" ? (
            <Toggle
              role="tab"
              variant="tab"
              selected={activeTab === "staff"}
              aria-selected={activeTab === "staff"}
              onClick={() => setActiveTab("staff")}
            >
              Event staff
            </Toggle>
          ) : null}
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
            event.registered_count ?? 0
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
      {activeTab === "agenda" ? <AdminEventAgendaTab event={event} /> : null}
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
      {activeTab === "recap" ? (
        <AdminEventRecapTab key={event.id} event={event} onUpdated={() => void loadEvent()} />
      ) : null}
      {activeTab === "live" ? (
        <AdminEventLiveOpsTab eventId={event.id} />
      ) : null}
      {activeTab === "intake" ? (
        <AdminEventIntakeTab
          key={event.id}
          eventId={event.id}
          eventStatus={event.status}
          isGlobalAdmin={model.user?.role === "admin"}
          onUpdated={() => void loadEvent()}
        />
      ) : null}
      {activeTab === "staff" && model.user?.role === "admin" ? (
        <AdminEventStaffTab eventId={event.id} />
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
