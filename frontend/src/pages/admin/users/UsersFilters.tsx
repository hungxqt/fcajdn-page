import { Search } from 'lucide-react';
import { Card } from '../../../components/ui/Card';
import type { AdminVerificationFilter, UserRole, UserStatus } from '../../../types/api';
import type { AdminUsersModel, UserSortValue } from './useAdminUsers';

export function UsersFilters({ model }: { model: AdminUsersModel }) {
  const { qInput, setQInput, role, setRole, status, setStatus, verification, setVerification,
    sort, setSort, setPage } = model;
  return (
<>
      <Card compact>
        <div className="flex flex-wrap items-center gap-3">
          <div className="search-field-wrap">
            <Search size={15} className="search-field-icon" aria-hidden="true" />
            <input
              type="search"
              aria-label="Tìm theo tên hoặc email"
              className="input input-with-search-icon"
              maxLength={100}
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder="Tìm tên hoặc email..."
              value={qInput}
              onChange={(e) => setQInput(e.target.value)}
            />
          </div>

          <select
            aria-label="Lọc vai trò"
            className="select select-min-150"
            value={role}
            onChange={(e) => {
              setRole(e.target.value as UserRole | 'all');
              setPage(1);
            }}
          >
            <option value="all">Mọi vai trò</option>
            <option value="user">Thành viên (user)</option>
            <option value="admin">Quản trị viên (admin)</option>
          </select>

          <select
            aria-label="Lọc trạng thái"
            className="select select-min-150"
            value={status}
            onChange={(e) => {
              setStatus(e.target.value as UserStatus | 'all');
              setPage(1);
            }}
          >
            <option value="all">Mọi trạng thái</option>
            <option value="active">Đang hoạt động</option>
            <option value="suspended">Bị khóa</option>
            <option value="deactivated">Đã đóng</option>
          </select>

          <select
            aria-label="Lọc xác minh"
            className="select select-min-170"
            value={verification}
            onChange={(e) => {
              setVerification(e.target.value as AdminVerificationFilter);
              setPage(1);
            }}
          >
            <option value="all">Tất cả xác minh</option>
            <option value="verified">Đã xác minh</option>
            <option value="unverified">Chưa xác minh</option>
          </select>

          <select
            aria-label="Sắp xếp người dùng"
            className="select select-min-150"
            value={sort}
            onChange={(e) => {
              setSort(e.target.value as UserSortValue);
              setPage(1);
            }}
          >
            <option value="-created_at">Mới tạo nhất</option>
            <option value="created_at">Cũ nhất</option>
            <option value="email">Email (A–Z)</option>
          </select>
        </div>
      </Card>
</>
  );
}
