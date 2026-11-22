import { AdminUsersView } from './users/AdminUsersView';
import { useAdminUsers } from './users/useAdminUsers';

export function AdminUsersPage() {
  const model = useAdminUsers();
  return <AdminUsersView model={model} />;
}
