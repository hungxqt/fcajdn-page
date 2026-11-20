import { Alert } from '../../components/ui/Alert';
import { LoadingState } from '../../components/ui/Feedback';
import { getSubmissionDetailDerived } from './submission-detail/derived';
import { SubmissionOverview } from './submission-detail/SubmissionOverview';
import { SubmissionReviewPanels } from './submission-detail/SubmissionReviewPanels';
import { SubmissionRevokeDialog } from './submission-detail/SubmissionRevokeDialog';
import { SubmissionSchedulePanel } from './submission-detail/SubmissionSchedulePanel';
import { useSubmissionDetailPage } from './submission-detail/useSubmissionDetailPage';

export function AdminSubmissionDetailPage() {
  const controller = useSubmissionDetailPage();
  const { loading, submission, loadError } = controller;

  if (loading && !submission) {
    return <LoadingState label="Đang tải hồ sơ đề xuất diễn giả..." />;
  }

  if (loadError || !submission) {
    return <Alert tone="destructive">{loadError || 'Không tìm thấy đề xuất.'}</Alert>;
  }

  const derived = getSubmissionDetailDerived(controller, submission);

  return (
    <div className="flex flex-col gap-5">
      <SubmissionOverview controller={controller} derived={derived} />
      <SubmissionSchedulePanel controller={controller} derived={derived} />
      <SubmissionReviewPanels controller={controller} derived={derived} />
      <SubmissionRevokeDialog controller={controller} />
    </div>
  );
}
