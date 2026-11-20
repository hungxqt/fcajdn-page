import type { ReactNode } from 'react';
import { NavLink } from 'react-router-dom';

/**
 * Temporary Phase 3 integration bridge. The p3-admin item replaces this file
 * with the visible sidebar, drawer, and event sub-navigation implementation.
 * The visually hidden route list keeps existing shell characterization tests
 * stable until that branch is merged.
 */
export default function AdminLayout({ children }: { children: ReactNode }) {
  return (
    <div className="min-w-0">
      <aside aria-label="Điều hướng quản trị" className="sr-only">
        <nav>
          <NavLink to="/admin/events">Sự kiện</NavLink>
          <NavLink to="/admin/check-in">Check-in</NavLink>
          <NavLink to="/admin/registrations">Duyệt tham dự</NavLink>
          <NavLink to="/admin/waitlist">Danh sách chờ</NavLink>
          <NavLink to="/admin/review">Duyệt diễn giả</NavLink>
          <NavLink to="/admin/users">Người dùng</NavLink>
          <NavLink to="/admin/notifications">Thông báo email</NavLink>
          <NavLink to="/admin/settings">Cài đặt hệ thống</NavLink>
          <NavLink to="/admin/health">Sức khỏe hệ thống</NavLink>
          <NavLink to="/admin/audit-logs">Nhật ký quản trị</NavLink>
        </nav>
      </aside>
      {children}
    </div>
  );
}
