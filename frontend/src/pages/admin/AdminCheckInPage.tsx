import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { AdminCheckInView } from './check-in/AdminCheckInView';
import { useAdminCheckIn } from './check-in/useAdminCheckIn';

export function AdminCheckInPage() {
  useDocumentTitle('Event check-in');
  const model = useAdminCheckIn();
  return <AdminCheckInView model={model} />;
}