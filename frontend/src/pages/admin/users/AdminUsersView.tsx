import {
  AdminPage,
  AdminPageHeader,
} from "../../../components/admin/AdminPage";
import { Alert } from "../../../components/ui/Alert";
import { UserDialogs } from "./UserDialogs";
import { UsersFilters } from "./UsersFilters";
import { UsersTable } from "./UsersTable";
import type { AdminUsersModel } from "./useAdminUsers";

export function AdminUsersView({ model }: { model: AdminUsersModel }) {
  const { headingRef, result, loadErrorMsg, actionErrorMsg, actionSuccessMsg } =
    model;
  return (
    <AdminPage>
      <AdminPageHeader
        titleRef={headingRef}
        title="Quản lý người dùng"
        description="Theo dõi trạng thái xác minh, đổi vai trò và mở hồ sơ chi tiết của từng tài khoản."
        meta={
          result ? (
            <>
              Tổng cộng:{" "}
              <strong className="text-text-strong">
                {result.meta.total_items}
              </strong>{" "}
              tài khoản
            </>
          ) : undefined
        }
      />
      <UsersFilters model={model} />
      {loadErrorMsg ? (
        <Alert tone="destructive" title="Không tải được. Thử lại.">
          {loadErrorMsg}
        </Alert>
      ) : null}
      {actionErrorMsg ? (
        <Alert tone="destructive">{actionErrorMsg}</Alert>
      ) : null}
      {actionSuccessMsg ? (
        <Alert tone="success">{actionSuccessMsg}</Alert>
      ) : null}
      <UsersTable model={model} />
      <UserDialogs model={model} />
    </AdminPage>
  );
}
