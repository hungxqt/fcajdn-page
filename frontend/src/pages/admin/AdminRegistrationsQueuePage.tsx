import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { AdminRegistrationsQueueView } from './registrations-queue/AdminRegistrationsQueueView';
import { useAdminRegistrationsQueue } from './registrations-queue/useAdminRegistrationsQueue';

export function AdminRegistrationsQueuePage() {
  useDocumentTitle('Attendee review queue');
  const model = useAdminRegistrationsQueue();
  return <AdminRegistrationsQueueView model={model} />;
}