import { AdminCheckInView } from './check-in/AdminCheckInView';
import { useAdminCheckIn } from './check-in/useAdminCheckIn';
import '../../components/check-in/check-in.css';

export function AdminCheckInPage() {
  const model = useAdminCheckIn();
  return <AdminCheckInView model={model} />;
}
