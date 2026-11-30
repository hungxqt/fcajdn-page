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
        title="Manage users"
        description="Track verification status, change roles, and open the full details of each account."
        meta={
          result && result.meta.total_pages <= 1 ? (
            <>
              Total:{" "}
              <strong className="text-text-strong">
                {result.meta.total_items}
              </strong>{" "}
              accounts
            </>
          ) : undefined
        }
      />
      <UsersFilters model={model} />
      {loadErrorMsg ? (
        <Alert tone="destructive" title="Could not load. Try again.">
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
