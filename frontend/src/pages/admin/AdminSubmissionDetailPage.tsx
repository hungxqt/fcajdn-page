import { Link } from 'react-router-dom';
import { ArrowLeft } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { LoadingState } from '../../components/ui/Feedback';
import { LiveStatusBadge } from '../../components/ui/LiveStatusBadge';
import { RemoteUpdateNotice } from '../../components/ui/RemoteUpdateNotice';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { getSubmissionDetailDerived } from './submission-detail/derived';
import { SubmissionOverview } from './submission-detail/SubmissionOverview';
import { SubmissionResourcesForm } from './submission-detail/SubmissionResourcesForm';
import { SubmissionReviewPanels } from './submission-detail/SubmissionReviewPanels';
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
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <Button asChild size="sm" variant="outline" className="w-fit">
          <Link to="/admin/review">
            <ArrowLeft className="size-ext-16" aria-hidden="true" />
            Back to queue
          </Link>
        </Button>
        <LiveStatusBadge module="realtime.review_queue" showWhenPaused={false} />
      </div>
      <RemoteUpdateNotice
        visible={controller.hasRemoteUpdate}
        message="This proposal or schedule changed elsewhere while you were editing. Your unsaved draft inputs were preserved."
        onSyncLatest={controller.syncLatestSubmission}
        onDismiss={controller.dismissRemoteUpdate}
      />
      <SubmissionOverview controller={controller} derived={derived}>
        {submission.event.status === 'completed' && submission.status === 'approved' ? (
          <SubmissionResourcesForm controller={controller} canEdit headingLevel="h2" />
        ) : null}
      </SubmissionOverview>
      <SubmissionSchedulePanel controller={controller} derived={derived} />
      <SubmissionReviewPanels controller={controller} derived={derived} />
    </div>
  );
}
