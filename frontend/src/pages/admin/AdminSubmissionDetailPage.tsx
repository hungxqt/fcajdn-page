import { Link } from 'react-router-dom';
import { ArrowLeft } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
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
    <div className="mx-auto ui-flex ui-w-full max-w-5xl ui-flex-col ui-gap-5">
      <Button asChild size="sm" variant="outline" className="w-fit">
        <Link to="/admin/review">
          <ArrowLeft className="size-ext-16" aria-hidden="true" />
          Quay lại hàng chờ
        </Link>
      </Button>
      <SubmissionOverview controller={controller} derived={derived} />
      <SubmissionSchedulePanel controller={controller} derived={derived} />
      <SubmissionReviewPanels controller={controller} derived={derived} />
      <SubmissionRevokeDialog controller={controller} />
    </div>
  );
}
