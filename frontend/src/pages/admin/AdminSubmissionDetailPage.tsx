import { Link } from 'react-router-dom';
import { ArrowLeft } from 'lucide-react';
import { ApplicantInspectorPanel } from '../../components/admin/workbench/ApplicantInspectorPanel';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { LoadingState } from '../../components/ui/Feedback';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { getSubmissionDetailDerived } from './submission-detail/derived';
import { SubmissionOverview } from './submission-detail/SubmissionOverview';
import { SubmissionReviewPanels } from './submission-detail/SubmissionReviewPanels';
import { SubmissionRevokeDialog } from './submission-detail/SubmissionRevokeDialog';
import { SubmissionSchedulePanel } from './submission-detail/SubmissionSchedulePanel';
import { useSubmissionDetailPage } from './submission-detail/useSubmissionDetailPage';

export function AdminSubmissionDetailPage() {
  const controller = useSubmissionDetailPage();
  const { loading, submission, loadError } = controller;

  useDocumentTitle(
    submission ? `Review speaker: ${submission.topic_title}` : null,
    { fallbackTitle: 'Speaker submission' },
  );

  if (loading && !submission) {
    return <LoadingState label="Loading speaker proposal..." />;
  }

  if (loadError || !submission) {
    return <Alert tone="destructive">{loadError || 'Proposal could not be found.'}</Alert>;
  }

  const derived = getSubmissionDetailDerived(controller, submission);

  return (
    <div className="mx-auto ui-flex ui-w-full max-w-5xl ui-flex-col ui-gap-5">
      <Button asChild size="sm" variant="outline" className="w-fit">
        <Link to="/admin/review">
          <ArrowLeft className="size-ext-16" aria-hidden="true" />
          Back to queue
        </Link>
      </Button>
      <ApplicantInspectorPanel
        title={submission.applicant.name}
        subtitle={submission.applicant.email}
        warning={submission.review_note ?? undefined}
        fields={[
          { label: 'Topic', value: `Submission: ${submission.topic_title}` },
          { label: 'Event', value: submission.event.title },
          { label: 'Status', value: submission.effective_status || submission.status },
          { label: 'Tags', value: submission.tags.length ? submission.tags.join(', ') : 'No tags' },
          { label: 'Submitted', value: formatEventDateTime(submission.submitted_at) },
        ]}
      />
      <SubmissionOverview controller={controller} derived={derived} />
      <SubmissionSchedulePanel controller={controller} derived={derived} />
      <SubmissionReviewPanels controller={controller} derived={derived} />
      <SubmissionRevokeDialog controller={controller} />
    </div>
  );
}
