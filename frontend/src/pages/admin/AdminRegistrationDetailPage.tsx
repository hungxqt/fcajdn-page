import { Link } from 'react-router-dom';
import { ArrowLeft } from 'lucide-react';
import { ApplicantInspectorPanel } from '../../components/admin/workbench/ApplicantInspectorPanel';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { getRegistrationDetailDerived } from './registration-detail/derived';
import { RegistrationApplicationDetails } from './registration-detail/RegistrationApplicationDetails';
import { RegistrationDetailDialogs } from './registration-detail/RegistrationDetailDialogs';
import { RegistrationOverview } from './registration-detail/RegistrationOverview';
import { RegistrationReviewPanels } from './registration-detail/RegistrationReviewPanels';
import { useRegistrationDetailPage } from './registration-detail/useRegistrationDetailPage';

export function AdminRegistrationDetailPage() {
  const controller = useRegistrationDetailPage();
  const { loading, registration, loadError, load } = controller;

  if (loading && !registration) {
    return <LoadingState label="Đang tải chi tiết đơn đăng ký..." />;
  }

  if (loadError) {
    return (
      <div className="flex flex-col gap-4">
        <Link to="/admin/registrations" className="btn btn-outline btn-sm w-fit">
          <ArrowLeft size={14} />
          <span>Quay lại hàng chờ duyệt</span>
        </Link>
        <Alert
          tone="destructive"
          title="Không tải được chi tiết đơn đăng ký"
          action={
            <Button size="sm" variant="secondary" onClick={load}>
              Thử lại
            </Button>
          }
        >
          {loadError}
        </Alert>
      </div>
    );
  }

  if (!registration) {
    return <EmptyState title="Không tìm thấy đơn đăng ký" />;
  }

  const derived = getRegistrationDetailDerived(controller, registration);
  return (
    <div className="mx-auto ui-flex ui-w-full max-w-5xl ui-flex-col ui-gap-6">
      <Button asChild size="sm" variant="outline" className="w-fit">
        <Link to="/admin/registrations">
          <ArrowLeft className="size-ext-16" aria-hidden="true" />
          Quay lại hàng chờ
        </Link>
      </Button>
      <ApplicantInspectorPanel
        title={registration.applicant.name}
        subtitle={registration.applicant.email}
        warning={derived.blockedLabel ?? undefined}
        fields={[
          { label: 'Sự kiện', value: registration.event.title },
          { label: 'Trạng thái', value: registration.effective_status || registration.status },
          { label: 'Lý do tham gia', value: registration.application?.reason || 'Không có lý do được lưu.' },
          { label: 'Thời gian nộp', value: registration.applied_at, mono: true },
          { label: 'Sức chứa', value: `${registration.event.registered_count}/${registration.event.capacity} đã duyệt · còn ${registration.event.seats_remaining} chỗ`, mono: true },
          { label: 'Lịch sử tham dự', value: registration.applicant_attendance ? `${registration.applicant_attendance.checked_in_count} check-in · ${registration.applicant_attendance.no_show_count} vắng mặt` : 'Chưa có dữ liệu' },
        ]}
      />
      <RegistrationOverview controller={controller} derived={derived} />
      <RegistrationApplicationDetails controller={controller} derived={derived} />
      <RegistrationReviewPanels controller={controller} derived={derived} />
      <RegistrationDetailDialogs controller={controller} />
    </div>
  );
}
