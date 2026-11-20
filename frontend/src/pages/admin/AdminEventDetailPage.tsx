import { Alert } from '../../components/ui/Alert';
import { LoadingState } from '../../components/ui/Feedback';
import { AdminEventDetailView } from './event-detail/AdminEventDetailView';
import { useAdminEventDetail } from './event-detail/useAdminEventDetail';

export function AdminEventDetailPage() {
  const model = useAdminEventDetail();
  if (model.loading && !model.event) {
    return <LoadingState label="Đang tải chi tiết sự kiện..." />;
  }
  if (model.loadError || !model.event) {
    return <Alert tone="destructive">{model.loadError || 'Không tìm thấy sự kiện.'}</Alert>;
  }
  return <AdminEventDetailView model={model} />;
}
