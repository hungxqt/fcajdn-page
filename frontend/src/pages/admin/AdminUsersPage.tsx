import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { AdminUsersView } from './users/AdminUsersView';
import { useAdminUsers } from './users/useAdminUsers';

export function AdminUsersPage() {
  useDocumentTitle('Manage users');
  const model = useAdminUsers();
  return <AdminUsersView model={model} />;
}