import { useParams } from 'react-router-dom';
import { Alert } from '../../components/ui/Alert';
import { LoadingState } from '../../components/ui/Feedback';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { AdminEventDetailView } from './event-detail/AdminEventDetailView';
import { useAdminEventDetail } from './event-detail/useAdminEventDetail';

export function AdminEventDetailPage() {
  const { eventId } = useParams<{ eventId: string }>();
  return <AdminEventDetailRoute key={eventId?.toLowerCase()} />;
}

function AdminEventDetailRoute() {
  const model = useAdminEventDetail();
  const matchedEvent =
    model.event && model.eventId && model.event.id.toLowerCase() === model.eventId.toLowerCase()
      ? model.event
      : null;

  useDocumentTitle(matchedEvent ? `Manage: ${matchedEvent.title}` : null, {
    fallbackTitle: 'Admin event details',
  });

  if (model.loading && !model.event) {
    return <LoadingState label="Loading event details..." />;
  }
  if (model.loadError || !model.event) {
    return <Alert tone="destructive">{model.loadError || 'Event could not be found.'}</Alert>;
  }
  return <AdminEventDetailView model={model} />;
}