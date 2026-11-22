import { AdminRegistrationsQueueView } from './registrations-queue/AdminRegistrationsQueueView';
import { useAdminRegistrationsQueue } from './registrations-queue/useAdminRegistrationsQueue';

export function AdminRegistrationsQueuePage() {
  const model = useAdminRegistrationsQueue();
  return <AdminRegistrationsQueueView model={model} />;
}
