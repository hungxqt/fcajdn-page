import { AdminCheckInView } from './check-in/AdminCheckInView';
import { useAdminCheckIn } from './check-in/useAdminCheckIn';

export function AdminCheckInPage() {
  const model = useAdminCheckIn();
  return <AdminCheckInView model={model} />;
}
