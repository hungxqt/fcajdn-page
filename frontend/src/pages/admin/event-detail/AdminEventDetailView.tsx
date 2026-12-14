import { Link } from "react-router-dom";
import { useId, useRef, useState } from "react";
import { MonitorSmartphone, Printer, ScrollText } from "lucide-react";
import { AdminPage } from "../../../components/admin/AdminPage";
import { BadgeExportModal } from "../../../components/admin/badges/BadgeExportModal";
import { AdminEventAttributionTab } from "../../../components/admin/AdminEventAttributionTab";
import { AdminEventAttendeesTab } from "../../../components/admin/AdminEventAttendeesTab";
import { AdminEventAgendaTab } from "../../../components/admin/AdminEventAgendaTab";
import { AdminEventHeaderStats } from "../../../components/admin/AdminEventHeaderStats";
import { AdminEventIntakeTab } from "../../../components/admin/AdminEventIntakeTab";
import { AdminEventLabChecklistTab } from "../../../components/admin/AdminEventLabChecklistTab";
import { AdminEventPrepTab } from "../../../components/admin/prep/AdminEventPrepTab";
import { AdminEventLifecycleModals } from "../../../components/admin/AdminEventLifecycleModals";
import { AdminEventNotificationsTab } from "../../../components/admin/AdminEventNotificationsTab";
import { AdminEventChatopsCard } from "../../../components/admin/chatops/AdminEventChatopsCard";
import { AdminEventLiveOpsTab } from "../../../components/admin/AdminEventLiveOpsTab";
import { AdminEventLuckyDrawTab } from "../../../components/admin/AdminEventLuckyDrawTab";
import { AdminEventPhotosTab } from "../../../components/admin/AdminEventPhotosTab";
import { AdminEventRecapTab } from "../../../components/admin/AdminEventRecapTab";
import { AdminEventSponsorsTab } from "../../../components/admin/AdminEventSponsorsTab";
import { AdminEventResourcesTab } from "../../../components/admin/AdminEventResourcesTab";
import { AdminEventStaffTab } from "../../../components/admin/AdminEventStaffTab";
import { AdminEventVolunteersTab } from "../../../components/admin/volunteers/AdminEventVolunteersTab";
import { AdminEventSubmissionsTab } from "../../../components/admin/AdminEventSubmissionsTab";
import { AdminEventAnnouncementsSection } from "../../../components/announcements/AdminEventAnnouncementsSection";
import { CloneEventModal } from "../../../components/admin/CloneEventModal";
import { ManualEmailModal } from "../../../components/admin/ManualEmailModal";
import { AdminEventFeedbackTab } from "../../../components/feedback/AdminEventFeedbackTab";
import { CuratedRegistrationControls } from "./CuratedRegistrationControls";
import { Alert } from "../../../components/ui/Alert";
import { Button } from "../../../components/ui/Button";
import { Badge } from "../../../components/ui/Card";
import { Toggle } from "../../../components/ui/Toggle";

import type { AdminEventDetailModel } from "./useAdminEventDetail";

export function AdminEventDetailView({
  model,
}: {
  model: AdminEventDetailModel;
}) {
  const {
    event,
    nowMs,
    activeTab,
    setActiveTab,
    attendeeStatus,
    setAttendeeStatus,
    reconfirmationStatus,
    setReconfirmationStatus,
    openFreedSeatPendingQueue,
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
    loadNotificationSummary,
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
  const [badgesModalOpen, setBadgesModalOpen] = useState(false);
  const sectionId = useId();
  if (!event) return null;
  const seatsAvailable = Math.max(0, event.capacity - (event.registered_count ?? 0));
  const pendingCount = attendees?.summary?.pending ?? event.pending_application_count ?? 0;
  const releasedCount =
    (attendees?.summary?.reconfirmation_counts?.released ?? 0) +
    (attendees?.summary?.reconfirmation_counts?.auto_released ?? 0);
  const showFreedSeatCallout =
    event.status === "published" && seatsAvailable > 0 && pendingCount > 0 && releasedCount > 0;
  const tabs = [
    ["attendees", "Attendees"],
    ["agenda", "Agenda"],
    ["submissions", `Speaker proposals (${submissions?.meta.total_items ?? 0})`],
    ["notifications", "Email notifications"],
    ["feedback", "Feedback"],
    ["recap", "Recap & recording"],
    ...(model.user?.role === "admin" || event.viewer?.staff_role === "co_organizer"
      ? ([["photos", "Photos"], ["sponsors", "Sponsors"], ["resources", "Resources"], ["attribution", "Attribution"]] as const)
      : []),
    ["live", "Live Q&A & map"],
    ["lucky-draw", "Lucky Draw"],
    ["intake", "Intake questions"],
    ...(model.user?.role === "admin" || event.viewer?.staff_role === "co_organizer"
      ? ([
          ["prep-checklist", "Prep checklist"] as const,
          ["lab-checklist", "Lab checklist"] as const,
          ["volunteers", "Volunteers"] as const,
        ])
      : []),
    ...(model.user?.role === "admin" ? [["staff", "Event staff"] as const] : []),
  ] as const;
  const canReviewAttendees = event.status === "published";
  const stalePendingCount =
    attendees?.summary?.stale_pending_count ??
    event.stale_pending_count ??
    0;
  return (
    <AdminPage className="gap-3! sm:gap-4!">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <Button asChild variant="outline" size="sm">
          <Link to="/admin/events">← Admin events</Link>
        </Button>
        <div className="ui-flex ui-flex-wrap ui-gap-2">
          {event.status !== "draft" && event.status !== "cancelled" ? (
            <>
              <Button asChild variant="outline" size="sm">
                <Link to={`/admin/check-in/kiosk?event=${encodeURIComponent(event.id)}`}>
                  <MonitorSmartphone size={14} aria-hidden="true" />
                  Kiosk Mode
                </Link>
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => setBadgesModalOpen(true)}
              >
                <Printer size={14} aria-hidden="true" />
                Print Name Badges
              </Button>
            </>
          ) : null}
          <Button asChild variant="outline" size="sm">
            <Link
              to={`/admin/audit-logs?target_type=event&target_id=${encodeURIComponent(event.id)}`}
            >
              <ScrollText size={14} aria-hidden="true" />
              View audit log
            </Link>
          </Button>
          <Button asChild variant="outline" size="sm">
            <Link to={`/events/${event.id}`}>View public page</Link>
          </Button>
        </div>
      </div>

      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}

      <AdminEventHeaderStats
        event={event}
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

      <div
        className="flex min-w-0 gap-1 overflow-x-auto rounded-lg bg-surface-muted p-1 lg:flex-wrap lg:overflow-visible"
        role="tablist"
        aria-label="Event management sections"
        onKeyDown={(e) => {
          const current = tabs.findIndex(([key]) => key === activeTab);
          let next: number;
          switch (e.key) {
            case "ArrowLeft": next = (current + tabs.length - 1) % tabs.length; break;
            case "ArrowRight": next = (current + 1) % tabs.length; break;
            case "Home": next = 0; break;
            case "End": next = tabs.length - 1; break;
            default: return;
          }
          e.preventDefault();
          setActiveTab(tabs[next][0]);
          e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]')[next]?.focus();
        }}
      >
        {tabs.map(([key, label]) => (
          <Toggle
            key={key}
            id={`${sectionId}-tab-${key}`}
            aria-controls={`${sectionId}-panel-${key}`}
            className="min-h-11 shrink-0 whitespace-nowrap px-3 lg:min-h-0"
            role="tab"
            variant="tab"
            selected={activeTab === key}
            aria-selected={activeTab === key}
            tabIndex={activeTab === key ? 0 : -1}
            onClick={() => setActiveTab(key)}
          >
            <span>{label}</span>
            {key === "prep-checklist" &&
            typeof model.prepOverdueCount === "number" &&
            model.prepOverdueCount > 0 ? (
              <Badge tone="destructive" aria-label={`${model.prepOverdueCount} overdue prep tasks`}>
                {model.prepOverdueCount}
              </Badge>
            ) : null}
          </Toggle>
        ))}
      </div>
      {tabs.filter(([key]) => key !== activeTab).map(([key]) => (
        <section key={key} id={`${sectionId}-panel-${key}`} role="tabpanel" aria-labelledby={`${sectionId}-tab-${key}`} hidden />
      ))}
      <section
        id={`${sectionId}-panel-${activeTab}`}
        role="tabpanel"
        aria-labelledby={`${sectionId}-tab-${activeTab}`}
        className="min-w-0"
        tabIndex={0}
      >
        {activeTab === "attendees" && canReviewAttendees && stalePendingCount > 0 ? (
          <Alert
            tone="warning"
            title="Pending approval backlog"
            action={
              !(attendeeStatus === "pending" && attendeeStaleOnly) ? (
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
            have been pending review for over 48 hours.
          </Alert>
        ) : null}

        {activeTab === "attendees" ? (
          <div className="grid gap-2">
            {showFreedSeatCallout ? (
              <Alert
                tone="info"
                title={`${seatsAvailable} ${seatsAvailable === 1 ? "seat" : "seats"} available — ${pendingCount} pending ${pendingCount === 1 ? "applicant" : "applicants"} waiting`}
                action={
                  <Button
                    type="button"
                    size="sm"
                    onClick={openFreedSeatPendingQueue}
                  >
                    Review pending (oldest first)
                  </Button>
                }
              >
                {releasedCount} {releasedCount === 1 ? "attendee released their spot" : "attendees released their spots"}. Review the curated pending queue in FIFO order.
              </Alert>
            ) : null}
            {model.user?.role === "admin" && event.status !== "draft" ? (
              <details className="rounded-md border border-solid border-border-hairline bg-surface-base">
                <summary className="min-h-control-sm cursor-pointer px-3 py-2 text-sm font-medium">
                  {event.status === "published" ? "Curated registration" : "Participation restrictions"}
                </summary>
                <CuratedRegistrationControls
                  key={event.id}
                  eventId={event.id}
                  eventStatus={event.status}
                  startsAt={event.starts_at}
                  onUpdated={() => Promise.all([loadEvent(), loadAttendees()]).then(() => undefined)}
                />
              </details>
            ) : null}
            <AdminEventAttendeesTab
              event={event}
              attendees={attendees}
              attendeesLoading={attendeesLoading}
              attendeeStatus={attendeeStatus}
              reconfirmationStatus={reconfirmationStatus}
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
              onReconfirmationStatusChange={(next) => {
                setReconfirmationStatus(next);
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
          </div>
        ) : null}
        {activeTab === "agenda" ? <AdminEventAgendaTab event={event} /> : null}
        {activeTab === "submissions" ? (
          <div className="ui-flex-col ui-gap-3">
            <Button asChild variant="outline" size="sm" className="self-start">
              <Link to={`/admin/review?event_id=${encodeURIComponent(event.id)}`}>
                Open speaker review queue
              </Link>
            </Button>
            <AdminEventSubmissionsTab
              event={event}
              submissions={submissions}
              subsLoading={subsLoading}
              onPageChange={setSubPage}
            />
          </div>
        ) : null}
        {activeTab === "notifications" ? (
          <div className="ui-flex ui-flex-col ui-gap-6">
            <AdminEventNotificationsTab
              event={event}
              notifSummary={notifSummary}
              onOpenManualEmail={() => setManualEmailOpen(true)}
            />
            <AdminEventAnnouncementsSection event={event} />
            {model.user?.role === "admin" ? (
              <AdminEventChatopsCard event={event} />
            ) : null}
          </div>
        ) : null}
        {activeTab === "feedback" ? (
          <AdminEventFeedbackTab eventId={event.id} eventStatus={event.status} />
        ) : null}
        {activeTab === "recap" ? (
          <AdminEventRecapTab key={event.id} event={event} onUpdated={() => void loadEvent()} />
        ) : null}
        {activeTab === "photos" &&
        (model.user?.role === "admin" || event.viewer?.staff_role === "co_organizer") ? (
          <AdminEventPhotosTab key={event.id} event={event} />
        ) : null}
        {activeTab === "sponsors" &&
        (model.user?.role === "admin" || event.viewer?.staff_role === "co_organizer") ? (
          <AdminEventSponsorsTab
            key={event.id}
            event={event}
            isGlobalAdmin={model.user?.role === "admin"}
          />
        ) : null}
        {activeTab === "resources" &&
        (model.user?.role === "admin" || event.viewer?.staff_role === "co_organizer") ? (
          <AdminEventResourcesTab
            key={event.id}
            event={event}
            isGlobalAdmin={model.user?.role === "admin"}
          />
        ) : null}
        {activeTab === "attribution" &&
        (model.user?.role === "admin" || event.viewer?.staff_role === "co_organizer") ? (
          <AdminEventAttributionTab
            key={event.id}
            event={event}
            isGlobalAdmin={model.user?.role === "admin"}
          />
        ) : null}
        {activeTab === "live" ? (
          <AdminEventLiveOpsTab
            key={event.id}
            eventId={event.id}
            showTelemetry={event.status === "published" && Date.parse(event.ends_at) > nowMs}
          />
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
          <AdminEventStaffTab key={event.id} eventId={event.id} canAssign={event.status === "draft" || event.status === "published"} />
        ) : null}
        {activeTab === "lucky-draw" ? (
          <AdminEventLuckyDrawTab
            key={event.id}
            eventId={event.id}
            eventTitle={event.title}
            eventStatus={event.status}
          />
        ) : null}
        {activeTab === "prep-checklist" ? (
          <AdminEventPrepTab
            key={event.id}
            eventId={event.id}
            eventStartsAt={event.starts_at}
            eventTimezone={event.timezone}
            eventStatus={event.status}
            currentUserId={model.user?.id}
            canManageTemplates={model.user?.role === "admin"}
            onSummaryChange={(summary) => model.setPrepOverdueCount?.(summary.overdue_count)}
          />
        ) : null}
        {activeTab === "lab-checklist" ? (
          <AdminEventLabChecklistTab
            key={event.id}
            eventId={event.id}
            eventStatus={event.status}
            isGlobalAdmin={model.user?.role === "admin"}
          />
        ) : null}
        {activeTab === "volunteers" &&
        (model.user?.role === "admin" || event.viewer?.staff_role === "co_organizer") ? (
          <AdminEventVolunteersTab
            key={event.id}
            eventId={event.id}
            eventStatus={event.status}
            eventStartsAt={event.starts_at}
            currentUserId={model.user?.id}
          />
        ) : null}
      </section>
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
            void loadNotificationSummary(event.id);
          }
        }}
      />

      <BadgeExportModal
        open={badgesModalOpen}
        eventId={event.id}
        eventTitle={event.title}
        onClose={() => setBadgesModalOpen(false)}
      />
    </AdminPage>
  );
}
