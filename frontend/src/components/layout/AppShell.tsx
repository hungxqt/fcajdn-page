import type { ReactNode } from 'react';
import { Link, NavLink, useLocation, useNavigate } from 'react-router-dom';
import {
  Activity,
  Calendar,
  ClipboardCheck,
  ListOrdered,
  LogOut,
  Mail,
  QrCode,
  ScrollText,
  Settings,
  Shield,
  Ticket,
  UserCheck,
  Users,
} from 'lucide-react';
import { useAuth } from '../../context/AuthContext';
import { Button } from '../ui/Button';
import { UserAvatar } from '../ui/UserAvatar';

export function AppShell({ children }: { children: ReactNode }) {
  const { user, isAdmin, logout } = useAuth();
  const navigate = useNavigate();
  const location = useLocation();
  const inAdminArea = isAdmin && location.pathname.startsWith('/admin');

  const handleLogout = () => {
    logout();
    navigate('/events');
  };

  return (
    <div className="app-shell">
      <a href="#main-content" className="skip-link">
        Chuyển tới nội dung chính
      </a>

      <header className="app-header">
        <div className="app-header-inner">
          <div className="flex items-center gap-4">
            <Link to="/events" className="brand-link">
              <span className="brand-mark" aria-hidden="true">
                E
              </span>
              <span>EventHub</span>
            </Link>

            <nav className="header-nav" aria-label="Điều hướng chính">
              <NavLink
                to="/events"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <Calendar size={15} />
                <span>Sự kiện</span>
              </NavLink>

              {user ? (
                <NavLink
                  to="/me/participations"
                  className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                >
                  <Ticket size={15} />
                  <span>Tham gia của tôi</span>
                </NavLink>
              ) : null}

              {isAdmin ? (
                <NavLink
                  to="/admin/events"
                  className={({ isActive }) =>
                    `nav-link ${isActive || location.pathname.startsWith('/admin') ? 'active' : ''}`
                  }
                >
                  <Shield size={15} />
                  <span>Quản trị</span>
                </NavLink>
              ) : null}
            </nav>
          </div>

          <div className="flex items-center gap-2">
            {user ? (
              <>
                <NavLink
                  to="/me"
                  className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
                  aria-label={user.name}
                  title={user.email}
                >
                  <UserAvatar
                    avatar={user.avatar ?? null}
                    name={user.name}
                    userId={user.id}
                    size={32}
                    decorative
                  />
                  <span className="hide-mobile">{user.name}</span>
                </NavLink>
                <Button variant="secondary" size="sm" onClick={handleLogout} aria-label="Đăng xuất">
                  <LogOut size={14} />
                  <span className="hide-mobile">Đăng xuất</span>
                </Button>
              </>
            ) : (
              <>
                <Link to="/login" className="btn btn-secondary btn-sm">
                  Đăng nhập
                </Link>
                <Link to="/register" className="btn btn-primary btn-sm">
                  Đăng ký
                </Link>
              </>
            )}
          </div>
        </div>
      </header>

      <main id="main-content" className="app-main">
        {inAdminArea ? (
          <div className="admin-layout">
            <aside className="admin-sidebar" aria-label="Điều hướng quản trị">
              <div className="sidebar-label">Quản trị hệ thống</div>
              <NavLink
                to="/admin/events"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <Calendar size={15} />
                <span>Sự kiện</span>
              </NavLink>
              <NavLink
                to="/admin/check-in"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <QrCode size={15} />
                <span>Check-in</span>
              </NavLink>
              <NavLink
                to="/admin/registrations"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <UserCheck size={15} />
                <span>Duyệt tham dự</span>
              </NavLink>
              <NavLink
                to="/admin/waitlist"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <ListOrdered size={15} />
                <span>Danh sách chờ</span>
              </NavLink>
              <NavLink
                to="/admin/review"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <ClipboardCheck size={15} />
                <span>Duyệt diễn giả</span>
              </NavLink>
              <NavLink
                to="/admin/users"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <Users size={15} />
                <span>Người dùng</span>
              </NavLink>
              <NavLink
                to="/admin/notifications"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <Mail size={15} />
                <span>Thông báo email</span>
              </NavLink>
              <NavLink
                to="/admin/settings"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <Settings size={15} />
                <span>Cài đặt hệ thống</span>
              </NavLink>
              <NavLink
                to="/admin/health"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <Activity size={15} />
                <span>Sức khỏe hệ thống</span>
              </NavLink>
              <NavLink
                to="/admin/audit-logs"
                className={({ isActive }) => `nav-link ${isActive ? 'active' : ''}`}
              >
                <ScrollText size={15} />
                <span>Nhật ký quản trị</span>
              </NavLink>
            </aside>
            <div style={{ minWidth: 0 }}>{children}</div>
          </div>
        ) : (
          children
        )}
      </main>
    </div>
  );
}
