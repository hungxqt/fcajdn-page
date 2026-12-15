import { Link, useLocation, useParams } from 'react-router-dom';
import { ArrowLeft } from 'lucide-react';
import { ApplicantInspectorPanel } from '../../components/admin/workbench/ApplicantInspectorPanel';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { getRegistrationDetailDerived } from './registration-detail/derived';
import { RegistrationApplicationDetails } from './registration-detail/RegistrationApplicationDetails';
import { RegistrationOverview } from './registration-detail/RegistrationOverview';
import { RegistrationReviewPanels } from './registration-detail/RegistrationReviewPanels';
import { useRegistrationDetailPage } from './registration-detail/useRegistrationDetailPage';

import { queueReturnLocation } from './registrations-queue/queueNavigation';

export function AdminRegistrationDetailPage() {
  const { registrationId } = useParams<{ registrationId: string }>();
  return <RegistrationDetail key={registrationId} registrationId={registrationId} />;
}

function RegistrationDetail({ registrationId }: { registrationId: string | undefined }) {
  const { state } = useLocation();
  const queueReturn = queueReturnLocation(state);
  const backLink = (
    <Button asChild size="sm" variant="outline" className="w-fit">
      <Link {...queueReturn} replace>
        <ArrowLeft className="size-ext-16" aria-hidden="true" />
        Back to queue
      </Link>
    </Button>
  );
  const controller = useRegistrationDetailPage(registrationId);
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
        {backLink}
        <Alert
          tone="destructive"
          title="Could not load registration details"
          action={
            <Button size="sm" variant="secondary" onClick={() => void load()}>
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
    return <div className="flex flex-col gap-4">{backLink}<EmptyState title="Registration not found" /></div>;
  }

  const derived = getRegistrationDetailDerived(controller, registration);
  return (
    <div className="mx-auto ui-flex ui-w-full max-w-5xl ui-flex-col ui-gap-6">
      {backLink}
      <ApplicantInspectorPanel
        title={registration.applicant.name}
        subtitle={registration.applicant.email}
        warning={derived.blockedLabel ?? undefined}
        fields={[
          { label: 'Event', value: registration.event.title },
          { label: 'Status', value: registration.effective_status || registration.status },
          { label: 'Checked in', value: registration.has_checked_in ? 'Yes' : 'No' },
          { label: 'Reason for attending', value: registration.application?.reason || 'No reason saved.' },
          { label: 'Submitted', value: formatEventDateTime(registration.applied_at) },
          { label: 'Target capacity', value: `${registration.event.registered_count}/${registration.event.capacity}`, mono: true },
          { label: 'Attendance history', value: registration.applicant_attendance ? `${registration.applicant_attendance.checked_in_count} check-ins · ${registration.applicant_attendance.no_show_count} no-shows` : 'No data yet' },
        ]}
      />
      <RegistrationOverview controller={controller} derived={derived} />
      <RegistrationApplicationDetails controller={controller} />
      <RegistrationReviewPanels controller={controller} derived={derived} />
    </div>
  );
}
