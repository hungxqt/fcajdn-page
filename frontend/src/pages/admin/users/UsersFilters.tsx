import {
  AdminFilterBar,
  AdminFilterField,
} from "../../../components/admin/AdminPage";
import { Button } from "../../../components/ui/Button";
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
    filterCount,
    applySearch,
    clearFilters,
    loadErrorMsg,
    headingRef,
    retryUsers,
  } = model;
  return (
    <form
      aria-label="Filter users"
      onSubmit={(event) => {
        event.preventDefault();
        applySearch();
      }}
    >
      <AdminFilterBar gridClassName="grid-cols-2 xl:grid-cols-5">
        <AdminFilterField
          label="Search"
          htmlFor="admin-users-search"
          className="col-span-2 xl:col-span-1"
        >
          <Input
            id="admin-users-search"
            type="search"
            maxLength={100}
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            placeholder="Search by name or email"
            value={qInput}
            onChange={(e) => setQInput(e.target.value)}
          />
        </AdminFilterField>
        <AdminFilterField label="Role" htmlFor="admin-users-role">
          <NativeSelect
            id="admin-users-role"
            aria-label="Filter by role"
            value={role}
            onChange={(e) => setRole(e.target.value as UserRole | "all")}
          >
            <option value="all">All roles</option>
            <option value="user">User</option>
            <option value="admin">Admin</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Status" htmlFor="admin-users-status">
          <NativeSelect
            id="admin-users-status"
            aria-label="Filter by status"
            value={status}
            onChange={(e) => setStatus(e.target.value as UserStatus | "all")}
          >
            <option value="all">All statuses</option>
            <option value="active">Active</option>
            <option value="suspended">Suspended</option>
            <option value="deactivated">Deactivated</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Verification" htmlFor="admin-users-verification">
          <NativeSelect
            id="admin-users-verification"
            aria-label="Filter by verification"
            value={verification}
            onChange={(e) => setVerification(e.target.value as AdminVerificationFilter)}
          >
            <option value="all">All verification</option>
            <option value="verified">Verified</option>
            <option value="unverified">Not verified</option>
          </NativeSelect>
        </AdminFilterField>
        <AdminFilterField label="Sort by" htmlFor="admin-users-sort">
          <NativeSelect
            id="admin-users-sort"
            aria-label="Sort users"
            value={sort}
            onChange={(e) => setSort(e.target.value as UserSortValue)}
          >
            <option value="-created_at">Newest first</option>
            <option value="created_at">Oldest first</option>
            <option value="email">Email (A–Z)</option>
          </NativeSelect>
        </AdminFilterField>
      </AdminFilterBar>
      <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 pt-2">
        <Button type="submit" variant="outline" size="sm">Search</Button>
        {filterCount > 0 || qInput ? (
          <Button type="button" variant="secondary" size="sm" onClick={clearFilters}>
            Clear filters
          </Button>
        ) : null}
        <span role="status" className="text-sm text-text-muted">{filterCount} {filterCount === 1 ? "filter" : "filters"} applied</span>
        {loadErrorMsg ? (
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => {
              headingRef.current?.focus({ preventScroll: true });
              retryUsers();
            }}
          >
            Try again
          </Button>
        ) : null}
      </div>
    </form>
  );
}
