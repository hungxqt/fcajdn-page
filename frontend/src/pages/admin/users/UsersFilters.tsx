import {
  AdminFilterBar,
  AdminFilterField,
} from "../../../components/admin/AdminPage";
import { Input } from "../../../components/ui/Input";
import { NativeSelect } from "../../../components/ui/NativeSelect";
import type {
  AdminVerificationFilter,
  UserRole,
  UserStatus,
} from "../../../types/api";
import type { AdminUsersModel, UserSortValue } from "./useAdminUsers";

export function UsersFilters({ model }: { model: AdminUsersModel }) {
  const {
    qInput,
    setQInput,
    role,
    setRole,
    status,
    setStatus,
    verification,
    setVerification,
    sort,
    setSort,
    setPage,
  } = model;
  return (
    <AdminFilterBar gridClassName="xl:grid-cols-5">
      <AdminFilterField
        label="Tìm kiếm"
        htmlFor="admin-users-search"
        className="md:col-span-2 xl:col-span-1"
      >
        <Input
          id="admin-users-search"
          type="search"
          maxLength={100}
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          placeholder="Tìm tên hoặc email"
          value={qInput}
          onChange={(e) => setQInput(e.target.value)}
        />
      </AdminFilterField>
      <AdminFilterField label="Vai trò" htmlFor="admin-users-role">
        <NativeSelect
          id="admin-users-role"
          aria-label="Lọc vai trò"
          value={role}
          onChange={(e) => {
            setRole(e.target.value as UserRole | "all");
            setPage(1);
          }}
        >
          <option value="all">Mọi vai trò</option>
          <option value="user">Thành viên (user)</option>
          <option value="admin">Quản trị viên (admin)</option>
        </NativeSelect>
      </AdminFilterField>
      <AdminFilterField label="Trạng thái" htmlFor="admin-users-status">
        <NativeSelect
          id="admin-users-status"
          aria-label="Lọc trạng thái"
          value={status}
          onChange={(e) => {
            setStatus(e.target.value as UserStatus | "all");
            setPage(1);
          }}
        >
          <option value="all">Mọi trạng thái</option>
          <option value="active">Đang hoạt động</option>
          <option value="suspended">Bị khóa</option>
          <option value="deactivated">Đã đóng</option>
        </NativeSelect>
      </AdminFilterField>
      <AdminFilterField label="Xác minh" htmlFor="admin-users-verification">
        <NativeSelect
          id="admin-users-verification"
          aria-label="Lọc xác minh"
          value={verification}
          onChange={(e) => {
            setVerification(e.target.value as AdminVerificationFilter);
            setPage(1);
          }}
        >
          <option value="all">Tất cả xác minh</option>
          <option value="verified">Đã xác minh</option>
          <option value="unverified">Chưa xác minh</option>
        </NativeSelect>
      </AdminFilterField>
      <AdminFilterField label="Sắp xếp" htmlFor="admin-users-sort">
        <NativeSelect
          id="admin-users-sort"
          aria-label="Sắp xếp người dùng"
          value={sort}
          onChange={(e) => {
            setSort(e.target.value as UserSortValue);
            setPage(1);
          }}
        >
          <option value="-created_at">Mới tạo nhất</option>
          <option value="created_at">Cũ nhất</option>
          <option value="email">Email (A–Z)</option>
        </NativeSelect>
      </AdminFilterField>
    </AdminFilterBar>
  );
}
