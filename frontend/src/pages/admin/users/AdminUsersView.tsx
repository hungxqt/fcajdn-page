import { Alert } from '../../../components/ui/Alert';
import { UserDialogs } from './UserDialogs';
import { UsersFilters } from './UsersFilters';
import { UsersTable } from './UsersTable';
import type { AdminUsersModel } from './useAdminUsers';

export function AdminUsersView({ model }: { model: AdminUsersModel }) {
  const { headingRef, result, loadErrorMsg, actionErrorMsg, actionSuccessMsg } = model;
  return (
    <div className="flex flex-col gap-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 ref={headingRef} tabIndex={-1} className="page-title outline-none">
            Quản lý người dùng
          </h1>
          <p className="page-subtitle">
            Vai trò toàn cục gồm Thành viên (user) và Quản trị viên (admin). Theo dõi trạng thái xác
            minh tài khoản, đổi vai trò hoặc xem hồ sơ chi tiết.
          </p>
        </div>
        {result ? (
          <div className="text-sm text-muted tabular-nums" aria-live="polite">
            Tổng cộng: <strong className="text-primary">{result.meta.total_items}</strong> tài khoản
          </div>
        ) : null}
      </div>
      <UsersFilters model={model} />
      {loadErrorMsg ? <Alert tone="destructive">{loadErrorMsg}</Alert> : null}
      {actionErrorMsg ? <Alert tone="destructive">{actionErrorMsg}</Alert> : null}
      {actionSuccessMsg ? <Alert tone="success">{actionSuccessMsg}</Alert> : null}
      <UsersTable model={model} />
      <UserDialogs model={model} />
    </div>
  );
}
