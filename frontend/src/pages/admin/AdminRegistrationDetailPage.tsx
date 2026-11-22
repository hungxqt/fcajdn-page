import { Link } from 'react-router-dom';
import { ArrowLeft } from 'lucide-react';
import { ApplicantInspectorPanel } from '../../components/admin/workbench/ApplicantInspectorPanel';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { getRegistrationDetailDerived } from './registration-detail/derived';
import { RegistrationApplicationDetails } from './registration-detail/RegistrationApplicationDetails';
import { RegistrationDetailDialogs } from './registration-detail/RegistrationDetailDialogs';
import { RegistrationOverview } from './registration-detail/RegistrationOverview';
import { RegistrationReviewPanels } from './registration-detail/RegistrationReviewPanels';
import { useRegistrationDetailPage } from './registration-detail/useRegistrationDetailPage';

export function AdminRegistrationDetailPage() {
  const controller = useRegistrationDetailPage();
  const { loading, registration, loadError, load } = controller;

  useDocumentTitle(
    registration ? `Application: ${registration.applicant.name}` : null,
    { fallbackTitle: 'Registration details' },
  );

  if (loading && !registration) {
    return <LoadingState label="Loading registration details..." />;
  }

  if (loadError) {
    return (
      <div className="flex flex-col gap-4">
        <Link to="/admin/registrations" className="btn btn-outline btn-sm w-fit">
          <ArrowLeft size={14} />
          <span>Back to review queue</span>
        </Link>
        <Alert
          tone="destructive"
          title="Could not load registration details"
          action={
            <Button size="sm" variant="secondary" onClick={load}>
              Try again
            </Button>
          }
        >
          {loadError}
        </Alert>
      </div>
    );
  }

  if (!registration) {
    return <EmptyState title="Registration not found" />;
  }

  const derived = getRegistrationDetailDerived(controller, registration);
  return (
    <div className="mx-auto ui-flex ui-w-full max-w-5xl ui-flex-col ui-gap-6">
      <Button asChild size="sm" variant="outline" className="w-fit">
        <Link to="/admin/registrations">
          <ArrowLeft className="size-ext-16" aria-hidden="true" />
          Back to queue
        </Link>
      </Button>
      <ApplicantInspectorPanel
        title={registration.applicant.name}
        subtitle={registration.applicant.email}
        warning={derived.blockedLabel ?? undefined}
        fields={[
          { label: 'Event', value: registration.event.title },
          { label: 'Status', value: registration.effective_status || registration.status },
          { label: 'Reason for attending', value: registration.application?.reason || 'No reason saved.' },
          { label: 'Submitted', value: registration.applied_at, mono: true },
          { label: 'Capacity', value: `${registration.event.registered_count}/${registration.event.capacity} approved · ${registration.event.seats_remaining} seats left`, mono: true },
          { label: 'Attendance history', value: registration.applicant_attendance ? `${registration.applicant_attendance.checked_in_count} check-ins · ${registration.applicant_attendance.no_show_count} no-shows` : 'No data yet' },
        ]}
      />
      <RegistrationOverview controller={controller} derived={derived} />
      <RegistrationApplicationDetails controller={controller} derived={derived} />
      <RegistrationReviewPanels controller={controller} derived={derived} />
      <RegistrationDetailDialogs controller={controller} />
    </div>
  );
}
